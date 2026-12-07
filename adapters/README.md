# OwnCommit AI Tool Adapters

This directory contains data-driven TOML adapter definitions for AI coding assistants (`FR-11`, `NFR-08`).
Each built-in `.toml` file is embedded into `owncommit-core` at compile time via `include_str!`, and the same TOML schema can be loaded dynamically from disk at runtime without recompiling Rust code.

## Built-in Adapters

| Tool ID | Display Name | Entry Vectors Covered |
| :--- | :--- | :--- |
| `claude-code` | Claude Code | `R1` (`Co-authored-by`), `R2` (`Author`/`Committer`), `R5` (body footer) |
| `aider` | Aider | `R1` (`Co-authored-by`), `R2` (`(aider)` author/committer modifier) |
| `github-copilot` | GitHub Copilot | `R1` (`Co-authored-by`), `R2` (`Author`/`Committer`, `copilot-swe-agent[bot]`) |
| `cursor` | Cursor | `R1` (`Co-authored-by`), `R2` (`Author`/`Committer`), `R5` (body footer) |
| `codex-cli` | Codex CLI | `R1` (`Co-authored-by`), `R2` (`Author`/`Committer`) |
| `gemini-cli` | Gemini CLI | `R1` (`Co-authored-by`), `R2` (`Author`/`Committer`, `gemini-code-assist[bot]`) |
| `windsurf` | Windsurf | `R1` (`Co-authored-by`), `R2` (`Author`/`Committer`) |

After all adapter rules are evaluated, OwnCommit applies a generic `[bot]` fallback rule (`ai-bot`) while preserving legitimate non-AI automation bots in the allowlist (such as `dependabot[bot]`, `renovate[bot]`, and `github-actions[bot]`).

## Discovery & Precedence Order

Adapters are loaded in increasing order of precedence (later layers override earlier entries that share the same `id` or `tool`, case-insensitively):

1. **Built-in adapters** embedded in `owncommit-core`.
2. **User directory:** `~/.config/owncommit/adapters/*.toml` (or `$XDG_CONFIG_HOME/owncommit/adapters/*.toml` / `%APPDATA%\owncommit\adapters\*.toml`).
3. **Repository directory:** `<repo_root>/.owncommit/adapters/*.toml`.
4. **Environment override:** `$OWNCOMMIT_ADAPTERS_DIR` (supports one or more `PATH`-separated directories).

Files are processed in lexicographical filename order within each directory. Non-`.toml` files and subdirectories are ignored.

## TOML Schema Reference

```toml
id = "tool-identity"
tool = "tool-slug"
display_name = "Tool Display Name"
version = "0.2.0"
source_url = "https://example.com/docs"
author_pattern = '(?:...)'
trailer_pattern = '(?:...)'
body_pattern = '(?:...)' # optional
config_paths = ["~/.config/tool/settings.json"]
disable_instructions = "Short instructions for disabling native AI attribution in the tool."
disable_snippet = '''
# Native configuration snippet
'''
```

### Field Notes

- `id`, `tool`, `display_name`: Required non-empty identifiers. `display_name` is used in `Assisted-by: <display_name>` trailers under `clean-disclose`.
- `version`, `source_url`: Metadata describing the rule revision and official tool documentation.
- `author_pattern`: Case-insensitive Rust regex matched against `Author` and `Committer` (`R2`).
- `trailer_pattern`: Case-insensitive Rust regex matched against `Co-authored-by:` trailer values (`R1`).
- `body_pattern` *(optional)*: Case-insensitive Rust regex matched line-by-line against commit message body lines (`R5`). Only match full standalone attribution lines (such as `Generated with ...`), never generic prose or subject prefixes.
- `config_paths`, `disable_instructions`, `disable_snippet`: Upstream guidance for disabling native attribution at the source.

## Regex Safety & Precision (`NFR-09`, `FR-05`)

- All patterns run through Rust's finite-automaton `regex` crate (linear-time, ReDoS-safe). Lookarounds and backreferences are not supported by design.
- Keep patterns specific to tool domains, handles, or `[bot]` markers so human collaborators with similar first names (such as `Claude Monet <claude@example.com>`) are never falsely matched.

## Adding a Custom Adapter Without Recompiling (`NFR-08`)

Create `~/.config/owncommit/adapters/my-assistant.toml` (or place it in `<repo_root>/.owncommit/adapters/` or a directory listed in `OWNCOMMIT_ADAPTERS_DIR`):

```toml
id = "my-assistant-identity"
tool = "my-assistant"
display_name = "My Assistant"
version = "0.1.0"
source_url = "https://example.com/my-assistant"
author_pattern = '(?:<[^>]*@my-assistant\.example>|\bmy-assistant\[bot\])'
trailer_pattern = '(?:<[^>]*@my-assistant\.example>|\bmy-assistant\[bot\])'
body_pattern = '^\s*generated\s+with\s+my\s+assistant\s*$'
config_paths = ["~/.my-assistant/config.toml"]
disable_instructions = "Set commit_attribution = false in ~/.my-assistant/config.toml."
disable_snippet = '''
commit_attribution = false'''
```

OwnCommit automatically discovers and applies the new adapter on the next run.
