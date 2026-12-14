# Copyright 2026 Google LLC
#
# Use of this source code is governed by an MIT-style
# license that can be found in the LICENSE file or at
# https://opensource.org/licenses/MIT.

module "spannercg" {
  source = "./modules/spannercg"

  project_id  = var.project_id
  enable_apis = var.enable_apis

  # Spanner Instance
  create_instance                       = var.create_instance
  instance_name                         = var.instance_name
  region_config                         = var.region_config
  instance_display_name                 = var.instance_display_name
  instance_edition                      = var.instance_edition
  enable_autoscaling                    = var.enable_autoscaling
  autoscaling_min_nodes                 = var.autoscaling_min_nodes
  autoscaling_max_nodes                 = var.autoscaling_max_nodes
  autoscaling_min_processing_units      = var.autoscaling_min_processing_units
  autoscaling_max_processing_units      = var.autoscaling_max_processing_units
  autoscaling_high_priority_cpu_percent = var.autoscaling_high_priority_cpu_percent
  autoscaling_storage_percent           = var.autoscaling_storage_percent
  fixed_num_nodes                       = var.fixed_num_nodes
  fixed_processing_units                = var.fixed_processing_units
  instance_labels                       = var.instance_labels

  # Registry & Per-Repo Graph Databases
  create_registry_database    = var.create_registry_database
  registry_database_name      = var.registry_database_name
  repos                       = var.repos
  repo_database_overrides     = var.repo_database_overrides
  enable_sync_hydration_index = var.enable_sync_hydration_index
  version_retention_period    = var.version_retention_period
  kms_key_name                = var.kms_key_name
  deletion_protection         = var.deletion_protection

  # IAM Principals
  reader_members              = var.reader_members
  writer_members              = var.writer_members
  grant_writer_database_admin = var.grant_writer_database_admin
  admin_members               = var.admin_members

  # CI Service Account & Keyless OIDC (Workload Identity Federation)
  create_ci_service_account           = var.create_ci_service_account
  ci_service_account_id               = var.ci_service_account_id
  ci_service_account_display_name     = var.ci_service_account_display_name
  grant_ci_database_admin             = var.grant_ci_database_admin
  enable_workload_identity_federation = var.enable_workload_identity_federation
  wif_pool_id                         = var.wif_pool_id
  wif_provider_id                     = var.wif_provider_id
  wif_oidc_provider_type              = var.wif_oidc_provider_type
  wif_issuer_uri                      = var.wif_issuer_uri
  wif_allowed_audiences               = var.wif_allowed_audiences
  wif_github_org                      = var.wif_github_org
  wif_github_repos                    = var.wif_github_repos
  wif_gitlab_namespace                = var.wif_gitlab_namespace
  wif_gitlab_projects                 = var.wif_gitlab_projects
  wif_custom_attribute_mapping        = var.wif_custom_attribute_mapping
  wif_custom_attribute_condition      = var.wif_custom_attribute_condition
  wif_custom_principal_subjects       = var.wif_custom_principal_subjects

  # `spannercg sync` Options, Tuning & Managed Cloud Run Sync Runner
  sync_ephemeral                = var.sync_ephemeral
  sync_no_scip_guard            = var.sync_no_scip_guard
  sync_store_source             = var.sync_store_source
  sync_verbose                  = var.sync_verbose
  sync_quiet                    = var.sync_quiet
  sync_scip_paths               = var.sync_scip_paths
  sync_push_workers             = var.sync_push_workers
  sync_push_max_workers         = var.sync_push_max_workers
  sync_batchwrite_concurrency   = var.sync_batchwrite_concurrency
  sync_hydrate_read_concurrency = var.sync_hydrate_read_concurrency
  sync_write_deadline_ms        = var.sync_write_deadline_ms
  enable_managed_sync_job       = var.enable_managed_sync_job
  sync_job_name                 = var.sync_job_name
  sync_region                   = var.sync_region
  sync_targets                  = var.sync_targets
  sync_container_image          = var.sync_container_image
  sync_install_cli_at_runtime   = var.sync_install_cli_at_runtime
  sync_spannercg_package        = var.sync_spannercg_package
  sync_spannercg_version        = var.sync_spannercg_version
  sync_cpu                      = var.sync_cpu
  sync_memory                   = var.sync_memory
  sync_timeout_seconds          = var.sync_timeout_seconds
  sync_max_retries              = var.sync_max_retries
  sync_git_token_secret_id      = var.sync_git_token_secret_id
  sync_git_token_secret_version = var.sync_git_token_secret_version
  sync_git_auth_host            = var.sync_git_auth_host
  sync_git_token_username       = var.sync_git_token_username
  sync_npm_registry             = var.sync_npm_registry
  sync_vpc_network              = var.sync_vpc_network
  sync_vpc_subnetwork           = var.sync_vpc_subnetwork
  sync_vpc_egress               = var.sync_vpc_egress
  sync_enable_scheduler         = var.sync_enable_scheduler
  sync_schedule                 = var.sync_schedule
  sync_schedule_time_zone       = var.sync_schedule_time_zone
}
