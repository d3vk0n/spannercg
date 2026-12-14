# Copyright 2026 Google LLC
#
# Use of this source code is governed by an MIT-style
# license that can be found in the LICENSE file or at
# https://opensource.org/licenses/MIT.

# ------------------------------------------------------------------------------
# Managed GCP Sync Runner (Cloud Run v2 Job + Optional Cloud Scheduler Cron)
# Executes stateless `spannercg sync` across `var.sync_targets` in parallel
# (one Cloud Run task per repo via CLOUD_RUN_TASK_INDEX) as `ci_writer`.
# ------------------------------------------------------------------------------

resource "google_secret_manager_secret_iam_member" "sync_git_token" {
  count = var.enable_managed_sync_job && var.create_ci_service_account && var.sync_git_token_secret_id != null ? 1 : 0

  project   = var.project_id
  secret_id = var.sync_git_token_secret_id
  role      = "roles/secretmanager.secretAccessor"
  member    = "serviceAccount:${google_service_account.ci_writer[0].email}"

  depends_on = [google_project_service.apis]
}

resource "google_cloud_run_v2_job" "sync" {
  count = var.enable_managed_sync_job ? 1 : 0

  project             = var.project_id
  name                = var.sync_job_name
  location            = var.sync_region
  deletion_protection = var.deletion_protection
  # Cloud Run silently drops reserved `goog-*` labels such as
  # `goog-packaged-solution` on write, which would cause a perpetual
  # in-place diff on every plan.
  labels = { for k, v in var.instance_labels : k => v if !startswith(k, "goog-") }

  template {
    task_count = length(var.sync_targets)

    template {
      service_account = google_service_account.ci_writer[0].email
      timeout         = "${var.sync_timeout_seconds}s"
      max_retries     = var.sync_max_retries

      dynamic "vpc_access" {
        for_each = var.sync_vpc_network != null || var.sync_vpc_subnetwork != null ? [1] : []
        content {
          egress = var.sync_vpc_egress
          network_interfaces {
            network    = var.sync_vpc_network
            subnetwork = var.sync_vpc_subnetwork
          }
        }
      }

      containers {
        image   = var.sync_container_image
        command = ["node", "-e", local.sync_runner_node_script]

        resources {
          limits = {
            cpu    = var.sync_cpu
            memory = var.sync_memory
          }
        }

        dynamic "env" {
          for_each = local.sync_job_env
          content {
            name  = env.key
            value = env.value
          }
        }

        dynamic "env" {
          for_each = var.sync_git_token_secret_id != null ? [1] : []
          content {
            name = "SPANNERCG_GIT_TOKEN"
            value_source {
              secret_key_ref {
                secret  = var.sync_git_token_secret_id
                version = var.sync_git_token_secret_version
              }
            }
          }
        }
      }
    }
  }

  lifecycle {
    precondition {
      condition     = var.create_ci_service_account
      error_message = "enable_managed_sync_job = true requires create_ci_service_account = true."
    }
    precondition {
      condition     = length(var.sync_targets) > 0
      error_message = "enable_managed_sync_job = true requires at least one entry in `sync_targets`."
    }
  }

  depends_on = [
    google_project_service.apis,
    google_spanner_instance_iam_member.ci_database_user,
    google_secret_manager_secret_iam_member.sync_git_token,
  ]
}

# ------------------------------------------------------------------------------
# Dedicated Least-Privilege Scheduler Invoker + Cron Schedule
# Separation of duties: Scheduler SA can ONLY invoke `google_cloud_run_v2_job.sync`.
# ------------------------------------------------------------------------------

resource "google_service_account" "sync_scheduler" {
  count = var.enable_managed_sync_job && var.sync_enable_scheduler ? 1 : 0

  project      = var.project_id
  account_id   = local.sync_scheduler_sa_id
  display_name = "SpannerCG Sync Scheduler Invoker"
  description  = "Triggers the SpannerCG Cloud Run v2 sync job on a cron schedule."

  lifecycle {
    precondition {
      condition     = local.sync_scheduler_sa_id != var.ci_service_account_id
      error_message = "The derived scheduler Service Account id \"${local.sync_scheduler_sa_id}\" equals ci_service_account_id; choose a ci_service_account_id that does not end in \"-sched\"."
    }
  }

  depends_on = [google_project_service.apis]
}

resource "google_cloud_run_v2_job_iam_member" "scheduler_invoker" {
  count = var.enable_managed_sync_job && var.sync_enable_scheduler ? 1 : 0

  project  = var.project_id
  location = var.sync_region
  name     = google_cloud_run_v2_job.sync[0].name
  role     = "roles/run.invoker"
  member   = "serviceAccount:${google_service_account.sync_scheduler[0].email}"
}

resource "google_cloud_scheduler_job" "sync" {
  count = var.enable_managed_sync_job && var.sync_enable_scheduler ? 1 : 0

  project     = var.project_id
  name        = "${var.sync_job_name}-cron"
  region      = var.sync_region
  description = "Periodic SpannerCG incremental sync trigger (${var.sync_schedule})."
  schedule    = var.sync_schedule
  time_zone   = var.sync_schedule_time_zone

  http_target {
    http_method = "POST"
    # Cloud Run Admin API v2 `jobs.run` (requires `run.jobs.run`, granted by
    # roles/run.invoker on the job below).
    uri = "https://run.googleapis.com/v2/projects/${var.project_id}/locations/${var.sync_region}/jobs/${google_cloud_run_v2_job.sync[0].name}:run"

    oauth_token {
      service_account_email = google_service_account.sync_scheduler[0].email
      scope                 = "https://www.googleapis.com/auth/cloud-platform"
    }
  }

  depends_on = [
    google_project_service.apis,
    google_cloud_run_v2_job_iam_member.scheduler_invoker,
  ]
}
