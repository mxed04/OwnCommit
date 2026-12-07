# Contributing to OwnCommit

Thank you for helping improve **OwnCommit**! Whether you are fixing a bug, adding a new AI tool adapter, or improving documentation, this guide explains how the codebase is structured and how to verify your changes.

---

## 1. Prerequisites & Development Checks

You will need:
- **Rust toolchain** (Edition 2024; `rustc` and `cargo`)
- **Git** available on `PATH` (used by unit and E2E integration tests)

Before opening a Pull Request, run the full local verification suite from the repository root:

```bash
# Check formatting (or run `cargo fmt` to auto-format)
cargo fmt --check

# Run Clippy with all warnings treated as errors
cargo clippy --workspace --all-targets -- -D warnings

# Run all unit tests (owncommit-core) and E2E tests (owncommit-cli)
cargo test --workspace

# Optional: build the release binary
cargo build --release -p owncommit-cli
```

If your changes touch GitHub workflows or shell scripts, also validate them:

```bash
sh -n scripts/install.sh
bash -n scripts/package-release.sh
python3 -c 'import yaml; yaml.safe_load(open("action.yml")); yaml.safe_load(open(".github/workflows/ci.yml")); yaml.safe_load(open(".github/workflows/release.yml"))'
```

---

## 2. Repository Architecture

OwnCommit uses a layered Cargo workspace so domain logic stays completely independent of terminal I/O and future IDE transports:

| Path | Responsibility |
| :--- | :--- |
| `crates/owncommit-core/` | Pure domain library (no `println!` or CLI formatting). |
| `crates/owncommit-core/src/model.rs` | Shared types, policy enums (`PolicyMode`, `CiFailMode`), and `JsonEnvelope` (`SCHEMA_VERSION = "1.0"`). |
| `crates/owncommit-core/src/adapters.rs` | Embedded built-in TOML adapters (`include_str!`) and layered disk adapter loader (`UserDir`, `RepoDir`, `EnvDir`). |
| `crates/owncommit-core/src/rules.rs` | Linear-time `regex` compilation (`NFR-09`), generic `[bot]` fallback (`ai-bot`), and non-AI automation bot allowlist (`FR-06`). |
| `crates/owncommit-core/src/message.rs` | Commit message parsing, `R1`/`R5` detection, `Assisted-by:` insertion, and preservation of human co-authors, UTF-8/Persian text, CRLF, and Git comments. |
| `crates/owncommit-core/src/policy.rs` | Unified `evaluate_commit` decision engine (`clean-disclose`, `clean`, `warn`, `block`, and pre-signing `R2` protection). |
| `crates/owncommit-core/src/config.rs` | User & repository config resolution (`CLI > Repo > User > Git > Defaults`), `[[path_mappings]]`, `[ci]`, and Safety Rule 10.2 enforcement. |
| `crates/owncommit-core/src/hooks.rs` | Hook installation/uninstallation, `core.hooksPath` conflict inspection, and `*.owncommit-prev` hook chaining. |
| `crates/owncommit-core/src/doctor.rs` | Offline diagnostics (`git-installed`, `identity-configured`, `identity-not-ai`, `github-noreply-format`, `hooks-installed`, `hooks-path-conflict`, `signing-compatibility`). |
| `crates/owncommit-core/src/audit.rs` | Privacy-safe append-only JSONL audit logging (`.owncommit-audit.log`, no source code, diffs, messages, or emails). |
| `crates/owncommit-core/src/git.rs` | Safe Git subprocess wrappers (no shell interpolation of untrusted commit text). |
| `crates/owncommit-core/src/history.rs` | Dry-run preview, verified `git bundle` + JSON manifest backups, byte-safe `&[u8]` `fast-export`/`fast-import` rewriter, and full `rollback`. |
| `crates/owncommit-core/src/ci.rs` | PR range evaluation, PR title/body inspection (`GITHUB_EVENT_PATH`), `R4` Squash Merge risk warnings, GitHub annotations, and Markdown step summary rendering. |
| `crates/owncommit-cli/` | `owncommit` binary (`src/main.rs`, `src/commands.rs`) and E2E tests (`tests/integration_e2e.rs`). |
| `adapters/` | Data-driven TOML definitions for built-in AI tools (`claude-code`, `aider`, `github-copilot`, `cursor`, `codex-cli`, `gemini-cli`, `windsurf`). |
| `action.yml` & `.github/workflows/` | Composite GitHub Action, PR guard workflow template, CI matrix, and tag release workflow. |
| `scripts/` | Local release bundler (`package-release.sh`) and POSIX installer (`install.sh`). |
| `docs/` | Architecture spec, Phase 0 findings, JSON contract (`1.0`), team CI guide, Persian user guide, and FAQ. |

### Design Guardrails to Preserve

- **Safety Rule 10.2 (`config.rs`):** Repository `.owncommit.toml` files must **never** set or override owner identity (`name`, `email`, `identity`, `identities`, `owner_identity`, `default_identity`, `path_mappings`).
- **ReDoS Safety (`NFR-09`):** All pattern matching uses Rust's finite-automaton `regex` crate (no backtracking, lookarounds, or backreferences).
- **Zero Telemetry & Privacy (`NFR-04`, Section 12.2):** Never add network calls or log source code, diffs, commit bodies, or emails into `.owncommit-audit.log`.
- **JSON Contract Stability (`docs/json-contract-v1.md`):** Keep `--json` fields backward-compatible under `schema_version: "1.0"`.
- **Fail-Open Hook Safety (`NFR-02`):** Internal unexpected hook errors should warn and allow commits unless `strict = true`.

---

## 3. Adding and Testing a New AI Tool Adapter (`NFR-08`)

You can add support for a new AI coding assistant **without modifying or recompiling `owncommit-core`** using TOML adapter files.

### Step 1: Understand Precedence & Discovery

OwnCommit loads built-in adapters first and overlays `*.toml` files (in lexicographical order) from:

1. `~/.config/owncommit/adapters/` (or `$XDG_CONFIG_HOME/owncommit/adapters/` on Linux, `%APPDATA%\owncommit\adapters\` on Windows)
2. `<repo_root>/.owncommit/adapters/`
3. Directories listed in `$OWNCOMMIT_ADAPTERS_DIR` (`PATH`-separated)

Later layers override earlier adapters sharing the same `id` or `tool` (case-insensitive).

### Step 2: Author the Adapter TOML File

Create a file such as `my-assistant.toml` (see [adapters/README.md](adapters/README.md) for full schema notes):

```toml
id = "my-assistant-identity"
tool = "my-assistant"
display_name = "My Assistant"
version = "0.1.0"
source_url = "https://example.com/my-assistant/docs"
author_pattern = '(?:<[^>]*@my-assistant\.example>|\bmy-assistant\[bot\])'
trailer_pattern = '(?:<[^>]*@my-assistant\.example>|\bmy-assistant\[bot\])'
body_pattern = '^\s*(?:🤖\s*)?generated\s+with\s+my\s+assistant\s*$'
config_paths = [
  "~/.my-assistant/config.toml",
  ".my-assistant/config.toml",
]
disable_instructions = "Set git_attribution = false in ~/.my-assistant/config.toml."
disable_snippet = '''
git_attribution = false'''
```

Pattern rules:
- Use valid Rust `regex` syntax (evaluated case-insensitively with a 256 KiB compiled size limit). Lookarounds (`(?=...)`) and backreferences (`\1`) are not supported.
- Anchor patterns to tool domains, handles, or `[bot]` tags so human collaborators with similar first names (for example `Claude Monet <claude@example.com>`) are never falsely matched (`FR-05`).
- Keep `body_pattern` limited to standalone attribution lines (never match generic prose or commit subject lines).

### Step 3: Test Locally Without Recompiling

Point `OWNCOMMIT_ADAPTERS_DIR` at the folder containing your `.toml` file and verify parsing, regex compilation, detection, and false-positive safety:

```bash
mkdir -p /tmp/test-adapters
cp my-assistant.toml /tmp/test-adapters/

# 1. Confirm the adapter loads and inspect its parsed metadata
OWNCOMMIT_ADAPTERS_DIR=/tmp/test-adapters owncommit adapters list --json
OWNCOMMIT_ADAPTERS_DIR=/tmp/test-adapters owncommit adapters show my-assistant

# 2. Verify R1 trailer and R5 body handling under clean-disclose (dry-run)
OWNCOMMIT_ADAPTERS_DIR=/tmp/test-adapters owncommit check --dry-run --json \
  --message $'feat: add login\n\nGenerated with My Assistant\n\nCo-authored-by: Sara Human <sara@example.com>\nCo-authored-by: My Assistant <bot@my-assistant.example>\n'

# 3. Verify R2 Author detection
OWNCOMMIT_ADAPTERS_DIR=/tmp/test-adapters owncommit check --dry-run --json \
  --author "my-assistant[bot] <bot@my-assistant.example>" \
  --message "feat: automated commit"

# 4. Verify zero false positives on a human sharing a similar name
OWNCOMMIT_ADAPTERS_DIR=/tmp/test-adapters owncommit check --dry-run --json \
  --author "Assistant Human <assistant@example.com>" \
  --message $'feat: human commit\n\nCo-authored-by: My Friend <friend@example.com>\n'
```

Confirm:
- `adapters show my-assistant` prints your patterns, `config_paths`, `disable_instructions`, and `disable_snippet`.
- Under `clean-disclose`, `rewritten_message` strips the AI trailer and body footer, adds `Assisted-by: My Assistant`, and preserves `Sara Human`.
- Human names produce `"findings": []` and `"action": "unchanged"`.

### Step 4: Submit to the Repository (Optional for Built-In Adapters)

- If you are contributing a repo-local adapter for your project, commit it to `<repo_root>/.owncommit/adapters/<tool>.toml`.
- If you are proposing a new **built-in** adapter in this repository:
  1. Add `<tool>.toml` under `adapters/`.
  2. Document its official upstream behavior in `adapters/README.md`.
  3. Register it in `BUILTIN_ADAPTERS` in `crates/owncommit-core/src/adapters.rs` and add unit test assertions covering R1/R2/R5 matches and human zero-false-positive checks in `crates/owncommit-core/src/adapters.rs` / `rules.rs`.
  4. Run `cargo fmt --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace`.

---

## 4. Pull Request Checklist

- [ ] Code is formatted (`cargo fmt --check`) and passes Clippy (`cargo clippy --workspace --all-targets -- -D warnings`).
- [ ] All workspace tests pass (`cargo test --workspace`) and new behavior includes unit or E2E tests.
- [ ] Any new CLI flag or JSON output change is reflected in `docs/` (`docs/json-contract-v1.md`, `docs/user-guide.md`, `docs/team-ci-guide.md`).
- [ ] Commit messages and PR metadata follow your project's attribution policy.
