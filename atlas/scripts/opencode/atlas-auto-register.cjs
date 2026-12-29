#!/usr/bin/env node
// Register new git repositories under one or more workspace folders with Atlas.
// Usage: node atlas-auto-register.cjs <workspace> [<workspace> ...]
// Or set ATLAS_WORKSPACE (paths separated by the platform path delimiter).
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { spawnSync } = require('node:child_process');

const atlasHome =
  process.env.ATLAS_HOME ||
  path.join(process.env.USERPROFILE || os.homedir(), '.local', 'share', 'atlas');
const exe =
  process.env.ATLAS_EXE ||
  (process.platform === 'win32'
    ? path.join(atlasHome, 'atlas-local.exe')
    : path.join(os.homedir(), '.local', 'bin', 'atlas'));
const projectsFile = process.env.ATLAS_PROJECTS || path.join(atlasHome, 'projects.txt');
const skip = new Set([
  '.git',
  '.codegraph',
  'node_modules',
  'target',
  'build',
  'dist',
  'out',
  'vendor',
  '.next',
  '.venv',
]);

function splitPaths(value) {
  return (value || '')
    .split(path.delimiter)
    .map((s) => s.trim())
    .filter(Boolean);
}

const workspaces = process.argv.slice(2).concat(splitPaths(process.env.ATLAS_WORKSPACE));
if (workspaces.length === 0) {
  console.error(
    'Usage: node atlas-auto-register.cjs <workspace> [...] or set ATLAS_WORKSPACE',
  );
  process.exit(2);
}

function isDir(p) {
  try {
    return fs.statSync(p).isDirectory();
  } catch {
    return false;
  }
}

function hasGit(p) {
  try {
    return fs.existsSync(path.join(p, '.git'));
  } catch {
    return false;
  }
}

// Repositories at the workspace root or one level below it (for example ci/*).
function scan(root) {
  const found = new Set();
  function walk(dir, depth) {
    if (hasGit(dir)) {
      found.add(path.resolve(dir));
      return;
    }
    if (depth >= 2) return;
    let entries;
    try {
      entries = fs.readdirSync(dir, { withFileTypes: true });
    } catch {
      return;
    }
    for (const entry of entries) {
      if (!entry.isDirectory() || entry.name.startsWith('.') || skip.has(entry.name)) continue;
      walk(path.join(dir, entry.name), depth + 1);
    }
  }
  if (isDir(root)) walk(path.resolve(root), 0);
  return found;
}

function knownRoots() {
  const known = new Set();
  try {
    for (const line of fs.readFileSync(projectsFile, 'utf8').split(/\r?\n/)) {
      const value = line.trim();
      if (!value) continue;
      known.add(value);
      // Windows roots are stored with the \\?\ canonical prefix.
      known.add(value.replace(/^\\\\\?\\/, ''));
    }
  } catch {}
  return known;
}

const known = knownRoots();
const repos = new Set();
for (const workspace of workspaces) {
  for (const repo of scan(workspace)) repos.add(repo);
}
for (const repo of [...repos].sort()) {
  if (known.has(repo)) continue;
  let real = repo;
  try {
    real = fs.realpathSync.native ? fs.realpathSync.native(repo) : fs.realpathSync(repo);
  } catch {}
  if (known.has(real)) continue;
  const result = spawnSync(exe, ['init', repo], {
    windowsHide: true,
    stdio: 'ignore',
    timeout: 180000,
  });
  if (result.error) {
    console.error(`atlas-auto-register: ${repo}: ${result.error.message}`);
  } else if (result.status !== 0) {
    console.error(`atlas-auto-register: ${repo}: atlas init exited ${result.status}`);
  } else {
    console.log(`registered ${repo}`);
  }
}
