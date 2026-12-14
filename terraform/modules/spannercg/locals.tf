# Copyright 2026 Google LLC
#
# Use of this source code is governed by an MIT-style
# license that can be found in the LICENSE file or at
# https://opensource.org/licenses/MIT.

locals {
  # ----------------------------------------------------------------------------
  # Google Cloud APIs
  # ----------------------------------------------------------------------------
  enabled_apis = var.enable_apis ? toset(concat(
    ["spanner.googleapis.com"],
    var.create_ci_service_account || var.enable_workload_identity_federation || var.enable_managed_sync_job ? ["iam.googleapis.com"] : [],
    var.enable_workload_identity_federation ? [
      "iamcredentials.googleapis.com",
      "sts.googleapis.com",
    ] : [],
    var.enable_managed_sync_job ? ["run.googleapis.com"] : [],
    var.enable_managed_sync_job && var.sync_enable_scheduler ? ["cloudscheduler.googleapis.com"] : [],
    var.enable_managed_sync_job && var.sync_git_token_secret_id != null ? ["secretmanager.googleapis.com"] : [],
  )) : toset([])

  # ----------------------------------------------------------------------------
  # Instance & Autoscaling
  # ----------------------------------------------------------------------------
  instance_name = var.create_instance ? google_spanner_instance.this[0].name : data.google_spanner_instance.existing[0].name

  use_autoscaling_pus = (
    var.autoscaling_min_processing_units != null &&
    var.autoscaling_max_processing_units != null
  )

  # ----------------------------------------------------------------------------
  # Spanner DDL Parsing
  # Mirrors `getRegistrySchemaDDL()` (src/registry/registry-store.ts) and
  # `getSpannerSchemaDDL()` (src/db/spanner-store.ts). `schemas/*.sql` are
  # verbatim copies of `src/registry/schema.registry.sql` and
  # `src/db/schema.spanner.sql`, refreshed by `npm run build` (copy-assets) and
  # kept identical by __tests__/terraform-template.test.ts.
  # ----------------------------------------------------------------------------
  registry_ddl = [
    for stmt in split(";", join("\n", [
      for line in split("\n", file("${path.module}/schemas/schema.registry.sql")) :
      line if !startswith(trimspace(line), "--")
    ])) : trimspace(stmt) if trimspace(stmt) != ""
  ]

  base_graph_ddl = [
    for stmt in split(";", join("\n", [
      for line in split("\n", file("${path.module}/schemas/schema.spanner.sql")) :
      line if !startswith(trimspace(line), "--")
    ])) : trimspace(stmt) if trimspace(stmt) != ""
  ]

  # `var.enable_sync_hydration_index` is deprecated and intentionally unused:
  # `idx_unresolved_file_path` is part of the base schema, and adding it again
  # fails database creation with "Duplicate name in schema".
  graph_ddl = local.base_graph_ddl

  # ----------------------------------------------------------------------------
  # Per-Repo Graph Database Naming
  # Mirrors `defaultSpannerDatabaseId(repoId)` in dist/db/spanner-config.js:
  #   const base = repoId.toLowerCase().replace(/[^a-z0-9-]+/g, '-').replace(/^-+|-+$/g, '');
  #   return `cg-${base}`.slice(0, 30).replace(/-+$/, '');
  # ----------------------------------------------------------------------------
  repo_databases = {
    for repo_id in var.repos :
    repo_id => lookup(
      var.repo_database_overrides,
      repo_id,
      replace(
        substr(
          "cg-${trim(replace(lower(repo_id), "/[^a-z0-9-]+/", "-"), "-")}",
          0,
          30
        ),
        "/-+$/",
        ""
      )
    )
  }

  has_duplicate_repo_db_ids = length(distinct(values(local.repo_databases))) != length(var.repos)
  collides_with_registry_db = contains(values(local.repo_databases), var.registry_database_name)

  # ----------------------------------------------------------------------------
  # IAM Role Aggregation (static keys for plan-time determinism)
  # ----------------------------------------------------------------------------
  database_user_members = toset(concat(
    tolist(var.writer_members),
    tolist(var.admin_members),
  ))

  database_admin_members = toset(concat(
    var.grant_writer_database_admin ? tolist(var.writer_members) : [],
    tolist(var.admin_members),
  ))

  # ----------------------------------------------------------------------------
  # Workload Identity Federation (OIDC)
  # ----------------------------------------------------------------------------
  wif_issuer_uri = coalesce(
    var.wif_issuer_uri,
    var.wif_oidc_provider_type == "github" ? "https://token.actions.githubusercontent.com" : null,
    var.wif_oidc_provider_type == "gitlab" ? "https://gitlab.com" : null,
    "https://token.actions.githubusercontent.com"
  )

  wif_default_attribute_mapping = {
    github = {
      "google.subject"             = "assertion.sub"
      "attribute.actor"            = "assertion.actor"
      "attribute.repository"       = "assertion.repository"
      "attribute.repository_owner" = "assertion.repository_owner"
      "attribute.ref"              = "assertion.ref"
    }
    gitlab = {
      "google.subject"           = "assertion.sub"
      "attribute.project_path"   = "assertion.project_path"
      "attribute.namespace_path" = "assertion.namespace_path"
      "attribute.namespace_root" = "assertion.namespace_path.split('/')[0]"
      "attribute.ref"            = "assertion.ref"
    }
    custom = var.wif_custom_attribute_mapping
  }

  wif_attribute_mapping = local.wif_default_attribute_mapping[var.wif_oidc_provider_type]

  # Null-safe normalizations. Terraform < 1.12 does not short-circuit `&&` /
  # `||`, so `x != null && trimspace(x) != ""` fails on null there; a
  # conditional only reports errors from the branch it selects.
  wif_github_org_norm       = var.wif_github_org == null ? "" : trimspace(var.wif_github_org)
  wif_gitlab_namespace_norm = var.wif_gitlab_namespace == null ? "" : trimspace(var.wif_gitlab_namespace)
  wif_custom_condition_norm = var.wif_custom_attribute_condition == null ? "" : trimspace(var.wif_custom_attribute_condition)

  wif_github_condition = (
    length(var.wif_github_repos) > 0 && local.wif_github_org_norm != "" ? format(
      "assertion.repository_owner == %s && assertion.repository in [%s]",
      jsonencode(local.wif_github_org_norm),
      join(", ", [for r in sort(tolist(var.wif_github_repos)) : jsonencode(r)])
    ) :
    length(var.wif_github_repos) > 0 ? format(
      "assertion.repository in [%s]",
      join(", ", [for r in sort(tolist(var.wif_github_repos)) : jsonencode(r)])
    ) :
    local.wif_github_org_norm != "" ? format(
      "assertion.repository_owner == %s",
      jsonencode(local.wif_github_org_norm)
    ) : null
  )

  wif_gitlab_condition = (
    length(var.wif_gitlab_projects) > 0 ? format(
      "assertion.project_path in [%s]",
      join(", ", [for p in sort(tolist(var.wif_gitlab_projects)) : jsonencode(p)])
    ) :
    local.wif_gitlab_namespace_norm != "" ? format(
      "assertion.namespace_path == %s || assertion.namespace_path.startsWith(%s)",
      jsonencode(local.wif_gitlab_namespace_norm),
      jsonencode("${local.wif_gitlab_namespace_norm}/")
    ) : null
  )

  wif_attribute_condition = (
    local.wif_custom_condition_norm != ""
    ? var.wif_custom_attribute_condition
    : var.wif_oidc_provider_type == "github" ? local.wif_github_condition
    : var.wif_oidc_provider_type == "gitlab" ? local.wif_gitlab_condition
    : null
  )

  wif_principal_suffixes = !var.enable_workload_identity_federation ? {} : (
    var.wif_oidc_provider_type == "github" ? (
      length(var.wif_github_repos) > 0
      ? { for r in var.wif_github_repos : "github-repo:${r}" => "attribute.repository/${r}" }
      : local.wif_github_org_norm != ""
      ? { "github-org:${local.wif_github_org_norm}" = "attribute.repository_owner/${local.wif_github_org_norm}" }
      : {}
    ) :
    var.wif_oidc_provider_type == "gitlab" ? (
      length(var.wif_gitlab_projects) > 0
      ? { for p in var.wif_gitlab_projects : "gitlab-project:${p}" => "attribute.project_path/${p}" }
      : local.wif_gitlab_namespace_norm != ""
      # Bind the namespace's top-level group: `attribute.namespace_root` is the
      # first path segment, so a nested `acme/platform` must bind `acme`. The
      # provider's attribute_condition still restricts token exchange to the
      # configured namespace and its subgroups.
      ? { "gitlab-ns:${local.wif_gitlab_namespace_norm}" = "attribute.namespace_root/${split("/", local.wif_gitlab_namespace_norm)[0]}" }
      : {}
    ) :
    { for s in var.wif_custom_principal_subjects : "custom:${s}" => s }
  )

  # ----------------------------------------------------------------------------
  # `spannercg sync` Options, Tuning Env Vars, and Managed Cloud Run Job Runner
  # ----------------------------------------------------------------------------
  # Layer 1 (SPANNERCG_SPANNER_*) + Layer 2 (SPANNERCG_REGISTRY_DATABASE)
  # connection settings. SPANNERCG_REGISTRY_{PROJECT,INSTANCE,ENDPOINT} were
  # removed from the CLI (it now refuses to start when they are set).
  base_ci_env = {
    SPANNERCG_SPANNER_BACKEND   = "cloud"
    SPANNERCG_SPANNER_PROJECT   = var.project_id
    SPANNERCG_SPANNER_INSTANCE  = local.instance_name
    SPANNERCG_REGISTRY_DATABASE = var.registry_database_name
  }

  sync_tuning_env = merge(
    var.sync_verbose ? { SPANNERCG_VERBOSE = "1" } : {},
    var.sync_push_workers != null ? { SPANNERCG_PUSH_WORKERS = tostring(var.sync_push_workers) } : {},
    var.sync_push_max_workers != null ? { SPANNERCG_PUSH_MAX_WORKERS = tostring(var.sync_push_max_workers) } : {},
    var.sync_batchwrite_concurrency != null ? { SPANNERCG_BATCHWRITE_CONCURRENCY = tostring(var.sync_batchwrite_concurrency) } : {},
    var.sync_hydrate_read_concurrency != null ? { SPANNERCG_HYDRATE_READ_CONCURRENCY = tostring(var.sync_hydrate_read_concurrency) } : {},
    var.sync_write_deadline_ms != null ? { SPANNERCG_WRITE_DEADLINE_MS = tostring(var.sync_write_deadline_ms) } : {},
  )

  ci_environment_variables = merge(local.base_ci_env, local.sync_tuning_env)

  ci_sync_cli_flags = compact(concat(
    var.sync_ephemeral ? ["--ephemeral"] : [],
    var.sync_no_scip_guard ? ["--no-scip-guard"] : [],
    var.sync_store_source == true ? ["--store-source"] : [],
    var.sync_store_source == false ? ["--no-store-source"] : [],
    var.sync_verbose ? ["--verbose"] : [],
    var.sync_quiet ? ["--quiet"] : [],
    flatten([for p in var.sync_scip_paths : ["--scip", p]]),
  ))

  ci_sync_command = join(" ", concat(["spannercg", "sync"], local.ci_sync_cli_flags))

  # Account IDs are capped at 30 chars: keep at most 24 chars of the CI SA id so
  # the "-sched" suffix is never truncated away (which would collide with the
  # CI SA id itself for 29-30 char ids).
  sync_scheduler_sa_id = "${replace(substr(var.ci_service_account_id, 0, 24), "/-+$/", "")}-sched"

  normalized_sync_targets = [
    for t in var.sync_targets : {
      repoId       = t.repo_id
      gitUrl       = t.git_url
      branch       = coalesce(t.branch, "main")
      scipPaths    = coalesce(t.scip_paths, var.sync_scip_paths)
      noScipGuard  = coalesce(t.no_scip_guard, var.sync_no_scip_guard)
      scipToolArgs = coalesce(t.scip_generator_args, [])
      # null = let the CLI decide (`storeSource` in the repo's spannercg.json,
      # else its default); true/false pass --store-source / --no-store-source.
      storeSource = t.store_source == null ? var.sync_store_source : t.store_source
      # Explicit overrides only: pinned via SPANNERCG_SPANNER_DATABASE so the
      # first sync registers this name in the registry. Derived `cg-<slug>`
      # names are left to the CLI, which prefers the registry's recorded name.
      database = lookup(var.repo_database_overrides, t.repo_id, null)
    }
  ]

  sync_job_env = merge(
    local.ci_environment_variables,
    var.sync_npm_registry != null ? { SPANNERCG_NPM_REGISTRY = var.sync_npm_registry } : {},
    {
      SPANNERCG_INSTALL_CLI       = var.sync_install_cli_at_runtime ? "1" : "0"
      SPANNERCG_CLI_PACKAGE       = var.sync_spannercg_package
      SPANNERCG_CLI_VERSION       = var.sync_spannercg_version
      SPANNERCG_SYNC_EPHEMERAL    = var.sync_ephemeral ? "1" : "0"
      SPANNERCG_SYNC_VERBOSE      = var.sync_verbose ? "1" : "0"
      SPANNERCG_SYNC_QUIET        = var.sync_quiet ? "1" : "0"
      SPANNERCG_GIT_AUTH_HOST     = var.sync_git_auth_host
      SPANNERCG_GIT_TOKEN_USER    = var.sync_git_token_username
      SPANNERCG_SYNC_TARGETS_JSON = jsonencode(local.normalized_sync_targets)
      # The Spanner client exports client-side metrics to Cloud Monitoring by
      # default, which needs roles/monitoring.metricWriter on the project;
      # without it every run logs "Send TimeSeries failed".
      SPANNER_DISABLE_BUILTIN_METRICS = "true"
    }
  )

  # Pure Node.js task runner using execFileSync (no shell interpolation, strict
  # binary allow-list, directory boundary verification, and in-memory git HTTP
  # header auth so tokens never appear in URLs, disk configs, or child processes).
  sync_runner_node_script = <<-EOT
    'use strict';
    const { execFileSync } = require('child_process');
    const fs = require('fs');
    const os = require('os');
    const path = require('path');

    const ALLOWED_SCIP_TOOLS = new Set([
      'scip-typescript',
      'scip-python',
      'scip-go',
      'scip-java',
      'scip-dotnet',
      'scip-ruby',
      'scip-clang',
      'rust-analyzer',
    ]);

    const targets = JSON.parse(process.env.SPANNERCG_SYNC_TARGETS_JSON || '[]');
    const taskIndex = Number(process.env.CLOUD_RUN_TASK_INDEX || '0');
    const target = targets[taskIndex];
    if (!target) {
      console.error(`No sync target configured for CLOUD_RUN_TASK_INDEX=$${taskIndex}`);
      process.exit(1);
    }

    const cleanEnv = { ...process.env };
    // Trim: secrets added with `echo $TOKEN | gcloud secrets versions add`
    // carry a trailing newline, which would corrupt the Basic auth header (401).
    const gitToken = (cleanEnv.SPANNERCG_GIT_TOKEN || '').trim();
    delete cleanEnv.SPANNERCG_GIT_TOKEN;

    if (cleanEnv.SPANNERCG_INSTALL_CLI === '1') {
      const cliPackage = cleanEnv.SPANNERCG_CLI_PACKAGE || '@google-cloud/spannercg';
      const npmArgs = ['install', '-g', '--no-fund', '--no-audit', `$${cliPackage}@$${cleanEnv.SPANNERCG_CLI_VERSION}`];
      if (cleanEnv.SPANNERCG_NPM_REGISTRY) {
        npmArgs.push('--registry', cleanEnv.SPANNERCG_NPM_REGISTRY);
      }
      execFileSync('npm', npmArgs, { env: cleanEnv, stdio: 'inherit' });
    }

    const sandboxRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'spannercg-sync-'));
    const checkoutDir = path.resolve(sandboxRoot, 'repo');
    if (!checkoutDir.startsWith(sandboxRoot + path.sep)) {
      throw new Error('Invalid checkout directory boundary');
    }

    try {
      const gitEnv = { ...cleanEnv, GIT_TERMINAL_PROMPT: '0' };
      if (gitToken) {
        const user = cleanEnv.SPANNERCG_GIT_TOKEN_USER || 'x-access-token';
        const host = cleanEnv.SPANNERCG_GIT_AUTH_HOST || 'github.com';
        const basic = Buffer.from(`$${user}:$${gitToken}`, 'utf8').toString('base64');
        gitEnv.GIT_CONFIG_COUNT = '1';
        gitEnv.GIT_CONFIG_KEY_0 = `http.https://$${host}/.extraheader`;
        gitEnv.GIT_CONFIG_VALUE_0 = `AUTHORIZATION: basic $${basic}`;
      }

      console.log(`Cloning $${target.repoId} (branch $${target.branch})...`);
      execFileSync(
        'git',
        ['clone', '--depth=1', '--single-branch', '--branch', target.branch, '--', target.gitUrl, checkoutDir],
        { env: gitEnv, stdio: 'inherit' }
      );

      if (Array.isArray(target.scipToolArgs) && target.scipToolArgs.length > 0) {
        const [tool, ...toolRest] = target.scipToolArgs;
        if (!ALLOWED_SCIP_TOOLS.has(tool)) {
          throw new Error(`SCIP generator "$${tool}" is not in the allowed binary list`);
        }
        execFileSync(tool, toolRest, { cwd: checkoutDir, env: cleanEnv, stdio: 'inherit' });
      }

      const syncArgs = ['sync', checkoutDir];
      if (cleanEnv.SPANNERCG_SYNC_EPHEMERAL === '1') syncArgs.push('--ephemeral');
      if (target.noScipGuard) syncArgs.push('--no-scip-guard');
      if (target.storeSource === true) syncArgs.push('--store-source');
      if (target.storeSource === false) syncArgs.push('--no-store-source');
      if (cleanEnv.SPANNERCG_SYNC_VERBOSE === '1') syncArgs.push('--verbose');
      if (cleanEnv.SPANNERCG_SYNC_QUIET === '1') syncArgs.push('--quiet');

      for (const relScip of target.scipPaths || []) {
        const resolvedScip = path.resolve(checkoutDir, relScip);
        // The repository root itself (".") is a valid SCIP target-root directory.
        if (resolvedScip !== checkoutDir && !resolvedScip.startsWith(checkoutDir + path.sep)) {
          throw new Error(`SCIP artifact path escapes repository root: $${relScip}`);
        }
        syncArgs.push('--scip', resolvedScip);
      }

      const syncEnv = { ...cleanEnv, SPANNERCG_REGISTRY_REPO_ID: target.repoId };
      if (target.database) {
        // Env-pinned graph database (repo_database_overrides). Honored by the
        // CLI because the Layer-1 SPANNERCG_SPANNER_* variables come from env.
        syncEnv.SPANNERCG_SPANNER_DATABASE = target.database;
      }
      execFileSync('spannercg', syncArgs, {
        cwd: checkoutDir,
        env: syncEnv,
        stdio: 'inherit',
      });
    } finally {
      fs.rmSync(sandboxRoot, { recursive: true, force: true });
    }
  EOT
}
