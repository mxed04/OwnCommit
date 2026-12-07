# OwnCommit Team Configuration & CI Guide

This guide documents repository-level team configuration (`.owncommit.toml`, `FR-15`), Pull Request verification in GitHub Actions (`FR-13`), and preventing contributor re-introduction during GitHub Squash Merges (`R4`).

---

## 1. Team `.owncommit.toml` Reference (`FR-15`)

Commit `.owncommit.toml` to the root of your repository to standardize policy, detection rules, allowlists, and CI behavior across your team:

```toml
# Policy mode for local hooks and `owncommit ci`:
# "clean-disclose" (default) | "clean" | "warn" | "block"
policy = "clean-disclose"

# Fail-open (false, default) vs fail-closed (true) on unexpected internal hook errors (NFR-02).
strict = false

# Local privacy-safe audit log settings (FR-10, Section 12.2).
audit_enabled = true
# Must be a repo-relative path outside `.git/` (absolute paths and `..` are rejected).
# audit_log_path = ".owncommit-audit.log"

# Additional human/automation emails or handles that should never be flagged (FR-06).
allowlist = [
  "release-bot[bot]",
  "ci@company.example",
]

# Optional repository-specific detection rules compiled with Rust's linear-time regex crate (NFR-09).
[[rules]]
id = "internal-ai-bot"
tool = "internal-ai"
display_name = "Internal AI"
author_pattern = '<[^>]*@internal-ai\.example>'
trailer_pattern = '<[^>]*@internal-ai\.example>'
body_pattern = '^\s*generated\s+with\s+internal\s+ai\s*$'

# Optional CI guardrail configuration (`FR-13`, `FR-15`).
[ci]
# When `owncommit ci` exits non-zero:
# - "policy" (default): fails when policy blocks (including R2 Author/Committer under enforcing policies)
# - "any-finding": fails if ANY AI footprint is detected in PR commits or checked PR metadata
# - "never": reports findings, R4 warnings, annotations, and summary while exiting 0
fail_on = "policy"

# Inspect PR title and body (e.g. "Generated with [Claude Code](...)") from `GITHUB_EVENT_PATH` (default: true).
check_pr_body = true

# Emit an explicit R4 Squash Merge warning whenever any PR commit carries AI `Co-authored-by:` trailers (default: true).
squash_warning = true
```

---

## 2. Configuration Precedence & Safety Rule 10.2

OwnCommit resolves configuration in strict precedence order (highest to lowest):

1. **CLI / Action Overrides** (`--policy`, `--fail-on`, `--check-pr-body` / `--no-check-pr-body`, `--squash-warning` / `--no-squash-warning`).
2. **Repository Config** (`.owncommit.toml` at `<repo_root>`): policy, `strict`, `audit_enabled`, safe repo-relative `audit_log_path`, `allowlist`, `rules`, and `[ci]`.
3. **User Global Config** (`~/.config/owncommit/config.toml` or `$OWNCOMMIT_CONFIG`): owner identity profiles (`[identities.*]`, `[[path_mappings]]`), `default_policy`, user `[ci]` defaults, and personal rules/allowlist.
4. **Local Git Config Fallback** (`.git/config`, untracked): `user.name` and `user.email` if no user profile matched.
5. **Built-in Defaults**: `policy = "clean-disclose"`, `[ci].fail_on = "policy"`, `[ci].check_pr_body = true`, `[ci].squash_warning = true`.

> **Safety Rule (Section 10.2 — Untrusted Repository Protection):**
> - Repository `.owncommit.toml` files **never** define or override owner identity (`name`, `email`, `identity`, `identities`, `owner_identity`, `default_identity`, `path_mappings`). Any such keys — top-level or inside `[ci]` — are ignored and emit a warning.
> - All custom `[[rules]]` regexes are evaluated using Rust's finite-automaton `regex` crate (linear-time execution, immune to ReDoS).
> - Repository `audit_log_path` values that are absolute, traverse `..`, or target `.git` are ignored with a warning.

---

## 3. GitHub Actions CI Integration (`FR-13`)

Copy [`.github/workflows/owncommit-pr.yml`](../.github/workflows/owncommit-pr.yml) into your repository:

```yaml
name: OwnCommit PR Attribution Guard

on:
  pull_request:
    types: [opened, synchronize, reopened, edited]

permissions:
  contents: read

jobs:
  owncommit-guard:
    name: Check commit & PR attribution
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
        with:
          fetch-depth: 0

      - uses: dtolnay/rust-toolchain@stable

      - uses: ./ # Replace with your pinned release/tag of owncommit in external repos
        with:
          base-ref: ${{ github.base_ref }}
```

### Important Setup Notes

- **`fetch-depth: 0` is required** so `origin/<base-ref>..HEAD` contains the full PR commit history.
- **Auto-detected GitHub environment variables:** When flags are omitted, `owncommit ci` automatically reads `GITHUB_BASE_REF`, `GITHUB_SHA`, `GITHUB_EVENT_PATH` (PR title/body), and `GITHUB_STEP_SUMMARY` (Markdown report).
- **Recommended team setup:** Keep `policy = "clean-disclose"` for local developer ergonomics (so `commit-msg` hooks auto-convert AI `Co-authored-by:` trailers into `Assisted-by:`), and set `[ci] fail_on = "any-finding"` if you want CI to reject PRs from developers who committed with `--no-verify` or via web/cloud agents without local hooks.
- **Action outputs:** `ok`, `commits-scanned`, `affected-commits-count`, and `findings-count` are exported for downstream steps.

---

## 4. Preventing GitHub Squash Merge Attribution Leaks (`R4`)

### Why `R4` Happens

When you click **Squash and merge** in the GitHub Pull Request UI, GitHub constructs a default commit message by concatenating the commit messages and trailers of **every commit in the PR**. If even a single PR commit still contains an AI trailer such as:

```text
Co-authored-by: Claude <noreply@anthropic.com>
```

then GitHub copies that trailer into the resulting squashed commit on `main`, adding the AI tool back into your repository's **Contributors** graph (`R4`) even if later commits on the branch were clean.

### Three-Layer Prevention

1. **Before merging in GitHub UI (manual check):**
   - When `owncommit ci` flags **R4 Squash Merge Risk** in annotations or the Job Step Summary, expand the extended description box in GitHub's **Squash and merge** confirmation dialog.
   - Delete any `Co-authored-by:` lines belonging to AI tools (keep human `Co-authored-by:` and non-contributor `Assisted-by:` lines intact) before clicking **Confirm squash and merge**.
   - *(Repository Admins)* Under **Settings > General > Pull Requests > Allow squash merging**, consider setting the default commit message to **Pull request title and description** (and ensure `check_pr_body = true` in `.owncommit.toml`) so stray per-commit trailers are not copied automatically.
2. **Clean PR branch commits locally before merge (recommended):**
   ```bash
   owncommit history preview --range origin/main..HEAD
   owncommit history apply --range origin/main..HEAD --confirm
   git push --force-with-lease
   ```
   This rewrites the PR branch commits cleanly with an automatic `.git/owncommit/backups/` bundle backup, converting or removing AI trailers so re-running `owncommit ci` passes with zero `R4` risk.
3. **Prevent locally going forward:**
   Install OwnCommit hooks on developer machines (`owncommit install --with-pre-push`) so `Co-authored-by:` AI trailers are caught or converted to `Assisted-by:` at commit time before pushing.
