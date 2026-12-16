# Copyright 2026 Google LLC
#
# Use of this source code is governed by an MIT-style
# license that can be found in the LICENSE file or at
# https://opensource.org/licenses/MIT.

variable "project_id" {
  description = "Google Cloud project ID hosting the shared SpannerCG backend."
  type        = string
}

variable "enable_apis" {
  description = "Enable required Google Cloud APIs (`spanner.googleapis.com`, plus IAM/STS APIs as needed)."
  type        = bool
  default     = true
}

variable "create_instance" {
  description = "Create a new Cloud Spanner Enterprise instance (`true`) or attach to an existing one (`false`)."
  type        = bool
  default     = true
}

variable "instance_name" {
  description = "Cloud Spanner instance ID (matches `spannercg setup` default)."
  type        = string
  default     = "spanner-code-knowledge"
}

variable "region_config" {
  description = "Cloud Spanner instance region/multi-region configuration (matches `spannercg setup` default)."
  type        = string
  default     = "regional-us-central1"
}

variable "instance_display_name" {
  description = "Display name for the Cloud Spanner instance (4-30 characters)."
  type        = string
  default     = "spannercg code knowledge"
}

variable "instance_edition" {
  description = "Cloud Spanner edition (`ENTERPRISE` or `ENTERPRISE_PLUS`)."
  type        = string
  default     = "ENTERPRISE"
}

variable "enable_autoscaling" {
  description = "Enable Spanner managed autoscaling (1-3 nodes by default, matching `spannercg setup`)."
  type        = bool
  default     = true
}

variable "autoscaling_min_nodes" {
  description = "Minimum node count when `enable_autoscaling = true`."
  type        = number
  default     = 1
}

variable "autoscaling_max_nodes" {
  description = "Maximum node count when `enable_autoscaling = true`."
  type        = number
  default     = 3
}

variable "autoscaling_min_processing_units" {
  description = "Optional autoscaling minimum in processing units instead of nodes (multiples of 1000; set alongside `autoscaling_max_processing_units`)."
  type        = number
  default     = null
}

variable "autoscaling_max_processing_units" {
  description = "Optional autoscaling maximum in processing units (multiples of 1000)."
  type        = number
  default     = null
}

variable "autoscaling_high_priority_cpu_percent" {
  description = "High-priority CPU target percentage for autoscaling (default 65%)."
  type        = number
  default     = 65
}

variable "autoscaling_storage_percent" {
  description = "Storage utilization target percentage for autoscaling (default 95%)."
  type        = number
  default     = 95
}

variable "fixed_num_nodes" {
  description = "Fixed node count when `enable_autoscaling = false` and `fixed_processing_units` is null."
  type        = number
  default     = 1
}

variable "fixed_processing_units" {
  description = "Fixed processing units when `enable_autoscaling = false` (100-900 in steps of 100, then multiples of 1000)."
  type        = number
  default     = null
}

variable "instance_labels" {
  description = "Labels applied to the Cloud Spanner instance (and the managed Cloud Run sync job). Includes `goog-packaged-solution = \"spannercg\"` like `spannercg setup`."
  type        = map(string)
  default = {
    app                    = "spannercg"
    managed_by             = "terraform"
    goog-packaged-solution = "spannercg"
  }
}

variable "create_registry_database" {
  description = "Create the shared `codegraph-registry` catalog database (`schema.registry.sql`)."
  type        = bool
  default     = true
}

variable "registry_database_name" {
  description = "Name of the shared registry/catalog database."
  type        = string
  default     = "codegraph-registry"
}

variable "repos" {
  description = "Optional set of `repoId`s (e.g. `[\"acme/payments-service\"]`) to pre-provision `cg-*` graph databases with `schema.spanner.sql`."
  type        = set(string)
  default     = []
}

variable "repo_database_overrides" {
  description = "Optional map of `repoId => database_id` overrides (e.g. to disambiguate 30-char truncations). Pinned by the managed sync job via `SPANNERCG_SPANNER_DATABASE`; see README for the first manual `spannercg index`."
  type        = map(string)
  default     = {}
}

variable "version_retention_period" {
  description = "Point-in-time recovery retention period for Spanner databases (e.g. `24h`, `7d`)."
  type        = string
  default     = null
}

variable "kms_key_name" {
  description = "Optional Cloud KMS CryptoKey resource ID for CMEK database encryption."
  type        = string
  default     = null
}

variable "deletion_protection" {
  description = "Terraform-level deletion protection for the managed Spanner databases and Cloud Run job, plus API-level drop protection on the registry database (which also blocks deleting the instance). Set false and apply before `terraform destroy`."
  type        = bool
  default     = true
}

variable "reader_members" {
  description = "Engineer IAM principals (e.g. `[\"group:engineering@acme.com\"]`) granted `roles/spanner.databaseReader` on the instance."
  type        = set(string)
  default     = []
}

variable "writer_members" {
  description = "Platform writer IAM principals granted `roles/spanner.databaseUser` (and `databaseAdmin` when `grant_writer_database_admin = true`)."
  type        = set(string)
  default     = []
}

variable "grant_writer_database_admin" {
  description = "Grant `writer_members` `roles/spanner.databaseAdmin` so `spannercg index` / `spannercg drop-repo` can create/drop `cg-*` databases dynamically."
  type        = bool
  default     = true
}

variable "admin_members" {
  description = "Platform admin IAM principals granted both `roles/spanner.databaseAdmin` and `roles/spanner.databaseUser`."
  type        = set(string)
  default     = []
}

variable "create_ci_service_account" {
  description = "Create a keyless CI writer Service Account for `spannercg sync` / `spannercg index`."
  type        = bool
  default     = true
}

variable "ci_service_account_id" {
  description = "Account ID for the CI writer Service Account."
  type        = string
  default     = "spannercg-ci-writer"
}

variable "ci_service_account_display_name" {
  description = "Display name for the CI writer Service Account."
  type        = string
  default     = "SpannerCG CI Writer"
}

variable "grant_ci_database_admin" {
  description = "Grant the CI Service Account `roles/spanner.databaseAdmin` (keep `true` if CI onboards new repos with `spannercg index`; set `false` when CI only runs `spannercg sync` or when all `repos` are declared in Terraform)."
  type        = bool
  default     = true
}

variable "enable_workload_identity_federation" {
  description = "Create a Workload Identity Pool & OIDC Provider for keyless GitHub Actions or GitLab CI sync."
  type        = bool
  default     = false
}

variable "wif_pool_id" {
  description = "Workload Identity Pool ID."
  type        = string
  default     = "spannercg-ci-pool"
}

variable "wif_provider_id" {
  description = "Workload Identity Pool OIDC Provider ID."
  type        = string
  default     = "spannercg-oidc"
}

variable "wif_oidc_provider_type" {
  description = "OIDC CI provider type (`github`, `gitlab`, or `custom`)."
  type        = string
  default     = "github"
}

variable "wif_issuer_uri" {
  description = "Optional OIDC issuer URI override."
  type        = string
  default     = null
}

variable "wif_allowed_audiences" {
  description = "Optional list of allowed OIDC `aud` claim values."
  type        = list(string)
  default     = []
}

variable "wif_github_org" {
  description = "GitHub organization/owner allowed to authenticate via OIDC when `wif_oidc_provider_type = \"github\"`."
  type        = string
  default     = null
}

variable "wif_github_repos" {
  description = "Optional narrower set of `owner/repo` GitHub repositories allowed to authenticate via OIDC."
  type        = set(string)
  default     = []
}

variable "wif_gitlab_namespace" {
  description = "GitLab group path (top-level or subgroup, e.g. `\"acme\"` or `\"acme/platform\"`) allowed to authenticate via OIDC when `wif_oidc_provider_type = \"gitlab\"`."
  type        = string
  default     = null
}

variable "wif_gitlab_projects" {
  description = "Optional narrower set of GitLab `group/project` paths allowed to authenticate via OIDC."
  type        = set(string)
  default     = []
}

variable "wif_custom_attribute_mapping" {
  description = "Custom OIDC attribute mapping when `wif_oidc_provider_type = \"custom\"`."
  type        = map(string)
  default     = {}
}

variable "wif_custom_attribute_condition" {
  description = "Optional CEL `attribute_condition` override."
  type        = string
  default     = null
}

variable "wif_custom_principal_subjects" {
  description = "Custom principal suffixes under `principalSet://iam.googleapis.com/<pool_name>/` when `wif_oidc_provider_type = \"custom\"`."
  type        = set(string)
  default     = []
}

# ------------------------------------------------------------------------------
# `spannercg sync` Options, Performance Tuning & Managed GCP Sync Runner
# ------------------------------------------------------------------------------

variable "enable_sync_hydration_index" {
  description = "DEPRECATED, no effect. `idx_unresolved_file_path` is part of the base graph schema."
  type        = bool
  default     = false
}

variable "sync_ephemeral" {
  description = "Pass `--ephemeral` to `spannercg sync` (stateless incremental sync hydrated from Spanner)."
  type        = bool
  default     = true
}

variable "sync_no_scip_guard" {
  description = "Pass `--no-scip-guard` to `spannercg sync` when syncing without SCIP artifacts over a previously SCIP-verified graph."
  type        = bool
  default     = false
}

variable "sync_store_source" {
  description = "Pass `--store-source` (true) or `--no-store-source` (false) to `spannercg sync`; null leaves it to the repo's `spannercg.json` / CLI default."
  type        = bool
  default     = null
}

variable "sync_verbose" {
  description = "Pass `--verbose` (`SPANNERCG_VERBOSE=1`) to `spannercg sync` for per-stage timing logs."
  type        = bool
  default     = false
}

variable "sync_quiet" {
  description = "Pass `--quiet` to `spannercg sync`."
  type        = bool
  default     = false
}

variable "sync_scip_paths" {
  description = "Default relative `--scip` artifact paths within a repo checkout."
  type        = list(string)
  default     = []
}

variable "sync_push_workers" {
  description = "Optional `SPANNERCG_PUSH_WORKERS` override (1-64). Null auto-sizes from row count and CPU cores."
  type        = number
  default     = null
}

variable "sync_push_max_workers" {
  description = "Optional `SPANNERCG_PUSH_MAX_WORKERS` cap on auto-sized push workers."
  type        = number
  default     = null
}

variable "sync_batchwrite_concurrency" {
  description = "Optional `SPANNERCG_BATCHWRITE_CONCURRENCY` per-worker BatchWrite RPC concurrency."
  type        = number
  default     = null
}

variable "sync_hydrate_read_concurrency" {
  description = "Optional `SPANNERCG_HYDRATE_READ_CONCURRENCY` limit for stateless `--ephemeral` sync reads."
  type        = number
  default     = null
}

variable "sync_write_deadline_ms" {
  description = "Optional `SPANNERCG_WRITE_DEADLINE_MS` gRPC write deadline in milliseconds."
  type        = number
  default     = null
}

variable "enable_managed_sync_job" {
  description = "Provision a Cloud Run v2 Job and optional Cloud Scheduler cron job to run `spannercg sync` inside GCP."
  type        = bool
  default     = false
}

variable "sync_job_name" {
  description = "Name of the managed Cloud Run v2 sync job."
  type        = string
  default     = "spannercg-sync"
}

variable "sync_region" {
  description = "Google Cloud region for the Cloud Run v2 sync job and Cloud Scheduler trigger."
  type        = string
  default     = "us-central1"
}

variable "sync_targets" {
  description = "Repositories synced in parallel (one Cloud Run task per repo) when `enable_managed_sync_job = true`."
  type = list(object({
    repo_id             = string
    git_url             = string
    branch              = optional(string, "main")
    scip_paths          = optional(list(string))
    no_scip_guard       = optional(bool)
    scip_generator_args = optional(list(string), [])
    store_source        = optional(bool)
  }))
  default = []
}

variable "sync_container_image" {
  description = "Container image for the Cloud Run v2 sync job (`docker.io/library/node:22-bookworm` by default, or custom Artifact Registry image)."
  type        = string
  default     = "docker.io/library/node:22-bookworm"
}

variable "sync_install_cli_at_runtime" {
  description = "Install `<sync_spannercg_package>@<sync_spannercg_version>` at task startup (`false` when pre-baked in `sync_container_image`)."
  type        = bool
  default     = true
}

variable "sync_spannercg_package" {
  description = "npm package installed when `sync_install_cli_at_runtime = true` (official releases: `@google-cloud/spannercg`)."
  type        = string
  default     = "@google-cloud/spannercg"
}

variable "sync_spannercg_version" {
  description = "Exact `sync_spannercg_package` version installed when `sync_install_cli_at_runtime = true` (0.1.17 or later; re-publish graphs after changing it)."
  type        = string
  default     = "0.1.19"
}

variable "sync_cpu" {
  description = "vCPU limit per Cloud Run sync task."
  type        = string
  default     = "2"
}

variable "sync_memory" {
  description = "Memory limit per Cloud Run sync task."
  type        = string
  default     = "4Gi"
}

variable "sync_timeout_seconds" {
  description = "Maximum timeout in seconds per Cloud Run sync task."
  type        = number
  default     = 1800
}

variable "sync_max_retries" {
  description = "Maximum retries per failed Cloud Run sync task."
  type        = number
  default     = 1
}

variable "sync_git_token_secret_id" {
  description = "Optional Secret Manager secret ID holding an HTTPS Git token for cloning private repositories."
  type        = string
  default     = null
}

variable "sync_git_token_secret_version" {
  description = "Secret Manager secret version for `sync_git_token_secret_id`."
  type        = string
  default     = "latest"
}

variable "sync_git_auth_host" {
  description = "Git HTTPS hostname paired with `sync_git_token_secret_id` (e.g. `\"github.com\"` or `\"gitlab.com\"`)."
  type        = string
  default     = "github.com"
}

variable "sync_git_token_username" {
  description = "HTTP Basic username paired with `sync_git_token_secret_id` (`\"x-access-token\"` for GitHub, `\"oauth2\"` for GitLab)."
  type        = string
  default     = "x-access-token"
}

variable "sync_npm_registry" {
  description = "Optional custom npm registry URL (e.g. corporate Artifactory / Artifact Registry mirror) used when `sync_install_cli_at_runtime = true`."
  type        = string
  default     = null
}

variable "sync_vpc_network" {
  description = "Optional VPC network for Direct VPC Egress from the Cloud Run sync job."
  type        = string
  default     = null
}

variable "sync_vpc_subnetwork" {
  description = "Optional VPC subnetwork for Direct VPC Egress from the Cloud Run sync job."
  type        = string
  default     = null
}

variable "sync_vpc_egress" {
  description = "Direct VPC Egress routing mode (`PRIVATE_RANGES_ONLY` or `ALL_TRAFFIC`) when VPC egress is configured."
  type        = string
  default     = "PRIVATE_RANGES_ONLY"
}

variable "sync_enable_scheduler" {
  description = "Create a Cloud Scheduler cron job to trigger `google_cloud_run_v2_job.sync` on `sync_schedule`."
  type        = bool
  default     = true
}

variable "sync_schedule" {
  description = "5-field cron schedule for periodic `spannercg sync` execution."
  type        = string
  default     = "*/30 * * * *"
}

variable "sync_schedule_time_zone" {
  description = "IANA time zone for `sync_schedule`."
  type        = string
  default     = "Etc/UTC"
}
