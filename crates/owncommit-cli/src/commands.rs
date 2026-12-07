use std::env;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::str::FromStr;

use owncommit_core::adapters::{LoadedAdapter, find_adapter, load_adapters_for_repo};
use owncommit_core::audit::{AuditEntry, append_audit_entry, now_utc_rfc3339, read_audit_entries};
use owncommit_core::ci::{
    CiEvaluationResult, CiOptions, evaluate_ci, render_github_annotations, render_step_summary,
    write_step_summary,
};
use owncommit_core::config::{
    IdentityProfile, RepoConfig, load_repo_config, load_user_config, resolve_effective_config,
    resolve_hook_config, save_repo_config, save_user_config,
};
use owncommit_core::git;
use owncommit_core::history::{
    HistoryApplyOptions, HistoryScope, apply_history, backups_dir, list_backups, preview_history,
    rollback_backup,
};
use owncommit_core::hooks::{inspect_hooks_state, install_hooks, uninstall_hooks};
use owncommit_core::model::{
    CheckReport, CiFailMode, CiReport, DecisionAction, DoctorCheckStatus, HistoryApplyReport,
    HistoryBackupInfo, HistoryPreviewReport, HistoryRollbackReport, JsonEnvelope, PolicyMode,
    ShaMapping, StatusReport,
};
use owncommit_core::{EffectiveConfig, evaluate_commit, run_doctor};
use serde::Serialize;

#[derive(Debug, Serialize)]
struct AdaptersListReport {
    count: usize,
    adapters: Vec<LoadedAdapter>,
}

#[derive(Debug, Serialize)]
struct AuditReport {
    audit_enabled: bool,
    log_path: Option<String>,
    limit: Option<usize>,
    count: usize,
    exported_to: Option<String>,
    entries: Vec<AuditEntry>,
}

impl AuditReport {
    fn empty(limit: Option<usize>) -> Self {
        Self {
            audit_enabled: true,
            log_path: None,
            limit,
            count: 0,
            exported_to: None,
            entries: Vec::new(),
        }
    }
}

#[derive(Debug, Serialize)]
struct UnpushedReport {
    range: String,
    commits_scanned: usize,
    affected_commits: Vec<CommitFindingItem>,
}

#[derive(Debug, Serialize)]
struct CommitFindingItem {
    sha: String,
    author: String,
    report: CheckReport,
}

pub fn cmd_init(args: &[String]) -> ExitCode {
    let cwd = current_dir_or_dot();
    let mut policy: Option<PolicyMode> = None;
    let mut name: Option<String> = None;
    let mut email: Option<String> = None;
    let mut profile_key = "default".to_string();
    let mut global = false;
    let mut also_install = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--policy" => {
                let Some(val) = args.get(i + 1) else {
                    eprintln!("error: --policy requires a value");
                    return ExitCode::from(2);
                };
                match PolicyMode::from_str(val) {
                    Ok(p) => policy = Some(p),
                    Err(e) => {
                        eprintln!("error: {e}");
                        return ExitCode::from(2);
                    }
                }
                i += 2;
            }
            "--name" => {
                let Some(val) = args.get(i + 1) else {
                    eprintln!("error: --name requires a value");
                    return ExitCode::from(2);
                };
                name = Some(val.clone());
                i += 2;
            }
            "--email" => {
                let Some(val) = args.get(i + 1) else {
                    eprintln!("error: --email requires a value");
                    return ExitCode::from(2);
                };
                email = Some(val.clone());
                i += 2;
            }
            "--profile" => {
                let Some(val) = args.get(i + 1) else {
                    eprintln!("error: --profile requires a value");
                    return ExitCode::from(2);
                };
                profile_key = val.clone();
                i += 2;
            }
            "--global" => {
                global = true;
                i += 1;
            }
            "--install" => {
                also_install = true;
                i += 1;
            }
            other => {
                eprintln!("error: unknown flag '{other}' for `init`");
                return ExitCode::from(2);
            }
        }
    }

    if name.is_some() ^ email.is_some() {
        eprintln!("error: --name and --email must be provided together");
        return ExitCode::from(2);
    }

    if global || (name.is_some() && email.is_some()) || git::repo_root(&cwd).is_none() {
        let mut user_cfg = match load_user_config() {
            Ok(c) => c,
            Err(e) => {
                eprintln!("error: {e}");
                return ExitCode::from(1);
            }
        };
        if let (Some(n), Some(e)) = (name, email) {
            user_cfg
                .identities
                .insert(profile_key.clone(), IdentityProfile { name: n, email: e });
            if user_cfg.default_identity.is_none() || profile_key == "default" {
                user_cfg.default_identity = Some(profile_key);
            }
        }
        if global && let Some(p) = policy {
            user_cfg.default_policy = Some(p);
        }
        match save_user_config(&user_cfg) {
            Ok(path) => println!("Saved user config: {}", path.display()),
            Err(e) => {
                eprintln!("error: {e}");
                return ExitCode::from(1);
            }
        }
    }

    if !global && let Some(root) = git::repo_root(&cwd) {
        let (mut repo_cfg, _) =
            load_repo_config(&root).unwrap_or_else(|_| (RepoConfig::default(), vec![]));
        if let Some(p) = policy {
            repo_cfg.policy = Some(p);
        } else if repo_cfg.policy.is_none() {
            repo_cfg.policy = Some(PolicyMode::CleanDisclose);
        }
        match save_repo_config(&root, &repo_cfg) {
            Ok(path) => println!("Saved repo config: {}", path.display()),
            Err(e) => {
                eprintln!("error: {e}");
                return ExitCode::from(1);
            }
        }
    }

    if also_install {
        let bin = current_exe_or_name();
        match install_hooks(&cwd, &bin, global, false, false) {
            Ok(res) => {
                println!(
                    "Installed hooks ({}) in {}",
                    res.installed_stages.join(", "),
                    res.hooks_dir.display()
                );
            }
            Err(e) => {
                eprintln!("error: {e}");
                return ExitCode::from(1);
            }
        }
    }

    ExitCode::SUCCESS
}

pub fn cmd_install(args: &[String]) -> ExitCode {
    let cwd = current_dir_or_dot();
    let global = has_flag(args, "--global");
    let with_pre_push = has_flag(args, "--with-pre-push");
    let force = has_flag(args, "--force");

    let bin = current_exe_or_name();
    match install_hooks(&cwd, &bin, global, with_pre_push, force) {
        Ok(res) => {
            println!(
                "Installed hooks ({}) in {} [mode: {}]",
                res.installed_stages.join(", "),
                res.hooks_dir.display(),
                res.hooks_mode
            );
            if !res.chained_stages.is_empty() {
                println!(
                    "Chained pre-existing hooks for: {}",
                    res.chained_stages.join(", ")
                );
            }
            for w in res.warnings {
                eprintln!("warning: {w}");
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}

pub fn cmd_uninstall(args: &[String]) -> ExitCode {
    let cwd = current_dir_or_dot();
    let global = has_flag(args, "--global");

    match uninstall_hooks(&cwd, global) {
        Ok(removed) => {
            if removed.is_empty() {
                println!("No OwnCommit-managed hooks found.");
            } else {
                println!("Removed OwnCommit hooks: {}", removed.join(", "));
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(1)
        }
    }
}

pub fn cmd_status(args: &[String]) -> ExitCode {
    let cwd = current_dir_or_dot();
    let as_json = has_flag(args, "--json");

    let cfg = match resolve_effective_config(&cwd, None) {
        Ok(c) => c,
        Err(e) => {
            if as_json {
                let empty = StatusReport {
                    repo_root: None,
                    policy: PolicyMode::CleanDisclose,
                    hooks_installed: false,
                    hooks_mode: "none".to_string(),
                    hooks_path_conflict: false,
                    resolved_identity: None,
                    unpushed_ai_commits_count: 0,
                };
                print_json(&JsonEnvelope::new("status", false, empty, vec![], vec![e]));
            } else {
                eprintln!("error: {e}");
            }
            return ExitCode::from(1);
        }
    };

    let root = git::repo_root(&cwd);
    let hook_state = inspect_hooks_state(&cwd);
    let mut warnings = cfg.warnings.clone();
    if let Some(detail) = &hook_state.conflict_detail {
        warnings.push(detail.clone());
    }

    let unpushed_ai_commits_count = count_unpushed_ai_commits(&cwd, &cfg);

    let report = StatusReport {
        repo_root: root.map(|p| p.to_string_lossy().to_string()),
        policy: cfg.policy,
        hooks_installed: hook_state.hooks_installed,
        hooks_mode: hook_state.hooks_mode,
        hooks_path_conflict: hook_state.hooks_path_conflict,
        resolved_identity: cfg.owner_identity,
        unpushed_ai_commits_count,
    };

    if as_json {
        print_json(&JsonEnvelope::new("status", true, report, warnings, vec![]));
    } else {
        println!(
            "Repository: {}",
            report.repo_root.as_deref().unwrap_or("(not in a Git repo)")
        );
        println!("Policy:     {}", report.policy);
        println!(
            "Hooks:      {} (mode: {})",
            if report.hooks_installed {
                "installed"
            } else {
                "not installed"
            },
            report.hooks_mode
        );
        if let Some(id) = &report.resolved_identity {
            println!("Identity:   {} [{}]", id.format_git_ident(), id.source);
        } else {
            println!("Identity:   (not configured)");
        }
        println!("Unpushed AI commits: {}", report.unpushed_ai_commits_count);
        for w in warnings {
            eprintln!("warning: {w}");
        }
    }

    ExitCode::SUCCESS
}

pub fn cmd_doctor(args: &[String]) -> ExitCode {
    let cwd = current_dir_or_dot();
    let as_json = has_flag(args, "--json");

    let cfg = match resolve_effective_config(&cwd, None) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(1);
        }
    };

    let report = run_doctor(&cwd, &cfg);
    let has_failures = report
        .checks
        .iter()
        .any(|c| c.status == DoctorCheckStatus::Fail);

    if as_json {
        print_json(&JsonEnvelope::new(
            "doctor",
            !has_failures,
            report,
            cfg.warnings,
            vec![],
        ));
    } else {
        println!(
            "OwnCommit Doctor (git: {})",
            report.git_version.as_deref().unwrap_or("missing")
        );
        for c in &report.checks {
            let tag = match c.status {
                DoctorCheckStatus::Pass => "PASS",
                DoctorCheckStatus::Warn => "WARN",
                DoctorCheckStatus::Fail => "FAIL",
            };
            println!("[{tag}] {}: {}", c.id, c.message);
            if let Some(hint) = &c.fix_hint {
                println!("       hint: {hint}");
            }
        }
    }

    if has_failures {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

pub fn cmd_check(args: &[String]) -> ExitCode {
    let cwd = current_dir_or_dot();
    let as_json = has_flag(args, "--json");
    let dry_run = has_flag(args, "--dry-run");
    let apply = has_flag(args, "--apply") && !dry_run;
    let check_unpushed = has_flag(args, "--unpushed");

    let mut file_path: Option<PathBuf> = None;
    let mut inline_msg: Option<String> = None;
    let mut author_override: Option<String> = None;
    let mut range_arg: Option<String> = None;
    let mut policy_override: Option<PolicyMode> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--json" | "--dry-run" | "--apply" | "--unpushed" => i += 1,
            "--file" => {
                let Some(v) = args.get(i + 1) else {
                    eprintln!("error: --file requires a path");
                    return ExitCode::from(2);
                };
                file_path = Some(PathBuf::from(v));
                i += 2;
            }
            "--message" | "-m" => {
                let Some(v) = args.get(i + 1) else {
                    eprintln!("error: --message requires text");
                    return ExitCode::from(2);
                };
                inline_msg = Some(v.clone());
                i += 2;
            }
            "--author" => {
                let Some(v) = args.get(i + 1) else {
                    eprintln!("error: --author requires 'Name <email>'");
                    return ExitCode::from(2);
                };
                author_override = Some(v.clone());
                i += 2;
            }
            "--range" => {
                let Some(v) = args.get(i + 1) else {
                    eprintln!("error: --range requires a revision range");
                    return ExitCode::from(2);
                };
                range_arg = Some(v.clone());
                i += 2;
            }
            "--policy" => {
                let Some(v) = args.get(i + 1) else {
                    eprintln!("error: --policy requires a policy name");
                    return ExitCode::from(2);
                };
                match PolicyMode::from_str(v) {
                    Ok(p) => policy_override = Some(p),
                    Err(e) => {
                        eprintln!("error: {e}");
                        return ExitCode::from(2);
                    }
                }
                i += 2;
            }
            other => {
                eprintln!("error: unknown argument '{other}' for `check`");
                return ExitCode::from(2);
            }
        }
    }

    let cfg = match resolve_effective_config(&cwd, policy_override) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(1);
        }
    };

    if check_unpushed || range_arg.is_some() || (file_path.is_none() && inline_msg.is_none()) {
        if let Some(range) = range_arg {
            return run_range_check(&cwd, &range, &cfg, as_json);
        }
        if check_unpushed || git::upstream_ref(&cwd).is_some() {
            let range = if git::upstream_ref(&cwd).is_some() {
                "@{u}..HEAD"
            } else {
                "-n 1"
            };
            return run_range_check(&cwd, range, &cfg, as_json);
        }
        if git::repo_root(&cwd).is_some() {
            return run_range_check(&cwd, "-n 1", &cfg, as_json);
        }
        eprintln!("error: specify --file, --message, or run inside a Git repository");
        return ExitCode::from(2);
    }

    let raw_msg = if let Some(ref path) = file_path {
        match fs::read_to_string(path) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("error: failed to read {}: {e}", path.display());
                return ExitCode::from(1);
            }
        }
    } else {
        inline_msg.unwrap_or_default()
    };

    let report = evaluate_commit(
        author_override.as_deref(),
        None,
        &raw_msg,
        cfg.policy,
        &cfg.rules,
    );

    if apply
        && let Some(ref path) = file_path
        && let Some(ref rewritten) = report.rewritten_message
        && let Err(e) = fs::write(path, rewritten)
    {
        eprintln!("error: failed to write {}: {e}", path.display());
        return ExitCode::from(1);
    }

    if apply && let Err(e) = try_record_audit(&cfg, "check", None, &report, false) {
        if as_json {
            print_json(&JsonEnvelope::new(
                "check",
                false,
                &report,
                cfg.warnings,
                vec![e],
            ));
        } else {
            eprintln!("error: {e}");
        }
        return ExitCode::from(1);
    }

    let ok = report.action != DecisionAction::Blocked;
    if as_json {
        print_json(&JsonEnvelope::new(
            "check",
            ok,
            &report,
            cfg.warnings,
            vec![],
        ));
    } else {
        print_human_check_report(&report, dry_run, apply);
    }

    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

pub fn cmd_hook(args: &[String]) -> ExitCode {
    let Some(stage) = args.first().map(String::as_str) else {
        eprintln!("error: `hook` requires a stage (pre-commit | commit-msg | pre-push)");
        return ExitCode::from(2);
    };

    let cwd = current_dir_or_dot();
    let cfg = match resolve_hook_config(&cwd) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("owncommit warning (fail-open): {e}");
            return ExitCode::SUCCESS;
        }
    };

    let strict = cfg.strict;
    let res = match stage {
        "pre-commit" => run_hook_pre_commit(&cwd, &cfg),
        "commit-msg" => {
            let msg_path = args.get(1).map(PathBuf::from);
            run_hook_commit_msg(&cwd, msg_path.as_deref(), &cfg)
        }
        "pre-push" => run_hook_pre_push(&cwd, &cfg),
        other => Err(format!("unknown hook stage '{other}'")),
    };

    match res {
        Ok(code) => code,
        Err(err) => {
            if strict {
                eprintln!("owncommit error (strict mode): {err}");
                ExitCode::from(1)
            } else {
                // NFR-02: Fail-open by default on unexpected internal errors.
                eprintln!("owncommit warning (fail-open): {err}");
                ExitCode::SUCCESS
            }
        }
    }
}

fn run_hook_pre_commit(
    cwd: &Path,
    cfg: &owncommit_core::EffectiveConfig,
) -> Result<ExitCode, String> {
    let author = git::read_var_ident(cwd, "GIT_AUTHOR_IDENT");
    let committer = git::read_var_ident(cwd, "GIT_COMMITTER_IDENT");
    let report = evaluate_commit(
        author.as_deref(),
        committer.as_deref(),
        "",
        cfg.policy,
        &cfg.rules,
    );
    try_record_audit(cfg, "pre-commit", None, &report, true)?;

    if report.r2_author_violation {
        if report.action == DecisionAction::Blocked {
            eprintln!(
                "owncommit: blocked commit before signing — AI identity detected in Author/Committer ({}).",
                report
                    .findings
                    .iter()
                    .map(|f| f.matched_text.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            if let Some(id) = cfg.owner_identity.clone().or_else(|| {
                resolve_effective_config(cwd, None)
                    .ok()
                    .and_then(|c| c.owner_identity)
            }) {
                eprintln!(
                    "owncommit: re-run without --author/GIT_AUTHOR_* override (expected owner: {}).",
                    id.format_git_ident()
                );
            }
            return Ok(ExitCode::from(1));
        }
        eprintln!("owncommit warning: AI identity detected in Author/Committer (warn policy).");
    }

    Ok(ExitCode::SUCCESS)
}

fn run_hook_commit_msg(
    cwd: &Path,
    msg_path: Option<&Path>,
    cfg: &owncommit_core::EffectiveConfig,
) -> Result<ExitCode, String> {
    let path =
        msg_path.ok_or_else(|| "commit-msg hook missing message file argument".to_string())?;
    let raw_msg =
        fs::read_to_string(path).map_err(|e| format!("failed to read {}: {e}", path.display()))?;

    let author = git::read_var_ident(cwd, "GIT_AUTHOR_IDENT");
    let committer = git::read_var_ident(cwd, "GIT_COMMITTER_IDENT");
    let report = evaluate_commit(
        author.as_deref(),
        committer.as_deref(),
        &raw_msg,
        cfg.policy,
        &cfg.rules,
    );

    let outcome = match report.action {
        DecisionAction::Unchanged => Ok(ExitCode::SUCCESS),
        DecisionAction::Modified => {
            if let Some(ref rewritten) = report.rewritten_message {
                fs::write(path, rewritten)
                    .map_err(|e| format!("failed to update {}: {e}", path.display()))?;
                eprintln!(
                    "owncommit: cleaned {} AI footprint(s) [policy: {}].",
                    report.findings.len(),
                    cfg.policy
                );
            }
            Ok(ExitCode::SUCCESS)
        }
        DecisionAction::Warned => {
            eprintln!(
                "owncommit warning: detected {} AI footprint(s) [policy: warn].",
                report.findings.len()
            );
            Ok(ExitCode::SUCCESS)
        }
        DecisionAction::Blocked => {
            if report.r2_author_violation {
                eprintln!("owncommit: blocked commit — AI identity detected in Author/Committer.");
            } else {
                eprintln!(
                    "owncommit: blocked commit [policy: block] — {} AI footprint(s) found in commit message.",
                    report.findings.len()
                );
            }
            Ok(ExitCode::from(1))
        }
    };
    if outcome.is_ok() {
        try_record_audit(cfg, "commit-msg", None, &report, true)?;
    }
    outcome
}

fn run_hook_pre_push(
    cwd: &Path,
    cfg: &owncommit_core::EffectiveConfig,
) -> Result<ExitCode, String> {
    let mut stdin_buf = String::new();
    let _ = io::stdin().read_to_string(&mut stdin_buf);

    let mut range_args: Vec<String> = Vec::new();
    for line in stdin_buf.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() == 4 {
            let local_sha = cols[1];
            let remote_sha = cols[3];
            if local_sha.chars().all(|c| c == '0') {
                continue;
            }
            if remote_sha.chars().all(|c| c == '0') {
                range_args.push(local_sha.to_string());
            } else {
                range_args.push(format!("{remote_sha}..{local_sha}"));
            }
        }
    }

    if range_args.is_empty() {
        if git::upstream_ref(cwd).is_some() {
            range_args.push("@{u}..HEAD".to_string());
        } else {
            return Ok(ExitCode::SUCCESS);
        }
    }

    let mut flagged = 0usize;
    for r in &range_args {
        let commits = git::read_commits_in_range(cwd, &[r.as_str()])?;
        for c in commits {
            let rep = evaluate_commit(
                Some(&c.author),
                Some(&c.committer),
                &c.message,
                cfg.policy,
                &cfg.rules,
            );
            let effective_action = if rep.findings.is_empty() {
                DecisionAction::Unchanged
            } else if cfg.policy == PolicyMode::Block {
                DecisionAction::Blocked
            } else {
                DecisionAction::Warned
            };
            let mut audit_report = rep.clone();
            audit_report.action = effective_action;
            try_record_audit(cfg, "pre-push", Some(c.sha.clone()), &audit_report, true)?;

            if !rep.findings.is_empty() {
                flagged += 1;
                eprintln!(
                    "owncommit pre-push: commit {} ({}) still has {} AI footprint(s).",
                    &c.sha[..c.sha.len().min(8)],
                    c.author,
                    rep.findings.len()
                );
            }
        }
    }

    if flagged > 0 && cfg.policy == PolicyMode::Block {
        eprintln!("owncommit: push blocked because {flagged} commit(s) have AI footprints.");
        return Ok(ExitCode::from(1));
    }

    Ok(ExitCode::SUCCESS)
}

fn run_range_check(
    cwd: &Path,
    range: &str,
    cfg: &owncommit_core::EffectiveConfig,
    as_json: bool,
) -> ExitCode {
    let range_args: Vec<&str> = range.split_whitespace().collect();
    let commits = match git::read_commits_in_range(cwd, &range_args) {
        Ok(c) => c,
        Err(e) => {
            if as_json {
                let empty = UnpushedReport {
                    range: range.to_string(),
                    commits_scanned: 0,
                    affected_commits: vec![],
                };
                print_json(&JsonEnvelope::new("check", false, empty, vec![], vec![e]));
            } else {
                eprintln!("error: {e}");
            }
            return ExitCode::from(1);
        }
    };

    let scanned = commits.len();
    let mut affected = Vec::new();
    for c in commits {
        let report = evaluate_commit(
            Some(&c.author),
            Some(&c.committer),
            &c.message,
            cfg.policy,
            &cfg.rules,
        );
        if !report.findings.is_empty() {
            affected.push(CommitFindingItem {
                sha: c.sha,
                author: c.author,
                report,
            });
        }
    }

    let ok = affected.is_empty() || cfg.policy != PolicyMode::Block;
    let payload = UnpushedReport {
        range: range.to_string(),
        commits_scanned: scanned,
        affected_commits: affected,
    };

    if as_json {
        print_json(&JsonEnvelope::new(
            "check",
            ok,
            payload,
            cfg.warnings.clone(),
            vec![],
        ));
    } else if payload.affected_commits.is_empty() {
        println!("Checked {scanned} commit(s) in '{range}': no AI attribution issues found.");
    } else {
        println!(
            "Checked {scanned} commit(s) in '{range}': {} commit(s) have AI footprints:",
            payload.affected_commits.len()
        );
        for item in &payload.affected_commits {
            println!(
                "  - {} ({}): {} finding(s)",
                &item.sha[..item.sha.len().min(8)],
                item.author,
                item.report.findings.len()
            );
        }
    }

    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

fn count_unpushed_ai_commits(cwd: &Path, cfg: &owncommit_core::EffectiveConfig) -> usize {
    if git::upstream_ref(cwd).is_none() {
        return 0;
    }
    let Ok(commits) = git::read_commits_in_range(cwd, &["@{u}..HEAD"]) else {
        return 0;
    };
    commits
        .into_iter()
        .filter(|c| {
            let rep = evaluate_commit(
                Some(&c.author),
                Some(&c.committer),
                &c.message,
                cfg.policy,
                &cfg.rules,
            );
            !rep.findings.is_empty()
        })
        .count()
}

fn print_human_check_report(report: &CheckReport, dry_run: bool, applied: bool) {
    println!(
        "Policy: {} | Action: {:?}{}",
        report.policy,
        report.action,
        if dry_run {
            " (dry-run)"
        } else if applied {
            " (applied)"
        } else {
            ""
        }
    );
    if report.findings.is_empty() {
        println!("No AI attribution footprints detected.");
    } else {
        for f in &report.findings {
            println!(
                "  - [{:?}/{:?}] {}: {}",
                f.vector, f.location, f.tool, f.matched_text
            );
        }
    }
    if !report.preserved_human_coauthors.is_empty() {
        println!(
            "Preserved human co-author(s): {}",
            report.preserved_human_coauthors.join(", ")
        );
    }
    if let Some(msg) = &report.rewritten_message {
        println!("--- Rewritten Message ---\n{msg}---");
    }
}

fn print_json<T: Serialize>(envelope: &JsonEnvelope<T>) {
    match serde_json::to_string_pretty(envelope) {
        Ok(s) => println!("{s}"),
        Err(e) => eprintln!("failed to serialize json: {e}"),
    }
}

fn has_flag(args: &[String], flag: &str) -> bool {
    args.iter().any(|a| a == flag)
}

fn current_dir_or_dot() -> PathBuf {
    env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

fn current_exe_or_name() -> PathBuf {
    env::current_exe().unwrap_or_else(|_| PathBuf::from("owncommit"))
}

pub fn cmd_adapters(args: &[String]) -> ExitCode {
    let cwd = current_dir_or_dot();
    let as_json = has_flag(args, "--json");

    let mut positionals: Vec<&str> = Vec::new();
    for arg in args {
        if arg == "--json" {
            continue;
        }
        if arg.starts_with('-') {
            let msg = format!("unknown flag '{arg}' for `adapters`");
            if as_json {
                let empty = AdaptersListReport {
                    count: 0,
                    adapters: Vec::new(),
                };
                print_json(&JsonEnvelope::new(
                    "adapters.list",
                    false,
                    empty,
                    vec![],
                    vec![msg],
                ));
            } else {
                eprintln!("error: {msg}");
            }
            return ExitCode::from(2);
        }
        positionals.push(arg.as_str());
    }

    match positionals.as_slice() {
        [] | ["list"] => run_adapters_list(&cwd, as_json),
        ["show", tool] => run_adapters_show(&cwd, tool, as_json),
        ["show"] => {
            let msg = "`adapters show` requires a <tool> argument".to_string();
            if as_json {
                print_json(&JsonEnvelope::new(
                    "adapters.show",
                    false,
                    Option::<LoadedAdapter>::None,
                    vec![],
                    vec![msg],
                ));
            } else {
                eprintln!("error: {msg}");
            }
            ExitCode::from(2)
        }
        _ => {
            let msg = format!(
                "invalid arguments for `adapters`: expected `list` or `show <tool>`, got `{}`",
                positionals.join(" ")
            );
            if as_json {
                let empty = AdaptersListReport {
                    count: 0,
                    adapters: Vec::new(),
                };
                print_json(&JsonEnvelope::new(
                    "adapters.list",
                    false,
                    empty,
                    vec![],
                    vec![msg],
                ));
            } else {
                eprintln!("error: {msg}");
            }
            ExitCode::from(2)
        }
    }
}

fn run_adapters_list(cwd: &Path, as_json: bool) -> ExitCode {
    let adapters = match load_adapters_for_repo(cwd) {
        Ok(a) => a,
        Err(e) => {
            if as_json {
                let empty = AdaptersListReport {
                    count: 0,
                    adapters: Vec::new(),
                };
                print_json(&JsonEnvelope::new(
                    "adapters.list",
                    false,
                    empty,
                    vec![],
                    vec![e],
                ));
            } else {
                eprintln!("error: {e}");
            }
            return ExitCode::from(1);
        }
    };

    if as_json {
        let payload = AdaptersListReport {
            count: adapters.len(),
            adapters,
        };
        print_json(&JsonEnvelope::new(
            "adapters.list",
            true,
            payload,
            vec![],
            vec![],
        ));
    } else {
        println!("Loaded adapters ({}):", adapters.len());
        for adapter in &adapters {
            let origin = match &adapter.source_path {
                Some(path) => format!("{}: {path}", adapter.source.as_str()),
                None => adapter.source.as_str().to_string(),
            };
            let ver = if adapter.spec.version.is_empty() {
                String::new()
            } else {
                format!(" v{}", adapter.spec.version)
            };
            println!(
                "  - {} ({}{}) [{}]",
                adapter.spec.tool, adapter.spec.display_name, ver, origin
            );
        }
    }

    ExitCode::SUCCESS
}

fn run_adapters_show(cwd: &Path, tool: &str, as_json: bool) -> ExitCode {
    let adapters = match load_adapters_for_repo(cwd) {
        Ok(a) => a,
        Err(e) => {
            if as_json {
                print_json(&JsonEnvelope::new(
                    "adapters.show",
                    false,
                    Option::<LoadedAdapter>::None,
                    vec![],
                    vec![e],
                ));
            } else {
                eprintln!("error: {e}");
            }
            return ExitCode::from(1);
        }
    };

    let Some(adapter) = find_adapter(&adapters, tool) else {
        let msg = format!("unknown adapter '{tool}'");
        if as_json {
            print_json(&JsonEnvelope::new(
                "adapters.show",
                false,
                Option::<LoadedAdapter>::None,
                vec![],
                vec![msg],
            ));
        } else {
            eprintln!("error: {msg}");
        }
        return ExitCode::from(1);
    };

    if as_json {
        print_json(&JsonEnvelope::new(
            "adapters.show",
            true,
            Some(adapter),
            vec![],
            vec![],
        ));
    } else {
        println!("Tool:          {}", adapter.spec.tool);
        println!("ID:            {}", adapter.spec.id);
        println!("Display Name:  {}", adapter.spec.display_name);
        if !adapter.spec.version.is_empty() {
            println!("Version:       {}", adapter.spec.version);
        }
        match &adapter.source_path {
            Some(path) => println!("Source:        {} ({path})", adapter.source.as_str()),
            None => println!("Source:        {}", adapter.source.as_str()),
        }
        if !adapter.spec.source_url.is_empty() {
            println!("Source URL:    {}", adapter.spec.source_url);
        }
        println!(
            "Author Regex:  {}",
            adapter.spec.author_pattern.as_deref().unwrap_or("(none)")
        );
        println!(
            "Trailer Regex: {}",
            adapter.spec.trailer_pattern.as_deref().unwrap_or("(none)")
        );
        println!(
            "Body Regex:    {}",
            adapter.spec.body_pattern.as_deref().unwrap_or("(none)")
        );
        if !adapter.spec.config_paths.is_empty() {
            println!("Config Paths:  {}", adapter.spec.config_paths.join(", "));
        }
        if !adapter.spec.disable_instructions.is_empty() {
            println!("Disable Guide: {}", adapter.spec.disable_instructions);
        }
        if !adapter.spec.disable_snippet.is_empty() {
            println!(
                "Disable Snippet:\n{}",
                adapter.spec.disable_snippet.trim_end()
            );
        }
    }

    ExitCode::SUCCESS
}

pub fn cmd_audit(args: &[String]) -> ExitCode {
    let cwd = current_dir_or_dot();
    let as_json = has_flag(args, "--json");
    let mut limit: Option<usize> = None;
    let mut export_path: Option<PathBuf> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => i += 1,
            "--limit" => {
                let Some(val) = args.get(i + 1) else {
                    return emit_audit_error(
                        as_json,
                        limit,
                        "--limit requires a non-negative integer".to_string(),
                        ExitCode::from(2),
                    );
                };
                match val.parse::<usize>() {
                    Ok(n) => limit = Some(n),
                    Err(_) => {
                        return emit_audit_error(
                            as_json,
                            limit,
                            format!(
                                "invalid --limit value '{val}' (expected non-negative integer)"
                            ),
                            ExitCode::from(2),
                        );
                    }
                }
                i += 2;
            }
            "--export" => {
                let Some(val) = args.get(i + 1) else {
                    return emit_audit_error(
                        as_json,
                        limit,
                        "--export requires a file path".to_string(),
                        ExitCode::from(2),
                    );
                };
                export_path = Some(PathBuf::from(val));
                i += 2;
            }
            other => {
                return emit_audit_error(
                    as_json,
                    limit,
                    format!("unknown argument '{other}' for `audit`"),
                    ExitCode::from(2),
                );
            }
        }
    }

    let cfg = match resolve_effective_config(&cwd, None) {
        Ok(c) => c,
        Err(e) => return emit_audit_error(as_json, limit, e, ExitCode::from(1)),
    };

    let mut warnings = cfg.warnings.clone();
    let entries = if let Some(ref path) = cfg.audit_log_path {
        match read_audit_entries(path, limit) {
            Ok(list) => list,
            Err(e) => return emit_audit_error(as_json, limit, e, ExitCode::from(1)),
        }
    } else {
        warnings.push(
            "No repository or audit log path resolved; run inside a Git repo or set OWNCOMMIT_AUDIT_LOG."
                .to_string(),
        );
        Vec::new()
    };

    let mut report = AuditReport {
        audit_enabled: cfg.audit_enabled,
        log_path: cfg
            .audit_log_path
            .as_ref()
            .map(|p| p.to_string_lossy().to_string()),
        limit,
        count: entries.len(),
        exported_to: export_path
            .as_ref()
            .map(|p| p.to_string_lossy().to_string()),
        entries,
    };

    if let Some(ref out_path) = export_path
        && let Err(e) = export_audit_report(out_path, &report)
    {
        report.exported_to = None;
        return emit_audit_error(as_json, limit, e, ExitCode::from(1));
    }

    if as_json {
        print_json(&JsonEnvelope::new("audit", true, report, warnings, vec![]));
    } else {
        println!(
            "Audit log: {} (enabled: {})",
            report.log_path.as_deref().unwrap_or("(none)"),
            report.audit_enabled
        );
        if report.entries.is_empty() {
            println!("No audit entries recorded.");
        } else {
            for e in &report.entries {
                let tools = if e.tools.is_empty() {
                    "-".to_string()
                } else {
                    e.tools.join(",")
                };
                let rules = if e.matched_rules.is_empty() {
                    "-".to_string()
                } else {
                    e.matched_rules.join(",")
                };
                let commit_ref = e.commit_ref.as_deref().unwrap_or("-");
                println!(
                    "{} | stage={} | policy={} | action={} | r2={} | tools={} | rules={} | ref={}",
                    e.timestamp_utc,
                    e.stage,
                    e.policy,
                    action_label(e.action),
                    e.r2_author_violation,
                    tools,
                    rules,
                    commit_ref
                );
            }
        }
        if let Some(ref exported) = report.exported_to {
            println!("Exported {} audit entry(ies) to {exported}.", report.count);
        }
        for w in warnings {
            eprintln!("warning: {w}");
        }
    }

    ExitCode::SUCCESS
}

fn emit_audit_error(as_json: bool, limit: Option<usize>, msg: String, code: ExitCode) -> ExitCode {
    if as_json {
        print_json(&JsonEnvelope::new(
            "audit",
            false,
            AuditReport::empty(limit),
            vec![],
            vec![msg],
        ));
    } else {
        eprintln!("error: {msg}");
    }
    code
}

fn export_audit_report(path: &Path, report: &AuditReport) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|e| {
            format!(
                "failed to create export directory {}: {e}",
                parent.display()
            )
        })?;
    }

    let is_jsonl = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("jsonl") || e.eq_ignore_ascii_case("log"));

    let content = if is_jsonl {
        let mut buf = String::new();
        for entry in &report.entries {
            let line = serde_json::to_string(entry)
                .map_err(|e| format!("failed to serialize audit entry: {e}"))?;
            buf.push_str(&line);
            buf.push('\n');
        }
        buf
    } else {
        let mut body = serde_json::to_string_pretty(report)
            .map_err(|e| format!("failed to serialize audit export: {e}"))?;
        body.push('\n');
        body
    };

    fs::write(path, content)
        .map_err(|e| format!("failed to write audit export {}: {e}", path.display()))
}

fn try_record_audit(
    cfg: &owncommit_core::EffectiveConfig,
    stage: &str,
    commit_ref: Option<String>,
    report: &CheckReport,
    in_hook: bool,
) -> Result<(), String> {
    if !cfg.audit_enabled {
        return Ok(());
    }
    let Some(ref log_path) = cfg.audit_log_path else {
        return Ok(());
    };
    let entry = AuditEntry::from_report(stage, commit_ref, report);
    if let Err(err) = append_audit_entry(log_path, &entry) {
        if in_hook {
            // NFR-02: Never block commits or pushes due to audit log I/O issues inside Git hooks.
            eprintln!("owncommit warning (audit fail-open): {err}");
            return Ok(());
        }
        return Err(err);
    }
    Ok(())
}

const fn action_label(action: DecisionAction) -> &'static str {
    match action {
        DecisionAction::Unchanged => "unchanged",
        DecisionAction::Modified => "modified",
        DecisionAction::Warned => "warned",
        DecisionAction::Blocked => "blocked",
    }
}

#[derive(Debug, Serialize)]
struct HistoryBackupsReport {
    backups_dir: Option<String>,
    count: usize,
    backups: Vec<HistoryBackupInfo>,
}

struct ParsedHistoryTargetArgs {
    scope: HistoryScope,
    policy: Option<PolicyMode>,
    confirmed: bool,
    as_json: bool,
    help: bool,
}

pub fn cmd_history(args: &[String]) -> ExitCode {
    match args.first().map(String::as_str) {
        None => {
            let as_json = has_flag(args, "--json");
            emit_history_error(
                "history",
                as_json,
                Option::<()>::None,
                "`history` requires a subcommand (preview | apply | backups | rollback). Run `owncommit history --help` for usage."
                    .to_string(),
                ExitCode::from(2),
            )
        }
        Some("-h") | Some("--help") => {
            print_history_help();
            ExitCode::SUCCESS
        }
        Some("preview") => cmd_history_preview(&args[1..]),
        Some("apply") => cmd_history_apply(&args[1..]),
        Some("backups") => cmd_history_backups(&args[1..]),
        Some("rollback") => cmd_history_rollback(&args[1..]),
        Some(other) => {
            let as_json = has_flag(args, "--json");
            emit_history_error(
                "history",
                as_json,
                Option::<()>::None,
                format!(
                    "unknown `history` subcommand '{other}' (expected: preview, apply, backups, rollback)"
                ),
                ExitCode::from(2),
            )
        }
    }
}

fn print_history_help() {
    println!(
        "owncommit history — Preview, apply, inspect backups, or roll back Git history rewrites\n\n\
         USAGE:\n  owncommit history <SUBCOMMAND> [OPTIONS]\n\n\
         SUBCOMMANDS:\n  \
           preview   Dry-run inspection of commits matching scope (--range | --branch | --all)\n  \
           apply     Rewrite matching commits after creating a verified bundle backup (--confirm | --yes)\n  \
           backups   List available backup manifests for this repository\n  \
           rollback  Restore repository refs, HEAD, and worktree from a backup (<backup-id> | --latest)\n\n\
         COMMON OPTIONS:\n  \
           --range <rev>     Target revision range (e.g., origin/main..HEAD or HEAD~3..HEAD)\n  \
           --branch <name>   Target a specific branch\n  \
           --all             Target all local branches, tags, and HEAD\n  \
           --policy <mode>   Override active policy (clean-disclose | clean | warn | block)\n  \
           --confirm, --yes  Explicitly confirm destructive history apply or rollback\n  \
           --json            Emit versioned JSON envelope (schema_version: 1.0)\n  \
           -h, --help        Show this help"
    );
}

fn cmd_history_preview(args: &[String]) -> ExitCode {
    let cwd = current_dir_or_dot();
    let parsed = match parse_history_target_args(args, "preview", false) {
        Ok(p) => p,
        Err((as_json, msg)) => {
            return emit_history_error(
                "history.preview",
                as_json,
                empty_history_preview_report(),
                msg,
                ExitCode::from(2),
            );
        }
    };
    if parsed.help {
        print_history_help();
        return ExitCode::SUCCESS;
    }

    let cfg = match resolve_effective_config(&cwd, parsed.policy) {
        Ok(c) => c,
        Err(e) => {
            return emit_history_error(
                "history.preview",
                parsed.as_json,
                empty_history_preview_report(),
                e,
                ExitCode::from(1),
            );
        }
    };

    let res = match preview_history(&cwd, &cfg, &parsed.scope) {
        Ok(r) => r,
        Err(e) => {
            return emit_history_error(
                "history.preview",
                parsed.as_json,
                empty_history_preview_report(),
                e,
                ExitCode::from(1),
            );
        }
    };

    if parsed.as_json {
        print_json(&JsonEnvelope::new(
            "history.preview",
            true,
            &res.report,
            res.warnings,
            vec![],
        ));
    } else {
        print_human_history_preview(&res.report, cfg.policy, &res.warnings);
    }

    ExitCode::SUCCESS
}

fn cmd_history_apply(args: &[String]) -> ExitCode {
    let cwd = current_dir_or_dot();
    let parsed = match parse_history_target_args(args, "apply", true) {
        Ok(p) => p,
        Err((as_json, msg)) => {
            return emit_history_error(
                "history.apply",
                as_json,
                empty_history_apply_report(),
                msg,
                ExitCode::from(2),
            );
        }
    };
    if parsed.help {
        print_history_help();
        return ExitCode::SUCCESS;
    }

    if !parsed.confirmed {
        return emit_history_error(
            "history.apply",
            parsed.as_json,
            empty_history_apply_report(),
            "refusing to rewrite Git history without explicit confirmation; run `owncommit history preview` first to review affected commits, then pass `--confirm` (or `--yes`)."
                .to_string(),
            ExitCode::from(2),
        );
    }

    let cfg = match resolve_effective_config(&cwd, parsed.policy) {
        Ok(c) => c,
        Err(e) => {
            return emit_history_error(
                "history.apply",
                parsed.as_json,
                empty_history_apply_report(),
                e,
                ExitCode::from(1),
            );
        }
    };

    let mut res = match apply_history(
        &cwd,
        &cfg,
        &HistoryApplyOptions {
            scope: parsed.scope,
            confirmed: true,
        },
    ) {
        Ok(r) => r,
        Err(e) => {
            return emit_history_error(
                "history.apply",
                parsed.as_json,
                empty_history_apply_report(),
                e,
                ExitCode::from(1),
            );
        }
    };

    record_history_apply_audit(&cwd, &cfg, &res.report, &mut res.warnings);

    if parsed.as_json {
        print_json(&JsonEnvelope::new(
            "history.apply",
            true,
            &res.report,
            res.warnings,
            vec![],
        ));
    } else {
        print_human_history_apply(&res.report, cfg.policy, &res.warnings);
    }

    ExitCode::SUCCESS
}

fn cmd_history_backups(args: &[String]) -> ExitCode {
    let cwd = current_dir_or_dot();
    let as_json = has_flag(args, "--json");

    for arg in args {
        match arg.as_str() {
            "--json" => {}
            "-h" | "--help" => {
                print_history_help();
                return ExitCode::SUCCESS;
            }
            other => {
                return emit_history_error(
                    "history.backups",
                    as_json,
                    empty_history_backups_report(),
                    format!("unknown argument '{other}' for `history backups`"),
                    ExitCode::from(2),
                );
            }
        }
    }

    let dir = match backups_dir(&cwd) {
        Ok(d) => d,
        Err(e) => {
            return emit_history_error(
                "history.backups",
                as_json,
                empty_history_backups_report(),
                e,
                ExitCode::from(1),
            );
        }
    };

    let backups = match list_backups(&cwd) {
        Ok(b) => b,
        Err(e) => {
            return emit_history_error(
                "history.backups",
                as_json,
                empty_history_backups_report(),
                e,
                ExitCode::from(1),
            );
        }
    };

    let report = HistoryBackupsReport {
        backups_dir: Some(dir.to_string_lossy().to_string()),
        count: backups.len(),
        backups,
    };

    if as_json {
        print_json(&JsonEnvelope::new(
            "history.backups",
            true,
            &report,
            vec![],
            vec![],
        ));
    } else {
        println!(
            "Backups directory: {}",
            report.backups_dir.as_deref().unwrap_or("(none)")
        );
        if report.backups.is_empty() {
            println!("No history backups found.");
        } else {
            println!("Available backups ({}):", report.count);
            for b in &report.backups {
                let head_ref = b.head_ref.as_deref().unwrap_or("detached");
                let head_sha = b
                    .head_sha
                    .as_deref()
                    .map(|s| &s[..s.len().min(12)])
                    .unwrap_or("-");
                println!(
                    "  - {} | {} | head={} ({}) | refs={} | mapped_shas={}",
                    b.backup_id,
                    b.created_at_utc,
                    head_ref,
                    head_sha,
                    b.refs.len(),
                    b.sha_mappings.len()
                );
            }
            println!(
                "\nTo restore a backup: owncommit history rollback <backup-id> --confirm (or --latest --confirm)"
            );
        }
    }

    ExitCode::SUCCESS
}

fn cmd_history_rollback(args: &[String]) -> ExitCode {
    let cwd = current_dir_or_dot();
    let as_json = has_flag(args, "--json");
    let mut latest = false;
    let mut confirmed = false;
    let mut backup_id: Option<String> = None;

    for arg in args {
        match arg.as_str() {
            "--json" => {}
            "-h" | "--help" => {
                print_history_help();
                return ExitCode::SUCCESS;
            }
            "--latest" => latest = true,
            "--confirm" | "--yes" => confirmed = true,
            other if other.starts_with('-') => {
                return emit_history_error(
                    "history.rollback",
                    as_json,
                    empty_history_rollback_report(),
                    format!("unknown flag '{other}' for `history rollback`"),
                    ExitCode::from(2),
                );
            }
            positional => {
                if backup_id.is_some() {
                    return emit_history_error(
                        "history.rollback",
                        as_json,
                        empty_history_rollback_report(),
                        format!(
                            "unexpected extra argument '{positional}' for `history rollback` (expected a single <backup-id>)"
                        ),
                        ExitCode::from(2),
                    );
                }
                backup_id = Some(positional.to_string());
            }
        }
    }

    if latest && backup_id.is_some() {
        return emit_history_error(
            "history.rollback",
            as_json,
            empty_history_rollback_report(),
            "cannot specify both <backup-id> and --latest".to_string(),
            ExitCode::from(2),
        );
    }

    if !latest && backup_id.is_none() {
        return emit_history_error(
            "history.rollback",
            as_json,
            empty_history_rollback_report(),
            "specify a <backup-id> or --latest (run `owncommit history backups` to inspect available backups)"
                .to_string(),
            ExitCode::from(2),
        );
    }

    if !confirmed {
        return emit_history_error(
            "history.rollback",
            as_json,
            empty_history_rollback_report(),
            "refusing to roll back Git refs without explicit confirmation; run `owncommit history backups` to verify the target backup and re-run with `--confirm` (or `--yes`)."
                .to_string(),
            ExitCode::from(2),
        );
    }

    let target_id = if latest {
        let backups = match list_backups(&cwd) {
            Ok(b) => b,
            Err(e) => {
                return emit_history_error(
                    "history.rollback",
                    as_json,
                    empty_history_rollback_report(),
                    e,
                    ExitCode::from(1),
                );
            }
        };
        let Some(first) = backups.into_iter().next() else {
            return emit_history_error(
                "history.rollback",
                as_json,
                empty_history_rollback_report(),
                "no history backups found; nothing to roll back".to_string(),
                ExitCode::from(1),
            );
        };
        first.backup_id
    } else {
        backup_id.unwrap_or_default()
    };

    let report = match rollback_backup(&cwd, &target_id) {
        Ok(r) => r,
        Err(e) => {
            return emit_history_error(
                "history.rollback",
                as_json,
                empty_history_rollback_report(),
                e,
                ExitCode::from(1),
            );
        }
    };

    let mut warnings = Vec::new();
    record_history_rollback_audit(&cwd, &report.backup_id, &mut warnings);

    if as_json {
        print_json(&JsonEnvelope::new(
            "history.rollback",
            true,
            &report,
            warnings,
            vec![],
        ));
    } else {
        println!("Rolled back repository to backup '{}'.", report.backup_id);
        println!(
            "Restored HEAD: {} ({})",
            report.restored_head_ref.as_deref().unwrap_or("detached"),
            report.restored_head_sha.as_deref().unwrap_or("-")
        );
        println!("Restored refs: {}", report.restored_refs_count);
        if !report.deleted_refs.is_empty() {
            println!(
                "Deleted post-backup ref(s) ({}): {}",
                report.deleted_refs.len(),
                report.deleted_refs.join(", ")
            );
        }
        for w in warnings {
            eprintln!("warning: {w}");
        }
    }

    ExitCode::SUCCESS
}

fn parse_history_target_args(
    args: &[String],
    subcommand: &str,
    allow_confirm: bool,
) -> Result<ParsedHistoryTargetArgs, (bool, String)> {
    let as_json = has_flag(args, "--json");
    let mut scope: Option<HistoryScope> = None;
    let mut policy: Option<PolicyMode> = None;
    let mut confirmed = false;

    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "-h" | "--help" => {
                return Ok(ParsedHistoryTargetArgs {
                    scope: HistoryScope::Default,
                    policy: None,
                    confirmed: false,
                    as_json,
                    help: true,
                });
            }
            "--json" => i += 1,
            "--confirm" | "--yes" if allow_confirm => {
                confirmed = true;
                i += 1;
            }
            "--all" => {
                set_exclusive_scope(&mut scope, HistoryScope::All, as_json)?;
                i += 1;
            }
            "--range" => {
                let Some(val) = args.get(i + 1) else {
                    return Err((as_json, "--range requires a revision range".to_string()));
                };
                set_exclusive_scope(&mut scope, HistoryScope::Range(val.clone()), as_json)?;
                i += 2;
            }
            _ if arg.starts_with("--range=") => {
                let val = &arg["--range=".len()..];
                set_exclusive_scope(&mut scope, HistoryScope::Range(val.to_string()), as_json)?;
                i += 1;
            }
            "--branch" => {
                let Some(val) = args.get(i + 1) else {
                    return Err((as_json, "--branch requires a branch name".to_string()));
                };
                set_exclusive_scope(&mut scope, HistoryScope::Branch(val.clone()), as_json)?;
                i += 2;
            }
            _ if arg.starts_with("--branch=") => {
                let val = &arg["--branch=".len()..];
                set_exclusive_scope(&mut scope, HistoryScope::Branch(val.to_string()), as_json)?;
                i += 1;
            }
            "--policy" => {
                let Some(val) = args.get(i + 1) else {
                    return Err((as_json, "--policy requires a policy name".to_string()));
                };
                policy = Some(PolicyMode::from_str(val).map_err(|e| (as_json, e))?);
                i += 2;
            }
            _ if arg.starts_with("--policy=") => {
                let val = &arg["--policy=".len()..];
                policy = Some(PolicyMode::from_str(val).map_err(|e| (as_json, e))?);
                i += 1;
            }
            other => {
                return Err((
                    as_json,
                    format!("unknown argument '{other}' for `history {subcommand}`"),
                ));
            }
        }
    }

    Ok(ParsedHistoryTargetArgs {
        scope: scope.unwrap_or(HistoryScope::Default),
        policy,
        confirmed,
        as_json,
        help: false,
    })
}

fn set_exclusive_scope(
    slot: &mut Option<HistoryScope>,
    next: HistoryScope,
    as_json: bool,
) -> Result<(), (bool, String)> {
    if slot.is_some() {
        return Err((
            as_json,
            "--range, --branch, and --all are mutually exclusive".to_string(),
        ));
    }
    *slot = Some(next);
    Ok(())
}

fn print_human_history_preview(
    report: &HistoryPreviewReport,
    policy: PolicyMode,
    warnings: &[String],
) {
    println!(
        "History Preview (range: {}, policy: {})",
        report.range, policy
    );
    println!(
        "Scanned {} commit(s); {} affected ({} signed).",
        report.total_commits_scanned, report.affected_commits_count, report.signed_commits_affected
    );
    if report.commits.is_empty() {
        println!("No commits need attribution cleanup.");
    } else {
        for c in &report.commits {
            let short_sha = &c.sha[..c.sha.len().min(8)];
            let signed_badge = if c.is_signed {
                " [SIGNED - signature will be invalidated]"
            } else {
                ""
            };
            println!("  - {short_sha}{signed_badge}");
            if let Some(new_author) = &c.new_author {
                println!("    author: {} -> {}", c.old_author, new_author);
            } else {
                println!("    author: {} (unchanged)", c.old_author);
            }
            for t in &c.removed_trailers {
                println!("    - remove: {t}");
            }
            for t in &c.added_trailers {
                println!("    + add:    {t}");
            }
        }
        println!(
            "\nDry-run only; no changes made. Run `owncommit history apply ... --confirm` to rewrite history with an automatic backup."
        );
    }
    for w in warnings {
        eprintln!("warning: {w}");
    }
}

fn print_human_history_apply(report: &HistoryApplyReport, policy: PolicyMode, warnings: &[String]) {
    println!(
        "History Apply (range: {}, policy: {})",
        report.range, policy
    );
    println!(
        "Scanned {} commit(s); rewrote {} commit(s).",
        report.total_commits_scanned, report.rewritten_commits_count
    );
    if report.rewritten_commits_count == 0 {
        println!("Repository history is already clean; no backup or rewrite needed.");
    } else {
        if let Some(bid) = &report.backup_id {
            println!("Backup ID: {bid}");
        }
        if let Some(bpath) = &report.backup_bundle_path {
            println!("Bundle:    {bpath}");
        }
        if report.signed_commits_affected > 0 {
            println!(
                "Signed commits affected: {}",
                report.signed_commits_affected
            );
        }
        if let Some(hint) = &report.re_sign_hint {
            println!("Re-sign hint: {hint}");
        }
        if !report.sha_mappings.is_empty() {
            println!("SHA map summary ({}):", report.sha_mappings.len());
            for mapping in report.sha_mappings.iter().take(20) {
                println!("  {} -> {}", mapping.old_sha, mapping.new_sha);
            }
            if report.sha_mappings.len() > 20 {
                println!(
                    "  ... and {} more mapping(s) (run with --json or inspect backup manifest for full map)",
                    report.sha_mappings.len() - 20
                );
            }
        }
        if let Some(bid) = &report.backup_id {
            println!("To roll back: owncommit history rollback {bid} --confirm");
        }
    }
    for w in warnings {
        eprintln!("warning: {w}");
    }
}

fn record_history_apply_audit(
    cwd: &Path,
    cfg: &EffectiveConfig,
    report: &HistoryApplyReport,
    warnings: &mut Vec<String>,
) {
    if !cfg.audit_enabled {
        return;
    }
    let Some(ref log_path) = cfg.audit_log_path else {
        return;
    };

    let (r2_author_violation, matched_rules, tools) =
        collect_history_audit_metadata(cwd, cfg, &report.sha_mappings, warnings);

    let entry = AuditEntry {
        timestamp_utc: now_utc_rfc3339(),
        stage: "history.apply".to_string(),
        commit_ref: report.backup_id.clone(),
        policy: cfg.policy,
        action: if report.rewritten_commits_count > 0 {
            DecisionAction::Modified
        } else {
            DecisionAction::Unchanged
        },
        r2_author_violation,
        matched_rules,
        tools,
    };

    if let Err(err) = append_audit_entry(log_path, &entry) {
        warnings.push(format!("audit fail-open: {err}"));
    }
}

fn record_history_rollback_audit(cwd: &Path, backup_id: &str, warnings: &mut Vec<String>) {
    let cfg = match resolve_effective_config(cwd, None) {
        Ok(c) => c,
        Err(err) => {
            warnings.push(format!("audit fail-open: failed to resolve config: {err}"));
            return;
        }
    };
    warnings.extend(cfg.warnings.clone());
    if !cfg.audit_enabled {
        return;
    }
    let Some(ref log_path) = cfg.audit_log_path else {
        return;
    };

    let entry = AuditEntry {
        timestamp_utc: now_utc_rfc3339(),
        stage: "history.rollback".to_string(),
        commit_ref: Some(backup_id.to_string()),
        policy: cfg.policy,
        action: DecisionAction::Modified,
        r2_author_violation: false,
        matched_rules: Vec::new(),
        tools: Vec::new(),
    };

    if let Err(err) = append_audit_entry(log_path, &entry) {
        warnings.push(format!("audit fail-open: {err}"));
    }
}

fn collect_history_audit_metadata(
    cwd: &Path,
    cfg: &EffectiveConfig,
    sha_mappings: &[ShaMapping],
    warnings: &mut Vec<String>,
) -> (bool, Vec<String>, Vec<String>) {
    if sha_mappings.is_empty() {
        return (false, Vec::new(), Vec::new());
    }

    let mut r2_author_violation = false;
    let mut matched_rules = Vec::new();
    let mut tools = Vec::new();

    for chunk in sha_mappings.chunks(64) {
        let mut range_args = Vec::with_capacity(chunk.len() + 1);
        range_args.push("--no-walk");
        for m in chunk {
            range_args.push(m.old_sha.as_str());
        }
        match git::read_commits_in_range(cwd, &range_args) {
            Ok(commits) => {
                for c in commits {
                    let eval = evaluate_commit(
                        Some(&c.author),
                        Some(&c.committer),
                        &c.message,
                        cfg.policy,
                        &cfg.rules,
                    );
                    if eval.r2_author_violation {
                        r2_author_violation = true;
                    }
                    for finding in eval.findings {
                        if !matched_rules.contains(&finding.rule_id) {
                            matched_rules.push(finding.rule_id);
                        }
                        if !tools.contains(&finding.tool) {
                            tools.push(finding.tool);
                        }
                    }
                }
            }
            Err(err) => {
                warnings.push(format!(
                    "audit fail-open: failed to inspect rewritten commit metadata: {err}"
                ));
                break;
            }
        }
    }

    (r2_author_violation, matched_rules, tools)
}

fn emit_history_error<T: Serialize>(
    command: &str,
    as_json: bool,
    empty_data: T,
    msg: String,
    code: ExitCode,
) -> ExitCode {
    if as_json {
        print_json(&JsonEnvelope::new(
            command,
            false,
            empty_data,
            vec![],
            vec![msg],
        ));
    } else {
        eprintln!("error: {msg}");
    }
    code
}

fn empty_history_preview_report() -> HistoryPreviewReport {
    HistoryPreviewReport {
        range: String::new(),
        total_commits_scanned: 0,
        affected_commits_count: 0,
        signed_commits_affected: 0,
        commits: Vec::new(),
    }
}

fn empty_history_apply_report() -> HistoryApplyReport {
    HistoryApplyReport {
        range: String::new(),
        backup_id: None,
        backup_bundle_path: None,
        total_commits_scanned: 0,
        rewritten_commits_count: 0,
        signed_commits_affected: 0,
        sha_mappings: Vec::new(),
        re_sign_hint: None,
    }
}

fn empty_history_backups_report() -> HistoryBackupsReport {
    HistoryBackupsReport {
        backups_dir: None,
        count: 0,
        backups: Vec::new(),
    }
}

fn empty_history_rollback_report() -> HistoryRollbackReport {
    HistoryRollbackReport {
        backup_id: String::new(),
        restored_head_ref: None,
        restored_head_sha: None,
        restored_refs_count: 0,
        deleted_refs: Vec::new(),
    }
}

struct ParsedCiArgs {
    opts: CiOptions,
    policy: Option<PolicyMode>,
    github_annotations: bool,
    github_step_summary: bool,
    as_json: bool,
    help: bool,
}

pub fn cmd_ci(args: &[String]) -> ExitCode {
    let cwd = current_dir_or_dot();
    let parsed = match parse_ci_args(args) {
        Ok(p) => p,
        Err((as_json, msg)) => {
            return emit_ci_error(as_json, msg, ExitCode::from(2));
        }
    };

    if parsed.help {
        print_ci_help();
        return ExitCode::SUCCESS;
    }

    let cfg = match resolve_effective_config(&cwd, parsed.policy) {
        Ok(c) => c,
        Err(e) => return emit_ci_error(parsed.as_json, e, ExitCode::from(1)),
    };

    let mut result = match evaluate_ci(&cwd, &cfg, &parsed.opts) {
        Ok(r) => r,
        Err(e) => return emit_ci_error(parsed.as_json, e, ExitCode::from(1)),
    };

    let squash_warning_enabled = parsed
        .opts
        .squash_warning_override
        .unwrap_or(cfg.ci.squash_warning);

    let env_summary_path = env::var("GITHUB_STEP_SUMMARY")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    if let Some(summary_path) = env_summary_path {
        let md = render_step_summary(&result, squash_warning_enabled);
        if let Err(err) = write_step_summary(Path::new(&summary_path), &md) {
            result
                .warnings
                .push(format!("step summary write warning: {err}"));
        }
    } else if parsed.github_step_summary {
        result.warnings.push(
            "--github-step-summary requested, but GITHUB_STEP_SUMMARY environment variable is not set."
                .to_string(),
        );
    }

    if parsed.github_annotations {
        let annotations = render_github_annotations(&result, squash_warning_enabled);
        for line in annotations {
            if parsed.as_json {
                eprintln!("{line}");
            } else {
                println!("{line}");
            }
        }
    }

    if parsed.as_json {
        print_json(&JsonEnvelope::new(
            "ci",
            result.ok,
            &result.report,
            result.warnings,
            vec![],
        ));
    } else {
        print_human_ci_report(&result);
    }

    if result.ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

fn print_ci_help() {
    println!(
        "owncommit ci — Evaluate Pull Request commit range and PR metadata for AI attribution (`FR-13`)\n\n\
         USAGE:\n  owncommit ci [OPTIONS]\n\n\
         OPTIONS:\n  \
           --base <ref>                  Base ref or branch (auto-detects GITHUB_BASE_REF / origin/<base>)\n  \
           --head <ref>                  Head ref or commit SHA (auto-detects GITHUB_SHA / HEAD)\n  \
           --range <A..B>                Explicit Git revision range (cannot combine with --base/--head)\n  \
           --policy <mode>               Override policy (clean-disclose | clean | warn | block)\n  \
           --fail-on <mode>              Override CI fail mode (policy | any-finding | never)\n  \
           --pr-title <text>             PR title text to inspect alongside PR commits\n  \
           --pr-body <text>              PR description/body text to inspect\n  \
           --event-path <file>           GitHub pull_request JSON file (auto-detects GITHUB_EVENT_PATH)\n  \
           --check-pr-body               Enable PR title/body inspection (or --no-check-pr-body)\n  \
           --squash-warning              Enable R4 Squash Merge warning (or --no-squash-warning)\n  \
           --github-annotations          Emit GitHub Actions ::warning:: / ::error:: annotations\n  \
           --github-step-summary         Write Markdown summary to GITHUB_STEP_SUMMARY (auto when set)\n  \
           --json                        Emit versioned JSON envelope (schema_version: 1.0)\n  \
           -h, --help                    Show this help"
    );
}

fn parse_ci_args(args: &[String]) -> Result<ParsedCiArgs, (bool, String)> {
    let as_json = has_flag(args, "--json");
    let mut opts = CiOptions::default();
    let mut policy: Option<PolicyMode> = None;
    let mut github_annotations = false;
    let mut github_step_summary = false;

    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "-h" | "--help" => {
                return Ok(ParsedCiArgs {
                    opts,
                    policy,
                    github_annotations,
                    github_step_summary,
                    as_json,
                    help: true,
                });
            }
            "--json" => i += 1,
            "--github-annotations" => {
                github_annotations = true;
                i += 1;
            }
            "--github-step-summary" => {
                github_step_summary = true;
                i += 1;
            }
            "--check-pr-body" => {
                opts.check_pr_body_override = Some(true);
                i += 1;
            }
            "--no-check-pr-body" => {
                opts.check_pr_body_override = Some(false);
                i += 1;
            }
            _ if arg.starts_with("--check-pr-body=") => {
                let raw = &arg["--check-pr-body=".len()..];
                opts.check_pr_body_override =
                    Some(parse_bool_flag("--check-pr-body", raw, as_json)?);
                i += 1;
            }
            "--squash-warning" => {
                opts.squash_warning_override = Some(true);
                i += 1;
            }
            "--no-squash-warning" => {
                opts.squash_warning_override = Some(false);
                i += 1;
            }
            _ if arg.starts_with("--squash-warning=") => {
                let raw = &arg["--squash-warning=".len()..];
                opts.squash_warning_override =
                    Some(parse_bool_flag("--squash-warning", raw, as_json)?);
                i += 1;
            }
            "--base" => {
                let Some(v) = args.get(i + 1) else {
                    return Err((as_json, "--base requires a ref".to_string()));
                };
                opts.base_ref = Some(v.clone());
                i += 2;
            }
            _ if arg.starts_with("--base=") => {
                opts.base_ref = Some(arg["--base=".len()..].to_string());
                i += 1;
            }
            "--head" => {
                let Some(v) = args.get(i + 1) else {
                    return Err((as_json, "--head requires a ref".to_string()));
                };
                opts.head_ref = Some(v.clone());
                i += 2;
            }
            _ if arg.starts_with("--head=") => {
                opts.head_ref = Some(arg["--head=".len()..].to_string());
                i += 1;
            }
            "--range" => {
                let Some(v) = args.get(i + 1) else {
                    return Err((as_json, "--range requires a revision range".to_string()));
                };
                opts.range = Some(v.clone());
                i += 2;
            }
            _ if arg.starts_with("--range=") => {
                opts.range = Some(arg["--range=".len()..].to_string());
                i += 1;
            }
            "--policy" => {
                let Some(v) = args.get(i + 1) else {
                    return Err((as_json, "--policy requires a policy name".to_string()));
                };
                policy = Some(PolicyMode::from_str(v).map_err(|e| (as_json, e))?);
                i += 2;
            }
            _ if arg.starts_with("--policy=") => {
                let v = &arg["--policy=".len()..];
                policy = Some(PolicyMode::from_str(v).map_err(|e| (as_json, e))?);
                i += 1;
            }
            "--fail-on" => {
                let Some(v) = args.get(i + 1) else {
                    return Err((
                        as_json,
                        "--fail-on requires policy | any-finding | never".to_string(),
                    ));
                };
                opts.fail_on_override = Some(CiFailMode::from_str(v).map_err(|e| (as_json, e))?);
                i += 2;
            }
            _ if arg.starts_with("--fail-on=") => {
                let v = &arg["--fail-on=".len()..];
                opts.fail_on_override = Some(CiFailMode::from_str(v).map_err(|e| (as_json, e))?);
                i += 1;
            }
            "--pr-title" => {
                let Some(v) = args.get(i + 1) else {
                    return Err((as_json, "--pr-title requires text".to_string()));
                };
                opts.pr_title = Some(v.clone());
                i += 2;
            }
            _ if arg.starts_with("--pr-title=") => {
                opts.pr_title = Some(arg["--pr-title=".len()..].to_string());
                i += 1;
            }
            "--pr-body" => {
                let Some(v) = args.get(i + 1) else {
                    return Err((as_json, "--pr-body requires text".to_string()));
                };
                opts.pr_body = Some(v.clone());
                i += 2;
            }
            _ if arg.starts_with("--pr-body=") => {
                opts.pr_body = Some(arg["--pr-body=".len()..].to_string());
                i += 1;
            }
            "--event-path" => {
                let Some(v) = args.get(i + 1) else {
                    return Err((as_json, "--event-path requires a file path".to_string()));
                };
                opts.event_path = Some(PathBuf::from(v));
                i += 2;
            }
            _ if arg.starts_with("--event-path=") => {
                opts.event_path = Some(PathBuf::from(&arg["--event-path=".len()..]));
                i += 1;
            }
            other => {
                return Err((as_json, format!("unknown argument '{other}' for `ci`")));
            }
        }
    }

    Ok(ParsedCiArgs {
        opts,
        policy,
        github_annotations,
        github_step_summary,
        as_json,
        help: false,
    })
}

fn parse_bool_flag(flag: &str, raw: &str, as_json: bool) -> Result<bool, (bool, String)> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" => Ok(true),
        "false" | "0" | "no" => Ok(false),
        other => Err((
            as_json,
            format!("invalid boolean '{other}' for {flag} (expected true or false)"),
        )),
    }
}

fn print_human_ci_report(result: &CiEvaluationResult) {
    let report = &result.report;
    println!(
        "OwnCommit CI Check: {} (range: {}, policy: {}, fail-on: {})",
        if result.ok { "PASS" } else { "FAIL" },
        report.range,
        report.policy,
        report.fail_on
    );
    println!(
        "Scanned {} commit(s); {} affected ({} finding(s), R2 violations: {}).",
        report.commits_scanned,
        report.affected_commits_count,
        report.findings_count,
        report.r2_violations_count
    );

    if report.affected_commits.is_empty() && report.pr_body_findings.is_empty() {
        println!("No AI attribution issues found.");
    } else {
        for item in &report.affected_commits {
            let short_sha = &item.sha[..item.sha.len().min(8)];
            let tools = item
                .findings
                .iter()
                .map(|f| f.tool.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            println!(
                "  - {} ({}) [{}] -> {} finding(s): {}",
                short_sha,
                item.author,
                action_label(item.action),
                item.findings.len(),
                tools
            );
            for f in &item.findings {
                println!(
                    "      * [{:?}/{:?}] {} ({})",
                    f.vector, f.location, f.tool, f.rule_id
                );
            }
        }
        if !report.pr_body_findings.is_empty() {
            println!(
                "  - PR title/body: {} finding(s)",
                report.pr_body_findings.len()
            );
            for f in &report.pr_body_findings {
                println!(
                    "      * [{:?}/{:?}] {} ({})",
                    f.vector, f.location, f.tool, f.rule_id
                );
            }
        }
    }

    for w in &result.warnings {
        eprintln!("warning: {w}");
    }
}

fn emit_ci_error(as_json: bool, msg: String, code: ExitCode) -> ExitCode {
    if as_json {
        let empty = CiReport {
            range: String::new(),
            policy: PolicyMode::CleanDisclose,
            fail_on: CiFailMode::Policy,
            commits_scanned: 0,
            affected_commits_count: 0,
            findings_count: 0,
            r2_violations_count: 0,
            squash_merge_risk: false,
            pr_body_checked: true,
            pr_body_findings: Vec::new(),
            affected_commits: Vec::new(),
        };
        print_json(&JsonEnvelope::new("ci", false, empty, vec![], vec![msg]));
    } else {
        eprintln!("error: {msg}");
    }
    code
}
