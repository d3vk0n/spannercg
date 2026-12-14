# Copyright 2026 Google LLC
#
# Use of this source code is governed by an MIT-style
# license that can be found in the LICENSE file or at
# https://opensource.org/licenses/MIT.

# Workload Identity Federation (OIDC) conditions and bindings.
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

run "wif_github_without_scope_rejected" {
  command = plan
  variables { enable_workload_identity_federation = true }
  expect_failures = [google_iam_workload_identity_pool_provider.ci]
}

# custom OIDC provider without issuer silently falls back to GitHub's issuer.
run "wif_custom_requires_issuer" {
  command = plan
  variables {
    enable_workload_identity_federation = true
    wif_oidc_provider_type              = "custom"
    wif_custom_attribute_mapping        = { "google.subject" = "assertion.sub" }
    wif_custom_attribute_condition      = "assertion.sub == 'x'"
    wif_custom_principal_subjects       = ["attribute.repository/acme/app"]
  }
  expect_failures = [google_iam_workload_identity_pool_provider.ci]
}

run "wif_gitlab_nested_namespace_binds_root_group" {
  command = apply
  variables {
    enable_workload_identity_federation = true
    wif_oidc_provider_type              = "gitlab"
    wif_gitlab_namespace                = "acme/platform"
  }
  assert {
    condition     = google_iam_workload_identity_pool_provider.ci[0].attribute_condition == "assertion.namespace_path == \"acme/platform\" || assertion.namespace_path.startsWith(\"acme/platform/\")"
    error_message = "GitLab condition must admit the configured subgroup and its descendants only"
  }
  assert {
    condition     = endswith(google_service_account_iam_member.wif_impersonation["gitlab-ns:acme/platform"].member, "/attribute.namespace_root/acme")
    error_message = "nested GitLab namespaces must bind the top-level group (attribute.namespace_root is the first path segment)"
  }
}
