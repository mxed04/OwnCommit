import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';

export type BinarySource = 'configured' | 'bundled' | 'workspace' | 'path';

export interface BinaryResolverOptions {
  configuredPath?: string;
  extensionPath?: string;
  workspaceRoot?: string;
  workspaceRoots?: string[];
  platform?: NodeJS.Platform;
  arch?: string;
  pathEnv?: string;
  homeDir?: string;
}

export interface ResolvedBinary {
  command: string;
  source: BinarySource;
  found: boolean;
}

export function getBinaryFileName(platform: NodeJS.Platform = process.platform): string {
  return platform === 'win32' ? 'owncommit.exe' : 'owncommit';
}

function expandHomePrefix(rawPath: string, homeDir: string): string {
  if (rawPath === '~') {
    return homeDir;
  }
  if (rawPath.startsWith('~/') || rawPath.startsWith('~\\')) {
    return path.join(homeDir, rawPath.slice(2));
  }
  return rawPath;
}

function isExecutableFile(filePath: string, platform: NodeJS.Platform): boolean {
  try {
    const stat = fs.statSync(filePath);
    if (!stat.isFile()) {
      return false;
    }
    if (platform !== 'win32') {
      fs.accessSync(filePath, fs.constants.X_OK);
    }
    return true;
  } catch {
    return false;
  }
}

function splitPathEnv(pathEnv: string | undefined, platform: NodeJS.Platform): string[] {
  if (!pathEnv) {
    return [];
  }
  const delimiter = platform === 'win32' ? ';' : ':';
  return pathEnv
    .split(delimiter)
    .map((entry) => entry.trim().replace(/^"(.*)"$/, '$1'))
    .filter((entry) => entry.length > 0);
}

export function findBinaryOnPath(
  binaryName: string,
  pathEnv: string | undefined = process.env.PATH,
  platform: NodeJS.Platform = process.platform,
): string | null {
  const dirs = splitPathEnv(pathEnv, platform);
  const pathImpl = platform === 'win32' ? path.win32 : path.posix;
  for (const dir of dirs) {
    const candidate = pathImpl.join(dir, binaryName);
    if (isExecutableFile(candidate, platform)) {
      return candidate;
    }
  }
  return null;
}

function hasPathSeparator(value: string): boolean {
  return value.includes('/') || value.includes('\\') || path.isAbsolute(value);
}

/**
 * Resolves the `owncommit` CLI executable in strict priority order:
 * (a) `configuredPath` (`owncommit.binaryPath`),
 * (b) bundled binary inside `<extensionPath>/bin/<platform>-<arch>/owncommit[.exe]`
 *     or `<extensionPath>/bin/owncommit[.exe]`,
 * (c) workspace `<repo>/target/release/owncommit[.exe]`,
 * (d) `"owncommit"` on `PATH`.
 */
export function resolveOwncommitBinary(options: BinaryResolverOptions = {}): ResolvedBinary {
  const platform = options.platform ?? process.platform;
  const arch = options.arch ?? process.arch;
  const homeDir = options.homeDir ?? os.homedir();
  const pathEnv = options.pathEnv !== undefined ? options.pathEnv : process.env.PATH;
  const exeName = getBinaryFileName(platform);

  // (a) Explicit user-configured path (`owncommit.binaryPath`)
  const configuredTrimmed = options.configuredPath?.trim() ?? '';
  if (configuredTrimmed.length > 0) {
    const expanded = expandHomePrefix(configuredTrimmed, homeDir);
    if (hasPathSeparator(expanded)) {
      const resolved = path.resolve(expanded);
      return {
        command: resolved,
        source: 'configured',
        found: isExecutableFile(resolved, platform),
      };
    }
    const onPath = findBinaryOnPath(expanded, pathEnv, platform);
    if (onPath) {
      return {
        command: onPath,
        source: 'configured',
        found: true,
      };
    }
    return {
      command: expanded,
      source: 'configured',
      found: false,
    };
  }

  // (b) Bundled binary packaged inside VSIX
  const extensionPath = options.extensionPath?.trim();
  if (extensionPath) {
    const bundledCandidates = [
      path.join(extensionPath, 'bin', `${platform}-${arch}`, exeName),
      path.join(extensionPath, 'bin', exeName),
    ];
    for (const candidate of bundledCandidates) {
      if (isExecutableFile(candidate, platform)) {
        return {
          command: candidate,
          source: 'bundled',
          found: true,
        };
      }
    }
  }

  // (c) Workspace release build (`<repo>/target/release/owncommit[.exe]`)
  const rawRoots = [options.workspaceRoot, ...(options.workspaceRoots ?? [])];
  const seenRoots = new Set<string>();
  for (const rawRoot of rawRoots) {
    const trimmedRoot = rawRoot?.trim();
    if (!trimmedRoot || seenRoots.has(trimmedRoot)) {
      continue;
    }
    seenRoots.add(trimmedRoot);
    const workspaceBinary = path.join(trimmedRoot, 'target', 'release', exeName);
    if (isExecutableFile(workspaceBinary, platform)) {
      return {
        command: workspaceBinary,
        source: 'workspace',
        found: true,
      };
    }
  }

  // (d) System PATH lookup
  const pathBinary = findBinaryOnPath(exeName, pathEnv, platform);
  if (pathBinary) {
    return {
      command: pathBinary,
      source: 'path',
      found: true,
    };
  }

  return {
    command: 'owncommit',
    source: 'path',
    found: false,
  };
}

export function describeBinarySource(source: BinarySource): string {
  switch (source) {
    case 'configured':
      return 'configured setting (owncommit.binaryPath)';
    case 'bundled':
      return 'bundled extension binary';
    case 'workspace':
      return 'workspace target/release build';
    case 'path':
      return 'system PATH';
  }
}
