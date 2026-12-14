# Copyright 2026 Google LLC
#
# Use of this source code is governed by an MIT-style
# license that can be found in the LICENSE file or at
# https://opensource.org/licenses/MIT.

output "project_id" {
  description = "Google Cloud project ID hosting the SpannerCG instance."
  value       = module.spannercg.project_id
}

output "instance_name" {
  description = "Cloud Spanner instance ID serving the shared codebase knowledge."
  value       = module.spannercg.instance_name
}

output "instance_id" {
  description = "Full Terraform resource ID of the Cloud Spanner instance."
  value       = module.spannercg.instance_id
}

output "registry_database_name" {
  description = "Name of the shared SpannerCG registry/catalog database."
  value       = module.spannercg.registry_database_name
}

output "repo_databases" {
  description = "Map of `repoId => graph_database` for repositories pre-provisioned via `var.repos`."
  value       = module.spannercg.repo_databases
}

output "ci_service_account_email" {
  description = "Email of the CI writer Service Account."
  value       = module.spannercg.ci_service_account_email
}

output "workload_identity_provider_name" {
  description = "Workload Identity Provider resource name for GitHub Actions / GitLab CI OIDC auth."
  value       = module.spannercg.workload_identity_provider_name
}

output "machine_config_json" {
  description = "JSON content for `~/.config/spannercg/config.json` matching `spannercg setup` / `spannercg connect`."
  value       = module.spannercg.machine_config_json
}

output "ci_environment_variables" {
  description = "Environment variables consumed by `spannercg index` and `spannercg sync` in CI (includes configured `sync_*` tuning settings)."
  value       = module.spannercg.ci_environment_variables
}

output "ci_sync_command" {
  description = "Ready-to-run `spannercg sync` CLI command reflecting configured `sync_*` flags."
  value       = module.spannercg.ci_sync_command
}

output "managed_sync_job_name" {
  description = "Name of the managed Cloud Run v2 sync job (null when disabled)."
  value       = module.spannercg.managed_sync_job_name
}

output "managed_sync_job_execute_command" {
  description = "One-liner `gcloud` command to trigger an immediate `spannercg sync` execution on Cloud Run."
  value       = module.spannercg.managed_sync_job_execute_command
}

output "managed_sync_scheduler_name" {
  description = "Name of the Cloud Scheduler cron trigger for `spannercg sync` (null when disabled)."
  value       = module.spannercg.managed_sync_scheduler_name
}

output "engineer_connect_instructions" {
  description = "Ready-to-share onboarding snippet for engineers running `spannercg connect`."
  value       = module.spannercg.engineer_connect_instructions
}
