# Copyright 2026 Google LLC
#
# Use of this source code is governed by an MIT-style
# license that can be found in the LICENSE file or at
# https://opensource.org/licenses/MIT.

terraform {
  required_version = ">= 1.5.0"

  required_providers {
    google = {
      source = "hashicorp/google"
      # 6.4.0 is the first release with `google_spanner_instance.edition`.
      version = ">= 6.4.0"
    }
  }

  # Recommended for production teams: uncomment to store Terraform state in GCS.
  # backend "gcs" {
  #   bucket = "my-org-terraform-state"
  #   prefix = "spannercg/shared-instance"
  # }
}

provider "google" {
  project = var.project_id
}
