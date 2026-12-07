import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import * as fs from 'node:fs';
import * as os from 'node:os';
import * as path from 'node:path';
import { after, describe, it } from 'node:test';
import { OwnCommitCliError, OwnCommitClient, parseJsonEnvelope } from '../src/cliClient';
import { updateRepoPolicyFile } from '../src/repoConfig';
import { EXPECTED_SCHEMA_VERSION } from '../src/types';

const tempDirs: string[] = [];

function makeTempDir(prefix: string): string {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), prefix));
  tempDirs.push(dir);
  return dir;
}

function realOwncommitBinaryPath(): string {
  const exe = process.platform === 'win32' ? 'owncommit.exe' : 'owncommit';
  return path.resolve(__dirname, '..', '..', '..', '..', 'target', 'release', exe);
}

function runGit(cwd: string, args: string[], env: NodeJS.ProcessEnv): string {
  return execFileSync('git', args, {
    cwd,
    env,
    encoding: 'utf8',
  });
}

function createIsolatedTestEnv(sandboxRoot: string): NodeJS.ProcessEnv {
  const homeDir = path.join(sandboxRoot, 'home');
  const xdgConfigHome = path.join(sandboxRoot, 'xdg-config');
  fs.mkdirSync(homeDir, { recursive: true });
  fs.mkdirSync(xdgConfigHome, { recursive: true });

  return {
    ...process.env,
    HOME: homeDir,
    XDG_CONFIG_HOME: xdgConfigHome,
    OWNCOMMIT_CONFIG: path.join(xdgConfigHome, 'owncommit', 'config.toml'),
    OWNCOMMIT_AUDIT_LOG: path.join(sandboxRoot, 'audit.log'),
    GIT_CONFIG_GLOBAL: path.join(homeDir, '.gitconfig'),
    GIT_CONFIG_NOSYSTEM: '1',
    GIT_TERMINAL_PROMPT: '0',
  };
}

function setupTempGitRepo(): { repoDir: string; env: NodeJS.ProcessEnv; sandboxRoot: string } {
  const sandboxRoot = makeTempDir('owncommit-cli-e2e-');
  const repoDir = path.join(sandboxRoot, 'repo');
  fs.mkdirSync(repoDir, { recursive: true });
  const env = createIsolatedTestEnv(sandboxRoot);

  runGit(repoDir, ['init'], env);
  runGit(repoDir, ['config', 'user.name', 'Test Developer'], env);
  runGit(repoDir, ['config', 'user.email', '123456+testdev@users.noreply.github.com'], env);

  fs.writeFileSync(path.join(repoDir, 'README.md'), '# Sample Repo\n', 'utf8');
  runGit(repoDir, ['add', 'README.md'], env);
  runGit(repoDir, ['commit', '--no-verify', '-m', 'chore: initial commit'], env);

  fs.writeFileSync(path.join(repoDir, 'app.ts'), 'export const x = 1;\n', 'utf8');
  runGit(repoDir, ['add', 'app.ts'], env);
  runGit(
    repoDir,
    [
      'commit',
      '--no-verify',
      '-m',
      [
        'feat(core): add helper',
        '',
        'Generated with Claude Code',
        '',
        'Co-authored-by: Sara Human <sara@example.com>',
        'Co-authored-by: Claude <noreply@anthropic.com>',
      ].join('\n'),
    ],
    env,
  );

  return { repoDir, env, sandboxRoot };
}

after(() => {
  for (const dir of tempDirs) {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});

describe('cliClient with real target/release/owncommit binary', () => {
  it('executes status, doctor, check, adapters list, history preview/apply/rollback, and hooks in a temp repo', async () => {
    const binaryPath = realOwncommitBinaryPath();
    assert.ok(fs.existsSync(binaryPath), `Expected real binary at ${binaryPath}`);

    const { repoDir, env } = setupTempGitRepo();
    const client = new OwnCommitClient(binaryPath);

    // 1. status --json
    const statusRes = await client.status({ cwd: repoDir, env });
    assert.equal(statusRes.schema_version, EXPECTED_SCHEMA_VERSION);
    assert.equal(statusRes.command, 'status');
    assert.equal(statusRes.ok, true);
    assert.equal(fs.realpathSync(statusRes.data.repo_root ?? ''), fs.realpathSync(repoDir));
    assert.equal(statusRes.data.policy, 'clean-disclose');
    assert.equal(statusRes.data.hooks_installed, false);
    assert.equal(statusRes.data.resolved_identity?.name, 'Test Developer');
    assert.equal(
      statusRes.data.resolved_identity?.email,
      '123456+testdev@users.noreply.github.com',
    );

    // 2. doctor --json
    const doctorRes = await client.doctor({ cwd: repoDir, env });
    assert.equal(doctorRes.schema_version, EXPECTED_SCHEMA_VERSION);
    assert.equal(doctorRes.command, 'doctor');
    assert.equal(doctorRes.ok, true);
    assert.ok(doctorRes.data.git_version);
    assert.ok(doctorRes.data.checks.some((c) => c.id === 'identity-configured' && c.status === 'pass'));
    assert.ok(doctorRes.data.checks.some((c) => c.id === 'github-noreply-format' && c.status === 'pass'));

    // 3. check --message ... --dry-run --json (including shell metacharacters safety check)
    const injectedMarker = path.join(repoDir, 'should-not-exist');
    const checkMsg = [
      `feat: handle $(touch ${injectedMarker}) \`id\`; echo oops`,
      '',
      'Generated with Claude Code',
      '',
      'Co-authored-by: Sara Human <sara@example.com>',
      'Co-authored-by: Claude <noreply@anthropic.com>',
    ].join('\n');

    const checkRes = await client.checkMessage(checkMsg, { cwd: repoDir, env });
    assert.equal(checkRes.schema_version, EXPECTED_SCHEMA_VERSION);
    assert.equal(checkRes.command, 'check');
    assert.equal(checkRes.ok, true);
    assert.equal(checkRes.data.action, 'modified');
    assert.ok(checkRes.data.findings.length >= 1);
    assert.deepEqual(checkRes.data.preserved_human_coauthors, [
      'Co-authored-by: Sara Human <sara@example.com>',
    ]);
    assert.ok(checkRes.data.rewritten_message?.includes('Assisted-by: Claude Code'));
    assert.ok(!checkRes.data.rewritten_message?.includes('noreply@anthropic.com'));
    assert.equal(fs.existsSync(injectedMarker), false);

    // Verify check under `block` policy exits 1 yet returns valid JsonEnvelope (ok: false, action: blocked)
    const blockedRes = await client.checkMessage(checkMsg, {
      cwd: repoDir,
      env,
      policy: 'block',
    });
    assert.equal(blockedRes.schema_version, EXPECTED_SCHEMA_VERSION);
    assert.equal(blockedRes.ok, false);
    assert.equal(blockedRes.data.action, 'blocked');

    // 4. adapters list --json
    const adaptersRes = await client.adaptersList({ cwd: repoDir, env });
    assert.equal(adaptersRes.schema_version, EXPECTED_SCHEMA_VERSION);
    assert.equal(adaptersRes.command, 'adapters.list');
    assert.equal(adaptersRes.ok, true);
    assert.ok(adaptersRes.data.count >= 7);
    assert.ok(adaptersRes.data.adapters.some((a) => a.tool === 'claude-code'));
    assert.ok(adaptersRes.data.adapters.some((a) => a.tool === 'cursor'));

    // 5. history preview --json -> apply --confirm --json -> backups --json -> rollback --latest --confirm --json
    const previewRes = await client.historyPreview({ cwd: repoDir, env });
    assert.equal(previewRes.schema_version, EXPECTED_SCHEMA_VERSION);
    assert.equal(previewRes.command, 'history.preview');
    assert.equal(previewRes.ok, true);
    assert.equal(previewRes.data.affected_commits_count, 1);
    assert.ok(
      previewRes.data.commits[0].removed_trailers.some((t) => t.includes('Claude')),
    );
    assert.ok(
      previewRes.data.commits[0].added_trailers.includes('Assisted-by: Claude Code'),
    );

    const applyRes = await client.historyApply({ cwd: repoDir, env, confirm: true });
    assert.equal(applyRes.schema_version, EXPECTED_SCHEMA_VERSION);
    assert.equal(applyRes.command, 'history.apply');
    assert.equal(applyRes.ok, true);
    assert.equal(applyRes.data.rewritten_commits_count, 1);
    assert.ok(applyRes.data.backup_id);

    const postApplyPreview = await client.historyPreview({ cwd: repoDir, env });
    assert.equal(postApplyPreview.data.affected_commits_count, 0);

    const backupsRes = await client.historyBackups({ cwd: repoDir, env });
    assert.equal(backupsRes.schema_version, EXPECTED_SCHEMA_VERSION);
    assert.equal(backupsRes.command, 'history.backups');
    assert.equal(backupsRes.data.count, 1);

    const rollbackRes = await client.historyRollback({
      cwd: repoDir,
      env,
      latest: true,
      confirm: true,
    });
    assert.equal(rollbackRes.schema_version, EXPECTED_SCHEMA_VERSION);
    assert.equal(rollbackRes.command, 'history.rollback');
    assert.equal(rollbackRes.ok, true);
    assert.equal(rollbackRes.data.backup_id, applyRes.data.backup_id);

    // 6. policy update via repoConfig preserving [ci] and [[rules]] + verified by real Rust CLI + hooks install/uninstall
    const tomlBefore = [
      '# Team config without initial policy',
      'allowlist = ["release-bot[bot]"]',
      '',
      '[[rules]]',
      'id = "custom-ai-test"',
      'tool = "custom-ai"',
      'display_name = "Custom AI"',
      'trailer_pattern = "<[^>]*@custom-ai\\\\.example>"',
      '',
      '[ci]',
      'fail_on = "any-finding"',
      'check_pr_body = true',
      '',
    ].join('\n');
    fs.writeFileSync(path.join(repoDir, '.owncommit.toml'), tomlBefore, 'utf8');
    updateRepoPolicyFile(repoDir, 'warn');

    const customCheck = await client.checkMessage(
      'feat: custom rule test\n\nCo-authored-by: Bot <bot@custom-ai.example>',
      { cwd: repoDir, env },
    );
    assert.equal(customCheck.data.policy, 'warn');
    assert.equal(customCheck.data.action, 'warned');
    assert.ok(customCheck.data.findings.some((f) => f.rule_id === 'custom-ai-test'));
    assert.deepEqual(customCheck.warnings, []);

    const ciRes = await client.ci({ cwd: repoDir, env, range: 'HEAD~1..HEAD' });
    assert.equal(ciRes.schema_version, EXPECTED_SCHEMA_VERSION);
    assert.equal(ciRes.data.fail_on, 'any-finding');

    // Verify audit & adapters show
    const auditRes = await client.audit({ cwd: repoDir, env, limit: 10 });
    assert.equal(auditRes.schema_version, EXPECTED_SCHEMA_VERSION);
    assert.equal(auditRes.command, 'audit');
    assert.equal(auditRes.ok, true);
    assert.ok(auditRes.data.count >= 2); // history.apply + history.rollback

    const showAdapterRes = await client.adapterShow('claude-code', { cwd: repoDir, env });
    assert.equal(showAdapterRes.schema_version, EXPECTED_SCHEMA_VERSION);
    assert.equal(showAdapterRes.command, 'adapters.show');
    assert.equal(showAdapterRes.ok, true);
    assert.equal(showAdapterRes.data?.tool, 'claude-code');

    await client.installHooks({ cwd: repoDir, env });
    const afterInstall = await client.status({ cwd: repoDir, env });
    assert.equal(afterInstall.data.policy, 'warn');
    assert.equal(afterInstall.data.hooks_installed, true);

    await client.uninstallHooks({ cwd: repoDir, env });
    const afterUninstall = await client.status({ cwd: repoDir, env });
    assert.equal(afterUninstall.data.hooks_installed, false);
  });

  it('rejects schema_version mismatches, invalid JSON, and missing binaries cleanly', async () => {
    assert.throws(
      () =>
        parseJsonEnvelope(
          JSON.stringify({
            schema_version: '2.0',
            command: 'status',
            ok: true,
            data: {},
            warnings: [],
            errors: [],
          }),
          ['status', '--json'],
        ),
      (err: unknown) =>
        err instanceof OwnCommitCliError &&
        err.code === 'schema_mismatch' &&
        err.actualSchemaVersion === '2.0',
    );

    assert.throws(
      () =>
        parseJsonEnvelope(
          JSON.stringify({
            command: 'status',
            ok: true,
            data: {},
            warnings: [],
            errors: [],
          }),
          ['status', '--json'],
        ),
      (err: unknown) =>
        err instanceof OwnCommitCliError &&
        err.code === 'schema_mismatch' &&
        err.actualSchemaVersion === 'missing',
    );

    assert.throws(
      () => parseJsonEnvelope('not-json', ['status', '--json']),
      (err: unknown) => err instanceof OwnCommitCliError && err.code === 'invalid_json',
    );

    // Also verify schema mismatch when invoking an executable via execFile
    if (process.platform !== 'win32') {
      const mockDir = makeTempDir('owncommit-mock-cli-');
      const mockBin = path.join(mockDir, 'owncommit');
      fs.writeFileSync(
        mockBin,
        `#!${process.execPath}\nconsole.log(JSON.stringify({schema_version:"9.9",command:"status",ok:true,data:{},warnings:[],errors:[]}));\n`,
        'utf8',
      );
      fs.chmodSync(mockBin, 0o755);

      const mockClient = new OwnCommitClient(mockBin);
      await assert.rejects(
        () => mockClient.status({ cwd: mockDir }),
        (err: unknown) =>
          err instanceof OwnCommitCliError &&
          err.code === 'schema_mismatch' &&
          err.actualSchemaVersion === '9.9',
      );
    }

    const missingClient = new OwnCommitClient('/nonexistent/path/to/owncommit-missing-bin');
    await assert.rejects(
      () => missingClient.status(),
      (err: unknown) => err instanceof OwnCommitCliError && err.code === 'missing_binary',
    );
  });
});
