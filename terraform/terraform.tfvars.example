# Copyright 2026 Google LLC
#
# Use of this source code is governed by an MIT-style
# license that can be found in the LICENSE file or at
# https://opensource.org/licenses/MIT.

# ==============================================================================
# SpannerCG Terraform Configuration Example
# Copy to `terraform.tfvars` and customize for your organization:
#   cp terraform.tfvars.example terraform.tfvars
# ==============================================================================

project_id = "acme-prod"

# ------------------------------------------------------------------------------
# 1. Spanner Instance (matches `spannercg setup` defaults)
# ------------------------------------------------------------------------------
create_instance       = true
instance_name         = "spanner-code-knowledge"
region_config         = "regional-us-central1"
instance_edition      = "ENTERPRISE" # Required for Spanner Property Graph
enable_autoscaling    = true
autoscaling_min_nodes = 1
autoscaling_max_nodes = 3

# Registry database (`codegraph-registry` matches the CLI default)
registry_database_name = "codegraph-registry"
deletion_protection    = true

# ------------------------------------------------------------------------------
# 2. IAM: Engineers (Read-Only) & Platform Team (Writers / Admins)
# ------------------------------------------------------------------------------
reader_members = [
  "group:engineering@acme.com",
]

writer_members = [
  "group:platform-team@acme.com",
]

# ------------------------------------------------------------------------------
# 3. Repo Database Provisioning Mode & Stateless Sync Index Tuning
# ------------------------------------------------------------------------------
# Mode A (Default — Dynamic CLI onboarding):
#   Leave `repos = []` and `grant_writer_database_admin = true` /
#   `grant_ci_database_admin = true` so `spannercg index` creates `cg-<repo>`
#   databases automatically.
#
# Mode B (Strict IaC / Least-Privilege — Zero runtime `databaseAdmin` for CI):
#   Uncomment `repos` below to pre-create each repo's `cg-*` database with
#   `schema.spanner.sql`, and set `grant_ci_database_admin = false`.
#
# repos = [
#   "acme/payments-service",
#   "acme/checkout-web",
#   "acme/inventory",
# ]
# grant_ci_database_admin     = false

# ------------------------------------------------------------------------------
# 4. Keyless CI Sync (Workload Identity Federation for GitHub Actions / GitLab)
# ------------------------------------------------------------------------------
create_ci_service_account           = true
ci_service_account_id               = "spannercg-ci-writer"
enable_workload_identity_federation = false

# Uncomment to enable keyless GitHub Actions OIDC authentication:
# enable_workload_identity_federation = true
# wif_oidc_provider_type              = "github"
# wif_github_org                      = "acme"
# wif_github_repos = [
#   "acme/payments-service",
#   "acme/checkout-web",
# ]

# ------------------------------------------------------------------------------
# 5. `spannercg sync` Options & Optional Managed GCP Sync Runner
# ------------------------------------------------------------------------------
sync_ephemeral     = true  # Stateless `--ephemeral` incremental sync
sync_no_scip_guard = false # Set true if syncing without SCIP over SCIP-covered repos
sync_verbose       = false # Set true for `[hydrate-timing]` / `[push-timing]` logs

# Optional push/hydrate concurrency tuning (null = SpannerCG auto-sizing):
# sync_push_workers             = 8
# sync_batchwrite_concurrency   = 32
# sync_hydrate_read_concurrency = 16

# Uncomment to deploy a serverless Cloud Run v2 Job + Cloud Scheduler cron
# that runs `spannercg sync` in parallel (1 container task per repo):
# enable_managed_sync_job = true
# sync_region             = "us-central1"
# sync_schedule           = "*/30 * * * *"
# sync_git_token_secret_id = "github-readonly-pat" # Secret Manager ID for private repos
# sync_spannercg_package  = "@google-cloud/spannercg" # npm package installed per task
# sync_spannercg_version  = "0.1.19"                  # 0.1.17+; re-publish repos after changing (README)
# sync_targets = [
#   {
#     repo_id       = "acme/payments-service"
#     git_url       = "https://github.com/acme/payments-service.git"
#     branch        = "main"
#     no_scip_guard = true
#   },
#   {
#     repo_id             = "acme/checkout-web"
#     git_url             = "https://github.com/acme/checkout-web.git"
#     branch              = "main"
#     # Requires a custom `sync_container_image` with scip-typescript (and the
#     # repo's build dependencies) baked in; the default node image has neither.
#     scip_generator_args = ["scip-typescript", "index", "--output", "index.scip"]
#     scip_paths          = ["index.scip"]
#   },
# ]
