import * as crypto from 'node:crypto';
import * as vscode from 'vscode';
import {
  AdaptersList,
  AuditReport,
  DoctorCheckStatus,
  DoctorReport,
  HistoryBackupsReport,
  HistoryPreviewReport,
  JsonEnvelope,
  POLICY_MODES,
  PolicyMode,
  StatusReport,
} from './types';

export interface DashboardDataState {
  repoRoot?: string;
  binaryPath?: string;
  binarySource?: string;
  statusEnvelope?: JsonEnvelope<StatusReport>;
  doctorEnvelope?: JsonEnvelope<DoctorReport>;
  previewEnvelope?: JsonEnvelope<HistoryPreviewReport>;
  backupsEnvelope?: JsonEnvelope<HistoryBackupsReport>;
  auditEnvelope?: JsonEnvelope<AuditReport>;
  adaptersEnvelope?: JsonEnvelope<AdaptersList>;
  previewRange?: string;
  errorMessage?: string;
  lastActionNotice?: string;
  loading?: boolean;
}

export interface DashboardActions {
  onRefresh: (previewRange?: string) => Promise<void>;
  onSetPolicy: (policy: PolicyMode) => Promise<void>;
  onInstallHooks: (global: boolean) => Promise<void>;
  onUninstallHooks: (global: boolean) => Promise<void>;
  onRunDoctor: () => Promise<void>;
  onPreviewHistory: (range?: string) => Promise<void>;
  onApplyHistory: (range?: string) => Promise<void>;
  onRollbackHistory: () => Promise<void>;
  onCopyText: (text: string, label: string) => Promise<void>;
}

const HTML_ESCAPE_MAP: Record<string, string> = {
  '&': '&amp;',
  '<': '&lt;',
  '>': '&gt;',
  '"': '&quot;',
  "'": '&#39;',
  '`': '&#96;',
};

export function escapeHtml(raw: string): string {
  return raw.replace(/[&<>"'`]/g, (ch) => HTML_ESCAPE_MAP[ch] ?? ch);
}

function generateNonce(): string {
  return crypto.randomBytes(16).toString('base64');
}

function doctorBadgeClass(status: DoctorCheckStatus): string {
  switch (status) {
    case 'pass':
      return 'badge-pass';
    case 'warn':
      return 'badge-warn';
    case 'fail':
      return 'badge-fail';
  }
}

function actionBadgeClass(action: string): string {
  switch (action) {
    case 'modified':
      return 'badge-info';
    case 'warned':
      return 'badge-warn';
    case 'blocked':
      return 'badge-fail';
    default:
      return 'badge-pass';
  }
}

export function renderDashboardHtml(state: DashboardDataState, nonce: string): string {
  const safeNonce = escapeHtml(nonce);
  const status = state.statusEnvelope?.data;
  const doctor = state.doctorEnvelope?.data;
  const preview = state.previewEnvelope?.data;
  const backups = state.backupsEnvelope?.data;
  const audit = state.auditEnvelope?.data;
  const adapters = state.adaptersEnvelope?.data;

  const statusWarnings = state.statusEnvelope?.warnings ?? [];
  const statusErrors = state.statusEnvelope?.errors ?? [];
  const previewWarnings = state.previewEnvelope?.warnings ?? [];
  const previewErrors = state.previewEnvelope?.errors ?? [];

  const activePolicy = status?.policy;

  const policyButtonsHtml = POLICY_MODES.map((mode) => {
    const isActive = activePolicy === mode;
    const cls = isActive ? 'btn btn-primary' : 'btn btn-secondary';
    const label = mode === 'clean-disclose' ? 'clean-disclose (default)' : mode;
    return `<button type="button" class="${cls}" data-action="setPolicy" data-policy="${escapeHtml(mode)}"${isActive ? ' aria-current="true"' : ''}>${escapeHtml(label)}</button>`;
  }).join('');

  const bannerHtmlParts: string[] = [];
  if (state.loading) {
    bannerHtmlParts.push('<div class="banner banner-info">Refreshing OwnCommit data...</div>');
  }
  if (state.lastActionNotice) {
    bannerHtmlParts.push(
      `<div class="banner banner-info">${escapeHtml(state.lastActionNotice)}</div>`,
    );
  }
  if (state.errorMessage) {
    bannerHtmlParts.push(
      `<div class="banner banner-error">${escapeHtml(state.errorMessage)}</div>`,
    );
  }
  for (const err of [...statusErrors, ...previewErrors]) {
    bannerHtmlParts.push(`<div class="banner banner-error">${escapeHtml(err)}</div>`);
  }
  for (const warn of [...statusWarnings, ...previewWarnings]) {
    bannerHtmlParts.push(`<div class="banner banner-warn">${escapeHtml(warn)}</div>`);
  }

  const identityHtml = status?.resolved_identity
    ? `${escapeHtml(status.resolved_identity.name)} &lt;${escapeHtml(status.resolved_identity.email)}&gt; <span class="muted">(${escapeHtml(status.resolved_identity.source)})</span>`
    : '<span class="badge badge-fail">Not configured</span>';

  const hooksHtml = status
    ? status.hooks_path_conflict
      ? `<span class="badge badge-warn">Conflict (${escapeHtml(status.hooks_mode)})</span>`
      : status.hooks_installed
        ? `<span class="badge badge-pass">Installed (${escapeHtml(status.hooks_mode)})</span>`
        : '<span class="badge badge-warn">Not installed</span>'
    : '<span class="muted">Unavailable</span>';

  const doctorRowsHtml = doctor
    ? doctor.checks
        .map(
          (check) => `
          <tr>
            <td><span class="badge ${doctorBadgeClass(check.status)}">${escapeHtml(check.status.toUpperCase())}</span></td>
            <td><code>${escapeHtml(check.id)}</code></td>
            <td>
              <div>${escapeHtml(check.message)}</div>
              ${check.fix_hint ? `<div class="muted small">Hint: ${escapeHtml(check.fix_hint)}</div>` : ''}
            </td>
          </tr>`,
        )
        .join('')
    : '<tr><td colspan="3" class="muted">Run Doctor to inspect Git, identity, and hook health.</td></tr>';

  const previewRowsHtml =
    preview && preview.commits.length > 0
      ? preview.commits
          .map((commit) => {
            const shortSha = commit.sha.slice(0, 8);
            const authorHtml = commit.new_author
              ? `<div><span class="diff-del">${escapeHtml(commit.old_author)}</span></div><div><span class="diff-add">${escapeHtml(commit.new_author)}</span></div>`
              : `<span>${escapeHtml(commit.old_author)}</span>`;
            const removedHtml =
              commit.removed_trailers.length > 0
                ? commit.removed_trailers
                    .map((t) => `<div class="diff-del">- ${escapeHtml(t)}</div>`)
                    .join('')
                : '<span class="muted">-</span>';
            const addedHtml =
              commit.added_trailers.length > 0
                ? commit.added_trailers
                    .map((t) => `<div class="diff-add">+ ${escapeHtml(t)}</div>`)
                    .join('')
                : '<span class="muted">-</span>';

            return `
            <tr>
              <td><code title="${escapeHtml(commit.sha)}">${escapeHtml(shortSha)}</code></td>
              <td>${commit.is_signed ? '<span class="badge badge-warn">Signed</span>' : '<span class="muted">No</span>'}</td>
              <td>${authorHtml}</td>
              <td>${removedHtml}</td>
              <td>${addedHtml}</td>
            </tr>`;
          })
          .join('')
      : `<tr><td colspan="5" class="muted">${preview ? 'No commits in range need attribution cleanup.' : 'Click Preview to scan commits.'}</td></tr>`;

  const backupsInfoHtml = backups
    ? backups.backups.length > 0
      ? `Latest backup: <code>${escapeHtml(backups.backups[0].backup_id)}</code> (${escapeHtml(backups.backups[0].created_at_utc)}) · Total backups: ${backups.count}`
      : 'No history backups recorded yet.'
    : 'Backup list unavailable.';

  const auditRowsHtml =
    audit && audit.entries.length > 0
      ? audit.entries
          .map(
            (entry) => `
            <tr>
              <td><code>${escapeHtml(entry.timestamp_utc)}</code></td>
              <td><code>${escapeHtml(entry.stage)}</code></td>
              <td><code>${escapeHtml(entry.policy)}</code></td>
              <td><span class="badge ${actionBadgeClass(entry.action)}">${escapeHtml(entry.action)}</span></td>
              <td>${entry.tools.length > 0 ? escapeHtml(entry.tools.join(', ')) : '<span class="muted">-</span>'}</td>
              <td>${entry.matched_rules.length > 0 ? escapeHtml(entry.matched_rules.join(', ')) : '<span class="muted">-</span>'}</td>
            </tr>`,
          )
          .join('')
      : '<tr><td colspan="6" class="muted">No audit log entries recorded yet.</td></tr>';

  const adaptersCardsHtml =
    adapters && adapters.adapters.length > 0
      ? adapters.adapters
          .map(
            (adapter) => `
            <div class="adapter-card">
              <div class="adapter-header">
                <strong>${escapeHtml(adapter.display_name)}</strong>
                <span class="muted"><code>${escapeHtml(adapter.tool)}</code> · ${escapeHtml(adapter.source)}</span>
              </div>
              <div class="small muted">Config paths: ${adapter.config_paths.length > 0 ? adapter.config_paths.map((p) => `<code>${escapeHtml(p)}</code>`).join(', ') : 'none'}</div>
              ${adapter.disable_instructions ? `<p class="small">${escapeHtml(adapter.disable_instructions)}</p>` : ''}
              ${
                adapter.disable_snippet
                  ? `<pre class="snippet"><code>${escapeHtml(adapter.disable_snippet)}</code></pre>
                     <button type="button" class="btn btn-secondary btn-small" data-action="copyAdapterSnippet" data-tool="${escapeHtml(adapter.tool)}">Copy Snippet</button>`
                  : ''
              }
            </div>`,
          )
          .join('')
      : '<p class="muted">Adapter metadata unavailable.</p>';

  const applyDisabled = !preview || preview.affected_commits_count === 0;
  const rollbackDisabled = !backups || backups.count === 0;

  return `<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="UTF-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1.0" />
  <meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'nonce-${safeNonce}'; script-src 'nonce-${safeNonce}';" />
  <title>OwnCommit Dashboard</title>
  <style nonce="${safeNonce}">
    :root {
      --border: var(--vscode-panel-border, rgba(128, 128, 128, 0.3));
      --card-bg: var(--vscode-editorWidget-background, rgba(128, 128, 128, 0.08));
      --muted: var(--vscode-descriptionForeground, #888);
    }
    body {
      font-family: var(--vscode-font-family, system-ui, sans-serif);
      font-size: var(--vscode-font-size, 13px);
      color: var(--vscode-foreground);
      background: var(--vscode-editor-background);
      margin: 0;
      padding: 16px 20px 32px;
      line-height: 1.45;
    }
    h1, h2 {
      margin: 0 0 10px;
      font-weight: 600;
    }
    h1 { font-size: 1.35rem; }
    h2 { font-size: 1.05rem; border-bottom: 1px solid var(--border); padding-bottom: 6px; }
    .header {
      display: flex;
      flex-wrap: wrap;
      align-items: center;
      justify-content: space-between;
      gap: 12px;
      margin-bottom: 16px;
    }
    .toolbar {
      display: flex;
      flex-wrap: wrap;
      gap: 8px;
      align-items: center;
    }
    .section {
      background: var(--card-bg);
      border: 1px solid var(--border);
      border-radius: 6px;
      padding: 14px 16px;
      margin-bottom: 16px;
    }
    .grid {
      display: grid;
      grid-template-columns: repeat(auto-fit, minmax(220px, 1fr));
      gap: 12px;
      margin-bottom: 12px;
    }
    .kv-label {
      font-size: 0.85em;
      color: var(--muted);
      margin-bottom: 3px;
    }
    .kv-value {
      word-break: break-word;
    }
    .btn {
      cursor: pointer;
      border: 1px solid var(--border);
      border-radius: 4px;
      padding: 5px 11px;
      font-size: 0.92em;
      font-family: inherit;
    }
    .btn:disabled {
      opacity: 0.5;
      cursor: not-allowed;
    }
    .btn-primary {
      background: var(--vscode-button-background, #0e639c);
      color: var(--vscode-button-foreground, #ffffff);
      border-color: transparent;
    }
    .btn-secondary {
      background: var(--vscode-button-secondaryBackground, rgba(128, 128, 128, 0.2));
      color: var(--vscode-button-secondaryForeground, inherit);
    }
    .btn-danger {
      background: var(--vscode-inputValidation-errorBackground, #5a1d1d);
      color: var(--vscode-errorForeground, #f48771);
      border-color: var(--vscode-inputValidation-errorBorder, #be1100);
    }
    .btn-small {
      padding: 3px 8px;
      font-size: 0.85em;
    }
    .banner {
      padding: 8px 12px;
      border-radius: 4px;
      margin-bottom: 10px;
      border-left: 3px solid;
    }
    .banner-info {
      background: var(--vscode-inputValidation-infoBackground, rgba(0, 122, 204, 0.14));
      border-color: var(--vscode-inputValidation-infoBorder, #007acc);
    }
    .banner-warn {
      background: var(--vscode-inputValidation-warningBackground, rgba(204, 167, 0, 0.14));
      border-color: var(--vscode-inputValidation-warningBorder, #cca700);
    }
    .banner-error {
      background: var(--vscode-inputValidation-errorBackground, rgba(244, 71, 71, 0.14));
      border-color: var(--vscode-inputValidation-errorBorder, #f14c4c);
    }
    .badge {
      display: inline-block;
      padding: 1px 7px;
      border-radius: 10px;
      font-size: 0.82em;
      font-weight: 600;
      border: 1px solid var(--border);
    }
    .badge-pass { color: #3fb950; border-color: rgba(63, 185, 80, 0.45); }
    .badge-warn { color: #d29922; border-color: rgba(210, 153, 34, 0.45); }
    .badge-fail { color: #f85149; border-color: rgba(248, 81, 73, 0.45); }
    .badge-info { color: #58a6ff; border-color: rgba(88, 166, 255, 0.45); }
    table {
      width: 100%;
      border-collapse: collapse;
      margin-top: 8px;
    }
    th, td {
      text-align: left;
      padding: 7px 8px;
      border-bottom: 1px solid var(--border);
      vertical-align: top;
    }
    th {
      font-size: 0.85em;
      color: var(--muted);
      font-weight: 600;
    }
    input[type="text"] {
      background: var(--vscode-input-background, transparent);
      color: var(--vscode-input-foreground, inherit);
      border: 1px solid var(--vscode-input-border, var(--border));
      border-radius: 4px;
      padding: 5px 8px;
      min-width: 220px;
      font-family: inherit;
    }
    code {
      font-family: var(--vscode-editor-font-family, monospace);
      font-size: 0.92em;
    }
    pre.snippet {
      background: var(--vscode-textBlockQuote-background, rgba(128, 128, 128, 0.14));
      padding: 8px 10px;
      border-radius: 4px;
      overflow-x: auto;
      margin: 6px 0 8px;
    }
    .diff-del { color: var(--vscode-gitDecoration-deletedResourceForeground, #f14c4c); }
    .diff-add { color: var(--vscode-gitDecoration-addedResourceForeground, #73c991); }
    .muted { color: var(--muted); }
    .small { font-size: 0.88em; }
    .adapters-grid {
      display: grid;
      grid-template-columns: repeat(auto-fit, minmax(280px, 1fr));
      gap: 10px;
      margin-top: 8px;
    }
    .adapter-card {
      border: 1px solid var(--border);
      border-radius: 5px;
      padding: 10px 12px;
    }
    .adapter-header {
      display: flex;
      justify-content: space-between;
      gap: 8px;
      margin-bottom: 4px;
    }
  </style>
</head>
<body>
  <div class="header">
    <div>
      <h1>OwnCommit Control Dashboard</h1>
      <div class="small muted">
        CLI: <code>${escapeHtml(state.binaryPath ?? 'unknown')}</code>
        ${state.binarySource ? `(${escapeHtml(state.binarySource)})` : ''}
      </div>
    </div>
    <div class="toolbar">
      <button type="button" class="btn btn-primary" data-action="refreshAll">Refresh All</button>
      <button type="button" class="btn btn-secondary" data-action="runDoctor">Run Doctor</button>
      <button type="button" class="btn btn-secondary" data-action="installHooksLocal">Install Local Hooks</button>
      <button type="button" class="btn btn-secondary" data-action="installHooksGlobal">Install Global Hooks</button>
      <button type="button" class="btn btn-secondary" data-action="uninstallHooks">Uninstall Local Hooks</button>
    </div>
  </div>

  ${bannerHtmlParts.join('\n')}

  <section class="section">
    <h2>Repository Status &amp; Policy (.owncommit.toml)</h2>
    <div class="grid">
      <div>
        <div class="kv-label">Repository Root</div>
        <div class="kv-value"><code>${escapeHtml(status?.repo_root ?? '(not in a Git repository)')}</code></div>
      </div>
      <div>
        <div class="kv-label">Hooks Protection</div>
        <div class="kv-value">${hooksHtml}</div>
      </div>
      <div>
        <div class="kv-label">Resolved Owner Identity (User-Only)</div>
        <div class="kv-value">${identityHtml}</div>
      </div>
      <div>
        <div class="kv-label">Unpushed AI Commits</div>
        <div class="kv-value"><strong>${status ? status.unpushed_ai_commits_count : 0}</strong></div>
      </div>
    </div>
    <div class="kv-label">Switch Repository Policy (Safety Rule 10.2 preserves [ci], allowlist, and [[rules]] without identity keys)</div>
    <div class="toolbar">
      ${policyButtonsHtml}
    </div>
  </section>

  <section class="section">
    <h2>History Preview &amp; Safe Rewrite</h2>
    <div class="toolbar">
      <input type="text" id="history-range-input" placeholder="Range (default: @{u}..HEAD or recent)" value="${escapeHtml(state.previewRange ?? '')}" />
      <button type="button" class="btn btn-secondary" data-action="previewHistory">Preview History</button>
      <button type="button" class="btn btn-primary" data-action="applyHistory"${applyDisabled ? ' disabled' : ''}>Apply History Cleanup...</button>
      <button type="button" class="btn btn-danger" data-action="rollbackHistory"${rollbackDisabled ? ' disabled' : ''}>Roll Back Latest Backup...</button>
    </div>
    <p class="small muted">
      ${preview ? `Range: <code>${escapeHtml(preview.range)}</code> · Scanned: ${preview.total_commits_scanned} · Affected: ${preview.affected_commits_count} · Signed affected: ${preview.signed_commits_affected}` : 'Run Preview to inspect unpushed or range commits.'}
      <br />
      ${backupsInfoHtml}
    </p>
    ${
      preview && preview.signed_commits_affected > 0
        ? `<div class="banner banner-warn">${preview.signed_commits_affected} signed commit(s) will lose cryptographic signatures on rewrite and require re-signing afterward.</div>`
        : ''
    }
    <table>
      <thead>
        <tr>
          <th>SHA</th>
          <th>Signature</th>
          <th>Author Change</th>
          <th>Removed Trailers</th>
          <th>Added Trailers</th>
        </tr>
      </thead>
      <tbody>
        ${previewRowsHtml}
      </tbody>
    </table>
  </section>

  <section class="section">
    <h2>Doctor Diagnostics ${doctor?.git_version ? `<span class="small muted">(Git ${escapeHtml(doctor.git_version)})</span>` : ''}</h2>
    <table>
      <thead>
        <tr>
          <th>Status</th>
          <th>Check ID</th>
          <th>Details</th>
        </tr>
      </thead>
      <tbody>
        ${doctorRowsHtml}
      </tbody>
    </table>
  </section>

  <section class="section">
    <h2>Recent Local Audit Log ${audit ? `<span class="small muted">(${audit.count} entries, zero source code stored)</span>` : ''}</h2>
    <table>
      <thead>
        <tr>
          <th>UTC Timestamp</th>
          <th>Stage</th>
          <th>Policy</th>
          <th>Action</th>
          <th>Tools</th>
          <th>Matched Rules</th>
        </tr>
      </thead>
      <tbody>
        ${auditRowsHtml}
      </tbody>
    </table>
  </section>

  <section class="section">
    <h2>AI Tool Disable Guides (Adapters)</h2>
    <div class="adapters-grid">
      ${adaptersCardsHtml}
    </div>
  </section>

  <script nonce="${safeNonce}">
    (function () {
      const vscode = acquireVsCodeApi();
      document.addEventListener('click', function (event) {
        const target = event.target instanceof Element ? event.target.closest('[data-action]') : null;
        if (!target || target.hasAttribute('disabled')) {
          return;
        }
        const action = target.getAttribute('data-action');
        const rangeEl = document.getElementById('history-range-input');
        const rangeVal = rangeEl && 'value' in rangeEl ? String(rangeEl.value || '').trim() : '';
        const msg = { type: action };
        if (action === 'setPolicy') {
          msg.policy = target.getAttribute('data-policy') || '';
        } else if (action === 'previewHistory' || action === 'applyHistory' || action === 'refreshAll') {
          msg.range = rangeVal;
        } else if (action === 'copyAdapterSnippet') {
          msg.tool = target.getAttribute('data-tool') || '';
        }
        vscode.postMessage(msg);
      });
    })();
  </script>
</body>
</html>`;
}

export class OwnCommitDashboardPanel implements vscode.Disposable {
  private panel: vscode.WebviewPanel | null = null;
  private state: DashboardDataState = {};
  private readonly actions: DashboardActions;

  constructor(actions: DashboardActions) {
    this.actions = actions;
  }

  isOpen(): boolean {
    return this.panel !== null;
  }

  show(): void {
    if (this.panel) {
      this.panel.reveal(vscode.ViewColumn.One);
      return;
    }

    this.panel = vscode.window.createWebviewPanel(
      'owncommitDashboard',
      'OwnCommit Dashboard',
      vscode.ViewColumn.One,
      {
        enableScripts: true,
        retainContextWhenHidden: true,
        localResourceRoots: [],
      },
    );

    this.panel.onDidDispose(() => {
      this.panel = null;
    });

    this.panel.webview.onDidReceiveMessage((rawMsg: unknown) => {
      void this.handleMessage(rawMsg);
    });

    this.render();
  }

  updateState(partial: Partial<DashboardDataState>): void {
    this.state = { ...this.state, ...partial };
    this.render();
  }

  getState(): DashboardDataState {
    return this.state;
  }

  private render(): void {
    if (!this.panel) {
      return;
    }
    const nonce = generateNonce();
    this.panel.webview.html = renderDashboardHtml(this.state, nonce);
  }

  private async handleMessage(rawMsg: unknown): Promise<void> {
    if (typeof rawMsg !== 'object' || rawMsg === null) {
      return;
    }
    const msg = rawMsg as Record<string, unknown>;
    const type = typeof msg.type === 'string' ? msg.type : '';
    const range = typeof msg.range === 'string' && msg.range.trim().length > 0
      ? msg.range.trim()
      : undefined;

    switch (type) {
      case 'refreshAll':
        await this.actions.onRefresh(range);
        break;
      case 'runDoctor':
        await this.actions.onRunDoctor();
        break;
      case 'installHooksLocal':
        await this.actions.onInstallHooks(false);
        break;
      case 'installHooksGlobal':
        await this.actions.onInstallHooks(true);
        break;
      case 'uninstallHooks':
        await this.actions.onUninstallHooks(false);
        break;
      case 'setPolicy': {
        const rawPolicy = typeof msg.policy === 'string' ? msg.policy : '';
        if ((POLICY_MODES as readonly string[]).includes(rawPolicy)) {
          await this.actions.onSetPolicy(rawPolicy as PolicyMode);
        }
        break;
      }
      case 'previewHistory':
        await this.actions.onPreviewHistory(range);
        break;
      case 'applyHistory':
        await this.actions.onApplyHistory(range);
        break;
      case 'rollbackHistory':
        await this.actions.onRollbackHistory();
        break;
      case 'copyAdapterSnippet': {
        const tool = typeof msg.tool === 'string' ? msg.tool : '';
        const adapter = this.state.adaptersEnvelope?.data.adapters.find((a) => a.tool === tool);
        if (adapter && adapter.disable_snippet) {
          await this.actions.onCopyText(
            adapter.disable_snippet,
            `${adapter.display_name} disable snippet`,
          );
        }
        break;
      }
      default:
        break;
    }
  }

  dispose(): void {
    this.panel?.dispose();
    this.panel = null;
  }
}
