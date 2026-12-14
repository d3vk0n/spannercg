/**
 * Copyright 2026 Google LLC
 *
 * Use of this source code is governed by an MIT-style
 * license that can be found in the LICENSE file or at
 * https://opensource.org/licenses/MIT.
 */

/**
 * Behavioral tests for the Cloud Run task script embedded in
 * terraform/modules/spannercg/locals.tf (`sync_runner_node_script`).
 *
 * The script is rendered exactly as Terraform renders the heredoc (dedented,
 * `$${` escapes undone) and executed with stub `git`, `npm`, `spannercg`, and
 * SCIP binaries on PATH, so no network, cloud, or real CLI is involved.
 */

import { spawnSync } from 'child_process';
import * as fs from 'fs';
import * as os from 'os';
import * as path from 'path';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';

const LOCALS_TF = path.resolve(__dirname, '..', 'terraform/modules/spannercg/locals.tf');

/** The task script as Terraform renders the `<<-EOT` heredoc. */
function renderRunnerScript(): string {
  const hcl = fs.readFileSync(LOCALS_TF, 'utf8');
  const m = /sync_runner_node_script = <<-EOT\r?\n([\s\S]*?)\r?\n[ \t]*EOT\r?\n/.exec(hcl);
  if (!m) throw new Error('sync_runner_node_script heredoc not found in locals.tf');
  const body = m[1]!;
  // A bare `${` / `%{` (instead of `$${` / `%%{`) would be a Terraform
  // interpolation or directive inside the script.
  if (/(^|[^$])\$\{/m.test(body) || /(^|[^%])%\{/m.test(body)) {
    throw new Error('sync_runner_node_script contains an unescaped Terraform template sequence');
  }
  const lines = body.split(/\r?\n/);
  const indent = Math.min(...lines.filter((l) => l.trim()).map((l) => /^[ \t]*/.exec(l)![0].length));
  return lines.map((l) => l.slice(indent)).join('\n').replace(/\$\$\{/g, '${').replace(/%%\{/g, '%{');
}

interface StubCall {
  tool: string;
  args: string[];
  cwd: string;
  env: Record<string, string | undefined>;
}

const describeUnix = process.platform === 'win32' ? describe.skip : describe;

describeUnix('terraform sync runner (Cloud Run task script)', () => {
  let work: string;
  let stubBin: string;
  let script: string;

  beforeAll(() => {
    script = renderRunnerScript();
    // realpath: keeps child `process.cwd()` comparable on hosts where the temp dir is a symlink.
    work = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), 'spannercg-tf-runner-')));
    stubBin = path.join(work, 'bin');
    fs.mkdirSync(stubBin);
    const stub = (tool: string, extra = ''): void => {
      const file = path.join(stubBin, tool);
      fs.writeFileSync(
        file,
        `#!${process.execPath}
const fs = require('fs');
const pick = (k) => process.env[k];
const env = {};
for (const k of ['SPANNERCG_GIT_TOKEN', 'SPANNERCG_SPANNER_DATABASE', 'SPANNERCG_REGISTRY_REPO_ID',
                 'GIT_CONFIG_COUNT', 'GIT_CONFIG_KEY_0', 'GIT_CONFIG_VALUE_0', 'GIT_TERMINAL_PROMPT']) env[k] = pick(k);
fs.appendFileSync(process.env.STUB_LOG, JSON.stringify({ tool: ${JSON.stringify(tool)}, args: process.argv.slice(2), cwd: process.cwd(), env }) + '\\n');
${extra}
`
      );
      fs.chmodSync(file, 0o755);
    };
    // `git clone ... -- <url> <dir>`: create the checkout instead of cloning.
    stub('git', `const dir = process.argv[process.argv.length - 1]; fs.mkdirSync(dir, { recursive: true }); fs.writeFileSync(dir + '/a.ts', 'export const a = 1;\\n');`);
    stub('npm');
    stub('spannercg');
    stub('scip-typescript', `fs.writeFileSync('index.scip', 'x');`);
  });

  afterAll(() => {
    fs.rmSync(work, { recursive: true, force: true });
  });

  function runTask(targets: object[], env: Record<string, string> = {}, taskIndex = 0) {
    const log = path.join(work, `calls-${Math.random().toString(36).slice(2)}.jsonl`);
    const tmp = fs.mkdtempSync(path.join(work, 'tmp-'));
    const res = spawnSync(process.execPath, ['-e', script], {
      encoding: 'utf8',
      env: {
        PATH: `${stubBin}${path.delimiter}${process.env.PATH ?? ''}`,
        TMPDIR: tmp,
        STUB_LOG: log,
        CLOUD_RUN_TASK_INDEX: String(taskIndex),
        SPANNERCG_SYNC_TARGETS_JSON: JSON.stringify(targets),
        SPANNERCG_INSTALL_CLI: '0',
        SPANNERCG_SYNC_EPHEMERAL: '1',
        SPANNERCG_SYNC_VERBOSE: '0',
        SPANNERCG_SYNC_QUIET: '0',
        SPANNERCG_GIT_AUTH_HOST: 'github.com',
        SPANNERCG_GIT_TOKEN_USER: 'x-access-token',
        ...env,
      },
    });
    const calls: StubCall[] = fs.existsSync(log)
      ? fs.readFileSync(log, 'utf8').trim().split('\n').map((l) => JSON.parse(l) as StubCall)
      : [];
    return { status: res.status, stderr: res.stderr, calls, leftover: fs.readdirSync(tmp) };
  }

  const target = (over: object = {}) => ({
    repoId: 'acme/a',
    gitUrl: 'https://github.com/acme/a.git',
    branch: 'main',
    scipPaths: [],
    noScipGuard: false,
    scipToolArgs: [],
    database: null,
    storeSource: null,
    ...over,
  });

  it('clones with a trimmed token header, pins overridden databases, and never leaks the token', () => {
    const r = runTask(
      [target({ scipPaths: ['.'], noScipGuard: true, database: 'cg-custom-a', storeSource: true })],
      { SPANNERCG_GIT_TOKEN: 'ghp_secret\n' }
    );
    expect(r.status, r.stderr).toBe(0);
    const git = r.calls.find((c) => c.tool === 'git')!;
    const checkout = git.args[git.args.length - 1]!;
    expect(git.args).toEqual(['clone', '--depth=1', '--single-branch', '--branch', 'main', '--', 'https://github.com/acme/a.git', checkout]);
    expect(git.env.GIT_CONFIG_KEY_0).toBe('http.https://github.com/.extraheader');
    expect(git.env.GIT_CONFIG_VALUE_0).toBe(`AUTHORIZATION: basic ${Buffer.from('x-access-token:ghp_secret').toString('base64')}`);
    expect(git.env.GIT_TERMINAL_PROMPT).toBe('0');

    const cli = r.calls.find((c) => c.tool === 'spannercg')!;
    expect(cli.args).toEqual(['sync', checkout, '--ephemeral', '--no-scip-guard', '--store-source', '--scip', checkout]);
    expect(cli.cwd).toBe(checkout);
    expect(cli.env.SPANNERCG_SPANNER_DATABASE).toBe('cg-custom-a');
    expect(cli.env.SPANNERCG_REGISTRY_REPO_ID).toBe('acme/a');
    expect(cli.env.SPANNERCG_GIT_TOKEN).toBeUndefined();
    expect(cli.env.GIT_CONFIG_VALUE_0).toBeUndefined();
    expect(r.leftover).toEqual([]); // sandbox removed
  });

  it('leaves the database to the registry when there is no override, and maps store_source', () => {
    const r1 = runTask([target({ storeSource: false })]);
    expect(r1.status, r1.stderr).toBe(0);
    const cli1 = r1.calls.find((c) => c.tool === 'spannercg')!;
    expect(cli1.env.SPANNERCG_SPANNER_DATABASE).toBeUndefined();
    expect(cli1.args).toContain('--no-store-source');
    expect(r1.calls.find((c) => c.tool === 'git')!.env.GIT_CONFIG_COUNT).toBeUndefined();

    const r2 = runTask([target()]);
    const cli2 = r2.calls.find((c) => c.tool === 'spannercg')!;
    expect(cli2.args.some((a) => a.includes('store-source'))).toBe(false);
  });

  it('runs an allow-listed SCIP generator in the checkout without the token', () => {
    const r = runTask(
      [target({ scipToolArgs: ['scip-typescript', 'index', '--output', 'index.scip'], scipPaths: ['index.scip'] })],
      { SPANNERCG_GIT_TOKEN: 'ghp_secret' }
    );
    expect(r.status, r.stderr).toBe(0);
    const scip = r.calls.find((c) => c.tool === 'scip-typescript')!;
    expect(scip.args).toEqual(['index', '--output', 'index.scip']);
    expect(scip.env.SPANNERCG_GIT_TOKEN).toBeUndefined();
    const git = r.calls.find((c) => c.tool === 'git')!;
    const checkout = git.args[git.args.length - 1]!;
    expect(scip.cwd).toBe(checkout);
    const cli = r.calls.find((c) => c.tool === 'spannercg')!;
    expect(cli.args.slice(-2)).toEqual(['--scip', path.join(checkout, 'index.scip')]);
  });

  it.each([
    ['a SCIP path that escapes the checkout', { scipPaths: ['../outside.scip'] }, /escapes repository root/],
    ['a SCIP generator outside the allow-list', { scipToolArgs: ['bash', '-c', 'id'] }, /not in the allowed binary list/],
  ])('refuses %s', (_label, over, message) => {
    const r = runTask([target(over)]);
    expect(r.status).not.toBe(0);
    expect(r.stderr).toMatch(message);
    expect(r.calls.some((c) => c.tool === 'spannercg')).toBe(false);
    expect(r.leftover).toEqual([]);
  });

  it('installs the official package when SPANNERCG_CLI_PACKAGE is unset', () => {
    const r = runTask([target()], { SPANNERCG_INSTALL_CLI: '1', SPANNERCG_CLI_VERSION: '0.1.18' });
    expect(r.status, r.stderr).toBe(0);
    expect(r.calls[0]).toMatchObject({ tool: 'npm', args: ['install', '-g', '--no-fund', '--no-audit', '@google-cloud/spannercg@0.1.18'] });
  });

  it('fails when the task index has no target', () => {
    const r = runTask([target()], {}, 3);
    expect(r.status).toBe(1);
    expect(r.stderr).toMatch(/No sync target configured for CLOUD_RUN_TASK_INDEX=3/);
  });
});
