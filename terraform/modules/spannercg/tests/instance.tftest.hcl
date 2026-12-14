# Copyright 2026 Google LLC
#
# Use of this source code is governed by an MIT-style
# license that can be found in the LICENSE file or at
# https://opensource.org/licenses/MIT.

# Instance, edition gate, autoscaling, and deletion-protection behavior.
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

run "defaults_plan" {
  command = plan
  assert {
    condition     = output.ci_sync_command == "spannercg sync --ephemeral"
    error_message = "unexpected ci_sync_command: ${output.ci_sync_command}"
  }
  assert {
    condition     = output.instance_name == "spanner-code-knowledge"
    error_message = "unexpected instance name"
  }
}

# Edition gate when APIs are not being enabled in the same run (read happens at plan time).
run "existing_standard_instance_rejected" {
  command = plan
  variables {
    create_instance = false
    enable_apis     = false
  }
  override_data {
    target = data.google_spanner_instance.existing[0]
    values = { edition = "STANDARD", name = "spanner-code-knowledge" }
  }
  expect_failures = [data.google_spanner_instance.existing]
}

# with the default enable_apis = true, the edition gate should still fire at plan time.
run "existing_standard_instance_rejected_at_plan_with_apis" {
  command = plan
  variables { create_instance = false }
  override_data {
    target = data.google_spanner_instance.existing[0]
    values = { edition = "STANDARD", name = "spanner-code-knowledge" }
  }
  expect_failures = [data.google_spanner_instance.existing]
}

run "existing_enterprise_instance_ok" {
  command = plan
  variables { create_instance = false }
  override_data {
    target = data.google_spanner_instance.existing[0]
    values = { edition = "ENTERPRISE", name = "spanner-code-knowledge" }
  }
}

# half-configured PU autoscaling silently falls back to node limits.
run "autoscaling_half_pu_config_rejected" {
  command = plan
  variables { autoscaling_min_processing_units = 2000 }
  expect_failures = [google_spanner_instance.this]
}

run "autoscaling_sub_node_pu_rejected" {
  command = plan
  variables {
    autoscaling_min_processing_units = 100
    autoscaling_max_processing_units = 200
  }
  expect_failures = [var.autoscaling_min_processing_units, var.autoscaling_max_processing_units]
}

run "registry_drop_protection_on_by_default" {
  command = plan
  assert {
    condition     = google_spanner_database.registry[0].enable_drop_protection == true
    error_message = "registry database should have API-level drop protection by default"
  }
}

run "registry_drop_protection_off_when_unprotected" {
  command = plan
  variables { deletion_protection = false }
  assert {
    condition     = google_spanner_database.registry[0].enable_drop_protection == false && google_spanner_database.registry[0].deletion_protection == false
    error_message = "deletion_protection = false must clear both Terraform and API-level protection"
  }
}

run "engineer_instructions_include_both_logins" {
  command = plan
  assert {
    condition = (
      strcontains(output.engineer_connect_instructions, "gcloud auth login") &&
      strcontains(output.engineer_connect_instructions, "gcloud auth application-default login") &&
      strcontains(output.engineer_connect_instructions, "spannercg connect --project acme-prod-123 --instance spanner-code-knowledge --registry-db codegraph-registry")
    )
    error_message = "engineer instructions must include both logins and a non-interactive connect command"
  }
}
