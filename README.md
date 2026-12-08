<div align="center">
  <img src="extensions/vscode/resources/icon.png" alt="OwnCommit Icon" width="96" />
  <h1>OwnCommit</h1>
  <p><strong>Keep Git commit and contributor attribution accurate when coding with AI assistants.</strong></p>
  <p>
    Fast native Rust CLI &amp; Git hooks &bull; Data-driven tool adapters &bull; Safe history rewriter &bull; GitHub Action &bull; IDE Extension
  </p>

  <p>
    <a href="CHANGELOG.md"><img src="https://img.shields.io/badge/CLI-v1.0.0-10B981?style=flat-square" alt="CLI v1.0.0" /></a>
    <a href="extensions/vscode/README.md"><img src="https://img.shields.io/badge/IDE%20Extension-v1.5.0-38BDF8?style=flat-square" alt="IDE Extension v1.5.0" /></a>
    <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-blue?style=flat-square" alt="License: MIT" /></a>
    <img src="https://img.shields.io/badge/Telemetry-Zero-0F172A?style=flat-square" alt="Zero Telemetry" />
  </p>

  <img src="docs/assets/hero-banner.jpg" alt="OwnCommit Attribution Shield Banner" width="100%" />
</div>

---

## Why OwnCommit?

When coding with AI assistants (such as **Claude Code**, **Aider**, **GitHub Copilot**, **Cursor**, **OpenAI Codex CLI**, **Gemini CLI**, or **Windsurf**), tools often inject their own identity into your Git commits—either as `Co-authored-by:` trailers or directly into `Author` / `Committer` fields.

GitHub builds repository **Contributors** graphs and contribution credit from commit `Author` emails and `Co-authored-by:` trailers. As a result, AI tools end up listed alongside human contributors on repositories you own, review, and maintain.

**OwnCommit** solves this cleanly from one unified layer:
* **Responsible Attribution (`Credit`):** Keeps your developer identity on commits you review and commit.
* **Configurable Transparency (`Disclosure`):** Optionally retains a **non-contributor** `Assisted-by: <Tool>` trailer (default mode) so AI assistance remains transparent without polluting the GitHub Contributors list.
* **Cross-Tool Consistency:** Enforces one policy across all AI assistants on your machine, in CI Pull Requests, and inside your IDE.

---

## Key Features

* **Real-Time Git Hook Guard (`pre-commit`, `commit-msg`, optional `pre-push`):**
  Detects AI footprints in `Author`/`Committer` (`R2`), `Co-authored-by:` trailers (`R1`), and commit body footers (`R5`) in milliseconds—running before GPG/SSH signing so cryptographic commit signatures stay valid.
* **Human & Automation Safety (`FR-05`, `FR-06`):**
  Never alters real human co-authors (e.g., pair-programming teammates) or legitimate non-AI automation bots (`dependabot[bot]`, `renovate[bot]`, `github-actions[bot]`, `pre-commit-ci[bot]`, `codecov[bot]`, `snyk-bot`).
* **7 Built-in Adapters + Zero-Recompile Extensibility (`NFR-08`):**
  Ships with data-driven TOML adapters in [`adapters/`](adapters/README.md) and loads custom `.toml` rules at runtime from `~/.config/owncommit/adapters/`, `<repo>/.owncommit/adapters/`, or `$OWNCOMMIT_ADAPTERS_DIR`.
* **Safe History Rewriting & Full Rollback (`owncommit history`):**
  Provides non-destructive previews (`preview`), verifiable `git bundle` + JSON manifest backups, byte-safe `fast-export`/`fast-import` rewrites (`apply --confirm`) preserving timestamps/binary blobs/UTF-8, and complete `rollback` restoration.
* **GitHub Actions PR Guard (`owncommit ci` / `action.yml`):**
  Evaluates PR commit ranges and PR bodies, warns on **GitHub Squash Merge (`R4`)** trailer re-introduction risks, emits GitHub workflow annotations + Markdown step summaries, and supports team `[ci]` config in `.owncommit.toml`.
* **Security & Privacy First:**
  Zero telemetry, privacy-safe local audit log (`.owncommit-audit.log` stores no source code, diffs, commit messages, or emails), ReDoS-immune linear-time `regex` matching, Fail-Open hook default (`strict = false`), and **Safety Rule 10.2** (owner identity is never read from repository files).

---

## Policy Modes

<p align="center">
  <img src="docs/assets/policy-filter.jpg" alt="OwnCommit Policy Filtering" width="100%" />
</p>

| Policy Mode | Behavior | Effect on GitHub Contributors | Best For |
| :--- | :--- | :--- | :--- |
| **`clean-disclose`** *(default)* | Removes AI `Co-authored-by:` trailers & promo footers (`R1`/`R5`); appends a single idempotent `Assisted-by: <Tool>` trailer; blocks `R2` `Author`/`Committer` overrides pre-signing. | Only responsible human developer & human co-authors | Personal projects, coursework, freelance work, transparent teams |
| **`clean`** | Strips all detected AI attribution traces without adding `Assisted-by:`; blocks `R2` pre-signing. | Only responsible human developer & human co-authors | Personal repositories with no AI disclosure policy *(see [Disclaimer](#disclaimer--responsible-use))* |
| **`warn`** | Logs findings and prints warnings without modifying messages or blocking commits. | Unchanged | Initial repository auditing and team rollout |
| **`block`** | Rejects commits/PRs containing AI attribution until resolved manually. | Prevents uncleaned commits | Strict CI gates and enforced team repositories |

---

## Architecture & Ecosystem

<p align="center">
  <img src="docs/assets/ecosystem-arch.jpg" alt="OwnCommit CLI, GitHub Actions CI, and IDE Extension Ecosystem" width="100%" />
</p>

```mermaid
flowchart LR
    Dev["Developer + AI Assistant"] --> Hook["Git Hooks / CLI / IDE Extension"]
    Hook --> Core["owncommit-core (Pure Rust)"]
    Core -->|"clean-disclose"| Msg["Clean Author + Assisted-by Trailer"]
    Core -->|"R2 AI Author"| Stop["Block Pre-Signing + Guidance"]
    Msg --> Push["git push"]
    Push --> CI["owncommit ci (GitHub Action)"]
    CI --> GH["Clean GitHub Contributors Graph"]
```

### Repository Structure

| Path | Description |
| :--- | :--- |
| [`crates/owncommit-core`](crates/owncommit-core/src/lib.rs) | Pure Rust library: AI rule engine, message/trailer parser, multi-identity resolver, policy engine, hook chaining, history rewriter, audit log, diagnostics, and CI evaluator. |
| [`crates/owncommit-cli`](crates/owncommit-cli/src/main.rs) | Native CLI binary (`owncommit`) and Git hook entrypoint with versioned `--json` contract (`schema_version: "1.0"`). |
| [`adapters/`](adapters/README.md) | Data-driven TOML rules & source-disable instructions for `claude-code`, `aider`, `github-copilot`, `cursor`, `codex-cli`, `gemini-cli`, and `windsurf`. |
| [`extensions/vscode`](extensions/vscode/README.md) | Zero-runtime-dependency IDE extension (`v1.5.0`) for **VS Code, Cursor, Antigravity, and Windsurf** (Status Bar, live SCM commit watcher, Webview dashboard, modal history confirmation). |
| [`action.yml`](action.yml) & [`.github/workflows/`](.github/workflows/owncommit-pr.yml) | Composite GitHub Action for PR checks, multi-OS CI matrix (`ci.yml`), and automated cross-platform release workflow (`release.yml`). |
| [`scripts/`](scripts/package-release.sh) | Reproducible CLI archive packager (`package-release.sh`), POSIX installer (`install.sh`), and Python VSIX bundler (`package-vsix.py`). |

---

## Quick Installation

### 1. Install CLI from Release Archive (Linux / macOS / Windows)

Prebuilt archives for `x86_64-unknown-linux-gnu`, `x86_64-apple-darwin`, `aarch64-apple-darwin`, and `x86_64-pc-windows-msvc`—along with `SHA256SUMS.txt`—are published on the [GitHub Releases](https://github.com/mxcd04/OwnCommit/releases) page.

On Linux and macOS, verify the checksum and install with [`scripts/install.sh`](scripts/install.sh):

```bash
./scripts/install.sh \
  --from-archive owncommit-v1.0.0-x86_64-unknown-linux-gnu.tar.gz \
  --checksums SHA256SUMS.txt
```

### 2. Build & Install from Source

```bash
# Install into ~/.local/bin (or pass --prefix <dir>)
./scripts/install.sh

# Or build directly with Cargo (Rust Edition 2024)
cargo build --release -p owncommit-cli
```

### 3. Install or Package the IDE Extension (`.vsix`)

Download a platform `.vsix` bundle (with the compiled Rust binary included) from Releases, or build it locally:

```bash
# Install into VS Code (also compatible with Cursor, Antigravity, Windsurf)
code --install-extension owncommit-vscode-1.5.0-linux-x64.vsix

# Or build locally (pure Python 3 stdlib, zero npm runtime dependencies)
cargo build --release -p owncommit-cli
npm --prefix extensions/vscode run compile
python3 scripts/package-vsix.py --binary target/release/owncommit
```

---

## 5-Minute Quickstart & CLI Reference

```bash
# 1. Configure your personal owner identity, repo policy (.owncommit.toml), and Git hooks
owncommit init --name "Your Name" --email "ID+username@users.noreply.github.com" --install

# 2. Verify Git setup, GitHub noreply alignment, and Husky/core.hooksPath compatibility
owncommit doctor
owncommit status --json

# 3. Preview cleaning on a sample message without modifying anything
owncommit check --dry-run --message $'feat: add auth\n\nCo-authored-by: Claude <noreply@anthropic.com>\n'

# 4. Make a normal commit (cleaned automatically pre-signing in commit-msg hook)
git commit -m "feat: add auth" -m "Co-authored-by: Claude <noreply@anthropic.com>"

# 5. Inspect adapters, local privacy-safe audit log, and commit history
owncommit adapters list
owncommit adapters show claude-code
owncommit audit --limit 20
owncommit history preview
```

### All CLI Commands

| Command | Purpose |
| :--- | :--- |
| `owncommit init` | Configure user identity profiles (`--name`, `--email`, `--profile`, `--global`) and/or repo `.owncommit.toml` (`--policy`, `--install`). |
| `owncommit install` | Install `pre-commit` & `commit-msg` hooks (add `--with-pre-push`, `--global`, `--force`), chaining pre-existing hooks safely. |
| `owncommit uninstall` | Remove OwnCommit-managed hooks and restore any chained previous hooks. |
| `owncommit status [--json]` | Show active policy, hook state, `core.hooksPath` conflict status, resolved identity, and unpushed AI commit count. |
| `owncommit check` | Check `--file`, `--message`, `--unpushed`, or `--range` (`--dry-run`, `--apply`, `--policy`, `--json`). |
| `owncommit doctor [--json]` | Diagnose Git availability, owner identity, GitHub `noreply` format, hook status, `core.hooksPath` conflicts, and signing state. |
| `owncommit adapters` | `list` all built-in + external TOML adapters or `show <tool>` details and source-disable snippets (`--json`). |
| `owncommit audit` | View (`--limit N`) or export (`--export <path>`) privacy-safe local JSONL audit records (`--json`). |
| `owncommit history` | `preview`, `apply --confirm` (with verified `git bundle` backup), `backups`, and `rollback --confirm` (`--json`). |
| `owncommit ci` | Evaluate PR commits and metadata in CI (`--base`, `--head`, `--range`, `--fail-on`, `--github-annotations`, `--github-step-summary`, `--json`). |

---

## GitHub Actions CI & Team Configuration

Commit a `.owncommit.toml` file to standardize team rules (`FR-15`) and PR checks (`FR-13`) without ever exposing personal identities (**Safety Rule 10.2**):

```toml
policy = "clean-disclose"
strict = false
audit_enabled = true

allowlist = [
  "dependabot[bot]",
  "renovate[bot]",
]

[ci]
fail_on = "policy"        # "policy" | "any-finding" | "never"
check_pr_body = true      # Inspect PR title/body from GITHUB_EVENT_PATH
squash_warning = true     # Warn on R4 Squash Merge Co-authored-by re-introduction
```

Add the PR guard workflow (see [`.github/workflows/owncommit-pr.yml`](.github/workflows/owncommit-pr.yml)):

```yaml
- uses: actions/checkout@v4
  with:
    fetch-depth: 0
- uses: mxcd04/OwnCommit@v1.0.0
  with:
    base-ref: ${{ github.base_ref }}
```

See the full [Team Configuration & CI Guide](docs/team-ci-guide.md) for details on preventing **R4 Squash Merge** trailer leaks.

---

## Documentation Index

| Document | Language | Contents |
| :--- | :---: | :--- |
| [Team Configuration & CI Guide](docs/team-ci-guide.md) | English | `.owncommit.toml` `[ci]` schema, Safety Rule 10.2, GitHub Action, and Squash Merge prevention |
| [IDE Extension Documentation](extensions/vscode/README.md) | English | VS Code / Cursor / Antigravity / Windsurf commands, settings, and dashboard usage |
| [Adapters Guide](adapters/README.md) | English | Built-in adapters, priority order, and custom TOML rule schema |
| [Contributing Guide](CONTRIBUTING.md) | English | Local dev checks, workspace architecture, and adding new tool adapters |
| [Changelog](CHANGELOG.md) | English | SemVer release history (`v0.1.0` through `v1.5.0`) |
| [JSON Contract (`v1.0`)](docs/json-contract-v1.md) | Persian / JSON | Machine-readable `--json` output specification for CLI, CI, and IDE extension |
| [User Guide](docs/user-guide.md) | Persian | Complete CLI reference, under-5-minute onboarding, `path_mappings`, and VSIX usage |
| [Ethical & Technical FAQ](docs/faq.md) | Persian | Credit vs. transparency, academic/workplace rules, GPG/SSH signing, `noreply`, Husky |
| [Specification & Roadmap (`v0.2`)](docs/spec-v0.2.md) | Persian | Full functional/non-functional requirements, 3-layer architecture, and roadmap |
| [Phase 0 Findings](docs/phase0-findings.md) | Persian | Empirical Git verification (`A1`–`A7`) and AI tool behavior matrix |

---

## Disclaimer & Responsible Use

1. **Attribution, Not Concealment:** OwnCommit is designed to ensure that the human developer who directs, reviews, tests, and accepts responsibility for code is properly credited as the Git `Author` and GitHub Contributor—rather than an automated AI brand account. Its default policy (`clean-disclose`) preserves transparency via a non-contributor `Assisted-by:` trailer.
2. **Institutional & Organizational Compliance:** You are solely responsible for complying with your university academic integrity policies, employer contracts, client agreements, AI tool Terms of Service, and open-source project guidelines regarding AI disclosure. Do **not** use `clean` mode or OwnCommit to conceal AI usage where disclosure is required by policy, law, or contract.
3. **No Identity Forgery:** OwnCommit only applies identities explicitly configured by you in your own local configuration and provides no capability to impersonate other individuals.
4. **History Rewriting Risks (`owncommit history apply`):** Rewriting existing Git history alters commit SHA hashes, invalidates prior GPG/SSH commit signatures (requiring manual re-signing), and requires coordinated `git push --force-with-lease` on shared branches. Always inspect `owncommit history preview` first and verify backups before rewriting shared history.
5. **No Warranty:** Provided under the [MIT License](LICENSE), `"AS IS"`, without warranty of any kind.

---

## Contributing & License

Contributions—especially new AI tool adapters in `adapters/` and cross-platform bug fixes—are warmly welcome! Please see [CONTRIBUTING.md](CONTRIBUTING.md) for local check commands (`cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, and `npm --prefix extensions/vscode run check`).

Licensed under the [MIT License](LICENSE).
