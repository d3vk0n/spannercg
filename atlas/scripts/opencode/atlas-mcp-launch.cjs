#!/usr/bin/env node
// MCP stdio launcher for clients that do not start the Atlas service themselves.
// Checks /health, starts `serve` detached and hidden when needed, waits for
// readiness, then hands stdio to `mcp`.
const { spawn } = require('node:child_process');
const http = require('node:http');
const os = require('node:os');
const path = require('node:path');

const exe =
  process.env.ATLAS_EXE ||
  (process.platform === 'win32'
    ? path.join(
        process.env.USERPROFILE || os.homedir(),
        '.local',
        'share',
        'atlas',
        'atlas-local.exe',
      )
    : path.join(os.homedir(), '.local', 'bin', 'atlas'));

function healthy() {
  return new Promise((resolve) => {
    const req = http.get(
      { host: '127.0.0.1', port: 17843, path: '/health', timeout: 500 },
      (res) => {
        res.resume();
        resolve(res.statusCode === 200);
      },
    );
    req.on('timeout', () => {
      req.destroy();
      resolve(false);
    });
    req.on('error', () => resolve(false));
  });
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

(async () => {
  if (!(await healthy())) {
    const service = spawn(exe, ['serve'], {
      detached: true,
      stdio: 'ignore',
      windowsHide: true,
    });
    service.unref();
    for (let i = 0; i < 80; i++) {
      await sleep(250);
      if (await healthy()) break;
    }
  }
  const mcp = spawn(exe, ['mcp'], { stdio: 'inherit' });
  mcp.on('exit', (code, signal) => process.exit(code ?? (signal ? 1 : 0)));
  const stop = () => {
    try {
      mcp.kill();
    } catch {}
  };
  process.on('SIGTERM', stop);
  process.on('SIGINT', stop);
  process.on('SIGHUP', stop);
})();
