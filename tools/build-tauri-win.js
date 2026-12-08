'use strict';

const fs = require('fs');
const path = require('path');
const { execFileSync } = require('child_process');

const ROOT = path.resolve(__dirname, '..');
const isWin = process.platform === 'win32';
const npmCmd = isWin ? 'npm.cmd' : 'npm';
const npxCmd = isWin ? 'npx.cmd' : 'npx';
const KEEP_LOCALES = new Set(['en.json', 'vi.json']);

const run = (cmd, args) => {
  console.log(`\n> ${cmd} ${args.join(' ')}`);
  execFileSync(cmd, args, {
    cwd: ROOT,
    stdio: 'inherit',
    shell: isWin && cmd.endsWith('.cmd'),
  });
};

const pruneLocales = (browserDir) => {
  const i18nDir = path.join(browserDir, 'assets', 'i18n');
  if (!fs.existsSync(i18nDir)) return;
  let removed = 0;
  let savedBytes = 0;
  for (const entry of fs.readdirSync(i18nDir, { withFileTypes: true })) {
    if (entry.isFile() && entry.name.endsWith('.json') && !KEEP_LOCALES.has(entry.name)) {
      const fullPath = path.join(i18nDir, entry.name);
      savedBytes += fs.statSync(fullPath).size;
      fs.rmSync(fullPath, { force: true });
      removed++;
    }
  }
  console.log(
    `\nPruned ${removed} unused i18n locale files (saved ${(savedBytes / (1024 * 1024)).toFixed(2)} MB)`,
  );
};

// 1. Build production Angular web bundle without 33+ MB of source maps
run(npmCmd, ['run', 'prebuild']);
run(npxCmd, ['ng', 'build', '--configuration', 'productionWeb', '--source-map=false']);

const browserDir = path.join(ROOT, 'dist', 'browser');
const pwaDir = path.join(ROOT, 'dist', 'pwa');

// 2. Keep only en.json and vi.json
pruneLocales(browserDir);

// 3. Export offline-ready Android PWA bundle (keeps Service Worker intact)
fs.rmSync(pwaDir, { recursive: true, force: true });
fs.cpSync(browserDir, pwaDir, { recursive: true });
console.log(`\nExported Android PWA bundle: ${pwaDir}`);

// 4. Strip Service Worker from desktop bundle
run(process.execPath, [
  path.join('tools', 'strip-service-worker-assets.js'),
  path.join('dist', 'browser'),
]);

// 5. Compile slim Tauri release executable
run('cargo', [
  'build',
  '--release',
  '--manifest-path',
  path.join('src-tauri', 'Cargo.toml'),
]);

const exePath = path.join(
  ROOT,
  'src-tauri',
  'target',
  'release',
  isWin ? 'super-productivity-lite.exe' : 'super-productivity-lite',
);

if (!fs.existsSync(exePath)) {
  console.error(`Expected binary not found at: ${exePath}`);
  process.exit(1);
}

const sizeMb = (fs.statSync(exePath).size / (1024 * 1024)).toFixed(2);
console.log(`\nBuilt Super Productivity Lite (${sizeMb} MB): ${exePath}`);
