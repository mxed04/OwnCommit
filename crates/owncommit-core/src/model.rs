use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// Contract version emitted by machine-readable outputs (`--json`).
pub const SCHEMA_VERSION: &str = "1.0";

/// Policy modes governing how OwnCommit handles detected AI footprints.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum PolicyMode {
    /// Remove AI contributor claims while keeping a non-contributor `Assisted-by:` trailer.
    #[default]
    CleanDisclose,
    /// Remove all detected AI attribution traces from the commit.
    Clean,
    /// Report findings without modifying commit metadata or blocking the commit.
    Warn,
    /// Reject the commit until the user resolves the AI footprint manually.
    Block,
}

impl PolicyMode {
    /// Stable identifier used in config files and JSON output.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CleanDisclose => "clean-disclose",
            Self::Clean => "clean",
            Self::Warn => "warn",
            Self::Block => "block",
        }
    }
}

impl fmt::Display for PolicyMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for PolicyMode {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "clean-disclose" | "clean_disclose" => Ok(Self::CleanDisclose),
            "clean" => Ok(Self::Clean),
            "warn" => Ok(Self::Warn),
            "block" => Ok(Self::Block),
            other => Err(format!(
                "invalid policy '{other}' (expected: clean-disclose, clean, warn, block)"
            )),
        }
    }
}

/// Entry vector by which an AI tool identity entered a commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EntryVector {
    R1,
    R2,
    R5,
}

/// Location within the commit where the AI footprint was matched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FindingLocation {
    Author,
    Committer,
    Trailer,
    Body,
}

/// Single AI footprint match produced by the detector.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    pub vector: EntryVector,
    pub tool: String,
    pub rule_id: String,
    pub location: FindingLocation,
    pub matched_text: String,
}

/// Outcome action determined by the policy engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DecisionAction {
    Unchanged,
    Modified,
    Warned,
    Blocked,
}

/// Author/committer identity configured by the responsible developer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnerIdentity {
    pub name: String,
    pub email: String,
    pub source: String,
}

impl OwnerIdentity {
    /// Formats identity in standard Git `Name <email>` form.
    pub fn format_git_ident(&self) -> String {
        format!("{} <{}>", self.name, self.email)
    }
}

/// Detailed result of checking a commit message and/or author metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckReport {
    pub policy: PolicyMode,
    pub action: DecisionAction,
    pub findings: Vec<Finding>,
    pub preserved_human_coauthors: Vec<String>,
    pub r2_author_violation: bool,
    pub rewritten_message: Option<String>,
}

/// Summary of repository protection state (`owncommit status --json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusReport {
    pub repo_root: Option<String>,
    pub policy: PolicyMode,
    pub hooks_installed: bool,
    pub hooks_mode: String,
    pub hooks_path_conflict: bool,
    pub resolved_identity: Option<OwnerIdentity>,
    pub unpushed_ai_commits_count: usize,
}

/// Health status of an individual diagnostic check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DoctorCheckStatus {
    Pass,
    Warn,
    Fail,
}

/// Single item in the `owncommit doctor` diagnostic report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DoctorCheck {
    pub id: String,
    pub status: DoctorCheckStatus,
    pub message: String,
    pub fix_hint: Option<String>,
}

/// Diagnostic report (`owncommit doctor --json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DoctorReport {
    pub git_version: Option<String>,
    pub checks: Vec<DoctorCheck>,
}

/// Single affected commit entry in `owncommit history preview --json`.
///
/// Matches `docs/json-contract-v1.md` Section 5.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryCommitPreview {
    pub sha: String,
    pub is_signed: bool,
    pub old_author: String,
    pub new_author: Option<String>,
    pub removed_trailers: Vec<String>,
    pub added_trailers: Vec<String>,
}

/// Dry-run preview report for `owncommit history preview --json`.
///
/// Matches `docs/json-contract-v1.md` Section 5 (`data` object).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryPreviewReport {
    pub range: String,
    pub total_commits_scanned: usize,
    pub affected_commits_count: usize,
    pub signed_commits_affected: usize,
    pub commits: Vec<HistoryCommitPreview>,
}

/// Maps a commit's original SHA to its rewritten SHA after `history apply`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShaMapping {
    pub old_sha: String,
    pub new_sha: String,
}

/// Summary of an applied history rewrite (`owncommit history apply`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryApplyReport {
    pub range: String,
    pub backup_id: Option<String>,
    pub backup_bundle_path: Option<String>,
    pub total_commits_scanned: usize,
    pub rewritten_commits_count: usize,
    pub signed_commits_affected: usize,
    pub sha_mappings: Vec<ShaMapping>,
    pub re_sign_hint: Option<String>,
}

/// Snapshot of a single Git ref recorded in a backup manifest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupRefSnapshot {
    pub ref_name: String,
    pub sha: String,
}

/// Metadata stored in `<git_dir>/owncommit/backups/<backup_id>.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryBackupInfo {
    pub backup_id: String,
    pub created_at_utc: String,
    pub head_ref: Option<String>,
    pub head_sha: Option<String>,
    pub bundle_path: String,
    pub refs: Vec<BackupRefSnapshot>,
    #[serde(default)]
    pub sha_mappings: Vec<ShaMapping>,
    #[serde(default)]
    pub re_sign_hint: Option<String>,
}

/// Report returned after restoring repository state from a backup (`owncommit history rollback`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryRollbackReport {
    pub backup_id: String,
    pub restored_head_ref: Option<String>,
    pub restored_head_sha: Option<String>,
    pub restored_refs_count: usize,
    pub deleted_refs: Vec<String>,
}

/// Failure mode determining when `owncommit ci` returns a non-zero exit code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CiFailMode {
    /// Fail CI when the effective policy blocks a commit or PR metadata
    /// (including `R2` author/committer violations under enforcing policies).
    #[default]
    Policy,
    /// Fail CI whenever any AI attribution footprint is detected.
    AnyFinding,
    /// Report findings and warnings without failing the CI job (`ok: true`).
    Never,
}

impl CiFailMode {
    /// Stable identifier used in config files, CLI flags, and JSON output.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Policy => "policy",
            Self::AnyFinding => "any-finding",
            Self::Never => "never",
        }
    }
}

impl fmt::Display for CiFailMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for CiFailMode {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "policy" => Ok(Self::Policy),
            "any-finding" | "any_finding" => Ok(Self::AnyFinding),
            "never" => Ok(Self::Never),
            other => Err(format!(
                "invalid fail-on mode '{other}' (expected: policy, any-finding, never)"
            )),
        }
    }
}

/// Single affected commit entry in `owncommit ci --json`.
///
/// Matches `docs/json-contract-v1.md` Section 9.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CiCommitItem {
    pub sha: String,
    pub author: String,
    pub action: DecisionAction,
    pub r2_author_violation: bool,
    pub has_ai_coauthor: bool,
    pub findings: Vec<Finding>,
}

/// Pull Request / CI evaluation report (`owncommit ci --json`).
///
/// Matches `docs/json-contract-v1.md` Section 9 (`data` object).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CiReport {
    pub range: String,
    pub policy: PolicyMode,
    pub fail_on: CiFailMode,
    pub commits_scanned: usize,
    pub affected_commits_count: usize,
    pub findings_count: usize,
    pub r2_violations_count: usize,
    pub squash_merge_risk: bool,
    pub pr_body_checked: bool,
    pub pr_body_findings: Vec<Finding>,
    pub affected_commits: Vec<CiCommitItem>,
}

/// Common JSON envelope matching `docs/json-contract-v1.md`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JsonEnvelope<T> {
    pub schema_version: &'static str,
    pub command: String,
    pub ok: bool,
    pub data: T,
    pub warnings: Vec<String>,
    pub errors: Vec<String>,
}

impl<T> JsonEnvelope<T> {
    /// Wraps command output in the versioned JSON envelope.
    pub fn new(
        command: impl Into<String>,
        ok: bool,
        data: T,
        warnings: Vec<String>,
        errors: Vec<String>,
    ) -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            command: command.into(),
            ok,
            data,
            warnings,
            errors,
        }
    }
}
