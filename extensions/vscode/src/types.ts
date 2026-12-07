export const EXPECTED_SCHEMA_VERSION = '1.0' as const;

export type PolicyMode = 'clean-disclose' | 'clean' | 'warn' | 'block';

export const POLICY_MODES: readonly PolicyMode[] = [
  'clean-disclose',
  'clean',
  'warn',
  'block',
] as const;

export type EntryVector = 'R1' | 'R2' | 'R5';

export type FindingLocation = 'author' | 'committer' | 'trailer' | 'body';

export type DecisionAction = 'unchanged' | 'modified' | 'warned' | 'blocked';

export interface Finding {
  vector: EntryVector;
  tool: string;
  rule_id: string;
  location: FindingLocation;
  matched_text: string;
}

export interface OwnerIdentity {
  name: string;
  email: string;
  source: string;
}

export interface JsonEnvelope<T> {
  schema_version: string;
  command: string;
  ok: boolean;
  data: T;
  warnings: string[];
  errors: string[];
}

export interface StatusReport {
  repo_root: string | null;
  policy: PolicyMode;
  hooks_installed: boolean;
  hooks_mode: string;
  hooks_path_conflict: boolean;
  resolved_identity: OwnerIdentity | null;
  unpushed_ai_commits_count: number;
}

export interface CheckReport {
  policy: PolicyMode;
  action: DecisionAction;
  findings: Finding[];
  preserved_human_coauthors: string[];
  r2_author_violation: boolean;
  rewritten_message: string | null;
}

export interface UnpushedCommitFinding {
  sha: string;
  author: string;
  report: CheckReport;
}

export interface UnpushedCheckReport {
  range: string;
  commits_scanned: number;
  affected_commits: UnpushedCommitFinding[];
}

export type DoctorCheckStatus = 'pass' | 'warn' | 'fail';

export interface DoctorCheck {
  id: string;
  status: DoctorCheckStatus;
  message: string;
  fix_hint: string | null;
}

export interface DoctorReport {
  git_version: string | null;
  checks: DoctorCheck[];
}

export type AdapterSource = 'builtin' | 'user-dir' | 'repo-dir' | 'env-dir' | 'custom-dir';

export interface AdapterInfo {
  id: string;
  tool: string;
  display_name: string;
  version: string;
  source_url: string;
  author_pattern: string | null;
  trailer_pattern: string | null;
  body_pattern: string | null;
  config_paths: string[];
  disable_instructions: string;
  disable_snippet: string;
  source: AdapterSource | string;
  source_path?: string;
}

export interface AdaptersList {
  count: number;
  adapters: AdapterInfo[];
}

export interface AuditEntry {
  timestamp_utc: string;
  stage: string;
  commit_ref: string | null;
  policy: PolicyMode;
  action: DecisionAction;
  r2_author_violation: boolean;
  matched_rules: string[];
  tools: string[];
}

export interface AuditReport {
  audit_enabled: boolean;
  log_path: string | null;
  limit: number | null;
  count: number;
  exported_to: string | null;
  entries: AuditEntry[];
}

export interface HistoryCommitPreview {
  sha: string;
  is_signed: boolean;
  old_author: string;
  new_author: string | null;
  removed_trailers: string[];
  added_trailers: string[];
}

export interface HistoryPreviewReport {
  range: string;
  total_commits_scanned: number;
  affected_commits_count: number;
  signed_commits_affected: number;
  commits: HistoryCommitPreview[];
}

export interface ShaMapping {
  old_sha: string;
  new_sha: string;
}

export interface HistoryApplyReport {
  range: string;
  backup_id: string | null;
  backup_bundle_path: string | null;
  total_commits_scanned: number;
  rewritten_commits_count: number;
  signed_commits_affected: number;
  sha_mappings: ShaMapping[];
  re_sign_hint: string | null;
}

export interface BackupRefSnapshot {
  ref_name: string;
  sha: string;
}

export interface HistoryBackupInfo {
  backup_id: string;
  created_at_utc: string;
  head_ref: string | null;
  head_sha: string | null;
  bundle_path: string;
  refs: BackupRefSnapshot[];
  sha_mappings: ShaMapping[];
  re_sign_hint: string | null;
}

export interface HistoryBackupsReport {
  backups_dir: string | null;
  count: number;
  backups: HistoryBackupInfo[];
}

export interface HistoryRollbackReport {
  backup_id: string;
  restored_head_ref: string | null;
  restored_head_sha: string | null;
  restored_refs_count: number;
  deleted_refs: string[];
}

export type CiFailMode = 'policy' | 'any-finding' | 'never';

export interface CiCommitItem {
  sha: string;
  author: string;
  action: DecisionAction;
  r2_author_violation: boolean;
  has_ai_coauthor: boolean;
  findings: Finding[];
}

export interface CiReport {
  range: string;
  policy: PolicyMode;
  fail_on: CiFailMode;
  commits_scanned: number;
  affected_commits_count: number;
  findings_count: number;
  r2_violations_count: number;
  squash_merge_risk: boolean;
  pr_body_checked: boolean;
  pr_body_findings: Finding[];
  affected_commits: CiCommitItem[];
}
