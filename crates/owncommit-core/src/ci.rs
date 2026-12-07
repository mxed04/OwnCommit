use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::config::EffectiveConfig;
use crate::git;
use crate::model::{
    CiCommitItem, CiFailMode, CiReport, DecisionAction, EntryVector, Finding, FindingLocation,
    PolicyMode,
};
use crate::policy::evaluate_commit;

/// Metadata extracted from a GitHub Actions `pull_request` event JSON payload (`GITHUB_EVENT_PATH`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PrEventMetadata {
    pub title: Option<String>,
    pub body: Option<String>,
    pub base_ref: Option<String>,
    pub base_sha: Option<String>,
    pub head_sha: Option<String>,
}

/// Options controlling CI / Pull Request evaluation (`owncommit ci`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CiOptions {
    pub base_ref: Option<String>,
    pub head_ref: Option<String>,
    pub range: Option<String>,
    pub fail_on_override: Option<CiFailMode>,
    pub check_pr_body_override: Option<bool>,
    pub squash_warning_override: Option<bool>,
    pub pr_title: Option<String>,
    pub pr_body: Option<String>,
    pub event_path: Option<PathBuf>,
}

/// Result returned by [`evaluate_ci`], separating pass/fail verdict and warnings from [`CiReport`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CiEvaluationResult {
    pub ok: bool,
    pub report: CiReport,
    pub warnings: Vec<String>,
}

/// Evaluates a Pull Request commit range (plus optional PR title/body metadata) for CI guardrails (`FR-13`, `FR-15`, `R4`).
pub fn evaluate_ci(
    cwd: &Path,
    cfg: &EffectiveConfig,
    opts: &CiOptions,
) -> Result<CiEvaluationResult, String> {
    if git::repo_root(cwd).is_none() {
        return Err("not inside a Git repository".to_string());
    }

    let event_meta = load_pr_event_if_configured(opts.event_path.as_deref())?;
    let (range_label, git_log_args) = resolve_ci_range(cwd, opts, &event_meta)?;

    let log_arg_refs: Vec<&str> = git_log_args.iter().map(String::as_str).collect();
    let commits = git::read_commits_in_range(cwd, &log_arg_refs)?;
    let commits_scanned = commits.len();

    let fail_on = opts.fail_on_override.unwrap_or(cfg.ci.fail_on);
    let check_pr_body = opts.check_pr_body_override.unwrap_or(cfg.ci.check_pr_body);
    let squash_warning = opts
        .squash_warning_override
        .unwrap_or(cfg.ci.squash_warning);

    let mut affected_commits = Vec::new();
    let mut findings_count = 0usize;
    let mut r2_violations_count = 0usize;
    let mut r1_coauthor_commits = 0usize;

    for commit in commits {
        let eval = evaluate_commit(
            Some(&commit.author),
            Some(&commit.committer),
            &commit.message,
            cfg.policy,
            &cfg.rules,
        );
        if eval.findings.is_empty() {
            continue;
        }

        let has_ai_coauthor = eval.findings.iter().any(|f| f.vector == EntryVector::R1);
        if has_ai_coauthor {
            r1_coauthor_commits += 1;
        }
        if eval.r2_author_violation {
            r2_violations_count += 1;
        }
        findings_count += eval.findings.len();

        affected_commits.push(CiCommitItem {
            sha: commit.sha,
            author: commit.author,
            action: eval.action,
            r2_author_violation: eval.r2_author_violation,
            has_ai_coauthor,
            findings: eval.findings,
        });
    }

    let pr_body_findings = if check_pr_body {
        let title = opts.pr_title.as_deref().or(event_meta.title.as_deref());
        let body = opts.pr_body.as_deref().or(event_meta.body.as_deref());
        inspect_pr_metadata(title, body, cfg)
    } else {
        Vec::new()
    };
    findings_count += pr_body_findings.len();

    let affected_commits_count = affected_commits.len();
    let squash_merge_risk = r1_coauthor_commits > 0;

    let policy_blocked = affected_commits
        .iter()
        .any(|item| item.action == DecisionAction::Blocked)
        || (cfg.policy == PolicyMode::Block && !pr_body_findings.is_empty());

    let ok = match fail_on {
        CiFailMode::Policy => !policy_blocked,
        CiFailMode::AnyFinding => findings_count == 0,
        CiFailMode::Never => true,
    };

    let mut warnings = cfg.warnings.clone();
    if squash_merge_risk && squash_warning {
        warnings.push(format!(
            "R4 Squash Merge risk: {r1_coauthor_commits} PR commit(s) contain AI 'Co-authored-by:' trailer(s). GitHub Squash Merge aggregates commit trailers into the squash commit message — remove AI 'Co-authored-by:' lines before confirming Squash Merge, or rewrite PR commits with `owncommit history apply`."
        ));
    }
    if !pr_body_findings.is_empty() {
        let tools = collect_unique_tools(&pr_body_findings).join(", ");
        warnings.push(format!(
            "PR title/body contains {} AI attribution footprint(s) ({tools}).",
            pr_body_findings.len()
        ));
    }
    if affected_commits_count > 0 && ok {
        warnings.push(format!(
            "Detected {affected_commits_count} PR commit(s) with AI attribution footprints (allowed under policy '{}' with fail-on '{}').",
            cfg.policy, fail_on
        ));
    }

    let report = CiReport {
        range: range_label,
        policy: cfg.policy,
        fail_on,
        commits_scanned,
        affected_commits_count,
        findings_count,
        r2_violations_count,
        squash_merge_risk,
        pr_body_checked: check_pr_body,
        pr_body_findings,
        affected_commits,
    };

    Ok(CiEvaluationResult {
        ok,
        report,
        warnings,
    })
}

/// Parses a GitHub `pull_request` event JSON file (`GITHUB_EVENT_PATH`).
pub fn read_pr_event_metadata(event_path: &Path) -> Result<PrEventMetadata, String> {
    let raw = fs::read_to_string(event_path).map_err(|e| {
        format!(
            "failed to read GitHub event file {}: {e}",
            event_path.display()
        )
    })?;
    let val: Value = serde_json::from_str(&raw).map_err(|e| {
        format!(
            "invalid JSON in GitHub event file {}: {e}",
            event_path.display()
        )
    })?;

    let Some(pr) = val.get("pull_request") else {
        return Ok(PrEventMetadata::default());
    };

    Ok(PrEventMetadata {
        title: non_empty_json_str(pr.get("title")),
        body: non_empty_json_str(pr.get("body")),
        base_ref: non_empty_json_str(pr.pointer("/base/ref")),
        base_sha: non_empty_json_str(pr.pointer("/base/sha")),
        head_sha: non_empty_json_str(pr.pointer("/head/sha")),
    })
}

/// Formats GitHub Actions workflow annotations (`::warning::` / `::error::`) for the CI evaluation.
pub fn render_github_annotations(
    result: &CiEvaluationResult,
    squash_warning_enabled: bool,
) -> Vec<String> {
    let mut lines = Vec::new();
    let report = &result.report;

    for item in &report.affected_commits {
        let is_blocking_commit = !result.ok
            && (report.fail_on == CiFailMode::AnyFinding || item.action == DecisionAction::Blocked);
        let level = if is_blocking_commit {
            "error"
        } else {
            "warning"
        };
        let title = if item.r2_author_violation {
            "OwnCommit R2 Author Violation"
        } else {
            "OwnCommit AI Attribution"
        };
        let short_sha = &item.sha[..item.sha.len().min(8)];
        let vectors = collect_unique_vectors(&item.findings).join("/");
        let tools = collect_unique_tools(&item.findings).join(", ");
        let rules = collect_unique_rules(&item.findings).join(", ");

        let msg = format!(
            "Commit {short_sha} ({}) has {} AI finding(s) [{vectors}] for [{tools}] (rules: {rules}). Run `owncommit history apply` locally or disable AI commit trailers.",
            item.author,
            item.findings.len()
        );
        lines.push(format!(
            "::{level} title={}::{}",
            escape_workflow_command_property(title),
            escape_workflow_command_data(&msg)
        ));
    }

    if report.squash_merge_risk && squash_warning_enabled {
        let msg = "PR commits contain AI 'Co-authored-by:' trailers (R4 Squash Merge risk). When squash-merging on GitHub, remove AI 'Co-authored-by:' lines from the squash commit message before confirming, or clean commits locally with `owncommit history apply`.";
        lines.push(format!(
            "::warning title={}::{}",
            escape_workflow_command_property("OwnCommit R4 Squash Merge Warning"),
            escape_workflow_command_data(msg)
        ));
    }

    if !report.pr_body_findings.is_empty() {
        let is_blocking_pr = !result.ok
            && (report.fail_on == CiFailMode::AnyFinding || report.policy == PolicyMode::Block);
        let level = if is_blocking_pr { "error" } else { "warning" };
        let tools = collect_unique_tools(&report.pr_body_findings).join(", ");
        let rules = collect_unique_rules(&report.pr_body_findings).join(", ");
        let msg = format!(
            "PR title/body contains {} AI attribution footprint(s) for [{tools}] (rules: {rules}).",
            report.pr_body_findings.len()
        );
        lines.push(format!(
            "::{level} title={}::{}",
            escape_workflow_command_property("OwnCommit PR Metadata Attribution"),
            escape_workflow_command_data(&msg)
        ));
    }

    lines
}

/// Renders a GitHub-Flavored Markdown report suitable for `GITHUB_STEP_SUMMARY`.
pub fn render_step_summary(result: &CiEvaluationResult, squash_warning_enabled: bool) -> String {
    let report = &result.report;
    let status_heading = if !result.ok {
        "## OwnCommit CI Check — Failed"
    } else if report.findings_count > 0 || (report.squash_merge_risk && squash_warning_enabled) {
        "## OwnCommit CI Check — Passed with Warnings"
    } else {
        "## OwnCommit CI Check — Passed"
    };

    let mut out = String::new();
    out.push_str(status_heading);
    out.push_str("\n\n");
    out.push_str(&format!("- **Range:** `{}`\n", report.range));
    out.push_str(&format!(
        "- **Policy:** `{}` (`fail-on`: `{}`)\n",
        report.policy, report.fail_on
    ));
    out.push_str(&format!(
        "- **Commits scanned:** {}\n",
        report.commits_scanned
    ));
    out.push_str(&format!(
        "- **Affected commits:** {}\n",
        report.affected_commits_count
    ));
    out.push_str(&format!(
        "- **Total findings:** {}\n",
        report.findings_count
    ));
    out.push_str(&format!(
        "- **R2 Author/Committer violations:** {}\n",
        report.r2_violations_count
    ));

    if report.squash_merge_risk && squash_warning_enabled {
        out.push_str("\n> [!WARNING]\n");
        out.push_str(
            "> **R4 Squash Merge Risk:** One or more PR commits contain AI `Co-authored-by:` trailers. ",
        );
        out.push_str(
            "GitHub's **Squash and merge** aggregates commit trailers into the final squash commit message by default. ",
        );
        out.push_str(
            "Remove AI `Co-authored-by:` lines from the squash commit message before confirming, or clean commits locally with `owncommit history apply`.\n",
        );
    }

    if !report.affected_commits.is_empty() {
        out.push_str("\n### Affected Commits\n\n");
        out.push_str("| Commit | Author | Action | Vectors | Tools | Rules |\n");
        out.push_str("| :--- | :--- | :--- | :--- | :--- | :--- |\n");
        for item in &report.affected_commits {
            let short_sha = &item.sha[..item.sha.len().min(8)];
            let vectors = collect_unique_vectors(&item.findings).join(", ");
            let tools = collect_unique_tools(&item.findings).join(", ");
            let rules = collect_unique_rules(&item.findings).join(", ");
            out.push_str(&format!(
                "| `{}` | {} | `{}` | `{}` | {} | {} |\n",
                escape_md_cell(short_sha),
                escape_md_cell(&item.author),
                action_label(item.action),
                escape_md_cell(&vectors),
                escape_md_cell(&tools),
                escape_md_cell(&rules),
            ));
        }
    }

    if !report.pr_body_findings.is_empty() {
        out.push_str("\n### PR Title / Body Findings\n\n");
        out.push_str("| Vector | Location | Tool | Rule |\n");
        out.push_str("| :--- | :--- | :--- | :--- |\n");
        for finding in &report.pr_body_findings {
            out.push_str(&format!(
                "| `{}` | `{}` | `{}` | `{}` |\n",
                vector_label(finding.vector),
                location_label(finding.location),
                escape_md_cell(&finding.tool),
                escape_md_cell(&finding.rule_id),
            ));
        }
    }

    if report.affected_commits.is_empty() && report.pr_body_findings.is_empty() {
        out.push_str("\nNo AI contributor attribution footprints detected in this PR.\n");
    }

    out
}

/// Appends Markdown Step Summary content to the given file path (`GITHUB_STEP_SUMMARY`).
pub fn write_step_summary(summary_path: &Path, markdown: &str) -> Result<(), String> {
    if let Some(parent) = summary_path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|e| {
            format!(
                "failed to create step summary directory {}: {e}",
                parent.display()
            )
        })?;
    }

    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(summary_path)
        .map_err(|e| {
            format!(
                "failed to open step summary file {}: {e}",
                summary_path.display()
            )
        })?;

    file.write_all(markdown.as_bytes()).map_err(|e| {
        format!(
            "failed to write step summary file {}: {e}",
            summary_path.display()
        )
    })?;
    if !markdown.ends_with('\n') {
        file.write_all(b"\n").map_err(|e| {
            format!(
                "failed to write step summary newline {}: {e}",
                summary_path.display()
            )
        })?;
    }
    Ok(())
}

fn load_pr_event_if_configured(explicit_path: Option<&Path>) -> Result<PrEventMetadata, String> {
    if let Some(path) = explicit_path {
        return read_pr_event_metadata(path);
    }
    if let Some(env_path) = env_non_empty("GITHUB_EVENT_PATH") {
        return read_pr_event_metadata(Path::new(&env_path));
    }
    Ok(PrEventMetadata::default())
}

fn resolve_ci_range(
    cwd: &Path,
    opts: &CiOptions,
    event_meta: &PrEventMetadata,
) -> Result<(String, Vec<String>), String> {
    if let Some(ref explicit_range) = opts.range {
        if opts.base_ref.is_some() || opts.head_ref.is_some() {
            return Err("cannot combine --range with --base or --head".to_string());
        }
        let trimmed = explicit_range.trim();
        if trimmed.is_empty() {
            return Err("--range cannot be empty".to_string());
        }
        return Ok((trimmed.to_string(), vec![trimmed.to_string()]));
    }

    let head_rev = resolve_head_rev(cwd, opts.head_ref.as_deref(), event_meta);

    let raw_base = opts
        .base_ref
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| env_non_empty("GITHUB_BASE_REF"))
        .or_else(|| event_meta.base_ref.clone())
        .or_else(|| event_meta.base_sha.clone());

    if let Some(base_candidate) = raw_base {
        let base_rev = resolve_base_rev(cwd, &base_candidate, event_meta.base_sha.as_deref())?;
        let range = format!("{base_rev}..{head_rev}");
        return Ok((range.clone(), vec!["--reverse".to_string(), range]));
    }

    if let Some(upstream) = git::upstream_ref(cwd) {
        let range = format!("{upstream}..{head_rev}");
        return Ok((range.clone(), vec!["--reverse".to_string(), range]));
    }

    let current_branch = git::head_short_branch(cwd);
    if current_branch.as_deref() != Some("main") {
        if git::resolve_commit_sha(cwd, "origin/main").is_some() {
            let range = format!("origin/main..{head_rev}");
            return Ok((range.clone(), vec!["--reverse".to_string(), range]));
        }
        if git::resolve_commit_sha(cwd, "main").is_some() {
            let range = format!("main..{head_rev}");
            return Ok((range.clone(), vec!["--reverse".to_string(), range]));
        }
    }

    if git::resolve_commit_sha(cwd, &head_rev).is_some() {
        return Ok((
            format!("{head_rev} (-n 1)"),
            vec!["-n".to_string(), "1".to_string(), head_rev],
        ));
    }

    Err(
        "could not resolve any commit range to scan; specify --base/--head or --range, or ensure the repository has commits"
            .to_string(),
    )
}

fn resolve_head_rev(
    cwd: &Path,
    explicit_head: Option<&str>,
    event_meta: &PrEventMetadata,
) -> String {
    if let Some(explicit) = explicit_head.map(str::trim).filter(|s| !s.is_empty()) {
        return explicit.to_string();
    }
    if let Some(sha) = env_non_empty("GITHUB_SHA")
        && git::resolve_commit_sha(cwd, &sha).is_some()
    {
        return sha;
    }
    if let Some(ref sha) = event_meta.head_sha
        && git::resolve_commit_sha(cwd, sha).is_some()
    {
        return sha.clone();
    }
    "HEAD".to_string()
}

fn resolve_base_rev(
    cwd: &Path,
    base_candidate: &str,
    fallback_sha: Option<&str>,
) -> Result<String, String> {
    if git::resolve_commit_sha(cwd, base_candidate).is_some() {
        return Ok(base_candidate.to_string());
    }
    if !base_candidate.starts_with("origin/") {
        let origin_candidate = format!("origin/{base_candidate}");
        if git::resolve_commit_sha(cwd, &origin_candidate).is_some() {
            return Ok(origin_candidate);
        }
    }
    if let Some(sha) = fallback_sha
        && git::resolve_commit_sha(cwd, sha).is_some()
    {
        return Ok(sha.to_string());
    }
    Err(format!(
        "unable to resolve base ref '{base_candidate}' (or 'origin/{base_candidate}'); ensure full Git history is fetched (`fetch-depth: 0`)"
    ))
}

fn inspect_pr_metadata(
    pr_title: Option<&str>,
    pr_body: Option<&str>,
    cfg: &EffectiveConfig,
) -> Vec<Finding> {
    let mut combined = String::new();
    if let Some(title) = pr_title.map(str::trim).filter(|s| !s.is_empty()) {
        combined.push_str(title);
    }
    if let Some(body) = pr_body
        && !body.trim().is_empty()
    {
        if !combined.is_empty() {
            combined.push('\n');
        }
        combined.push_str(body);
    }
    if combined.is_empty() {
        return Vec::new();
    }

    let normalized = combined.replace("\r\n", "\n");
    let mut findings = Vec::new();
    for line in normalized.lines() {
        if let Some((key, val)) = parse_trailer_kv(line)
            && key.eq_ignore_ascii_case("co-authored-by")
        {
            if let Some(rule) = cfg.rules.match_trailer_value(val) {
                findings.push(Finding {
                    vector: EntryVector::R1,
                    tool: rule.tool.clone(),
                    rule_id: rule.id.clone(),
                    location: FindingLocation::Trailer,
                    matched_text: line.to_string(),
                });
            }
            continue;
        }
        if let Some(rule) = cfg.rules.match_body_line(line) {
            findings.push(Finding {
                vector: EntryVector::R5,
                tool: rule.tool.clone(),
                rule_id: rule.id.clone(),
                location: FindingLocation::Body,
                matched_text: line.to_string(),
            });
        }
    }
    findings
}

fn parse_trailer_kv(line: &str) -> Option<(&str, &str)> {
    let colon_idx = line.find(':')?;
    let key = line[..colon_idx].trim();
    if key.is_empty()
        || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        || !key.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
    {
        return None;
    }
    let val = line[colon_idx + 1..].trim();
    if val.is_empty() {
        return None;
    }
    Some((key, val))
}

fn non_empty_json_str(value: Option<&Value>) -> Option<String> {
    value
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn env_non_empty(key: &str) -> Option<String> {
    env::var(key)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn collect_unique_tools(findings: &[Finding]) -> Vec<String> {
    let mut tools = Vec::new();
    for f in findings {
        if !tools.contains(&f.tool) {
            tools.push(f.tool.clone());
        }
    }
    tools
}

fn collect_unique_rules(findings: &[Finding]) -> Vec<String> {
    let mut rules = Vec::new();
    for f in findings {
        if !rules.contains(&f.rule_id) {
            rules.push(f.rule_id.clone());
        }
    }
    rules
}

fn collect_unique_vectors(findings: &[Finding]) -> Vec<&'static str> {
    let mut vectors = Vec::new();
    for f in findings {
        let label = vector_label(f.vector);
        if !vectors.contains(&label) {
            vectors.push(label);
        }
    }
    vectors
}

const fn vector_label(vector: EntryVector) -> &'static str {
    match vector {
        EntryVector::R1 => "R1",
        EntryVector::R2 => "R2",
        EntryVector::R5 => "R5",
    }
}

const fn location_label(location: FindingLocation) -> &'static str {
    match location {
        FindingLocation::Author => "author",
        FindingLocation::Committer => "committer",
        FindingLocation::Trailer => "trailer",
        FindingLocation::Body => "body",
    }
}

const fn action_label(action: DecisionAction) -> &'static str {
    match action {
        DecisionAction::Unchanged => "unchanged",
        DecisionAction::Modified => "modified",
        DecisionAction::Warned => "warned",
        DecisionAction::Blocked => "blocked",
    }
}

fn escape_workflow_command_property(raw: &str) -> String {
    raw.replace('%', "%25")
        .replace('\r', "%0D")
        .replace('\n', "%0A")
        .replace(':', "%3A")
        .replace(',', "%2C")
}

fn escape_workflow_command_data(raw: &str) -> String {
    raw.replace('%', "%25")
        .replace('\r', "%0D")
        .replace('\n', "%0A")
}

fn escape_md_cell(raw: &str) -> String {
    raw.replace('|', "\\|").replace(['\r', '\n'], " ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::EffectiveCiConfig;
    use crate::model::OwnerIdentity;
    use crate::rules::RuleSet;
    use std::process::Command;
    use std::sync::{Mutex, OnceLock};
    use std::time::{SystemTime, UNIX_EPOCH};

    static ENV_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

    fn test_config(policy: PolicyMode, ci: EffectiveCiConfig) -> EffectiveConfig {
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
            ci,
            warnings: Vec::new(),
        }
    }

    fn init_pr_repo(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = env::temp_dir().join(format!(
            "owncommit-ci-{name}-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();

        let git = |args: &[&str]| {
            let st = Command::new("git")
                .args(args)
                .current_dir(&dir)
                .status()
                .unwrap();
            assert!(st.success(), "git {args:?} failed");
        };

        git(&["init", "-q", "-b", "main"]);
        git(&["config", "user.name", "Ali Developer"]);
        git(&["config", "user.email", "12345+ali@users.noreply.github.com"]);

        fs::write(dir.join("README.md"), "init\n").unwrap();
        git(&["add", "README.md"]);
        git(&["commit", "-q", "-m", "chore: initial commit"]);
        git(&["checkout", "-q", "-b", "feature/pr"]);

        dir
    }

    fn commit_file(dir: &Path, filename: &str, content: &str, msg: &str, author: Option<&str>) {
        fs::write(dir.join(filename), content).unwrap();
        let st = Command::new("git")
            .args(["add", filename])
            .current_dir(dir)
            .status()
            .unwrap();
        assert!(st.success());

        let mut cmd = Command::new("git");
        cmd.args(["commit", "-q"]);
        if let Some(a) = author {
            cmd.args(["--author", a]);
        }
        cmd.args(["-m", msg]).current_dir(dir);
        assert!(cmd.status().unwrap().success());
    }

    #[test]
    fn clean_pr_passes_all_fail_modes() {
        let _guard = ENV_LOCK.get_or_init(|| Mutex::new(())).lock().unwrap();
        let repo = init_pr_repo("clean");
        commit_file(
            &repo,
            "a.rs",
            "pub fn ok() {}\n",
            "feat: clean feature\n\nCo-authored-by: Sara Human <sara@example.com>\n",
            None,
        );

        for fail_on in [
            CiFailMode::Policy,
            CiFailMode::AnyFinding,
            CiFailMode::Never,
        ] {
            let cfg = test_config(
                PolicyMode::Block,
                EffectiveCiConfig {
                    fail_on,
                    check_pr_body: true,
                    squash_warning: true,
                },
            );
            let res = evaluate_ci(
                &repo,
                &cfg,
                &CiOptions {
                    base_ref: Some("main".to_string()),
                    head_ref: Some("HEAD".to_string()),
                    ..Default::default()
                },
            )
            .unwrap();

            assert!(res.ok);
            assert_eq!(res.report.commits_scanned, 1);
            assert_eq!(res.report.affected_commits_count, 0);
            assert_eq!(res.report.findings_count, 0);
            assert!(!res.report.squash_merge_risk);
            assert!(render_github_annotations(&res, true).is_empty());
            assert!(render_step_summary(&res, true).contains("Passed"));
        }

        let _ = fs::remove_dir_all(&repo);
    }

    #[test]
    fn detects_r1_r2_r5_emits_r4_squash_warning_and_respects_fail_modes() {
        let _guard = ENV_LOCK.get_or_init(|| Mutex::new(())).lock().unwrap();
        let repo = init_pr_repo("vectors");
        commit_file(
            &repo,
            "f1.rs",
            "1\n",
            "feat: claude pr commit\n\nGenerated with Claude Code\n\nCo-Authored-By: Claude <noreply@anthropic.com>\n",
            None,
        );
        commit_file(&repo, "f2.rs", "2\n", "fix: human clean commit\n", None);

        let opts = CiOptions {
            base_ref: Some("main".to_string()),
            head_ref: Some("HEAD".to_string()),
            ..Default::default()
        };

        // 1. clean-disclose + policy fail_on -> reports findings + R4 squash warning, ok = true
        let disclose_cfg = test_config(PolicyMode::CleanDisclose, EffectiveCiConfig::default());
        let disclose_res = evaluate_ci(&repo, &disclose_cfg, &opts).unwrap();
        assert!(disclose_res.ok);
        assert_eq!(disclose_res.report.commits_scanned, 2);
        assert_eq!(disclose_res.report.affected_commits_count, 1);
        assert_eq!(disclose_res.report.findings_count, 2);
        assert!(disclose_res.report.squash_merge_risk);
        assert!(
            disclose_res
                .warnings
                .iter()
                .any(|w| w.contains("R4 Squash Merge risk"))
        );

        // 2. clean-disclose + any-finding -> fails with ok = false
        let any_finding_cfg = test_config(
            PolicyMode::CleanDisclose,
            EffectiveCiConfig {
                fail_on: CiFailMode::AnyFinding,
                ..Default::default()
            },
        );
        let any_res = evaluate_ci(&repo, &any_finding_cfg, &opts).unwrap();
        assert!(!any_res.ok);
        let anns = render_github_annotations(&any_res, true);
        assert!(anns.iter().any(|l| l.starts_with("::error ")));
        assert!(anns.iter().any(|l| l.contains("R4 Squash Merge Warning")));

        // 3. block + policy -> fails with ok = false
        let block_cfg = test_config(PolicyMode::Block, EffectiveCiConfig::default());
        let block_res = evaluate_ci(&repo, &block_cfg, &opts).unwrap();
        assert!(!block_res.ok);

        // 4. block + never -> ok = true (still reports findings & R4 warning)
        let never_cfg = test_config(
            PolicyMode::Block,
            EffectiveCiConfig {
                fail_on: CiFailMode::Never,
                ..Default::default()
            },
        );
        let never_res = evaluate_ci(&repo, &never_cfg, &opts).unwrap();
        assert!(never_res.ok);
        assert_eq!(never_res.report.affected_commits_count, 1);

        // 5. Add an R2 commit -> clean-disclose + policy fails (R2 is Blocked), warn + policy passes
        commit_file(
            &repo,
            "f3.rs",
            "3\n",
            "feat: aider author\n",
            Some("Ali Developer (aider) <ali@example.com>"),
        );
        let r2_disclose = evaluate_ci(&repo, &disclose_cfg, &opts).unwrap();
        assert!(!r2_disclose.ok);
        assert_eq!(r2_disclose.report.r2_violations_count, 1);

        let warn_cfg = test_config(PolicyMode::Warn, EffectiveCiConfig::default());
        let r2_warn = evaluate_ci(&repo, &warn_cfg, &opts).unwrap();
        assert!(r2_warn.ok);
        assert_eq!(r2_warn.report.r2_violations_count, 1);

        let _ = fs::remove_dir_all(&repo);
    }

    #[test]
    fn inspects_pr_body_from_event_json_and_respects_check_pr_body_setting() {
        let _guard = ENV_LOCK.get_or_init(|| Mutex::new(())).lock().unwrap();
        let repo = init_pr_repo("pr-body");
        commit_file(
            &repo,
            "clean.rs",
            "pub fn a() {}\n",
            "feat: clean code\n",
            None,
        );

        let event_file = repo.join("event.json");
        let event_payload = serde_json::json!({
            "pull_request": {
                "title": "feat: add CI guard",
                "body": "## Summary\n- Added PR check\n\n🤖 Generated with [Claude Code](https://claude.ai/code)\n",
                "base": { "ref": "main" },
                "head": { "ref": "feature/pr" }
            }
        });
        fs::write(&event_file, event_payload.to_string()).unwrap();

        let cfg = test_config(
            PolicyMode::CleanDisclose,
            EffectiveCiConfig {
                fail_on: CiFailMode::AnyFinding,
                check_pr_body: true,
                squash_warning: true,
            },
        );
        let res = evaluate_ci(
            &repo,
            &cfg,
            &CiOptions {
                base_ref: Some("main".to_string()),
                head_ref: Some("HEAD".to_string()),
                event_path: Some(event_file.clone()),
                ..Default::default()
            },
        )
        .unwrap();

        assert!(!res.ok);
        assert!(res.report.pr_body_checked);
        assert_eq!(res.report.pr_body_findings.len(), 1);
        assert_eq!(res.report.pr_body_findings[0].tool, "claude-code");
        assert_eq!(res.report.pr_body_findings[0].vector, EntryVector::R5);
        assert_eq!(res.report.findings_count, 1);
        assert!(!res.report.squash_merge_risk);

        let summary = render_step_summary(&res, true);
        assert!(summary.contains("PR Title / Body Findings"));
        assert!(summary.contains("claude-code"));

        // With check_pr_body = false, PR body footer is skipped and CI passes.
        let disabled_res = evaluate_ci(
            &repo,
            &cfg,
            &CiOptions {
                base_ref: Some("main".to_string()),
                head_ref: Some("HEAD".to_string()),
                event_path: Some(event_file),
                check_pr_body_override: Some(false),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(disabled_res.ok);
        assert!(!disabled_res.report.pr_body_checked);
        assert!(disabled_res.report.pr_body_findings.is_empty());

        let _ = fs::remove_dir_all(&repo);
    }

    #[test]
    fn resolves_origin_base_ref_fallback_and_summary_file_write() {
        let _guard = ENV_LOCK.get_or_init(|| Mutex::new(())).lock().unwrap();
        let repo = init_pr_repo("origin-base");
        let origin_dir = repo.parent().unwrap().join(format!(
            "owncommit-ci-remote-{}",
            repo.file_name().unwrap().to_string_lossy()
        ));
        assert!(
            Command::new("git")
                .args(["init", "--bare", "-q"])
                .arg(&origin_dir)
                .status()
                .unwrap()
                .success()
        );
        assert!(
            Command::new("git")
                .args(["remote", "add", "origin", &origin_dir.to_string_lossy()])
                .current_dir(&repo)
                .status()
                .unwrap()
                .success()
        );
        assert!(
            Command::new("git")
                .args(["push", "-q", "origin", "main"])
                .current_dir(&repo)
                .status()
                .unwrap()
                .success()
        );
        // Delete local `main` so only `origin/main` exists (just like GitHub Actions PR checkout).
        assert!(
            Command::new("git")
                .args(["branch", "-q", "-D", "main"])
                .current_dir(&repo)
                .status()
                .unwrap()
                .success()
        );

        commit_file(
            &repo,
            "pr.rs",
            "fn pr() {}\n",
            "feat: pr commit\n\nCo-authored-by: Cursor <cursoragent@cursor.com>\n",
            None,
        );

        let cfg = test_config(PolicyMode::CleanDisclose, EffectiveCiConfig::default());
        let res = evaluate_ci(
            &repo,
            &cfg,
            &CiOptions {
                base_ref: Some("main".to_string()),
                head_ref: Some("HEAD".to_string()),
                ..Default::default()
            },
        )
        .unwrap();

        assert_eq!(res.report.range, "origin/main..HEAD");
        assert_eq!(res.report.commits_scanned, 1);
        assert_eq!(res.report.affected_commits_count, 1);
        assert!(res.report.squash_merge_risk);

        let summary_path = repo.join("step-summary.md");
        let md = render_step_summary(&res, true);
        write_step_summary(&summary_path, &md).unwrap();
        let written = fs::read_to_string(&summary_path).unwrap();
        assert!(written.contains("R4 Squash Merge Risk"));
        assert!(written.contains("cursor"));

        let _ = fs::remove_dir_all(&repo);
        let _ = fs::remove_dir_all(&origin_dir);
    }
}
