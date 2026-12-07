# OwnCommit IDE Extension

Keep Git commit author and contributor attribution accurate across AI coding assistants — directly inside **VS Code**, **Cursor**, **Antigravity**, and **Windsurf** without touching the terminal.

## Features

- **Status Bar Protection Indicator**: Shows active policy (`OwnCommit: clean-disclose`), unpushed AI commit counts, `Hooks Off`, `Conflict` (`core.hooksPath` override), or `Missing CLI`.
- **Real-Time Source Control Monitoring**: Integrates with the built-in `vscode.git` extension to inspect the commit message box as you type (`owncommit check --message ... --dry-run --json`) and provides a one-click **Clean AI Attribution in Commit Message** action.
- **Interactive Dashboard**:
  - Live repository status, resolved owner identity, and hook installation controls (`local` / `global` / `uninstall`).
  - Safe `.owncommit.toml` policy switcher (`clean-disclose`, `clean`, `warn`, `block`) that preserves existing `[ci]`, `allowlist`, and `[[rules]]` sections and enforces **Safety Rule 10.2** (never writes identity fields into repository config).
  - Environment diagnostics (`owncommit doctor --json`) with actionable fix hints.
  - Graphical **History Preview** table (`owncommit history preview --json`) showing affected and signed commits, plus native confirmation modals before `history apply --confirm` and `history rollback --latest --confirm`.
  - Privacy-safe **Local Audit Log** viewer (`owncommit audit --json`) and **AI Tool Disable Guides** (`owncommit adapters list --json`).

## Compatibility

Built for VS Code Extension API `^1.90.0` with zero runtime npm dependencies. Works across:

- Visual Studio Code
- Cursor
- Antigravity
- Windsurf

## Binary Resolution Order

The extension connects to the `owncommit` Rust CLI via `--json` (`schema_version: "1.0"`) and resolves the executable in this order:

1. Configured path (`owncommit.binaryPath`)
2. Bundled VSIX binary (`<extension>/bin/<platform>-<arch>/owncommit[.exe]` or `<extension>/bin/owncommit[.exe]`)
3. Workspace release build (`<repo>/target/release/owncommit[.exe]`)
4. `owncommit` on system `PATH`

## Extension Settings

| Setting | Default | Description |
| :--- | :--- | :--- |
| `owncommit.binaryPath` | `""` | Explicit path to the `owncommit` CLI executable. |
| `owncommit.autoCheckScmInput` | `true` | Automatically check the SCM commit message input box (debounced). |
| `owncommit.scmDebounceMs` | `400` | Debounce delay in milliseconds for SCM commit message checks. |
| `owncommit.showStatusBar` | `true` | Show the OwnCommit indicator in the Status Bar. |
| `owncommit.installWithPrePush` | `false` | Include `--with-pre-push` when installing Git hooks from the IDE. |
| `owncommit.auditLimit` | `25` | Maximum number of recent audit log entries displayed. |

## Commands

- `OwnCommit: Show Control Menu` (`owncommit.showMenu`)
- `OwnCommit: Open Dashboard` (`owncommit.openDashboard`)
- `OwnCommit: Refresh Status` (`owncommit.refreshStatus`)
- `OwnCommit: Install Git Hooks` (`owncommit.installHooks`)
- `OwnCommit: Uninstall Git Hooks` (`owncommit.uninstallHooks`)
- `OwnCommit: Set Repository Policy` (`owncommit.setPolicy`)
- `OwnCommit: Check Commit Message` (`owncommit.checkCommitMessage`)
- `OwnCommit: Clean AI Attribution in Commit Message` (`owncommit.cleanScmMessage`)
- `OwnCommit: Run Doctor` (`owncommit.runDoctor`)
- `OwnCommit: Preview History Cleanup` (`owncommit.previewHistory`)
- `OwnCommit: Apply History Cleanup` (`owncommit.applyHistory`)
- `OwnCommit: Roll Back Latest History Backup` (`owncommit.rollbackHistory`)
- `OwnCommit: Show Audit Log` (`owncommit.showAuditLog`)
- `OwnCommit: Show AI Tool Disable Guides` (`owncommit.showAdapterGuides`)
