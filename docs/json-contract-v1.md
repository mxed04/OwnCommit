# قرارداد خروجی JSON برای `owncommit-cli` و اکستنشن IDE (نسخهٔ `1.0`)

این قرارداد پل ارتباطی پایدار بین باینری Rust (`owncommit-cli`)، اکستنشن IDE (`extensions/vscode`) و بررسی‌کنندهٔ CI است. تمام دستورهایی که با پرچم `--json` اجرا می‌شوند باید این ساختار پایه را رعایت کنند.

---

## ۱. ساختار پوششی مشترک (Envelope)

هر پاسخ JSON باید شامل فیلدهای پایهٔ زیر باشد:

```json
{
  "schema_version": "1.0",
  "command": "check",
  "ok": true,
  "data": {},
  "warnings": [],
  "errors": []
}
```

* `schema_version`: نسخهٔ قرارداد جهت بررسی سازگاری توسط اکستنشن.
* `command`: نام دستور اجراشده (مانند `status`، `check`، `doctor`، `adapters.list`، `adapters.show`، `audit`، `history.preview`، `history.apply`، `history.backups`، `history.rollback`، `ci`).
* `ok`: مقدار بولین؛ در حالتی که خطای داخلی یا مسدودسازی سیاست رخ داده باشد `false` است.

---

## ۲. خروجی `owncommit status --json`
برای پر کردن Status Bar و پنل خلاصهٔ اکستنشن IDE:

```json
{
  "schema_version": "1.0",
  "command": "status",
  "ok": true,
  "data": {
    "repo_root": "/path/to/repo",
    "policy": "clean-disclose",
    "hooks_installed": true,
    "hooks_mode": "local",
    "hooks_path_conflict": false,
    "resolved_identity": {
      "name": "Ali Developer",
      "email": "12345+ali@users.noreply.github.com",
      "source": "user-profile-path-match"
    },
    "unpushed_ai_commits_count": 0
  },
  "warnings": [],
  "errors": []
}
```

---

## ۳. خروجی `owncommit check --json`
برای بررسی یک پیام کامیت (قبل از ثبت در IDE)، آخرین کامیت یا کامیت‌های ارسال‌نشده:

```json
{
  "schema_version": "1.0",
  "command": "check",
  "ok": true,
  "data": {
    "policy": "clean-disclose",
    "action": "modified",
    "findings": [
      {
        "vector": "R1",
        "tool": "claude-code",
        "rule_id": "claude-coauthor",
        "location": "trailer",
        "matched_text": "Co-Authored-By: Claude <noreply@anthropic.com>"
      }
    ],
    "preserved_human_coauthors": [
      "Co-authored-by: Sara Human <sara@example.com>"
    ],
    "r2_author_violation": false,
    "rewritten_message": "feat(auth): افزودن ورود دومرحله‌ای\n\nCo-authored-by: Sara Human <sara@example.com>\nAssisted-by: Claude Code\n"
  },
  "warnings": [],
  "errors": []
}
```

مقادیر مجاز `action`: `"unchanged"` | `"modified"` | `"warned"` | `"blocked"`

---

## ۴. خروجی `owncommit doctor --json`
برای تشخیص سلامت محیط و راهنمای رفع مشکل در CLI و اکستنشن:

```json
{
  "schema_version": "1.0",
  "command": "doctor",
  "ok": true,
  "data": {
    "git_version": "2.53.0",
    "checks": [
      {
        "id": "identity-configured",
        "status": "pass",
        "message": "Author identity is configured.",
        "fix_hint": null
      },
      {
        "id": "github-noreply-format",
        "status": "warn",
        "message": "Using non-noreply email; verify it is added and verified on GitHub.",
        "fix_hint": "Check GitHub Settings > Emails or switch to your GitHub noreply email."
      },
      {
        "id": "hooks-path-conflict",
        "status": "pass",
        "message": "No conflicting core.hooksPath detected.",
        "fix_hint": null
      }
    ]
  },
  "warnings": [],
  "errors": []
}
```

مقادیر مجاز `status`: `"pass"` | `"warn"` | `"fail"`

---

## ۵. خروجی `owncommit history preview --json`
برای نمایش Diff گرافیکی قبل از بازنویسی تاریخچه در ترمینال یا اکستنشن IDE:

```json
{
  "schema_version": "1.0",
  "command": "history.preview",
  "ok": true,
  "data": {
    "range": "@{u}..HEAD",
    "total_commits_scanned": 5,
    "affected_commits_count": 2,
    "signed_commits_affected": 1,
    "commits": [
      {
        "sha": "0150574285e31e04deaa0cee9e84b544e97917a8",
        "is_signed": true,
        "old_author": "Claude <noreply@anthropic.com>",
        "new_author": "Ali Developer <12345+ali@users.noreply.github.com>",
        "removed_trailers": [
          "Co-authored-by: Claude <noreply@anthropic.com>"
        ],
        "added_trailers": [
          "Assisted-by: Claude Code"
        ]
      }
    ]
  },
  "warnings": [
    "1 signed commit will lose its cryptographic signature and require re-signing."
  ],
  "errors": []
}
```

---

## ۶. خروجی `owncommit history apply --json`
برای اجرای کنترل‌شدهٔ بازنویسی تاریخچه پس از ساخت پشتیبان تأییدشده (`git bundle` + مانیفست JSON). این دستور بدون یکی از پرچم‌های `--confirm` یا `--yes` و همچنین روی مخزن دارای تغییرات ثبت‌نشده (`dirty working tree`) با `ok: false` رد می‌شود و در صورت موفقیت یک رکورد ممیزی محلی با `stage: "history.apply"` ثبت می‌کند:

```json
{
  "schema_version": "1.0",
  "command": "history.apply",
  "ok": true,
  "data": {
    "range": "@{u}..HEAD",
    "backup_id": "20261207T165500-123Z",
    "backup_bundle_path": "/path/to/repo/.git/owncommit/backups/20261207T165500-123Z.bundle",
    "total_commits_scanned": 5,
    "rewritten_commits_count": 2,
    "signed_commits_affected": 1,
    "sha_mappings": [
      {
        "old_sha": "0150574285e31e04deaa0cee9e84b544e97917a8",
        "new_sha": "9e8d7c6b5a4f3e2d1c0b9a8f7e6d5c4b3a2f1e0d"
      }
    ],
    "re_sign_hint": "Rewritten commits lost their SSH cryptographic signatures (FR-14). Re-sign local commits after verifying your SSH key with: `git rebase --exec 'git commit --amend --no-edit -S' <base>`."
  },
  "warnings": [
    "1 signed commit(s) will lose their cryptographic signature and require re-signing."
  ],
  "errors": []
}
```

نکته: اگر هیچ کامیتی نیازمند بازنویسی نباشد (`rewritten_commits_count: 0`)، پشتیبانی ساخته نمی‌شود و `backup_id` و `backup_bundle_path` مقدار `null` دارند.

---

## ۷. خروجی `owncommit history backups --json`
برای فهرست‌کردن مانیفست‌های پشتیبان ذخیره‌شده در `<git_dir>/owncommit/backups/` به ترتیب از جدیدترین به قدیمی‌ترین:

```json
{
  "schema_version": "1.0",
  "command": "history.backups",
  "ok": true,
  "data": {
    "backups_dir": "/path/to/repo/.git/owncommit/backups",
    "count": 1,
    "backups": [
      {
        "backup_id": "20261207T165500-123Z",
        "created_at_utc": "2026-12-07T16:55:00Z",
        "head_ref": "refs/heads/main",
        "head_sha": "0150574285e31e04deaa0cee9e84b544e97917a8",
        "bundle_path": "/path/to/repo/.git/owncommit/backups/20261207T165500-123Z.bundle",
        "refs": [
          {
            "ref_name": "refs/heads/main",
            "sha": "0150574285e31e04deaa0cee9e84b544e97917a8"
          }
        ],
        "sha_mappings": [
          {
            "old_sha": "0150574285e31e04deaa0cee9e84b544e97917a8",
            "new_sha": "9e8d7c6b5a4f3e2d1c0b9a8f7e6d5c4b3a2f1e0d"
          }
        ],
        "re_sign_hint": null
      }
    ]
  },
  "warnings": [],
  "errors": []
}
```

---

## ۸. خروجی `owncommit history rollback --json`
برای بازگرداندن کامل رفرنس‌ها، `HEAD` و درخت کاری مخزن به وضعیت پیش از بازنویسی از روی فایل `.bundle` و مانیفست پشتیبان (`<backup-id>` یا `--latest`). این دستور بدون `--confirm` یا `--yes` و همچنین روی مخزن دارای تغییرات ثبت‌نشده اجرا نمی‌شود و پس از بازگردانی موفق یک رکورد ممیزی با `stage: "history.rollback"` ثبت می‌کند:

```json
{
  "schema_version": "1.0",
  "command": "history.rollback",
  "ok": true,
  "data": {
    "backup_id": "20261207T165500-123Z",
    "restored_head_ref": "refs/heads/main",
    "restored_head_sha": "0150574285e31e04deaa0cee9e84b544e97917a8",
    "restored_refs_count": 1,
    "deleted_refs": []
  },
  "warnings": [],
  "errors": []
}
```

---

## ۹. خروجی `owncommit ci --json`
برای بررسی بازهٔ کامیت‌های Pull Request (و عنوان/بدنهٔ PR از طریق پرچم‌ها یا `GITHUB_EVENT_PATH`) در محیط‌های CI / GitHub Actions (`FR-13`، `FR-15` و هشدار `R4` برای Squash Merge):

```json
{
  "schema_version": "1.0",
  "command": "ci",
  "ok": true,
  "data": {
    "range": "origin/main..HEAD",
    "policy": "clean-disclose",
    "fail_on": "policy",
    "commits_scanned": 2,
    "affected_commits_count": 1,
    "findings_count": 2,
    "r2_violations_count": 0,
    "squash_merge_risk": true,
    "pr_body_checked": true,
    "pr_body_findings": [],
    "affected_commits": [
      {
        "sha": "a1b2c3d4e5f6a1b2c3d4e5f6a1b2c3d4e5f6a1b2",
        "author": "Ali Developer <12345+ali@users.noreply.github.com>",
        "action": "modified",
        "r2_author_violation": false,
        "has_ai_coauthor": true,
        "findings": [
          {
            "vector": "R1",
            "tool": "claude-code",
            "rule_id": "claude-code-identity",
            "location": "trailer",
            "matched_text": "Co-Authored-By: Claude <noreply@anthropic.com>"
          },
          {
            "vector": "R5",
            "tool": "claude-code",
            "rule_id": "claude-code-identity",
            "location": "body",
            "matched_text": "Generated with Claude Code"
          }
        ]
      }
    ]
  },
  "warnings": [
    "R4 Squash Merge risk: 1 PR commit(s) contain AI 'Co-authored-by:' trailer(s). GitHub Squash Merge aggregates commit trailers into the squash commit message — remove AI 'Co-authored-by:' lines before confirming Squash Merge, or rewrite PR commits with `owncommit history apply`."
  ],
  "errors": []
}
```

مقادیر مجاز `fail_on`: `"policy"` | `"any-finding"` | `"never"`
مقادیر مجاز `action` برای هر کامیت: `"unchanged"` | `"modified"` | `"warned"` | `"blocked"`
