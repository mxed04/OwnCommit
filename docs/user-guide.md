# راهنمای جامع کاربری OwnCommit (CLI `1.0.0` / IDE Extension `1.5.0`)

**OwnCommit** یک ابزار خط فرمان سریع و چندسکویی با زبان Rust است که کمک می‌کند هنگام استفاده از دستیارهای کدنویسی هوش مصنوعی (مانند Claude Code، Aider، Cursor، GitHub Copilot، Codex CLI، Gemini CLI و Windsurf)، هویت نویسندهٔ مسئول (`Author`) در کامیت‌ها دقیق بماند، ابزارهای هوش مصنوعی به‌اشتباه وارد فهرست **Contributors** گیت‌هاب نشوند، و سیاست شفافیت مورد نظر شما یا تیم‌تان به‌طور یکنواخت اجرا شود.

---

## فهرست مطالب

1. [پیش‌نیازها و روش‌های نصب](#۱-پیشنیازها-و-روشهای-نصب)
2. [شروع سریع زیر ۵ دقیقه (از صفر تا اولین کامیت محافظت‌شده)](#۲-شروع-سریع-زیر-۵-دقیقه-از-صفر-تا-اولین-کامیت-محافظتشده)
3. [سیاست‌های چهارگانهٔ OwnCommit](#۳-سیاستهای-چهارگانهٔ-owncommit)
4. [مرجع کامل دستورها و پرچم‌ها (CLI)](#۴-مرجع-کامل-دستورها-و-پرچمها-cli)
5. [پیکربندی چند هویتی (`path_mappings`) و متغیرهای محیطی](#۵-پیکربندی-چند-هویتی-path_mappings-و-متغیرهای-محیطی)
6. [همزیستی Hookها و مدیریت `core.hooksPath` (Husky / Lefthook / Global)](#۶-همزیستی-hookها-و-مدیریت-corehookspath-husky--lefthook--global)
7. [اکستنشن IDE (VS Code / Cursor / Antigravity / Windsurf)](#۷-اکستنشن-ide-vs-code--cursor--antigravity--windsurf)
8. [مستندات مرتبط](#۸-مستندات-مرتبط)

---

## ۱. پیش‌نیازها و روش‌های نصب

تنها پیش‌نیاز اجرای باینری `owncommit` داشتن **`git`** در `PATH` است. خود باینری تک‌فایل است و هیچ وابستگی زمان اجرا (Runtime) ندارد.

### روش اول: نصب از آرشیو آمادهٔ انتشار (پیشنهادی برای کاربران نهایی)

در هر نسخهٔ انتشار (`.github/workflows/release.yml`)، بسته‌های آماده برای ۴ هدف زیر به همراه فایل `SHA256SUMS.txt` تولید می‌شوند:

| سیستم‌عامل / معماری | نام فایل آرشیو (`v1.0.0`) | محتویات بسته |
| :--- | :--- | :--- |
| Linux (`x86_64`) | `owncommit-v1.0.0-x86_64-unknown-linux-gnu.tar.gz` | `owncommit`، `README.md`، `LICENSE`، `adapters/` |
| macOS Intel (`x86_64`) | `owncommit-v1.0.0-x86_64-apple-darwin.tar.gz` | `owncommit`، `README.md`، `LICENSE`، `adapters/` |
| macOS Apple Silicon (`arm64`) | `owncommit-v1.0.0-aarch64-apple-darwin.tar.gz` | `owncommit`، `README.md`، `LICENSE`، `adapters/` |
| Windows (`x86_64`) | `owncommit-v1.0.0-x86_64-pc-windows-msvc.zip` | `owncommit.exe`، `README.md`، `LICENSE`، `adapters/` |

**نصب روی لینوکس و macOS با راستی‌آزمایی SHA-256 از طریق `scripts/install.sh`:**

```bash
# نصب در مسیر پیش‌فرض ~/.local/bin همراه با بررسی یکپارچگی SHA-256
./scripts/install.sh \
  --from-archive owncommit-v1.0.0-x86_64-unknown-linux-gnu.tar.gz \
  --checksums SHA256SUMS.txt

# یا نصب در یک پیشوند دلخواه (باینری در <dir>/bin قرار می‌گیرد)
./scripts/install.sh \
  --from-archive owncommit-v1.0.0-x86_64-unknown-linux-gnu.tar.gz \
  --checksums SHA256SUMS.txt \
  --prefix /usr/local
```

**نصب روی ویندوز (PowerShell):**

1. فایل `.zip` و `SHA256SUMS.txt` را دریافت کنید و هش فایل را بررسی کنید:
   ```powershell
   Get-FileHash .\owncommit-v1.0.0-x86_64-pc-windows-msvc.zip -Algorithm SHA256
   ```
2. آرشیو را استخراج کنید (`Expand-Archive`) و پوشهٔ حاوی `owncommit.exe` (یا یک مسیر مشترک مثل `%USERPROFILE%\.local\bin` پس از کپی فایل) را به متغیر محیطی `PATH` اضافه کنید.

### روش دوم: نصب مستقیم از سورس مخزن با `scripts/install.sh`

اگر مخزن را کلون کرده‌اید و زنجیرهٔ ابزار Rust (`cargo`) را دارید:

```bash
# ساخت نسخهٔ release و نصب خودکار در ~/.local/bin
./scripts/install.sh

# یا با مسیر نصب سفارشی
./scripts/install.sh --prefix /usr/local
```

اسکریپت `scripts/install.sh` پس از نصب، نسخهٔ نصب‌شده را با `owncommit --version` بررسی می‌کند و اگر `<prefix>/bin` در `PATH` نباشد، دستور دقیق افزودن آن به فایل پروفایل پوسته (`~/.bashrc` یا `~/.zshrc`) را نمایش می‌دهد.

اگر می‌خواهید خودتان بستهٔ انتشار محلی و `SHA256SUMS.txt` بسازید، از اسکریپت بسته‌بندی استفاده کنید:

```bash
./scripts/package-release.sh
# گزینه‌های اختیاری: --target <triple> و --out-dir <dir> (پیش‌فرض: ./dist)
```

### روش سوم: ساخت و نصب مستقیم با Cargo

```bash
# ساخت باینری بهینه در target/release/owncommit
cargo build --release -p owncommit-cli

# یا نصب مستقیم در ~/.cargo/bin
cargo install --path crates/owncommit-cli
```

در پایان، درستی نصب را تأیید کنید:

```bash
owncommit --version
# خروجی مورد انتظار: owncommit 1.0.0
```

---

## ۲. شروع سریع زیر ۵ دقیقه (از صفر تا اولین کامیت محافظت‌شده)

پس از نصب باینری، در ریشهٔ هر مخزن گیت مراحل زیر را اجرا کنید:

### گام ۱ — تنظیم هویت و نصب Hookها (کمتر از ۱ دقیقه)

پیشنهاد می‌شود از ایمیل خصوصی `noreply` گیت‌هاب خودتان (`<ID>+<username>@users.noreply.github.com` از مسیر GitHub Settings > Emails) استفاده کنید:

```bash
cd /path/to/your-repo
owncommit init \
  --name "Your Name" \
  --email "12345+youruser@users.noreply.github.com" \
  --install
```

این دستور:
- نام و ایمیل شما را **فقط** در پیکربندی محلی کاربر (`~/.config/owncommit/config.toml`) ذخیره می‌کند (هرگز داخل فایل مخزن `.owncommit.toml` نوشته نمی‌شود).
- فایل `.owncommit.toml` مخزن را با سیاست پیش‌فرض `clean-disclose` ایجاد یا به‌روزرسانی می‌کند.
- هوک‌های `pre-commit` و `commit-msg` را در مخزن نصب می‌کند (و اگر قبلاً هوکی داشته باشید، آن را با پسوند `.owncommit-prev` زنجیره می‌کند).

### گام ۲ — عیب‌یابی و مشاهدهٔ وضعیت

```bash
owncommit doctor
owncommit status
```

دستور `doctor` در لحظه بررسی می‌کند که `git` نصب باشد، هویت شما با هیچ قاعدهٔ AI تداخل نداشته باشد، قالب ایمیل با `@users.noreply.github.com` هم‌خوان باشد (یا هشدار تایید ایمیل بدهد)، هوک‌ها فعال باشند و تداخل `core.hooksPath` وجود نداشته باشد.

### گام ۳ — آزمایش ایمن با `--dry-run` (بدون تغییر فایل یا مخزن)

```bash
owncommit check --dry-run --message $'feat: add login\n\nCo-authored-by: Sara Human <sara@example.com>\nCo-authored-by: Claude <noreply@anthropic.com>\n'
```

در خروجی خواهید دید که تریلر `Claude` به `Assisted-by: Claude Code` تبدیل می‌شود و هم‌نویسندهٔ انسانی (`Sara Human`) کاملاً دست‌نخورده باقی می‌ماند.

### گام ۴ — ثبت اولین کامیت محافظت‌شده

یک تغییر کوچک را Stage کنید و کامیتی با تریلر یک دستیار هوش مصنوعی بزنید:

```bash
git commit -m "feat: first protected commit" \
  -m "Co-authored-by: Sara Human <sara@example.com>" \
  -m "Co-authored-by: Claude <noreply@anthropic.com>"
```

هوک `commit-msg` پیش از امضا و ساخت نهایی کامیت اجرا می‌شود:

```bash
git log -1
```

در پیام کامیت نهایی، نام `Sara Human` به‌عنوان هم‌نویسنده حفظ شده و ردپای ابزار AI به `Assisted-by: Claude Code` تبدیل شده است (بدون تاثیر بر فهرست Contributors گیت‌هاب). همچنین رویداد ممیزی بدون هیچ کد منبع یا ایمیلی در `.owncommit-audit.log` ثبت می‌شود:

```bash
owncommit audit --limit 5
```

---

## ۳. سیاست‌های چهارگانهٔ OwnCommit

| سیاست (`--policy`) | رفتار در `commit-msg` و `history` | رفتار برای تغییر `Author`/`Committer` (`R2`) | کاربرد پیشنهادی |
| :--- | :--- | :--- | :--- |
| **`clean-disclose`** *(پیش‌فرض)* | حذف `Co-authored-by:` و فوتر بدنهٔ AI + افزودن یک‌بارهٔ `Assisted-by: <Display Name>` (Idempotent) + حفظ همکاران انسانی | مسدودسازی پیش از امضا در Hook همراه با راهنمای اصلاح | اکثر پروژه‌های شخصی، دانشگاهی و تیمی |
| **`clean`** | حذف کامل تمام ردپای AI شناسایی‌شده (هم از تریلر و هم از بدنهٔ پیام) + حفظ همکاران انسانی | مسدودسازی پیش از امضا در Hook | پروژه‌های شخصی بدون الزام افشای ابزار |
| **`warn`** | چاپ هشدار بدون دستکاری پیام کامیت یا توقف کامیت | چاپ هشدار بدون مسدودسازی | ارزیابی اولیه یا فاز گذار در تیم‌ها |
| **`block`** | متوقف کردن کامیت تا کاربر ردپای AI را دستی برطرف یا ابزار را غیرفعال کند | مسدودسازی پیش از امضا | مخازن دارای سخت‌گیری کامل روی کنترل دستی |

---

## ۴. مرجع کامل دستورها و پرچم‌ها (CLI)

راهنمای سطح بالا با `owncommit -h` / `--help` و راهنمای زیرفرمان‌ها برای `owncommit history --help` و `owncommit ci --help` در دسترس است. دستورهای گزارشی و تحلیلی (`status`، `check`، `doctor`، `adapters`، `audit`، `history` و `ci`) دارای خروجی ساخت‌یافتهٔ `--json` با `schema_version: "1.0"` هستند (جزئیات ساختار JSON در [docs/json-contract-v1.md](json-contract-v1.md)).

### `owncommit` (سطح بالا)

- `owncommit -h` | `--help`: نمایش راهنمای کلی دستورها.
- `owncommit -V` | `--version`: نمایش نسخه (`owncommit 1.0.0`).

### `owncommit init`

راه‌اندازی پروفایل هویت کاربر، سیاست مخزن (`.owncommit.toml`) و نصب اختیاری Hookها:

- `--name <name>` و `--email <email>`: تعریف هویت نویسنده در پیکربندی کاربر (این دو پرچم **باید با هم** داده شوند).
- `--profile <key>`: نام پروفایل در `[identities.<key>]` (پیش‌فرض: `default`).
- `--policy <mode>`: تنظیم سیاست (`clean-disclose` | `clean` | `warn` | `block`). بدون `--global` در `.owncommit.toml` مخزن (در صورت نبودن با پیش‌فرض `clean-disclose`) و با `--global` در `default_policy` فایل کاربر ذخیره می‌شود.
- `--global`: ذخیرهٔ سیاست پیش‌فرض در تنظیمات کاربر به جای `.owncommit.toml`؛ در صورت ترکیب با `--install`، Hookها را به‌صورت سراسری نصب می‌کند.
- `--install`: نصب هم‌زمان هوک‌های `pre-commit` و `commit-msg`.

### `owncommit install` و `owncommit uninstall`

نصب و حذف زنجیره‌شدهٔ Git Hookها:

- `owncommit install [--global] [--with-pre-push] [--force]`
  - `--global`: نصب در پوشهٔ سراسری OwnCommit (`~/.config/owncommit/hooks` یا `$OWNCOMMIT_GLOBAL_HOOKS_DIR`) و تنظیم `git config --global core.hooksPath`.
  - `--with-pre-push`: علاوه بر `pre-commit` و `commit-msg`، هوک `pre-push` را نیز نصب می‌کند تا کامیت‌های ساخته‌شده با `--no-verify` پیش از `push` بررسی شوند.
  - `--force`: در ترکیب با `--global`، اگر `core.hooksPath` سراسری قبلاً به مسیر دیگری اشاره کند، آن را بازنویسی می‌کند.
- `owncommit uninstall [--global]`
  - حذف امن هوک‌های تحت مدیریت OwnCommit، بازگردانی کامل هوک‌های قبلی از `<stage>.owncommit-prev`، و در حالت `--global` حذف تنظیم `core.hooksPath` سراسری (در صورتی که به مسیر OwnCommit اشاره کند).

### `owncommit status`

نمایش وضعیت حفاظت مخزن، سیاست فعال، وضعیت Hookها، هویت حل‌شده و تعداد کامیت‌های Push‌نشدهٔ دارای ردپای AI:

- `owncommit status [--json]`

### `owncommit check`

بررسی دستی یک پیام کامیت، فایل `COMMIT_EDITMSG` یا بازه‌ای از کامیت‌ها:

- `--message <text>` یا `-m <text>`: بررسی متن کامیت به‌صورت مستقیم.
- `--file <path>`: خواندن و بررسی فایل پیام کامیت.
- `--author "<Name> <email>"`: شبیه‌سازی هویت `Author` برای آزمون تشخیص `R2`.
- `--range <rev>`: اسکن بازهٔ کامیت‌های گیت (مثلاً `origin/main..HEAD` یا `-n 1`).
- `--unpushed`: اسکن کامیت‌های ارسال‌نشده (`@{u}..HEAD` در صورت وجود upstream، در غیر این صورت `-n 1`). اگر هیچ‌یک از `--file`، `--message` یا `--range` داده نشود، در داخل مخزن گیت به‌طور خودکار همین بررسی اجرا می‌شود.
- `--policy <mode>`: بازنویسی موقت سیاست فقط برای همین اجرا.
- `--dry-run`: پیش‌نمایش تغییر بدون ویرایش فایل یا ثبت ممیزی.
- `--apply`: در صورت همراهی با `--file` (و بدون `--dry-run`)، پیام اصلاح‌شده را در فایل می‌نویسد و یک رکورد `stage: "check"` در لاگ ممیزی ثبت می‌کند.
- `--json`: خروجی JSON با `command: "check"`.

### `owncommit doctor`

اجرای تشخیص آفلاین سلامت محیط و پیکربندی:

- `owncommit doctor [--json]`
- بررسی‌های انجام‌شده: `git-installed`، `inside-git-repo`، `identity-configured`، `identity-not-ai`، `github-noreply-format`، `hooks-installed`، `hooks-path-conflict` و `signing-compatibility` (هنگام فعال بودن `commit.gpgsign`).
- در صورت وجود وضعیت `FAIL` با کد خروج `1` خارج می‌شود.

### `owncommit adapters`

مشاهده و بازرسی آداپتورهای داده‌محور ابزارهای هوش مصنوعی (داخلی + لایه‌های دیسک):

- `owncommit adapters` یا `owncommit adapters list [--json]`
- `owncommit adapters show <tool> [--json]`: نمایش الگوهای Regex (`author_pattern`، `trailer_pattern`، `body_pattern`)، مسیرهای تنظیم ابزار (`config_paths`)، راهنمای خاموش‌سازی در مبدأ (`disable_instructions`) و نمونه تنظیم (`disable_snippet`).

### `owncommit audit`

مشاهده و خروجی گرفتن از لاگ ممیزی محلی (بدون ذخیرهٔ کد منبع، Diff، پیام کامیت یا ایمیل):

- `owncommit audit [--limit <N>] [--export <path>] [--json]`
- `--limit <N>`: نمایش حداکثر `N` رکورد آخر (به ترتیب جدیدترین به قدیمی‌ترین).
- `--export <path>`: ذخیرهٔ گزارش در فایل؛ اگر پسوند فایل `.jsonl` یا `.log` باشد به‌صورت JSON Lines و در غیر این صورت به‌صورت JSON خوانا (`pretty`) ذخیره می‌شود.

### `owncommit history`

بازنویسی ایمن تاریخچهٔ قدیمی با بکاپ اجباری (`git bundle` + مانیفست JSON) و بازگردانی کامل:

- `owncommit history preview [--range <rev> | --branch <name> | --all] [--policy <mode>] [--json] [-h|--help]`
  - پیش‌نمایش بدون تغییر شامل فهرست کامیت‌های تحت تأثیر، تغییر `Author`، تریلرهای حذفی/افزودنی، تعداد کامیت‌های امضاشدهٔ متأثر (شامل فرزندان امضاشده) و هشدار نیاز به `git push --force-with-lease` برای کامیت‌های ارسال‌شده به Remote.
- `owncommit history apply [--range <rev> | --branch <name> | --all] [--policy <mode>] [--confirm | --yes] [--json] [-h|--help]`
  - بدون `--confirm` یا `--yes` و همچنین در صورت تمیز نبودن درخت کاری یا Index (به جز فایل `.owncommit-audit.log` ردیابی‌نشده) اجرا نمی‌شود.
  - پیش از بازنویسی، بکاپ را در `<git_dir>/owncommit/backups/<backup-id>.bundle` (تاییدشده با `git bundle verify`) و `<backup-id>.json` ذخیره می‌کند و با قفل `rewrite.lock` از تداخل هم‌زمان جلوگیری می‌نماید.
  - با موتور بایت‌امن `fast-export`/`fast-import` تاریخچه را بازنویسی می‌کند (با حفظ Blobهای باینری، متن فارسی UTF-8، Mergeها، تگ‌ها و زمان اصلی کامیت‌ها)، نقشهٔ `old_sha -> new_sha` را چاپ می‌کند، راهنمای امضای مجدد (`FR-14`) می‌دهد و رکورد `history.apply` را ثبت می‌کند.
- `owncommit history backups [--json] [-h|--help]`
  - فهرست بکاپ‌های موجود در `<git_dir>/owncommit/backups/`.
- `owncommit history rollback [<backup-id> | --latest] [--confirm | --yes] [--json] [-h|--help]`
  - بدون `--confirm` یا `--yes` یا روی درخت کاری ناپاک اجرا نمی‌شود. `<backup-id>` و `--latest` با هم قابل ترکیب نیستند.
  - تمام رفرنس‌ها، `HEAD` و درخت کاری را دقیقاً به وضعیت بکاپ برمی‌گرداند، رفرنس‌های ایجادشده پس از بکاپ را حذف می‌کند و رکورد `history.rollback` را ثبت می‌نماید.

> **توضیح دامنه در `history`:** پرچم‌های `--range`، `--branch` و `--all` با یکدیگر مانعةالجمع (mutually exclusive) هستند. اگر هیچ‌کدام داده نشود، به‌طور پیش‌فرض `@{u}..HEAD` (در صورت وجود upstream) و در غیر این صورت شاخهٔ فعلی / `HEAD` اسکن می‌شود.

### `owncommit ci`

ارزیابی کامیت‌های Pull Request و متن PR در محیط‌های CI (جزئیات در [docs/team-ci-guide.md](team-ci-guide.md)):

- `--base <ref>`: شاخهٔ مبنا (خواندن خودکار `GITHUB_BASE_REF` یا `origin/<base>`).
- `--head <ref>`: کامیت یا رفرنس هدف (خواندن خودکار `GITHUB_SHA` یا `HEAD`).
- `--range <A..B>`: بازهٔ صریح گیت (با `--base` یا `--head` قابل ترکیب نیست).
- `--policy <mode>`: بازنویسی سیاست مخزن (`clean-disclose` | `clean` | `warn` | `block`).
- `--fail-on <policy|any-finding|never>`: شرط شکست خروجی CI.
- `--pr-title <text>` و `--pr-body <text>`: متن عنوان و توضیحات PR برای بررسی دستی.
- `--event-path <file>`: مسیر فایل JSON رویداد `pull_request` (خواندن خودکار `GITHUB_EVENT_PATH`).
- `--check-pr-body` / `--no-check-pr-body` (یا `--check-pr-body=true|false`): فعال یا غیرفعال کردن بررسی عنوان و بدنهٔ PR.
- `--squash-warning` / `--no-squash-warning` (یا `--squash-warning=true|false`): فعال یا غیرفعال کردن هشدار `R4 Squash Merge`.
- `--github-annotations`: چاپ دستورهای `::warning::` و `::error::` گیت‌هاب اکشنز.
- `--github-step-summary`: درخواست نوشتن جدول Markdown خلاصه در فایل `GITHUB_STEP_SUMMARY` (در صورت ست بودن متغیر `GITHUB_STEP_SUMMARY` به‌صورت خودکار هم نوشته می‌شود).
- `--json`: خروجی JSON با `command: "ci"`.

### `owncommit hook <stage>` (ورودی داخلی Git Hook)

- مراحل پشتیبانی‌شده: `pre-commit`، `commit-msg <file>` و `pre-push`.
- مطابق اصل اطمینان (`NFR-02`)، رفتار پیش‌فرض **Fail-Open** (`strict = false`) است؛ یعنی در صورت خطای غیرمنتظرهٔ داخلی، هشدار نمایش داده می‌شود اما کامیت متوقف نمی‌شود (برای حالت سخت‌گیر می‌توان `strict = true` را تنظیم کرد).

---

## ۵. پیکربندی چند هویتی (`path_mappings`) و متغیرهای محیطی

مطابق **قانون ایمنی بخش ۱۰.۲**، هویت مالک کامیت **هرگز** از فایل `.owncommit.toml` داخل مخزن خوانده نمی‌شود؛ کلیدهای هویتی در `.owncommit.toml` با هشدار نادیده گرفته می‌شوند.

### نمونهٔ فایل پیکربندی کاربر (`~/.config/owncommit/config.toml`)

```toml
default_policy = "clean-disclose"
strict = false
audit_enabled = true
default_identity = "personal"

[identities.personal]
name = "Ali Personal"
email = "12345+ali@users.noreply.github.com"

[identities.work]
name = "Ali Work"
email = "ali@company.example"

[identities.uni]
name = "Ali Student"
email = "ali@university.ac.ir"

[[path_mappings]]
path_prefix = "/home/ali/work"
identity = "work"

[[path_mappings]]
remote_pattern = "github.com/my-university/"
identity = "uni"
```

همچنین می‌توانید پروفایل‌های اضافی را مستقیماً با CLI بسازید:

```bash
owncommit init --profile work --name "Ali Work" --email "ali@company.example"
```

### ترتیب اولویت حل پیکربندی و هویت

1. **هویت (`OwnerIdentity`)**: مطابقت `[[path_mappings]]` (بر اساس `path_prefix` یا `remote_pattern` در پیکربندی کاربر) ← `default_identity` (یا تک‌پروفایل موجود) ← `.git/config` محلی ← `git config --global`.
2. **سیاست و قواعد**: پرچم‌های خط فرمان (`--policy`, `--fail-on`, ...) ← `.owncommit.toml` مخزن ← `~/.config/owncommit/config.toml` ← پیش‌فرض‌های داخلی (`clean-disclose`, `fail_on = "policy"`, `check_pr_body = true`, `squash_warning = true`).

### متغیرهای محیطی پشتیبانی‌شده

| متغیر | کاربرد |
| :--- | :--- |
| `OWNCOMMIT_CONFIG` | مسیر سفارشی برای فایل تنظیمات کاربر (جایگزین `~/.config/owncommit/config.toml`). |
| `OWNCOMMIT_ADAPTERS_DIR` | یک یا چند پوشه (جداشده با `:` در یونیکس یا `;` در ویندوز) حاوی فایل‌های `.toml` آداپتور سفارشی. |
| `OWNCOMMIT_AUDIT_LOG` | مسیر سفارشی برای فایل لاگ ممیزی (با بالاترین اولویت). |
| `OWNCOMMIT_GLOBAL_HOOKS_DIR` | مسیر سفارشی برای نصب Hookهای حالت `--global`. |

---

## ۶. همزیستی Hookها و مدیریت `core.hooksPath` (Husky / Lefthook / Global)

گیت در انتخاب پوشهٔ Hookها از اولویت زیر پیروی می‌کند:

```text
local core.hooksPath (مثلاً .husky)  ◀  global core.hooksPath  ◀  .git/hooks/
```

### سناریو ۱ — مخزن دارای هوک‌های شخصی از پیش موجود در `.git/hooks/`

هنگام اجرای `owncommit install`، اسکریپت‌های قبلی حذف نمی‌شوند؛ به نام `<stage>.owncommit-prev` منتقل شده و پس از اجرای موفق OwnCommit اجرا می‌شوند. با `owncommit uninstall` هوک‌های اصلی دقیقاً سر جای خود برمی‌گردند.

### سناریو ۲ — مخزن دارای Husky یا Lefthook (تنظیم `core.hooksPath` محلی)

اگر در مخزنی `.husky` فعال باشد (`git config --local core.hooksPath` برابر `.husky`):

```bash
owncommit install
# خروجی: Installed hooks (pre-commit, commit-msg) in .../.husky [mode: local-hookspath]
# اگر .husky/pre-commit یا .husky/commit-msg از قبل وجود داشته باشد، به *.owncommit-prev زنجیره می‌شود.
```

> **نکته:** اگر فقط `owncommit install --global` را اجرا کرده باشید، در مخزنی که `core.hooksPath` محلی دارد هوک سراسری اجرا نمی‌شود؛ دستورهای `owncommit doctor` و `owncommit status` این مورد را تشخیص داده و راهنمایی می‌کنند.

### سناریو ۳ — نصب سراسری برای همهٔ مخازن شخصی (`--global`)

```bash
owncommit install --global
# اگر از قبل core.hooksPath سراسری دیگری تنظیم شده باشد، owncommit برای جلوگیری از خرابکاری توقف می‌کند؛
# در صورت اطمینان از جایگزینی، با --force اجرا کنید:
owncommit install --global --force
```

### سناریو ۴ — محافظت در برابر `--no-verify`

اگر ابزار یا اسکریپتی با `git commit --no-verify` هوک‌های کامیت را دور بزند، با نصب هوک `pre-push` یا اجرای دستی پیش از Push می‌توانید کامیت‌ها را بررسی کنید:

```bash
owncommit install --with-pre-push
owncommit check --unpushed
```

---

## ۷. اکستنشن IDE (VS Code / Cursor / Antigravity / Windsurf)

اکستنشن **`owncommit-vscode`** (نسخهٔ `1.5.0`) بدون هیچ وابستگی زمان اجرای npm ساخته شده و روی **VS Code (`^1.90.0`)**، **Cursor**، **Antigravity** و **Windsurf** اجرا می‌شود. تمام منطق تشخیص و بازنویسی همچنان توسط باینری Rust (`owncommit ... --json`) انجام می‌شود.

### نصب از فایل `.vsix`

فایل‌های `.vsix` مخصوص هر سکو (`linux-x64`، `darwin-x64`، `darwin-arm64`، `win32-x64`) در صفحهٔ Releases منتشر می‌شوند و باینری `owncommit` را داخل خودشان به همراه دارند:

- **از رابط گرافیکی ویرایشگر:** Command Palette را باز کنید (`Ctrl+Shift+P` / `Cmd+Shift+P`)، گزینهٔ `Extensions: Install from VSIX...` را بزنید و فایل `.vsix` را انتخاب کنید.
- **از خط فرمان:**
  ```bash
  code --install-extension owncommit-vscode-1.5.0-linux-x64.vsix
  # یا در ویرایشگرهای هم‌خانواده: cursor / antigravity / windsurf
  ```

### ساخت محلی بستهٔ `.vsix` از سورس

اسکریپت `scripts/package-vsix.py` تنها با کتابخانهٔ استاندارد پایتون ۳ (بدون نیاز به `vsce` یا اینترنت) بستهٔ VSIX را می‌سازد:

```bash
# ۱. کامپایل باینری Rust و اکستنشن TypeScript
cargo build --release -p owncommit-cli
npm --prefix extensions/vscode run compile

# ۲. بسته‌بندی VSIX همراه با باینری برای سیستم فعلی (خروجی در dist/)
python3 scripts/package-vsix.py --binary target/release/owncommit

# یا ساخت بستهٔ سبک بدون باینری داخلی (اتکا به owncommit موجود در PATH)
python3 scripts/package-vsix.py --universal
```

### امکانات کلیدی و تنظیمات در IDE

- **نشانگر Status Bar:** نمایش وضعیت لحظه‌ای (`OwnCommit: clean-disclose`، `Hooks Off`، `Conflict` در صورت تداخل `core.hooksPath`، `Missing CLI` و تعداد کامیت‌های Push‌نشدهٔ دارای ردپای AI).
- **پایش لحظه‌ای Source Control (`vscode.git`):** هنگام تایپ در کادر پیام کامیت، `owncommit check --message ... --dry-run --json` با تاخیر کنترل‌شده (`owncommit.scmDebounceMs`) اجرا می‌شود و دکمهٔ **Clean AI Attribution in Commit Message** پیام را درجا پاک‌سازی می‌کند.
- **داشبورد تعاملی (`OwnCommit: Open Dashboard`):** نصب/حذف Hookها، تغییر ایمن سیاست مخزن در `.owncommit.toml` (بدون تغییر `[ci]`/`[[rules]]` و با رعایت **قانون ایمنی `10.2`**)، اجرای `doctor`، پیش‌نمایش جدول `history preview` همراه با دیالوگ تایید بومی پیش از `history apply --confirm` / `rollback`، مشاهدهٔ لاگ ممیزی و راهنمای آداپتورها.
- **ترتیب یافتن باینری:** `owncommit.binaryPath` ← باینری باندل‌شده در `extension/bin/<platform>-<arch>/` ← `target/release/owncommit` در مخزن ← `owncommit` در `PATH`.
- **تنظیمات اصلی (`settings.json`):** `owncommit.binaryPath`، `owncommit.autoCheckScmInput`، `owncommit.scmDebounceMs`، `owncommit.showStatusBar`، `owncommit.installWithPrePush` و `owncommit.auditLimit` (جزئیات کامل در [extensions/vscode/README.md](../extensions/vscode/README.md)).

---

## ۸. مستندات مرتبط

- [پرسش‌های متداول اخلاقی و فنی (FAQ)](faq.md)
- [راهنمای پیکربندی تیمی (`.owncommit.toml`)، CI و پیشگیری از Squash Merge (`R4`)](team-ci-guide.md)
- [قرارداد خروجی JSON نسخهٔ `1.0`](json-contract-v1.md)
- [راهنمای آداپتورهای داده‌محور (`adapters/`)](../adapters/README.md)
- [راهنمای مشارکت و توسعه](../CONTRIBUTING.md)
