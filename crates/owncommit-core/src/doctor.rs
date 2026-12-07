use std::path::Path;

use crate::config::EffectiveConfig;
use crate::git;
use crate::hooks;
use crate::model::{DoctorCheck, DoctorCheckStatus, DoctorReport};

/// Runs offline diagnostic checks covering Git setup, owner identity,
/// GitHub noreply alignment, hook installation, `core.hooksPath` conflicts, and commit signing.
pub fn run_doctor(cwd: &Path, cfg: &EffectiveConfig) -> DoctorReport {
    let git_ver = git::git_version();
    let mut checks = Vec::new();

    // 1. Git availability
    match &git_ver {
        Some(ver) => checks.push(DoctorCheck {
            id: "git-installed".to_string(),
            status: DoctorCheckStatus::Pass,
            message: format!("Git {ver} is available."),
            fix_hint: None,
        }),
        None => checks.push(DoctorCheck {
            id: "git-installed".to_string(),
            status: DoctorCheckStatus::Fail,
            message: "Git executable was not found in PATH.".to_string(),
            fix_hint: Some("Install Git and ensure `git` is available on PATH.".to_string()),
        }),
    }

    // 2. Repository context
    let repo_root = git::repo_root(cwd);
    if let Some(ref root) = repo_root {
        checks.push(DoctorCheck {
            id: "inside-git-repo".to_string(),
            status: DoctorCheckStatus::Pass,
            message: format!("Inside Git repository: {}", root.display()),
            fix_hint: None,
        });
    } else {
        checks.push(DoctorCheck {
            id: "inside-git-repo".to_string(),
            status: DoctorCheckStatus::Warn,
            message: "Current directory is not inside a Git repository.".to_string(),
            fix_hint: Some(
                "Run inside a Git repo to inspect repo-specific hooks and policy.".to_string(),
            ),
        });
    }

    // 3 & 4 & 5. Identity configuration, AI collision, and GitHub noreply email check
    match &cfg.owner_identity {
        Some(id) => {
            checks.push(DoctorCheck {
                id: "identity-configured".to_string(),
                status: DoctorCheckStatus::Pass,
                message: format!("Resolved owner identity: {} (via {})", id.format_git_ident(), id.source),
                fix_hint: None,
            });

            if let Some(matched) = cfg.rules.match_author(&id.format_git_ident()) {
                checks.push(DoctorCheck {
                    id: "identity-not-ai".to_string(),
                    status: DoctorCheckStatus::Fail,
                    message: format!(
                        "Resolved owner identity matches AI rule '{}' ({}).",
                        matched.id, matched.tool
                    ),
                    fix_hint: Some(
                        "Update `git config user.name/user.email` or run `owncommit init` with your real identity."
                            .to_string(),
                    ),
                });
            } else {
                checks.push(DoctorCheck {
                    id: "identity-not-ai".to_string(),
                    status: DoctorCheckStatus::Pass,
                    message: "Owner identity does not match any AI assistant rule.".to_string(),
                    fix_hint: None,
                });
            }

            if is_github_noreply_email(&id.email) {
                checks.push(DoctorCheck {
                    id: "github-noreply-format".to_string(),
                    status: DoctorCheckStatus::Pass,
                    message: "Using GitHub noreply commit email (privacy-friendly and profile-linked)."
                        .to_string(),
                    fix_hint: None,
                });
            } else {
                checks.push(DoctorCheck {
                    id: "github-noreply-format".to_string(),
                    status: DoctorCheckStatus::Warn,
                    message: format!(
                        "Email '{}' is not a GitHub noreply address; GitHub only credits verified emails on your account.",
                        id.email
                    ),
                    fix_hint: Some(
                        "Verify this email in GitHub Settings > Emails, or configure your `<id>+<user>@users.noreply.github.com` email."
                            .to_string(),
                    ),
                });
            }
        }
        None => checks.push(DoctorCheck {
            id: "identity-configured".to_string(),
            status: DoctorCheckStatus::Fail,
            message: "No owner identity (user.name + user.email) could be resolved.".to_string(),
            fix_hint: Some(
                "Run `owncommit init --name \"Your Name\" --email \"you@users.noreply.github.com\"` or set `git config user.name` & `user.email`."
                    .to_string(),
            ),
        }),
    }

    // 6 & 7. Hooks installed & core.hooksPath conflict
    let hook_state = hooks::inspect_hooks_state(cwd);
    if repo_root.is_some() || hook_state.hooks_mode == "global" {
        if hook_state.hooks_installed {
            checks.push(DoctorCheck {
                id: "hooks-installed".to_string(),
                status: DoctorCheckStatus::Pass,
                message: format!(
                    "OwnCommit hooks active (mode: {}, dir: {}).",
                    hook_state.hooks_mode,
                    hook_state
                        .active_hooks_dir
                        .as_ref()
                        .map(|p| p.display().to_string())
                        .unwrap_or_default()
                ),
                fix_hint: None,
            });
        } else {
            checks.push(DoctorCheck {
                id: "hooks-installed".to_string(),
                status: DoctorCheckStatus::Warn,
                message: "OwnCommit hooks are not installed in this repository.".to_string(),
                fix_hint: Some(
                    "Run `owncommit install` in this repository (or `owncommit install --global`)."
                        .to_string(),
                ),
            });
        }
    }

    if hook_state.hooks_path_conflict {
        checks.push(DoctorCheck {
            id: "hooks-path-conflict".to_string(),
            status: DoctorCheckStatus::Warn,
            message: hook_state
                .conflict_detail
                .unwrap_or_else(|| "Conflicting core.hooksPath detected.".to_string()),
            fix_hint: Some(
                "Ensure OwnCommit is installed inside the active `core.hooksPath` directory."
                    .to_string(),
            ),
        });
    } else {
        checks.push(DoctorCheck {
            id: "hooks-path-conflict".to_string(),
            status: DoctorCheckStatus::Pass,
            message: "No conflicting core.hooksPath detected.".to_string(),
            fix_hint: None,
        });
    }

    // 8. Commit signing compatibility
    if repo_root.is_some() {
        let (signing_enabled, signing_fmt) = git::commit_signing_info(cwd);
        if signing_enabled {
            let fmt_label = signing_fmt.as_deref().unwrap_or("gpg");
            checks.push(DoctorCheck {
                id: "signing-compatibility".to_string(),
                status: DoctorCheckStatus::Pass,
                message: format!(
                    "Commit signing enabled ({fmt_label}); OwnCommit commit-msg hook runs before signing to keep signatures valid."
                ),
                fix_hint: None,
            });
        }
    }

    DoctorReport {
        git_version: git_ver,
        checks,
    }
}

fn is_github_noreply_email(email: &str) -> bool {
    let lower = email.trim().to_ascii_lowercase();
    lower.ends_with("@users.noreply.github.com")
}

#[cfg(test)]
mod tests {
    use super::is_github_noreply_email;

    #[test]
    fn recognizes_github_noreply_addresses() {
        assert!(is_github_noreply_email(
            "12345+ali@users.noreply.github.com"
        ));
        assert!(is_github_noreply_email("ali@users.noreply.github.com"));
        assert!(!is_github_noreply_email("ali@example.com"));
    }
}
