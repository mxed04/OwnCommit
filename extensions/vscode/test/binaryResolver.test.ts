import assert from 'node:assert/strict';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { after, describe, it } from 'node:test';
import { getBinaryFileName, resolveOwncommitBinary } from '../src/binaryResolver';

const tempDirs: string[] = [];

function makeTempDir(prefix: string): string {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), prefix));
  tempDirs.push(dir);
  return dir;
}

function createFakeBinary(filePath: string, executable = true): string {
  fs.mkdirSync(path.dirname(filePath), { recursive: true });
  fs.writeFileSync(filePath, '#!/bin/sh\necho fake\n', 'utf8');
  if (process.platform !== 'win32') {
    fs.chmodSync(filePath, executable ? 0o755 : 0o644);
  }
  return filePath;
}

after(() => {
  for (const dir of tempDirs) {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

describe('binaryResolver', () => {
  it('resolves binaries in strict priority order: configured > bundled > workspace > PATH', () => {
    const root = makeTempDir('owncommit-resolver-');
    const platform: NodeJS.Platform = 'linux';
    const arch = 'x64';
    const exeName = getBinaryFileName(platform);

    const configuredBin = createFakeBinary(path.join(root, 'custom', exeName));
    const extensionPath = path.join(root, 'ext');
    const bundledArchBin = createFakeBinary(
      path.join(extensionPath, 'bin', `${platform}-${arch}`, exeName),
    );
    const bundledFlatBin = createFakeBinary(path.join(extensionPath, 'bin', exeName));
    const workspaceRoot = path.join(root, 'repo');
    const workspaceBin = createFakeBinary(
      path.join(workspaceRoot, 'target', 'release', exeName),
    );
    const pathDir = path.join(root, 'path-bin');
    const pathBin = createFakeBinary(path.join(pathDir, exeName));

    // (a) configuredPath wins over everything
    const resConfigured = resolveOwncommitBinary({
      configuredPath: configuredBin,
      extensionPath,
      workspaceRoot,
      platform,
      arch,
      pathEnv: pathDir,
    });
    assert.deepEqual(resConfigured, {
      command: configuredBin,
      source: 'configured',
      found: true,
    });

    // (b1) bundled platform-arch wins over flat bundled, workspace, and PATH
    const resBundledArch = resolveOwncommitBinary({
      configuredPath: '',
      extensionPath,
      workspaceRoot,
      platform,
      arch,
      pathEnv: pathDir,
    });
    assert.deepEqual(resBundledArch, {
      command: bundledArchBin,
      source: 'bundled',
      found: true,
    });

    // (b2) bundled flat bin/ wins when platform-arch folder is absent
    fs.rmSync(bundledArchBin);
    const resBundledFlat = resolveOwncommitBinary({
      extensionPath,
      workspaceRoot,
      platform,
      arch,
      pathEnv: pathDir,
    });
    assert.deepEqual(resBundledFlat, {
      command: bundledFlatBin,
      source: 'bundled',
      found: true,
    });

    // (c) workspace target/release wins over PATH when no bundled binary exists
    fs.rmSync(bundledFlatBin);
    const resWorkspace = resolveOwncommitBinary({
      extensionPath,
      workspaceRoot,
      platform,
      arch,
      pathEnv: pathDir,
    });
    assert.deepEqual(resWorkspace, {
      command: workspaceBin,
      source: 'workspace',
      found: true,
    });

    // (d) PATH wins when configured, bundled, and workspace binaries are absent
    fs.rmSync(workspaceBin);
    const resPath = resolveOwncommitBinary({
      extensionPath,
      workspaceRoot,
      platform,
      arch,
      pathEnv: pathDir,
    });
    assert.deepEqual(resPath, {
      command: pathBin,
      source: 'path',
      found: true,
    });

    // Fallback when missing everywhere
    const resMissing = resolveOwncommitBinary({
      extensionPath,
      workspaceRoot,
      platform,
      arch,
      pathEnv: '',
    });
    assert.deepEqual(resMissing, {
      command: 'owncommit',
      source: 'path',
      found: false,
    });
  });

  it('skips non-executable files on POSIX and reports missing configured binary paths explicitly', () => {
    if (process.platform === 'win32') {
      return;
    }
    const root = makeTempDir('owncommit-resolver-perm-');
    const extensionPath = path.join(root, 'ext');
    createFakeBinary(path.join(extensionPath, 'bin', 'owncommit'), false);

    const workspaceRoot = path.join(root, 'repo');
    const workspaceBin = createFakeBinary(path.join(workspaceRoot, 'target', 'release', 'owncommit'), true);

    const res = resolveOwncommitBinary({
      extensionPath,
      workspaceRoot,
      platform: 'linux',
      arch: 'x64',
      pathEnv: '',
    });
    assert.equal(res.source, 'workspace');
    assert.equal(res.command, workspaceBin);
    assert.equal(res.found, true);

    const badConfigured = path.join(root, 'does-not-exist', 'owncommit');
    const missingCfgRes = resolveOwncommitBinary({
      configuredPath: badConfigured,
      workspaceRoot,
      platform: 'linux',
      arch: 'x64',
      pathEnv: '',
    });
    assert.deepEqual(missingCfgRes, {
      command: badConfigured,
      source: 'configured',
      found: false,
    });
  });

  it('expands tilde prefix in configuredPath and resolves win32 .exe extension', () => {
    const root = makeTempDir('owncommit-resolver-home-');
    const binPath = createFakeBinary(path.join(root, 'bin', 'owncommit.exe'), true);

    const res = resolveOwncommitBinary({
      configuredPath: '~/bin/owncommit.exe',
      homeDir: root,
      platform: 'win32',
      arch: 'x64',
      pathEnv: '',
    });
    assert.deepEqual(res, {
      command: binPath,
      source: 'configured',
      found: true,
    });
  });
});
