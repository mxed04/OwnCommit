//! Core domain logic for OwnCommit.
//!
//! Keeps AI footprint detection, identity resolution, policy decisions,
//! hook management, and diagnostics independent from CLI I/O and IDE transport.

pub mod adapters;
pub mod audit;
pub mod ci;
pub mod config;
pub mod doctor;
pub mod git;
pub mod history;
pub mod hooks;
pub mod message;
pub mod model;
pub mod policy;
pub mod rules;

pub use adapters::{
    ADAPTERS_DIR_ENV, AdapterSource, AdapterSpec, LoadedAdapter, adapter_search_dirs,
    builtin_adapters, builtin_loaded_adapters, env_adapters_dirs, find_adapter,
    load_adapters_for_repo, load_adapters_from_dirs, load_adapters_with_repo_root,
    parse_adapter_toml, repo_adapters_dir, user_adapters_dir, validate_adapter,
};
pub use audit::{
    AUDIT_LOG_ENV_VAR, AuditEntry, DEFAULT_AUDIT_LOG_FILENAME, append_audit_entry,
    format_utc_rfc3339, now_utc_rfc3339, read_audit_entries, resolve_audit_log_path,
};
pub use ci::{
    CiEvaluationResult, CiOptions, PrEventMetadata, evaluate_ci, read_pr_event_metadata,
    render_github_annotations, render_step_summary, write_step_summary,
};
pub use config::{
    CiConfig, EffectiveCiConfig, EffectiveConfig, IdentityProfile, PathIdentityMapping, RepoConfig,
    UserConfig, load_repo_config, load_user_config, resolve_effective_config, resolve_hook_config,
    save_repo_config, save_user_config, user_config_path,
};
pub use doctor::run_doctor;
pub use history::{
    HistoryApplyOptions, HistoryApplyResult, HistoryPreviewResult, HistoryScope, apply_history,
    backups_dir, create_backup, list_backups, preview_history, rollback_backup,
};
pub use hooks::{HookInstallResult, HookStage, HookState, inspect_hooks_state};
pub use message::{ParsedMessageResult, process_commit_message};
pub use model::{
    BackupRefSnapshot, CheckReport, CiCommitItem, CiFailMode, CiReport, DecisionAction,
    DoctorCheck, DoctorCheckStatus, DoctorReport, EntryVector, Finding, FindingLocation,
    HistoryApplyReport, HistoryBackupInfo, HistoryCommitPreview, HistoryPreviewReport,
    HistoryRollbackReport, JsonEnvelope, OwnerIdentity, PolicyMode, SCHEMA_VERSION, ShaMapping,
    StatusReport,
};
pub use policy::evaluate_commit;
pub use rules::{CompiledRule, CustomRuleSpec, RuleSet};
