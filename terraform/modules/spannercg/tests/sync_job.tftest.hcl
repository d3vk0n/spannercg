# Copyright 2026 Google LLC
#
# Use of this source code is governed by an MIT-style
# license that can be found in the LICENSE file or at
# https://opensource.org/licenses/MIT.

# Managed Cloud Run sync job, scheduler, and CI environment outputs.
# Runs against a mocked Google provider: no credentials or cloud resources.

mock_provider "google" {
  mock_resource "google_iam_workload_identity_pool" {
    defaults = { name = "projects/123/locations/global/workloadIdentityPools/spannercg-ci-pool" }
  }
  mock_resource "google_service_account" {
    defaults = { email = "sa@acme-prod-123.iam.gserviceaccount.com", name = "projects/acme-prod-123/serviceAccounts/sa@acme-prod-123.iam.gserviceaccount.com" }
  }
}

variables {
  project_id = "acme-prod-123"
}

# env vars removed in the current CLI (main) must not be emitted.
run "ci_env_has_no_removed_registry_vars" {
  command = plan
  assert {
    condition     = !contains(keys(output.ci_environment_variables), "SPANNERCG_REGISTRY_PROJECT") && !contains(keys(output.ci_environment_variables), "SPANNERCG_REGISTRY_INSTANCE")
    error_message = "ci_environment_variables still contains SPANNERCG_REGISTRY_PROJECT/INSTANCE (removed in the current CLI; it now throws)"
  }
}

run "managed_sync_requires_ci_sa" {
  command = plan
  variables {
    enable_managed_sync_job   = true
    create_ci_service_account = false
    sync_targets              = [{ repo_id = "acme/a", git_url = "https://github.com/acme/a.git" }]
  }
  expect_failures = [google_cloud_run_v2_job.sync]
}

run "managed_sync_requires_targets" {
  command = plan
  variables { enable_managed_sync_job = true }
  expect_failures = [google_cloud_run_v2_job.sync]
}

# long CI SA ids make the scheduler SA id identical to the CI SA id.
run "scheduler_sa_id_distinct_for_long_ci_sa_id" {
  command = plan
  variables {
    ci_service_account_id   = "spannercg-ci-writer-prod-east"
    enable_managed_sync_job = true
    sync_targets            = [{ repo_id = "acme/a", git_url = "https://github.com/acme/a.git" }]
  }
  assert {
    condition     = google_service_account.sync_scheduler[0].account_id != google_service_account.ci_writer[0].account_id
    error_message = "scheduler SA account_id (${google_service_account.sync_scheduler[0].account_id}) collides with CI SA account_id"
  }
}

# duplicate repo_ids in sync_targets would race each other on every run.
run "duplicate_sync_targets_rejected" {
  command = plan
  variables {
    enable_managed_sync_job = true
    sync_targets = [
      { repo_id = "acme/a", git_url = "https://github.com/acme/a.git" },
      { repo_id = "acme/a", git_url = "https://github.com/acme/a.git", branch = "dev" },
    ]
  }
  expect_failures = [var.sync_targets]
}

run "runner_installs_configured_package" {
  command = plan
  variables {
    enable_managed_sync_job = true
    sync_targets            = [{ repo_id = "acme/a", git_url = "https://github.com/acme/a.git" }]
  }
  assert {
    condition = (
      strcontains(google_cloud_run_v2_job.sync[0].template[0].template[0].containers[0].command[2], "SPANNERCG_CLI_PACKAGE") &&
      contains([for e in google_cloud_run_v2_job.sync[0].template[0].template[0].containers[0].env : "${e.name}=${coalesce(e.value, "-")}"], "SPANNERCG_CLI_PACKAGE=@google-cloud/spannercg") &&
      !contains([for e in google_cloud_run_v2_job.sync[0].template[0].template[0].containers[0].env : e.name], "SPANNERCG_REGISTRY_PROJECT")
    )
    error_message = "Cloud Run job must install @google-cloud/spannercg and must not set removed SPANNERCG_REGISTRY_* variables"
  }
}

run "override_pinned_in_sync_targets" {
  command = plan
  variables {
    repos                   = ["acme/a", "acme/b"]
    repo_database_overrides = { "acme/a" = "cg-custom-a" }
    enable_managed_sync_job = true
    sync_targets = [
      { repo_id = "acme/a", git_url = "https://github.com/acme/a.git" },
      { repo_id = "acme/b", git_url = "https://github.com/acme/b.git" },
    ]
  }
  assert {
    condition = (
      [for t in jsondecode(one([for e in google_cloud_run_v2_job.sync[0].template[0].template[0].containers[0].env : e.value if e.name == "SPANNERCG_SYNC_TARGETS_JSON"])) : t.database] == ["cg-custom-a", null] &&
      strcontains(google_cloud_run_v2_job.sync[0].template[0].template[0].containers[0].command[2], "SPANNERCG_SPANNER_DATABASE = target.database") &&
      google_spanner_database.repo_graph["acme/a"].name == "cg-custom-a" &&
      google_spanner_database.repo_graph["acme/b"].name == "cg-acme-b"
    )
    error_message = "override must be created by TF and pinned (only) for the overridden sync target"
  }
}

run "cloud_run_job_labels_and_metrics_env" {
  command = plan
  variables {
    enable_managed_sync_job = true
    sync_targets            = [{ repo_id = "acme/a", git_url = "https://github.com/acme/a.git" }]
  }
  assert {
    condition = (
      !contains(keys(google_cloud_run_v2_job.sync[0].labels), "goog-packaged-solution") &&
      google_cloud_run_v2_job.sync[0].labels["app"] == "spannercg" &&
      google_spanner_instance.this[0].labels["goog-packaged-solution"] == "spannercg" &&
      contains([for e in google_cloud_run_v2_job.sync[0].template[0].template[0].containers[0].env : "${e.name}=${coalesce(e.value, "-")}"], "SPANNER_DISABLE_BUILTIN_METRICS=true")
    )
    error_message = "Cloud Run job must not carry goog-* labels (Cloud Run drops them -> perpetual diff) and must disable Spanner built-in metrics"
  }
}

run "store_source_flags" {
  command = plan
  variables {
    sync_store_source       = false
    enable_managed_sync_job = true
    sync_targets = [
      { repo_id = "acme/a", git_url = "https://github.com/acme/a.git", store_source = true },
      { repo_id = "acme/b", git_url = "https://github.com/acme/b.git" },
    ]
  }
  assert {
    condition     = strcontains(output.ci_sync_command, "--no-store-source")
    error_message = "ci_sync_command must carry --no-store-source when sync_store_source = false"
  }
  assert {
    condition     = [for t in jsondecode(one([for e in google_cloud_run_v2_job.sync[0].template[0].template[0].containers[0].env : e.value if e.name == "SPANNERCG_SYNC_TARGETS_JSON"])) : t.storeSource] == [true, false]
    error_message = "per-target store_source must override sync_store_source"
  }
}

run "store_source_unset_by_default" {
  command = plan
  variables {
    enable_managed_sync_job = true
    sync_targets            = [{ repo_id = "acme/a", git_url = "https://github.com/acme/a.git" }]
  }
  assert {
    condition     = !strcontains(output.ci_sync_command, "store-source") && [for t in jsondecode(one([for e in google_cloud_run_v2_job.sync[0].template[0].template[0].containers[0].env : e.value if e.name == "SPANNERCG_SYNC_TARGETS_JSON"])) : t.storeSource] == [null]
    error_message = "store-source must be left to the CLI by default"
  }
}

run "scheduler_uses_run_v2_api" {
  command = plan
  variables {
    enable_managed_sync_job = true
    sync_region             = "us-west2"
    sync_targets            = [{ repo_id = "acme/a", git_url = "https://github.com/acme/a.git" }]
  }
  assert {
    condition     = google_cloud_scheduler_job.sync[0].http_target[0].uri == "https://run.googleapis.com/v2/projects/acme-prod-123/locations/us-west2/jobs/spannercg-sync:run"
    error_message = "scheduler must call the Cloud Run Admin API v2 jobs.run endpoint"
  }
}
