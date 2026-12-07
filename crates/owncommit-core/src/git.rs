use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::audit::DEFAULT_AUDIT_LOG_FILENAME;

/// Scope for querying or updating `git config`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigScope {
    Local,
    Global,
    Effective,
}

/// Metadata for a commit read from local Git history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitCommitMeta {
    pub sha: String,
    pub author: String,
    pub committer: String,
    pub message: String,
}

/// Detailed metadata for a commit read from local Git history, including parents and signing state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitCommitDetails {
    pub sha: String,
    pub parents: Vec<String>,
    pub author: String,
    pub committer: String,
    pub is_signed: bool,
    pub message: String,
}

/// Returns the installed `git --version` string (e.g., `"2.53.0"`).
pub fn git_version() -> Option<String> {
    let out = Command::new("git").arg("--version").output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let trimmed = text.trim();
    Some(
        trimmed
            .strip_prefix("git version ")
            .unwrap_or(trimmed)
            .to_string(),
    )
}

/// Resolves the top-level working tree directory for `cwd`, if inside a Git repository.
pub fn repo_root(cwd: &Path) -> Option<PathBuf> {
    if std::env::var_os("GIT_DIR").is_none()
        && std::env::var_os("GIT_WORK_TREE").is_none()
        && cwd.join(".git").join("HEAD").is_file()
        && let Ok(canon) = std::fs::canonicalize(cwd)
    {
        return Some(canon);
    }
    let text = run_git(cwd, &["rev-parse", "--show-toplevel"])?;
    Some(PathBuf::from(text))
}

/// Resolves the `.git` directory path (handles worktrees and submodules accurately).
pub fn git_dir(cwd: &Path) -> Option<PathBuf> {
    let raw = run_git(cwd, &["rev-parse", "--git-dir"])?;
    let p = PathBuf::from(&raw);
    if p.is_absolute() {
        Some(p)
    } else {
        Some(cwd.join(p))
    }
}

/// Reads a Git configuration value under the specified scope.
pub fn get_config(cwd: &Path, scope: ConfigScope, key: &str) -> Option<String> {
    let args: Vec<&str> = match scope {
        ConfigScope::Local => vec!["config", "--local", "--get", key],
        ConfigScope::Global => vec!["config", "--global", "--get", key],
        ConfigScope::Effective => vec!["config", "--get", key],
    };
    run_git(cwd, &args)
}

/// Sets a Git configuration value under the specified scope.
pub fn set_config(cwd: &Path, scope: ConfigScope, key: &str, value: &str) -> Result<(), String> {
    let flag = match scope {
        ConfigScope::Local => "--local",
        ConfigScope::Global => "--global",
        ConfigScope::Effective => {
            return Err("cannot write effective config scope directly".to_string());
        }
    };
    let out = Command::new("git")
        .current_dir(cwd)
        .args(["config", flag, key, value])
        .output()
        .map_err(|e| format!("failed to execute git config: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/// Unsets a Git configuration key if present.
pub fn unset_config(cwd: &Path, scope: ConfigScope, key: &str) -> Result<(), String> {
    let flag = match scope {
        ConfigScope::Local => "--local",
        ConfigScope::Global => "--global",
        ConfigScope::Effective => return Ok(()),
    };
    let out = Command::new("git")
        .current_dir(cwd)
        .args(["config", flag, "--unset-all", key])
        .output()
        .map_err(|e| format!("failed to execute git config --unset-all: {e}"))?;
    // Exit code 5 means key wasn't set, which is harmless.
    if out.status.success() || out.status.code() == Some(5) {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

/// Returns the remote URL for `origin` (or the first configured remote).
pub fn primary_remote_url(cwd: &Path) -> Option<String> {
    if let Some(origin) = get_config(cwd, ConfigScope::Effective, "remote.origin.url") {
        return Some(origin);
    }
    let remotes = run_git(cwd, &["remote"])?;
    let first = remotes.lines().next()?.trim();
    if first.is_empty() {
        None
    } else {
        get_config(cwd, ConfigScope::Effective, &format!("remote.{first}.url"))
    }
}

/// Reads `GIT_AUTHOR_IDENT` or `GIT_COMMITTER_IDENT` via `git var` and strips the timestamp suffix
/// so the returned string is `Name <email>`.
pub fn read_var_ident(cwd: &Path, var_name: &str) -> Option<String> {
    let raw = run_git(cwd, &["var", var_name])?;
    Some(strip_ident_timestamp(&raw))
}

/// Checks whether commit signing is enabled and returns the configured `gpg.format`.
pub fn commit_signing_info(cwd: &Path) -> (bool, Option<String>) {
    let enabled = get_config(cwd, ConfigScope::Effective, "commit.gpgsign")
        .is_some_and(|v| v.eq_ignore_ascii_case("true") || v == "1");
    let format = get_config(cwd, ConfigScope::Effective, "gpg.format");
    (enabled, format)
}

/// Resolves the upstream tracking branch name (e.g. `origin/main`), if configured.
pub fn upstream_ref(cwd: &Path) -> Option<String> {
    run_git(
        cwd,
        &[
            "rev-parse",
            "--abbrev-ref",
            "--symbolic-full-name",
            "@{upstream}",
        ],
    )
}

/// Lists commits in a Git revision range (e.g., `@{u}..HEAD` or `-n 1`).
pub fn read_commits_in_range(
    cwd: &Path,
    range_args: &[&str],
) -> Result<Vec<GitCommitMeta>, String> {
    let mut args = vec!["log", "--format=%H%x00%an <%ae>%x00%cn <%ce>%x00%B%x1e"];
    args.extend_from_slice(range_args);

    let out = Command::new("git")
        .current_dir(cwd)
        .args(&args)
        .output()
        .map_err(|e| format!("failed to run git log: {e}"))?;

    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }

    let raw = String::from_utf8_lossy(&out.stdout);
    let mut commits = Vec::new();
    for record in raw.split('\x1e') {
        let trimmed = record.trim_matches('\n');
        if trimmed.is_empty() {
            continue;
        }
        let parts: Vec<&str> = trimmed.splitn(4, '\0').collect();
        if parts.len() == 4 {
            commits.push(GitCommitMeta {
                sha: parts[0].trim().to_string(),
                author: parts[1].trim().to_string(),
                committer: parts[2].trim().to_string(),
                message: parts[3].to_string(),
            });
        }
    }
    Ok(commits)
}

/// Returns true if the working tree and index have no uncommitted changes,
/// ignoring an untracked default `.owncommit-audit.log` file.
pub fn is_working_tree_clean(cwd: &Path) -> Result<bool, String> {
    is_working_tree_clean_ignoring_untracked(cwd, &[])
}

/// Returns true if the working tree and index have no uncommitted changes,
/// ignoring untracked `.owncommit-audit.log` and any untracked repo-relative paths in `extra_ignored`.
///
/// Tracked modifications (even to `.owncommit-audit.log`) and any other untracked files
/// still report `Ok(false)`.
pub fn is_working_tree_clean_ignoring_untracked(
    cwd: &Path,
    extra_ignored: &[&Path],
) -> Result<bool, String> {
    let out = Command::new("git")
        .current_dir(cwd)
        .args(["status", "--porcelain", "-z", "-uall"])
        .output()
        .map_err(|e| format!("failed to run git status: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    if out.stdout.is_empty() {
        return Ok(true);
    }

    let root = repo_root(cwd);
    let canon_root = root.as_deref().and_then(|r| std::fs::canonicalize(r).ok());
    let mut ignored_rel_paths: HashSet<String> = HashSet::new();
    ignored_rel_paths.insert(DEFAULT_AUDIT_LOG_FILENAME.to_string());

    for path in extra_ignored {
        if let Some(rel) = normalize_repo_rel_path(path, root.as_deref(), canon_root.as_deref()) {
            ignored_rel_paths.insert(rel);
        }
    }

    for entry in out.stdout.split(|&b| b == 0) {
        if entry.is_empty() {
            continue;
        }
        // Only untracked entries (`?? <path>`) for known OwnCommit audit files may be ignored.
        // Any tracked modification, staged change, rename, or other untracked file rejects.
        let Some(untracked_path_bytes) = entry.strip_prefix(b"?? ") else {
            return Ok(false);
        };
        let untracked_path = normalize_slash_path(&String::from_utf8_lossy(untracked_path_bytes));
        if !ignored_rel_paths.contains(&untracked_path) {
            return Ok(false);
        }
    }

    Ok(true)
}

fn normalize_repo_rel_path(
    path: &Path,
    repo_root: Option<&Path>,
    canon_root: Option<&Path>,
) -> Option<String> {
    let rel = if path.is_absolute() {
        if let (Some(cr), Ok(cp)) = (canon_root, std::fs::canonicalize(path)) {
            cp.strip_prefix(cr).ok()?.to_path_buf()
        } else {
            let rr = repo_root?;
            path.strip_prefix(rr).ok()?.to_path_buf()
        }
    } else {
        path.to_path_buf()
    };
    let norm = normalize_slash_path(&rel.to_string_lossy());
    if norm.is_empty() { None } else { Some(norm) }
}

fn normalize_slash_path(raw: &str) -> String {
    let replaced = raw.replace('\\', "/");
    replaced
        .strip_prefix("./")
        .unwrap_or(&replaced)
        .trim_end_matches('/')
        .to_string()
}

/// Returns the symbolic ref name of `HEAD` (e.g., `"refs/heads/main"`), or `None` if detached.
pub fn head_symbolic_ref(cwd: &Path) -> Option<String> {
    run_git(cwd, &["symbolic-ref", "-q", "HEAD"])
}

/// Returns the short branch name of `HEAD` (e.g., `"main"`), or `None` if detached.
pub fn head_short_branch(cwd: &Path) -> Option<String> {
    run_git(cwd, &["symbolic-ref", "--short", "-q", "HEAD"])
}

/// Resolves a Git revision to a full commit SHA if it resolves to a commit object.
pub fn resolve_commit_sha(cwd: &Path, rev: &str) -> Option<String> {
    let target = format!("{rev}^{{commit}}");
    run_git(cwd, &["rev-parse", "--verify", "--quiet", &target])
}

/// Lists all repository refs as `(ref_name, sha)` pairs via `git show-ref`.
pub fn list_refs(cwd: &Path) -> Result<Vec<(String, String)>, String> {
    let out = Command::new("git")
        .current_dir(cwd)
        .args(["show-ref"])
        .output()
        .map_err(|e| format!("failed to run git show-ref: {e}"))?;

    // `git show-ref` exits with status 1 and empty stdout/stderr on an empty repository.
    if out.status.code() == Some(1) && out.stdout.is_empty() && out.stderr.is_empty() {
        return Ok(Vec::new());
    }
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }

    let text = String::from_utf8_lossy(&out.stdout);
    let mut refs = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some((sha, ref_name)) = trimmed.split_once(' ') {
            refs.push((ref_name.trim().to_string(), sha.trim().to_string()));
        }
    }
    Ok(refs)
}

/// Reads commits in topological root-to-tip order with parents, signing status (`%G?` + `gpgsig` header check),
/// and exact raw commit messages.
pub fn read_commits_with_details(
    cwd: &Path,
    range_args: &[&str],
) -> Result<Vec<GitCommitDetails>, String> {
    if range_args.is_empty() {
        return Ok(Vec::new());
    }
    let mut args = vec![
        "log",
        "--topo-order",
        "--reverse",
        "--format=%H%x00%P%x00%an <%ae>%x00%cn <%ce>%x00%G?%x00%B%x1e",
    ];
    args.extend_from_slice(range_args);

    let out = Command::new("git")
        .current_dir(cwd)
        .args(&args)
        .output()
        .map_err(|e| format!("failed to run git log: {e}"))?;

    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }

    let raw = String::from_utf8_lossy(&out.stdout);
    let mut commits = Vec::new();
    let mut unchecked_sig_shas = Vec::new();

    for record in raw.split('\x1e') {
        let cleaned = record.strip_prefix('\n').unwrap_or(record);
        if cleaned.trim().is_empty() {
            continue;
        }
        let parts: Vec<&str> = cleaned.splitn(6, '\0').collect();
        if parts.len() == 6 {
            let sha = parts[0].trim().to_string();
            let parents = parts[1]
                .split_whitespace()
                .map(str::to_string)
                .collect::<Vec<_>>();
            let sig_code = parts[4].trim();
            let is_signed = sig_code != "N";
            if !is_signed {
                unchecked_sig_shas.push(sha.clone());
            }
            commits.push(GitCommitDetails {
                sha,
                parents,
                author: parts[2].trim().to_string(),
                committer: parts[3].trim().to_string(),
                is_signed,
                message: parts[5].to_string(),
            });
        }
    }

    // `%G?` reports `'N'` for SSH signatures when `gpg.ssh.allowedSignersFile` is unset,
    // or for GPG signatures without a local public key. Inspect raw headers to detect `gpgsig`.
    if !unchecked_sig_shas.is_empty() {
        let raw_signed = detect_raw_gpgsig_commits(cwd, &unchecked_sig_shas)?;
        if !raw_signed.is_empty() {
            for commit in &mut commits {
                if raw_signed.contains(&commit.sha) {
                    commit.is_signed = true;
                }
            }
        }
    }

    Ok(commits)
}

fn detect_raw_gpgsig_commits(cwd: &Path, shas: &[String]) -> Result<HashSet<String>, String> {
    let mut child = Command::new("git")
        .current_dir(cwd)
        .args(["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("failed to spawn git cat-file --batch: {e}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        let mut payload = String::new();
        for sha in shas {
            payload.push_str(sha);
            payload.push('\n');
        }
        stdin
            .write_all(payload.as_bytes())
            .map_err(|e| format!("failed to write to git cat-file --batch: {e}"))?;
    }

    let out = child
        .wait_with_output()
        .map_err(|e| format!("failed to wait for git cat-file --batch: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }

    let buf = &out.stdout;
    let mut pos = 0usize;
    let mut signed = HashSet::new();

    while pos < buf.len() {
        let Some(nl_rel) = buf[pos..].iter().position(|&b| b == b'\n') else {
            break;
        };
        let header_line = &buf[pos..pos + nl_rel];
        pos += nl_rel + 1;

        let header_str = String::from_utf8_lossy(header_line);
        let mut parts = header_str.split_whitespace();
        let Some(sha) = parts.next() else {
            continue;
        };
        let Some(obj_type) = parts.next() else {
            continue;
        };
        if obj_type == "missing" {
            continue;
        }
        let Some(size) = parts.next().and_then(|s| s.parse::<usize>().ok()) else {
            continue;
        };

        if pos + size > buf.len() {
            break;
        }
        let obj_bytes = &buf[pos..pos + size];
        pos += size;
        if pos < buf.len() && buf[pos] == b'\n' {
            pos += 1;
        }

        if obj_type == "commit" && commit_header_has_gpgsig(obj_bytes) {
            signed.insert(sha.to_string());
        }
    }

    Ok(signed)
}

fn commit_header_has_gpgsig(commit_bytes: &[u8]) -> bool {
    let header_end = commit_bytes
        .windows(2)
        .position(|w| w == b"\n\n")
        .unwrap_or(commit_bytes.len());
    let header = &commit_bytes[..header_end];
    header
        .split(|&b| b == b'\n')
        .any(|line| line.starts_with(b"gpgsig ") || line.starts_with(b"gpgsig-sha256 "))
}

/// Returns the subset of `candidate_shas` inside `scope_args` that are already reachable
/// from any remote tracking ref (`refs/remotes/*`).
pub fn find_published_commits(
    cwd: &Path,
    scope_args: &[&str],
    candidate_shas: &[String],
) -> Result<HashSet<String>, String> {
    if scope_args.is_empty() || candidate_shas.is_empty() {
        return Ok(HashSet::new());
    }

    let refs = list_refs(cwd)?;
    let has_remote_refs = refs.iter().any(|(r, _)| r.starts_with("refs/remotes/"));
    if !has_remote_refs {
        return Ok(HashSet::new());
    }

    let mut args = vec!["rev-list"];
    args.extend_from_slice(scope_args);
    args.push("--not");
    args.push("--remotes");

    let out = Command::new("git")
        .current_dir(cwd)
        .args(&args)
        .output()
        .map_err(|e| format!("failed to run git rev-list for published check: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }

    let unpublished: HashSet<String> = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();

    Ok(candidate_shas
        .iter()
        .filter(|sha| !unpublished.contains(*sha))
        .cloned()
        .collect())
}

/// Creates a full repository backup bundle (`git bundle create <path> --all`).
pub fn create_bundle(cwd: &Path, bundle_path: &Path) -> Result<(), String> {
    let out = Command::new("git")
        .current_dir(cwd)
        .arg("bundle")
        .arg("create")
        .arg(bundle_path)
        .arg("--all")
        .output()
        .map_err(|e| format!("failed to run git bundle create: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "git bundle create failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(())
}

/// Verifies a repository backup bundle (`git bundle verify <path>`).
pub fn verify_bundle(cwd: &Path, bundle_path: &Path) -> Result<(), String> {
    let out = Command::new("git")
        .current_dir(cwd)
        .arg("bundle")
        .arg("verify")
        .arg(bundle_path)
        .output()
        .map_err(|e| format!("failed to run git bundle verify: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "git bundle verify failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(())
}

/// Unpacks all objects from a backup bundle into the local repository object database.
pub fn unbundle_objects(cwd: &Path, bundle_path: &Path) -> Result<(), String> {
    let out = Command::new("git")
        .current_dir(cwd)
        .arg("bundle")
        .arg("unbundle")
        .arg(bundle_path)
        .output()
        .map_err(|e| format!("failed to run git bundle unbundle: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "git bundle unbundle failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(())
}

/// Atomically updates and deletes refs via `git update-ref --stdin`.
pub fn update_refs_batch(
    cwd: &Path,
    updates: &[(String, String)],
    deletes: &[String],
) -> Result<(), String> {
    if updates.is_empty() && deletes.is_empty() {
        return Ok(());
    }

    let mut script = String::new();
    for (ref_name, sha) in updates {
        script.push_str(&format!("update {ref_name} {sha}\n"));
    }
    for ref_name in deletes {
        script.push_str(&format!("delete {ref_name}\n"));
    }

    let mut child = Command::new("git")
        .current_dir(cwd)
        .args(["update-ref", "--stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("failed to spawn git update-ref --stdin: {e}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(script.as_bytes())
            .map_err(|e| format!("failed to write to git update-ref --stdin: {e}"))?;
    }

    let out = child
        .wait_with_output()
        .map_err(|e| format!("failed to wait for git update-ref --stdin: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "git update-ref --stdin failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(())
}

/// Restores `HEAD` (symbolic ref or detached SHA) and resets index/working tree via `git reset --hard`.
pub fn restore_head_and_reset_hard(
    cwd: &Path,
    head_ref: Option<&str>,
    head_sha: Option<&str>,
) -> Result<(), String> {
    if let Some(ref_name) = head_ref {
        let out = Command::new("git")
            .current_dir(cwd)
            .args(["symbolic-ref", "HEAD", ref_name])
            .output()
            .map_err(|e| format!("failed to run git symbolic-ref HEAD: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "git symbolic-ref HEAD failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
    } else if let Some(sha) = head_sha {
        let out = Command::new("git")
            .current_dir(cwd)
            .args(["update-ref", "--no-deref", "HEAD", sha])
            .output()
            .map_err(|e| format!("failed to detach HEAD: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "git update-ref --no-deref HEAD failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
    }

    reset_hard_head(cwd)
}

/// Resets the index and working tree to `HEAD` (`git reset --hard -q HEAD`).
pub fn reset_hard_head(cwd: &Path) -> Result<(), String> {
    let out = Command::new("git")
        .current_dir(cwd)
        .args(["reset", "--hard", "-q", "HEAD"])
        .output()
        .map_err(|e| format!("failed to run git reset --hard HEAD: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "git reset --hard HEAD failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(())
}

/// Exports a raw byte stream via `git fast-export` with mark tracking.
pub fn fast_export(
    cwd: &Path,
    scope_args: &[&str],
    export_marks_path: &Path,
) -> Result<Vec<u8>, String> {
    let mut cmd = Command::new("git");
    cmd.current_dir(cwd)
        .arg("fast-export")
        .arg("--signed-tags=strip")
        .arg("--signed-commits=strip")
        .arg("--tag-of-filtered-object=rewrite")
        .arg(format!("--export-marks={}", export_marks_path.display()));
    cmd.args(scope_args);

    let out = cmd
        .output()
        .map_err(|e| format!("failed to execute git fast-export: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "git fast-export failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(out.stdout)
}

/// Imports a raw fast-import byte stream (`git fast-import --force --quiet`) and records output marks.
pub fn fast_import(cwd: &Path, stream: &[u8], import_marks_path: &Path) -> Result<(), String> {
    let mut child = Command::new("git")
        .current_dir(cwd)
        .arg("fast-import")
        .arg("--force")
        .arg("--quiet")
        .arg(format!("--export-marks={}", import_marks_path.display()))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("failed to spawn git fast-import: {e}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(stream)
            .map_err(|e| format!("failed to write stream to git fast-import: {e}"))?;
    }

    let out = child
        .wait_with_output()
        .map_err(|e| format!("failed to wait for git fast-import: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "git fast-import failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(())
}

fn strip_ident_timestamp(raw: &str) -> String {
    if let Some(gt_idx) = raw.rfind('>') {
        raw[..=gt_idx].trim().to_string()
    } else {
        raw.trim().to_string()
    }
}

fn run_git(cwd: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .current_dir(cwd)
        .args(args)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout)
        .trim_end_matches(&['\r', '\n'][..])
        .to_string();
    if s.is_empty() { None } else { Some(s) }
}

#[cfg(test)]
mod tests {
    use super::strip_ident_timestamp;

    #[test]
    fn strips_git_var_timestamp_and_timezone() {
        assert_eq!(
            strip_ident_timestamp("Ali Developer <ali@example.com> 1796645074 +0330"),
            "Ali Developer <ali@example.com>"
        );
    }
}
