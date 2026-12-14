# Copyright 2026 Google LLC
#
# Use of this source code is governed by an MIT-style
# license that can be found in the LICENSE file or at
# https://opensource.org/licenses/MIT.

output "project_id" {
  description = "Google Cloud project ID hosting the SpannerCG instance."
  value       = var.project_id
}

output "instance_name" {
  description = "Cloud Spanner instance ID serving the shared codebase knowledge."
  value       = local.instance_name
}

output "instance_id" {
  description = "Full Terraform resource ID of the Cloud Spanner instance (`projects/<project>/instances/<instance>`)."
  value       = var.create_instance ? google_spanner_instance.this[0].id : data.google_spanner_instance.existing[0].id
}

output "registry_database_name" {
  description = "Name of the shared SpannerCG registry/catalog database."
  value       = var.registry_database_name
}

output "repo_databases" {
  description = "Map of `repoId => graph_database` for any repositories pre-provisioned via `var.repos`."
  value       = { for repo_id, db in google_spanner_database.repo_graph : repo_id => db.name }
}

output "ci_service_account_email" {
  description = "Email of the CI writer Service Account (null when `create_ci_service_account = false`)."
  value       = var.create_ci_service_account ? google_service_account.ci_writer[0].email : null
}

output "workload_identity_provider_name" {
  description = "Full Workload Identity Provider resource name (`projects/<number>/locations/global/workloadIdentityPools/<pool>/providers/<provider>`) for GitHub Actions `google-github-actions/auth` or GitLab CI."
  value       = var.enable_workload_identity_federation ? google_iam_workload_identity_pool_provider.ci[0].name : null
}

output "machine_config_json" {
  description = "Ready-to-write `~/.config/spannercg/config.json` payload matching `spannercg setup` / `spannercg connect`."
  value = jsonencode({
    backend          = "cloud"
    project          = var.project_id
    instance         = local.instance_name
    registryDatabase = var.registry_database_name
  })
}

output "ci_environment_variables" {
  description = "Environment variables consumed by `spannercg index` and `spannercg sync` (includes Spanner coordinates plus any configured `sync_*` tuning variables)."
  value       = local.ci_environment_variables
}

output "ci_sync_command" {
  description = "Ready-to-run `spannercg sync` CLI command reflecting configured `sync_ephemeral`, `sync_no_scip_guard`, `sync_verbose`, `sync_quiet`, and `sync_scip_paths` options."
  value       = local.ci_sync_command
}

output "managed_sync_job_name" {
  description = "Name of the managed Cloud Run v2 sync job (null when `enable_managed_sync_job = false`)."
  value       = var.enable_managed_sync_job ? google_cloud_run_v2_job.sync[0].name : null
}

output "managed_sync_job_execute_command" {
  description = "One-liner `gcloud` command to trigger an immediate on-demand `spannercg sync` execution on Cloud Run."
  value       = var.enable_managed_sync_job ? "gcloud run jobs execute ${google_cloud_run_v2_job.sync[0].name} --region=${var.sync_region} --project=${var.project_id}" : null
}

output "managed_sync_scheduler_name" {
  description = "Name of the Cloud Scheduler cron trigger for `spannercg sync` (null when disabled)."
  value       = var.enable_managed_sync_job && var.sync_enable_scheduler ? google_cloud_scheduler_job.sync[0].name : null
}

output "engineer_connect_instructions" {
  description = "Ready-to-share onboarding steps for engineers (granted `roles/spanner.databaseReader` via `reader_members`) running `spannercg connect`."
  value       = <<-EOT
    Run once on each engineer workstation (Node.js 22.16 or later):
      npm install -g ${var.sync_spannercg_package}
      gcloud auth login
      gcloud auth application-default login
      spannercg connect --project ${var.project_id} --instance ${local.instance_name} --registry-db ${var.registry_database_name}

    (`spannercg connect` checks for an active `gcloud auth login` account as
    well as Application Default Credentials, so both logins are required.)
  EOT
}
