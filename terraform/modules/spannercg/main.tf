# Copyright 2026 Google LLC
#
# Use of this source code is governed by an MIT-style
# license that can be found in the LICENSE file or at
# https://opensource.org/licenses/MIT.

# ------------------------------------------------------------------------------
# Required Google Cloud APIs
# ------------------------------------------------------------------------------

resource "google_project_service" "apis" {
  for_each = local.enabled_apis

  project            = var.project_id
  service            = each.value
  disable_on_destroy = false
}

# ------------------------------------------------------------------------------
# Cloud Spanner Shared Instance
# Mirrors `spannercg setup` (dist/setup/wizard.js & dist/setup/gcloud.js):
#   - Enterprise / Enterprise Plus edition (required for Property Graph)
#   - Autoscales 1-3 nodes by default (65% high-priority CPU, 95% storage)
#   - Or validates an existing instance when `create_instance = false`
# ------------------------------------------------------------------------------

resource "google_spanner_instance" "this" {
  count = var.create_instance ? 1 : 0

  project      = var.project_id
  name         = var.instance_name
  config       = var.region_config
  display_name = var.instance_display_name
  edition      = var.instance_edition
  labels       = var.instance_labels

  num_nodes        = !var.enable_autoscaling && var.fixed_processing_units == null ? var.fixed_num_nodes : null
  processing_units = !var.enable_autoscaling && var.fixed_processing_units != null ? var.fixed_processing_units : null

  dynamic "autoscaling_config" {
    for_each = var.enable_autoscaling ? [1] : []
    content {
      autoscaling_limits {
        min_nodes            = local.use_autoscaling_pus ? null : var.autoscaling_min_nodes
        max_nodes            = local.use_autoscaling_pus ? null : var.autoscaling_max_nodes
        min_processing_units = local.use_autoscaling_pus ? var.autoscaling_min_processing_units : null
        max_processing_units = local.use_autoscaling_pus ? var.autoscaling_max_processing_units : null
      }
      autoscaling_targets {
        high_priority_cpu_utilization_percent = var.autoscaling_high_priority_cpu_percent
        storage_utilization_percent           = var.autoscaling_storage_percent
      }
    }
  }

  # NOTE: `force_destroy` only controls whether the instance's backups are
  # deleted along with it — it is NOT deletion protection for the instance.
  force_destroy = !var.deletion_protection

  lifecycle {
    precondition {
      condition     = (var.autoscaling_min_processing_units == null) == (var.autoscaling_max_processing_units == null)
      error_message = "Set both autoscaling_min_processing_units and autoscaling_max_processing_units (processing-unit limits), or neither (node limits). Setting only one would silently fall back to autoscaling_min_nodes/autoscaling_max_nodes."
    }
    precondition {
      # Nested conditionals (not `||` / `&&`) keep null limits from erroring on
      # Terraform < 1.12, which does not short-circuit logical operators.
      condition = !var.enable_autoscaling ? true : (
        local.use_autoscaling_pus
        ? var.autoscaling_max_processing_units >= var.autoscaling_min_processing_units
        : (var.autoscaling_min_nodes == null || var.autoscaling_max_nodes == null ? false : var.autoscaling_max_nodes >= var.autoscaling_min_nodes)
      )
      error_message = "Autoscaling limits require max >= min (either via autoscaling_min_nodes/autoscaling_max_nodes or autoscaling_min_processing_units/autoscaling_max_processing_units)."
    }
  }

  depends_on = [google_project_service.apis]
}

data "google_spanner_instance" "existing" {
  count = var.create_instance ? 0 : 1

  project = var.project_id
  name    = var.instance_name

  lifecycle {
    postcondition {
      condition     = contains(["ENTERPRISE", "ENTERPRISE_PLUS"], self.edition)
      error_message = "Existing Spanner instance \"${var.instance_name}\" is ${coalesce(self.edition, "STANDARD")} edition. SpannerCG requires ENTERPRISE or ENTERPRISE_PLUS for Spanner Property Graph."
    }
  }

  # Intentionally no `depends_on = [google_project_service.apis]`: an existing
  # instance implies spanner.googleapis.com is already enabled, and depending on
  # a resource with pending changes would defer this read (and the edition
  # check above) to apply time on the first run — after other resources were
  # already created — and make every instance-scoped value "known after apply".
}

# ------------------------------------------------------------------------------
# Shared Registry / Catalog Database (`codegraph-registry`)
# Mirrors `RegistryStore.create()` (dist/registry/registry-store.js).
# ------------------------------------------------------------------------------

resource "google_spanner_database" "registry" {
  count = var.create_registry_database ? 1 : 0

  project                  = var.project_id
  instance                 = local.instance_name
  name                     = var.registry_database_name
  database_dialect         = "GOOGLE_STANDARD_SQL"
  ddl                      = local.registry_ddl
  version_retention_period = var.version_retention_period
  deletion_protection      = var.deletion_protection
  # API-level drop protection: Spanner refuses to drop this database from ANY
  # interface (console, gcloud, CLI) and therefore also refuses to delete the
  # instance that contains it. Teardown: set deletion_protection = false and
  # apply (clears this flag) before `terraform destroy`.
  enable_drop_protection = var.deletion_protection

  dynamic "encryption_config" {
    for_each = var.kms_key_name != null ? [var.kms_key_name] : []
    content {
      kms_key_name = encryption_config.value
    }
  }

  lifecycle {
    # The provider never reads DDL back from Spanner; `ddl` only lives in state.
    # Its CustomizeDiff forces REPLACEMENT (drop + recreate = data loss) for any
    # change other than appending statements, so a future schema.registry.sql
    # edit would plan a destructive replace. Ignoring `ddl` makes the bundled
    # schema a create-time-only input; evolve existing databases out of band.
    ignore_changes = [ddl]
  }

  depends_on = [
    google_spanner_instance.this,
    data.google_spanner_instance.existing,
  ]
}

# ------------------------------------------------------------------------------
# Optional Pre-Provisioned Per-Repo Graph Databases (`cg-<repo>`)
# Mirrors `SpannerStore.create()` (dist/db/spanner-store.js) and
# `defaultSpannerDatabaseId()` (dist/db/spanner-config.js).
# Pre-creating repo databases allows CI writers to run with `databaseUser` only
# (without `roles/spanner.databaseAdmin`).
# ------------------------------------------------------------------------------

resource "google_spanner_database" "repo_graph" {
  for_each = local.repo_databases

  project                  = var.project_id
  instance                 = local.instance_name
  name                     = each.value
  database_dialect         = "GOOGLE_STANDARD_SQL"
  ddl                      = local.graph_ddl
  version_retention_period = var.version_retention_period
  deletion_protection      = var.deletion_protection

  dynamic "encryption_config" {
    for_each = var.kms_key_name != null ? [var.kms_key_name] : []
    content {
      kms_key_name = encryption_config.value
    }
  }

  lifecycle {
    precondition {
      condition     = !local.has_duplicate_repo_db_ids
      error_message = "Two or more repositories in `repos` resolve to the same 30-character `cg-*` Spanner database ID. Provide explicit disambiguation in `repo_database_overrides`."
    }
    precondition {
      condition     = !local.collides_with_registry_db
      error_message = "A repository graph database ID collides with `registry_database_name` (${var.registry_database_name})."
    }
    precondition {
      condition     = can(regex("^[a-z][a-z0-9_-]{0,28}[a-z0-9]$", each.value))
      error_message = "Derived database ID \"${each.value}\" for repo \"${each.key}\" is not a valid 2-30 char Spanner database ID. Override it via `repo_database_overrides`."
    }
    # Create-time only (see the registry database above): schema.spanner.sql
    # edits and later `enable_sync_hydration_index` toggles do NOT reach
    # databases that already exist.
    ignore_changes = [ddl]
  }

  depends_on = [
    google_spanner_instance.this,
    data.google_spanner_instance.existing,
  ]
}
