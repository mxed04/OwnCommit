use std::env;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::git;
use crate::rules::compile_regex_pattern;

/// Environment variable overriding/extending adapter discovery directories.
pub const ADAPTERS_DIR_ENV: &str = "OWNCOMMIT_ADAPTERS_DIR";

/// Built-in data-driven adapters embedded into `owncommit-core` at compile time.
const BUILTIN_ADAPTERS: &[(&str, &str)] = &[
    (
        "claude-code.toml",
        include_str!("../../../adapters/claude-code.toml"),
    ),
    ("aider.toml", include_str!("../../../adapters/aider.toml")),
    (
        "github-copilot.toml",
        include_str!("../../../adapters/github-copilot.toml"),
    ),
    ("cursor.toml", include_str!("../../../adapters/cursor.toml")),
    (
        "codex-cli.toml",
        include_str!("../../../adapters/codex-cli.toml"),
    ),
    (
        "gemini-cli.toml",
        include_str!("../../../adapters/gemini-cli.toml"),
    ),
    (
        "windsurf.toml",
        include_str!("../../../adapters/windsurf.toml"),
    ),
];

/// Layer from which an adapter specification was loaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AdapterSource {
    Builtin,
    UserDir,
    RepoDir,
    EnvDir,
    CustomDir,
}

impl AdapterSource {
    /// Returns a stable string identifier for CLI and JSON output.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Builtin => "builtin",
            Self::UserDir => "user-dir",
            Self::RepoDir => "repo-dir",
            Self::EnvDir => "env-dir",
            Self::CustomDir => "custom-dir",
        }
    }
}

/// Data-driven AI assistant adapter specification parsed from a TOML file (`FR-11`, `NFR-08`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdapterSpec {
    pub id: String,
    pub tool: String,
    pub display_name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub source_url: String,
    #[serde(default)]
    pub author_pattern: Option<String>,
    #[serde(default)]
    pub trailer_pattern: Option<String>,
    #[serde(default)]
    pub body_pattern: Option<String>,
    #[serde(default)]
    pub config_paths: Vec<String>,
    #[serde(default)]
    pub disable_instructions: String,
    #[serde(default)]
    pub disable_snippet: String,
}

/// Adapter specification annotated with its origin layer and optional file path on disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoadedAdapter {
    #[serde(flatten)]
    pub spec: AdapterSpec,
    pub source: AdapterSource,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_path: Option<String>,
}

/// Parses and validates an adapter specification from raw TOML text.
pub fn parse_adapter_toml(raw: &str, origin_label: &str) -> Result<AdapterSpec, String> {
    let spec = toml::from_str::<AdapterSpec>(raw)
        .map_err(|e| format!("invalid adapter TOML in {origin_label}: {e}"))?;
    validate_adapter(&spec).map_err(|e| format!("invalid adapter {origin_label}: {e}"))?;
    Ok(spec)
}

/// Validates required metadata and ensures regex patterns compile safely under linear-time `regex` (`NFR-09`).
pub fn validate_adapter(spec: &AdapterSpec) -> Result<(), String> {
    if spec.id.trim().is_empty() {
        return Err("adapter 'id' must not be empty".to_string());
    }
    if spec.tool.trim().is_empty() {
        return Err("adapter 'tool' must not be empty".to_string());
    }
    if spec.display_name.trim().is_empty() {
        return Err("adapter 'display_name' must not be empty".to_string());
    }
    compile_regex_pattern(spec.author_pattern.as_deref())?;
    compile_regex_pattern(spec.trailer_pattern.as_deref())?;
    compile_regex_pattern(spec.body_pattern.as_deref())?;
    Ok(())
}

/// Returns all built-in adapter specifications embedded in `owncommit-core`.
pub fn builtin_adapters() -> Vec<AdapterSpec> {
    BUILTIN_ADAPTERS
        .iter()
        .map(|(name, raw)| {
            parse_adapter_toml(raw, name).expect("built-in adapter TOML must be valid")
        })
        .collect()
}

/// Returns all built-in adapters wrapped with `AdapterSource::Builtin`.
pub fn builtin_loaded_adapters() -> Vec<LoadedAdapter> {
    builtin_adapters()
        .into_iter()
        .map(|spec| LoadedAdapter {
            spec,
            source: AdapterSource::Builtin,
            source_path: None,
        })
        .collect()
}

/// Resolves the user-level adapters directory (`~/.config/owncommit/adapters` or OS equivalent).
pub fn user_adapters_dir() -> Option<PathBuf> {
    if let Ok(xdg) = env::var("XDG_CONFIG_HOME") {
        let trimmed = xdg.trim();
        if !trimmed.is_empty() {
            return Some(PathBuf::from(trimmed).join("owncommit").join("adapters"));
        }
    }
    if let Ok(home) = env::var("HOME") {
        let trimmed = home.trim();
        if !trimmed.is_empty() {
            return Some(
                PathBuf::from(trimmed)
                    .join(".config")
                    .join("owncommit")
                    .join("adapters"),
            );
        }
    }
    if let Ok(appdata) = env::var("APPDATA") {
        let trimmed = appdata.trim();
        if !trimmed.is_empty() {
            return Some(PathBuf::from(trimmed).join("owncommit").join("adapters"));
        }
    }
    None
}

/// Returns the repository-local adapters directory (`<repo_root>/.owncommit/adapters`).
pub fn repo_adapters_dir(repo_root: &Path) -> PathBuf {
    repo_root.join(".owncommit").join("adapters")
}

/// Reads adapter override directories from `OWNCOMMIT_ADAPTERS_DIR` (supports `PATH`-style lists).
pub fn env_adapters_dirs() -> Vec<PathBuf> {
    match env::var_os(ADAPTERS_DIR_ENV) {
        Some(raw) => split_env_adapter_dirs(&raw),
        None => Vec::new(),
    }
}

/// Returns the ordered list of disk directories searched for `.toml` adapter files
/// (from lowest to highest precedence: user dir -> repo dir -> `OWNCOMMIT_ADAPTERS_DIR`).
pub fn adapter_search_dirs(repo_root: Option<&Path>) -> Vec<(AdapterSource, PathBuf)> {
    adapter_search_dirs_from(user_adapters_dir(), repo_root, env_adapters_dirs())
}

fn adapter_search_dirs_from(
    user_dir: Option<PathBuf>,
    repo_root: Option<&Path>,
    env_dirs: Vec<PathBuf>,
) -> Vec<(AdapterSource, PathBuf)> {
    let mut dirs = Vec::new();
    if let Some(dir) = user_dir {
        dirs.push((AdapterSource::UserDir, dir));
    }
    if let Some(root) = repo_root {
        dirs.push((AdapterSource::RepoDir, repo_adapters_dir(root)));
    }
    for env_dir in env_dirs {
        dirs.push((AdapterSource::EnvDir, env_dir));
    }
    dirs
}

/// Loads built-in adapters merged with any `.toml` overrides/additions discovered for `cwd`.
pub fn load_adapters_for_repo(cwd: &Path) -> Result<Vec<LoadedAdapter>, String> {
    let repo_root = git::repo_root(cwd);
    load_adapters_with_repo_root(repo_root.as_deref())
}

/// Loads built-in adapters merged with disk overrides for an already-resolved `repo_root`.
pub fn load_adapters_with_repo_root(
    repo_root: Option<&Path>,
) -> Result<Vec<LoadedAdapter>, String> {
    let dirs = adapter_search_dirs(repo_root);
    load_adapters_from_dirs(&dirs)
}

/// Loads built-in adapters and overlays `*.toml` adapter files from the provided directories in order.
///
/// Later entries override earlier adapters that share the same `id` or `tool` (case-insensitive).
pub fn load_adapters_from_dirs(
    dirs: &[(AdapterSource, PathBuf)],
) -> Result<Vec<LoadedAdapter>, String> {
    let mut adapters = builtin_loaded_adapters();
    for (source, dir) in dirs {
        if !dir.exists() {
            continue;
        }
        if !dir.is_dir() {
            return Err(format!(
                "adapter path '{}' exists but is not a directory",
                dir.display()
            ));
        }

        let mut toml_files: Vec<PathBuf> = fs::read_dir(dir)
            .map_err(|e| format!("failed to read adapter dir {}: {e}", dir.display()))?
            .filter_map(|entry| entry.ok().map(|e| e.path()))
            .filter(|path| {
                path.is_file()
                    && path
                        .extension()
                        .and_then(|ext| ext.to_str())
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("toml"))
            })
            .collect();
        toml_files.sort();

        for file_path in toml_files {
            let raw = fs::read_to_string(&file_path)
                .map_err(|e| format!("failed to read adapter {}: {e}", file_path.display()))?;
            let origin = file_path.display().to_string();
            let spec = parse_adapter_toml(&raw, &origin)?;
            upsert_adapter(
                &mut adapters,
                LoadedAdapter {
                    spec,
                    source: *source,
                    source_path: Some(origin),
                },
            );
        }
    }
    Ok(adapters)
}

/// Looks up a loaded adapter by `tool` slug or `id` (case-insensitive).
pub fn find_adapter<'a>(
    adapters: &'a [LoadedAdapter],
    tool_or_id: &str,
) -> Option<&'a LoadedAdapter> {
    let needle = tool_or_id.trim();
    adapters
        .iter()
        .find(|a| a.spec.tool.eq_ignore_ascii_case(needle))
        .or_else(|| {
            adapters
                .iter()
                .find(|a| a.spec.id.eq_ignore_ascii_case(needle))
        })
}

fn upsert_adapter(adapters: &mut Vec<LoadedAdapter>, incoming: LoadedAdapter) {
    if let Some(existing) = adapters.iter_mut().find(|item| {
        item.spec.id.eq_ignore_ascii_case(&incoming.spec.id)
            || item.spec.tool.eq_ignore_ascii_case(&incoming.spec.tool)
    }) {
        *existing = incoming;
    } else {
        adapters.push(incoming);
    }
}

fn split_env_adapter_dirs(raw: &OsStr) -> Vec<PathBuf> {
    if raw.is_empty() {
        return Vec::new();
    }
    env::split_paths(raw)
        .filter(|p| !p.as_os_str().is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use std::process::Command;
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;
    use crate::message::process_commit_message;
    use crate::model::PolicyMode;
    use crate::rules::RuleSet;

    fn make_temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = env::temp_dir().join(format!(
            "owncommit-adapters-{label}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn builtin_adapters_define_all_required_fields_and_compile() {
        let builtins = builtin_loaded_adapters();
        assert_eq!(builtins.len(), 7);

        let expected_tools = [
            "claude-code",
            "aider",
            "github-copilot",
            "cursor",
            "codex-cli",
            "gemini-cli",
            "windsurf",
        ];
        let actual_tools: Vec<&str> = builtins.iter().map(|a| a.spec.tool.as_str()).collect();
        assert_eq!(actual_tools, expected_tools);

        for adapter in &builtins {
            let s = &adapter.spec;
            assert_eq!(adapter.source, AdapterSource::Builtin);
            assert!(!s.id.trim().is_empty());
            assert!(!s.tool.trim().is_empty());
            assert!(!s.display_name.trim().is_empty());
            assert!(!s.version.trim().is_empty());
            assert!(!s.source_url.trim().is_empty());
            assert!(
                s.author_pattern
                    .as_deref()
                    .is_some_and(|p| !p.trim().is_empty()),
                "{} missing author_pattern",
                s.tool
            );
            assert!(
                s.trailer_pattern
                    .as_deref()
                    .is_some_and(|p| !p.trim().is_empty()),
                "{} missing trailer_pattern",
                s.tool
            );
            assert!(
                !s.config_paths.is_empty(),
                "{} missing config_paths",
                s.tool
            );
            assert!(
                !s.disable_instructions.trim().is_empty(),
                "{} missing disable_instructions",
                s.tool
            );
            assert!(
                !s.disable_snippet.trim().is_empty(),
                "{} missing disable_snippet",
                s.tool
            );
            validate_adapter(s).unwrap();
        }

        assert!(
            find_adapter(&builtins, "claude-code")
                .unwrap()
                .spec
                .body_pattern
                .is_some()
        );
        assert!(
            find_adapter(&builtins, "cursor")
                .unwrap()
                .spec
                .body_pattern
                .is_some()
        );

        let rules = RuleSet::builtin();
        assert_eq!(
            rules
                .match_body_line("🤖 Generated with [Claude Code](https://claude.ai/code)")
                .map(|r| r.tool.as_str()),
            Some("claude-code")
        );
        assert_eq!(
            rules
                .match_body_line("Made with [Cursor](https://cursor.com)")
                .map(|r| r.tool.as_str()),
            Some("cursor")
        );
    }

    #[test]
    fn external_toml_adapter_loads_and_matches_without_core_changes() {
        let dir = make_temp_dir("external-load");
        fs::write(
            dir.join("devin.toml"),
            r#"
id = "devin-identity"
tool = "devin"
display_name = "Devin"
version = "0.1.0"
source_url = "https://docs.devin.ai/"
author_pattern = '(?:<[^>]*@cognition\.ai>|\bdevin\[bot\])'
trailer_pattern = '(?:<[^>]*@cognition\.ai>|\bdevin\[bot\])'
body_pattern = '^\s*generated\s+with\s+devin\s*$'
config_paths = ["~/.devin/config.toml"]
disable_instructions = "Disable commit trailers in Devin workspace settings."
disable_snippet = "git_co_authored_by = false"
"#,
        )
        .unwrap();
        // Non-.toml files and subdirectories must be ignored.
        fs::write(dir.join("README.md"), "# ignore me\n").unwrap();
        fs::create_dir_all(dir.join("nested.toml")).unwrap();

        let loaded = load_adapters_from_dirs(&[(AdapterSource::CustomDir, dir.clone())]).unwrap();
        assert_eq!(loaded.len(), 8);
        let devin = find_adapter(&loaded, "devin").expect("devin adapter should load");
        assert_eq!(devin.source, AdapterSource::CustomDir);
        assert!(devin.source_path.is_some());

        let rules = RuleSet::from_loaded_adapters(&loaded).unwrap();
        // Specific external adapter matches before generic `ai-bot` fallback.
        assert_eq!(
            rules
                .match_author("devin[bot] <bot@cognition.ai>")
                .map(|r| r.tool.as_str()),
            Some("devin")
        );
        assert_eq!(
            rules
                .match_trailer_value("Devin <devin@cognition.ai>")
                .map(|r| r.tool.as_str()),
            Some("devin")
        );
        assert_eq!(
            rules
                .match_body_line("Generated with Devin")
                .map(|r| r.tool.as_str()),
            Some("devin")
        );
        // Zero false positives on humans sharing the first name.
        assert!(
            rules
                .match_trailer_value("Devin Booker <devin@example.com>")
                .is_none()
        );

        let rewritten = process_commit_message(
            "feat: external adapter\n\nGenerated with Devin\n\nCo-authored-by: Sara Human <sara@example.com>\nCo-authored-by: Devin <devin@cognition.ai>\n",
            PolicyMode::CleanDisclose,
            &rules,
        );
        assert_eq!(rewritten.findings.len(), 2);
        assert_eq!(
            rewritten.rewritten.as_deref(),
            Some(
                "feat: external adapter\n\nCo-authored-by: Sara Human <sara@example.com>\nAssisted-by: Devin\n"
            )
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn disk_layers_override_precedence_and_repo_discovery_work() {
        let root = make_temp_dir("precedence");
        let user_dir = root.join("user-adapters");
        let repo_root = root.join("repo");
        let nested_cwd = repo_root.join("crates").join("sub");
        let repo_dir = repo_adapters_dir(&repo_root);
        let env_dir = root.join("env-adapters");

        fs::create_dir_all(&user_dir).unwrap();
        fs::create_dir_all(&nested_cwd).unwrap();
        fs::create_dir_all(&repo_dir).unwrap();
        fs::create_dir_all(&env_dir).unwrap();

        assert!(
            Command::new("git")
                .args(["init", "-q"])
                .current_dir(&repo_root)
                .status()
                .unwrap()
                .success()
        );

        // User layer adds `acme` and overrides `windsurf`.
        fs::write(
            user_dir.join("acme.toml"),
            r#"
id = "acme-identity"
tool = "acme"
display_name = "Acme User"
trailer_pattern = '<[^>]*@user\.acme\.ai>'
"#,
        )
        .unwrap();
        fs::write(
            user_dir.join("windsurf.toml"),
            r#"
id = "windsurf-identity"
tool = "windsurf"
display_name = "Windsurf User Override"
trailer_pattern = '<[^>]*@user-windsurf\.example>'
"#,
        )
        .unwrap();

        // Repo layer overrides `windsurf` and adds `repo-bot`.
        fs::write(
            repo_dir.join("windsurf.toml"),
            r#"
id = "windsurf-identity"
tool = "windsurf"
display_name = "Windsurf Repo Override"
version = "9.9.0"
author_pattern = '<[^>]*@repo-windsurf\.example>'
trailer_pattern = '<[^>]*@repo-windsurf\.example>'
"#,
        )
        .unwrap();
        fs::write(
            repo_dir.join("repo-bot.toml"),
            r#"
id = "repo-bot-identity"
tool = "repo-bot"
display_name = "Repo Bot"
trailer_pattern = '<[^>]*@repo-bot\.internal>'
"#,
        )
        .unwrap();

        // Env layer overrides `acme` above user/repo layers.
        fs::write(
            env_dir.join("acme.toml"),
            r#"
id = "acme-env"
tool = "acme"
display_name = "Acme Env Override"
trailer_pattern = '<[^>]*@env\.acme\.ai>'
"#,
        )
        .unwrap();

        // 1. Verify full 3-layer precedence order cleanly without touching process env.
        let layered = load_adapters_from_dirs(&[
            (AdapterSource::UserDir, user_dir),
            (AdapterSource::RepoDir, repo_dir),
            (AdapterSource::EnvDir, env_dir),
        ])
        .unwrap();
        assert_eq!(layered.len(), 9);
        let windsurf = find_adapter(&layered, "windsurf").unwrap();
        assert_eq!(windsurf.source, AdapterSource::RepoDir);
        assert_eq!(windsurf.spec.display_name, "Windsurf Repo Override");
        let acme = find_adapter(&layered, "acme").unwrap();
        assert_eq!(acme.source, AdapterSource::EnvDir);
        assert_eq!(acme.spec.display_name, "Acme Env Override");

        let layered_rules = RuleSet::from_loaded_adapters(&layered).unwrap();
        assert_eq!(
            layered_rules
                .match_trailer_value("Acme <bot@env.acme.ai>")
                .map(|r| r.display_name.as_str()),
            Some("Acme Env Override")
        );
        assert!(
            layered_rules
                .match_trailer_value("Acme <bot@user.acme.ai>")
                .is_none()
        );

        // 2. Verify `RuleSet::load_for_repo` discovers `<repo_root>/.owncommit/adapters` from nested subdir.
        let repo_rules = RuleSet::load_for_repo(&nested_cwd).unwrap();
        assert_eq!(
            repo_rules
                .match_trailer_value("Repo Bot <ai@repo-bot.internal>")
                .map(|r| r.tool.as_str()),
            Some("repo-bot")
        );
        assert_eq!(
            repo_rules
                .match_author("Windsurf <bot@repo-windsurf.example>")
                .map(|r| r.display_name.as_str()),
            Some("Windsurf Repo Override")
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn env_path_list_parsing_and_invalid_adapters_fail_loudly() {
        let joined = env::join_paths(["/tmp/dir one", "/tmp/dir-two"]).unwrap();
        let parsed = split_env_adapter_dirs(&joined);
        assert_eq!(
            parsed,
            vec![PathBuf::from("/tmp/dir one"), PathBuf::from("/tmp/dir-two")]
        );
        assert!(split_env_adapter_dirs(OsStr::new("")).is_empty());

        let bad_dir = make_temp_dir("invalid");
        fs::write(
            bad_dir.join("broken.toml"),
            r#"
id = "broken-id"
tool = "broken"
display_name = "Broken"
trailer_pattern = "[unclosed"
"#,
        )
        .unwrap();
        let err = load_adapters_from_dirs(&[(AdapterSource::CustomDir, bad_dir.clone())])
            .expect_err("invalid regex in external adapter must error");
        assert!(err.contains("invalid regex"));

        fs::write(
            bad_dir.join("broken.toml"),
            "id = \"\"\ntool = \"x\"\ndisplay_name = \"X\"\n",
        )
        .unwrap();
        let empty_err = load_adapters_from_dirs(&[(AdapterSource::CustomDir, bad_dir.clone())])
            .expect_err("empty id must error");
        assert!(empty_err.contains("must not be empty"));

        let search_order = adapter_search_dirs_from(
            Some(PathBuf::from("/tmp/user-adapters")),
            Some(Path::new("/tmp/repo")),
            vec![PathBuf::from("/tmp/env-adapters")],
        );
        assert_eq!(
            search_order,
            vec![
                (AdapterSource::UserDir, PathBuf::from("/tmp/user-adapters")),
                (
                    AdapterSource::RepoDir,
                    PathBuf::from("/tmp/repo/.owncommit/adapters")
                ),
                (AdapterSource::EnvDir, PathBuf::from("/tmp/env-adapters")),
            ]
        );

        let non_repo_dir = make_temp_dir("non-repo");
        let non_repo_rules = RuleSet::load_for_repo(&non_repo_dir).unwrap();
        assert!(
            non_repo_rules
                .match_trailer_value("Claude <noreply@anthropic.com>")
                .is_some()
        );
        let _ = fs::remove_dir_all(&non_repo_dir);

        let _ = fs::remove_dir_all(&bad_dir);
    }
}
