import * as path from 'node:path';
import * as vscode from 'vscode';
import { ResolvedBinary, resolveOwncommitBinary } from './binaryResolver';
import { OwnCommitCliError, OwnCommitClient } from './cliClient';
import { OwnCommitDashboardPanel } from './dashboardPanel';
import { updateRepoPolicyFile } from './repoConfig';
import { ScmMonitor } from './scmMonitor';
import { StatusBarController } from './statusBar';
import {
  AdapterInfo,
  DoctorCheck,
  POLICY_MODES,
  PolicyMode,
  StatusReport,
} from './types';

function formatErrorMessage(err: unknown): string {
  if (err instanceof Error) {
    return err.message;
  }
  return String(err);
}

function getWorkspaceRoots(): string[] {
  return (vscode.workspace.workspaceFolders ?? []).map((f) => f.uri.fsPath);
}

export function activate(context: vscode.ExtensionContext): void {
  const output = vscode.window.createOutputChannel('OwnCommit');
  const statusBar = new StatusBarController();
  context.subscriptions.push(output, statusBar);

  let lastStatus: StatusReport | null = null;
  let lastPreviewRange: string | undefined;

  const getActiveWorkspaceRoot = (explicitRoot?: string): string | undefined => {
    if (explicitRoot) {
      return explicitRoot;
    }
    const gitRepo = scmMonitor.getActiveRepository();
    if (gitRepo) {
      return gitRepo.rootUri.fsPath;
    }
    const editorPath = vscode.window.activeTextEditor?.document.uri.fsPath;
    if (editorPath) {
      const folder = vscode.workspace.getWorkspaceFolder(vscode.Uri.file(editorPath));
      if (folder) {
        return folder.uri.fsPath;
      }
    }
    return vscode.workspace.workspaceFolders?.[0]?.uri.fsPath;
  };

  const resolveBinary = (workspaceRoot?: string): ResolvedBinary => {
    const config = vscode.workspace.getConfiguration('owncommit');
    const configuredPath = config.get<string>('binaryPath', '');
    return resolveOwncommitBinary({
      configuredPath,
      extensionPath: context.extensionPath,
      workspaceRoot,
      workspaceRoots: getWorkspaceRoots(),
    });
  };

  const createClient = (workspaceRoot?: string): { client: OwnCommitClient; resolved: ResolvedBinary } => {
    const resolved = resolveBinary(workspaceRoot);
    return {
      client: new OwnCommitClient(resolved.command),
      resolved,
    };
  };

  const applyStatusBarVisibility = (): void => {
    const showStatusBar = vscode.workspace
      .getConfiguration('owncommit')
      .get<boolean>('showStatusBar', true);
    statusBar.setVisible(showStatusBar);
  };

  const logCliError = (contextLabel: string, err: unknown): void => {
    const message = formatErrorMessage(err);
    output.appendLine(`[error] ${contextLabel}: ${message}`);
    if (err instanceof OwnCommitCliError && err.stderr.trim().length > 0) {
      output.appendLine(err.stderr.trimEnd());
    }
  };

  const refreshStatus = async (explicitRoot?: string): Promise<StatusReport | null> => {
    const cwd = getActiveWorkspaceRoot(explicitRoot);
    const { client, resolved } = createClient(cwd);

    try {
      const envelope = await client.status({ cwd });
      lastStatus = envelope.data;
      statusBar.update({
        kind: 'ready',
        envelope,
        binaryPath: resolved.command,
        binarySource: resolved.source,
        scmFindingsCount: scmMonitor.getTotalFindingsCount(),
      });
      if (dashboard.isOpen()) {
        dashboard.updateState({
          repoRoot: envelope.data.repo_root ?? cwd,
          binaryPath: resolved.command,
          binarySource: resolved.source,
          statusEnvelope: envelope,
          errorMessage: undefined,
        });
      }
      return envelope.data;
    } catch (err) {
      logCliError('refreshStatus', err);
      if (err instanceof OwnCommitCliError && err.code === 'missing_binary') {
        statusBar.update({
          kind: 'missing_cli',
          binaryPath: resolved.command,
          detail: err.message,
        });
      } else {
        statusBar.update({
          kind: 'error',
          message: formatErrorMessage(err),
        });
      }
      if (dashboard.isOpen()) {
        dashboard.updateState({
          binaryPath: resolved.command,
          binarySource: resolved.source,
          errorMessage: formatErrorMessage(err),
        });
      }
      return null;
    }
  };

  const refreshDashboardAll = async (range?: string): Promise<void> => {
    const cwd = getActiveWorkspaceRoot();
    const { client, resolved } = createClient(cwd);
    lastPreviewRange = range;
    dashboard.updateState({
      loading: true,
      previewRange: range ?? '',
      binaryPath: resolved.command,
      binarySource: resolved.source,
      errorMessage: undefined,
      lastActionNotice: undefined,
    });

    const auditLimit = vscode.workspace
      .getConfiguration('owncommit')
      .get<number>('auditLimit', 25);

    try {
      const [statusEnv, doctorEnv, previewEnv, backupsEnv, auditEnv, adaptersEnv] =
        await Promise.all([
          client.status({ cwd }),
          client.doctor({ cwd }),
          client.historyPreview({ cwd, range }).catch(() => undefined),
          client.historyBackups({ cwd }).catch(() => undefined),
          client.audit({ cwd, limit: auditLimit }).catch(() => undefined),
          client.adaptersList({ cwd }).catch(() => undefined),
        ]);

      lastStatus = statusEnv.data;
      statusBar.update({
        kind: 'ready',
        envelope: statusEnv,
        binaryPath: resolved.command,
        binarySource: resolved.source,
        scmFindingsCount: scmMonitor.getTotalFindingsCount(),
      });

      dashboard.updateState({
        loading: false,
        repoRoot: statusEnv.data.repo_root ?? cwd,
        binaryPath: resolved.command,
        binarySource: resolved.source,
        statusEnvelope: statusEnv,
        doctorEnvelope: doctorEnv,
        previewEnvelope: previewEnv,
        backupsEnvelope: backupsEnv,
        auditEnvelope: auditEnv,
        adaptersEnvelope: adaptersEnv,
        errorMessage: undefined,
      });
    } catch (err) {
      logCliError('refreshDashboard', err);
      dashboard.updateState({
        loading: false,
        binaryPath: resolved.command,
        binarySource: resolved.source,
        errorMessage: formatErrorMessage(err),
      });
    }
  };

  const installHooks = async (explicitGlobal?: boolean): Promise<void> => {
    const cwd = getActiveWorkspaceRoot();
    const { client } = createClient(cwd);
    const withPrePush = vscode.workspace
      .getConfiguration('owncommit')
      .get<boolean>('installWithPrePush', false);

    let global = explicitGlobal;
    if (global === undefined) {
      const choice = await vscode.window.showQuickPick(
        [
          {
            label: 'Repository Local Hooks',
            description: 'Install into this repository (.git/hooks or local core.hooksPath)',
            global: false,
          },
          {
            label: 'Global Hooks (--global)',
            description: 'Configure global core.hooksPath for all repositories',
            global: true,
          },
        ],
        { title: 'Install OwnCommit Git Hooks' },
      );
      if (!choice) {
        return;
      }
      global = choice.global;
    }

    try {
      const res = await client.installHooks({ cwd, global, withPrePush });
      output.appendLine(res.stdout.trimEnd());
      if (res.stderr.trim().length > 0) {
        output.appendLine(res.stderr.trimEnd());
      }
      void vscode.window.showInformationMessage(
        `OwnCommit ${global ? 'global' : 'local'} hooks installed.`,
      );
      await refreshStatus(cwd);
      if (dashboard.isOpen()) {
        await refreshDashboardAll(lastPreviewRange);
      }
    } catch (err) {
      const msg = formatErrorMessage(err);
      if (global && msg.includes('--force')) {
        const confirmForce = await vscode.window.showWarningMessage(
          'Global core.hooksPath is already set to another directory. Override it with OwnCommit global hooks (--force)?',
          { modal: true },
          'Override with --force',
        );
        if (confirmForce === 'Override with --force') {
          const forced = await client.installHooks({ cwd, global: true, withPrePush, force: true });
          output.appendLine(forced.stdout.trimEnd());
          void vscode.window.showInformationMessage('OwnCommit global hooks installed (--force).');
          await refreshStatus(cwd);
          if (dashboard.isOpen()) {
            await refreshDashboardAll(lastPreviewRange);
          }
          return;
        }
      }
      logCliError('installHooks', err);
      void vscode.window.showErrorMessage(`Failed to install OwnCommit hooks: ${msg}`);
    }
  };

  const uninstallHooks = async (explicitGlobal?: boolean): Promise<void> => {
    const cwd = getActiveWorkspaceRoot();
    const { client } = createClient(cwd);

    let global = explicitGlobal;
    if (global === undefined) {
      const choice = await vscode.window.showQuickPick(
        [
          {
            label: 'Repository Local Hooks',
            description: 'Remove OwnCommit hooks from this repository and restore chained hooks',
            global: false,
          },
          {
            label: 'Global Hooks (--global)',
            description: 'Remove global OwnCommit hooks and unset OwnCommit global core.hooksPath',
            global: true,
          },
        ],
        { title: 'Uninstall OwnCommit Git Hooks' },
      );
      if (!choice) {
        return;
      }
      global = choice.global;
    }

    try {
      const res = await client.uninstallHooks({ cwd, global });
      output.appendLine(res.stdout.trimEnd());
      void vscode.window.showInformationMessage(
        res.stdout.trim() || `OwnCommit ${global ? 'global' : 'local'} hooks uninstalled.`,
      );
      await refreshStatus(cwd);
      if (dashboard.isOpen()) {
        await refreshDashboardAll(lastPreviewRange);
      }
    } catch (err) {
      logCliError('uninstallHooks', err);
      void vscode.window.showErrorMessage(
        `Failed to uninstall OwnCommit hooks: ${formatErrorMessage(err)}`,
      );
    }
  };

  const setPolicy = async (explicitPolicy?: PolicyMode): Promise<void> => {
    const currentStatus = lastStatus ?? (await refreshStatus());
    const repoRoot = currentStatus?.repo_root ?? getActiveWorkspaceRoot();
    if (!repoRoot) {
      void vscode.window.showErrorMessage(
        'Open a Git repository folder before setting a repository policy in .owncommit.toml.',
      );
      return;
    }

    let chosen = explicitPolicy;
    if (!chosen) {
      const items: Array<vscode.QuickPickItem & { policy: PolicyMode }> = [
        {
          label: 'clean-disclose',
          description: 'Recommended — replace AI Co-authored-by with Assisted-by',
          policy: 'clean-disclose',
        },
        {
          label: 'clean',
          description: 'Remove all detected AI attribution traces (user accepts disclosure rules)',
          policy: 'clean',
        },
        {
          label: 'warn',
          description: 'Warn on AI footprints without altering commit messages',
          policy: 'warn',
        },
        {
          label: 'block',
          description: 'Reject commits containing AI footprints until resolved manually',
          policy: 'block',
        },
      ];
      const pick = await vscode.window.showQuickPick(items, {
        title: `Set Repository Policy (current: ${currentStatus?.policy ?? 'unknown'})`,
      });
      if (!pick) {
        return;
      }
      chosen = pick.policy;
    }

    if (!(POLICY_MODES as readonly string[]).includes(chosen)) {
      return;
    }

    if (chosen === 'clean') {
      const ack = await vscode.window.showWarningMessage(
        "Policy 'clean' removes all AI attribution traces without adding an Assisted-by trailer. Ensure this complies with your employer, school, or project disclosure rules.",
        { modal: true },
        'Enable clean Policy',
      );
      if (ack !== 'Enable clean Policy') {
        return;
      }
    }

    try {
      const writtenPath = updateRepoPolicyFile(repoRoot, chosen);
      output.appendLine(`Updated policy to '${chosen}' in ${writtenPath}`);
      void vscode.window.showInformationMessage(
        `OwnCommit policy set to '${chosen}' in ${path.basename(writtenPath)}.`,
      );
      await refreshStatus(repoRoot);
      await scmMonitor.recheckAll();
      if (dashboard.isOpen()) {
        await refreshDashboardAll(lastPreviewRange);
        dashboard.updateState({ lastActionNotice: `Policy updated to '${chosen}'.` });
      }
    } catch (err) {
      logCliError('setPolicy', err);
      void vscode.window.showErrorMessage(
        `Failed to update .owncommit.toml: ${formatErrorMessage(err)}`,
      );
    }
  };

  const runDoctorCommand = async (): Promise<void> => {
    const cwd = getActiveWorkspaceRoot();
    const { client, resolved } = createClient(cwd);
    try {
      const envelope = await client.doctor({ cwd });
      const report = envelope.data;
      output.appendLine(`=== OwnCommit Doctor (git: ${report.git_version ?? 'missing'}) ===`);
      for (const check of report.checks) {
        output.appendLine(`[${check.status.toUpperCase()}] ${check.id}: ${check.message}`);
        if (check.fix_hint) {
          output.appendLine(`       hint: ${check.fix_hint}`);
        }
      }

      if (dashboard.isOpen()) {
        dashboard.updateState({
          doctorEnvelope: envelope,
          binaryPath: resolved.command,
          binarySource: resolved.source,
        });
      }

      const fails = report.checks.filter((c: DoctorCheck) => c.status === 'fail');
      const warns = report.checks.filter((c: DoctorCheck) => c.status === 'warn');
      if (fails.length > 0) {
        const choice = await vscode.window.showErrorMessage(
          `OwnCommit Doctor found ${fails.length} failure(s): ${fails[0].message}`,
          'Open Dashboard',
          'Show Output',
        );
        if (choice === 'Open Dashboard') {
          dashboard.show();
          await refreshDashboardAll(lastPreviewRange);
        } else if (choice === 'Show Output') {
          output.show(true);
        }
      } else if (warns.length > 0) {
        const choice = await vscode.window.showWarningMessage(
          `OwnCommit Doctor passed with ${warns.length} warning(s): ${warns[0].message}`,
          'Open Dashboard',
          'Show Output',
        );
        if (choice === 'Open Dashboard') {
          dashboard.show();
          await refreshDashboardAll(lastPreviewRange);
        } else if (choice === 'Show Output') {
          output.show(true);
        }
      } else {
        void vscode.window.showInformationMessage(
          `OwnCommit Doctor passed all ${report.checks.length} checks.`,
        );
      }
    } catch (err) {
      logCliError('runDoctor', err);
      void vscode.window.showErrorMessage(`OwnCommit Doctor failed: ${formatErrorMessage(err)}`);
    }
  };

  const previewHistoryCommand = async (range?: string): Promise<void> => {
    dashboard.show();
    await refreshDashboardAll(range);
  };

  const applyHistoryCommand = async (explicitRange?: string): Promise<void> => {
    const cwd = getActiveWorkspaceRoot();
    const { client } = createClient(cwd);
    const range = explicitRange ?? lastPreviewRange;

    try {
      const previewEnv = await client.historyPreview({ cwd, range });
      const preview = previewEnv.data;

      if (preview.affected_commits_count === 0) {
        void vscode.window.showInformationMessage(
          `No commits in range '${preview.range}' require history attribution cleanup.`,
        );
        if (dashboard.isOpen()) {
          dashboard.updateState({ previewEnvelope: previewEnv });
        }
        return;
      }

      const signedNote =
        preview.signed_commits_affected > 0
          ? `\n\nWARNING: ${preview.signed_commits_affected} signed commit(s) will lose their cryptographic signatures and require re-signing.`
          : '';

      const confirm = await vscode.window.showWarningMessage(
        `Rewrite ${preview.affected_commits_count} commit(s) in '${preview.range}'?\n\nOwnCommit will create a verified git bundle backup before rewriting local history.${signedNote}`,
        { modal: true },
        'Rewrite History',
      );
      if (confirm !== 'Rewrite History') {
        return;
      }

      const applyEnv = await client.historyApply({ cwd, range, confirm: true });
      if (!applyEnv.ok) {
        const errMsg = applyEnv.errors.join('; ') || 'History apply failed.';
        void vscode.window.showErrorMessage(`History apply failed: ${errMsg}`);
        if (dashboard.isOpen()) {
          dashboard.updateState({ errorMessage: errMsg });
        }
        return;
      }

      const res = applyEnv.data;
      output.appendLine(
        `History apply rewrote ${res.rewritten_commits_count} commit(s) [backup: ${res.backup_id ?? 'none'}]`,
      );
      if (res.re_sign_hint) {
        output.appendLine(`Re-sign hint: ${res.re_sign_hint}`);
      }

      const notice = `Rewrote ${res.rewritten_commits_count} commit(s). Backup ID: ${res.backup_id ?? 'n/a'}.`;
      void vscode.window.showInformationMessage(notice);
      await refreshStatus(cwd);
      if (dashboard.isOpen()) {
        await refreshDashboardAll(range);
        dashboard.updateState({ lastActionNotice: notice });
      }
    } catch (err) {
      logCliError('applyHistory', err);
      void vscode.window.showErrorMessage(`History apply failed: ${formatErrorMessage(err)}`);
    }
  };

  const rollbackHistoryCommand = async (): Promise<void> => {
    const cwd = getActiveWorkspaceRoot();
    const { client } = createClient(cwd);

    try {
      const backupsEnv = await client.historyBackups({ cwd });
      if (backupsEnv.data.backups.length === 0) {
        void vscode.window.showInformationMessage(
          'No OwnCommit history backups found for this repository.',
        );
        return;
      }

      const latest = backupsEnv.data.backups[0];
      const confirm = await vscode.window.showWarningMessage(
        `Roll back repository refs, HEAD, and working tree to latest backup '${latest.backup_id}' (${latest.created_at_utc})?`,
        { modal: true },
        'Roll Back Latest Backup',
      );
      if (confirm !== 'Roll Back Latest Backup') {
        return;
      }

      const rollbackEnv = await client.historyRollback({ cwd, latest: true, confirm: true });
      if (!rollbackEnv.ok) {
        const errMsg = rollbackEnv.errors.join('; ') || 'History rollback failed.';
        void vscode.window.showErrorMessage(`History rollback failed: ${errMsg}`);
        return;
      }

      const res = rollbackEnv.data;
      const notice = `Rolled back to backup '${res.backup_id}' (${res.restored_refs_count} ref(s) restored).`;
      output.appendLine(notice);
      void vscode.window.showInformationMessage(notice);
      await refreshStatus(cwd);
      if (dashboard.isOpen()) {
        await refreshDashboardAll(lastPreviewRange);
        dashboard.updateState({ lastActionNotice: notice });
      }
    } catch (err) {
      logCliError('rollbackHistory', err);
      void vscode.window.showErrorMessage(`History rollback failed: ${formatErrorMessage(err)}`);
    }
  };

  const checkCommitMessageCommand = async (): Promise<void> => {
    const activeRepo = scmMonitor.getActiveRepository();
    const cwd = activeRepo?.rootUri.fsPath ?? getActiveWorkspaceRoot();
    const { client } = createClient(cwd);

    let message = activeRepo?.inputBox.value ?? '';
    let fromScmBox = Boolean(activeRepo && message.trim().length > 0);
    if (!fromScmBox) {
      const entered = await vscode.window.showInputBox({
        title: 'Check Commit Message with OwnCommit',
        prompt: 'Enter a commit message (or paste trailers) to test with --dry-run',
        placeHolder: 'feat: example\\n\\nCo-authored-by: Claude <noreply@anthropic.com>',
      });
      if (entered === undefined || entered.trim().length === 0) {
        return;
      }
      message = entered;
      fromScmBox = false;
    }

    try {
      const envelope = await client.checkMessage(message, { cwd });
      const report = envelope.data;
      output.appendLine(`=== OwnCommit Check (${report.policy} -> ${report.action}) ===`);
      for (const f of report.findings) {
        output.appendLine(`  [${f.vector}/${f.location}] ${f.tool} (${f.rule_id}): ${f.matched_text}`);
      }
      if (report.rewritten_message) {
        output.appendLine('--- Rewritten Message ---');
        output.appendLine(report.rewritten_message);
      }

      if (report.findings.length === 0) {
        void vscode.window.showInformationMessage('OwnCommit: No AI attribution footprints found.');
        return;
      }

      if (fromScmBox && activeRepo) {
        const action = await vscode.window.showWarningMessage(
          `OwnCommit found ${report.findings.length} AI footprint(s) [action: ${report.action}].`,
          'Clean SCM Message',
          'Show Output',
        );
        if (action === 'Clean SCM Message') {
          await scmMonitor.cleanCommitMessage(activeRepo);
        } else if (action === 'Show Output') {
          output.show(true);
        }
      } else {
        const action = await vscode.window.showWarningMessage(
          `OwnCommit found ${report.findings.length} AI footprint(s) [action: ${report.action}].`,
          'Show Output',
        );
        if (action === 'Show Output') {
          output.show(true);
        }
      }
    } catch (err) {
      logCliError('checkCommitMessage', err);
      void vscode.window.showErrorMessage(`Check failed: ${formatErrorMessage(err)}`);
    }
  };

  const showAuditLogCommand = async (): Promise<void> => {
    const cwd = getActiveWorkspaceRoot();
    const { client } = createClient(cwd);
    const limit = vscode.workspace.getConfiguration('owncommit').get<number>('auditLimit', 25);

    try {
      const envelope = await client.audit({ cwd, limit });
      const report = envelope.data;
      output.appendLine(
        `=== OwnCommit Audit Log (${report.count} entries, path: ${report.log_path ?? 'none'}) ===`,
      );
      if (report.entries.length === 0) {
        output.appendLine('No audit entries recorded yet.');
      } else {
        for (const e of report.entries) {
          output.appendLine(
            `${e.timestamp_utc} | stage=${e.stage} | policy=${e.policy} | action=${e.action} | tools=${e.tools.join(',') || '-'} | rules=${e.matched_rules.join(',') || '-'}`,
          );
        }
      }
      output.show(true);
      if (dashboard.isOpen()) {
        dashboard.updateState({ auditEnvelope: envelope });
      }
    } catch (err) {
      logCliError('showAuditLog', err);
      void vscode.window.showErrorMessage(`Failed to read audit log: ${formatErrorMessage(err)}`);
    }
  };

  const showAdapterGuidesCommand = async (): Promise<void> => {
    const cwd = getActiveWorkspaceRoot();
    const { client } = createClient(cwd);

    try {
      const envelope = await client.adaptersList({ cwd });
      const adapters = envelope.data.adapters;
      if (adapters.length === 0) {
        void vscode.window.showInformationMessage('No OwnCommit AI tool adapters loaded.');
        return;
      }

      const pick = await vscode.window.showQuickPick<
        vscode.QuickPickItem & { adapter: AdapterInfo }
      >(
        adapters.map((adapter) => ({
          label: adapter.display_name,
          description: `${adapter.tool} (${adapter.source})`,
          detail: adapter.disable_instructions || adapter.config_paths.join(', '),
          adapter,
        })),
        {
          title: 'OwnCommit AI Tool Disable Guides',
          placeHolder: 'Select an AI assistant to view or copy its attribution-disable snippet',
        },
      );

      if (!pick) {
        return;
      }

      const selected = pick.adapter;
      output.appendLine(`=== Adapter Guide: ${selected.display_name} (${selected.tool}) ===`);
      if (selected.source_url) {
        output.appendLine(`Docs: ${selected.source_url}`);
      }
      if (selected.config_paths.length > 0) {
        output.appendLine(`Config paths: ${selected.config_paths.join(', ')}`);
      }
      if (selected.disable_instructions) {
        output.appendLine(`Instructions: ${selected.disable_instructions}`);
      }
      if (selected.disable_snippet) {
        output.appendLine('Snippet:');
        output.appendLine(selected.disable_snippet);
      }

      if (selected.disable_snippet) {
        const choice = await vscode.window.showInformationMessage(
          `${selected.display_name}: ${selected.disable_instructions || 'See Output for disable guide.'}`,
          'Copy Snippet',
          'Show Output',
        );
        if (choice === 'Copy Snippet') {
          await vscode.env.clipboard.writeText(selected.disable_snippet);
          void vscode.window.showInformationMessage(
            `Copied ${selected.display_name} disable snippet to clipboard.`,
          );
        } else if (choice === 'Show Output') {
          output.show(true);
        }
      } else {
        output.show(true);
      }
    } catch (err) {
      logCliError('showAdapterGuides', err);
      void vscode.window.showErrorMessage(`Failed to load adapters: ${formatErrorMessage(err)}`);
    }
  };

  const showMenuCommand = async (): Promise<void> => {
    const status = lastStatus ?? (await refreshStatus());
    const policyLabel = status?.policy ?? 'unknown';
    const hooksLabel = status
      ? status.hooks_path_conflict
        ? 'Conflict'
        : status.hooks_installed
          ? `Installed (${status.hooks_mode})`
          : 'Not installed'
      : 'Unavailable';

    const items: Array<vscode.QuickPickItem & { run: () => Promise<void> | Thenable<unknown> }> = [
      {
        label: '$(dashboard) Open OwnCommit Dashboard',
        description: `Policy: ${policyLabel} · Hooks: ${hooksLabel}`,
        run: () => vscode.commands.executeCommand('owncommit.openDashboard'),
      },
      {
        label: '$(sparkle) Clean AI Attribution in SCM Commit Message',
        description: 'Inspect and clean the Source Control commit input box',
        run: () => vscode.commands.executeCommand('owncommit.cleanScmMessage'),
      },
      {
        label: '$(gear) Set Repository Policy (.owncommit.toml)',
        description: `Current: ${policyLabel}`,
        run: () => vscode.commands.executeCommand('owncommit.setPolicy'),
      },
      {
        label: '$(plug) Install Git Hooks',
        description: `Current: ${hooksLabel}`,
        run: () => vscode.commands.executeCommand('owncommit.installHooks'),
      },
      {
        label: '$(debug-disconnect) Uninstall Git Hooks',
        description: 'Restore chained pre-existing hooks',
        run: () => vscode.commands.executeCommand('owncommit.uninstallHooks'),
      },
      {
        label: '$(checklist) Run Environment Doctor',
        description: 'Verify Git, noreply identity, signing, and core.hooksPath',
        run: () => vscode.commands.executeCommand('owncommit.runDoctor'),
      },
      {
        label: '$(history) Preview History Cleanup',
        description: status ? `${status.unpushed_ai_commits_count} unpushed AI commit(s)` : undefined,
        run: () => vscode.commands.executeCommand('owncommit.previewHistory'),
      },
      {
        label: '$(discard) Roll Back Latest History Backup',
        description: 'Restore refs, HEAD, and working tree from backup bundle',
        run: () => vscode.commands.executeCommand('owncommit.rollbackHistory'),
      },
      {
        label: '$(output) View Local Audit Log',
        description: 'Privacy-safe metadata log (.owncommit-audit.log)',
        run: () => vscode.commands.executeCommand('owncommit.showAuditLog'),
      },
      {
        label: '$(book) AI Tool Disable Guides (Adapters)',
        description: 'View or copy attribution settings per AI assistant',
        run: () => vscode.commands.executeCommand('owncommit.showAdapterGuides'),
      },
      {
        label: '$(refresh) Refresh Status',
        run: () => vscode.commands.executeCommand('owncommit.refreshStatus'),
      },
      {
        label: '$(wrench) Configure Binary Path (owncommit.binaryPath)',
        run: () => vscode.commands.executeCommand('workbench.action.openSettings', 'owncommit.binaryPath'),
      },
    ];

    const picked = await vscode.window.showQuickPick(items, {
      title: 'OwnCommit Control Menu',
      placeHolder: 'Choose an OwnCommit action',
    });
    if (picked) {
      await picked.run();
    }
  };

  const dashboard = new OwnCommitDashboardPanel({
    onRefresh: refreshDashboardAll,
    onSetPolicy: setPolicy,
    onInstallHooks: installHooks,
    onUninstallHooks: uninstallHooks,
    onRunDoctor: runDoctorCommand,
    onPreviewHistory: previewHistoryCommand,
    onApplyHistory: applyHistoryCommand,
    onRollbackHistory: rollbackHistoryCommand,
    onCopyText: async (text, label) => {
      await vscode.env.clipboard.writeText(text);
      void vscode.window.showInformationMessage(`Copied ${label} to clipboard.`);
    },
  });
  context.subscriptions.push(dashboard);

  const scmMonitor = new ScmMonitor({
    getClientForRepo: (repoRoot) => createClient(repoRoot).client,
    onFindingsChanged: () => {
      const current = statusBar.getState();
      if (current.kind === 'ready') {
        statusBar.update({
          ...current,
          scmFindingsCount: scmMonitor.getTotalFindingsCount(),
        });
      }
    },
    onRepositoryStateChanged: (repoRoot) => {
      void refreshStatus(repoRoot);
    },
    onError: (msg, err) => logCliError(msg, err),
    openDashboard: async () => {
      dashboard.show();
      await refreshDashboardAll(lastPreviewRange);
    },
    runDoctor: runDoctorCommand,
  });
  context.subscriptions.push(scmMonitor);

  context.subscriptions.push(
    vscode.commands.registerCommand('owncommit.showMenu', showMenuCommand),
    vscode.commands.registerCommand('owncommit.openDashboard', async () => {
      dashboard.show();
      await refreshDashboardAll(lastPreviewRange);
    }),
    vscode.commands.registerCommand('owncommit.refreshStatus', async () => {
      await refreshStatus();
    }),
    vscode.commands.registerCommand('owncommit.installHooks', async () => {
      await installHooks();
    }),
    vscode.commands.registerCommand('owncommit.uninstallHooks', async () => {
      await uninstallHooks();
    }),
    vscode.commands.registerCommand('owncommit.setPolicy', async () => {
      await setPolicy();
    }),
    vscode.commands.registerCommand('owncommit.checkCommitMessage', checkCommitMessageCommand),
    vscode.commands.registerCommand('owncommit.cleanScmMessage', async () => {
      try {
        await scmMonitor.cleanCommitMessage();
      } catch (err) {
        logCliError('cleanScmMessage', err);
        void vscode.window.showErrorMessage(
          `Failed to clean SCM commit message: ${formatErrorMessage(err)}`,
        );
      }
    }),
    vscode.commands.registerCommand('owncommit.runDoctor', runDoctorCommand),
    vscode.commands.registerCommand('owncommit.previewHistory', async () => {
      await previewHistoryCommand();
    }),
    vscode.commands.registerCommand('owncommit.applyHistory', async () => {
      await applyHistoryCommand();
    }),
    vscode.commands.registerCommand('owncommit.rollbackHistory', rollbackHistoryCommand),
    vscode.commands.registerCommand('owncommit.showAuditLog', showAuditLogCommand),
    vscode.commands.registerCommand('owncommit.showAdapterGuides', showAdapterGuidesCommand),
  );

  const configWatcher = vscode.workspace.createFileSystemWatcher('**/.owncommit.toml');
  let configDebounceTimer: ReturnType<typeof setTimeout> | undefined;
  const triggerConfigRefresh = (uri: vscode.Uri): void => {
    if (configDebounceTimer) {
      clearTimeout(configDebounceTimer);
    }
    configDebounceTimer = setTimeout(() => {
      const repoRoot = path.dirname(uri.fsPath);
      void refreshStatus(repoRoot);
      void scmMonitor.recheckAll();
      if (dashboard.isOpen()) {
        void refreshDashboardAll(lastPreviewRange);
      }
    }, 250);
  };
  configWatcher.onDidChange(triggerConfigRefresh);
  configWatcher.onDidCreate(triggerConfigRefresh);
  configWatcher.onDidDelete(triggerConfigRefresh);
  context.subscriptions.push(configWatcher, {
    dispose: () => {
      if (configDebounceTimer) {
        clearTimeout(configDebounceTimer);
      }
    },
  });

  context.subscriptions.push(
    vscode.workspace.onDidChangeConfiguration((event) => {
      if (event.affectsConfiguration('owncommit')) {
        applyStatusBarVisibility();
        void refreshStatus();
        void scmMonitor.recheckAll();
        if (dashboard.isOpen()) {
          void refreshDashboardAll(lastPreviewRange);
        }
      }
    }),
    vscode.workspace.onDidChangeWorkspaceFolders(() => {
      void refreshStatus();
    }),
    vscode.window.onDidChangeActiveTextEditor(() => {
      void refreshStatus();
    }),
  );

  applyStatusBarVisibility();
  void (async () => {
    await scmMonitor.attach();
    await refreshStatus();
  })();
}

export function deactivate(): void {
  // All subscriptions and resources are disposed via ExtensionContext.subscriptions.
}
