# Copyright 2026 Google LLC
#
# Use of this source code is governed by an MIT-style
# license that can be found in the LICENSE file or at
# https://opensource.org/licenses/MIT.

# ------------------------------------------------------------------------------
# Spanner Instance IAM — Engineers (Read-Only) & Platform Team (Write / Admin)
# Uses additive `google_spanner_instance_iam_member` bindings so existing
# project/instance IAM policies are never clobbered.
# ------------------------------------------------------------------------------

resource "google_spanner_instance_iam_member" "readers" {
  for_each = var.reader_members

  project  = var.project_id
  instance = local.instance_name
  role     = "roles/spanner.databaseReader"
  member   = each.value
}

resource "google_spanner_instance_iam_member" "database_users" {
  for_each = local.database_user_members

  project  = var.project_id
  instance = local.instance_name
  role     = "roles/spanner.databaseUser"
  member   = each.value
}

resource "google_spanner_instance_iam_member" "database_admins" {
  for_each = local.database_admin_members

  project  = var.project_id
  instance = local.instance_name
  role     = "roles/spanner.databaseAdmin"
  member   = each.value
}

# ------------------------------------------------------------------------------
# Dedicated CI Writer Service Account (Keyless — zero static SA keys created)
# ------------------------------------------------------------------------------

resource "google_service_account" "ci_writer" {
  count = var.create_ci_service_account ? 1 : 0

  project      = var.project_id
  account_id   = var.ci_service_account_id
  display_name = var.ci_service_account_display_name
  description  = "Least-privilege SpannerCG CI writer for `spannercg sync` and `spannercg index`."

  depends_on = [google_project_service.apis]
}

resource "google_spanner_instance_iam_member" "ci_database_user" {
  count = var.create_ci_service_account ? 1 : 0

  project  = var.project_id
  instance = local.instance_name
  role     = "roles/spanner.databaseUser"
  member   = "serviceAccount:${google_service_account.ci_writer[0].email}"
}

resource "google_spanner_instance_iam_member" "ci_database_admin" {
  count = var.create_ci_service_account && var.grant_ci_database_admin ? 1 : 0

  project  = var.project_id
  instance = local.instance_name
  role     = "roles/spanner.databaseAdmin"
  member   = "serviceAccount:${google_service_account.ci_writer[0].email}"
}

# ------------------------------------------------------------------------------
# Optional Workload Identity Federation (GitHub Actions / GitLab CI / Custom OIDC)
# Enforces a fail-closed CEL `attribute_condition` so only authorized orgs/repos
# can exchange OIDC tokens for short-lived CI credentials.
# ------------------------------------------------------------------------------

resource "google_iam_workload_identity_pool" "ci" {
  count = var.enable_workload_identity_federation ? 1 : 0

  project                   = var.project_id
  workload_identity_pool_id = var.wif_pool_id
  display_name              = "SpannerCG CI Pool"
  description               = "Keyless OIDC identity pool for SpannerCG CI writers."

  lifecycle {
    precondition {
      condition     = var.create_ci_service_account
      error_message = "enable_workload_identity_federation = true requires create_ci_service_account = true."
    }
  }

  depends_on = [google_project_service.apis]
}

resource "google_iam_workload_identity_pool_provider" "ci" {
  count = var.enable_workload_identity_federation ? 1 : 0

  project                            = var.project_id
  workload_identity_pool_id          = google_iam_workload_identity_pool.ci[0].workload_identity_pool_id
  workload_identity_pool_provider_id = var.wif_provider_id
  display_name                       = "SpannerCG OIDC (${var.wif_oidc_provider_type})"
  description                        = "OIDC provider (${local.wif_issuer_uri}) for SpannerCG CI pipelines."

  attribute_mapping   = local.wif_attribute_mapping
  attribute_condition = local.wif_attribute_condition

  oidc {
    issuer_uri        = local.wif_issuer_uri
    allowed_audiences = length(var.wif_allowed_audiences) > 0 ? var.wif_allowed_audiences : null
  }

  lifecycle {
    precondition {
      # Conditional (not `&&`) so a null condition fails cleanly on Terraform < 1.12.
      condition     = local.wif_attribute_condition == null ? false : trimspace(local.wif_attribute_condition) != ""
      error_message = "Workload Identity Federation requires a non-empty org/repo scope (`wif_github_org`/`wif_github_repos`, `wif_gitlab_namespace`/`wif_gitlab_projects`, or `wif_custom_attribute_condition`) to prevent unauthorized token exchange."
    }
    precondition {
      condition     = contains(keys(local.wif_attribute_mapping), "google.subject")
      error_message = "Workload Identity Provider `attribute_mapping` must define `google.subject`."
    }
    precondition {
      condition     = length(local.wif_principal_suffixes) > 0
      error_message = "Workload Identity Federation requires at least one allowed org/repo/principal binding (`wif_github_org`, `wif_github_repos`, `wif_gitlab_namespace`, `wif_gitlab_projects`, or `wif_custom_principal_subjects`)."
    }
    precondition {
      condition     = var.wif_oidc_provider_type != "custom" ? true : (var.wif_issuer_uri == null ? false : trimspace(var.wif_issuer_uri) != "")
      error_message = "wif_oidc_provider_type = \"custom\" requires wif_issuer_uri (otherwise the provider would silently trust GitHub Actions' issuer)."
    }
  }
}

resource "google_service_account_iam_member" "wif_impersonation" {
  for_each = var.enable_workload_identity_federation && var.create_ci_service_account ? local.wif_principal_suffixes : {}

  service_account_id = google_service_account.ci_writer[0].name
  role               = "roles/iam.workloadIdentityUser"
  member             = "principalSet://iam.googleapis.com/${google_iam_workload_identity_pool.ci[0].name}/${each.value}"

  depends_on = [google_iam_workload_identity_pool_provider.ci]
}
