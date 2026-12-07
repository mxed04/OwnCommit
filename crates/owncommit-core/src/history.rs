use std::collections::{BTreeMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::audit;
use crate::config::{EffectiveConfig, resolve_effective_config};
use crate::git;
use crate::message::process_commit_message;
use crate::model::{
    BackupRefSnapshot, EntryVector, HistoryApplyReport, HistoryBackupInfo, HistoryCommitPreview,
    HistoryPreviewReport, HistoryRollbackReport, PolicyMode, ShaMapping,
};
use crate::policy::evaluate_commit;

/// Target revision scope for `preview_history` and `apply_history`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum HistoryScope {
    /// Default scope: `@{u}..HEAD` if an upstream tracking branch exists, else the current branch (`HEAD`).
    #[default]
    Default,
    /// All local branches, tags, and `HEAD` (`--all`).
    All,
    /// A specific branch (`--branch <name>`).
    Branch(String),
    /// An explicit Git revision range (`--range <A..B>`).
    Range(String),
}

/// Output of `preview_history` separating the contract report from envelope warnings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryPreviewResult {
    pub report: HistoryPreviewReport,
    pub warnings: Vec<String>,
}

/// Options controlling `apply_history`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryApplyOptions {
    pub scope: HistoryScope,
    pub confirmed: bool,
}

/// Output of `apply_history` separating the report from envelope warnings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryApplyResult {
    pub report: HistoryApplyReport,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone)]
struct ResolvedScope {
    range_label: String,
    log_args: Vec<String>,
    export_args: Vec<String>,
    empty_repo: bool,
}

struct RewriteLockGuard {
    path: PathBuf,
}

impl RewriteLockGuard {
    fn acquire(git_dir: &Path) -> Result<Self, String> {
        let owncommit_dir = git_dir.join("owncommit");
        fs::create_dir_all(&owncommit_dir).map_err(|e| {
            format!(
                "failed to create owncommit metadata directory {}: {e}",
                owncommit_dir.display()
            )
        })?;
        let lock_path = owncommit_dir.join("rewrite.lock");
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&lock_path)
            .map_err(|e| {
                if e.kind() == std::io::ErrorKind::AlreadyExists {
                    format!(
                        "another history rewrite or rollback is already in progress (lock: {})",
                        lock_path.display()
                    )
                } else {
                    format!("failed to acquire lock {}: {e}", lock_path.display())
                }
            })?;
        let _ = writeln!(file, "pid={}", std::process::id());
        Ok(Self { path: lock_path })
    }
}

impl Drop for RewriteLockGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

struct TempDirGuard {
    path: PathBuf,
}

impl TempDirGuard {
    fn create(parent: &Path, name: &str) -> Result<Self, String> {
        let dir = parent.join(name);
        fs::create_dir_all(&dir)
            .map_err(|e| format!("failed to create scratch directory {}: {e}", dir.display()))?;
        Ok(Self { path: dir })
    }
}

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Returns `<git_dir>/owncommit/backups` for the repository containing `cwd`.
pub fn backups_dir(cwd: &Path) -> Result<PathBuf, String> {
    let git_dir = git::git_dir(cwd).ok_or_else(|| "not inside a Git repository".to_string())?;
    Ok(git_dir.join("owncommit").join("backups"))
}

struct ScannedHistory {
    resolved: ResolvedScope,
    result: HistoryPreviewResult,
    clean_exclusions: Vec<String>,
}

/// Inspects commits in `scope` without mutating the repository and returns affected commit previews + warnings.
pub fn preview_history(
    cwd: &Path,
    cfg: &EffectiveConfig,
    scope: &HistoryScope,
) -> Result<HistoryPreviewResult, String> {
    Ok(scan_history(cwd, cfg, scope)?.result)
}

fn scan_history(
    cwd: &Path,
    cfg: &EffectiveConfig,
    scope: &HistoryScope,
) -> Result<ScannedHistory, String> {
    if git::repo_root(cwd).is_none() {
        return Err("not inside a Git repository".to_string());
    }

    let mut warnings = cfg.warnings.clone();
    let resolved = resolve_scope(cwd, scope)?;
    if resolved.empty_repo {
        return Ok(ScannedHistory {
            result: HistoryPreviewResult {
                report: HistoryPreviewReport {
                    range: resolved.range_label.clone(),
                    total_commits_scanned: 0,
                    affected_commits_count: 0,
                    signed_commits_affected: 0,
                    commits: Vec::new(),
                },
                warnings,
            },
            resolved,
            clean_exclusions: Vec::new(),
        });
    }

    let log_refs: Vec<&str> = resolved.log_args.iter().map(String::as_str).collect();
    let commits = git::read_commits_with_details(cwd, &log_refs)?;
    let total_commits_scanned = commits.len();

    let is_rewriting_policy = matches!(cfg.policy, PolicyMode::CleanDisclose | PolicyMode::Clean);
    let mut previews = Vec::new();
    let mut signed_commits_affected = 0usize;
    let mut missing_owner_identity = false;
    let mut will_rehash_shas: HashSet<String> = HashSet::new();

    for c in &commits {
        let eval = evaluate_commit(
            Some(&c.author),
            Some(&c.committer),
            &c.message,
            cfg.policy,
            &cfg.rules,
        );
        let r2_author = cfg.rules.match_author(&c.author).is_some();
        let r2_committer = cfg.rules.match_author(&c.committer).is_some();
        let parent_rehashed = c.parents.iter().any(|p| will_rehash_shas.contains(p));

        if eval.findings.is_empty() {
            if parent_rehashed {
                will_rehash_shas.insert(c.sha.clone());
                if c.is_signed {
                    signed_commits_affected += 1;
                }
            }
            continue;
        }

        will_rehash_shas.insert(c.sha.clone());
        if c.is_signed {
            signed_commits_affected += 1;
        }

        let (new_author, removed_trailers, added_trailers) = if is_rewriting_policy {
            let msg_res = process_commit_message(&c.message, cfg.policy, &cfg.rules);
            let removed = msg_res
                .findings
                .iter()
                .filter(|f| matches!(f.vector, EntryVector::R1 | EntryVector::R5))
                .map(|f| f.matched_text.clone())
                .collect::<Vec<_>>();
            let added = if cfg.policy == PolicyMode::CleanDisclose {
                extract_added_assisted_by_trailers(&c.message, msg_res.rewritten.as_deref())
            } else {
                Vec::new()
            };
            let next_author = if r2_author {
                if let Some(ref owner) = cfg.owner_identity {
                    Some(owner.format_git_ident())
                } else {
                    missing_owner_identity = true;
                    None
                }
            } else {
                if r2_committer && cfg.owner_identity.is_none() {
                    missing_owner_identity = true;
                }
                None
            };
            (next_author, removed, added)
        } else {
            (None, Vec::new(), Vec::new())
        };

        previews.push(HistoryCommitPreview {
            sha: c.sha.clone(),
            is_signed: c.is_signed,
            old_author: c.author.clone(),
            new_author,
            removed_trailers,
            added_trailers,
        });
    }

    let affected_commits_count = previews.len();
    if missing_owner_identity {
        warnings.push(
            "AI Author/Committer (R2) detected, but no owner identity is configured; run `owncommit init --name ... --email ...` or set git user.name/user.email before rewriting."
                .to_string(),
        );
    }

    if signed_commits_affected > 0 {
        warnings.push(format!(
            "{signed_commits_affected} signed commit(s) will lose their cryptographic signature and require re-signing."
        ));
    }

    let mut clean_exclusions = Vec::new();
    if !will_rehash_shas.is_empty() {
        let scanned_shas: HashSet<&str> = commits.iter().map(|c| c.sha.as_str()).collect();
        let has_child: HashSet<&str> = commits
            .iter()
            .flat_map(|c| c.parents.iter().map(String::as_str))
            .collect();
        let mut exclusion_set: HashSet<String> = HashSet::new();

        for c in &commits {
            if will_rehash_shas.contains(&c.sha) {
                for p in &c.parents {
                    if scanned_shas.contains(p.as_str()) && !will_rehash_shas.contains(p) {
                        exclusion_set.insert(format!("^{p}"));
                    }
                }
            } else if !has_child.contains(c.sha.as_str()) {
                exclusion_set.insert(format!("^{}", c.sha));
            }
        }
        clean_exclusions = exclusion_set.into_iter().collect();
        clean_exclusions.sort();

        let rehashed_list: Vec<String> = will_rehash_shas.into_iter().collect();
        let published = git::find_published_commits(cwd, &log_refs, &rehashed_list)?;
        if !published.is_empty() {
            warnings.push(format!(
                "{} target commit(s) are already reachable from remote tracking refs; rewriting published history requires `git push --force-with-lease` and team coordination.",
                published.len()
            ));
        }
    }

    if !is_rewriting_policy && affected_commits_count > 0 {
        warnings.push(format!(
            "Active policy '{}' does not modify commits; re-run with policy 'clean-disclose' or 'clean' to rewrite history.",
            cfg.policy
        ));
    }

    Ok(ScannedHistory {
        result: HistoryPreviewResult {
            report: HistoryPreviewReport {
                range: resolved.range_label.clone(),
                total_commits_scanned,
                affected_commits_count,
                signed_commits_affected,
                commits: previews,
            },
            warnings,
        },
        resolved,
        clean_exclusions,
    })
}

/// Creates a verified `git bundle` and JSON manifest snapshot under `<git_dir>/owncommit/backups/`.
pub fn create_backup(cwd: &Path) -> Result<HistoryBackupInfo, String> {
    let dir = backups_dir(cwd)?;
    let refs_raw = git::list_refs(cwd)?;
    let head_sha = git::resolve_commit_sha(cwd, "HEAD");
    if refs_raw.is_empty() && head_sha.is_none() {
        return Err("cannot create backup of an empty repository with no commits".to_string());
    }

    fs::create_dir_all(&dir)
        .map_err(|e| format!("failed to create backups directory {}: {e}", dir.display()))?;

    let (backup_id, created_at_utc) = allocate_unique_backup_id(&dir)?;
    let bundle_path = dir.join(format!("{backup_id}.bundle"));
    let manifest_path = dir.join(format!("{backup_id}.json"));

    git::create_bundle(cwd, &bundle_path)?;
    if let Err(err) = git::verify_bundle(cwd, &bundle_path) {
        let _ = fs::remove_file(&bundle_path);
        return Err(err);
    }

    let mut refs: Vec<BackupRefSnapshot> = refs_raw
        .into_iter()
        .map(|(ref_name, sha)| BackupRefSnapshot { ref_name, sha })
        .collect();
    refs.sort_by(|a, b| a.ref_name.cmp(&b.ref_name));

    let info = HistoryBackupInfo {
        backup_id,
        created_at_utc,
        head_ref: git::head_symbolic_ref(cwd),
        head_sha,
        bundle_path: bundle_path.to_string_lossy().to_string(),
        refs,
        sha_mappings: Vec::new(),
        re_sign_hint: None,
    };

    write_backup_manifest(&manifest_path, &info)?;
    Ok(info)
}

/// Lists all backup manifests under `<git_dir>/owncommit/backups/` in newest-first order.
pub fn list_backups(cwd: &Path) -> Result<Vec<HistoryBackupInfo>, String> {
    let dir = backups_dir(cwd)?;
    if !dir.exists() {
        return Ok(Vec::new());
    }

    let entries = fs::read_dir(&dir)
        .map_err(|e| format!("failed to read backups directory {}: {e}", dir.display()))?;
    let mut backups = Vec::new();

    for entry_res in entries {
        let entry = entry_res.map_err(|e| format!("failed to read backup entry: {e}"))?;
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some("json") {
            continue;
        }
        let raw = fs::read_to_string(&path)
            .map_err(|e| format!("failed to read backup manifest {}: {e}", path.display()))?;
        let info: HistoryBackupInfo = serde_json::from_str(&raw)
            .map_err(|e| format!("invalid backup manifest {}: {e}", path.display()))?;
        backups.push(info);
    }

    backups.sort_by(|a, b| {
        b.created_at_utc
            .cmp(&a.created_at_utc)
            .then_with(|| b.backup_id.cmp(&a.backup_id))
    });
    Ok(backups)
}

/// Restores repository refs, `HEAD`, and working tree from `<backup_id>.bundle` + `<backup_id>.json`,
/// deleting any refs created after the backup snapshot.
pub fn rollback_backup(cwd: &Path, backup_id: &str) -> Result<HistoryRollbackReport, String> {
    validate_backup_id(backup_id)?;
    let git_dir = git::git_dir(cwd).ok_or_else(|| "not inside a Git repository".to_string())?;
    let active_audit_path = resolve_effective_config(cwd, None)
        .ok()
        .and_then(|c| c.audit_log_path);
    if !is_working_tree_clean_for_history(cwd, active_audit_path.as_deref())? {
        return Err(
            "working tree or index is not clean; commit or stash changes before rolling back"
                .to_string(),
        );
    }

    let _lock = RewriteLockGuard::acquire(&git_dir)?;
    let dir = git_dir.join("owncommit").join("backups");
    let manifest_path = dir.join(format!("{backup_id}.json"));
    let bundle_path = dir.join(format!("{backup_id}.bundle"));

    if !manifest_path.exists() {
        return Err(format!(
            "backup manifest not found for id '{backup_id}': {}",
            manifest_path.display()
        ));
    }
    if !bundle_path.exists() {
        return Err(format!(
            "backup bundle not found for id '{backup_id}': {}",
            bundle_path.display()
        ));
    }

    let raw_manifest = fs::read_to_string(&manifest_path)
        .map_err(|e| format!("failed to read backup manifest: {e}"))?;
    let manifest: HistoryBackupInfo = serde_json::from_str(&raw_manifest)
        .map_err(|e| format!("invalid backup manifest {}: {e}", manifest_path.display()))?;

    git::verify_bundle(cwd, &bundle_path)?;
    git::unbundle_objects(cwd, &bundle_path)?;

    let current_refs = git::list_refs(cwd)?;
    let backup_ref_names: HashSet<&str> =
        manifest.refs.iter().map(|r| r.ref_name.as_str()).collect();

    let updates: Vec<(String, String)> = manifest
        .refs
        .iter()
        .map(|r| (r.ref_name.clone(), r.sha.clone()))
        .collect();

    let deletes: Vec<String> = current_refs
        .into_iter()
        .filter(|(ref_name, _)| !backup_ref_names.contains(ref_name.as_str()))
        .map(|(ref_name, _)| ref_name)
        .collect();

    // Update target refs first, restore HEAD + reset index/worktree, then delete post-backup refs.
    git::update_refs_batch(cwd, &updates, &[])?;
    git::restore_head_and_reset_hard(
        cwd,
        manifest.head_ref.as_deref(),
        manifest.head_sha.as_deref(),
    )?;
    git::update_refs_batch(cwd, &[], &deletes)?;

    Ok(HistoryRollbackReport {
        backup_id: manifest.backup_id,
        restored_head_ref: manifest.head_ref,
        restored_head_sha: manifest.head_sha,
        restored_refs_count: updates.len(),
        deleted_refs: deletes,
    })
}

/// Safely rewrites matching commits in `options.scope` using a verified backup and byte-safe
/// `git fast-export` / `git fast-import` stream transformation.
pub fn apply_history(
    cwd: &Path,
    cfg: &EffectiveConfig,
    options: &HistoryApplyOptions,
) -> Result<HistoryApplyResult, String> {
    if !options.confirmed {
        return Err(
            "history rewrite requires explicit confirmation (FR-12 / NFR-03: set confirmed = true)"
                .to_string(),
        );
    }
    let git_dir = git::git_dir(cwd).ok_or_else(|| "not inside a Git repository".to_string())?;
    if !is_working_tree_clean_for_history(cwd, cfg.audit_log_path.as_deref())? {
        return Err(
            "working tree or index is not clean; commit or stash changes before rewriting history"
                .to_string(),
        );
    }

    let scanned = scan_history(cwd, cfg, &options.scope)?;
    let preview = scanned.result;
    if preview.report.affected_commits_count == 0 {
        return Ok(HistoryApplyResult {
            report: HistoryApplyReport {
                range: preview.report.range,
                backup_id: None,
                backup_bundle_path: None,
                total_commits_scanned: preview.report.total_commits_scanned,
                rewritten_commits_count: 0,
                signed_commits_affected: 0,
                sha_mappings: Vec::new(),
                re_sign_hint: None,
            },
            warnings: preview.warnings,
        });
    }

    if !matches!(cfg.policy, PolicyMode::CleanDisclose | PolicyMode::Clean) {
        return Err(format!(
            "history rewrite requires 'clean-disclose' or 'clean' policy (current policy is '{}')",
            cfg.policy
        ));
    }

    let needs_owner_identity = preview
        .warnings
        .iter()
        .any(|w| w.contains("no owner identity is configured"));
    if needs_owner_identity && cfg.owner_identity.is_none() {
        return Err(
            "cannot replace AI Author/Committer identity (R2) because no owner identity is configured"
                .to_string(),
        );
    }

    let resolved = scanned.resolved;
    let _lock = RewriteLockGuard::acquire(&git_dir)?;

    let mut backup = create_backup(cwd)?;
    let owncommit_dir = git_dir.join("owncommit");
    let temp_dir = TempDirGuard::create(&owncommit_dir, &format!("tmp-{}", backup.backup_id))?;
    let export_marks_path = temp_dir.path.join("export.marks");
    let import_marks_path = temp_dir.path.join("import.marks");

    let mut export_args = resolved.export_args;
    if !scanned.clean_exclusions.is_empty() {
        if !export_args
            .iter()
            .any(|arg| arg == "--reference-excluded-parents")
        {
            export_args.insert(0, "--reference-excluded-parents".to_string());
        }
        export_args.extend(scanned.clean_exclusions);
    }
    let export_refs: Vec<&str> = export_args.iter().map(String::as_str).collect();
    let exported_stream = git::fast_export(cwd, &export_refs, &export_marks_path)?;
    let rewritten = rewrite_fast_export_stream(&exported_stream, cfg)?;

    if rewritten.commits_modified == 0 {
        return Ok(HistoryApplyResult {
            report: HistoryApplyReport {
                range: preview.report.range,
                backup_id: Some(backup.backup_id),
                backup_bundle_path: Some(backup.bundle_path),
                total_commits_scanned: preview.report.total_commits_scanned,
                rewritten_commits_count: 0,
                signed_commits_affected: preview.report.signed_commits_affected,
                sha_mappings: Vec::new(),
                re_sign_hint: None,
            },
            warnings: preview.warnings,
        });
    }

    git::fast_import(cwd, &rewritten.rewritten_stream, &import_marks_path)?;
    git::reset_hard_head(cwd)?;

    let export_marks = read_marks_file(&export_marks_path)?;
    let import_marks = read_marks_file(&import_marks_path)?;
    let sha_mappings = compute_sha_mappings(&export_marks, &import_marks, &rewritten.commit_marks);

    let re_sign_hint = if preview.report.signed_commits_affected > 0 {
        Some(build_re_sign_hint(cwd))
    } else {
        None
    };

    backup.sha_mappings = sha_mappings.clone();
    backup.re_sign_hint = re_sign_hint.clone();
    let manifest_path = owncommit_dir
        .join("backups")
        .join(format!("{}.json", backup.backup_id));
    write_backup_manifest(&manifest_path, &backup)?;

    Ok(HistoryApplyResult {
        report: HistoryApplyReport {
            range: preview.report.range,
            backup_id: Some(backup.backup_id),
            backup_bundle_path: Some(backup.bundle_path),
            total_commits_scanned: preview.report.total_commits_scanned,
            rewritten_commits_count: rewritten.commits_modified,
            signed_commits_affected: preview.report.signed_commits_affected,
            sha_mappings,
            re_sign_hint,
        },
        warnings: preview.warnings,
    })
}

fn is_working_tree_clean_for_history(
    cwd: &Path,
    audit_log_path: Option<&Path>,
) -> Result<bool, String> {
    if let Some(p) = audit_log_path {
        git::is_working_tree_clean_ignoring_untracked(cwd, &[p])
    } else {
        git::is_working_tree_clean(cwd)
    }
}

fn resolve_scope(cwd: &Path, scope: &HistoryScope) -> Result<ResolvedScope, String> {
    match scope {
        HistoryScope::Default => {
            if git::upstream_ref(cwd).is_some() {
                return Ok(ResolvedScope {
                    range_label: "@{u}..HEAD".to_string(),
                    log_args: vec!["@{u}..HEAD".to_string()],
                    export_args: vec![
                        "--reference-excluded-parents".to_string(),
                        "@{u}..HEAD".to_string(),
                    ],
                    empty_repo: false,
                });
            }
            if git::resolve_commit_sha(cwd, "HEAD").is_none() {
                return Ok(ResolvedScope {
                    range_label: "HEAD".to_string(),
                    log_args: Vec::new(),
                    export_args: Vec::new(),
                    empty_repo: true,
                });
            }
            if let Some(branch) = git::head_short_branch(cwd) {
                let full_ref = format!("refs/heads/{branch}");
                return Ok(ResolvedScope {
                    range_label: branch,
                    log_args: vec![full_ref.clone()],
                    export_args: vec![full_ref],
                    empty_repo: false,
                });
            }
            Ok(ResolvedScope {
                range_label: "HEAD".to_string(),
                log_args: vec!["HEAD".to_string()],
                export_args: vec!["HEAD".to_string()],
                empty_repo: false,
            })
        }
        HistoryScope::All => {
            let refs = git::list_refs(cwd)?;
            let has_local_refs = refs
                .iter()
                .any(|(r, _)| r.starts_with("refs/heads/") || r.starts_with("refs/tags/"));
            let has_head = git::resolve_commit_sha(cwd, "HEAD").is_some();
            if !has_local_refs && !has_head {
                return Ok(ResolvedScope {
                    range_label: "--all".to_string(),
                    log_args: Vec::new(),
                    export_args: Vec::new(),
                    empty_repo: true,
                });
            }
            let mut args = vec!["--branches".to_string(), "--tags".to_string()];
            if has_head {
                args.push("HEAD".to_string());
            }
            Ok(ResolvedScope {
                range_label: "--all".to_string(),
                log_args: args.clone(),
                export_args: args,
                empty_repo: false,
            })
        }
        HistoryScope::Branch(raw_name) => {
            let trimmed = raw_name.trim();
            if trimmed.is_empty() || trimmed.starts_with('-') {
                return Err(format!("invalid branch name '{raw_name}'"));
            }
            let candidate_ref = if trimmed.starts_with("refs/") {
                trimmed.to_string()
            } else {
                let heads_ref = format!("refs/heads/{trimmed}");
                if git::resolve_commit_sha(cwd, &heads_ref).is_some() {
                    heads_ref
                } else {
                    trimmed.to_string()
                }
            };
            if git::resolve_commit_sha(cwd, &candidate_ref).is_none() {
                return Err(format!("branch '{trimmed}' does not resolve to a commit"));
            }
            Ok(ResolvedScope {
                range_label: trimmed.to_string(),
                log_args: vec![candidate_ref.clone()],
                export_args: vec![candidate_ref],
                empty_repo: false,
            })
        }
        HistoryScope::Range(raw_range) => {
            let trimmed = raw_range.trim();
            if trimmed.is_empty() {
                return Err("revision range cannot be empty".to_string());
            }
            let tokens: Vec<String> = trimmed.split_whitespace().map(str::to_string).collect();
            if tokens.is_empty() || tokens.iter().any(|t| t.starts_with('-')) {
                return Err(format!("invalid revision range '{raw_range}'"));
            }
            let mut export_args = Vec::with_capacity(tokens.len() + 1);
            export_args.push("--reference-excluded-parents".to_string());
            export_args.extend(tokens.clone());
            Ok(ResolvedScope {
                range_label: trimmed.to_string(),
                log_args: tokens,
                export_args,
                empty_repo: false,
            })
        }
    }
}

fn extract_added_assisted_by_trailers(original: &str, rewritten: Option<&str>) -> Vec<String> {
    let Some(new_msg) = rewritten else {
        return Vec::new();
    };
    let original_assisted: HashSet<String> = original
        .replace("\r\n", "\n")
        .lines()
        .filter(|l| {
            l.trim_start()
                .to_ascii_lowercase()
                .starts_with("assisted-by:")
        })
        .map(|l| l.trim().to_ascii_lowercase())
        .collect();

    new_msg
        .replace("\r\n", "\n")
        .lines()
        .filter(|l| {
            l.trim_start()
                .to_ascii_lowercase()
                .starts_with("assisted-by:")
        })
        .map(|l| l.trim().to_string())
        .filter(|l| !original_assisted.contains(&l.to_ascii_lowercase()))
        .collect()
}

fn build_re_sign_hint(cwd: &Path) -> String {
    let (_, fmt) = git::commit_signing_info(cwd);
    if fmt
        .as_deref()
        .is_some_and(|f| f.eq_ignore_ascii_case("ssh"))
    {
        "Rewritten commits lost their SSH cryptographic signatures (FR-14). Re-sign local commits after verifying your SSH key with: `git rebase --exec 'git commit --amend --no-edit -S' <base>`."
            .to_string()
    } else {
        "Rewritten commits lost their cryptographic signatures (FR-14). Re-sign local commits with: `git rebase --exec 'git commit --amend --no-edit -S' <base>`."
            .to_string()
    }
}

fn allocate_unique_backup_id(dir: &Path) -> Result<(String, String), String> {
    let dur = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| format!("system clock error: {e}"))?;
    let secs = dur.as_secs();
    let millis = dur.subsec_millis();
    let created_at_utc = audit::format_utc_rfc3339(secs);
    let compact_utc = created_at_utc.replace(['-', ':'], "");
    let base_stem = compact_utc.trim_end_matches('Z');
    let base_id = format!("{base_stem}-{millis:03}Z");

    for seq in 0u32..1000 {
        let candidate = if seq == 0 {
            base_id.clone()
        } else {
            format!("{base_id}-{seq}")
        };
        if !dir.join(format!("{candidate}.json")).exists()
            && !dir.join(format!("{candidate}.bundle")).exists()
        {
            return Ok((candidate, created_at_utc));
        }
    }

    Err("failed to allocate unique backup id after 1000 attempts".to_string())
}

fn validate_backup_id(backup_id: &str) -> Result<(), String> {
    if backup_id.is_empty()
        || backup_id == "."
        || backup_id == ".."
        || backup_id.contains("..")
        || !backup_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return Err(format!("invalid backup_id '{backup_id}'"));
    }
    Ok(())
}

fn write_backup_manifest(path: &Path, info: &HistoryBackupInfo) -> Result<(), String> {
    let json = serde_json::to_string_pretty(info)
        .map_err(|e| format!("failed to serialize backup manifest: {e}"))?;
    fs::write(path, json)
        .map_err(|e| format!("failed to write backup manifest {}: {e}", path.display()))
}

fn read_marks_file(path: &Path) -> Result<BTreeMap<u64, String>, String> {
    if !path.exists() {
        return Ok(BTreeMap::new());
    }
    let raw = fs::read_to_string(path)
        .map_err(|e| format!("failed to read marks file {}: {e}", path.display()))?;
    let mut marks = BTreeMap::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Some((mark_tok, sha)) = trimmed.split_once(' ') else {
            continue;
        };
        if let Some(num_str) = mark_tok.strip_prefix(':')
            && let Ok(id) = num_str.parse::<u64>()
        {
            marks.insert(id, sha.trim().to_string());
        }
    }
    Ok(marks)
}

fn compute_sha_mappings(
    export_marks: &BTreeMap<u64, String>,
    import_marks: &BTreeMap<u64, String>,
    commit_marks: &HashSet<u64>,
) -> Vec<ShaMapping> {
    let mut mappings = Vec::new();
    for (&mark_id, old_sha) in export_marks {
        if !commit_marks.is_empty() && !commit_marks.contains(&mark_id) {
            continue;
        }
        if let Some(new_sha) = import_marks.get(&mark_id)
            && new_sha != old_sha
        {
            mappings.push(ShaMapping {
                old_sha: old_sha.clone(),
                new_sha: new_sha.clone(),
            });
        }
    }
    mappings
}

#[derive(Debug)]
struct RewriteStreamResult {
    rewritten_stream: Vec<u8>,
    #[cfg_attr(not(test), allow(dead_code))]
    commits_seen: usize,
    commits_modified: usize,
    commit_marks: HashSet<u64>,
}

/// Parses a `git fast-export` stream as raw bytes (`&[u8]`), slicing `data <byte_len>\n` blocks
/// by exact byte count so binary blobs, UTF-8/Persian messages, merge commits, and tags remain
/// completely lossless.
fn rewrite_fast_export_stream(
    stream: &[u8],
    cfg: &EffectiveConfig,
) -> Result<RewriteStreamResult, String> {
    let mut out = Vec::with_capacity(stream.len());
    let mut pos = 0usize;
    let mut commits_seen = 0usize;
    let mut commits_modified = 0usize;
    let mut commit_marks = HashSet::new();

    while pos < stream.len() {
        let Some(line) = read_line_bytes(stream, &mut pos) else {
            break;
        };
        let stripped = strip_line_ending(line);

        if stripped.is_empty() {
            out.extend_from_slice(line);
            continue;
        }

        if stripped == b"blob" {
            out.extend_from_slice(line);
            copy_blob_body(stream, &mut pos, &mut out)?;
            continue;
        }

        if let Some(ref_bytes) = stripped.strip_prefix(b"commit ") {
            let ref_str = String::from_utf8_lossy(ref_bytes);
            if ref_str != "HEAD" && !ref_str.starts_with("refs/") {
                return Err(format!(
                    "cannot rewrite range target '{ref_str}': range tip must resolve to a branch/ref or HEAD"
                ));
            }
            out.extend_from_slice(line);
            let (modified, mark_id) = process_commit_block(stream, &mut pos, &mut out, cfg)?;
            commits_seen += 1;
            if modified {
                commits_modified += 1;
            }
            if let Some(id) = mark_id {
                commit_marks.insert(id);
            }
            continue;
        }

        if stripped.starts_with(b"tag ") {
            out.extend_from_slice(line);
            copy_tag_body(stream, &mut pos, &mut out)?;
            continue;
        }

        if stripped.starts_with(b"reset ") {
            out.extend_from_slice(line);
            copy_reset_body(stream, &mut pos, &mut out);
            continue;
        }

        if stripped == b"alias" {
            out.extend_from_slice(line);
            copy_alias_body(stream, &mut pos, &mut out);
            continue;
        }

        if stripped.starts_with(b"feature ")
            || stripped == b"done"
            || stripped.starts_with(b"progress ")
            || stripped == b"checkpoint"
            || stripped.starts_with(b"#")
        {
            out.extend_from_slice(line);
            continue;
        }

        return Err(format!(
            "unsupported fast-export stream command: {}",
            String::from_utf8_lossy(stripped)
        ));
    }

    Ok(RewriteStreamResult {
        rewritten_stream: out,
        commits_seen,
        commits_modified,
        commit_marks,
    })
}

fn copy_blob_body(stream: &[u8], pos: &mut usize, out: &mut Vec<u8>) -> Result<(), String> {
    while *pos < stream.len() {
        let Some(line) = read_line_bytes(stream, pos) else {
            break;
        };
        out.extend_from_slice(line);
        let stripped = strip_line_ending(line);
        if stripped.is_empty() {
            break;
        }
        if let Some(len) = parse_data_byte_len(stripped)? {
            let payload = read_exact_bytes(stream, pos, len, "blob")?;
            out.extend_from_slice(payload);
            break;
        }
    }
    Ok(())
}

fn copy_tag_body(stream: &[u8], pos: &mut usize, out: &mut Vec<u8>) -> Result<(), String> {
    while *pos < stream.len() {
        let Some(line) = read_line_bytes(stream, pos) else {
            break;
        };
        out.extend_from_slice(line);
        let stripped = strip_line_ending(line);
        if stripped.is_empty() {
            break;
        }
        if let Some(len) = parse_data_byte_len(stripped)? {
            let payload = read_exact_bytes(stream, pos, len, "tag")?;
            out.extend_from_slice(payload);
            break;
        }
    }
    Ok(())
}

fn copy_reset_body(stream: &[u8], pos: &mut usize, out: &mut Vec<u8>) {
    // `reset <ref>` optionally accepts a single `from <committish>` and optional LF,
    // and can be followed immediately by `commit <ref>` with no blank line.
    if peek_line(stream, *pos).is_some_and(|next| strip_line_ending(next).starts_with(b"from "))
        && let Some(from_line) = read_line_bytes(stream, pos)
    {
        out.extend_from_slice(from_line);
    }
    if peek_line(stream, *pos).is_some_and(|next| strip_line_ending(next).is_empty())
        && let Some(blank) = read_line_bytes(stream, pos)
    {
        out.extend_from_slice(blank);
    }
}

fn copy_alias_body(stream: &[u8], pos: &mut usize, out: &mut Vec<u8>) {
    while *pos < stream.len() {
        let Some(next) = peek_line(stream, *pos) else {
            break;
        };
        let stripped = strip_line_ending(next);
        if stripped.is_empty() {
            let line = read_line_bytes(stream, pos).unwrap();
            out.extend_from_slice(line);
            break;
        }
        if stripped.starts_with(b"mark ") || stripped.starts_with(b"to ") {
            let line = read_line_bytes(stream, pos).unwrap();
            out.extend_from_slice(line);
        } else {
            break;
        }
    }
}

fn process_commit_block<'a>(
    stream: &'a [u8],
    pos: &mut usize,
    out: &mut Vec<u8>,
    cfg: &EffectiveConfig,
) -> Result<(bool, Option<u64>), String> {
    let mut pre_lines: Vec<&'a [u8]> = Vec::new();
    let mut author_line: Option<&'a [u8]> = None;
    let mut committer_line: Option<&'a [u8]> = None;
    let mut encoding_line: Option<&'a [u8]> = None;
    let mut mark_id: Option<u64> = None;
    let mut msg_data_header: Option<&'a [u8]> = None;
    let mut msg_bytes: &'a [u8] = &[];

    while *pos < stream.len() {
        let Some(line) = read_line_bytes(stream, pos) else {
            break;
        };
        let stripped = strip_line_ending(line);
        if stripped.is_empty() {
            break;
        }

        if let Some(mark_rest) = stripped.strip_prefix(b"mark :") {
            if let Ok(s) = std::str::from_utf8(mark_rest)
                && let Ok(id) = s.trim().parse::<u64>()
            {
                mark_id = Some(id);
            }
            pre_lines.push(line);
        } else if stripped.starts_with(b"original-oid ") {
            pre_lines.push(line);
        } else if stripped.starts_with(b"author ") {
            author_line = Some(line);
        } else if stripped.starts_with(b"committer ") {
            committer_line = Some(line);
        } else if stripped.starts_with(b"encoding ") {
            encoding_line = Some(line);
        } else if let Some(len) = parse_data_byte_len(stripped)? {
            msg_data_header = Some(line);
            msg_bytes = read_exact_bytes(stream, pos, len, "commit")?;
            break;
        } else {
            return Err(format!(
                "unexpected header line inside fast-export commit block: {}",
                String::from_utf8_lossy(stripped)
            ));
        }
    }

    let mut commit_modified = false;

    for pre in pre_lines {
        out.extend_from_slice(pre);
    }

    if let Some(a_line) = author_line {
        let (rewritten, changed) = maybe_rewrite_ident_line(a_line, b"author ", cfg)?;
        if changed {
            commit_modified = true;
        }
        out.extend_from_slice(&rewritten);
    }

    if let Some(c_line) = committer_line {
        let (rewritten, changed) = maybe_rewrite_ident_line(c_line, b"committer ", cfg)?;
        if changed {
            commit_modified = true;
        }
        out.extend_from_slice(&rewritten);
    }

    if let Some(enc_line) = encoding_line {
        out.extend_from_slice(enc_line);
    }

    if let Some(data_header) = msg_data_header {
        let mut wrote_rewritten_msg = false;
        if matches!(cfg.policy, PolicyMode::CleanDisclose | PolicyMode::Clean)
            && let Ok(msg_str) = std::str::from_utf8(msg_bytes)
        {
            let msg_res = process_commit_message(msg_str, cfg.policy, &cfg.rules);
            if let Some(new_msg) = msg_res.rewritten {
                let new_bytes = new_msg.as_bytes();
                out.extend_from_slice(format!("data {}\n", new_bytes.len()).as_bytes());
                out.extend_from_slice(new_bytes);
                commit_modified = true;
                wrote_rewritten_msg = true;
            }
        }
        if !wrote_rewritten_msg {
            out.extend_from_slice(data_header);
            out.extend_from_slice(msg_bytes);
        }
    }

    // Copy `from`, `merge`, and file/note operations until blank line or next top-level command.
    while *pos < stream.len() {
        let Some(next) = peek_line(stream, *pos) else {
            break;
        };
        let stripped = strip_line_ending(next);
        if stripped.is_empty() {
            let blank = read_line_bytes(stream, pos).unwrap();
            out.extend_from_slice(blank);
            break;
        }
        if is_commit_tail_command(stripped) {
            let cmd_line = read_line_bytes(stream, pos).unwrap();
            out.extend_from_slice(cmd_line);
            if is_inline_data_command(stripped) {
                let Some(data_line) = read_line_bytes(stream, pos) else {
                    return Err("truncated inline data command in commit block".to_string());
                };
                out.extend_from_slice(data_line);
                let data_stripped = strip_line_ending(data_line);
                let Some(len) = parse_data_byte_len(data_stripped)? else {
                    return Err(format!(
                        "expected `data <len>` after inline command, got: {}",
                        String::from_utf8_lossy(data_stripped)
                    ));
                };
                let payload = read_exact_bytes(stream, pos, len, "inline file/note")?;
                out.extend_from_slice(payload);
            }
        } else {
            break;
        }
    }

    Ok((commit_modified, mark_id))
}

fn maybe_rewrite_ident_line(
    line: &[u8],
    prefix: &[u8],
    cfg: &EffectiveConfig,
) -> Result<(Vec<u8>, bool), String> {
    let has_nl = line.ends_with(b"\n");
    let body = strip_line_ending(line);
    let Some(rest) = body.strip_prefix(prefix) else {
        return Ok((line.to_vec(), false));
    };

    let rest_owned = String::from_utf8_lossy(rest);
    let rest_str = rest_owned.as_ref();
    let Some(gt_idx) = rest_str.rfind('>') else {
        return Ok((line.to_vec(), false));
    };

    let ident = rest_str[..=gt_idx].trim();
    if cfg.rules.match_author(ident).is_none() {
        return Ok((line.to_vec(), false));
    }

    let Some(ref owner) = cfg.owner_identity else {
        return Err(
            "cannot replace AI Author/Committer identity (R2) without configured owner identity"
                .to_string(),
        );
    };

    let timestamp_and_tz = rest_str[gt_idx + 1..].trim_start();
    let prefix_str = std::str::from_utf8(prefix).map_err(|e| e.to_string())?;
    let mut rebuilt = if timestamp_and_tz.is_empty() {
        format!("{prefix_str}{}", owner.format_git_ident())
    } else {
        format!(
            "{prefix_str}{} {timestamp_and_tz}",
            owner.format_git_ident()
        )
    };
    if has_nl {
        rebuilt.push('\n');
    }
    Ok((rebuilt.into_bytes(), true))
}

fn is_commit_tail_command(stripped: &[u8]) -> bool {
    stripped.starts_with(b"from ")
        || stripped.starts_with(b"merge ")
        || stripped.starts_with(b"M ")
        || stripped.starts_with(b"D ")
        || stripped.starts_with(b"C ")
        || stripped.starts_with(b"R ")
        || stripped.starts_with(b"N ")
        || stripped.starts_with(b"ls ")
        || stripped == b"deleteall"
}

fn is_inline_data_command(stripped: &[u8]) -> bool {
    if stripped.starts_with(b"M ") {
        let mut parts = stripped.split(|&b| b == b' ').filter(|s| !s.is_empty());
        let _cmd = parts.next();
        let _mode = parts.next();
        let dataref = parts.next();
        return dataref == Some(b"inline");
    }
    if stripped.starts_with(b"N ") {
        let mut parts = stripped.split(|&b| b == b' ').filter(|s| !s.is_empty());
        let _cmd = parts.next();
        let dataref = parts.next();
        return dataref == Some(b"inline");
    }
    false
}

fn read_line_bytes<'a>(stream: &'a [u8], pos: &mut usize) -> Option<&'a [u8]> {
    if *pos >= stream.len() {
        return None;
    }
    let start = *pos;
    if let Some(rel_nl) = stream[start..].iter().position(|&b| b == b'\n') {
        *pos = start + rel_nl + 1;
    } else {
        *pos = stream.len();
    }
    Some(&stream[start..*pos])
}

fn peek_line(stream: &[u8], pos: usize) -> Option<&[u8]> {
    if pos >= stream.len() {
        return None;
    }
    if let Some(rel_nl) = stream[pos..].iter().position(|&b| b == b'\n') {
        Some(&stream[pos..pos + rel_nl + 1])
    } else {
        Some(&stream[pos..])
    }
}

fn strip_line_ending(line: &[u8]) -> &[u8] {
    let no_lf = line.strip_suffix(b"\n").unwrap_or(line);
    no_lf.strip_suffix(b"\r").unwrap_or(no_lf)
}

fn parse_data_byte_len(stripped_line: &[u8]) -> Result<Option<usize>, String> {
    let Some(rest) = stripped_line.strip_prefix(b"data ") else {
        return Ok(None);
    };
    if rest.starts_with(b"<<") {
        return Err("heredoc `data <<` blocks are unsupported in fast-export stream".to_string());
    }
    let len_str = std::str::from_utf8(rest)
        .map_err(|_| "non-UTF-8 byte length in fast-export `data` header".to_string())?;
    let len = len_str
        .trim()
        .parse::<usize>()
        .map_err(|e| format!("invalid fast-export `data` length '{len_str}': {e}"))?;
    Ok(Some(len))
}

fn read_exact_bytes<'a>(
    stream: &'a [u8],
    pos: &mut usize,
    len: usize,
    context: &str,
) -> Result<&'a [u8], String> {
    let end = pos
        .checked_add(len)
        .ok_or_else(|| format!("integer overflow reading {context} data block"))?;
    if end > stream.len() {
        return Err(format!(
            "truncated {context} data block: expected {len} bytes, only {} remaining",
            stream.len() - *pos
        ));
    }
    let slice = &stream[*pos..end];
    *pos = end;
    Ok(slice)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::OwnerIdentity;
    use crate::rules::RuleSet;
    use std::env;
    use std::process::Command;

    fn test_config(policy: PolicyMode) -> EffectiveConfig {
        EffectiveConfig {
            repo_root: None,
            policy,
            strict: false,
            audit_enabled: false,
            audit_log_path: None,
            rules: RuleSet::builtin(),
            owner_identity: Some(OwnerIdentity {
                name: "Ali Developer".to_string(),
                email: "12345+ali@users.noreply.github.com".to_string(),
                source: "test".to_string(),
            }),
            ci: crate::config::EffectiveCiConfig::default(),
            warnings: Vec::new(),
        }
    }

    fn init_temp_repo(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = env::temp_dir().join(format!(
            "owncommit-hist-{name}-{}-{nanos}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        assert!(
            Command::new("git")
                .args(["init", "-q", "-b", "main"])
                .current_dir(&dir)
                .status()
                .unwrap()
                .success()
        );
        assert!(
            Command::new("git")
                .args(["config", "user.name", "Ali Developer"])
                .current_dir(&dir)
                .status()
                .unwrap()
                .success()
        );
        assert!(
            Command::new("git")
                .args(["config", "user.email", "12345+ali@users.noreply.github.com"])
                .current_dir(&dir)
                .status()
                .unwrap()
                .success()
        );
        dir
    }

    fn run_git_ok(cwd: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .current_dir(cwd)
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    #[test]
    fn byte_safe_stream_rewriter_preserves_binary_blobs_merges_persian_and_timestamps() {
        let cfg = test_config(PolicyMode::CleanDisclose);

        // Binary blob intentionally containing `\nauthor ...` and `data 10\n` traps.
        let binary_blob: &[u8] =
            b"\x00\xff\xfe\nauthor Claude <noreply@anthropic.com>\ndata 10\nCo-authored-by: Claude <noreply@anthropic.com>\n\x01\x02";
        let commit1_msg = "feat(auth): افزودن ورود دومرحله‌ای\n\nGenerated with Claude Code\n\nCo-authored-by: Sara Human <sara@example.com>\nCo-authored-by: Claude <noreply@anthropic.com>\n";
        let commit2_msg = "merge branch feature";
        let tag_msg = "Release tag\n";

        let mut stream = Vec::new();
        stream.extend_from_slice(format!("blob\nmark :1\ndata {}\n", binary_blob.len()).as_bytes());
        stream.extend_from_slice(binary_blob);
        stream.extend_from_slice(b"\nreset refs/tags/v0.1\ncommit refs/tags/v0.1\nmark :2\n");
        stream.extend_from_slice(
            b"author Ali Developer (aider) <ali@example.com> 1796645074 +0330\n",
        );
        stream.extend_from_slice(b"committer Claude <noreply@anthropic.com> 1796645099 -0700\n");
        stream.extend_from_slice(format!("data {}\n", commit1_msg.len()).as_bytes());
        stream.extend_from_slice(commit1_msg.as_bytes());
        stream.extend_from_slice(b"M 100644 :1 bin.dat\n\n");

        // Second commit without trailing newline in message + merge parent
        stream.extend_from_slice(b"commit refs/heads/main\nmark :3\n");
        stream.extend_from_slice(
            b"author Ali Developer <12345+ali@users.noreply.github.com> 1796646000 +0000\n",
        );
        stream.extend_from_slice(
            b"committer Ali Developer <12345+ali@users.noreply.github.com> 1796646000 +0000\n",
        );
        stream.extend_from_slice(format!("data {}", commit2_msg.len()).as_bytes());
        stream.push(b'\n');
        stream.extend_from_slice(commit2_msg.as_bytes());
        stream.extend_from_slice(b"from :2\nmerge :2\n\n");

        stream.extend_from_slice(b"tag v0.1-ann\nfrom :2\ntagger Ali Developer <12345+ali@users.noreply.github.com> 1796645074 +0330\n");
        stream.extend_from_slice(format!("data {}\n", tag_msg.len()).as_bytes());
        stream.extend_from_slice(tag_msg.as_bytes());
        stream.push(b'\n');

        let res = rewrite_fast_export_stream(&stream, &cfg).unwrap();
        assert_eq!(res.commits_seen, 2);
        assert_eq!(res.commits_modified, 1);
        assert!(res.commit_marks.contains(&2));
        assert!(res.commit_marks.contains(&3));
        assert!(!res.commit_marks.contains(&1));

        // Verify binary blob bytes are untouched byte-for-byte.
        let mut expected_blob_hdr =
            format!("blob\nmark :1\ndata {}\n", binary_blob.len()).into_bytes();
        expected_blob_hdr.extend_from_slice(binary_blob);
        assert!(
            res.rewritten_stream
                .windows(expected_blob_hdr.len())
                .any(|w| w == expected_blob_hdr.as_slice()),
            "binary blob must remain byte-for-byte identical"
        );

        let text = String::from_utf8_lossy(&res.rewritten_stream);
        // R2 author & committer replaced while preserving exact timestamps & timezones!
        assert!(text.contains(
            "author Ali Developer <12345+ali@users.noreply.github.com> 1796645074 +0330\n"
        ));
        assert!(text.contains(
            "committer Ali Developer <12345+ali@users.noreply.github.com> 1796645099 -0700\n"
        ));
        assert!(!text.contains("(aider)"));

        // Persian body, human co-author, and Assisted-by trailer preserved; AI trailer removed.
        assert!(text.contains("feat(auth): افزودن ورود دومرحله‌ای"));
        assert!(text.contains("Co-authored-by: Sara Human <sara@example.com>"));
        assert!(text.contains("Assisted-by: Claude Code"));
        // Note: the binary blob contains `noreply@anthropic.com`, so verify commit 1's rewritten message directly:
        let expected_c1_msg = "feat(auth): افزودن ورود دومرحله‌ای\n\nCo-authored-by: Sara Human <sara@example.com>\nAssisted-by: Claude Code\n";
        assert!(text.contains(&format!(
            "data {}\n{expected_c1_msg}",
            expected_c1_msg.len()
        )));
        assert!(text.contains("from :2\nmerge :2\n"));
        assert!(text.contains("tag v0.1-ann\nfrom :2\n"));
    }

    #[test]
    fn integration_500_commit_repo_rewrite_preserves_content_branches_tags_and_rollback() {
        let dir = init_temp_repo("500commits");
        let cfg = test_config(PolicyMode::CleanDisclose);

        // Build 496 commits on main + feature branches via git fast-import for fast setup,
        // including binary blobs with decoy strings, Persian messages, and AI footprints.
        let binary_payload: &[u8] =
            b"\x00\x01\x02\nauthor Claude <noreply@anthropic.com>\nCo-authored-by: Claude <noreply@anthropic.com>\n\xff\xfe";
        let mut seed_stream = Vec::new();
        seed_stream.extend_from_slice(
            format!("blob\nmark :1\ndata {}\n", binary_payload.len()).as_bytes(),
        );
        seed_stream.extend_from_slice(binary_payload);
        seed_stream.push(b'\n');

        let mut prev_mark = 0usize;
        let mut next_mark = 2usize;
        let mut main_tip_mark = 0usize;
        let mut branch_point_mark = 0usize;

        for i in 1..=490usize {
            let file_content = format!("line {i}\n");
            let blob_mark = next_mark;
            next_mark += 1;
            seed_stream.extend_from_slice(
                format!(
                    "blob\nmark :{blob_mark}\ndata {}\n{file_content}\n",
                    file_content.len()
                )
                .as_bytes(),
            );

            let commit_mark = next_mark;
            next_mark += 1;
            let (author, msg) = match i {
                50 | 250 | 450 => (
                    "Ali Developer (aider) <ali@example.com> 1796600000 +0330",
                    format!(
                        "feat(core): کامیت فارسی شماره {i}\n\nGenerated with Claude Code\n\nCo-authored-by: Sara Human <sara@example.com>\nCo-authored-by: Claude <noreply@anthropic.com>\n"
                    ),
                ),
                150 | 350 => (
                    "Ali Developer <12345+ali@users.noreply.github.com> 1796600100 +0000",
                    format!(
                        "fix(mod): issue {i}\n\nCo-authored-by: Cursor <cursoragent@cursor.com>\n"
                    ),
                ),
                _ => (
                    "Ali Developer <12345+ali@users.noreply.github.com> 1796600200 +0000",
                    format!("chore: commit {i}\n"),
                ),
            };

            seed_stream.extend_from_slice(b"commit refs/heads/main\n");
            seed_stream.extend_from_slice(format!("mark :{commit_mark}\n").as_bytes());
            seed_stream.extend_from_slice(format!("author {author}\n").as_bytes());
            seed_stream.extend_from_slice(format!("committer {author}\n").as_bytes());
            seed_stream.extend_from_slice(format!("data {}\n{msg}", msg.len()).as_bytes());
            if prev_mark != 0 {
                seed_stream.extend_from_slice(format!("from :{prev_mark}\n").as_bytes());
            } else {
                seed_stream.extend_from_slice(b"M 100644 :1 binary_fixture.bin\n");
            }
            seed_stream
                .extend_from_slice(format!("M 100644 :{blob_mark} tracked.txt\n\n").as_bytes());

            prev_mark = commit_mark;
            main_tip_mark = commit_mark;
            if i == 400 {
                branch_point_mark = commit_mark;
            }
        }

        // Create side branch `feature-x` with 6 commits (some with AI) from commit 400.
        let mut feat_prev = branch_point_mark;
        for j in 1..=6usize {
            let content = format!("feature {j}\n");
            let bm = next_mark;
            next_mark += 1;
            seed_stream.extend_from_slice(
                format!("blob\nmark :{bm}\ndata {}\n{content}\n", content.len()).as_bytes(),
            );
            let cm = next_mark;
            next_mark += 1;
            let msg = if j == 3 {
                "feat(side): side ai\n\nCo-authored-by: Claude <noreply@anthropic.com>\n"
                    .to_string()
            } else {
                format!("feat(side): step {j}\n")
            };
            seed_stream.extend_from_slice(
                format!(
                    "commit refs/heads/feature-x\nmark :{cm}\n\
                     author Ali Developer <12345+ali@users.noreply.github.com> 1796600300 +0330\n\
                     committer Ali Developer <12345+ali@users.noreply.github.com> 1796600300 +0330\n\
                     data {}\n{msg}from :{feat_prev}\nM 100644 :{bm} feature.txt\n\n",
                    msg.len()
                )
                .as_bytes(),
            );
            feat_prev = cm;
        }

        let _ = main_tip_mark;
        let dummy_marks = dir.join(".git/seed.marks");
        git::fast_import(&dir, &seed_stream, &dummy_marks).unwrap();
        let _ = fs::remove_file(&dummy_marks);
        git::reset_hard_head(&dir).unwrap();

        // Add lightweight and annotated tags + real `--no-ff` merge commits to reach 500 commits total.
        run_git_ok(&dir, &["tag", "v-light-base", "main~100"]);
        run_git_ok(
            &dir,
            &["tag", "-a", "v-ann-base", "-m", "annotated base", "main~50"],
        );

        for k in 1..=3usize {
            let p = dir.join(format!("extra_{k}.txt"));
            fs::write(&p, format!("extra {k}\n")).unwrap();
            run_git_ok(&dir, &["add", &format!("extra_{k}.txt")]);
            run_git_ok(
                &dir,
                &[
                    "commit",
                    "-q",
                    "-m",
                    &format!("feat: extra {k}\n\nCo-authored-by: Claude <noreply@anthropic.com>"),
                ],
            );
        }
        run_git_ok(
            &dir,
            &[
                "merge",
                "--no-ff",
                "-q",
                "feature-x",
                "-m",
                "Merge feature-x\n\nCo-authored-by: Claude <noreply@anthropic.com>",
            ],
        );
        run_git_ok(&dir, &["tag", "v-light-tip"]);
        run_git_ok(&dir, &["tag", "-a", "v-ann-tip", "-m", "annotated tip"]);

        let total_rev_count: usize =
            run_git_ok(&dir, &["rev-list", "--count", "--branches", "--tags"])
                .parse()
                .unwrap();
        assert_eq!(total_rev_count, 500, "expected exactly 500 commits");

        // Snapshot pre-rewrite ref SHAs and tree SHAs to verify zero loss.
        let pre_refs = git::list_refs(&dir).unwrap();
        let pre_trees: BTreeMap<String, String> = pre_refs
            .iter()
            .map(|(r, _)| {
                (
                    r.clone(),
                    run_git_ok(&dir, &["rev-parse", &format!("{r}^{{tree}}")]),
                )
            })
            .collect();
        let pre_bin_bytes = fs::read(dir.join("binary_fixture.bin")).unwrap();
        assert_eq!(pre_bin_bytes, binary_payload);

        // Preview all
        let prev = preview_history(&dir, &cfg, &HistoryScope::All).unwrap();
        assert_eq!(prev.report.total_commits_scanned, 500);
        assert_eq!(prev.report.affected_commits_count, 10);

        // Apply rewrite
        let apply = apply_history(
            &dir,
            &cfg,
            &HistoryApplyOptions {
                scope: HistoryScope::All,
                confirmed: true,
            },
        )
        .unwrap();
        assert_eq!(apply.report.total_commits_scanned, 500);
        assert_eq!(apply.report.rewritten_commits_count, 10);
        assert!(apply.report.backup_id.is_some());
        assert!(!apply.report.sha_mappings.is_empty());

        // Verify all branches & tags exist and have IDENTICAL tree SHAs (zero content loss!).
        let post_refs = git::list_refs(&dir).unwrap();
        assert_eq!(post_refs.len(), pre_refs.len());
        for (ref_name, pre_tree) in &pre_trees {
            let post_tree = run_git_ok(&dir, &["rev-parse", &format!("{ref_name}^{{tree}}")]);
            assert_eq!(
                &post_tree, pre_tree,
                "tree contents changed for ref {ref_name}"
            );
        }
        assert_eq!(
            fs::read(dir.join("binary_fixture.bin")).unwrap(),
            binary_payload
        );
        assert!(git::is_working_tree_clean(&dir).unwrap());

        // Verify timestamps preserved on rewritten R2 commit (commit #50).
        let commit_50_line = run_git_ok(
            &dir,
            &[
                "log",
                "--grep=کامیت فارسی شماره 50",
                "--format=%an <%ae> %at %ad",
                "--date=raw",
            ],
        );
        assert!(
            commit_50_line
                .contains("Ali Developer <12345+ali@users.noreply.github.com> 1796600000"),
            "timestamp or author mismatch: {commit_50_line}"
        );
        assert!(
            commit_50_line.contains("+0330"),
            "timezone lost: {commit_50_line}"
        );

        // Verify idempotency: second preview finds 0 affected commits!
        let prev_after = preview_history(&dir, &cfg, &HistoryScope::All).unwrap();
        assert_eq!(prev_after.report.affected_commits_count, 0);

        // Second apply is a no-op!
        let apply_again = apply_history(
            &dir,
            &cfg,
            &HistoryApplyOptions {
                scope: HistoryScope::All,
                confirmed: true,
            },
        )
        .unwrap();
        assert_eq!(apply_again.report.rewritten_commits_count, 0);
        assert!(apply_again.report.backup_id.is_none());

        // Create a post-rewrite branch and prune all unreachable pre-rewrite objects (`git gc --prune=now`)
        // to prove rollback genuinely restores original SHAs from the `.bundle` archive.
        run_git_ok(&dir, &["branch", "post-rewrite-only"]);
        run_git_ok(&dir, &["reflog", "expire", "--expire=now", "--all"]);
        run_git_ok(&dir, &["gc", "--prune=now", "-q"]);
        let backup_id = apply.report.backup_id.unwrap();
        let rb = rollback_backup(&dir, &backup_id).unwrap();
        assert_eq!(
            rb.deleted_refs,
            vec!["refs/heads/post-rewrite-only".to_string()]
        );
        assert_eq!(git::list_refs(&dir).unwrap(), pre_refs);
        assert!(git::is_working_tree_clean(&dir).unwrap());

        // Verify backup manifest recorded sha_mappings
        let backups = list_backups(&dir).unwrap();
        assert_eq!(backups.len(), 1);
        assert_eq!(backups[0].backup_id, backup_id);
        assert!(!backups[0].sha_mappings.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn signed_commit_emits_fr14_warning_and_re_sign_hint() {
        let dir = init_temp_repo("signed");
        let key_path = dir.join("../owncommit-test-ed25519");
        let _ = fs::remove_file(&key_path);
        let _ = fs::remove_file(format!("{}.pub", key_path.display()));
        assert!(
            Command::new("ssh-keygen")
                .args(["-q", "-t", "ed25519", "-N", "", "-f"])
                .arg(&key_path)
                .status()
                .unwrap()
                .success()
        );
        let pub_key_path = PathBuf::from(format!("{}.pub", key_path.display()));
        run_git_ok(&dir, &["config", "gpg.format", "ssh"]);
        run_git_ok(
            &dir,
            &["config", "user.signingkey", &pub_key_path.to_string_lossy()],
        );

        fs::write(dir.join("s.txt"), "signed\n").unwrap();
        run_git_ok(&dir, &["add", "s.txt"]);
        run_git_ok(
            &dir,
            &[
                "commit",
                "-S",
                "-q",
                "-m",
                "feat: signed\n\nCo-authored-by: Claude <noreply@anthropic.com>",
            ],
        );

        let cfg = test_config(PolicyMode::CleanDisclose);
        // Even WITHOUT gpg.ssh.allowedSignersFile configured, raw header inspection detects signed commit!
        let prev = preview_history(&dir, &cfg, &HistoryScope::Default).unwrap();
        assert_eq!(prev.report.affected_commits_count, 1);
        assert_eq!(prev.report.signed_commits_affected, 1);
        assert!(prev.report.commits[0].is_signed);
        assert!(prev.warnings.iter().any(|w| {
            w.contains("1 signed commit(s) will lose their cryptographic signature and require re-signing.")
        }));

        let applied = apply_history(
            &dir,
            &cfg,
            &HistoryApplyOptions {
                scope: HistoryScope::Default,
                confirmed: true,
            },
        )
        .unwrap();
        assert_eq!(applied.report.signed_commits_affected, 1);
        let hint = applied.report.re_sign_hint.as_deref().unwrap();
        assert!(hint.contains("FR-14"));
        assert!(hint.contains("SSH"));

        let backups = list_backups(&dir).unwrap();
        assert_eq!(backups[0].re_sign_hint.as_deref(), Some(hint));

        let _ = fs::remove_file(&key_path);
        let _ = fs::remove_file(&pub_key_path);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_unconfirmed_and_dirty_working_tree() {
        let dir = init_temp_repo("guards");
        fs::write(dir.join("a.txt"), "1\n").unwrap();
        run_git_ok(&dir, &["add", "a.txt"]);
        run_git_ok(
            &dir,
            &[
                "commit",
                "-q",
                "-m",
                "feat: ai\n\nCo-authored-by: Claude <noreply@anthropic.com>",
            ],
        );

        let cfg = test_config(PolicyMode::CleanDisclose);

        // 1. Unconfirmed rejected without creating backup
        let err_unconfirmed = apply_history(
            &dir,
            &cfg,
            &HistoryApplyOptions {
                scope: HistoryScope::Default,
                confirmed: false,
            },
        )
        .unwrap_err();
        assert!(err_unconfirmed.contains("confirmation"));
        assert!(list_backups(&dir).unwrap().is_empty());

        // 2. Dirty working tree rejected without creating backup
        fs::write(dir.join("a.txt"), "modified\n").unwrap();
        let err_dirty = apply_history(
            &dir,
            &cfg,
            &HistoryApplyOptions {
                scope: HistoryScope::Default,
                confirmed: true,
            },
        )
        .unwrap_err();
        assert!(err_dirty.contains("not clean"));
        assert!(list_backups(&dir).unwrap().is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn range_scoping_keeps_excluded_ancestor_shas_unchanged() {
        let dir = init_temp_repo("range");
        fs::write(dir.join("base.txt"), "base\n").unwrap();
        run_git_ok(&dir, &["add", "base.txt"]);
        run_git_ok(
            &dir,
            &[
                "commit",
                "-q",
                "-m",
                "base ai\n\nCo-authored-by: Claude <noreply@anthropic.com>",
            ],
        );
        run_git_ok(&dir, &["branch", "base-tip"]);
        let base_sha = run_git_ok(&dir, &["rev-parse", "base-tip"]);

        fs::write(dir.join("top.txt"), "top\n").unwrap();
        run_git_ok(&dir, &["add", "top.txt"]);
        run_git_ok(
            &dir,
            &[
                "commit",
                "-q",
                "-m",
                "top ai\n\nCo-authored-by: Cursor <cursoragent@cursor.com>",
            ],
        );
        let old_head_sha = run_git_ok(&dir, &["rev-parse", "HEAD"]);

        let cfg = test_config(PolicyMode::CleanDisclose);
        let res = apply_history(
            &dir,
            &cfg,
            &HistoryApplyOptions {
                scope: HistoryScope::Range("base-tip..HEAD".to_string()),
                confirmed: true,
            },
        )
        .unwrap();

        assert_eq!(res.report.rewritten_commits_count, 1);
        assert_eq!(run_git_ok(&dir, &["rev-parse", "base-tip"]), base_sha);
        assert_eq!(run_git_ok(&dir, &["rev-parse", "HEAD^"]), base_sha);
        assert_ne!(run_git_ok(&dir, &["rev-parse", "HEAD"]), old_head_sha);

        // Base commit still has its original message untouched; HEAD was rewritten.
        let base_msg = run_git_ok(&dir, &["log", "-1", "--format=%B", "base-tip"]);
        assert!(base_msg.contains("noreply@anthropic.com"));
        let head_msg = run_git_ok(&dir, &["log", "-1", "--format=%B", "HEAD"]);
        assert!(head_msg.contains("Assisted-by: Cursor"));
        assert!(!head_msg.contains("cursoragent@cursor.com"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn published_commit_warning_checks_remote_tracking_reachability() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = env::temp_dir().join(format!("owncommit-pub-{}-{nanos}", std::process::id()));
        let bare = root.join("remote.git");
        let local = root.join("local");
        fs::create_dir_all(&bare).unwrap();
        assert!(
            Command::new("git")
                .args(["init", "--bare", "-q"])
                .current_dir(&bare)
                .status()
                .unwrap()
                .success()
        );
        assert!(
            Command::new("git")
                .arg("clone")
                .arg("-q")
                .arg(&bare)
                .arg(&local)
                .status()
                .unwrap()
                .success()
        );
        run_git_ok(&local, &["config", "user.name", "Ali Developer"]);
        run_git_ok(
            &local,
            &["config", "user.email", "12345+ali@users.noreply.github.com"],
        );

        fs::write(local.join("pub.txt"), "1\n").unwrap();
        run_git_ok(&local, &["add", "pub.txt"]);
        run_git_ok(
            &local,
            &[
                "commit",
                "-q",
                "-m",
                "published ai\n\nCo-authored-by: Claude <noreply@anthropic.com>",
            ],
        );
        run_git_ok(&local, &["push", "-q", "-u", "origin", "HEAD:main"]);

        fs::write(local.join("unpub.txt"), "2\n").unwrap();
        run_git_ok(&local, &["add", "unpub.txt"]);
        run_git_ok(
            &local,
            &[
                "commit",
                "-q",
                "-m",
                "unpushed ai\n\nCo-authored-by: Cursor <cursoragent@cursor.com>",
            ],
        );

        let cfg = test_config(PolicyMode::CleanDisclose);

        // Default (`@{u}..HEAD`) only targets the unpushed commit -> NO force-with-lease warning!
        let prev_default = preview_history(&local, &cfg, &HistoryScope::Default).unwrap();
        assert_eq!(prev_default.report.range, "@{u}..HEAD");
        assert_eq!(prev_default.report.affected_commits_count, 1);
        assert!(
            !prev_default
                .warnings
                .iter()
                .any(|w| w.contains("--force-with-lease"))
        );

        // All reaches the published AI commit -> MUST emit force-with-lease & coordination warning!
        let prev_all = preview_history(&local, &cfg, &HistoryScope::All).unwrap();
        assert_eq!(prev_all.report.affected_commits_count, 2);
        assert!(prev_all.warnings.iter().any(|w| {
            w.contains("git push --force-with-lease") && w.contains("team coordination")
        }));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn preview_json_matches_contract_v1_section5_and_clean_branch_policies() {
        let dir = init_temp_repo("contract-clean");
        fs::write(dir.join("base.txt"), "base\n").unwrap();
        run_git_ok(&dir, &["add", "base.txt"]);
        run_git_ok(&dir, &["commit", "-q", "-m", "chore: clean base"]);

        run_git_ok(&dir, &["checkout", "-q", "-b", "feat-branch"]);
        fs::write(dir.join("feat.txt"), "feat\n").unwrap();
        run_git_ok(&dir, &["add", "feat.txt"]);
        run_git_ok(
            &dir,
            &[
                "commit",
                "-q",
                "--author",
                "Claude <noreply@anthropic.com>",
                "-m",
                "feat: ai commit\n\nCo-authored-by: Claude <noreply@anthropic.com>",
            ],
        );

        let cfg_disclose = test_config(PolicyMode::CleanDisclose);
        let prev = preview_history(
            &dir,
            &cfg_disclose,
            &HistoryScope::Branch("feat-branch".to_string()),
        )
        .unwrap();
        assert_eq!(prev.report.range, "feat-branch");
        assert_eq!(prev.report.total_commits_scanned, 2);
        assert_eq!(prev.report.affected_commits_count, 1);
        assert_eq!(prev.report.signed_commits_affected, 0);

        let item = &prev.report.commits[0];
        assert_eq!(item.old_author, "Claude <noreply@anthropic.com>");
        assert_eq!(
            item.new_author.as_deref(),
            Some("Ali Developer <12345+ali@users.noreply.github.com>")
        );
        assert_eq!(
            item.removed_trailers,
            vec!["Co-authored-by: Claude <noreply@anthropic.com>".to_string()]
        );
        assert_eq!(
            item.added_trailers,
            vec!["Assisted-by: Claude Code".to_string()]
        );

        let envelope = crate::model::JsonEnvelope::new(
            "history.preview",
            true,
            &prev.report,
            prev.warnings.clone(),
            vec![],
        );
        let json_val: serde_json::Value = serde_json::to_value(&envelope).unwrap();
        assert_eq!(json_val["schema_version"], "1.0");
        assert_eq!(json_val["command"], "history.preview");
        assert_eq!(json_val["ok"], true);
        assert_eq!(json_val["data"]["range"], "feat-branch");
        assert_eq!(json_val["data"]["total_commits_scanned"], 2);
        assert_eq!(json_val["data"]["affected_commits_count"], 1);
        assert_eq!(json_val["data"]["signed_commits_affected"], 0);
        assert!(json_val["data"].get("warnings").is_none());

        // Non-rewriting policy (`warn`) must reject `apply_history` when affected commits exist.
        let cfg_warn = test_config(PolicyMode::Warn);
        let warn_err = apply_history(
            &dir,
            &cfg_warn,
            &HistoryApplyOptions {
                scope: HistoryScope::Branch("feat-branch".to_string()),
                confirmed: true,
            },
        )
        .unwrap_err();
        assert!(warn_err.contains("clean-disclose"));

        // `PolicyMode::Clean` removes AI author & trailer without adding `Assisted-by:`.
        let cfg_clean = test_config(PolicyMode::Clean);
        let applied = apply_history(
            &dir,
            &cfg_clean,
            &HistoryApplyOptions {
                scope: HistoryScope::Branch("feat-branch".to_string()),
                confirmed: true,
            },
        )
        .unwrap();
        assert_eq!(applied.report.rewritten_commits_count, 1);
        let new_msg = run_git_ok(&dir, &["log", "-1", "--format=%B", "feat-branch"]);
        assert!(!new_msg.contains("Assisted-by:"));
        assert!(!new_msg.contains("noreply@anthropic.com"));
        assert_eq!(
            run_git_ok(&dir, &["log", "-1", "--format=%an <%ae>", "feat-branch"]),
            "Ali Developer <12345+ali@users.noreply.github.com>"
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn allows_untracked_audit_logs_on_apply_and_rollback_while_blocking_other_dirty_files() {
        let dir = init_temp_repo("audit-clean");
        fs::write(dir.join("base.txt"), "base\n").unwrap();
        run_git_ok(&dir, &["add", "base.txt"]);
        run_git_ok(
            &dir,
            &[
                "commit",
                "-q",
                "-m",
                "feat: ai\n\nCo-authored-by: Claude <noreply@anthropic.com>",
            ],
        );
        let orig_sha = run_git_ok(&dir, &["rev-parse", "HEAD"]);

        // Simulate untracked `.owncommit-audit.log` created by hooks and a custom `.owncommit/audit.log`.
        fs::write(
            dir.join(".owncommit-audit.log"),
            "{\"stage\":\"commit-msg\"}\n",
        )
        .unwrap();
        fs::create_dir_all(dir.join(".owncommit")).unwrap();
        fs::write(
            dir.join(".owncommit/audit.log"),
            "{\"stage\":\"pre-push\"}\n",
        )
        .unwrap();
        fs::write(
            dir.join(".owncommit.toml"),
            "audit_log_path = \".owncommit/audit.log\"\n",
        )
        .unwrap();
        run_git_ok(&dir, &["add", ".owncommit.toml"]);
        run_git_ok(&dir, &["commit", "-q", "-m", "chore: track config"]);

        // Without custom config (only default `.owncommit-audit.log` ignored), `.owncommit/audit.log`
        // would still count as dirty unless configured.
        let mut cfg = test_config(PolicyMode::CleanDisclose);
        cfg.audit_log_path = Some(dir.join(".owncommit/audit.log"));

        // 1. Apply succeeds despite untracked `.owncommit-audit.log` and `.owncommit/audit.log`!
        let applied = apply_history(
            &dir,
            &cfg,
            &HistoryApplyOptions {
                scope: HistoryScope::Default,
                confirmed: true,
            },
        )
        .unwrap();
        assert_eq!(applied.report.rewritten_commits_count, 1);
        let backup_id = applied.report.backup_id.unwrap();

        // 2. Any unrelated untracked file inside `.owncommit/` or repo root MUST still fail clean check!
        fs::write(dir.join(".owncommit/other.txt"), "stray\n").unwrap();
        let err_other = rollback_backup(&dir, &backup_id).unwrap_err();
        assert!(err_other.contains("not clean"));
        fs::remove_file(dir.join(".owncommit/other.txt")).unwrap();

        // 3. Rollback succeeds with untracked `.owncommit-audit.log` and `.owncommit/audit.log` present
        //    (even though `.owncommit.toml` was committed after `orig_sha`, wait — `.owncommit.toml` was in backup!).
        rollback_backup(&dir, &backup_id).unwrap();
        assert_eq!(run_git_ok(&dir, &["rev-parse", "HEAD~1"]), orig_sha);

        // 4. Tracked modifications to `.owncommit-audit.log` MUST be rejected as dirty!
        run_git_ok(&dir, &["add", ".owncommit-audit.log"]);
        run_git_ok(&dir, &["commit", "-q", "-m", "chore: track audit log"]);
        fs::write(
            dir.join(".owncommit-audit.log"),
            "{\"stage\":\"modified\"}\n",
        )
        .unwrap();
        let err_tracked = apply_history(
            &dir,
            &cfg,
            &HistoryApplyOptions {
                scope: HistoryScope::Default,
                confirmed: true,
            },
        )
        .unwrap_err();
        assert!(err_tracked.contains("not clean"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn signed_descendant_triggers_fr14_while_clean_signed_ancestor_stays_intact() {
        let dir = init_temp_repo("signed-desc");
        let key_path = dir.join("../owncommit-test-desc-ed25519");
        let _ = fs::remove_file(&key_path);
        let _ = fs::remove_file(format!("{}.pub", key_path.display()));
        assert!(
            Command::new("ssh-keygen")
                .args(["-q", "-t", "ed25519", "-N", "", "-f"])
                .arg(&key_path)
                .status()
                .unwrap()
                .success()
        );
        let pub_key_path = PathBuf::from(format!("{}.pub", key_path.display()));
        let pub_key = fs::read_to_string(&pub_key_path).unwrap();
        let allowed_signers = dir.join("../owncommit-test-desc-allowed");
        fs::write(
            &allowed_signers,
            format!("12345+ali@users.noreply.github.com {pub_key}"),
        )
        .unwrap();

        run_git_ok(&dir, &["config", "gpg.format", "ssh"]);
        run_git_ok(
            &dir,
            &["config", "user.signingkey", &pub_key_path.to_string_lossy()],
        );
        run_git_ok(
            &dir,
            &[
                "config",
                "gpg.ssh.allowedSignersFile",
                &allowed_signers.to_string_lossy(),
            ],
        );

        // C1: clean, SSH-signed ancestor
        fs::write(dir.join("c1.txt"), "1\n").unwrap();
        run_git_ok(&dir, &["add", "c1.txt"]);
        run_git_ok(
            &dir,
            &["commit", "-S", "-q", "-m", "chore: clean signed root"],
        );
        let c1_sha = run_git_ok(&dir, &["rev-parse", "HEAD"]);

        // C2: unsigned AI commit
        fs::write(dir.join("c2.txt"), "2\n").unwrap();
        run_git_ok(&dir, &["add", "c2.txt"]);
        run_git_ok(
            &dir,
            &[
                "commit",
                "-q",
                "-m",
                "feat: ai\n\nCo-authored-by: Claude <noreply@anthropic.com>",
            ],
        );

        // C3: clean, SSH-signed descendant of C2
        fs::write(dir.join("c3.txt"), "3\n").unwrap();
        run_git_ok(&dir, &["add", "c3.txt"]);
        run_git_ok(
            &dir,
            &["commit", "-S", "-q", "-m", "chore: clean signed child"],
        );

        let cfg = test_config(PolicyMode::CleanDisclose);

        // Preview must report C3 (clean signed descendant) in `signed_commits_affected` + FR-14 warning,
        // while C1 (clean signed ancestor) is excluded from rewriting and keeps its signature!
        let prev = preview_history(&dir, &cfg, &HistoryScope::Default).unwrap();
        assert_eq!(prev.report.total_commits_scanned, 3);
        assert_eq!(prev.report.affected_commits_count, 1);
        assert_eq!(prev.report.signed_commits_affected, 1);
        assert!(prev.warnings.iter().any(|w| {
            w.contains("1 signed commit(s) will lose their cryptographic signature and require re-signing.")
        }));

        let applied = apply_history(
            &dir,
            &cfg,
            &HistoryApplyOptions {
                scope: HistoryScope::Default,
                confirmed: true,
            },
        )
        .unwrap();
        assert_eq!(applied.report.rewritten_commits_count, 1);
        assert_eq!(applied.report.signed_commits_affected, 1);
        assert!(applied.report.re_sign_hint.is_some());

        // C1 kept its exact original SHA AND its valid SSH signature!
        assert_eq!(run_git_ok(&dir, &["rev-parse", "HEAD~2"]), c1_sha);
        run_git_ok(&dir, &["verify-commit", &c1_sha]);

        let _ = fs::remove_file(&key_path);
        let _ = fs::remove_file(&pub_key_path);
        let _ = fs::remove_file(&allowed_signers);
        let _ = fs::remove_dir_all(&dir);
    }
}
