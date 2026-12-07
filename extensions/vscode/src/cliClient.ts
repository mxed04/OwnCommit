import { execFile } from 'node:child_process';
import {
  AdapterInfo,
  AdaptersList,
  AuditReport,
  CheckReport,
  CiReport,
  DoctorReport,
  EXPECTED_SCHEMA_VERSION,
  HistoryApplyReport,
  HistoryBackupsReport,
  HistoryPreviewReport,
  HistoryRollbackReport,
  JsonEnvelope,
  PolicyMode,
  StatusReport,
  UnpushedCheckReport,
} from './types';

export type OwnCommitCliErrorCode =
  | 'missing_binary'
  | 'permission_denied'
  | 'timeout'
  | 'invalid_json'
  | 'schema_mismatch'
  | 'execution_failed';

export interface OwnCommitCliErrorDetails {
  code: OwnCommitCliErrorCode;
  commandArgs: string[];
  exitCode?: number | null;
  stderr?: string;
  actualSchemaVersion?: string;
  cause?: unknown;
}

export class OwnCommitCliError extends Error {
  readonly code: OwnCommitCliErrorCode;
  readonly commandArgs: string[];
  readonly exitCode: number | null;
  readonly stderr: string;
  readonly actualSchemaVersion?: string;

  constructor(message: string, details: OwnCommitCliErrorDetails) {
    super(message);
    this.name = 'OwnCommitCliError';
    this.code = details.code;
    this.commandArgs = details.commandArgs;
    this.exitCode = details.exitCode ?? null;
    this.stderr = details.stderr ?? '';
    this.actualSchemaVersion = details.actualSchemaVersion;
    if (details.cause !== undefined) {
      (this as { cause?: unknown }).cause = details.cause;
    }
  }
}

export interface CliExecOptions {
  cwd?: string;
  env?: NodeJS.ProcessEnv;
  timeoutMs?: number;
}

export interface CliTextResult {
  exitCode: number;
  stdout: string;
  stderr: string;
}

export interface HistoryTargetOptions extends CliExecOptions {
  range?: string;
  branch?: string;
  all?: boolean;
  policy?: PolicyMode;
}

const DEFAULT_TIMEOUT_MS = 30_000;
const HISTORY_TIMEOUT_MS = 120_000;
const MAX_BUFFER_BYTES = 8 * 1024 * 1024;

interface RawExecOutput {
  exitCode: number | null;
  stdout: string;
  stderr: string;
  spawnError?: NodeJS.ErrnoException & { killed?: boolean; signal?: NodeJS.Signals | null };
}

function execBinary(
  binaryPath: string,
  args: string[],
  options: CliExecOptions = {},
  defaultTimeoutMs = DEFAULT_TIMEOUT_MS,
): Promise<RawExecOutput> {
  return new Promise((resolve) => {
    execFile(
      binaryPath,
      args,
      {
        cwd: options.cwd,
        env: options.env,
        timeout: options.timeoutMs ?? defaultTimeoutMs,
        maxBuffer: MAX_BUFFER_BYTES,
        windowsHide: true,
        encoding: 'utf8',
      },
      (error, stdout, stderr) => {
        if (!error) {
          resolve({
            exitCode: 0,
            stdout: stdout ?? '',
            stderr: stderr ?? '',
          });
          return;
        }
        const errObj = error as NodeJS.ErrnoException & {
          killed?: boolean;
          signal?: NodeJS.Signals | null;
          code?: string | number;
        };
        const numericExit = typeof errObj.code === 'number' ? errObj.code : null;
        resolve({
          exitCode: numericExit,
          stdout: stdout ?? '',
          stderr: stderr ?? '',
          spawnError: errObj,
        });
      },
    );
  });
}

function mapSpawnFailure(
  binaryPath: string,
  args: string[],
  raw: RawExecOutput,
): OwnCommitCliError | null {
  const err = raw.spawnError;
  if (!err) {
    return null;
  }
  const errnoCode = typeof err.code === 'string' ? err.code : undefined;
  if (errnoCode === 'ENOENT') {
    return new OwnCommitCliError(
      `OwnCommit CLI binary not found at '${binaryPath}'. Install owncommit or set owncommit.binaryPath.`,
      {
        code: 'missing_binary',
        commandArgs: args,
        stderr: raw.stderr,
        cause: err,
      },
    );
  }
  if (errnoCode === 'EACCES' || errnoCode === 'EPERM') {
    return new OwnCommitCliError(
      `Permission denied executing OwnCommit CLI binary '${binaryPath}'.`,
      {
        code: 'permission_denied',
        commandArgs: args,
        stderr: raw.stderr,
        cause: err,
      },
    );
  }
  if (err.killed || err.signal === 'SIGTERM' || errnoCode === 'ETIMEDOUT') {
    return new OwnCommitCliError(
      `OwnCommit CLI command timed out: owncommit ${args.join(' ')}`,
      {
        code: 'timeout',
        commandArgs: args,
        exitCode: raw.exitCode,
        stderr: raw.stderr,
        cause: err,
      },
    );
  }
  return null;
}

export function parseJsonEnvelope<T>(
  stdout: string,
  args: string[],
  stderr = '',
  exitCode: number | null = 0,
): JsonEnvelope<T> {
  const trimmed = stdout.trim();
  if (trimmed.length === 0) {
    const detail = stderr.trim() || `exit code ${exitCode ?? 'unknown'}`;
    throw new OwnCommitCliError(
      `OwnCommit CLI produced empty JSON output (${detail}).`,
      {
        code: 'invalid_json',
        commandArgs: args,
        exitCode,
        stderr,
      },
    );
  }

  let parsed: unknown;
  try {
    parsed = JSON.parse(trimmed);
  } catch (err) {
    throw new OwnCommitCliError(
      `Failed to parse JSON output from owncommit: ${(err as Error).message}`,
      {
        code: 'invalid_json',
        commandArgs: args,
        exitCode,
        stderr,
        cause: err,
      },
    );
  }

  if (typeof parsed !== 'object' || parsed === null || Array.isArray(parsed)) {
    throw new OwnCommitCliError('OwnCommit CLI returned non-object JSON payload.', {
      code: 'invalid_json',
      commandArgs: args,
      exitCode,
      stderr,
    });
  }

  const record = parsed as Record<string, unknown>;
  const schemaVersion = record.schema_version;
  if (typeof schemaVersion !== 'string') {
    throw new OwnCommitCliError(
      `OwnCommit JSON response is missing 'schema_version' (expected '${EXPECTED_SCHEMA_VERSION}').`,
      {
        code: 'schema_mismatch',
        commandArgs: args,
        exitCode,
        stderr,
        actualSchemaVersion: 'missing',
      },
    );
  }

  if (schemaVersion !== EXPECTED_SCHEMA_VERSION) {
    throw new OwnCommitCliError(
      `Incompatible OwnCommit JSON schema_version '${schemaVersion}' (expected '${EXPECTED_SCHEMA_VERSION}').`,
      {
        code: 'schema_mismatch',
        commandArgs: args,
        exitCode,
        stderr,
        actualSchemaVersion: schemaVersion,
      },
    );
  }

  if (
    typeof record.command !== 'string' ||
    typeof record.ok !== 'boolean' ||
    !('data' in record) ||
    !Array.isArray(record.warnings) ||
    !Array.isArray(record.errors)
  ) {
    throw new OwnCommitCliError(
      'OwnCommit JSON envelope is missing required contract fields (command, ok, data, warnings, errors).',
      {
        code: 'invalid_json',
        commandArgs: args,
        exitCode,
        stderr,
      },
    );
  }

  return record as unknown as JsonEnvelope<T>;
}

function appendHistoryTargetArgs(args: string[], options: HistoryTargetOptions): void {
  if (options.range) {
    args.push('--range', options.range);
  } else if (options.branch) {
    args.push('--branch', options.branch);
  } else if (options.all) {
    args.push('--all');
  }
  if (options.policy) {
    args.push('--policy', options.policy);
  }
}

export class OwnCommitClient {
  private binaryPath: string;

  constructor(binaryPath: string) {
    this.binaryPath = binaryPath;
  }

  setBinaryPath(binaryPath: string): void {
    this.binaryPath = binaryPath;
  }

  getBinaryPath(): string {
    return this.binaryPath;
  }

  async runJson<T>(
    args: string[],
    options: CliExecOptions = {},
    defaultTimeoutMs = DEFAULT_TIMEOUT_MS,
  ): Promise<JsonEnvelope<T>> {
    const finalArgs = args.includes('--json') ? [...args] : [...args, '--json'];
    const raw = await execBinary(this.binaryPath, finalArgs, options, defaultTimeoutMs);
    const spawnErr = mapSpawnFailure(this.binaryPath, finalArgs, raw);
    if (spawnErr) {
      throw spawnErr;
    }
    return parseJsonEnvelope<T>(raw.stdout, finalArgs, raw.stderr, raw.exitCode);
  }

  async runText(args: string[], options: CliExecOptions = {}): Promise<CliTextResult> {
    const raw = await execBinary(this.binaryPath, args, options, DEFAULT_TIMEOUT_MS);
    const spawnErr = mapSpawnFailure(this.binaryPath, args, raw);
    if (spawnErr) {
      throw spawnErr;
    }
    if (raw.exitCode !== 0) {
      const detail = raw.stderr.trim() || raw.stdout.trim() || `exit code ${raw.exitCode}`;
      throw new OwnCommitCliError(`owncommit ${args[0] ?? ''} failed: ${detail}`, {
        code: 'execution_failed',
        commandArgs: args,
        exitCode: raw.exitCode,
        stderr: raw.stderr,
      });
    }
    return {
      exitCode: raw.exitCode ?? 0,
      stdout: raw.stdout,
      stderr: raw.stderr,
    };
  }

  status(options: CliExecOptions = {}): Promise<JsonEnvelope<StatusReport>> {
    return this.runJson<StatusReport>(['status'], options);
  }

  checkMessage(
    message: string,
    options: CliExecOptions & { policy?: PolicyMode; author?: string } = {},
  ): Promise<JsonEnvelope<CheckReport>> {
    const args = ['check', '--message', message, '--dry-run'];
    if (options.policy) {
      args.push('--policy', options.policy);
    }
    if (options.author) {
      args.push('--author', options.author);
    }
    return this.runJson<CheckReport>(args, options);
  }

  checkUnpushed(
    options: CliExecOptions & { range?: string; policy?: PolicyMode } = {},
  ): Promise<JsonEnvelope<UnpushedCheckReport>> {
    const args = ['check', '--unpushed'];
    if (options.range) {
      args.push('--range', options.range);
    }
    if (options.policy) {
      args.push('--policy', options.policy);
    }
    return this.runJson<UnpushedCheckReport>(args, options);
  }

  doctor(options: CliExecOptions = {}): Promise<JsonEnvelope<DoctorReport>> {
    return this.runJson<DoctorReport>(['doctor'], options);
  }

  adaptersList(options: CliExecOptions = {}): Promise<JsonEnvelope<AdaptersList>> {
    return this.runJson<AdaptersList>(['adapters', 'list'], options);
  }

  adapterShow(tool: string, options: CliExecOptions = {}): Promise<JsonEnvelope<AdapterInfo | null>> {
    return this.runJson<AdapterInfo | null>(['adapters', 'show', tool], options);
  }

  audit(options: CliExecOptions & { limit?: number } = {}): Promise<JsonEnvelope<AuditReport>> {
    const args = ['audit'];
    if (options.limit !== undefined) {
      args.push('--limit', String(options.limit));
    }
    return this.runJson<AuditReport>(args, options);
  }

  historyPreview(options: HistoryTargetOptions = {}): Promise<JsonEnvelope<HistoryPreviewReport>> {
    const args = ['history', 'preview'];
    appendHistoryTargetArgs(args, options);
    return this.runJson<HistoryPreviewReport>(args, options, HISTORY_TIMEOUT_MS);
  }

  historyApply(
    options: HistoryTargetOptions & { confirm: true },
  ): Promise<JsonEnvelope<HistoryApplyReport>> {
    if (options.confirm !== true) {
      throw new OwnCommitCliError('Refusing history apply without explicit confirm: true.', {
        code: 'execution_failed',
        commandArgs: ['history', 'apply'],
      });
    }
    const args = ['history', 'apply', '--confirm'];
    appendHistoryTargetArgs(args, options);
    return this.runJson<HistoryApplyReport>(args, options, HISTORY_TIMEOUT_MS);
  }

  historyBackups(options: CliExecOptions = {}): Promise<JsonEnvelope<HistoryBackupsReport>> {
    return this.runJson<HistoryBackupsReport>(['history', 'backups'], options);
  }

  historyRollback(
    options: CliExecOptions & { backupId?: string; latest?: boolean; confirm: true },
  ): Promise<JsonEnvelope<HistoryRollbackReport>> {
    if (options.confirm !== true) {
      throw new OwnCommitCliError('Refusing history rollback without explicit confirm: true.', {
        code: 'execution_failed',
        commandArgs: ['history', 'rollback'],
      });
    }
    const args = ['history', 'rollback'];
    if (options.latest) {
      args.push('--latest');
    } else if (options.backupId) {
      args.push(options.backupId);
    } else {
      throw new OwnCommitCliError('historyRollback requires either latest: true or backupId.', {
        code: 'execution_failed',
        commandArgs: args,
      });
    }
    args.push('--confirm');
    return this.runJson<HistoryRollbackReport>(args, options, HISTORY_TIMEOUT_MS);
  }

  ci(
    options: CliExecOptions & {
      range?: string;
      base?: string;
      head?: string;
      policy?: PolicyMode;
    } = {},
  ): Promise<JsonEnvelope<CiReport>> {
    const args = ['ci'];
    if (options.range) {
      args.push('--range', options.range);
    } else {
      if (options.base) {
        args.push('--base', options.base);
      }
      if (options.head) {
        args.push('--head', options.head);
      }
    }
    if (options.policy) {
      args.push('--policy', options.policy);
    }
    return this.runJson<CiReport>(args, options, HISTORY_TIMEOUT_MS);
  }

  installHooks(
    options: CliExecOptions & { global?: boolean; withPrePush?: boolean; force?: boolean } = {},
  ): Promise<CliTextResult> {
    const args = ['install'];
    if (options.global) {
      args.push('--global');
    }
    if (options.withPrePush) {
      args.push('--with-pre-push');
    }
    if (options.force) {
      args.push('--force');
    }
    return this.runText(args, options);
  }

  uninstallHooks(options: CliExecOptions & { global?: boolean } = {}): Promise<CliTextResult> {
    const args = ['uninstall'];
    if (options.global) {
      args.push('--global');
    }
    return this.runText(args, options);
  }
}
