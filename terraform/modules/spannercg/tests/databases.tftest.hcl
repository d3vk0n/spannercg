# Copyright 2026 Google LLC
#
# Use of this source code is governed by an MIT-style
# license that can be found in the LICENSE file or at
# https://opensource.org/licenses/MIT.

# Registry / per-repo graph database naming and DDL.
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

run "repo_db_truncation_collision" {
  command = plan
  variables { repos = ["acme/payments-service-backend-api-v2", "acme/payments-service-backend-api-v3"] }
  expect_failures = [google_spanner_database.repo_graph]
}

run "repo_db_collides_with_registry" {
  command = plan
  variables {
    repos                   = ["acme/x"]
    repo_database_overrides = { "acme/x" = "codegraph-registry" }
  }
  expect_failures = [google_spanner_database.repo_graph]
}

run "hydration_index_not_duplicated" {
  command = plan
  variables {
    repos                       = ["acme/x"]
    enable_sync_hydration_index = true
  }
  assert {
    condition     = length([for s in google_spanner_database.repo_graph["acme/x"].ddl : s if strcontains(s, "idx_unresolved_file_path")]) == 1
    error_message = "idx_unresolved_file_path must appear exactly once in the repo DDL"
  }
}
