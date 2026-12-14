# Copyright 2026 Google LLC
#
# Use of this source code is governed by an MIT-style
# license that can be found in the LICENSE file or at
# https://opensource.org/licenses/MIT.

# ------------------------------------------------------------------------------
# Project & Google Cloud APIs
# ------------------------------------------------------------------------------

variable "project_id" {
  description = "Google Cloud project ID hosting the shared SpannerCG backend."
  type        = string

  validation {
    condition     = can(regex("^[a-z][a-z0-9-]{4,28}[a-z0-9]$", var.project_id))
    error_message = "project_id must be a valid Google Cloud project ID (6-30 lowercase letters, digits, or hyphens)."
  }
}

variable "enable_apis" {
  description = "Enable required Google Cloud APIs (spanner.googleapis.com, plus IAM/STS APIs when CI service account or Workload Identity Federation is enabled)."
  type        = bool
  default     = true
}

# ------------------------------------------------------------------------------
# Cloud Spanner Instance (mirrors `spannercg setup` in dist/setup/wizard.js)
# ------------------------------------------------------------------------------

variable "create_instance" {
  description = "Create a new Cloud Spanner instance. Set to false to use an existing Enterprise/Enterprise Plus instance named `instance_name`."
  type        = bool
  default     = true
}

variable "instance_name" {
  description = "Cloud Spanner instance ID. Defaults to `spanner-code-knowledge` to match `spannercg setup`."
  type        = string
  default     = "spanner-code-knowledge"

  validation {
    condition     = can(regex("^[a-z][a-z0-9-]{0,61}[a-z0-9]$", var.instance_name))
    error_message = "instance_name must start with a lowercase letter, contain only lowercase letters, numbers, or hyphens, and be 2-63 characters."
  }
}

variable "region_config" {
  description = "Cloud Spanner instance configuration (e.g. `regional-us-central1`, `regional-europe-west1`, `nam3`). Matches `spannercg setup` default."
  type        = string
  default     = "regional-us-central1"

  validation {
    condition     = trimspace(var.region_config) != ""
    error_message = "region_config must not be empty."
  }
}

variable "instance_display_name" {
  description = "Human-readable display name for the Cloud Spanner instance (4-30 characters)."
  type        = string
  default     = "spannercg code knowledge"

  validation {
    condition     = length(var.instance_display_name) >= 4 && length(var.instance_display_name) <= 30
    error_message = "instance_display_name must be between 4 and 30 characters (Cloud Spanner API constraint)."
  }
}

variable "instance_edition" {
  description = "Cloud Spanner edition. Must be ENTERPRISE or ENTERPRISE_PLUS because SpannerCG relies on Spanner Property Graph (`CREATE PROPERTY GRAPH`) and full-text search indexes."
  type        = string
  default     = "ENTERPRISE"

  validation {
    condition     = contains(["ENTERPRISE", "ENTERPRISE_PLUS"], var.instance_edition)
    error_message = "instance_edition must be ENTERPRISE or ENTERPRISE_PLUS (SpannerCG requires Spanner Property Graph)."
  }
}

variable "enable_autoscaling" {
  description = "Enable Spanner managed autoscaling (recommended; matches `spannercg setup`). When false, `fixed_num_nodes` or `fixed_processing_units` is used."
  type        = bool
  default     = true
}

variable "autoscaling_min_nodes" {
  description = "Minimum node count when `enable_autoscaling = true` (matches `spannercg setup` default of 1 node). Ignored if `autoscaling_min_processing_units` and `autoscaling_max_processing_units` are set."
  type        = number
  default     = 1

  validation {
    condition     = var.autoscaling_min_nodes == null ? true : var.autoscaling_min_nodes >= 1
    error_message = "autoscaling_min_nodes must be >= 1 when set."
  }
}

variable "autoscaling_max_nodes" {
  description = "Maximum node count when `enable_autoscaling = true` (matches `spannercg setup` default of 3 nodes). Ignored if `autoscaling_min_processing_units` and `autoscaling_max_processing_units` are set."
  type        = number
  default     = 3

  validation {
    condition     = var.autoscaling_max_nodes == null ? true : var.autoscaling_max_nodes >= 1
    error_message = "autoscaling_max_nodes must be >= 1 when set."
  }
}

variable "autoscaling_min_processing_units" {
  description = "Optional autoscaling minimum in processing units, used instead of `autoscaling_min_nodes` (e.g. 1000). Spanner's managed autoscaler only accepts multiples of 1000 here; use `enable_autoscaling = false` with `fixed_processing_units` for sub-node (100-900 PU) instances. Must be paired with `autoscaling_max_processing_units`."
  type        = number
  default     = null

  validation {
    condition     = var.autoscaling_min_processing_units == null ? true : (var.autoscaling_min_processing_units >= 1000 && var.autoscaling_min_processing_units % 1000 == 0)
    error_message = "autoscaling_min_processing_units must be a multiple of 1000 (the managed autoscaler rejects sub-node limits); use fixed_processing_units for 100-900 PU instances."
  }
}

variable "autoscaling_max_processing_units" {
  description = "Optional autoscaling maximum in processing units, used instead of `autoscaling_max_nodes` (e.g. 3000; multiples of 1000). Must be paired with `autoscaling_min_processing_units`."
  type        = number
  default     = null

  validation {
    condition     = var.autoscaling_max_processing_units == null ? true : (var.autoscaling_max_processing_units >= 1000 && var.autoscaling_max_processing_units % 1000 == 0)
    error_message = "autoscaling_max_processing_units must be a multiple of 1000 (the managed autoscaler rejects sub-node limits)."
  }
}

variable "autoscaling_high_priority_cpu_percent" {
  description = "Autoscaling high-priority CPU target percentage (matches `gcloud.js` default of 65%)."
  type        = number
  default     = 65

  validation {
    condition     = var.autoscaling_high_priority_cpu_percent >= 10 && var.autoscaling_high_priority_cpu_percent <= 90
    error_message = "autoscaling_high_priority_cpu_percent must be between 10 and 90."
  }
}

variable "autoscaling_storage_percent" {
  description = "Autoscaling storage utilization target percentage (matches `gcloud.js` default of 95%)."
  type        = number
  default     = 95

  validation {
    condition     = var.autoscaling_storage_percent >= 10 && var.autoscaling_storage_percent <= 99
    error_message = "autoscaling_storage_percent must be between 10 and 99."
  }
}

variable "fixed_num_nodes" {
  description = "Fixed node count when `enable_autoscaling = false` and `fixed_processing_units` is null."
  type        = number
  default     = 1
}

variable "fixed_processing_units" {
  description = "Fixed processing units when `enable_autoscaling = false` (100-900 in steps of 100 for sub-node instances, then multiples of 1000). Overrides `fixed_num_nodes` when set."
  type        = number
  default     = null
}

variable "instance_labels" {
  description = "Labels applied to the Cloud Spanner instance (and the managed Cloud Run sync job). The default includes `goog-packaged-solution = \"spannercg\"`, the same label `spannercg setup` applies."
  type        = map(string)
  default = {
    app                    = "spannercg"
    managed_by             = "terraform"
    goog-packaged-solution = "spannercg"
  }
}

# ------------------------------------------------------------------------------
# Registry & Per-Repo Graph Databases
# ------------------------------------------------------------------------------

variable "create_registry_database" {
  description = "Create the shared SpannerCG registry/catalog database (`schema.registry.sql`)."
  type        = bool
  default     = true
}

variable "registry_database_name" {
  description = "Name of the shared registry/catalog database. Defaults to `codegraph-registry` (`REGISTRY_DEFAULT_DATABASE` in SpannerCG)."
  type        = string
  default     = "codegraph-registry"

  validation {
    condition     = can(regex("^[a-z][a-z0-9_-]{0,28}[a-z0-9]$", var.registry_database_name))
    error_message = "registry_database_name must be a valid Spanner database ID (2-30 chars, start with lowercase letter, end with letter/digit)."
  }
}

variable "repos" {
  description = <<-EOT
    Optional set of repository IDs (e.g. `["acme/payments-service", "acme/checkout-web"]`) whose `cg-*` graph databases
    should be pre-provisioned by Terraform with `schema.spanner.sql`.
    - Leave empty (`[]`) to let `spannercg index` create `cg-*` databases on demand (requires `roles/spanner.databaseAdmin` for writers).
    - Populate in strict IaC / least-privilege environments so CI writers only need `roles/spanner.databaseUser`.
  EOT
  type        = set(string)
  default     = []

  validation {
    condition     = alltrue([for r in var.repos : trimspace(r) != ""])
    error_message = "Every entry in `repos` must be a non-empty repoId string."
  }
}

variable "repo_database_overrides" {
  description = "Optional map of `repoId => database_id` overrides for repositories that should not use the default `cg-<slug>` name (e.g. two long repo IDs that truncate to the same 30-char ID). The managed sync job pins the override via `SPANNERCG_SPANNER_DATABASE`, which records it in the registry on the first run; a manual first `spannercg index` must do the same (see README)."
  type        = map(string)
  default     = {}

  validation {
    condition     = alltrue([for db in values(var.repo_database_overrides) : can(regex("^[a-z][a-z0-9_-]{0,28}[a-z0-9]$", db))])
    error_message = "Every database ID in `repo_database_overrides` must be a valid 2-30 character Spanner database ID."
  }
}

variable "version_retention_period" {
  description = "Point-in-time recovery (PITR) version retention period for Spanner databases (e.g. `1h`, `24h`, `7d`). Null uses Cloud Spanner's default (`1h`)."
  type        = string
  default     = null
}

variable "kms_key_name" {
  description = "Optional Cloud KMS CryptoKey resource name (`projects/.../locations/.../keyRings/.../cryptoKeys/...`) for Customer-Managed Encryption Keys (CMEK) on Spanner databases."
  type        = string
  default     = null
}

variable "deletion_protection" {
  description = "Deletion protection for the managed resources: Terraform-level `deletion_protection` on all managed Spanner databases and the Cloud Run sync job, plus API-level `enable_drop_protection` on the registry database, which also makes Spanner refuse to delete the instance while the registry exists. When false, `force_destroy` is set on the instance so its backups are deleted with it. To tear down: set false, apply, then destroy."
  type        = bool
  default     = true
}

# ------------------------------------------------------------------------------
# IAM Principals (The Two Roles: Engineers vs. Platform Writers / Admins)
# ------------------------------------------------------------------------------

variable "reader_members" {
  description = "IAM principals (e.g. `[\"group:engineering@acme.com\"]`) granted `roles/spanner.databaseReader` on the instance for `spannercg connect` and AI agent MCP queries."
  type        = set(string)
  default     = []
}

variable "writer_members" {
  description = "IAM principals (e.g. `[\"group:platform-writers@acme.com\"]`) granted `roles/spanner.databaseUser` (and `roles/spanner.databaseAdmin` when `grant_writer_database_admin = true`) on the instance."
  type        = set(string)
  default     = []
}

variable "grant_writer_database_admin" {
  description = "Also grant `writer_members` `roles/spanner.databaseAdmin` on the instance so `spannercg index` and `spannercg drop-repo` can create/drop `cg-*` databases dynamically. Set to `false` when pre-provisioning all `repos` via Terraform."
  type        = bool
  default     = true
}

variable "admin_members" {
  description = "IAM principals (e.g. `[\"group:platform-admins@acme.com\"]`) always granted both `roles/spanner.databaseAdmin` and `roles/spanner.databaseUser` on the instance."
  type        = set(string)
  default     = []
}

# ------------------------------------------------------------------------------
# CI Writer Service Account & Keyless Workload Identity Federation (WIF)
# ------------------------------------------------------------------------------

variable "create_ci_service_account" {
  description = "Create a dedicated Google Cloud Service Account for CI pipelines running `spannercg sync` / `spannercg index` (no static JSON keys are ever created)."
  type        = bool
  default     = true
}

variable "ci_service_account_id" {
  description = "Account ID (prefix before `@<project>.iam.gserviceaccount.com`) for the CI writer Service Account."
  type        = string
  default     = "spannercg-ci-writer"

  validation {
    condition     = can(regex("^[a-z][a-z0-9-]{4,28}[a-z0-9]$", var.ci_service_account_id))
    error_message = "ci_service_account_id must be 6-30 lowercase letters, digits, or hyphens, starting with a letter."
  }
}

variable "ci_service_account_display_name" {
  description = "Display name for the CI writer Service Account."
  type        = string
  default     = "SpannerCG CI Writer"
}

variable "grant_ci_database_admin" {
  description = "Grant the CI Service Account `roles/spanner.databaseAdmin` in addition to `roles/spanner.databaseUser`. Keep `true` if CI runs first-time `spannercg index` for new repos; set `false` for least-privilege when CI only runs `spannercg sync` or when `repos` are pre-provisioned by Terraform."
  type        = bool
  default     = true
}

variable "enable_workload_identity_federation" {
  description = "Create a Workload Identity Pool and OIDC Provider so GitHub Actions or GitLab CI can run `spannercg sync` without long-lived service account keys."
  type        = bool
  default     = false
}

variable "wif_pool_id" {
  description = "Workload Identity Pool ID (4-32 lowercase letters, digits, or hyphens)."
  type        = string
  default     = "spannercg-ci-pool"

  validation {
    condition     = can(regex("^[a-z0-9-]{4,32}$", var.wif_pool_id))
    error_message = "wif_pool_id must be 4-32 characters of lowercase letters, digits, or hyphens."
  }
}

variable "wif_provider_id" {
  description = "Workload Identity Pool OIDC Provider ID (4-32 lowercase letters, digits, or hyphens)."
  type        = string
  default     = "spannercg-oidc"

  validation {
    condition     = can(regex("^[a-z0-9-]{4,32}$", var.wif_provider_id))
    error_message = "wif_provider_id must be 4-32 characters of lowercase letters, digits, or hyphens."
  }
}

variable "wif_oidc_provider_type" {
  description = "OIDC CI provider preset: `github` (GitHub Actions), `gitlab` (GitLab CI), or `custom`."
  type        = string
  default     = "github"

  validation {
    condition     = contains(["github", "gitlab", "custom"], var.wif_oidc_provider_type)
    error_message = "wif_oidc_provider_type must be one of: github, gitlab, custom."
  }
}

variable "wif_issuer_uri" {
  description = "Optional OIDC issuer URI override (defaults to `https://token.actions.githubusercontent.com` for `github` and `https://gitlab.com` for `gitlab`; required for self-hosted GitLab or `custom`)."
  type        = string
  default     = null
}

variable "wif_allowed_audiences" {
  description = "Optional list of allowed OIDC `aud` claim values. When empty, Google Cloud accepts the Workload Identity Provider resource URI."
  type        = list(string)
  default     = []
}

variable "wif_github_org" {
  description = "GitHub organization or owner allowed to exchange OIDC tokens when `wif_oidc_provider_type = \"github\"` (e.g. `\"acme\"`)."
  type        = string
  default     = null
}

variable "wif_github_repos" {
  description = "Optional explicit set of `owner/repo` GitHub repositories allowed to impersonate the CI Service Account (e.g. `[\"acme/payments-service\"]`). Narrower than `wif_github_org`."
  type        = set(string)
  default     = []
}

variable "wif_gitlab_namespace" {
  description = "GitLab group path (top-level such as `\"acme\"`, or a subgroup such as `\"acme/platform\"`) whose projects, including those in nested subgroups, may exchange OIDC tokens when `wif_oidc_provider_type = \"gitlab\"`."
  type        = string
  default     = null
}

variable "wif_gitlab_projects" {
  description = "Optional explicit set of GitLab `group/project` paths allowed to impersonate the CI Service Account (e.g. `[\"acme/payments-service\"]`)."
  type        = set(string)
  default     = []
}

variable "wif_custom_attribute_mapping" {
  description = "Custom OIDC attribute mapping when `wif_oidc_provider_type = \"custom\"` (must include `google.subject`)."
  type        = map(string)
  default     = {}
}

variable "wif_custom_attribute_condition" {
  description = "Optional CEL `attribute_condition` override (required when `wif_oidc_provider_type = \"custom\"` to restrict token exchange)."
  type        = string
  default     = null
}

variable "wif_custom_principal_subjects" {
  description = "Principal suffixes under `principalSet://iam.googleapis.com/<pool_name>/` (e.g. `[\"attribute.repository/acme/app\"]`) granted `roles/iam.workloadIdentityUser` when `wif_oidc_provider_type = \"custom\"`."
  type        = set(string)
  default     = []
}

# ------------------------------------------------------------------------------
# `spannercg sync` Options, Performance Tuning & Managed GCP Sync Runner
# ------------------------------------------------------------------------------

variable "enable_sync_hydration_index" {
  description = "DEPRECATED, no effect. `idx_unresolved_file_path` on `unresolved_refs(file_path)` is part of the base graph schema (`schemas/schema.spanner.sql`), so every pre-provisioned `cg-*` database already has it. Kept only so existing tfvars keep working."
  type        = bool
  default     = false
}

variable "sync_ephemeral" {
  description = "Pass `--ephemeral` to `spannercg sync` (stateless incremental sync: hydrates changed file state from Spanner, pushes only the delta, and removes temporary scratch files)."
  type        = bool
  default     = true
}

variable "sync_no_scip_guard" {
  description = "Pass `--no-scip-guard` to `spannercg sync` to allow syncing without SCIP artifacts over a graph that previously had compiler-verified SCIP coverage."
  type        = bool
  default     = false
}

variable "sync_store_source" {
  description = "Store verbatim source code in Spanner on sync (`--store-source` when true, `--no-store-source` when false). Null leaves it to the CLI: the repo's committed `spannercg.json` `storeSource`, else the CLI default (not stored). Can be overridden per `sync_targets` entry with `store_source`."
  type        = bool
  default     = null
}

variable "sync_verbose" {
  description = "Pass `--verbose` (`SPANNERCG_VERBOSE=1`) to `spannercg sync` for per-stage hydration and push timing breakdowns."
  type        = bool
  default     = false
}

variable "sync_quiet" {
  description = "Pass `--quiet` to `spannercg sync` to suppress progress output."
  type        = bool
  default     = false
}

variable "sync_scip_paths" {
  description = "Default relative `--scip` artifact file or directory paths within a repository checkout (e.g. `[\"ci-artifacts/index.scip\"]`)."
  type        = list(string)
  default     = []
}

variable "sync_push_workers" {
  description = "Optional `SPANNERCG_PUSH_WORKERS` override (1-64) pinning the worker process count during Spanner pushes. Null lets SpannerCG auto-size from row count and CPU cores."
  type        = number
  default     = null

  validation {
    condition     = var.sync_push_workers == null ? true : (var.sync_push_workers >= 1 && var.sync_push_workers <= 64)
    error_message = "sync_push_workers must be between 1 and 64 when set."
  }
}

variable "sync_push_max_workers" {
  description = "Optional `SPANNERCG_PUSH_MAX_WORKERS` cap on auto-sized push workers (CLI default is 16)."
  type        = number
  default     = null

  validation {
    condition     = var.sync_push_max_workers == null ? true : (var.sync_push_max_workers >= 1 && var.sync_push_max_workers <= 64)
    error_message = "sync_push_max_workers must be between 1 and 64 when set."
  }
}

variable "sync_batchwrite_concurrency" {
  description = "Optional `SPANNERCG_BATCHWRITE_CONCURRENCY` per-worker BatchWrite RPC concurrency (CLI default is 32)."
  type        = number
  default     = null

  validation {
    condition     = var.sync_batchwrite_concurrency == null ? true : var.sync_batchwrite_concurrency >= 1
    error_message = "sync_batchwrite_concurrency must be >= 1 when set."
  }
}

variable "sync_hydrate_read_concurrency" {
  description = "Optional `SPANNERCG_HYDRATE_READ_CONCURRENCY` limit for concurrent Spanner reads during stateless `--ephemeral` sync hydration."
  type        = number
  default     = null

  validation {
    condition     = var.sync_hydrate_read_concurrency == null ? true : var.sync_hydrate_read_concurrency >= 1
    error_message = "sync_hydrate_read_concurrency must be >= 1 when set."
  }
}

variable "sync_write_deadline_ms" {
  description = "Optional `SPANNERCG_WRITE_DEADLINE_MS` gRPC Commit/BatchWrite deadline in milliseconds (CLI default is 120000)."
  type        = number
  default     = null

  validation {
    condition     = var.sync_write_deadline_ms == null ? true : var.sync_write_deadline_ms >= 1000
    error_message = "sync_write_deadline_ms must be >= 1000 when set."
  }
}

variable "enable_managed_sync_job" {
  description = "Provision a serverless Cloud Run v2 Job (running as `ci_writer`) and optional Cloud Scheduler cron trigger to execute `spannercg sync` automatically inside Google Cloud."
  type        = bool
  default     = false
}

variable "sync_job_name" {
  description = "Name of the Cloud Run v2 Job when `enable_managed_sync_job = true`."
  type        = string
  default     = "spannercg-sync"

  validation {
    condition     = can(regex("^[a-z][a-z0-9-]{0,48}[a-z0-9]$", var.sync_job_name))
    error_message = "sync_job_name must be 2-50 lowercase letters, digits, or hyphens, starting with a letter."
  }
}

variable "sync_region" {
  description = "Google Cloud region for the Cloud Run v2 sync job and Cloud Scheduler trigger (e.g. `us-central1`)."
  type        = string
  default     = "us-central1"

  validation {
    condition     = trimspace(var.sync_region) != ""
    error_message = "sync_region must not be empty."
  }
}

variable "sync_targets" {
  description = <<-EOT
    List of repositories synced in parallel (one Cloud Run task per entry) when `enable_managed_sync_job = true`.
    `git_url` must be an `https://` repository URL without embedded credentials (use `sync_git_token_secret_id` for private repos).
  EOT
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

  validation {
    condition = alltrue([
      for t in var.sync_targets :
      trimspace(t.repo_id) != "" &&
      can(regex("^https://[^/@\\s]+/.+", t.git_url))
    ])
    error_message = "Each entry in `sync_targets` must have a non-empty `repo_id` and an `https://` `git_url` with no embedded credentials."
  }

  validation {
    condition     = length(distinct([for t in var.sync_targets : t.repo_id])) == length(var.sync_targets)
    error_message = "Each `repo_id` may appear only once in `sync_targets` (parallel tasks for the same repo would contend for its single writer claim on every run)."
  }
}

variable "sync_container_image" {
  description = "Container image for the Cloud Run v2 sync job. Defaults to `docker.io/library/node:22-bookworm` (Cloud Run Direct Docker Hub image with Node 22 LTS and `git`). Use a custom Artifact Registry image with `sync_install_cli_at_runtime = false` for air-gapped or pre-baked SCIP compiler toolchains."
  type        = string
  default     = "docker.io/library/node:22-bookworm"
}

variable "sync_install_cli_at_runtime" {
  description = "Install `<sync_spannercg_package>@<sync_spannercg_version>` via npm at task startup. Set to `false` when `sync_container_image` already has `spannercg` pre-installed."
  type        = bool
  default     = true
}

variable "sync_spannercg_package" {
  description = "npm package installed when `sync_install_cli_at_runtime = true`. Official releases are published as `@google-cloud/spannercg`; the legacy unscoped `spannercg` package (0.1.6 and earlier) expects different environment variables and is not supported."
  type        = string
  default     = "@google-cloud/spannercg"

  validation {
    condition     = can(regex("^(@[a-z0-9][a-z0-9._-]*/)?[a-z0-9][a-z0-9._-]*$", var.sync_spannercg_package))
    error_message = "sync_spannercg_package must be a valid npm package name (e.g. `@google-cloud/spannercg`)."
  }
}

variable "sync_spannercg_version" {
  description = "Exact `sync_spannercg_package` version installed when `sync_install_cli_at_runtime = true` (0.1.17 or later). Do not change this on a deployment that already holds graphs without re-publishing them (see README: Upgrading the CLI version)."
  type        = string
  default     = "0.1.18"

  validation {
    condition     = can(regex("^[0-9]+\\.[0-9]+\\.[0-9]+(-[0-9A-Za-z.-]+)?$", var.sync_spannercg_version))
    error_message = "sync_spannercg_version must be an exact semantic version (e.g. `0.1.18`)."
  }
}

variable "sync_cpu" {
  description = "vCPU limit per Cloud Run sync task (e.g. `\"2\"`, `\"4\"`, `\"8\"`)."
  type        = string
  default     = "2"
}

variable "sync_memory" {
  description = "Memory limit per Cloud Run sync task (e.g. `\"2Gi\"`, `\"4Gi\"`, `\"8Gi\"`)."
  type        = string
  default     = "4Gi"
}

variable "sync_timeout_seconds" {
  description = "Maximum execution timeout in seconds per Cloud Run sync task (10 to 86400)."
  type        = number
  default     = 1800

  validation {
    condition     = var.sync_timeout_seconds >= 10 && var.sync_timeout_seconds <= 86400
    error_message = "sync_timeout_seconds must be between 10 and 86400 (24 hours)."
  }
}

variable "sync_max_retries" {
  description = "Maximum retry attempts per failed Cloud Run sync task."
  type        = number
  default     = 1

  validation {
    condition     = var.sync_max_retries >= 0 && var.sync_max_retries <= 10
    error_message = "sync_max_retries must be between 0 and 10."
  }
}

variable "sync_git_token_secret_id" {
  description = "Optional Secret Manager secret ID (e.g. `\"github-readonly-pat\"` or `\"projects/.../secrets/github-readonly-pat\"`) holding an HTTPS Git token for cloning private repositories in the managed sync job."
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
  description = "Optional VPC network name/ID for Direct VPC Egress from the Cloud Run sync job (e.g. for private Git hosts or VPC-SC)."
  type        = string
  default     = null
}

variable "sync_vpc_subnetwork" {
  description = "Optional VPC subnetwork name/ID for Direct VPC Egress from the Cloud Run sync job."
  type        = string
  default     = null
}

variable "sync_vpc_egress" {
  description = "Direct VPC Egress routing mode (`PRIVATE_RANGES_ONLY` or `ALL_TRAFFIC`) when `sync_vpc_network` or `sync_vpc_subnetwork` is set."
  type        = string
  default     = "PRIVATE_RANGES_ONLY"

  validation {
    condition     = contains(["PRIVATE_RANGES_ONLY", "ALL_TRAFFIC"], var.sync_vpc_egress)
    error_message = "sync_vpc_egress must be PRIVATE_RANGES_ONLY or ALL_TRAFFIC."
  }
}

variable "sync_enable_scheduler" {
  description = "Create a Cloud Scheduler cron job to trigger `google_cloud_run_v2_job.sync` automatically on `sync_schedule`."
  type        = bool
  default     = true
}

variable "sync_schedule" {
  description = "5-field cron expression for periodic `spannercg sync` execution (default: every 30 minutes)."
  type        = string
  default     = "*/30 * * * *"
}

variable "sync_schedule_time_zone" {
  description = "IANA time zone for `sync_schedule` (e.g. `\"Etc/UTC\"`, `\"America/Chicago\"`)."
  type        = string
  default     = "Etc/UTC"
}
