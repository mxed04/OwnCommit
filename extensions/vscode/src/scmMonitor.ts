import * as path from 'node:path';
import * as vscode from 'vscode';
import { OwnCommitClient } from './cliClient';
import { CheckReport, PolicyMode } from './types';

interface GitInputBox {
  value: string;
  readonly onDidChange: vscode.Event<string>;
}

interface GitRepositoryState {
  readonly onDidChange: vscode.Event<void>;
}

export interface GitRepository {
  readonly rootUri: vscode.Uri;
  readonly inputBox: GitInputBox;
  readonly state: GitRepositoryState;
  readonly ui?: {
    readonly selected?: boolean;
  };
}

interface GitAPI {
  readonly repositories: GitRepository[];
  readonly onDidOpenRepository: vscode.Event<GitRepository>;
  readonly onDidCloseRepository: vscode.Event<GitRepository>;
}

interface GitExtension {
  readonly enabled: boolean;
  readonly onDidChangeEnablement?: vscode.Event<boolean>;
  getAPI(version: 1): GitAPI;
}

interface RepoWatcherState {
  repo: GitRepository;
  disposables: vscode.Disposable[];
  debounceTimer?: ReturnType<typeof setTimeout>;
  checkSeq: number;
  lastFindings: CheckReport | null;
  lastNotifiedSignature: string;
}

export interface ScmMonitorCallbacks {
  getClientForRepo: (repoRoot: string) => OwnCommitClient;
  onFindingsChanged: (totalFindings: number) => void;
  onRepositoryStateChanged: (repoRoot: string) => void;
  onError: (message: string, err: unknown) => void;
  openDashboard: () => Promise<void>;
  runDoctor: () => Promise<void>;
}

export class ScmMonitor implements vscode.Disposable {
  private readonly callbacks: ScmMonitorCallbacks;
  private readonly watchers = new Map<string, RepoWatcherState>();
  private readonly disposables: vscode.Disposable[] = [];
  private gitApi: GitAPI | null = null;
  private repoActivityTimer?: ReturnType<typeof setTimeout>;
  private disposed = false;

  constructor(callbacks: ScmMonitorCallbacks) {
    this.callbacks = callbacks;
  }

  async attach(): Promise<boolean> {
    const gitExtension = vscode.extensions.getExtension<GitExtension>('vscode.git');
    if (!gitExtension) {
      return false;
    }

    try {
      if (!gitExtension.isActive) {
        await gitExtension.activate();
      }
      const exportsObj = gitExtension.exports;
      if (!exportsObj || typeof exportsObj.getAPI !== 'function') {
        return false;
      }

      if (typeof exportsObj.onDidChangeEnablement === 'function') {
        this.disposables.push(
          exportsObj.onDidChangeEnablement((enabled) => {
            if (enabled) {
              this.bindGitApi(exportsObj.getAPI(1));
            } else {
              this.clearAllWatchers();
            }
          }),
        );
      }

      if (!exportsObj.enabled) {
        return false;
      }

      const api = exportsObj.getAPI(1);
      this.bindGitApi(api);
      return true;
    } catch (err) {
      this.callbacks.onError('Failed to connect to built-in vscode.git extension', err);
      return false;
    }
  }

  private bindGitApi(api: GitAPI): void {
    if (this.disposed || this.gitApi === api) {
      return;
    }
    this.gitApi = api;

    for (const repo of api.repositories) {
      this.watchRepository(repo);
    }

    this.disposables.push(
      api.onDidOpenRepository((repo) => {
        this.watchRepository(repo);
        this.callbacks.onRepositoryStateChanged(repo.rootUri.fsPath);
      }),
      api.onDidCloseRepository((repo) => {
        this.unwatchRepository(repo);
      }),
    );
  }

  private watchRepository(repo: GitRepository): void {
    const key = repo.rootUri.toString();
    if (this.watchers.has(key)) {
      return;
    }

    const state: RepoWatcherState = {
      repo,
      disposables: [],
      checkSeq: 0,
      lastFindings: null,
      lastNotifiedSignature: '',
    };

    state.disposables.push(
      repo.inputBox.onDidChange((value) => {
        this.scheduleMessageCheck(key, value);
      }),
      repo.state.onDidChange(() => {
        if (this.repoActivityTimer) {
          clearTimeout(this.repoActivityTimer);
        }
        this.repoActivityTimer = setTimeout(() => {
          if (!this.disposed) {
            this.callbacks.onRepositoryStateChanged(repo.rootUri.fsPath);
          }
        }, 600);
      }),
    );

    this.watchers.set(key, state);

    if (repo.inputBox.value.trim().length > 0 && this.isAutoCheckEnabled()) {
      this.scheduleMessageCheck(key, repo.inputBox.value);
    }
  }

  private unwatchRepository(repo: GitRepository): void {
    const key = repo.rootUri.toString();
    const state = this.watchers.get(key);
    if (!state) {
      return;
    }
    if (state.debounceTimer) {
      clearTimeout(state.debounceTimer);
    }
    for (const d of state.disposables) {
      d.dispose();
    }
    this.watchers.delete(key);
    void this.syncFindingsContext();
  }

  private clearAllWatchers(): void {
    for (const state of this.watchers.values()) {
      if (state.debounceTimer) {
        clearTimeout(state.debounceTimer);
      }
      for (const d of state.disposables) {
        d.dispose();
      }
    }
    this.watchers.clear();
    void this.syncFindingsContext();
  }

  private isAutoCheckEnabled(): boolean {
    return vscode.workspace
      .getConfiguration('owncommit')
      .get<boolean>('autoCheckScmInput', true);
  }

  private getDebounceMs(): number {
    const raw = vscode.workspace
      .getConfiguration('owncommit')
      .get<number>('scmDebounceMs', 400);
    return Math.min(5000, Math.max(100, Number.isFinite(raw) ? raw : 400));
  }

  private scheduleMessageCheck(repoKey: string, value: string): void {
    const state = this.watchers.get(repoKey);
    if (!state) {
      return;
    }

    if (state.debounceTimer) {
      clearTimeout(state.debounceTimer);
      state.debounceTimer = undefined;
    }

    state.checkSeq += 1;
    const seq = state.checkSeq;

    if (!this.isAutoCheckEnabled() || value.trim().length === 0) {
      state.lastFindings = null;
      state.lastNotifiedSignature = '';
      void this.syncFindingsContext();
      return;
    }

    state.debounceTimer = setTimeout(() => {
      void this.runMessageCheck(repoKey, seq, value);
    }, this.getDebounceMs());
  }

  private async runMessageCheck(repoKey: string, seq: number, text: string): Promise<void> {
    const state = this.watchers.get(repoKey);
    if (!state || this.disposed) {
      return;
    }

    try {
      const repoRoot = state.repo.rootUri.fsPath;
      const client = this.callbacks.getClientForRepo(repoRoot);
      const envelope = await client.checkMessage(text, { cwd: repoRoot });

      if (this.disposed || state.checkSeq !== seq || state.repo.inputBox.value !== text) {
        return;
      }

      const report = envelope.data;
      state.lastFindings = report.findings.length > 0 ? report : null;
      await this.syncFindingsContext();

      if (report.findings.length === 0) {
        state.lastNotifiedSignature = '';
        return;
      }

      const signature = [
        report.policy,
        report.action,
        ...report.findings.map((f) => `${f.rule_id}:${f.matched_text}`),
      ].join('|');

      if (signature === state.lastNotifiedSignature) {
        return;
      }
      state.lastNotifiedSignature = signature;

      const toolsList = Array.from(new Set(report.findings.map((f) => f.tool))).join(', ');

      if (report.r2_author_violation) {
        const choice = await vscode.window.showWarningMessage(
          `OwnCommit: AI author/committer identity (${toolsList}) detected. Run Doctor to verify owner identity.`,
          'Run Doctor',
          'Open Dashboard',
        );
        if (choice === 'Run Doctor') {
          await this.callbacks.runDoctor();
        } else if (choice === 'Open Dashboard') {
          await this.callbacks.openDashboard();
        }
        return;
      }

      if (report.rewritten_message !== null) {
        const choice = await vscode.window.showWarningMessage(
          `OwnCommit detected ${report.findings.length} AI attribution footprint(s) (${toolsList}) in the SCM commit message.`,
          'Clean Message',
          'Open Dashboard',
        );
        if (choice === 'Clean Message') {
          await this.cleanCommitMessage(state.repo);
        } else if (choice === 'Open Dashboard') {
          await this.callbacks.openDashboard();
        }
      } else {
        const choice = await vscode.window.showWarningMessage(
          `OwnCommit detected ${report.findings.length} AI footprint(s) (${toolsList}) under '${report.policy}' policy.`,
          'Clean Message',
          'Open Dashboard',
        );
        if (choice === 'Clean Message') {
          await this.cleanCommitMessage(state.repo);
        } else if (choice === 'Open Dashboard') {
          await this.callbacks.openDashboard();
        }
      }
    } catch (err) {
      this.callbacks.onError('SCM commit message check failed', err);
    }
  }

  private async syncFindingsContext(): Promise<void> {
    let totalFindings = 0;
    for (const state of this.watchers.values()) {
      if (state.lastFindings) {
        totalFindings += state.lastFindings.findings.length;
      }
    }
    await vscode.commands.executeCommand('setContext', 'owncommit.scmHasFindings', totalFindings > 0);
    this.callbacks.onFindingsChanged(totalFindings);
  }

  getRepositories(): GitRepository[] {
    return this.gitApi ? [...this.gitApi.repositories] : [];
  }

  getActiveRepository(preferredPath?: string): GitRepository | null {
    const repos = this.getRepositories();
    if (repos.length === 0) {
      return null;
    }

    const candidatePath =
      preferredPath ?? vscode.window.activeTextEditor?.document.uri.fsPath;
    if (candidatePath) {
      const normalizedFile = path.resolve(candidatePath);
      const matching = repos
        .filter((r) => {
          const root = path.resolve(r.rootUri.fsPath);
          const rel = path.relative(root, normalizedFile);
          return rel === '' || (!rel.startsWith('..') && !path.isAbsolute(rel));
        })
        .sort((a, b) => b.rootUri.fsPath.length - a.rootUri.fsPath.length);
      if (matching.length > 0) {
        return matching[0];
      }
    }

    const selected = repos.find((r) => r.ui?.selected);
    return selected ?? repos[0];
  }

  getTotalFindingsCount(): number {
    let count = 0;
    for (const state of this.watchers.values()) {
      if (state.lastFindings) {
        count += state.lastFindings.findings.length;
      }
    }
    return count;
  }

  async recheckAll(): Promise<void> {
    for (const [key, state] of this.watchers.entries()) {
      if (state.repo.inputBox.value.trim().length > 0 && this.isAutoCheckEnabled()) {
        state.checkSeq += 1;
        await this.runMessageCheck(key, state.checkSeq, state.repo.inputBox.value);
      } else {
        state.lastFindings = null;
        state.lastNotifiedSignature = '';
      }
    }
    await this.syncFindingsContext();
  }

  async cleanCommitMessage(explicitRepo?: GitRepository): Promise<boolean> {
    const repo =
      explicitRepo ??
      (await this.pickRepoForCleaning());
    if (!repo) {
      void vscode.window.showInformationMessage(
        'No active Git repository found in Source Control.',
      );
      return false;
    }

    const rawMessage = repo.inputBox.value;
    if (rawMessage.trim().length === 0) {
      void vscode.window.showInformationMessage(
        'The Source Control commit message box is empty.',
      );
      return false;
    }

    const repoRoot = repo.rootUri.fsPath;
    const client = this.callbacks.getClientForRepo(repoRoot);
    const envelope = await client.checkMessage(rawMessage, { cwd: repoRoot });
    const report = envelope.data;

    if (report.findings.length === 0) {
      const state = this.watchers.get(repo.rootUri.toString());
      if (state) {
        state.lastFindings = null;
        state.lastNotifiedSignature = '';
      }
      await this.syncFindingsContext();
      void vscode.window.showInformationMessage(
        'No AI attribution footprints found in the Source Control commit message.',
      );
      return false;
    }

    if (report.rewritten_message !== null) {
      repo.inputBox.value = report.rewritten_message;
      const state = this.watchers.get(repo.rootUri.toString());
      if (state) {
        state.lastFindings = null;
        state.lastNotifiedSignature = '';
      }
      await this.syncFindingsContext();
      void vscode.window.showInformationMessage(
        `OwnCommit cleaned ${report.findings.length} AI footprint(s) [policy: ${report.policy}].`,
      );
      return true;
    }

    if (report.r2_author_violation && report.findings.every((f) => f.vector === 'R2')) {
      void vscode.window.showWarningMessage(
        'OwnCommit detected an AI author/committer identity (R2), which must be fixed in Git/OwnCommit identity config rather than the commit message.',
      );
      return false;
    }

    const overrideChoice = await vscode.window.showQuickPick<{
      label: string;
      description: string;
      policy: PolicyMode;
    }>(
      [
        {
          label: 'Convert AI Co-authored-by to Assisted-by',
          description: 'Apply clean-disclose rewrite to the SCM commit box',
          policy: 'clean-disclose',
        },
        {
          label: 'Remove all AI attribution traces',
          description: 'Apply clean rewrite to the SCM commit box',
          policy: 'clean',
        },
      ],
      {
        title: `Repository policy '${report.policy}' does not auto-rewrite messages`,
        placeHolder: 'Choose how to rewrite the Source Control commit message box',
      },
    );

    if (!overrideChoice) {
      return false;
    }

    const overrideEnvelope = await client.checkMessage(rawMessage, {
      cwd: repoRoot,
      policy: overrideChoice.policy,
    });
    if (overrideEnvelope.data.rewritten_message !== null) {
      repo.inputBox.value = overrideEnvelope.data.rewritten_message;
      const state = this.watchers.get(repo.rootUri.toString());
      if (state) {
        state.lastFindings = null;
        state.lastNotifiedSignature = '';
      }
      await this.syncFindingsContext();
      void vscode.window.showInformationMessage(
        `OwnCommit rewrote commit message using '${overrideChoice.policy}'.`,
      );
      return true;
    }

    return false;
  }

  private async pickRepoForCleaning(): Promise<GitRepository | null> {
    const withFindings = Array.from(this.watchers.values())
      .filter((w) => (w.lastFindings?.findings.length ?? 0) > 0)
      .map((w) => w.repo);

    if (withFindings.length === 1) {
      return withFindings[0];
    }
    if (withFindings.length > 1) {
      const picked = await vscode.window.showQuickPick(
        withFindings.map((repo) => ({
          label: path.basename(repo.rootUri.fsPath) || repo.rootUri.fsPath,
          description: repo.rootUri.fsPath,
          repo,
        })),
        {
          title: 'Select Git repository commit message to clean',
        },
      );
      return picked?.repo ?? null;
    }

    return this.getActiveRepository();
  }

  dispose(): void {
    this.disposed = true;
    if (this.repoActivityTimer) {
      clearTimeout(this.repoActivityTimer);
    }
    this.clearAllWatchers();
    while (this.disposables.length > 0) {
      this.disposables.pop()?.dispose();
    }
  }
}
