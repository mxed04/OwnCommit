# گزارش یافته‌های فاز ۰ — راستی‌آزمایی فنی و جدول رفتار ابزارها

> **تاریخ آزمایش:** ۱۶ آذر ۱۴۰۵ (۷ دسامبر ۲۰۲۶)  
> **محیط تست محلی:** `git version 2.53.0`، `node v22.22.1`، `/usr/bin/ssh-keygen`، `/usr/bin/gpg`، `claude 2.1.191 (Claude Code)`  
> **ابزارهای غایب در محیط تست:** `rustc`، `cargo`، `git-filter-repo`، `pre-commit`، `gh`، `aider`، `gemini`، `codex`، `cursor`، `windsurf`

---

## ۱. خلاصهٔ وضعیت فرضیات (`A1` تا `A7`)

| شناسه | فرضیه | وضعیت | منبع / شواهد |
| :--- | :--- | :--- | :--- |
| **A1** | فهرست Contributors گیت‌هاب بر پایهٔ ایمیل `Author` و `Co-authored-by` (روی شاخهٔ پیش‌فرض) ساخته می‌شود. | **تأییدشده در مستندات گیت‌هاب** *(نیازمند تست E2E زنده با اکانت شخصی)* | مستندات رسمی گیت‌هاب (*Viewing a project's contributors*): شاخهٔ پیش‌فرض + ایمیل متصل به حساب + محدودیت ۱۰۰ نفر اول. |
| **A2** | فایل `.mailmap` روی Contributors گیت‌هاب اثری ندارد و فقط در ابزارهای محلی گیت اعمال می‌شود. | **تأیید قطعی (آزمایش عملی محلی)** | در `EXP 3`، `git shortlog -sn` دو کامیت را به نام `Ali Developer` تجمیع کرد، اما `git log --format="%an <%ae>"` نشان داد هدر خام کامیت همچنان `Claude <noreply@anthropic.com>` است. |
| **A3** | ایمیل `noreply` گیت‌هاب برای ثبت نام در Contributors کافی است. | **تأییدشده در مستندات گیت‌هاب** *(نیازمند تست E2E زنده)* | مستندات رسمی گیت‌هاب (*Setting your commit email address*): هر دو قالب `ID+user@users.noreply.github.com` و `user@users.noreply.github.com` به حساب متصل و در نمودار مشارکت شمرده می‌شوند. |
| **A4** | محاسبهٔ Contributors روی شاخهٔ پیش‌فرض است و به‌روزرسانی آن ممکن است تأخیر داشته باشد. | **تأییدشده در مستندات گیت‌هاب** *(نیازمند تست E2E زنده)* | مستندات رسمی گیت‌هاب: فقط شاخهٔ پیش‌فرض (و `gh-pages`)؛ بروزرسانی کش تا ۲۴ ساعت می‌تواند طول بکشد. |
| **A5** | بازنویسی تاریخچه امضای کامیت‌های قبلی را باطل می‌کند، اما پاکسازی پیام در `commit-msg` امضا را سالم نگه می‌دارد. | **تأیید قطعی (آزمایش عملی با SSH signing)** | در `EXP 4a`، `git verify-commit HEAD` پس از حذف `Co-authored-by` و افزودن `Assisted-by` در `commit-msg` خروجی `Good "git" signature` داد؛ در `EXP 4b` پس از `fast-export/import` امضا از بین رفت و تأیید شکست خورد. |
| **A6** | رفتار پیش‌فرض دستیارهای هدف و کلیدهای تنظیم آن‌ها. | **جمع‌آوری‌شده از مستندات رسمی ابزارها** | جزئیات کامل در بخش ۳ (جدول ۶+ دستیار) ثبت شده است؛ نصب واقعی Claude Code `2.1.191` در سیستم مشاهده شد. |
| **A7** | تداخل `core.hooksPath` با `.git/hooks` و هوک‌های سراسری. | **تأیید قطعی (آزمایش عملی محلی)** | در `EXP 5a/5b` تنظیم `core.hooksPath` محلی (مثل Husky) هم `.git/hooks` و هم `core.hooksPath` سراسری را کاملاً نادیده گرفت؛ در `EXP 5c` الگوی زنجیره‌سازی هر دو را اجرا کرد. |

---

## ۲. یافته‌های کلیدی آزمایش‌های عملی روی `git 2.53.0`

### یافتهٔ ۱ — باگ پنهانِ متغیرهای محیطی `GIT_AUTHOR_*` هنگام مقابله با `R2` (`EXP 2` و `EXP 6`)
* **آنچه رخ داد:** وقتی دستوری مانند `git commit --author="Claude <noreply@anthropic.com>"` اجرا می‌شود، گیت متغیرهای محیطی `GIT_AUTHOR_NAME`، `GIT_AUTHOR_EMAIL` و `GIT_AUTHOR_DATE` را به فرآیند هوک‌های `commit-msg` و `post-commit` منتقل (Export) می‌کند.
* **اثر فنی:**
  1. تغییر دادن `git config user.name/email` داخل هوک `commit-msg` روی `Author` کامیت در حال ساخت **هیچ اثری ندارد** (`Author` همچنان `Claude` ماند).
  2. حتی اگر در `post-commit` دستور `git commit --amend --reset-author` اجرا شود، تا زمانی که `GIT_AUTHOR_NAME` و `GIT_AUTHOR_EMAIL` از محیط حذف (`env -u`) نشوند، `--reset-author` باز هم مقدار قدیمیِ داخل محیط (`Claude`) را برمی‌دارد! با حذف آن متغیرها (`env -u`) و محافظ ضدحلقه (`OWNCOMMIT_GUARD=1`)، `Author` با موفقیت به `Ali Developer <ali@example.com>` برگشت.
* **تصمیم معماری تأییدشده:** رفتار پیش‌فرض برای `R2` باید **شناسایی از طریق `git var GIT_AUTHOR_IDENT` در `pre-commit`/`commit-msg` و توقف پیش از امضا** باشد؛ و حالت اختیاری `post-commit` (برای کامیت‌های بدون امضا) حتماً باید پیش از `--amend --reset-author` متغیرهای `GIT_AUTHOR_*` و `GIT_COMMITTER_*` را پاک کند.

### یافتهٔ ۲ — حفظ هم‌نویسندهٔ انسانی، متن فارسی و `idempotent` بودن (`EXP 1`)
* آزمایش روی پیام `Conventional Commits` با متن فارسی UTF-8، خط بدنهٔ اضافه‌شده توسط ابزار (`Generated with Claude Code`)، یک هم‌نویسندهٔ انسانی (`Sara Human`) و تریلر AI نشان داد:
  * پارس کردن با `git interpret-trailers` بدون خطا هر دو تریلر را تفکیک کرد.
  * حذف خط بدنهٔ AI و `Co-authored-by` ابزار + درج `Assisted-by: Claude Code` با `--if-exists addIfDifferent` ساختار فارسی و `Co-authored-by: Sara Human` را سالم نگه داشت.
  * اجرای دوبارهٔ همان عملیات روی خروجی بار اول هیچ تفاوتی (`diff` خالی) تولید نکرد (**Idempotency تأیید شد**).

### یافتهٔ ۳ — امضای دیجیتال SSH (`EXP 4`)
* هوک `commit-msg` قبل از امضای SSH اجرا می‌شود؛ بنابراین پاکسازی `R1` و افزودن `Assisted-by:` در `commit-msg` برچسب امضای معتبر (`Good "git" signature`) را **کاملاً حفظ کرد**.
* در مقابل، بازنویسی تاریخچه از طریق `git fast-export` / `git fast-import` امضا را حذف/باطل کرد. بنابراین هشدار `FR-14` و اولویت‌بندی پیشگیری در Hook بر بازنویسی کاملاً ضروری است.

### یافتهٔ ۴ — اولویت و تداخل `core.hooksPath` (`EXP 5`)
* با تست مستقیم روی `git 2.53.0` مشخص شد ترتیب اولویت گیت به شکل زیر است:
  `local core.hooksPath` (مثل `.husky`) ⟵ `global core.hooksPath` ⟵ `.git/hooks/`
* یعنی اگر روی مخزنی از Husky یا Lefthook استفاده شود، نصب صرفاً سراسری `OwnCommit` با `core.hooksPath` روی آن مخزن **اصلاً اجرا نخواهد شد**. پس پشتیبانی مستقیم از الگوی زنجیره‌سازی و تشخیص این تداخل در `doctor` حیاتی است.

### یافتهٔ ۵ — انتخاب موتور بازنویسی تاریخچه برای فاز ۳ (`EXP 7`)
* ابزار `git-filter-repo` در محیط استاندارد لینوکس تست‌شده نصب نبود (`no git-filter-repo`)؛ بنابراین تکیهٔ اجباری به آن با شرط `NFR-11` (بدون وابستگی سنگین) در تعارض است.
* در آزمایش `EXP 7`:
  * `git bundle create backup.bundle --all` کل مخزن (همهٔ شاخه‌ها، تگ‌های سبک و تگ‌های Annotated و `HEAD`) را در یک فایل فشرده پشتیبان‌گیری کرد و با `git bundle verify` تأیید شد.
  * `git fast-export --all --signed-tags=strip --tag-of-filtered-object=rewrite` خروجی ساخت‌یافته و تمیزی شامل `commit`، `author`، `committer`، `from`، `merge`، `reset` و `tag` داد.
* **تصمیم فاز ۰:** موتور بازنویسی تاریخچهٔ فاز ۳ داخل خود **Rust** بر پایهٔ جریان `git fast-export` / `git fast-import` و پشتیبان‌گیری `git bundle` پیاده‌سازی می‌شود تا صفر وابستگی خارجی داشته باشد.

### یافتهٔ ۶ — بنچمارک زمان اجرا (`EXP 8`)
* حتی یک فراخوانی فرآیند خارجی `git interpret-trailers` روی این سیستم حدود **۲۰ میلی‌ثانیه** طول کشید (بسیار کمتر از سقف سخت ۱۵۰ میلی‌ثانیه در `NFR-01`).
* با پیاده‌سازی منطق اصلی پارس پیام در **Rust**، زمان اجرای Hook به‌راحتی زیر **۱۰ تا ۲۰ میلی‌ثانیه** نگه داشته خواهد شد.

---

## ۳. جدول رفتار دستیارهای هوش مصنوعی (`A6` — بر اساس مستندات رسمی)

> این جدول پایهٔ طراحی فایل‌های داده‌محور در پوشهٔ `adapters/` برای فاز ۱ و ۲ است.

| ابزار | رفتار پیش‌فرض در گیت | الگوی هویت / تریلر / بدنه | تنظیم رسمی غیرفعال‌سازی در مبدا (لایهٔ A) |
| :--- | :--- | :--- | :--- |
| **Claude Code** | درج تریلر هم‌نویسنده در کامیت + فوتر در PR (`R1`, `R5`) | `Co-Authored-By: Claude <noreply@anthropic.com>` (یا مدل خاص مثل `Claude Opus/Sonnet ... <noreply@anthropic.com>`)؛ در PR خط `Generated with Claude Code` | در `~/.claude/settings.json` یا `.claude/settings.local.json`: تنظیم `"attribution": { "commit": "", "pr": "" }` (کلید قدیمی `includeCoAuthoredBy` منسوخ شده است) |
| **Aider** | افزودن `(aider)` به نام `Author` و `Committer` (`R2`) یا در حالت جدیدتر تریلر `Co-authored-by` (`R1`) و پیشوند پیام (`R5`) | `Your Name (aider)` در Author/Committer؛ یا `Co-authored-by: aider (...) <noreply@aider.dev>`؛ یا پیشوند `aider: ` | در `.aider.conf.yml` یا فلگ‌ها: `attribute-author: false`، `attribute-committer: false`، `attribute-co-authored-by: false` |
| **GitHub Copilot / VS Code** | افزودن هم‌نویسنده برای کامیت‌های دارای ویرایش AI یا چت (`R1`) | `Co-authored-by: GitHub Copilot <...>` (یا `copilot-swe-agent[bot]` در عامل ابری `R3`) | در `settings.json` ویرایشگر VS Code: `"git.addAICoAuthor": "off"` و `"github.copilot.advanced": { "coAuthoredBy": false }` |
| **Cursor (IDE & CLI)** | افزودن تریلر در کامیت‌های ایجنت محلی (`R1`)؛ ایجنت ابری با اکانت ربات کامیت می‌زند (`R3`) | `Co-authored-by: Cursor <...>` (و در CLI/Agent فوترهای مشخص) | در IDE: `Cursor Settings > Agent > Attribution`؛ در CLI (`~/.cli-config.json`): `"attribution": { "attributeCommitsToAgent": false }` |
| **OpenAI Codex CLI** | به‌صورت پیش‌فرض تریلر اجباری ندارد، اما از طریق سیاست محیطی یا هوک می‌تواند `Author`/`Committer` یا تریلر را ست کند (`R2`, `R1`) | در صورت تنظیم: `GIT_AUTHOR_NAME="Codex"`, `GIT_AUTHOR_EMAIL="codex@openai.com"` یا `Co-authored-by: Codex <codex@openai.com>` | در `~/.codex/config.toml` بخش `[shell_environment_policy]` تنظیم‌نشده رها شود |
| **Gemini CLI** | رفتار وابسته به دستورالعمل یا پرامپت است؛ ممکن است بر اساس دستورالعمل پروژه تریلر `Co-authored-by` بگذارد (`R1`, `R5`) | مثلاً `Co-authored-by: Gemini CLI <...>` یا متن ذکرشده در دستورالعمل `GEMINI.md` | تعریف قانون صریح در فایل `GEMINI.md` سراسری/پروژه برای عدم درج `Co-authored-by` + محافظت با Hook |
| **Windsurf** | به‌صورت پیش‌فرض از تنظیمات استاندارد گیت محلی تبعیت می‌کند مگر در پرامپت/قواعد یا اکستنشن زیرین ذکر شود | وابسته به قواعد `.windsurfrules` یا ابزارهای همراه | کنترل از طریق `.windsurfrules` + محافظت با Hook |

---

## ۴. چک‌لیست تست زنده روی گیت‌هاب (تکمیل نهایی `A1`, `A3`, `A4`)

به‌دلیل اجرا شدن آزمایش‌های بالا در محیط آفلاین، مراحل کوتاه زیر برای تأیید نهایی `A1`، `A3` و `A4` روی یک مخزن خصوصی/عمومی آزمایشی در گیت‌هاب شما پیشنهاد می‌شود:

1. یک مخزن آزمایشی موقت روی GitHub بسازید و کلون کنید.
2. یک کامیت با `Author` ایمیل `noreply` گیت‌هاب خودتان و `Committer` با ایمیل متفاوت (`test-committer@example.com`) و بدون تریلر بزنید و روی `main` پوش کنید ← بررسی کنید در **Insights > Contributors** فقط شما ثبت می‌شوید (`A1` و `A3`).
3. یک کامیت دیگر با `Co-authored-by: Claude <noreply@anthropic.com>` روی شاخهٔ غیرپیش‌فرض (`test-branch`) پوش کنید ← بررسی کنید تا پیش از Merge به `main` در نمودار ظاهر نمی‌شود (`A4`)، و پس از Merge بررسی کنید آیا ایمیل‌های غیرمتصل به اکانت گیت‌هاب در بخش Contributors یا فقط روی کامیت دیده می‌شوند.
4. فایل `.mailmap` را اضافه کنید و ایمیل تستی را به ایمیل خودتان مپ کنید ← تأیید کنید ظاهر وب گیت‌هاب تغییری نمی‌کند (`A2`).
