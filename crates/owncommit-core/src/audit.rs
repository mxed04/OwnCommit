use std::collections::VecDeque;
use std::env;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::model::{CheckReport, DecisionAction, PolicyMode};

/// Default audit log filename placed in the repository root when no override is configured.
pub const DEFAULT_AUDIT_LOG_FILENAME: &str = ".owncommit-audit.log";

/// Environment variable overriding the resolved audit log file path.
pub const AUDIT_LOG_ENV_VAR: &str = "OWNCOMMIT_AUDIT_LOG";

/// Privacy-safe local audit log entry recording an OwnCommit evaluation.
///
/// Per Section 12.2, this structure intentionally omits source code, file paths,
/// diffs, and commit message content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditEntry {
    pub timestamp_utc: String,
    pub stage: String,
    pub commit_ref: Option<String>,
    pub policy: PolicyMode,
    pub action: DecisionAction,
    pub r2_author_violation: bool,
    pub matched_rules: Vec<String>,
    pub tools: Vec<String>,
}

impl AuditEntry {
    /// Constructs a privacy-safe audit entry from a [`CheckReport`].
    pub fn from_report(
        stage: impl Into<String>,
        commit_ref: Option<String>,
        report: &CheckReport,
    ) -> Self {
        let mut matched_rules = Vec::new();
        let mut tools = Vec::new();

        for finding in &report.findings {
            if !matched_rules.contains(&finding.rule_id) {
                matched_rules.push(finding.rule_id.clone());
            }
            if !tools.contains(&finding.tool) {
                tools.push(finding.tool.clone());
            }
        }

        Self {
            timestamp_utc: now_utc_rfc3339(),
            stage: stage.into(),
            commit_ref,
            policy: report.policy,
            action: report.action,
            r2_author_violation: report.r2_author_violation,
            matched_rules,
            tools,
        }
    }
}

/// Resolves the active audit log path with precedence:
/// `OWNCOMMIT_AUDIT_LOG` env override -> `configured_path` -> `<repo_root>/.owncommit-audit.log`.
pub fn resolve_audit_log_path(
    repo_root: Option<&Path>,
    configured_path: Option<&Path>,
) -> Option<PathBuf> {
    let env_override = env::var(AUDIT_LOG_ENV_VAR).ok();
    resolve_audit_log_path_with_env(repo_root, configured_path, env_override.as_deref())
}

fn resolve_audit_log_path_with_env(
    repo_root: Option<&Path>,
    configured_path: Option<&Path>,
    env_override: Option<&str>,
) -> Option<PathBuf> {
    if let Some(raw_env) = env_override {
        let trimmed = raw_env.trim();
        if !trimmed.is_empty() {
            return Some(PathBuf::from(trimmed));
        }
    }

    if let Some(cfg_path) = configured_path {
        let raw = cfg_path.to_string_lossy();
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            let candidate = Path::new(trimmed);
            return Some(if candidate.is_absolute() {
                candidate.to_path_buf()
            } else if let Some(root) = repo_root {
                root.join(candidate)
            } else {
                candidate.to_path_buf()
            });
        }
    }

    repo_root.map(|root| root.join(DEFAULT_AUDIT_LOG_FILENAME))
}

/// Appends a single [`AuditEntry`] as a JSONL line to `path`, creating parent dirs if needed.
pub fn append_audit_entry(path: &Path, entry: &AuditEntry) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|e| {
            format!(
                "failed to create audit log directory {}: {e}",
                parent.display()
            )
        })?;
    }

    let mut line = serde_json::to_string(entry)
        .map_err(|e| format!("failed to serialize audit entry: {e}"))?;
    line.push('\n');

    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|e| format!("failed to open audit log {}: {e}", path.display()))?;

    file.write_all(line.as_bytes())
        .map_err(|e| format!("failed to write audit log {}: {e}", path.display()))?;

    Ok(())
}

/// Reads up to `limit` newest [`AuditEntry`] records from a JSONL audit log in newest-first order.
///
/// Returns an empty list if `path` does not exist yet.
pub fn read_audit_entries(path: &Path, limit: Option<usize>) -> Result<Vec<AuditEntry>, String> {
    if limit == Some(0) {
        return Ok(Vec::new());
    }

    let file = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("failed to open audit log {}: {e}", path.display())),
    };

    let reader = BufReader::new(file);
    let mut ring: VecDeque<AuditEntry> = match limit {
        Some(n) => VecDeque::with_capacity(n),
        None => VecDeque::new(),
    };

    for (idx, line_res) in reader.lines().enumerate() {
        let line = line_res.map_err(|e| {
            format!(
                "failed to read line {} of audit log {}: {e}",
                idx + 1,
                path.display()
            )
        })?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let entry: AuditEntry = serde_json::from_str(trimmed)
            .map_err(|e| format!("invalid audit entry at {}:{}: {e}", path.display(), idx + 1))?;
        if let Some(max) = limit
            && ring.len() == max
        {
            ring.pop_front();
        }
        ring.push_back(entry);
    }

    Ok(ring.into_iter().rev().collect())
}

/// Returns the current UTC timestamp formatted as RFC 3339 (`YYYY-MM-DDTHH:MM:SSZ`).
pub fn now_utc_rfc3339() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format_utc_rfc3339(secs)
}

/// Formats Unix epoch seconds as an RFC 3339 UTC string (`YYYY-MM-DDTHH:MM:SSZ`).
pub fn format_utc_rfc3339(unix_secs: u64) -> String {
    let days = (unix_secs / 86_400) as i64;
    let secs_of_day = unix_secs % 86_400;
    let hour = secs_of_day / 3_600;
    let minute = (secs_of_day % 3_600) / 60;
    let second = secs_of_day % 60;

    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

// Howard Hinnant's civil-from-days algorithm (proleptic Gregorian calendar).
fn civil_from_days(days_since_unix_epoch: i64) -> (i64, u64, u64) {
    let z = days_since_unix_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    (year, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{EntryVector, Finding, FindingLocation};

    fn temp_audit_dir(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        env::temp_dir().join(format!(
            "owncommit-audit-{name}-{}-{nanos}",
            std::process::id()
        ))
    }

    fn sample_entry(stage: &str, commit_ref: Option<&str>, action: DecisionAction) -> AuditEntry {
        AuditEntry {
            timestamp_utc: "2026-12-07T12:00:00Z".to_string(),
            stage: stage.to_string(),
            commit_ref: commit_ref.map(str::to_string),
            policy: PolicyMode::CleanDisclose,
            action,
            r2_author_violation: false,
            matched_rules: vec!["claude-code-identity".to_string()],
            tools: vec!["claude-code".to_string()],
        }
    }

    #[test]
    fn formats_utc_rfc3339_timestamps_across_epoch_and_leap_years() {
        assert_eq!(format_utc_rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_utc_rfc3339(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(format_utc_rfc3339(1_709_251_199), "2024-02-29T23:59:59Z");
        assert_eq!(format_utc_rfc3339(1_796_601_600), "2026-12-07T00:00:00Z");
        assert_eq!(format_utc_rfc3339(4_107_542_400), "2100-03-01T00:00:00Z");

        let now = now_utc_rfc3339();
        assert_eq!(now.len(), 20);
        assert!(now.ends_with('Z'));
        assert_eq!(&now[10..11], "T");
    }

    #[test]
    fn resolves_audit_log_path_with_precedence() {
        let repo = Path::new("/workspace/project");

        assert_eq!(
            resolve_audit_log_path_with_env(
                Some(repo),
                Some(Path::new("custom/audit.jsonl")),
                Some("/tmp/override.log"),
            ),
            Some(PathBuf::from("/tmp/override.log"))
        );

        assert_eq!(
            resolve_audit_log_path_with_env(
                Some(repo),
                Some(Path::new("custom/audit.jsonl")),
                Some("   "),
            ),
            Some(PathBuf::from("/workspace/project/custom/audit.jsonl"))
        );

        assert_eq!(
            resolve_audit_log_path_with_env(
                Some(repo),
                Some(Path::new("/var/log/owncommit.log")),
                None,
            ),
            Some(PathBuf::from("/var/log/owncommit.log"))
        );

        assert_eq!(
            resolve_audit_log_path_with_env(Some(repo), None, None),
            Some(PathBuf::from("/workspace/project/.owncommit-audit.log"))
        );

        assert_eq!(resolve_audit_log_path_with_env(None, None, None), None);
    }

    #[test]
    fn appends_jsonl_and_reads_newest_bounded_entries() {
        let dir = temp_audit_dir("jsonl");
        let log_path = dir.join("nested").join(".owncommit-audit.log");

        assert!(read_audit_entries(&log_path, None).unwrap().is_empty());

        append_audit_entry(
            &log_path,
            &sample_entry("pre-commit", Some("ref-1"), DecisionAction::Unchanged),
        )
        .unwrap();
        append_audit_entry(
            &log_path,
            &sample_entry("commit-msg", Some("ref-2"), DecisionAction::Modified),
        )
        .unwrap();
        append_audit_entry(
            &log_path,
            &sample_entry("pre-push", Some("ref-3"), DecisionAction::Warned),
        )
        .unwrap();
        append_audit_entry(
            &log_path,
            &sample_entry("check", Some("ref-4"), DecisionAction::Blocked),
        )
        .unwrap();

        let raw = fs::read_to_string(&log_path).unwrap();
        let lines: Vec<&str> = raw.lines().collect();
        assert_eq!(lines.len(), 4);

        let all = read_audit_entries(&log_path, None).unwrap();
        assert_eq!(all.len(), 4);
        assert_eq!(all[0].commit_ref.as_deref(), Some("ref-4"));
        assert_eq!(all[3].commit_ref.as_deref(), Some("ref-1"));

        let latest_two = read_audit_entries(&log_path, Some(2)).unwrap();
        assert_eq!(latest_two.len(), 2);
        assert_eq!(latest_two[0].commit_ref.as_deref(), Some("ref-4"));
        assert_eq!(latest_two[1].commit_ref.as_deref(), Some("ref-3"));

        assert!(read_audit_entries(&log_path, Some(0)).unwrap().is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn from_report_deduplicates_rules_and_excludes_source_or_diff_content() {
        let report = CheckReport {
            policy: PolicyMode::CleanDisclose,
            action: DecisionAction::Modified,
            findings: vec![
                Finding {
                    vector: EntryVector::R1,
                    tool: "claude-code".to_string(),
                    rule_id: "claude-code-identity".to_string(),
                    location: FindingLocation::Trailer,
                    matched_text: "Co-Authored-By: Claude <noreply@anthropic.com>".to_string(),
                },
                Finding {
                    vector: EntryVector::R5,
                    tool: "claude-code".to_string(),
                    rule_id: "claude-code-identity".to_string(),
                    location: FindingLocation::Body,
                    matched_text: "Generated with Claude Code".to_string(),
                },
            ],
            preserved_human_coauthors: vec![
                "Co-authored-by: Sara Human <sara@example.com>".to_string(),
            ],
            r2_author_violation: false,
            rewritten_message: Some(
                "feat: secret-diff-marker\n\nAssisted-by: Claude Code\n".to_string(),
            ),
        };

        let entry = AuditEntry::from_report("commit-msg", None, &report);
        assert_eq!(entry.matched_rules, vec!["claude-code-identity"]);
        assert_eq!(entry.tools, vec!["claude-code"]);
        assert_eq!(entry.policy, PolicyMode::CleanDisclose);
        assert_eq!(entry.action, DecisionAction::Modified);
        assert!(!entry.r2_author_violation);

        let serialized = serde_json::to_string(&entry).unwrap();
        assert!(!serialized.contains("secret-diff-marker"));
        assert!(!serialized.contains("noreply@anthropic.com"));
        assert!(!serialized.contains("Sara Human"));
        assert!(!serialized.contains("Generated with Claude Code"));
    }

    #[test]
    fn read_audit_entries_skips_blank_lines_and_reports_corrupt_line() {
        let dir = temp_audit_dir("corrupt");
        fs::create_dir_all(&dir).unwrap();
        let log_path = dir.join(".owncommit-audit.log");

        let valid_json =
            serde_json::to_string(&sample_entry("check", None, DecisionAction::Unchanged)).unwrap();
        fs::write(&log_path, format!("\n{valid_json}\n\n")).unwrap();
        let parsed = read_audit_entries(&log_path, None).unwrap();
        assert_eq!(parsed.len(), 1);

        fs::write(&log_path, format!("{valid_json}\n{{not-valid-json\n")).unwrap();
        let err = read_audit_entries(&log_path, None).unwrap_err();
        assert!(err.contains(":2:"));

        let _ = fs::remove_dir_all(&dir);
    }
}
