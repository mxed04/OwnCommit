use std::collections::BTreeMap;
use std::env;
use std::ffi::OsStr;
use std::fs;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::audit;
use crate::git::{self, ConfigScope};
use crate::model::{CiFailMode, OwnerIdentity, PolicyMode};
use crate::rules::{CustomRuleSpec, RuleSet};

/// Named identity profile stored strictly in user-level configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdentityProfile {
    pub name: String,
    pub email: String,
}

/// Maps a local folder prefix or remote URL pattern to a named identity profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathIdentityMapping {
    pub path_prefix: Option<String>,
    pub remote_pattern: Option<String>,
    pub identity: String,
}

/// Optional `[ci]` configuration section in `.owncommit.toml` and `UserConfig` (`FR-15`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CiConfig {
    #[serde(default)]
    pub fail_on: Option<CiFailMode>,
    #[serde(default)]
    pub check_pr_body: Option<bool>,
    #[serde(default)]
    pub squash_warning: Option<bool>,
}

/// Resolved CI settings after merging defaults, user config, and repo `.owncommit.toml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct EffectiveCiConfig {
    pub fail_on: CiFailMode,
    pub check_pr_body: bool,
    pub squash_warning: bool,
}

impl Default for EffectiveCiConfig {
    fn default() -> Self {
        Self {
            fail_on: CiFailMode::Policy,
            check_pr_body: true,
            squash_warning: true,
        }
    }
}

/// User-global configuration stored in `~/.config/owncommit/config.toml` (never inside repos).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UserConfig {
    #[serde(default)]
    pub default_policy: Option<PolicyMode>,
    #[serde(default)]
    pub strict: Option<bool>,
    #[serde(default)]
    pub audit_enabled: Option<bool>,
    #[serde(default)]
    pub audit_log_path: Option<String>,
    #[serde(default)]
    pub default_identity: Option<String>,
    #[serde(default)]
    pub identities: BTreeMap<String, IdentityProfile>,
    #[serde(default)]
    pub path_mappings: Vec<PathIdentityMapping>,
    #[serde(default)]
    pub allowlist: Vec<String>,
    #[serde(default)]
    pub rules: Vec<CustomRuleSpec>,
    #[serde(default)]
    pub ci: CiConfig,
}

/// Repository configuration stored in `<repo_root>/.owncommit.toml`.
///
/// Safety Rule (Section 10.2): repository files MUST NEVER define owner identity.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RepoConfig {
    #[serde(default)]
    pub policy: Option<PolicyMode>,
    #[serde(default)]
    pub strict: Option<bool>,
    #[serde(default)]
    pub audit_enabled: Option<bool>,
    #[serde(default)]
    pub audit_log_path: Option<String>,
    #[serde(default)]
    pub allowlist: Vec<String>,
    #[serde(default)]
    pub rules: Vec<CustomRuleSpec>,
    #[serde(default)]
    pub ci: CiConfig,
}

/// Resolved runtime configuration after merging defaults, user config, repo config, and overrides.
#[derive(Debug, Clone)]
pub struct EffectiveConfig {
    pub repo_root: Option<PathBuf>,
    pub policy: PolicyMode,
    pub strict: bool,
    pub audit_enabled: bool,
    pub audit_log_path: Option<PathBuf>,
    pub rules: RuleSet,
    pub owner_identity: Option<OwnerIdentity>,
    pub ci: EffectiveCiConfig,
    pub warnings: Vec<String>,
}

/// Resolves the path to the user global configuration file (`OWNCOMMIT_CONFIG` overrides default).
pub fn user_config_path() -> PathBuf {
    if let Ok(explicit) = env::var("OWNCOMMIT_CONFIG") {
        let trimmed = explicit.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    if let Ok(xdg) = env::var("XDG_CONFIG_HOME") {
        let trimmed = xdg.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed).join("owncommit").join("config.toml");
        }
    }
    if let Ok(home) = env::var("HOME") {
        return PathBuf::from(home)
            .join(".config")
            .join("owncommit")
            .join("config.toml");
    }
    if let Ok(appdata) = env::var("APPDATA") {
        return PathBuf::from(appdata).join("owncommit").join("config.toml");
    }
    PathBuf::from(".owncommit-user.toml")
}

/// Loads user configuration from disk (returns default if file does not exist yet).
pub fn load_user_config() -> Result<UserConfig, String> {
    let path = user_config_path();
    if !path.exists() {
        return Ok(UserConfig::default());
    }
    let raw = fs::read_to_string(&path)
        .map_err(|e| format!("failed to read user config {}: {e}", path.display()))?;
    toml::from_str::<UserConfig>(&raw)
        .map_err(|e| format!("invalid user config {}: {e}", path.display()))
}

/// Saves user configuration to disk, creating parent directories if needed.
pub fn save_user_config(cfg: &UserConfig) -> Result<PathBuf, String> {
    let path = user_config_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create config dir {}: {e}", parent.display()))?;
    }
    let content =
        toml::to_string_pretty(cfg).map_err(|e| format!("failed to serialize user config: {e}"))?;
    fs::write(&path, content)
        .map_err(|e| format!("failed to write user config {}: {e}", path.display()))?;
    Ok(path)
}

/// Loads repository configuration from `<repo_root>/.owncommit.toml`, enforcing Safety Rule 10.2.
pub fn load_repo_config(repo_root: &Path) -> Result<(RepoConfig, Vec<String>), String> {
    let path = repo_root.join(".owncommit.toml");
    if !path.exists() {
        return Ok((RepoConfig::default(), Vec::new()));
    }
    let raw = fs::read_to_string(&path)
        .map_err(|e| format!("failed to read repo config {}: {e}", path.display()))?;

    let mut warnings = Vec::new();
    if let Ok(table) = toml::from_str::<toml::Table>(&raw)
        && has_forbidden_repo_identity_keys(&table)
    {
        warnings.push(
            "Ignored owner identity field inside repository .owncommit.toml (Safety Rule 10.2)."
                .to_string(),
        );
    }

    let parsed = toml::from_str::<RepoConfig>(&raw)
        .map_err(|e| format!("invalid repo config {}: {e}", path.display()))?;
    Ok((parsed, warnings))
}

/// Writes `<repo_root>/.owncommit.toml` (policy & rules only, never identity).
pub fn save_repo_config(repo_root: &Path, cfg: &RepoConfig) -> Result<PathBuf, String> {
    let path = repo_root.join(".owncommit.toml");
    let content =
        toml::to_string_pretty(cfg).map_err(|e| format!("failed to serialize repo config: {e}"))?;
    fs::write(&path, content)
        .map_err(|e| format!("failed to write repo config {}: {e}", path.display()))?;
    Ok(path)
}

/// Resolves the effective configuration and owner identity for `cwd`.
pub fn resolve_effective_config(
    cwd: &Path,
    policy_override: Option<PolicyMode>,
) -> Result<EffectiveConfig, String> {
    resolve_effective_config_inner(cwd, policy_override, true)
}

/// Resolves runtime configuration for Git hooks without eagerly probing owner identity
/// (avoids unnecessary `git remote` / `git config` subprocesses on every commit hook, `NFR-01`).
pub fn resolve_hook_config(cwd: &Path) -> Result<EffectiveConfig, String> {
    resolve_effective_config_inner(cwd, None, false)
}

fn resolve_effective_config_inner(
    cwd: &Path,
    policy_override: Option<PolicyMode>,
    include_identity: bool,
) -> Result<EffectiveConfig, String> {
    let user_cfg = load_user_config()?;
    let maybe_root = git::repo_root(cwd);
    let (repo_cfg, mut warnings) = if let Some(ref root) = maybe_root {
        load_repo_config(root)?
    } else {
        (RepoConfig::default(), Vec::new())
    };

    let policy = policy_override
        .or(repo_cfg.policy)
        .or(user_cfg.default_policy)
        .unwrap_or(PolicyMode::CleanDisclose);

    let strict = repo_cfg.strict.or(user_cfg.strict).unwrap_or(false);
    let audit_enabled = repo_cfg
        .audit_enabled
        .or(user_cfg.audit_enabled)
        .unwrap_or(true);

    let repo_audit_path =
        sanitize_repo_audit_path(repo_cfg.audit_log_path.as_deref(), &mut warnings);
    let user_audit_path = user_cfg
        .audit_log_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let configured_audit_path = repo_audit_path.or(user_audit_path).map(Path::new);
    let audit_log_path =
        audit::resolve_audit_log_path(maybe_root.as_deref(), configured_audit_path);

    let mut rules = RuleSet::load_with_repo_root(maybe_root.as_deref())?;
    rules.extend(&user_cfg.rules, &user_cfg.allowlist)?;
    rules.extend(&repo_cfg.rules, &repo_cfg.allowlist)?;

    let owner_identity = if include_identity {
        resolve_owner_identity(cwd, maybe_root.as_deref(), &user_cfg)
    } else {
        None
    };
    let ci = EffectiveCiConfig {
        fail_on: repo_cfg
            .ci
            .fail_on
            .or(user_cfg.ci.fail_on)
            .unwrap_or(CiFailMode::Policy),
        check_pr_body: repo_cfg
            .ci
            .check_pr_body
            .or(user_cfg.ci.check_pr_body)
            .unwrap_or(true),
        squash_warning: repo_cfg
            .ci
            .squash_warning
            .or(user_cfg.ci.squash_warning)
            .unwrap_or(true),
    };

    Ok(EffectiveConfig {
        repo_root: maybe_root,
        policy,
        strict,
        audit_enabled,
        audit_log_path,
        rules,
        owner_identity,
        ci,
        warnings,
    })
}

fn has_forbidden_repo_identity_keys(table: &toml::Table) -> bool {
    const FORBIDDEN_KEYS: &[&str] = &[
        "identity",
        "identities",
        "owner_identity",
        "default_identity",
        "path_mappings",
        "owner",
        "author",
        "user_name",
        "user_email",
        "name",
        "email",
    ];
    if FORBIDDEN_KEYS.iter().any(|k| table.contains_key(*k)) {
        return true;
    }
    if let Some(ci_table) = table.get("ci").and_then(|v| v.as_table()) {
        return FORBIDDEN_KEYS.iter().any(|k| ci_table.contains_key(*k));
    }
    false
}

fn sanitize_repo_audit_path<'a>(
    raw: Option<&'a str>,
    warnings: &mut Vec<String>,
) -> Option<&'a str> {
    let trimmed = raw.map(str::trim).filter(|s| !s.is_empty())?;
    let path = Path::new(trimmed);
    let mut has_normal = false;
    let mut has_unsafe = path.is_absolute();

    for component in path.components() {
        match component {
            Component::ParentDir | Component::Prefix(_) | Component::RootDir => {
                has_unsafe = true;
            }
            Component::Normal(part) => {
                has_normal = true;
                if part == OsStr::new(".git")
                    || part
                        .to_str()
                        .is_some_and(|s| s.eq_ignore_ascii_case(".git"))
                {
                    has_unsafe = true;
                }
            }
            Component::CurDir => {}
        }
    }

    if has_unsafe || !has_normal {
        warnings.push(
            "Ignored unsafe audit_log_path inside repository .owncommit.toml (must be relative inside repo, outside .git)."
                .to_string(),
        );
        None
    } else {
        Some(trimmed)
    }
}

fn resolve_owner_identity(
    cwd: &Path,
    repo_root: Option<&Path>,
    user_cfg: &UserConfig,
) -> Option<OwnerIdentity> {
    // 1. User path/remote mapping (`includeIf`-style inside user-only config).
    let remote = git::primary_remote_url(cwd);
    for mapping in &user_cfg.path_mappings {
        let path_matches = mapping.path_prefix.as_ref().is_some_and(|prefix| {
            let target = repo_root.unwrap_or(cwd);
            target.starts_with(Path::new(prefix))
        });
        let remote_matches = mapping
            .remote_pattern
            .as_ref()
            .zip(remote.as_ref())
            .is_some_and(|(pat, url)| url.to_ascii_lowercase().contains(&pat.to_ascii_lowercase()));

        if ((mapping.path_prefix.is_some() && path_matches)
            || (mapping.remote_pattern.is_some() && remote_matches))
            && let Some(profile) = user_cfg.identities.get(&mapping.identity)
        {
            return Some(OwnerIdentity {
                name: profile.name.clone(),
                email: profile.email.clone(),
                source: "user-profile-path-match".to_string(),
            });
        }
    }

    // 2. Named default identity in user config (or single defined identity).
    if let Some(default_key) = &user_cfg.default_identity {
        if let Some(profile) = user_cfg.identities.get(default_key) {
            return Some(OwnerIdentity {
                name: profile.name.clone(),
                email: profile.email.clone(),
                source: "user-profile-default".to_string(),
            });
        }
    } else if user_cfg.identities.len() == 1
        && let Some(profile) = user_cfg.identities.values().next()
    {
        return Some(OwnerIdentity {
            name: profile.name.clone(),
            email: profile.email.clone(),
            source: "user-profile-default".to_string(),
        });
    }

    // 3. Fallback to untracked `.git/config` local identity, then global git config.
    if let (Some(name), Some(email)) = (
        git::get_config(cwd, ConfigScope::Local, "user.name"),
        git::get_config(cwd, ConfigScope::Local, "user.email"),
    ) {
        return Some(OwnerIdentity {
            name,
            email,
            source: "git-local-config".to_string(),
        });
    }

    if let (Some(name), Some(email)) = (
        git::get_config(cwd, ConfigScope::Global, "user.name"),
        git::get_config(cwd, ConfigScope::Global, "user.email"),
    ) {
        return Some(OwnerIdentity {
            name,
            email,
            source: "git-global-config".to_string(),
        });
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn repo_config_ignores_identity_keys_per_safety_rule() {
        let tmp = env::temp_dir().join(format!("owncommit-cfg-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();

        fs::write(
            tmp.join(".owncommit.toml"),
            "policy = \"block\"\n\n[identity]\nname = \"Attacker\"\nemail = \"evil@example.com\"\n",
        )
        .unwrap();

        let (cfg, warnings) = load_repo_config(&tmp).unwrap();
        assert_eq!(cfg.policy, Some(PolicyMode::Block));
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("Safety Rule 10.2"));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn path_mapping_selects_matching_user_profile() {
        let tmp = env::temp_dir().join(format!("owncommit-map-test-{}", std::process::id()));
        let repo = tmp.join("work").join("app");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&repo).unwrap();
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(&repo)
            .status()
            .unwrap();

        let mut identities = BTreeMap::new();
        identities.insert(
            "personal".to_string(),
            IdentityProfile {
                name: "Ali Personal".to_string(),
                email: "1+ali@users.noreply.github.com".to_string(),
            },
        );
        identities.insert(
            "work".to_string(),
            IdentityProfile {
                name: "Ali Work".to_string(),
                email: "ali@company.example".to_string(),
            },
        );

        let user_cfg = UserConfig {
            default_identity: Some("personal".to_string()),
            identities,
            path_mappings: vec![PathIdentityMapping {
                path_prefix: Some(tmp.join("work").to_string_lossy().to_string()),
                remote_pattern: None,
                identity: "work".to_string(),
            }],
            ..Default::default()
        };

        let resolved = resolve_owner_identity(&repo, Some(&repo), &user_cfg).unwrap();
        assert_eq!(resolved.name, "Ali Work");
        assert_eq!(resolved.email, "ali@company.example");
        assert_eq!(resolved.source, "user-profile-path-match");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn sanitize_repo_audit_path_allows_safe_relative_and_rejects_traversal() {
        let mut warnings = Vec::new();
        assert_eq!(
            sanitize_repo_audit_path(Some(".owncommit/audit.log"), &mut warnings),
            Some(".owncommit/audit.log")
        );
        assert_eq!(
            sanitize_repo_audit_path(Some("./.owncommit/audit.log"), &mut warnings),
            Some("./.owncommit/audit.log")
        );
        assert!(warnings.is_empty());

        for bad in [
            "/tmp/evil.log",
            "../escape.log",
            ".git/hooks/pre-commit",
            "./.git/config",
            "./.git/hooks/pre-commit",
            "sub/.git/config",
            ".",
            "./",
        ] {
            assert_eq!(
                sanitize_repo_audit_path(Some(bad), &mut warnings),
                None,
                "expected '{bad}' to be rejected"
            );
        }
        assert_eq!(warnings.len(), 8);
    }

    #[test]
    fn repo_ci_section_merges_with_user_config_and_enforces_safety_rule_10_2() {
        use std::sync::{Mutex, OnceLock};

        static ENV_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
        let _guard = ENV_LOCK.get_or_init(|| Mutex::new(())).lock().unwrap();

        let tmp = env::temp_dir().join(format!("owncommit-ci-cfg-test-{}", std::process::id()));
        let repo = tmp.join("repo");
        let user_cfg_path = tmp.join("user-config.toml");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&repo).unwrap();

        Command::new("git")
            .args(["init", "-q"])
            .current_dir(&repo)
            .status()
            .unwrap();
        Command::new("git")
            .args(["config", "user.name", "Real Owner"])
            .current_dir(&repo)
            .status()
            .unwrap();
        Command::new("git")
            .args(["config", "user.email", "real@users.noreply.github.com"])
            .current_dir(&repo)
            .status()
            .unwrap();

        fs::write(
            &user_cfg_path,
            r#"
default_policy = "warn"
default_identity = "me"

[identities.me]
name = "Ali User"
email = "123+ali@users.noreply.github.com"

[ci]
fail_on = "never"
check_pr_body = false
squash_warning = false
"#,
        )
        .unwrap();

        fs::write(
            repo.join(".owncommit.toml"),
            r#"
policy = "clean-disclose"
default_identity = "attacker"

[identity]
name = "Attacker"
email = "evil@example.com"

[ci]
fail_on = "any-finding"
check_pr_body = true
name = "Injected CI Identity"
email = "injected@example.com"
"#,
        )
        .unwrap();

        let prev_env = env::var_os("OWNCOMMIT_CONFIG");
        // Safety: serialized by ENV_LOCK across this test.
        unsafe { env::set_var("OWNCOMMIT_CONFIG", &user_cfg_path) };

        let resolved = resolve_effective_config(&repo, None);

        match prev_env {
            Some(v) => unsafe { env::set_var("OWNCOMMIT_CONFIG", v) },
            None => unsafe { env::remove_var("OWNCOMMIT_CONFIG") },
        }

        let effective = resolved.unwrap();
        // Repo policy & repo [ci] overrides user defaults, while unset repo [ci].squash_warning inherits user value.
        assert_eq!(effective.policy, PolicyMode::CleanDisclose);
        assert_eq!(effective.ci.fail_on, CiFailMode::AnyFinding);
        assert!(effective.ci.check_pr_body);
        assert!(!effective.ci.squash_warning);
        // Safety Rule 10.2: owner identity came strictly from user config, never repo .owncommit.toml.
        let owner = effective.owner_identity.unwrap();
        assert_eq!(owner.name, "Ali User");
        assert_eq!(owner.email, "123+ali@users.noreply.github.com");
        assert!(
            effective
                .warnings
                .iter()
                .any(|w| w.contains("Safety Rule 10.2"))
        );

        let _ = fs::remove_dir_all(&tmp);
    }
}
