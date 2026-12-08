use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde_json::Value;

fn owncommit_bin() -> &'static str {
    env!("CARGO_BIN_EXE_owncommit")
}

struct TempEnv {
    root: PathBuf,
    repo: PathBuf,
    config_file: PathBuf,
    fake_home: PathBuf,
}

impl TempEnv {
    fn new(name: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = env::temp_dir().join(format!(
            "owncommit-e2e-{name}-{}-{nanos}",
            std::process::id()
        ));
        let repo = root.join("repo");
        let config_file = root.join("config.toml");
        let fake_home = root.join("home");
        fs::create_dir_all(&repo).unwrap();
        fs::create_dir_all(&fake_home).unwrap();

        let status = Command::new("git")
            .args(["init", "-q", "-b", "main"])
            .current_dir(&repo)
            .status()
            .unwrap();
        assert!(status.success());

        Command::new("git")
            .args(["config", "user.name", "Ali Developer"])
            .current_dir(&repo)
            .status()
            .unwrap();
        Command::new("git")
            .args(["config", "user.email", "12345+ali@users.noreply.github.com"])
            .current_dir(&repo)
            .status()
            .unwrap();

        Self {
            root,
            repo,
            config_file,
            fake_home,
        }
    }

    fn run_oc(&self, args: &[&str]) -> std::process::Output {
        self.run_oc_with_env(args, &[])
    }

    fn run_oc_with_env(&self, args: &[&str], extra_env: &[(&str, &Path)]) -> std::process::Output {
        let mut cmd = Command::new(owncommit_bin());
        cmd.args(args)
            .current_dir(&self.repo)
            .env("OWNCOMMIT_CONFIG", &self.config_file)
            .env("HOME", &self.fake_home)
            .env("XDG_CONFIG_HOME", self.fake_home.join(".config"))
            .env_remove("OWNCOMMIT_ADAPTERS_DIR")
            .env_remove("OWNCOMMIT_AUDIT_LOG")
            .env_remove("GITHUB_BASE_REF")
            .env_remove("GITHUB_SHA")
            .env_remove("GITHUB_EVENT_PATH")
            .env_remove("GITHUB_STEP_SUMMARY");
        for (k, v) in extra_env {
            cmd.env(k, v);
        }
        cmd.output().unwrap()
    }

    fn run_oc_with_str_env(
        &self,
        args: &[&str],
        extra_env: &[(&str, &str)],
    ) -> std::process::Output {
        let path_env: Vec<(&str, &Path)> =
            extra_env.iter().map(|(k, v)| (*k, Path::new(*v))).collect();
        self.run_oc_with_env(args, &path_env)
    }

    fn run_git(&self, args: &[&str]) -> std::process::Output {
        self.run_git_with_env(args, &[])
    }

    fn run_git_with_env(&self, args: &[&str], extra_env: &[(&str, &Path)]) -> std::process::Output {
        let mut cmd = Command::new("git");
        cmd.args(args)
            .current_dir(&self.repo)
            .env("OWNCOMMIT_CONFIG", &self.config_file)
            .env("HOME", &self.fake_home)
            .env("XDG_CONFIG_HOME", self.fake_home.join(".config"))
            .env_remove("OWNCOMMIT_ADAPTERS_DIR")
            .env_remove("OWNCOMMIT_AUDIT_LOG");
        for (k, v) in extra_env {
            cmd.env(k, v);
        }
        cmd.output().unwrap()
    }
}

impl Drop for TempEnv {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn e2e_clean_disclose_hook_cleans_ai_and_preserves_human_and_persian() {
    let t = TempEnv::new("disclose");
    let init = t.run_oc(&[
        "init",
        "--name",
        "Ali Developer",
        "--email",
        "12345+ali@users.noreply.github.com",
        "--install",
    ]);
    assert!(
        init.status.success(),
        "{}",
        String::from_utf8_lossy(&init.stderr)
    );

    fs::write(t.repo.join("a.txt"), "hello\n").unwrap();
    assert!(t.run_git(&["add", "a.txt"]).status.success());

    let msg = "feat(auth): افزودن ورود دومرحله‌ای\n\n\
               Generated with Claude Code\n\n\
               Co-authored-by: Sara Human <sara@example.com>\n\
               Co-Authored-By: Claude <noreply@anthropic.com>\n";
    let commit = t.run_git(&["commit", "-q", "-m", msg]);
    assert!(
        commit.status.success(),
        "commit stderr: {}",
        String::from_utf8_lossy(&commit.stderr)
    );

    let log = t.run_git(&["log", "-1", "--format=%an <%ae>%n---%n%B"]);
    let body = String::from_utf8_lossy(&log.stdout);
    assert!(body.contains("Ali Developer <12345+ali@users.noreply.github.com>"));
    assert!(body.contains("feat(auth): افزودن ورود دومرحله‌ای"));
    assert!(body.contains("Co-authored-by: Sara Human <sara@example.com>"));
    assert!(body.contains("Assisted-by: Claude Code"));
    assert!(!body.contains("noreply@anthropic.com"));
    assert!(!body.contains("Generated with Claude Code"));
}

#[test]
fn e2e_blocks_r2_author_override_before_commit_creation() {
    let t = TempEnv::new("r2block");
    assert!(t.run_oc(&["install"]).status.success());

    fs::write(t.repo.join("base.txt"), "1\n").unwrap();
    assert!(t.run_git(&["add", "base.txt"]).status.success());
    assert!(
        t.run_git(&["commit", "-q", "-m", "chore: base"])
            .status
            .success()
    );

    fs::write(t.repo.join("next.txt"), "2\n").unwrap();
    assert!(t.run_git(&["add", "next.txt"]).status.success());

    let blocked = t.run_git(&[
        "commit",
        "-q",
        "--author",
        "Ali Developer (aider) <ali@example.com>",
        "-m",
        "feat: edited by aider",
    ]);
    assert!(
        !blocked.status.success(),
        "R2 author override should be blocked"
    );

    let count_out = t.run_git(&["rev-list", "--count", "HEAD"]);
    assert_eq!(String::from_utf8_lossy(&count_out.stdout).trim(), "1");
}

#[test]
fn e2e_clean_policy_keeps_allowed_bot_and_removes_ai_without_assisted_by() {
    let t = TempEnv::new("clean");
    let init = t.run_oc(&["init", "--policy", "clean", "--install"]);
    assert!(init.status.success());

    fs::write(t.repo.join("deps.txt"), "v2\n").unwrap();
    assert!(t.run_git(&["add", "deps.txt"]).status.success());

    let msg = "chore: update deps\n\n\
               Co-authored-by: dependabot[bot] <49699333+dependabot[bot]@users.noreply.github.com>\n\
               Co-authored-by: Cursor <cursoragent@cursor.com>\n";
    let commit = t.run_git(&["commit", "-q", "-m", msg]);
    assert!(commit.status.success());

    let log = t.run_git(&["log", "-1", "--format=%B"]);
    let body = String::from_utf8_lossy(&log.stdout);
    assert!(body.contains("dependabot[bot]"));
    assert!(!body.contains("cursoragent@cursor.com"));
    assert!(!body.contains("Assisted-by:"));
}

#[test]
fn e2e_ssh_signed_commit_stays_valid_after_commit_msg_hook() {
    let t = TempEnv::new("sshsign");
    let key_path = t.root.join("test_ed25519");
    let keygen = Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-f"])
        .arg(&key_path)
        .args(["-C", "12345+ali@users.noreply.github.com"])
        .status()
        .unwrap();
    assert!(keygen.success());

    let pub_key_path = PathBuf::from(format!("{}.pub", key_path.display()));
    let pub_key = fs::read_to_string(&pub_key_path).unwrap();
    let allowed_signers = t.root.join("allowed_signers");
    fs::write(
        &allowed_signers,
        format!("12345+ali@users.noreply.github.com {pub_key}"),
    )
    .unwrap();

    assert!(t.run_git(&["config", "gpg.format", "ssh"]).status.success());
    assert!(
        t.run_git(&["config", "user.signingkey", &pub_key_path.to_string_lossy()])
            .status
            .success()
    );
    assert!(
        t.run_git(&[
            "config",
            "gpg.ssh.allowedSignersFile",
            &allowed_signers.to_string_lossy(),
        ])
        .status
        .success()
    );
    assert!(
        t.run_git(&["config", "commit.gpgsign", "true"])
            .status
            .success()
    );

    assert!(t.run_oc(&["install"]).status.success());

    fs::write(t.repo.join("signed.txt"), "secure\n").unwrap();
    assert!(t.run_git(&["add", "signed.txt"]).status.success());

    let commit = t.run_git(&[
        "commit",
        "-q",
        "-m",
        "feat: signed commit\n\nCo-Authored-By: Claude <noreply@anthropic.com>\n",
    ]);
    assert!(
        commit.status.success(),
        "{}",
        String::from_utf8_lossy(&commit.stderr)
    );

    let verify = t.run_git(&["verify-commit", "HEAD"]);
    assert!(
        verify.status.success(),
        "SSH signature must remain valid: {}",
        String::from_utf8_lossy(&verify.stderr)
    );

    let msg_out = t.run_git(&["log", "-1", "--format=%B"]);
    let body = String::from_utf8_lossy(&msg_out.stdout);
    assert!(body.contains("Assisted-by: Claude Code"));
    assert!(!body.contains("noreply@anthropic.com"));
}

#[test]
fn e2e_status_and_doctor_json_match_contract_and_hook_meets_nfr01_latency() {
    let t = TempEnv::new("contract");
    assert!(
        t.run_oc(&[
            "init",
            "--name",
            "Ali Developer",
            "--email",
            "12345+ali@users.noreply.github.com",
            "--install",
        ])
        .status
        .success()
    );

    let status_out = t.run_oc(&["status", "--json"]);
    assert!(status_out.status.success());
    let status_json: Value = serde_json::from_slice(&status_out.stdout).unwrap();
    assert_eq!(status_json["schema_version"], "1.0");
    assert_eq!(status_json["command"], "status");
    assert_eq!(status_json["ok"], true);
    assert_eq!(status_json["data"]["hooks_installed"], true);
    assert_eq!(
        status_json["data"]["resolved_identity"]["email"],
        "12345+ali@users.noreply.github.com"
    );

    let doctor_out = t.run_oc(&["doctor", "--json"]);
    assert!(doctor_out.status.success());
    let doctor_json: Value = serde_json::from_slice(&doctor_out.stdout).unwrap();
    assert_eq!(doctor_json["schema_version"], "1.0");
    assert_eq!(doctor_json["command"], "doctor");
    assert_eq!(doctor_json["ok"], true);

    // Measure `commit-msg` hook latency (NFR-01: < 150 ms)
    let msg_file = t.root.join("MSG_LATENCY");
    fs::write(
        &msg_file,
        "feat: fast hook\n\nCo-Authored-By: Claude <noreply@anthropic.com>\n",
    )
    .unwrap();

    let started = Instant::now();
    let hook_out = t.run_oc(&["hook", "commit-msg", &msg_file.to_string_lossy()]);
    let elapsed_ms = started.elapsed().as_millis();
    assert!(hook_out.status.success());
    // Debug builds on shared CI runners (especially Windows) incur extra process/Defender overhead.
    let limit_ms: u128 = if cfg!(debug_assertions) { 500 } else { 150 };
    assert!(
        elapsed_ms < limit_ms,
        "hook execution took {elapsed_ms} ms, exceeding {limit_ms} ms limit"
    );
}

#[test]
fn e2e_hook_chaining_and_uninstall_restore_existing_hook() {
    let t = TempEnv::new("chain");
    let marker_file = t.root.join("prev_hook_ran");
    let existing_hook = t.repo.join(".git/hooks/commit-msg");
    fs::write(
        &existing_hook,
        format!("#!/bin/sh\necho ran > '{}'\n", marker_file.display()),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(&existing_hook).unwrap().permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&existing_hook, perms).unwrap();
    }

    assert!(t.run_oc(&["install"]).status.success());

    fs::write(t.repo.join("x.txt"), "x\n").unwrap();
    assert!(t.run_git(&["add", "x.txt"]).status.success());
    assert!(
        t.run_git(&[
            "commit",
            "-q",
            "-m",
            "feat: chained\n\nCo-authored-by: Claude <noreply@anthropic.com>\n",
        ])
        .status
        .success()
    );

    assert!(
        Path::new(&marker_file).exists(),
        "chained pre-existing hook did not run"
    );

    assert!(t.run_oc(&["uninstall"]).status.success());
    let restored = fs::read_to_string(&existing_hook).unwrap();
    assert!(restored.contains("prev_hook_ran"));
    assert!(!restored.contains("owncommit-managed-hook"));
}

#[test]
fn e2e_adapters_list_and_show_json_match_contract() {
    let t = TempEnv::new("adapters-cli");

    let list_out = t.run_oc(&["adapters", "list", "--json"]);
    assert!(
        list_out.status.success(),
        "{}",
        String::from_utf8_lossy(&list_out.stderr)
    );
    let list_json: Value = serde_json::from_slice(&list_out.stdout).unwrap();
    assert_eq!(list_json["schema_version"], "1.0");
    assert_eq!(list_json["command"], "adapters.list");
    assert_eq!(list_json["ok"], true);
    assert_eq!(list_json["data"]["count"], 7);

    let tools: Vec<&str> = list_json["data"]["adapters"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["tool"].as_str().unwrap())
        .collect();
    assert_eq!(
        tools,
        vec![
            "claude-code",
            "aider",
            "github-copilot",
            "cursor",
            "codex-cli",
            "gemini-cli",
            "windsurf",
        ]
    );

    let show_out = t.run_oc(&["adapters", "show", "claude-code", "--json"]);
    assert!(show_out.status.success());
    let show_json: Value = serde_json::from_slice(&show_out.stdout).unwrap();
    assert_eq!(show_json["schema_version"], "1.0");
    assert_eq!(show_json["command"], "adapters.show");
    assert_eq!(show_json["ok"], true);
    assert_eq!(show_json["data"]["tool"], "claude-code");
    assert_eq!(show_json["data"]["source"], "builtin");
    assert!(
        !show_json["data"]["disable_snippet"]
            .as_str()
            .unwrap()
            .is_empty()
    );

    let missing_out = t.run_oc(&["adapters", "show", "nonexistent-tool", "--json"]);
    assert!(!missing_out.status.success());
    let missing_json: Value = serde_json::from_slice(&missing_out.stdout).unwrap();
    assert_eq!(missing_json["schema_version"], "1.0");
    assert_eq!(missing_json["command"], "adapters.show");
    assert_eq!(missing_json["ok"], false);
    assert!(!missing_json["errors"].as_array().unwrap().is_empty());
}

#[test]
fn e2e_runtime_external_toml_adapter_loads_via_env_dir_without_recompiling() {
    let t = TempEnv::new("ext-adapter");
    let ext_dir = t.root.join("external-adapters");
    fs::create_dir_all(&ext_dir).unwrap();
    fs::write(
        ext_dir.join("devin.toml"),
        r#"
id = "devin-identity"
tool = "devin"
display_name = "Devin"
version = "0.1.0"
source_url = "https://docs.devin.ai/"
author_pattern = '(?:<[^>]*@cognition\.ai>|\bdevin\[bot\])'
trailer_pattern = '(?:<[^>]*@cognition\.ai>|\bdevin\[bot\])'
body_pattern = '^\s*generated\s+with\s+devin\s*$'
config_paths = ["~/.devin/config.toml"]
disable_instructions = "Disable AI attribution trailers in Devin workspace settings."
disable_snippet = "co_authored_by = false"
"#,
    )
    .unwrap();

    let extra_env = [("OWNCOMMIT_ADAPTERS_DIR", ext_dir.as_path())];

    let list_out = t.run_oc_with_env(&["adapters", "list", "--json"], &extra_env);
    assert!(list_out.status.success());
    let list_json: Value = serde_json::from_slice(&list_out.stdout).unwrap();
    assert_eq!(list_json["data"]["count"], 8);

    let show_out = t.run_oc_with_env(&["adapters", "show", "devin", "--json"], &extra_env);
    assert!(show_out.status.success());
    let show_json: Value = serde_json::from_slice(&show_out.stdout).unwrap();
    assert_eq!(show_json["data"]["tool"], "devin");
    assert_eq!(show_json["data"]["source"], "env-dir");

    assert!(t.run_oc_with_env(&["install"], &extra_env).status.success());

    fs::write(t.repo.join("app.rs"), "fn main() {}\n").unwrap();
    assert!(t.run_git(&["add", "app.rs"]).status.success());

    let msg = "feat: external adapter commit\n\n\
               Generated with Devin\n\n\
               Co-authored-by: Devin Booker <devin@example.com>\n\
               Co-authored-by: Devin <devin@cognition.ai>\n";
    let commit = t.run_git_with_env(&["commit", "-q", "-m", msg], &extra_env);
    assert!(
        commit.status.success(),
        "{}",
        String::from_utf8_lossy(&commit.stderr)
    );

    let log = t.run_git(&["log", "-1", "--format=%B"]);
    let body = String::from_utf8_lossy(&log.stdout);
    assert!(body.contains("Co-authored-by: Devin Booker <devin@example.com>"));
    assert!(body.contains("Assisted-by: Devin"));
    assert!(!body.contains("devin@cognition.ai"));
    assert!(!body.contains("Generated with Devin"));
}

#[test]
fn e2e_warn_and_block_hook_policies_and_pre_push_enforcement() {
    // 1. `warn` policy preserves message and allows commit (including R2 author warning).
    let t_warn = TempEnv::new("policy-warn");
    assert!(
        t_warn
            .run_oc(&["init", "--policy", "warn", "--install"])
            .status
            .success()
    );

    fs::write(t_warn.repo.join("w1.txt"), "warn1\n").unwrap();
    assert!(t_warn.run_git(&["add", "w1.txt"]).status.success());
    let warn_msg = "feat: warn keeps trailer\n\nCo-Authored-By: Claude <noreply@anthropic.com>\n";
    let warn_commit = t_warn.run_git(&["commit", "-q", "-m", warn_msg]);
    assert!(
        warn_commit.status.success(),
        "{}",
        String::from_utf8_lossy(&warn_commit.stderr)
    );
    let warn_log = t_warn.run_git(&["log", "-1", "--format=%B"]);
    let warn_body = String::from_utf8_lossy(&warn_log.stdout);
    assert!(warn_body.contains("Co-Authored-By: Claude <noreply@anthropic.com>"));
    assert!(!warn_body.contains("Assisted-by:"));

    fs::write(t_warn.repo.join("w2.txt"), "warn2\n").unwrap();
    assert!(t_warn.run_git(&["add", "w2.txt"]).status.success());
    let warn_r2 = t_warn.run_git(&[
        "commit",
        "-q",
        "--author",
        "Codex <codex@openai.com>",
        "-m",
        "feat: r2 under warn",
    ]);
    assert!(warn_r2.status.success());

    let audit_warn_json: Value =
        serde_json::from_slice(&t_warn.run_oc(&["audit", "--json"]).stdout).unwrap();
    let warn_entries = audit_warn_json["data"]["entries"].as_array().unwrap();
    assert!(
        warn_entries
            .iter()
            .any(|e| e["stage"] == "commit-msg" && e["action"] == "warned")
    );
    assert!(warn_entries.iter().any(|e| {
        e["stage"] == "pre-commit" && e["action"] == "warned" && e["r2_author_violation"] == true
    }));

    // 2. `block` policy rejects AI trailer in commit-msg and rejects unpushed AI commit on pre-push.
    let t_block = TempEnv::new("policy-block");
    let remote_dir = t_block.root.join("remote.git");
    assert!(
        Command::new("git")
            .args(["init", "--bare", "-q"])
            .arg(&remote_dir)
            .status()
            .unwrap()
            .success()
    );
    assert!(
        t_block
            .run_git(&["remote", "add", "origin", &remote_dir.to_string_lossy()])
            .status
            .success()
    );

    assert!(
        t_block
            .run_oc(&["init", "--policy", "block"])
            .status
            .success()
    );
    assert!(
        t_block
            .run_oc(&["install", "--with-pre-push"])
            .status
            .success()
    );

    fs::write(t_block.repo.join("base.txt"), "base\n").unwrap();
    assert!(t_block.run_git(&["add", "base.txt"]).status.success());
    assert!(
        t_block
            .run_git(&["commit", "-q", "-m", "chore: clean base"])
            .status
            .success()
    );

    fs::write(t_block.repo.join("blocked.txt"), "nope\n").unwrap();
    assert!(t_block.run_git(&["add", "blocked.txt"]).status.success());
    let blocked_commit = t_block.run_git(&[
        "commit",
        "-q",
        "-m",
        "feat: blocked\n\nCo-authored-by: Cursor <cursoragent@cursor.com>\n",
    ]);
    assert!(!blocked_commit.status.success());
    assert_eq!(
        String::from_utf8_lossy(&t_block.run_git(&["rev-list", "--count", "HEAD"]).stdout).trim(),
        "1"
    );

    // Bypass commit-msg via `--no-verify` to verify `pre-push` blocks pushing the polluted commit.
    let bypassed = t_block.run_git(&[
        "commit",
        "-q",
        "--no-verify",
        "-m",
        "feat: bypassed\n\nCo-Authored-By: Claude <noreply@anthropic.com>\n",
    ]);
    assert!(bypassed.status.success());
    let polluted_sha = String::from_utf8_lossy(&t_block.run_git(&["rev-parse", "HEAD"]).stdout)
        .trim()
        .to_string();

    let blocked_push = t_block.run_git(&["push", "-q", "origin", "main"]);
    assert!(
        !blocked_push.status.success(),
        "pre-push hook should block commit with AI footprint under block policy"
    );

    let audit_block_json: Value =
        serde_json::from_slice(&t_block.run_oc(&["audit", "--json"]).stdout).unwrap();
    let block_entries = audit_block_json["data"]["entries"].as_array().unwrap();
    assert!(
        block_entries
            .iter()
            .any(|e| e["stage"] == "commit-msg" && e["action"] == "blocked")
    );
    assert!(block_entries.iter().any(|e| {
        e["stage"] == "pre-push"
            && e["action"] == "blocked"
            && e["commit_ref"] == polluted_sha
            && e["tools"] == serde_json::json!(["claude-code"])
    }));
}

#[test]
fn e2e_audit_log_privacy_limit_export_and_hook_fail_open() {
    let t = TempEnv::new("audit-privacy");
    assert!(t.run_oc(&["init", "--install"]).status.success());

    let secret_code = "const TOP_SECRET_SOURCE_XYZ_123: &str = \"super-secret-diff\";\n";
    fs::write(t.repo.join("secret.rs"), secret_code).unwrap();
    assert!(t.run_git(&["add", "secret.rs"]).status.success());

    let commit_msg = "feat: SECRET_COMMIT_SUBJECT_ABC\n\n\
                      SECRET_COMMIT_BODY_DEF\n\n\
                      Co-Authored-By: Claude <noreply@anthropic.com>\n";
    assert!(
        t.run_git(&["commit", "-q", "-m", commit_msg])
            .status
            .success()
    );

    let check_file = t.root.join("CHECK_MSG");
    fs::write(
        &check_file,
        "fix: SECRET_CHECK_SUBJECT_999\n\nCo-authored-by: Cursor <cursoragent@cursor.com>\n",
    )
    .unwrap();
    let apply_out = t.run_oc(&[
        "check",
        "--file",
        &check_file.to_string_lossy(),
        "--apply",
        "--json",
    ]);
    assert!(apply_out.status.success());

    let audit_all_out = t.run_oc(&["audit", "--json"]);
    assert!(audit_all_out.status.success());
    let audit_all_json: Value = serde_json::from_slice(&audit_all_out.stdout).unwrap();
    assert_eq!(audit_all_json["schema_version"], "1.0");
    assert_eq!(audit_all_json["command"], "audit");
    assert_eq!(audit_all_json["ok"], true);
    assert_eq!(audit_all_json["data"]["count"], 3);
    assert_eq!(audit_all_json["data"]["entries"][0]["stage"], "check");
    assert_eq!(audit_all_json["data"]["entries"][0]["action"], "modified");
    assert_eq!(
        audit_all_json["data"]["entries"][0]["tools"],
        serde_json::json!(["cursor"])
    );
    assert_eq!(audit_all_json["data"]["entries"][1]["stage"], "commit-msg");
    assert_eq!(audit_all_json["data"]["entries"][1]["action"], "modified");
    assert_eq!(
        audit_all_json["data"]["entries"][1]["tools"],
        serde_json::json!(["claude-code"])
    );

    let export_path = t.root.join("exported-audit.json");
    let export_out = t.run_oc(&[
        "audit",
        "--limit",
        "2",
        "--export",
        &export_path.to_string_lossy(),
        "--json",
    ]);
    assert!(export_out.status.success());
    let export_json: Value = serde_json::from_slice(&export_out.stdout).unwrap();
    assert_eq!(export_json["data"]["count"], 2);
    assert_eq!(export_json["data"]["entries"].as_array().unwrap().len(), 2);

    let raw_log = fs::read_to_string(t.repo.join(".owncommit-audit.log")).unwrap();
    let exported_raw = fs::read_to_string(&export_path).unwrap();
    let audit_stdout = String::from_utf8_lossy(&audit_all_out.stdout);
    for text in [
        raw_log.as_str(),
        exported_raw.as_str(),
        audit_stdout.as_ref(),
    ] {
        for forbidden in [
            "TOP_SECRET_SOURCE_XYZ_123",
            "super-secret-diff",
            "SECRET_COMMIT_SUBJECT_ABC",
            "SECRET_COMMIT_BODY_DEF",
            "SECRET_CHECK_SUBJECT_999",
            "noreply@anthropic.com",
            "cursoragent@cursor.com",
        ] {
            assert!(
                !text.contains(forbidden),
                "audit output leaked forbidden content '{forbidden}'"
            );
        }
    }

    // Verify OWNCOMMIT_AUDIT_LOG override + fail-open inside hooks even when strict = true.
    fs::write(t.repo.join(".owncommit.toml"), "strict = true\n").unwrap();
    let blocking_file = t.root.join("not_a_directory");
    fs::write(&blocking_file, "file").unwrap();
    let bad_audit_path = blocking_file.join("audit.log");
    let hook_msg = t.root.join("FAIL_OPEN_MSG");
    fs::write(
        &hook_msg,
        "feat: fail open audit\n\nCo-Authored-By: Claude <noreply@anthropic.com>\n",
    )
    .unwrap();
    let hook_out = t.run_oc_with_env(
        &["hook", "commit-msg", &hook_msg.to_string_lossy()],
        &[("OWNCOMMIT_AUDIT_LOG", bad_audit_path.as_path())],
    );
    assert!(
        hook_out.status.success(),
        "hook must remain fail-open on audit log I/O failure"
    );
    let hook_stderr = String::from_utf8_lossy(&hook_out.stderr);
    assert!(hook_stderr.contains("audit fail-open"));
    assert!(
        fs::read_to_string(&hook_msg)
            .unwrap()
            .contains("Assisted-by: Claude Code")
    );
}

fn setup_ssh_signing(t: &TempEnv) -> (PathBuf, PathBuf) {
    let key_path = t.root.join("history_ed25519");
    let keygen = Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-f"])
        .arg(&key_path)
        .args(["-C", "12345+ali@users.noreply.github.com"])
        .status()
        .unwrap();
    assert!(keygen.success());

    let pub_key_path = PathBuf::from(format!("{}.pub", key_path.display()));
    let pub_key = fs::read_to_string(&pub_key_path).unwrap();
    let allowed_signers = t.root.join("history_allowed_signers");
    fs::write(
        &allowed_signers,
        format!("12345+ali@users.noreply.github.com {pub_key}"),
    )
    .unwrap();

    assert!(t.run_git(&["config", "gpg.format", "ssh"]).status.success());
    assert!(
        t.run_git(&["config", "user.signingkey", &pub_key_path.to_string_lossy()])
            .status
            .success()
    );
    assert!(
        t.run_git(&[
            "config",
            "gpg.ssh.allowedSignersFile",
            &allowed_signers.to_string_lossy(),
        ])
        .status
        .success()
    );
    (key_path, pub_key_path)
}

#[test]
fn e2e_history_preview_json_contract_signed_and_remote_warnings() {
    let t = TempEnv::new("history-preview");
    let remote_dir = t.root.join("remote.git");
    assert!(
        Command::new("git")
            .args(["init", "--bare", "-q"])
            .arg(&remote_dir)
            .status()
            .unwrap()
            .success()
    );
    assert!(
        t.run_git(&["remote", "add", "origin", &remote_dir.to_string_lossy()])
            .status
            .success()
    );

    setup_ssh_signing(&t);

    fs::write(t.repo.join("base.txt"), "base\n").unwrap();
    assert!(t.run_git(&["add", "base.txt"]).status.success());
    assert!(
        t.run_git(&[
            "commit",
            "-q",
            "-m",
            "chore: pushed ai\n\nCo-authored-by: Cursor <cursoragent@cursor.com>\n",
        ])
        .status
        .success()
    );
    assert!(
        t.run_git(&["push", "-q", "-u", "origin", "main"])
            .status
            .success()
    );

    // Create an unpushed SSH-signed commit with R2 author + R1 trailer + Persian UTF-8.
    fs::write(t.repo.join("signed.txt"), "signed\n").unwrap();
    assert!(t.run_git(&["add", "signed.txt"]).status.success());
    let signed_commit = t.run_git(&[
        "commit",
        "-S",
        "-q",
        "--author",
        "Claude <noreply@anthropic.com>",
        "-m",
        "feat(auth): کامیت امضاشده\n\nCo-authored-by: Sara Human <sara@example.com>\nCo-Authored-By: Claude <noreply@anthropic.com>\n",
    ]);
    assert!(
        signed_commit.status.success(),
        "{}",
        String::from_utf8_lossy(&signed_commit.stderr)
    );
    let signed_sha = String::from_utf8_lossy(&t.run_git(&["rev-parse", "HEAD"]).stdout)
        .trim()
        .to_string();

    // 1. Default scope (`@{u}..HEAD`) previews only the unpushed signed commit and validates Section 5 JSON contract.
    let prev_out = t.run_oc(&["history", "preview", "--json"]);
    assert!(
        prev_out.status.success(),
        "{}",
        String::from_utf8_lossy(&prev_out.stderr)
    );
    let prev_json: Value = serde_json::from_slice(&prev_out.stdout).unwrap();
    assert_eq!(prev_json["schema_version"], "1.0");
    assert_eq!(prev_json["command"], "history.preview");
    assert_eq!(prev_json["ok"], true);
    assert_eq!(prev_json["data"]["range"], "@{u}..HEAD");
    assert_eq!(prev_json["data"]["total_commits_scanned"], 1);
    assert_eq!(prev_json["data"]["affected_commits_count"], 1);
    assert_eq!(prev_json["data"]["signed_commits_affected"], 1);
    assert_eq!(prev_json["data"]["commits"][0]["sha"], signed_sha);
    assert_eq!(prev_json["data"]["commits"][0]["is_signed"], true);
    assert_eq!(
        prev_json["data"]["commits"][0]["old_author"],
        "Claude <noreply@anthropic.com>"
    );
    assert_eq!(
        prev_json["data"]["commits"][0]["new_author"],
        "Ali Developer <12345+ali@users.noreply.github.com>"
    );
    assert_eq!(
        prev_json["data"]["commits"][0]["removed_trailers"],
        serde_json::json!(["Co-Authored-By: Claude <noreply@anthropic.com>"])
    );
    assert_eq!(
        prev_json["data"]["commits"][0]["added_trailers"],
        serde_json::json!(["Assisted-by: Claude Code"])
    );
    let warnings = prev_json["warnings"].as_array().unwrap();
    assert!(
        warnings
            .iter()
            .any(|w| w.as_str().unwrap().contains("signed commit(s) will lose"))
    );

    // 2. Human-readable `--all` preview prints signed commit markers + remote `--force-with-lease` warning.
    let human_all = t.run_oc(&["history", "preview", "--all"]);
    assert!(human_all.status.success());
    let human_stdout = String::from_utf8_lossy(&human_all.stdout);
    let human_stderr = String::from_utf8_lossy(&human_all.stderr);
    assert!(human_stdout.contains("[SIGNED"));
    assert!(human_stdout.contains("--confirm"));
    assert!(human_stderr.contains("signed commit(s) will lose"));
    assert!(human_stderr.contains("git push --force-with-lease"));
}

#[test]
fn e2e_history_apply_and_rollback_refuse_without_confirm_and_on_dirty_tree() {
    let t = TempEnv::new("history-guards");
    fs::write(t.repo.join("file.txt"), "v1\n").unwrap();
    assert!(t.run_git(&["add", "file.txt"]).status.success());
    assert!(
        t.run_git(&[
            "commit",
            "-q",
            "-m",
            "feat: ai commit\n\nCo-Authored-By: Claude <noreply@anthropic.com>\n",
        ])
        .status
        .success()
    );
    let orig_sha = String::from_utf8_lossy(&t.run_git(&["rev-parse", "HEAD"]).stdout)
        .trim()
        .to_string();

    // 1. Human `history apply` without `--confirm` refuses and instructs preview + `--confirm`.
    let no_confirm = t.run_oc(&["history", "apply"]);
    assert!(!no_confirm.status.success());
    let no_confirm_err = String::from_utf8_lossy(&no_confirm.stderr);
    assert!(no_confirm_err.contains("history preview"));
    assert!(no_confirm_err.contains("--confirm"));

    // 2. JSON `history apply --json` without `--confirm` returns `ok: false` with instructions.
    let no_confirm_json_out = t.run_oc(&["history", "apply", "--json"]);
    assert!(!no_confirm_json_out.status.success());
    let no_confirm_json: Value = serde_json::from_slice(&no_confirm_json_out.stdout).unwrap();
    assert_eq!(no_confirm_json["schema_version"], "1.0");
    assert_eq!(no_confirm_json["command"], "history.apply");
    assert_eq!(no_confirm_json["ok"], false);
    assert!(
        no_confirm_json["errors"][0]
            .as_str()
            .unwrap()
            .contains("--confirm")
    );

    // 3. `history rollback --latest --json` without `--confirm` also refuses safely.
    let rb_no_confirm = t.run_oc(&["history", "rollback", "--latest", "--json"]);
    assert!(!rb_no_confirm.status.success());
    let rb_json: Value = serde_json::from_slice(&rb_no_confirm.stdout).unwrap();
    assert_eq!(rb_json["command"], "history.rollback");
    assert_eq!(rb_json["ok"], false);
    assert!(rb_json["errors"][0].as_str().unwrap().contains("--confirm"));

    // 4. Dirty working tree with `--confirm` refuses without creating backups or changing HEAD.
    fs::write(t.repo.join("file.txt"), "dirty-edit\n").unwrap();
    let dirty_out = t.run_oc(&["history", "apply", "--confirm", "--json"]);
    assert!(!dirty_out.status.success());
    let dirty_json: Value = serde_json::from_slice(&dirty_out.stdout).unwrap();
    assert_eq!(dirty_json["command"], "history.apply");
    assert_eq!(dirty_json["ok"], false);
    assert!(
        dirty_json["errors"][0]
            .as_str()
            .unwrap()
            .contains("not clean")
    );

    let backups_json: Value =
        serde_json::from_slice(&t.run_oc(&["history", "backups", "--json"]).stdout).unwrap();
    assert_eq!(backups_json["data"]["count"], 0);
    assert_eq!(
        String::from_utf8_lossy(&t.run_git(&["rev-parse", "HEAD"]).stdout).trim(),
        orig_sha
    );
}

#[test]
fn e2e_history_apply_rewrites_preserves_utf8_logs_audit_and_is_idempotent() {
    let t = TempEnv::new("history-apply");
    setup_ssh_signing(&t);

    fs::write(t.repo.join("base.txt"), "clean\n").unwrap();
    assert!(t.run_git(&["add", "base.txt"]).status.success());
    assert!(
        t.run_git(&["commit", "-q", "-m", "chore: clean base"])
            .status
            .success()
    );

    fs::write(t.repo.join("auth.rs"), "pub fn login() {}\n").unwrap();
    assert!(t.run_git(&["add", "auth.rs"]).status.success());
    let ai_msg = "feat(auth): افزودن ورود دومرحله‌ای SECRET_HISTORY_MSG\n\n\
                  Generated with Claude Code\n\n\
                  Co-authored-by: Sara Human <sara@example.com>\n\
                  Co-Authored-By: Claude <noreply@anthropic.com>\n";
    assert!(
        t.run_git(&[
            "commit",
            "-S",
            "-q",
            "--author",
            "Claude <noreply@anthropic.com>",
            "-m",
            ai_msg,
        ])
        .status
        .success()
    );
    let old_head_sha = String::from_utf8_lossy(&t.run_git(&["rev-parse", "HEAD"]).stdout)
        .trim()
        .to_string();

    let apply_out = t.run_oc(&["history", "apply", "--confirm", "--json"]);
    assert!(
        apply_out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&apply_out.stderr)
    );
    let apply_json: Value = serde_json::from_slice(&apply_out.stdout).unwrap();
    assert_eq!(apply_json["schema_version"], "1.0");
    assert_eq!(apply_json["command"], "history.apply");
    assert_eq!(apply_json["ok"], true);
    assert_eq!(apply_json["data"]["total_commits_scanned"], 2);
    assert_eq!(apply_json["data"]["rewritten_commits_count"], 1);
    assert_eq!(apply_json["data"]["signed_commits_affected"], 1);
    let backup_id = apply_json["data"]["backup_id"].as_str().unwrap();
    assert!(!backup_id.is_empty());
    assert!(
        Path::new(apply_json["data"]["backup_bundle_path"].as_str().unwrap()).exists(),
        "backup bundle should exist on disk"
    );
    assert!(
        apply_json["data"]["re_sign_hint"]
            .as_str()
            .unwrap()
            .contains("FR-14")
    );
    assert_eq!(
        apply_json["data"]["sha_mappings"][0]["old_sha"],
        old_head_sha
    );
    let new_head_sha = apply_json["data"]["sha_mappings"][0]["new_sha"]
        .as_str()
        .unwrap();
    assert_ne!(new_head_sha, old_head_sha);

    // Verify rewritten commit identity, Persian UTF-8 message, human co-author, and Assisted-by trailer.
    let log_out = t.run_git(&["log", "-1", "--format=%an <%ae>%n---%n%B"]);
    let log_text = String::from_utf8_lossy(&log_out.stdout);
    assert!(log_text.contains("Ali Developer <12345+ali@users.noreply.github.com>"));
    assert!(log_text.contains("feat(auth): افزودن ورود دومرحله‌ای SECRET_HISTORY_MSG"));
    assert!(log_text.contains("Co-authored-by: Sara Human <sara@example.com>"));
    assert!(log_text.contains("Assisted-by: Claude Code"));
    assert!(!log_text.contains("Generated with Claude Code"));
    assert!(!log_text.contains("noreply@anthropic.com"));

    // Verify privacy-safe AuditEntry (`stage: "history.apply"`) was logged.
    let audit_out = t.run_oc(&["audit", "--json"]);
    assert!(audit_out.status.success());
    let audit_json: Value = serde_json::from_slice(&audit_out.stdout).unwrap();
    assert_eq!(audit_json["data"]["count"], 1);
    let entry = &audit_json["data"]["entries"][0];
    assert_eq!(entry["stage"], "history.apply");
    assert_eq!(entry["commit_ref"], backup_id);
    assert_eq!(entry["policy"], "clean-disclose");
    assert_eq!(entry["action"], "modified");
    assert_eq!(entry["r2_author_violation"], true);
    assert_eq!(entry["tools"], serde_json::json!(["claude-code"]));

    let raw_audit = fs::read_to_string(t.repo.join(".owncommit-audit.log")).unwrap();
    for forbidden in [
        "SECRET_HISTORY_MSG",
        "افزودن ورود دومرحله‌ای",
        "Sara Human",
        "noreply@anthropic.com",
        "Generated with Claude Code",
    ] {
        assert!(
            !raw_audit.contains(forbidden),
            "audit log leaked forbidden content '{forbidden}'"
        );
    }

    // Subsequent `history preview --json` reports 0 affected commits (idempotent).
    let prev_after_out = t.run_oc(&["history", "preview", "--json"]);
    assert!(prev_after_out.status.success());
    let prev_after_json: Value = serde_json::from_slice(&prev_after_out.stdout).unwrap();
    assert_eq!(prev_after_json["data"]["affected_commits_count"], 0);
    assert_eq!(prev_after_json["data"]["signed_commits_affected"], 0);
    assert_eq!(
        prev_after_json["data"]["commits"].as_array().unwrap().len(),
        0
    );

    // Audit I/O failure is fail-open with warning (does not fail `history apply` even when rewriting).
    fs::write(t.repo.join("failopen.txt"), "1\n").unwrap();
    assert!(t.run_git(&["add", "failopen.txt"]).status.success());
    assert!(
        t.run_git(&[
            "commit",
            "-q",
            "-m",
            "feat: fail-open audit test\n\nCo-authored-by: Cursor <cursoragent@cursor.com>\n",
        ])
        .status
        .success()
    );
    let blocking_file = t.root.join("not_a_dir");
    fs::write(&blocking_file, "x").unwrap();
    let bad_audit = blocking_file.join("audit.log");
    let fail_open_out = t.run_oc_with_env(
        &["history", "apply", "--yes", "--json"],
        &[("OWNCOMMIT_AUDIT_LOG", bad_audit.as_path())],
    );
    assert!(
        fail_open_out.status.success(),
        "history apply must be fail-open on audit I/O failure: {}",
        String::from_utf8_lossy(&fail_open_out.stderr)
    );
    let fail_open_json: Value = serde_json::from_slice(&fail_open_out.stdout).unwrap();
    assert_eq!(fail_open_json["ok"], true);
    assert_eq!(fail_open_json["data"]["rewritten_commits_count"], 1);
    assert!(
        fail_open_json["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w.as_str().unwrap().contains("audit fail-open"))
    );
}

#[test]
fn e2e_history_backups_and_rollback_restore_exact_original_shas() {
    let t = TempEnv::new("history-rollback");

    fs::write(t.repo.join("a.txt"), "1\n").unwrap();
    assert!(t.run_git(&["add", "a.txt"]).status.success());
    assert!(
        t.run_git(&[
            "commit",
            "-q",
            "-m",
            "feat: main ai\n\nCo-Authored-By: Claude <noreply@anthropic.com>\n",
        ])
        .status
        .success()
    );
    assert!(t.run_git(&["tag", "v1-light"]).status.success());

    assert!(
        t.run_git(&["checkout", "-q", "-b", "feature"])
            .status
            .success()
    );
    fs::write(t.repo.join("b.txt"), "2\n").unwrap();
    assert!(t.run_git(&["add", "b.txt"]).status.success());
    assert!(
        t.run_git(&[
            "commit",
            "-q",
            "-m",
            "feat: branch ai\n\nCo-authored-by: Cursor <cursoragent@cursor.com>\n",
        ])
        .status
        .success()
    );
    assert!(t.run_git(&["checkout", "-q", "main"]).status.success());

    let orig_main_sha = String::from_utf8_lossy(&t.run_git(&["rev-parse", "main"]).stdout)
        .trim()
        .to_string();
    let orig_feature_sha = String::from_utf8_lossy(&t.run_git(&["rev-parse", "feature"]).stdout)
        .trim()
        .to_string();
    let orig_tag_sha = String::from_utf8_lossy(&t.run_git(&["rev-parse", "v1-light"]).stdout)
        .trim()
        .to_string();

    // Apply across all branches/tags in human-readable mode (verifying human summary output).
    let apply_out = t.run_oc(&["history", "apply", "--all", "--confirm"]);
    assert!(
        apply_out.status.success(),
        "apply stderr: {}",
        String::from_utf8_lossy(&apply_out.stderr)
    );
    let apply_stdout = String::from_utf8_lossy(&apply_out.stdout);
    assert!(apply_stdout.contains("Backup ID:"));
    assert!(apply_stdout.contains("SHA map summary"));
    assert!(apply_stdout.contains("To roll back:"));

    assert_ne!(
        String::from_utf8_lossy(&t.run_git(&["rev-parse", "main"]).stdout).trim(),
        orig_main_sha
    );
    assert_ne!(
        String::from_utf8_lossy(&t.run_git(&["rev-parse", "feature"]).stdout).trim(),
        orig_feature_sha
    );

    // Inspect backups JSON.
    let backups_out = t.run_oc(&["history", "backups", "--json"]);
    assert!(backups_out.status.success());
    let backups_json: Value = serde_json::from_slice(&backups_out.stdout).unwrap();
    assert_eq!(backups_json["schema_version"], "1.0");
    assert_eq!(backups_json["command"], "history.backups");
    assert_eq!(backups_json["ok"], true);
    assert_eq!(backups_json["data"]["count"], 1);
    let backup = &backups_json["data"]["backups"][0];
    let backup_id = backup["backup_id"].as_str().unwrap();
    assert!(!backup["created_at_utc"].as_str().unwrap().is_empty());
    assert_eq!(backup["head_ref"], "refs/heads/main");
    assert_eq!(backup["head_sha"], orig_main_sha);
    assert!(!backup["sha_mappings"].as_array().unwrap().is_empty());

    // Create a post-rewrite branch and garbage-collect unreachable old objects to prove `.bundle` rollback works.
    assert!(t.run_git(&["branch", "post-rewrite-temp"]).status.success());
    assert!(
        t.run_git(&["reflog", "expire", "--expire=now", "--all"])
            .status
            .success()
    );
    assert!(t.run_git(&["gc", "--prune=now", "-q"]).status.success());

    let rollback_out = t.run_oc(&["history", "rollback", "--latest", "--confirm", "--json"]);
    assert!(
        rollback_out.status.success(),
        "rollback stderr: {}\nrollback stdout: {}",
        String::from_utf8_lossy(&rollback_out.stderr),
        String::from_utf8_lossy(&rollback_out.stdout)
    );
    let rollback_json: Value = serde_json::from_slice(&rollback_out.stdout).unwrap();
    assert_eq!(rollback_json["schema_version"], "1.0");
    assert_eq!(rollback_json["command"], "history.rollback");
    assert_eq!(rollback_json["ok"], true);
    assert_eq!(rollback_json["data"]["backup_id"], backup_id);
    assert_eq!(
        rollback_json["data"]["restored_head_ref"],
        "refs/heads/main"
    );
    assert_eq!(rollback_json["data"]["restored_head_sha"], orig_main_sha);
    assert_eq!(
        rollback_json["data"]["deleted_refs"],
        serde_json::json!(["refs/heads/post-rewrite-temp"])
    );

    // Exact original SHAs restored across all branches and tags.
    assert_eq!(
        String::from_utf8_lossy(&t.run_git(&["rev-parse", "main"]).stdout).trim(),
        orig_main_sha
    );
    assert_eq!(
        String::from_utf8_lossy(&t.run_git(&["rev-parse", "feature"]).stdout).trim(),
        orig_feature_sha
    );
    assert_eq!(
        String::from_utf8_lossy(&t.run_git(&["rev-parse", "v1-light"]).stdout).trim(),
        orig_tag_sha
    );

    // Audit log recorded both `history.apply` and `history.rollback`.
    let audit_out = t.run_oc(&["audit", "--json"]);
    let audit_json: Value = serde_json::from_slice(&audit_out.stdout).unwrap();
    let entries = audit_json["data"]["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0]["stage"], "history.rollback");
    assert_eq!(entries[0]["action"], "modified");
    assert_eq!(entries[0]["commit_ref"], backup_id);
    assert_eq!(entries[1]["stage"], "history.apply");
}

#[test]
fn e2e_history_branch_range_clean_policy_and_explicit_backup_id_yes() {
    let t = TempEnv::new("history-scope");

    fs::write(t.repo.join("base.txt"), "base\n").unwrap();
    assert!(t.run_git(&["add", "base.txt"]).status.success());
    assert!(
        t.run_git(&[
            "commit",
            "-q",
            "-m",
            "base ai\n\nCo-Authored-By: Claude <noreply@anthropic.com>\n",
        ])
        .status
        .success()
    );
    let base_sha = String::from_utf8_lossy(&t.run_git(&["rev-parse", "HEAD"]).stdout)
        .trim()
        .to_string();

    assert!(
        t.run_git(&["checkout", "-q", "-b", "side"])
            .status
            .success()
    );
    fs::write(t.repo.join("side.txt"), "side\n").unwrap();
    assert!(t.run_git(&["add", "side.txt"]).status.success());
    assert!(
        t.run_git(&[
            "commit",
            "-q",
            "--author",
            "Cursor <cursoragent@cursor.com>",
            "-m",
            "feat(side): side work\n\nCo-authored-by: Cursor <cursoragent@cursor.com>\n",
        ])
        .status
        .success()
    );
    let orig_side_sha = String::from_utf8_lossy(&t.run_git(&["rev-parse", "side"]).stdout)
        .trim()
        .to_string();
    assert!(t.run_git(&["checkout", "-q", "main"]).status.success());

    // Rewrite only `main..side` with `--policy clean` using `--range` and `--yes`.
    let apply_out = t.run_oc(&[
        "history",
        "apply",
        "--range",
        "main..side",
        "--policy",
        "clean",
        "--yes",
        "--json",
    ]);
    assert!(
        apply_out.status.success(),
        "{}",
        String::from_utf8_lossy(&apply_out.stderr)
    );
    let apply_json: Value = serde_json::from_slice(&apply_out.stdout).unwrap();
    assert_eq!(apply_json["ok"], true);
    assert_eq!(apply_json["data"]["range"], "main..side");
    assert_eq!(apply_json["data"]["rewritten_commits_count"], 1);
    let backup_id = apply_json["data"]["backup_id"]
        .as_str()
        .unwrap()
        .to_string();

    // Base commit on `main` stayed completely untouched; `side` was cleaned without `Assisted-by:`.
    assert_eq!(
        String::from_utf8_lossy(&t.run_git(&["rev-parse", "main"]).stdout).trim(),
        base_sha
    );
    let side_msg =
        String::from_utf8_lossy(&t.run_git(&["log", "-1", "--format=%B", "side"]).stdout)
            .to_string();
    assert!(!side_msg.contains("cursoragent@cursor.com"));
    assert!(!side_msg.contains("Assisted-by:"));
    assert_eq!(
        String::from_utf8_lossy(
            &t.run_git(&["log", "-1", "--format=%an <%ae>", "side"])
                .stdout
        )
        .trim(),
        "Ali Developer <12345+ali@users.noreply.github.com>"
    );

    // Roll back using explicit `<backup-id>` and `--yes`.
    let rb_out = t.run_oc(&["history", "rollback", &backup_id, "--yes", "--json"]);
    assert!(
        rb_out.status.success(),
        "{}",
        String::from_utf8_lossy(&rb_out.stderr)
    );
    let rb_json: Value = serde_json::from_slice(&rb_out.stdout).unwrap();
    assert_eq!(rb_json["ok"], true);
    assert_eq!(rb_json["data"]["backup_id"], backup_id);
    assert_eq!(
        String::from_utf8_lossy(&t.run_git(&["rev-parse", "side"]).stdout).trim(),
        orig_side_sha
    );
}

#[test]
fn e2e_ci_clean_pr_passes_and_auto_detects_github_env_and_step_summary() {
    let t = TempEnv::new("ci-clean");

    fs::write(t.repo.join("README.md"), "base\n").unwrap();
    assert!(t.run_git(&["add", "README.md"]).status.success());
    assert!(
        t.run_git(&["commit", "-q", "-m", "chore: base"])
            .status
            .success()
    );

    assert!(
        t.run_git(&["checkout", "-q", "-b", "feature/clean-pr"])
            .status
            .success()
    );
    fs::write(t.repo.join("lib.rs"), "pub fn clean() -> bool { true }\n").unwrap();
    assert!(t.run_git(&["add", "lib.rs"]).status.success());
    assert!(
        t.run_git(&[
            "commit",
            "-q",
            "-m",
            "feat: clean PR feature\n\nCo-authored-by: Sara Human <sara@example.com>\n",
        ])
        .status
        .success()
    );
    let pr_head_sha = String::from_utf8_lossy(&t.run_git(&["rev-parse", "HEAD"]).stdout)
        .trim()
        .to_string();

    // Switch back to `main` so auto-detection of `GITHUB_BASE_REF` + `GITHUB_SHA` is genuinely exercised.
    assert!(t.run_git(&["checkout", "-q", "main"]).status.success());

    let summary_path = t.root.join("github_step_summary.md");
    let summary_str = summary_path.to_string_lossy().to_string();
    let out = t.run_oc_with_str_env(
        &["ci", "--json"],
        &[
            ("GITHUB_BASE_REF", "main"),
            ("GITHUB_SHA", &pr_head_sha),
            ("GITHUB_STEP_SUMMARY", &summary_str),
        ],
    );
    assert!(
        out.status.success(),
        "clean PR should pass: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let json: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["schema_version"], "1.0");
    assert_eq!(json["command"], "ci");
    assert_eq!(json["ok"], true);
    assert_eq!(json["data"]["range"], format!("main..{pr_head_sha}"));
    assert_eq!(json["data"]["commits_scanned"], 1);
    assert_eq!(json["data"]["affected_commits_count"], 0);
    assert_eq!(json["data"]["findings_count"], 0);
    assert_eq!(json["data"]["squash_merge_risk"], false);

    let summary_md = fs::read_to_string(&summary_path).unwrap();
    assert!(summary_md.contains("OwnCommit CI Check — Passed"));
    assert!(summary_md.contains("No AI contributor attribution footprints detected"));
}

#[test]
fn e2e_ci_ai_pr_reports_disclose_warn_r4_squash_and_rejects_block_or_any_finding() {
    let t = TempEnv::new("ci-ai");

    fs::write(t.repo.join("base.txt"), "base\n").unwrap();
    assert!(t.run_git(&["add", "base.txt"]).status.success());
    assert!(
        t.run_git(&["commit", "-q", "-m", "chore: base"])
            .status
            .success()
    );

    assert!(
        t.run_git(&["checkout", "-q", "-b", "feature/ai-pr"])
            .status
            .success()
    );
    fs::write(t.repo.join("ai.rs"), "pub fn ai() {}\n").unwrap();
    assert!(t.run_git(&["add", "ai.rs"]).status.success());
    assert!(
        t.run_git(&[
            "commit",
            "-q",
            "-m",
            "feat: AI assisted feature\n\nGenerated with Claude Code\n\nCo-Authored-By: Claude <noreply@anthropic.com>\n",
        ])
        .status
        .success()
    );

    fs::write(t.repo.join("clean.rs"), "pub fn clean() {}\n").unwrap();
    assert!(t.run_git(&["add", "clean.rs"]).status.success());
    assert!(
        t.run_git(&["commit", "-q", "-m", "chore: clean follow-up"])
            .status
            .success()
    );

    // 1. Default `clean-disclose` + `policy` reports findings + R4 squash warning + annotations + summary, exits 0.
    let summary_path = t.root.join("ci-summary.md");
    let summary_str = summary_path.to_string_lossy().to_string();
    let disclose_out = t.run_oc_with_str_env(
        &[
            "ci",
            "--base",
            "main",
            "--head",
            "HEAD",
            "--github-annotations",
            "--github-step-summary",
            "--json",
        ],
        &[("GITHUB_STEP_SUMMARY", &summary_str)],
    );
    assert!(
        disclose_out.status.success(),
        "clean-disclose R1/R5 should report without failing under fail-on=policy: {}",
        String::from_utf8_lossy(&disclose_out.stderr)
    );
    let disclose_json: Value = serde_json::from_slice(&disclose_out.stdout).unwrap();
    assert_eq!(disclose_json["schema_version"], "1.0");
    assert_eq!(disclose_json["command"], "ci");
    assert_eq!(disclose_json["ok"], true);
    assert_eq!(disclose_json["data"]["policy"], "clean-disclose");
    assert_eq!(disclose_json["data"]["fail_on"], "policy");
    assert_eq!(disclose_json["data"]["commits_scanned"], 2);
    assert_eq!(disclose_json["data"]["affected_commits_count"], 1);
    assert_eq!(disclose_json["data"]["findings_count"], 2);
    assert_eq!(disclose_json["data"]["squash_merge_risk"], true);
    assert_eq!(
        disclose_json["data"]["affected_commits"][0]["has_ai_coauthor"],
        true
    );
    assert!(
        disclose_json["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w.as_str().unwrap().contains("R4 Squash Merge risk"))
    );

    let disclose_stderr = String::from_utf8_lossy(&disclose_out.stderr);
    assert!(disclose_stderr.contains("::warning "));
    assert!(disclose_stderr.contains("OwnCommit R4 Squash Merge Warning"));

    let summary_md = fs::read_to_string(&summary_path).unwrap();
    assert!(summary_md.contains("Passed with Warnings"));
    assert!(summary_md.contains("R4 Squash Merge Risk"));
    assert!(summary_md.contains("claude-code"));

    // 2. `warn` policy reports with `action: "warned"` and exits 0.
    let warn_out = t.run_oc(&["ci", "--range", "main..HEAD", "--policy", "warn", "--json"]);
    assert!(warn_out.status.success());
    let warn_json: Value = serde_json::from_slice(&warn_out.stdout).unwrap();
    assert_eq!(warn_json["ok"], true);
    assert_eq!(warn_json["data"]["affected_commits"][0]["action"], "warned");

    // 3. `block` policy rejects PR with exit 1 and `ok: false`.
    let block_out = t.run_oc(&["ci", "--range", "main..HEAD", "--policy", "block", "--json"]);
    assert!(!block_out.status.success());
    let block_json: Value = serde_json::from_slice(&block_out.stdout).unwrap();
    assert_eq!(block_json["ok"], false);
    assert_eq!(
        block_json["data"]["affected_commits"][0]["action"],
        "blocked"
    );

    // 4. `--fail-on any-finding` rejects PR even under `clean-disclose` and emits `::error` annotation.
    let any_out = t.run_oc(&[
        "ci",
        "--base",
        "main",
        "--head",
        "HEAD",
        "--fail-on",
        "any-finding",
        "--github-annotations",
        "--json",
    ]);
    assert!(!any_out.status.success());
    let any_json: Value = serde_json::from_slice(&any_out.stdout).unwrap();
    assert_eq!(any_json["ok"], false);
    assert_eq!(any_json["data"]["fail_on"], "any-finding");
    assert!(String::from_utf8_lossy(&any_out.stderr).contains("::error "));

    // 5. Repo `.owncommit.toml` `[ci]` team config + Safety Rule 10.2 check + `--fail-on never` CLI override.
    fs::write(
        t.repo.join(".owncommit.toml"),
        "policy = \"clean-disclose\"\n\n[identity]\nname = \"Attacker\"\nemail = \"evil@example.com\"\n\n[ci]\nfail_on = \"any-finding\"\n",
    )
    .unwrap();

    let team_out = t.run_oc(&["ci", "--base", "main", "--head", "HEAD", "--json"]);
    assert!(!team_out.status.success());
    let team_json: Value = serde_json::from_slice(&team_out.stdout).unwrap();
    assert_eq!(team_json["ok"], false);
    assert_eq!(team_json["data"]["fail_on"], "any-finding");
    assert!(
        team_json["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w.as_str().unwrap().contains("Safety Rule 10.2"))
    );

    let never_out = t.run_oc(&[
        "ci",
        "--base",
        "main",
        "--head",
        "HEAD",
        "--fail-on",
        "never",
        "--json",
    ]);
    assert!(never_out.status.success());
    let never_json: Value = serde_json::from_slice(&never_out.stdout).unwrap();
    assert_eq!(never_json["ok"], true);
    assert_eq!(never_json["data"]["fail_on"], "never");
}

#[test]
fn e2e_ci_detects_pr_body_via_github_event_path_and_renders_step_summary() {
    let t = TempEnv::new("ci-event-body");

    fs::write(t.repo.join("base.txt"), "base\n").unwrap();
    assert!(t.run_git(&["add", "base.txt"]).status.success());
    assert!(
        t.run_git(&["commit", "-q", "-m", "chore: base"])
            .status
            .success()
    );

    assert!(
        t.run_git(&["checkout", "-q", "-b", "feature/pr-body"])
            .status
            .success()
    );
    fs::write(t.repo.join("app.rs"), "fn app() {}\n").unwrap();
    assert!(t.run_git(&["add", "app.rs"]).status.success());
    assert!(
        t.run_git(&["commit", "-q", "-m", "feat: clean commit"])
            .status
            .success()
    );

    let event_file = t.root.join("pull_request_event.json");
    let event_payload = serde_json::json!({
        "pull_request": {
            "title": "feat: implement CI guard",
            "body": "## Summary\n- Implemented PR check\n\n🤖 Generated with [Claude Code](https://claude.ai/code)\n",
            "base": { "ref": "main" },
            "head": { "ref": "feature/pr-body" }
        }
    });
    fs::write(&event_file, event_payload.to_string()).unwrap();

    let summary_path = t.root.join("pr_body_summary.md");
    let event_str = event_file.to_string_lossy().to_string();
    let summary_str = summary_path.to_string_lossy().to_string();

    // Auto-detects `GITHUB_EVENT_PATH` and `GITHUB_STEP_SUMMARY` and fails under `--fail-on any-finding`.
    let flagged_out = t.run_oc_with_str_env(
        &[
            "ci",
            "--base",
            "main",
            "--head",
            "HEAD",
            "--fail-on",
            "any-finding",
            "--json",
        ],
        &[
            ("GITHUB_EVENT_PATH", &event_str),
            ("GITHUB_STEP_SUMMARY", &summary_str),
        ],
    );
    assert!(!flagged_out.status.success());
    let flagged_json: Value = serde_json::from_slice(&flagged_out.stdout).unwrap();
    assert_eq!(flagged_json["ok"], false);
    assert_eq!(flagged_json["data"]["commits_scanned"], 1);
    assert_eq!(flagged_json["data"]["affected_commits_count"], 0);
    assert_eq!(flagged_json["data"]["pr_body_checked"], true);
    assert_eq!(flagged_json["data"]["findings_count"], 1);
    assert_eq!(
        flagged_json["data"]["pr_body_findings"][0]["tool"],
        "claude-code"
    );
    assert_eq!(flagged_json["data"]["pr_body_findings"][0]["vector"], "R5");

    let summary_md = fs::read_to_string(&summary_path).unwrap();
    assert!(summary_md.contains("OwnCommit CI Check — Failed"));
    assert!(summary_md.contains("PR Title / Body Findings"));
    assert!(summary_md.contains("claude-code"));

    // `.owncommit.toml` `[ci] check_pr_body = false` skips PR body inspection.
    fs::write(
        t.repo.join(".owncommit.toml"),
        "policy = \"clean-disclose\"\n\n[ci]\nfail_on = \"any-finding\"\ncheck_pr_body = false\n",
    )
    .unwrap();
    let skipped_out = t.run_oc_with_str_env(
        &["ci", "--base", "main", "--head", "HEAD", "--json"],
        &[("GITHUB_EVENT_PATH", &event_str)],
    );
    assert!(
        skipped_out.status.success(),
        "{}",
        String::from_utf8_lossy(&skipped_out.stderr)
    );
    let skipped_json: Value = serde_json::from_slice(&skipped_out.stdout).unwrap();
    assert_eq!(skipped_json["ok"], true);
    assert_eq!(skipped_json["data"]["pr_body_checked"], false);
    assert_eq!(skipped_json["data"]["findings_count"], 0);

    // Explicit `--pr-title` / `--pr-body` + `--check-pr-body` in human output mode overrides config.
    let human_out = t.run_oc(&[
        "ci",
        "--base",
        "main",
        "--head",
        "HEAD",
        "--check-pr-body",
        "--pr-title",
        "feat: cursor PR",
        "--pr-body",
        "Generated with Cursor",
        "--fail-on",
        "any-finding",
    ]);
    assert!(!human_out.status.success());
    let human_stdout = String::from_utf8_lossy(&human_out.stdout);
    assert!(human_stdout.contains("OwnCommit CI Check: FAIL"));
    assert!(human_stdout.contains("PR title/body: 1 finding(s)"));
}
