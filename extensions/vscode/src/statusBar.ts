import * as vscode from 'vscode';
import { BinarySource, describeBinarySource } from './binaryResolver';
import { JsonEnvelope, StatusReport } from './types';

export type StatusBarViewState =
  | { kind: 'loading' }
  | { kind: 'missing_cli'; binaryPath: string; detail: string }
  | { kind: 'error'; message: string }
  | {
      kind: 'ready';
      envelope: JsonEnvelope<StatusReport>;
      binaryPath: string;
      binarySource: BinarySource;
      scmFindingsCount: number;
    };

export class StatusBarController implements vscode.Disposable {
  private readonly item: vscode.StatusBarItem;
  private visible = true;
  private lastState: StatusBarViewState = { kind: 'loading' };

  constructor() {
    this.item = vscode.window.createStatusBarItem(vscode.StatusBarAlignment.Left, 100);
    this.item.name = 'OwnCommit Protection Status';
    this.item.command = 'owncommit.showMenu';
    this.render();
  }

  setVisible(visible: boolean): void {
    this.visible = visible;
    if (visible) {
      this.item.show();
    } else {
      this.item.hide();
    }
  }

  update(state: StatusBarViewState): void {
    this.lastState = state;
    this.render();
  }

  getState(): StatusBarViewState {
    return this.lastState;
  }

  private render(): void {
    const state = this.lastState;
    this.item.color = undefined;

    switch (state.kind) {
      case 'loading': {
        this.item.text = '$(sync~spin) OwnCommit';
        this.item.backgroundColor = undefined;
        this.item.tooltip = 'Checking OwnCommit repository status...';
        break;
      }
      case 'missing_cli': {
        this.item.text = '$(error) OwnCommit: Missing CLI';
        this.item.backgroundColor = new vscode.ThemeColor('statusBarItem.errorBackground');
        const md = new vscode.MarkdownString();
        md.isTrusted = false;
        md.appendMarkdown('**OwnCommit CLI Not Found**\n\n');
        md.appendMarkdown(`Attempted path: \`${state.binaryPath}\`\n\n`);
        md.appendMarkdown(`${state.detail}\n\n`);
        md.appendMarkdown('Click to open the OwnCommit menu or configure `owncommit.binaryPath`.');
        this.item.tooltip = md;
        break;
      }
      case 'error': {
        this.item.text = '$(warning) OwnCommit: Error';
        this.item.backgroundColor = new vscode.ThemeColor('statusBarItem.warningBackground');
        const md = new vscode.MarkdownString();
        md.isTrusted = false;
        md.appendMarkdown('**OwnCommit Status Error**\n\n');
        md.appendMarkdown(`${state.message}\n\n`);
        md.appendMarkdown('Click to open the OwnCommit menu.');
        this.item.tooltip = md;
        break;
      }
      case 'ready': {
        this.renderReady(
          state.envelope,
          state.binaryPath,
          state.binarySource,
          state.scmFindingsCount,
        );
        break;
      }
    }

    if (this.visible) {
      this.item.show();
    } else {
      this.item.hide();
    }
  }

  private renderReady(
    envelope: JsonEnvelope<StatusReport>,
    binaryPath: string,
    binarySource: BinarySource,
    scmFindingsCount: number,
  ): void {
    const data = envelope.data;
    const unpushedSuffix =
      data.unpushed_ai_commits_count > 0
        ? ` · ${data.unpushed_ai_commits_count} unpushed AI`
        : '';
    const scmSuffix = scmFindingsCount > 0 ? ` · ${scmFindingsCount} in msg` : '';

    if (!data.repo_root) {
      this.item.text = `$(shield) OwnCommit: No Git Repo${scmSuffix}`;
      this.item.backgroundColor =
        scmFindingsCount > 0
          ? new vscode.ThemeColor('statusBarItem.warningBackground')
          : undefined;
    } else if (data.hooks_path_conflict) {
      this.item.text = `$(warning) OwnCommit: Conflict${unpushedSuffix}${scmSuffix}`;
      this.item.backgroundColor = new vscode.ThemeColor('statusBarItem.warningBackground');
    } else if (!data.hooks_installed) {
      this.item.text = `$(warning) OwnCommit: Hooks Off (${data.policy})${unpushedSuffix}${scmSuffix}`;
      this.item.backgroundColor = new vscode.ThemeColor('statusBarItem.warningBackground');
    } else {
      this.item.text = `$(shield) OwnCommit: ${data.policy}${unpushedSuffix}${scmSuffix}`;
      this.item.backgroundColor =
        data.unpushed_ai_commits_count > 0 || scmFindingsCount > 0 || !data.resolved_identity
          ? new vscode.ThemeColor('statusBarItem.warningBackground')
          : undefined;
    }

    const md = new vscode.MarkdownString();
    md.isTrusted = false;
    md.appendMarkdown('**OwnCommit Protection Status**\n\n');
    md.appendMarkdown(`- **Repository:** \`${data.repo_root ?? '(none)'}\`\n`);
    md.appendMarkdown(`- **Policy:** \`${data.policy}\`\n`);
    md.appendMarkdown(
      `- **Hooks:** ${data.hooks_installed ? 'Installed' : 'Not installed'} (\`${data.hooks_mode}\`)\n`,
    );
    if (data.hooks_path_conflict) {
      md.appendMarkdown('- **Hooks Conflict:** `core.hooksPath` override detected\n');
    }
    if (data.resolved_identity) {
      md.appendMarkdown(
        `- **Identity:** ${data.resolved_identity.name} <${data.resolved_identity.email}> (\`${data.resolved_identity.source}\`)\n`,
      );
    } else {
      md.appendMarkdown('- **Identity:** Not configured (run `owncommit init`)\n');
    }
    md.appendMarkdown(`- **Unpushed AI commits:** ${data.unpushed_ai_commits_count}\n`);
    if (scmFindingsCount > 0) {
      md.appendMarkdown(`- **SCM commit box:** ${scmFindingsCount} AI footprint(s) detected\n`);
    }
    md.appendMarkdown(`- **CLI:** \`${binaryPath}\` (${describeBinarySource(binarySource)})\n`);

    if (envelope.warnings.length > 0) {
      md.appendMarkdown('\n**Warnings:**\n');
      for (const warning of envelope.warnings) {
        md.appendMarkdown(`- ${warning}\n`);
      }
    }
    if (envelope.errors.length > 0) {
      md.appendMarkdown('\n**Errors:**\n');
      for (const err of envelope.errors) {
        md.appendMarkdown(`- ${err}\n`);
      }
    }

    md.appendMarkdown('\nClick to open the OwnCommit control menu.');
    this.item.tooltip = md;
  }

  dispose(): void {
    this.item.dispose();
  }
}
