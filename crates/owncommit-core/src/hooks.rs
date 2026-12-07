use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use crate::git::{self, ConfigScope};

const MARKER_START: &str = "# >>> owncommit-managed-hook >>>";
const MARKER_END: &str = "# <<< owncommit-managed-hook <<<";

/// Git hook stages managed by OwnCommit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookStage {
    PreCommit,
    CommitMsg,
    PrePush,
}

impl HookStage {
    pub const fn file_name(self) -> &'static str {
        match self {
            Self::PreCommit => "pre-commit",
            Self::CommitMsg => "commit-msg",
            Self::PrePush => "pre-push",
        }
    }
}

/// Summary of hook installation and potential `core.hooksPath` conflicts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookState {
    pub hooks_installed: bool,
    pub hooks_mode: String,
    pub hooks_path_conflict: bool,
    pub active_hooks_dir: Option<PathBuf>,
    pub conflict_detail: Option<String>,
}

/// Summary of an `install` or `uninstall` operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookInstallResult {
    pub hooks_dir: PathBuf,
    pub hooks_mode: String,
    pub installed_stages: Vec<String>,
    pub chained_stages: Vec<String>,
    pub warnings: Vec<String>,
}

/// Resolves the directory used for `--global` OwnCommit hooks.
pub fn global_hooks_dir() -> PathBuf {
    if let Ok(explicit) = env::var("OWNCOMMIT_GLOBAL_HOOKS_DIR") {
        let trimmed = explicit.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    if let Ok(xdg) = env::var("XDG_CONFIG_HOME") {
        let trimmed = xdg.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed).join("owncommit").join("hooks");
        }
    }
    if let Ok(home) = env::var("HOME") {
        return PathBuf::from(home)
            .join(".config")
            .join("owncommit")
            .join("hooks");
    }
    if let Ok(appdata) = env::var("APPDATA") {
        return PathBuf::from(appdata).join("owncommit").join("hooks");
    }
    PathBuf::from(".owncommit-hooks")
}

/// Inspects the current repository and global hook configuration.
pub fn inspect_hooks_state(cwd: &Path) -> HookState {
    let maybe_root = git::repo_root(cwd);
    let maybe_git_dir = git::git_dir(cwd);
    let global_dir = global_hooks_dir();

    let local_hp = git::get_config(cwd, ConfigScope::Local, "core.hooksPath");
    let global_hp = git::get_config(cwd, ConfigScope::Global, "core.hooksPath");

    if let Some(ref lhp) = local_hp {
        let resolved = resolve_hook_path(maybe_root.as_deref().unwrap_or(cwd), lhp);
        let installed = has_managed_core_hooks(&resolved);
        return HookState {
            hooks_installed: installed,
            hooks_mode: "local-hookspath".to_string(),
            hooks_path_conflict: false,
            active_hooks_dir: Some(resolved),
            conflict_detail: None,
        };
    }

    if let Some(ref ghp) = global_hp {
        let resolved_global = resolve_hook_path(cwd, ghp);
        let is_owncommit_global = paths_match(&resolved_global, &global_dir);
        if is_owncommit_global {
            return HookState {
                hooks_installed: has_managed_core_hooks(&resolved_global),
                hooks_mode: "global".to_string(),
                hooks_path_conflict: false,
                active_hooks_dir: Some(resolved_global),
                conflict_detail: None,
            };
        }

        // Non-OwnCommit global `core.hooksPath` overrides `.git/hooks/` (verified in Phase 0 A7).
        let local_default_installed = maybe_git_dir
            .as_ref()
            .is_some_and(|gd| has_managed_core_hooks(&gd.join("hooks")));
        return HookState {
            hooks_installed: has_managed_core_hooks(&resolved_global),
            hooks_mode: if local_default_installed {
                "conflict".to_string()
            } else {
                "none".to_string()
            },
            hooks_path_conflict: true,
            active_hooks_dir: Some(resolved_global),
            conflict_detail: Some(format!(
                "Global core.hooksPath is set to '{ghp}', which overrides .git/hooks/."
            )),
        };
    }

    if let Some(gd) = maybe_git_dir {
        let default_dir = gd.join("hooks");
        let installed = has_managed_core_hooks(&default_dir);
        return HookState {
            hooks_installed: installed,
            hooks_mode: if installed {
                "local".to_string()
            } else {
                "none".to_string()
            },
            hooks_path_conflict: false,
            active_hooks_dir: Some(default_dir),
            conflict_detail: None,
        };
    }

    HookState {
        hooks_installed: false,
        hooks_mode: "none".to_string(),
        hooks_path_conflict: false,
        active_hooks_dir: None,
        conflict_detail: None,
    }
}

/// Installs OwnCommit hooks locally or globally, chaining any pre-existing hook scripts.
pub fn install_hooks(
    cwd: &Path,
    owncommit_bin: &Path,
    global: bool,
    with_pre_push: bool,
    force: bool,
) -> Result<HookInstallResult, String> {
    let mut warnings = Vec::new();
    let (hooks_dir, hooks_mode) = if global {
        let dir = global_hooks_dir();
        if let Some(existing_ghp) = git::get_config(cwd, ConfigScope::Global, "core.hooksPath") {
            let existing_path = resolve_hook_path(cwd, &existing_ghp);
            if !paths_match(&existing_path, &dir) && !force {
                return Err(format!(
                    "Global core.hooksPath is already set to '{existing_ghp}'. Use --force to override or install per-repo."
                ));
            }
        }
        fs::create_dir_all(&dir)
            .map_err(|e| format!("failed to create global hooks dir {}: {e}", dir.display()))?;
        git::set_config(
            cwd,
            ConfigScope::Global,
            "core.hooksPath",
            &dir.to_string_lossy(),
        )?;
        (dir, "global".to_string())
    } else {
        let root = git::repo_root(cwd).ok_or_else(|| {
            "not inside a Git repository (run inside a repo or pass --global)".to_string()
        })?;
        let local_hp = git::get_config(cwd, ConfigScope::Local, "core.hooksPath");
        let global_hp = git::get_config(cwd, ConfigScope::Global, "core.hooksPath");

        if let Some(ref ghp) = global_hp {
            let gpath = resolve_hook_path(cwd, ghp);
            if local_hp.is_none() && !paths_match(&gpath, &global_hooks_dir()) {
                warnings.push(format!(
                    "Global core.hooksPath ('{ghp}') overrides .git/hooks/; local hooks may be skipped unless local core.hooksPath is set."
                ));
            }
        }

        if let Some(lhp) = local_hp {
            let dir = resolve_hook_path(&root, &lhp);
            fs::create_dir_all(&dir)
                .map_err(|e| format!("failed to create hooks dir {}: {e}", dir.display()))?;
            (dir, "local-hookspath".to_string())
        } else {
            let gd =
                git::git_dir(cwd).ok_or_else(|| "unable to locate .git directory".to_string())?;
            let dir = gd.join("hooks");
            fs::create_dir_all(&dir)
                .map_err(|e| format!("failed to create hooks dir {}: {e}", dir.display()))?;
            (dir, "local".to_string())
        }
    };

    let mut stages = vec![HookStage::PreCommit, HookStage::CommitMsg];
    if with_pre_push {
        stages.push(HookStage::PrePush);
    }

    let mut installed_stages = Vec::new();
    let mut chained_stages = Vec::new();

    for stage in stages {
        let chained = install_single_hook(&hooks_dir, stage, owncommit_bin)?;
        installed_stages.push(stage.file_name().to_string());
        if chained {
            chained_stages.push(stage.file_name().to_string());
        }
    }

    Ok(HookInstallResult {
        hooks_dir,
        hooks_mode,
        installed_stages,
        chained_stages,
        warnings,
    })
}

/// Uninstalls OwnCommit hook wrappers and restores any chained previous hooks.
pub fn uninstall_hooks(cwd: &Path, global: bool) -> Result<Vec<String>, String> {
    let hooks_dir = if global {
        let dir = global_hooks_dir();
        if let Some(ghp) = git::get_config(cwd, ConfigScope::Global, "core.hooksPath") {
            let resolved = resolve_hook_path(cwd, &ghp);
            if paths_match(&resolved, &dir) {
                git::unset_config(cwd, ConfigScope::Global, "core.hooksPath")?;
            }
        }
        dir
    } else {
        let root = git::repo_root(cwd).ok_or_else(|| "not inside a Git repository".to_string())?;
        if let Some(lhp) = git::get_config(cwd, ConfigScope::Local, "core.hooksPath") {
            resolve_hook_path(&root, &lhp)
        } else {
            git::git_dir(cwd)
                .ok_or_else(|| "unable to locate .git directory".to_string())?
                .join("hooks")
        }
    };

    let mut removed = Vec::new();
    for stage in [
        HookStage::PreCommit,
        HookStage::CommitMsg,
        HookStage::PrePush,
    ] {
        let hook_path = hooks_dir.join(stage.file_name());
        let prev_path = hooks_dir.join(format!("{}.owncommit-prev", stage.file_name()));

        let is_managed = hook_path.exists()
            && fs::read_to_string(&hook_path)
                .map(|c| c.contains(MARKER_START))
                .unwrap_or(false);

        if is_managed {
            if prev_path.exists() {
                fs::rename(&prev_path, &hook_path).map_err(|e| {
                    format!(
                        "failed to restore previous hook {}: {e}",
                        prev_path.display()
                    )
                })?;
            } else {
                fs::remove_file(&hook_path)
                    .map_err(|e| format!("failed to remove hook {}: {e}", hook_path.display()))?;
            }
            removed.push(stage.file_name().to_string());
        }
    }

    Ok(removed)
}

fn install_single_hook(
    hooks_dir: &Path,
    stage: HookStage,
    owncommit_bin: &Path,
) -> Result<bool, String> {
    let hook_path = hooks_dir.join(stage.file_name());
    let prev_path = hooks_dir.join(format!("{}.owncommit-prev", stage.file_name()));
    let mut chained = prev_path.exists();

    if hook_path.exists() {
        let existing = fs::read_to_string(&hook_path)
            .map_err(|e| format!("failed to read existing hook {}: {e}", hook_path.display()))?;
        if !existing.contains(MARKER_START) {
            if prev_path.exists() {
                return Err(format!(
                    "backup hook {} already exists alongside an unmanaged hook {}",
                    prev_path.display(),
                    hook_path.display()
                ));
            }
            fs::rename(&hook_path, &prev_path).map_err(|e| {
                format!(
                    "failed to back up existing hook {} to {}: {e}",
                    hook_path.display(),
                    prev_path.display()
                )
            })?;
            chained = true;
        }
    }

    let script = render_hook_script(stage, owncommit_bin, &prev_path);
    fs::write(&hook_path, script)
        .map_err(|e| format!("failed to write hook {}: {e}", hook_path.display()))?;
    set_executable(&hook_path)?;

    Ok(chained)
}

fn render_hook_script(stage: HookStage, owncommit_bin: &Path, prev_path: &Path) -> String {
    let stage_name = stage.file_name();
    let bin_escaped = shell_single_quote(&owncommit_bin.to_string_lossy());
    let prev_escaped = shell_single_quote(&prev_path.to_string_lossy());

    format!(
        "#!/bin/sh\n\
         {MARKER_START}\n\
         if command -v owncommit >/dev/null 2>&1; then\n\
           OWNCOMMIT_BIN=\"owncommit\"\n\
         else\n\
           OWNCOMMIT_BIN={bin_escaped}\n\
         fi\n\
         \"$OWNCOMMIT_BIN\" hook {stage_name} \"$@\"\n\
         OWNCOMMIT_RC=$?\n\
         if [ \"$OWNCOMMIT_RC\" -ne 0 ]; then\n\
           exit \"$OWNCOMMIT_RC\"\n\
         fi\n\
         {MARKER_END}\n\
         if [ -x {prev_escaped} ]; then\n\
           {prev_escaped} \"$@\"\n\
         fi\n"
    )
}

fn shell_single_quote(input: &str) -> String {
    let escaped = input.replace('\'', "'\\''");
    format!("'{escaped}'")
}

fn has_managed_core_hooks(dir: &Path) -> bool {
    [HookStage::PreCommit, HookStage::CommitMsg]
        .iter()
        .all(|stage| {
            let p = dir.join(stage.file_name());
            p.exists()
                && fs::read_to_string(&p)
                    .map(|c| c.contains(MARKER_START))
                    .unwrap_or(false)
        })
}

fn resolve_hook_path(base: &Path, raw: &str) -> PathBuf {
    let p = PathBuf::from(raw);
    if p.is_absolute() { p } else { base.join(p) }
}

fn paths_match(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => a == b,
    }
}

#[cfg(unix)]
fn set_executable(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let mut perms = fs::metadata(path)
        .map_err(|e| format!("failed to stat {}: {e}", path.display()))?
        .permissions();
    perms.set_mode(0o755);
    fs::set_permissions(path, perms).map_err(|e| format!("failed to chmod {}: {e}", path.display()))
}

#[cfg(not(unix))]
fn set_executable(_path: &Path) -> Result<(), String> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn install_chains_existing_hook_and_uninstall_restores_it() {
        let tmp = env::temp_dir().join(format!("owncommit-hook-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(&tmp)
            .status()
            .unwrap();

        let existing = tmp.join(".git/hooks/commit-msg");
        let original_body = "#!/bin/sh\necho custom-hook\n";
        fs::write(&existing, original_body).unwrap();
        set_executable(&existing).unwrap();

        let fake_bin = PathBuf::from("/usr/local/bin/owncommit");
        let res = install_hooks(&tmp, &fake_bin, false, false, false).unwrap();
        assert_eq!(res.hooks_mode, "local");
        assert_eq!(res.chained_stages, vec!["commit-msg".to_string()]);
        assert!(tmp.join(".git/hooks/commit-msg.owncommit-prev").exists());

        let state = inspect_hooks_state(&tmp);
        assert!(state.hooks_installed);
        assert!(!state.hooks_path_conflict);

        let removed = uninstall_hooks(&tmp, false).unwrap();
        assert!(removed.contains(&"commit-msg".to_string()));
        assert!(!tmp.join(".git/hooks/commit-msg.owncommit-prev").exists());
        assert_eq!(fs::read_to_string(&existing).unwrap(), original_body);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn install_respects_local_husky_hookspath() {
        let tmp = env::temp_dir().join(format!("owncommit-husky-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join(".husky")).unwrap();
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(&tmp)
            .status()
            .unwrap();
        Command::new("git")
            .args(["config", "core.hooksPath", ".husky"])
            .current_dir(&tmp)
            .status()
            .unwrap();

        let res = install_hooks(&tmp, &PathBuf::from("owncommit"), false, false, false).unwrap();
        assert_eq!(res.hooks_mode, "local-hookspath");
        assert!(tmp.join(".husky/commit-msg").exists());
        assert!(tmp.join(".husky/pre-commit").exists());

        let _ = fs::remove_dir_all(&tmp);
    }
}
