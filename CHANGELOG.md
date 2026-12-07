# Changelog

All notable changes to **OwnCommit** are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
Versions `0.1.0` through `0.4.0` represent the pre-release engineering phases leading up to the initial `1.0.0` public release, and `1.5.0` introduces the Phase 6 IDE extension and VSIX packaging pipeline.

---

## [1.5.0] - 2026-12-07

### Phase 6 — IDE Extension & VSIX Packaging

#### Added
- **VS Code / Cursor / Antigravity / Windsurf Extension (`extensions/vscode`):**
  - Zero-runtime-dependency (`dependencies: {}`) TypeScript extension (`engines.vscode: ^1.90.0`) communicating with the `owncommit` Rust CLI over `--json` (`schema_version: "1.0"`).
  - Modular extension sources under `extensions/vscode/src/`: `types.ts`, `binaryResolver.ts`, `cliClient.ts` (`execFile` without shell interpolation + schema validation), `repoConfig.ts` (policy updates preserving `[ci]`/`[[rules]]` and enforcing Safety Rule 10.2), `statusBar.ts`, `scmMonitor.ts` (`vscode.git` debounced commit message monitoring + one-click `owncommit.cleanScmMessage`), `dashboardPanel.ts` (nonce CSP + escaped HTML Webview with native confirmation modals before `history apply --confirm` and `history rollback --latest --confirm`), and `extension.ts` wiring 14 `owncommit.*` commands and SCM menus.
  - Node 22 built-in test suites (`extensions/vscode/test/{binaryResolver,repoConfig,cliClient}.test.ts`) verifying binary resolution precedence, Safety Rule 10.2 TOML preservation, schema mismatch handling, and end-to-end execution against `target/release/owncommit`.
- **Offline VSIX Bundler (`scripts/package-vsix.py`):**
  - Pure Python 3 standard-library (`zipfile` + `xml.sax.saxutils`) VSIX packager bundling `package.json`, compiled `out/**` (excluding test and map artifacts), `README.md`, `LICENSE`, `adapters/**`, and optional platform-specific `owncommit` binary (`extension/bin/<platform>-<arch>/owncommit[.exe]`) with valid `[Content_Types].xml` and `extension.vsixmanifest`.
- **CI & Release Automation:**
  - `.github/workflows/ci.yml`: added `vscode-extension` job running Node 22 compilation, `npm --prefix extensions/vscode test`, and VSIX packaging smoke checks.
  - `.github/workflows/release.yml`: updated tag release matrix to compile `extensions/vscode`, package platform-specific `.vsix` archives alongside CLI `.tar.gz`/`.zip` archives, and include `.vsix` artifacts in `SHA256SUMS.txt` and GitHub Releases.

#### Changed
- Updated `README.md` and `docs/user-guide.md` with Phase 6 IDE extension installation, usage, settings, and local `.vsix` build instructions.

---

## [1.0.0] - 2026-12-07

### Phase 5 — Public Release & Cross-Platform Packaging

#### Added
- **Cross-Platform CI & Release Workflows:**
  - `.github/workflows/ci.yml`: matrix CI checks across `ubuntu-latest`, `macos-latest`, and `windows-latest` running `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace`.
  - `.github/workflows/release.yml`: tag-triggered (`v*.*.*`) release builds for `x86_64-unknown-linux-gnu`, `x86_64-apple-darwin`, `aarch64-apple-darwin`, and `x86_64-pc-windows-msvc` with `.tar.gz`/`.zip` bundles, `SHA256SUMS.txt` checksums, and GitHub Release publishing.
- **Local Packaging & Installer Scripts:**
  - `scripts/package-release.sh`: reproducible local release packager creating `dist/owncommit-v<version>-<target>.tar.gz` (binary + `README.md` + `LICENSE` + `adapters/`) and `SHA256SUMS.txt`.
  - `scripts/install.sh`: POSIX `sh` installer supporting archive installation with SHA-256 verification and local source installation.
- **Public Documentation Suite:**
  - `LICENSE` (MIT License).
  - `CHANGELOG.md` covering Phases 1 through 5.
  - `CONTRIBUTING.md` with workspace architecture, check commands, and step-by-step instructions for adding/testing TOML adapters without modifying `owncommit-core`.
  - `docs/user-guide.md`: comprehensive Persian user guide covering installation, under-5-minute onboarding, all CLI commands/flags, multi-identity `path_mappings`, and `core.hooksPath` coexistence.
  - `docs/faq.md`: Persian ethical and technical FAQ covering `Assisted-by:` transparency vs. credit, academic/employer/open-source policies, GPG/SSH signing and history SHA changes, GitHub `noreply` email & Contributors graph cache delay, Husky/`pre-commit` chaining, zero telemetry, and Fail-Open behavior.

#### Changed
- Bumped workspace crate version in `Cargo.toml` to `1.0.0`.
- Updated `README.md` for the `v1.0.0` public release with quick install, `<5-minute` quickstart, and complete documentation index.

---

## [0.4.0] - 2026-12-07

### Phase 4 — CI Action & Team Config

#### Added
- **CI Pull Request Evaluator (`owncommit ci`):**
  - New `crates/owncommit-core/src/ci.rs` module and `owncommit ci` CLI command evaluating PR commit ranges (`--base`, `--head`, `--range`), PR titles/bodies (`--pr-title`, `--pr-body`, `--event-path` / `GITHUB_EVENT_PATH`), and fail modes (`--fail-on policy|any-finding|never`).
  - Auto-detection of `GITHUB_BASE_REF`, `GITHUB_SHA`, `GITHUB_EVENT_PATH`, and `GITHUB_STEP_SUMMARY`.
  - GitHub Actions workflow annotations (`--github-annotations`) and Markdown step summary output (`--github-step-summary`).
  - Explicit **R4 Squash Merge risk** detection and warnings whenever PR commits contain AI `Co-authored-by:` trailers.
  - Versioned JSON output (`command: "ci"`, `schema_version: "1.0"`) documented in `docs/json-contract-v1.md` Section 9.
- **Team Configuration (`[ci]` in `.owncommit.toml`):**
  - Added `[ci]` support (`fail_on`, `check_pr_body`, `squash_warning`) across repository `.owncommit.toml` and user configuration with strict precedence (`CLI > Repo > User > Git local > Built-in defaults`).
  - Extended Safety Rule 10.2 enforcement in `crates/owncommit-core/src/config.rs` so identity keys inside both top-level `.owncommit.toml` and `[ci]` are ignored with a warning.
- **GitHub Action & Guide:**
  - Composite GitHub Action (`action.yml`) with inputs (`base-ref`, `head-ref`, `policy`, `fail-on`, `check-pr-body`, `working-directory`, `binary-path`) and outputs (`ok`, `commits-scanned`, `affected-commits-count`, `findings-count`).
  - Ready-to-use workflow template `.github/workflows/owncommit-pr.yml` and documentation in `docs/team-ci-guide.md`.

---

## [0.3.0] - 2026-12-07

### Phase 3 — Safe History Rewriter

#### Added
- **History Rewrite Engine (`crates/owncommit-core/src/history.rs`):**
  - `owncommit history preview` (`--range`, `--branch`, `--all`, `--policy`, `--json`): non-mutating inspection reporting affected commits, old/new author changes, trailer additions/removals, signed commit counts (`%G?` and `gpgsig` header inspection, including signed descendants), and remote reachability warnings (`git push --force-with-lease`).
  - `owncommit history apply` (`--confirm` / `--yes`): verified `git bundle` + JSON manifest backup under `<git_dir>/owncommit/backups/` protected by `rewrite.lock`, clean working tree check (ignoring untracked audit logs), byte-safe `&[u8]` `git fast-export` / `git fast-import` stream transformation preserving binary blobs, Persian UTF-8 text, merge commits, tags, timestamps/timezones, and unaffected ancestor SHAs (`--reference-excluded-parents`).
  - `owncommit history backups` and `owncommit history rollback` (`<backup-id>` | `--latest`, `--confirm` / `--yes`): full ref, `HEAD`, and worktree restoration from verified bundles, including deletion of post-backup refs.
  - `FR-14` re-signing hints for affected GPG/SSH signed commits, `old_sha -> new_sha` mappings, and privacy-safe audit logging (`history.apply`, `history.rollback`).
  - Documented `history.apply`, `history.backups`, and `history.rollback` JSON contracts in `docs/json-contract-v1.md`.

---

## [0.2.0] - 2026-12-07

### Phase 2 — Data-Driven Adapters & Privacy-Safe Audit Log

#### Added
- **Data-Driven AI Tool Adapters (`adapters/`, `crates/owncommit-core/src/adapters.rs`):**
  - Added 7 built-in TOML adapters embedded at compile time: `claude-code`, `aider`, `github-copilot`, `cursor`, `codex-cli`, `gemini-cli`, and `windsurf`, plus `adapters/README.md`.
  - Dynamic runtime adapter loading and precedence override (`built-in` < `~/.config/owncommit/adapters` < `<repo_root>/.owncommit/adapters` < `$OWNCOMMIT_ADAPTERS_DIR`) enabling new tools without modifying or recompiling `owncommit-core` (`NFR-08`).
  - `owncommit adapters [list | show <tool>] [--json]` CLI subcommands.
- **Privacy-Safe Local Audit Log (`crates/owncommit-core/src/audit.rs`):**
  - Append-only JSONL audit logging (`.owncommit-audit.log`, configurable via `audit_enabled` / `audit_log_path` / `$OWNCOMMIT_AUDIT_LOG`) strictly omitting source code, diffs, file paths, commit messages, and emails.
  - Path sanitization rejecting absolute paths, `..` traversal, and `.git` targets inside repo `.owncommit.toml`.
  - `owncommit audit [--limit <N>] [--export <path>] [--json]` CLI command and fail-open audit recording across hooks and `check --apply`.
- **Expanded Policy & Hook Coverage:**
  - Added `warn` and `block` policies alongside `clean-disclose` and `clean`, generic `[bot]` fallback (`ai-bot`), default non-AI automation bot allowlist (`dependabot[bot]`, `renovate[bot]`, `github-actions[bot]`, etc.), and optional `pre-push` hook installation (`--with-pre-push`).

---

## [0.1.0] - 2026-12-07

### Phase 1 — Core MVP, Multi-Identity & Git Hooks

#### Added
- **Cargo Workspace Architecture:**
  - `crates/owncommit-core`: pure domain library for AI footprint detection (`R1`/`R2`/`R5`), policy evaluation, identity resolution, hook management, and diagnostics using Rust's linear-time `regex` crate (`NFR-09`).
  - `crates/owncommit-cli`: fast single-binary CLI (`owncommit`) and Git hook entrypoint (`hook`) with versioned JSON envelopes (`schema_version: "1.0"`).
- **CLI Commands & Hook Lifecycle:**
  - Implemented `init`, `install`, `uninstall`, `status`, `check` (`--file`, `--message`/`-m`, `--author`, `--range`, `--unpushed`, `--policy`, `--dry-run`, `--apply`, `--json`), `doctor`, and internal `hook` (`pre-commit`, `commit-msg`, `pre-push`).
  - Multi-identity user config (`~/.config/owncommit/config.toml`) with `[identities.*]` and `[[path_mappings]]` (`path_prefix` and `remote_pattern`), `.git/config` fallback, and Safety Rule 10.2 preventing repo configs from overriding user identity.
  - `core.hooksPath` awareness and safe chaining (`*.owncommit-prev`) with Husky, Lefthook, `pre-commit`, and pre-existing user hooks.
  - Human `Co-authored-by:` preservation, Conventional Commits / UTF-8 / CRLF / trailing Git comment preservation, idempotent `Assisted-by:` disclosure, and default Fail-Open hook mode (`strict = false`).
