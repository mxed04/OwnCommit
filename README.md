# OwnCommit

ثبت صحیح هویت نویسنده در کامیت‌هایی که با کمک دستیارهای هوش مصنوعی ساخته می‌شوند، همراه با کنترل شفافیت و بدون نیاز به تنظیم پراکندهٔ تک‌تک ابزارها.

> **وضعیت انتشار (`v1.5.0`):** فازهای ۱ تا ۶ تکمیل شده‌اند — هستهٔ Rust و CLI (`v1.0.0`)، آداپتورهای داده‌محور (`adapters/`) + گزارش ممیزی حریم‌خصوصی‌محور، موتور امن بازنویسی تاریخچه با بکاپ و `rollback`، بررسی‌کنندهٔ CI / GitHub Action و پیکربندی تیمی `[ci]`، بسته‌بندی چندسکویی، و اکستنشن IDE (`extensions/vscode` نسخهٔ `1.5.0` برای VS Code، Cursor، Antigravity و Windsurf).

---

## قابلیت‌های کلیدی

* **حفاظت آنی در لحظهٔ کامیت (`pre-commit` / `commit-msg` / `pre-push`):** شناسایی ردپای AI در `Author`/`Committer` (`R2`)، تریلر `Co-authored-by:` (`R1`) و بدنهٔ پیام (`R5`) در چند میلی‌ثانیه بدون شکستن امضای GPG/SSH یا ساختار `Conventional Commits`.
* **چهار سیاست منعطف:** `clean-disclose` *(پیش‌فرض: حذف `Co-authored-by:` ابزار و درج تریلر غیرهم‌نویسندهٔ `Assisted-by:` برای حفظ شفافیت بدون اثر روی Contributors)*، `clean`، `warn` و `block` — با حفظ کامل هم‌نویسنده‌های انسانی (`FR-05`) و بات‌های مجاز (`dependabot[bot]`، `renovate[bot]` و غیره).
* **۷ آداپتور داده‌محور + توسعهٔ بدون کامپایل مجدد (`NFR-08`):** پشتیبانی پیش‌فرض از `claude-code`، `aider`، `github-copilot`، `cursor`، `codex-cli`، `gemini-cli` و `windsurf` و امکان افزودن آداپتور جدید صرفاً با فایل `.toml` در `~/.config/owncommit/adapters/`، `<repo>/.owncommit/adapters/` یا `$OWNCOMMIT_ADAPTERS_DIR`.
* **بازنویسی امن تاریخچه و بازگشت کامل (`owncommit history`):** پیش‌نمایش بدون تغییر (`preview`)، بکاپ تاییدشدهٔ `git bundle` + مانیفست JSON و بازنویسی بایت‌امن با `fast-export`/`fast-import` (`apply --confirm`) همراه با `rollback` کامل.
* **نگهبانی در CI و پیکربندی تیمی (`owncommit ci` / `action.yml`):** بررسی خودکار کامیت‌ها و متن PR در GitHub Actions، هشدار `R4 Squash Merge`، پشتیبانی از `[ci]` در `.owncommit.toml` و رعایت **قانون ایمنی `10.2`** (هویت کاربر هرگز از فایل مخزن خوانده نمی‌شود).
* **حریم خصوصی و اطمینان:** صفر تله‌متری، گزارش ممیزی محلی بدون کد منبع/Diff/ایمیل (`.owncommit-audit.log`)، رفتار پیش‌فرض Fail-Open در Hookها (`strict = false`) و موتور Regex خطی مقاوم در برابر ReDoS.
* **اکستنشن IDE (VS Code / Cursor / Antigravity / Windsurf):** نشانگر وضعیت در Status Bar، پایش لحظه‌ای پیام کامیت در Source Control با پاک‌سازی تک‌کلیکی، داشبورد تعاملی با مدیریت Hook، تغییر سیاست (با رعایت قانون `10.2`)، `doctor`، پیش‌نمایش و بازنویسی/بازگردانی `history` و لاگ ممیزی — متصل به باینری Rust از طریق `--json` و بسته‌بندی‌شده در قالب `.vsix`.

---

## نصب سریع

### ۱. نصب از آرشیو آمادهٔ انتشار (Linux / macOS / Windows)

آرشیوهای آماده برای `x86_64-unknown-linux-gnu`، `x86_64-apple-darwin`، `aarch64-apple-darwin` و `x86_64-pc-windows-msvc` به همراه فایل `SHA256SUMS.txt` در بخش Releases منتشر می‌شوند. روی لینوکس/macOS می‌توانید با راستی‌آزمایی چک‌سام نصب کنید:

```bash
./scripts/install.sh \
  --from-archive owncommit-v1.0.0-x86_64-unknown-linux-gnu.tar.gz \
  --checksums SHA256SUMS.txt
```

### ۲. نصب مستقیم از سورس مخزن

```bash
# نصب در ~/.local/bin (یا با --prefix <dir>)
./scripts/install.sh

# یا ساخت و اجرای مستقیم با Cargo
cargo build --release -p owncommit-cli
```

### ۳. نصب یا ساخت اکستنشن IDE (`.vsix`)

بسته‌های آمادهٔ `.vsix` (حاوی باینری باندل‌شدهٔ `owncommit` برای لینوکس، macOS Intel/Apple Silicon و ویندوز) در Releases منتشر می‌شوند و روی **VS Code**، **Cursor**، **Antigravity** و **Windsurf** قابل نصب هستند:

```bash
# نصب فایل VSIX از خط فرمان ویرایشگر (یا از منوی Extensions: Install from VSIX...)
code --install-extension owncommit-vscode-1.5.0-linux-x64.vsix

# یا ساخت محلی بستهٔ .vsix از سورس مخزن (پایتون ۳ خالص، بدون وابستگی خارجی)
cargo build --release -p owncommit-cli
npm --prefix extensions/vscode run compile
python3 scripts/package-vsix.py --binary target/release/owncommit
```

---

## شروع سریع (زیر ۵ دقیقه تا اولین کامیت محافظت‌شده)

```bash
# ۱. راه‌اندازی هویت در تنظیمات شخصی کاربر، سیاست مخزن و نصب Git Hookها
owncommit init --name "Your Name" --email "ID+user@users.noreply.github.com" --install

# ۲. بررسی سلامت گیت، ایمیل GitHub noreply و تداخل‌های احتمالی core.hooksPath
owncommit doctor
owncommit status --json

# ۳. آزمایش بدون تغییر روی یک پیام نمونه
owncommit check --dry-run --message $'feat: demo\n\nCo-authored-by: Claude <noreply@anthropic.com>\n'

# ۴. ثبت کامیت واقعی (در سیاست پیش‌فرض clean-disclose به Assisted-by تبدیل می‌شود)
git commit -m "feat: protected commit" -m "Co-authored-by: Claude <noreply@anthropic.com>"

# ۵. سایر قابلیت‌های پرکاربرد
owncommit adapters list
owncommit audit --limit 20
owncommit history preview
owncommit ci --base main --head HEAD --github-annotations --github-step-summary
```

---

## مستندات پروژه

| سند | موضوع |
| :--- | :--- |
| [راهنمای جامع کاربری (`docs/user-guide.md`)](docs/user-guide.md) | نصب، راه‌اندازی زیر ۵ دقیقه، مرجع تمام دستورها و پرچم‌ها، `path_mappings` و `core.hooksPath` |
| [پرسش‌های متداول اخلاقی و فنی (`docs/faq.md`)](docs/faq.md) | `Assisted-by:` در برابر اعتبار، قوانین دانشگاه/کارفرما، GPG/SSH و SHA، ایمیل `noreply`، Husky و حریم خصوصی |
| [راهنمای پیکربندی تیمی و CI (`docs/team-ci-guide.md`)](docs/team-ci-guide.md) | تنظیم `[ci]` در `.owncommit.toml`، قانون ایمنی `10.2`، GitHub Action و پیشگیری از `R4` Squash Merge |
| [قرارداد خروجی JSON (`docs/json-contract-v1.md`)](docs/json-contract-v1.md) | مشخصات نسخهٔ `1.0` خروجی `--json` برای CLI، CI و اکستنشن IDE |
| [راهنمای آداپتورهای ابزارهای AI (`adapters/README.md`)](adapters/README.md) | فهرست آداپتورهای داخلی، ترتیب اولویت و قالب افزودن آداپتور TOML جدید |
| [راهنمای مشارکت (`CONTRIBUTING.md`)](CONTRIBUTING.md) | ساختار کد، دستورات `fmt`/`clippy`/`test` و راهنمای گام‌به‌گام افزودن و تست آداپتور جدید |
| [تاریخچهٔ تغییرات (`CHANGELOG.md`)](CHANGELOG.md) | تغییرات نسخه‌های `v0.1.0` تا `v1.5.0` مطابق SemVer |
| [مستندات اکستنشن IDE (`extensions/vscode/README.md`)](extensions/vscode/README.md) | امکانات، تنظیمات و دستورهای اکستنشن VS Code / Cursor / Antigravity / Windsurf |
| [مستندات نیازمندی‌ها و معماری (`docs/spec-v0.2.md`)](docs/spec-v0.2.md) | نیازمندی‌های عملکردی/غیرعملکردی، معماری سه‌لایه و نقشهٔ راه |
| [گزارش یافته‌های فاز ۰ (`docs/phase0-findings.md`)](docs/phase0-findings.md) | راستی‌آزمایی عملی فرضیات `A1`–`A7` و رفتار دستیارها |
| [مجوز انتشار (`LICENSE`)](LICENSE) | متن کامل مجوز متن‌باز MIT |

---

## ساختار مخزن و معماری

* `crates/owncommit-core` — منطق خالص شناسایی (`R1`/`R2`/`R5`)، حل هویت چندپروفایلی، موتور سیاست، بکاپ و بازنویسی بایت‌امن تاریخچه، ممیزی محلی و ارزیابی CI.
* `crates/owncommit-cli` — باینری خط فرمان (`owncommit`)، اجرای Hookها و خروجی `--json`.
* `adapters/` — قواعد داده‌محور TOML برای دستیارهای مختلف هوش مصنوعی.
* `action.yml` و `.github/workflows/` — اکشن ترکیبی گیت‌هاب، الگوی `owncommit-pr.yml`، ماتریس تست چندسکویی (`ci.yml` شامل `vscode-extension`) و انتشار خودکار (`release.yml` همراه با VSIX).
* `scripts/` — بسته‌بندی تکرارپذیر محلی CLI (`package-release.sh`)، بسته‌بندی VSIX (`package-vsix.py`) و نصب‌کنندهٔ POSIX (`install.sh`).
* `extensions/vscode` *(فاز ۶ — نسخهٔ `1.5.0`)* — اکستنشن IDE متصل به باینری Rust از طریق `--json`.

---

## وضعیت فازها

1. **فاز ۱ (تکمیل‌شده — `v0.1.0`):** هستهٔ Rust، CLI پایه، مدیریت هویت چندپروفایلی، Hookها و خروجی `--json`.
2. **فاز ۲ (تکمیل‌شده — `v0.2.0`):** آداپتورهای داده‌محور (`adapters/`)، سیاست‌های `warn`/`block`، هوک `pre-push` و لاگ ممیزی محلی.
3. **فاز ۳ (تکمیل‌شده — `v0.3.0`):** موتور امن اصلاح تاریخچه (`owncommit history preview/apply/backups/rollback`).
4. **فاز ۴ (تکمیل‌شده — `v0.4.0`):** بررسی‌کنندهٔ CI، پیکربندی تیمی `[ci]`، GitHub Action (`action.yml`) و راهنمای پیشگیری از `R4`.
5. **فاز ۵ (تکمیل‌شده — `v1.0.0`):** مستندات کامل کاربری/اخلاقی، اسکریپت‌های نصب و بسته‌بندی، ماتریس CI/Release چندسکویی و انتشار عمومی `v1.0.0` با مجوز MIT.
6. **فاز ۶ (تکمیل‌شده — `v1.5.0`):** اکستنشن IDE (`extensions/vscode` برای VS Code، Cursor، Antigravity و Windsurf) متصل به باینری Rust از طریق `--json` و بسته‌بندی چندسکویی VSIX.
