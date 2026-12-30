# Qasd (قَصْد)

![Qasd: whole-disk file search for Windows](assets/banner.svg)

[![Release](https://img.shields.io/github/v/release/alimwork85-web/qasd?color=2a78d6)](https://github.com/alimwork85-web/qasd/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/alimwork85-web/qasd/total?color=2a78d6)](https://github.com/alimwork85-web/qasd/releases)
[![Windows 10/11](https://img.shields.io/badge/Windows-10%20%2F%2011-0078D4?logo=windows)](https://github.com/alimwork85-web/qasd/releases/latest)
[![Rust](https://img.shields.io/badge/Rust-fast-dea584?logo=rust)](https://www.rust-lang.org/)
[![License: MIT](https://img.shields.io/badge/license-MIT-green)](https://github.com/alimwork85-web/qasd/blob/main/LICENSE)

**Developer:** Ali Alhumedi · [Download](https://github.com/alimwork85-web/qasd/releases/latest) · [Changelog / سجل التغييرات](https://github.com/alimwork85-web/qasd/blob/main/CHANGELOG.md)

**Qasd** is a whole-disk file search for Windows. It finds files by name and format even when you mistype them, and shows what is using your disk space. It has a search window on **Alt+Q**, a command-line interface with a small background daemon, a Rust crate, and an MCP server for coding agents.

Qasd is a Windows port of [fsearch](https://github.com/noahdunnagan/fsearch) (macOS, MIT). The search engine (name index, fuzzy matching, query language, git filters, MCP) comes from fsearch. The macOS-specific layers were rewritten for Windows.

---

[![Qasd finding a misspelled file, previewing it and showing what fills the disk](assets/demo.gif)](https://github.com/alimwork85-web/qasd/releases/download/v0.13.0/qasd-demo.mp4)

The files in the video are made up. Click it for the full-quality version.

## Contents

- [Quick start](#quick-start)
- [Search window (Alt+Q)](#search-window-altq)
- [Query syntax](#query-syntax)
- [Disk usage](#disk-usage)
- [Speed](#speed)
- [Administrator rights](#administrator-rights)
- [API and MCP](#api-and-mcp)
- [Environment variables](#environment-variables)
- [How it works on Windows](#how-it-works-on-windows)
- [Limitations](#limitations)
- [Contributing](#contributing)
- [العربية](#بالعربية)
- [License and credits](#license-and-credits)

---

## Quick start

**Option 1: build from source**

```powershell
cargo build --release
.\target\release\qasd.exe install   # copies to %LOCALAPPDATA%\Qasd\bin, adds it to PATH, starts with Windows
```

**Option 2: download**

1. Download the zip from [Releases](https://github.com/alimwork85-web/qasd/releases).
2. Extract it and double-click `install.cmd`.

**Then try it:**

```powershell
qasd qasd main                 # find files by name
qasd "ext:pdf invoice"         # by name and format
```

---

## Search window (Alt+Q)

Press **Alt+Q** anywhere. A search box opens over whatever you are doing, and results update as you type. Each result shows its file icon and folder, with the part that matched your words in blue.

![The search window in dark mode, with the preview pane](assets/window-dark.png)

![The search window in light mode](assets/window-light.png)

| Key | Action |
| --- | --- |
| Typing | Search by name and format (`ext:pdf`, `type:image`) |
| ↑ ↓, PgUp, PgDn | Move through results |
| Enter | Open the file |
| Ctrl+1..Ctrl+9 | Open the 1st..9th result (or copy the calculator's result) |
| Ctrl+Shift+Enter | Run the selected app or executable as administrator |
| Ctrl+Enter | Show the file in its folder |
| Ctrl+C | Copy its path |
| Right-click, Menu key, or Shift+F10 | Open the file's Explorer context menu (open with, send to, copy, delete, properties, shell extensions). Shift+right-click shows the extended menu. |
| Drag a result | Drop the file into any program: mail, editor, chat, or folder |
| Ctrl+click, Shift+click, or Shift+↑ ↓ PgUp PgDn | Choose several files and folders. Drag them together, copy their paths with Ctrl+C, or move them to the Recycle Bin with Delete (after one question). What can't go to the bin stays where it is. A plain click goes back to one. |
| Ctrl+P | Show or hide the preview pane |
| Ctrl+M | In disk usage: show or hide the map |
| Home, End | First or last result, when the search box is empty (with text in it they move the cursor) |
| Ctrl+U, the pie button, or right-click a folder | Open disk usage (see [Disk usage](#disk-usage)) |
| Empty search box | Show recent searches. Enter runs one again, Delete removes it. |
| Esc, or click elsewhere | Close the window |

**Preview pane.** It shows a thumbnail for images, videos, PDFs and folders. For text files it shows the first lines. For other files it shows the icon, type, size and date. Files that exist only in OneDrive's cloud are never downloaded for preview.

**Other behavior:**

- Each result shows its size and date. A folder's size is the total of everything inside it, summed from the index, so no disk access is needed.
- Inline calculator: type an expression (`15% * 80`, `200 + 10%`, `٢٠٠ + ١٠٪`) and press Enter or Ctrl+1 to copy the result; dates and phone numbers are ignored unless prefixed with `=` or spaced around `-`.
- Windows Settings: 55 `ms-settings:` pages searchable in Arabic, English, or the wrong keyboard layout.
- Draggable window that remembers its position (right-click an empty area or the tray icon to reset to center) and stays clamped inside the monitor's work area across multi-monitor DPI setups.
- Files you open rank higher in future searches.
- The app lives in the system tray. Right-click the tray icon to start with Windows or quit.
- When an internal drive runs low (under 10 GB free, or under a tenth of a small drive), one silent notification says so. Click it to see what takes the space on that drive. It is not repeated until the drive has room again, and the tray icon's menu turns it off.
- It is plain Win32, so it opens instantly and uses a few MB of memory.
- It follows the system's light or dark theme and DPI settings. Menus, confirmations and the tray icon follow it too.
- Enter and the other keys always act on the results of what is typed now: pressed before they arrive, they wait for them.
- The list scrolls with the wheel, a touchpad, a finger, or by dragging the mark at its edge.
- After a program is removed, folders it left behind are offered at the top of the empty search box and of `app:`. Nothing is deleted without asking.
- Motion is short and rare: the window fades in, the selection glides between rows, the list scrolls smoothly, the window grows and shrinks with its results, the preview pane slides in, disk usage folders slide in from the side you went, the map zooms into the folder you open, a deleted row fades and the rows below close up, bars grow, and the window fades out when it hides.

---

## Query syntax

```text
qasd "readme in:~\Documents"              # inside a folder (C:\..., ~\..., or relative)
qasd "type:image size:>5mb mtime:<7d"     # by type, size and modification time
qasd "src/**/*.{c,h} !test/ init"         # globs; ! excludes
qasd "git:modified in:~\Projects\app"     # git status filters
```

**Matching rules:**

- Words are fuzzy and forgive typos: one letter in a short word, two in words of 8 or more letters. For example, `mian.rs` finds `main.rs`.
- `'exact` matches exactly.
- `^prefix` matches the start of a name, and `suffix$` matches the end.
- `!exclude` leaves out matches.
- Arabic words also match their other common spellings: with or without hamza (ا أ إ), ة or ه, ى or ي, and with or without diacritics. `اسامه` finds `أسامة`.
- A word typed with the wrong keyboard layout still finds what you meant: `قثشيةث` finds `readme`, and `sghl` finds `سلام`.
- A phrase with spaces goes in quotes, for example `"annual report"`.

**Everyday Arabic:** a time, a size or an order at the end of a search is understood as such.

| Type | To find |
| --- | --- |
| `صور أمس`, `ملفات اليوم`, `pdf الشهر الماضي` | A type or format last modified then. Also `هذا الأسبوع`, `الأسبوع الماضي`, `هذا الشهر`, `هذه السنة`, `السنة الماضية` |
| `أكبر من 500 ميجا`, `فيديو أصغر من 1 جيجا` | By size |
| `تقرير الأحدث`, `ملفات الأكبر` | Sorted by newest or largest |

These words are names too: one word alone (`أمس`), words followed by more of a name (`صور اليوم الوطني`) and words in quotes (`"صور أمس"`) are only looked for in names. In any case, a file named with all the words, in that order, comes first.

**Filters:**

| Filter | Purpose |
| --- | --- |
| `ext:` | File extension |
| `type:` / `kind:` | File type or category |
| `in:` | Folder to search in |
| `size:` | File size |
| `mtime:` | Modification time |
| `path:` | Match against the full path |
| `re:` | Regex on names |
| `dupe:` | Files with an identical copy elsewhere, grouped (1 MB or larger; system, program and AppData folders are left out). Combine it with other filters: `dupe: in:~\Pictures type:image` |
| `limit:` | Maximum number of results |
| `git:` | Git status: `modified`, `staged`, `untracked`, `clean`, `tracked`, `ignored`, `conflict` |

---

## Disk usage

Press **Ctrl+U** in the search window, click the pie button, or right-click a folder. It shows what takes up space:

- The contents of a folder, largest first (cloud-only OneDrive files and duplicate NTFS hard links count as 0 B on disk, while keeping their logical size for search).
- Each item's size, its share of the total, and a bar.
- A map beside the list: each item is a rectangle as large as its share, folders darker, and what is safe to delete in green. Click one to select it, double-click a folder to go into it. The smallest items are together under «أخرى» (others). **Ctrl+M** hides the map. On screens too narrow for both, only the list shows.
- Every drive, when no folder is selected — or the active File Explorer tab's folder if Qasd was opened from Explorer.

Click any breadcrumb segment to jump up, press Enter to go in, Backspace or Alt+Up to go up, Alt+Left/Right for history, F5 to refresh, Delete to move to the Recycle Bin, and Esc to return to search. Sizes come from the index, so the view appears in a fraction of a second without reading the disk.

---

## Speed

Measured on Windows 11 with a C: drive holding about 2 million entries.

| Operation | Result |
| --- | --- |
| First full index, as administrator (read from the MFT) | 5.3 s |
| First full index, as a normal user (folder crawl) | 9.5 s warm, 34 s cold |
| Restart, catching up on changes (change journal) | 0.08 s |
| Find a file by name, in the daemon | ~0.8 ms |
| CLI search, end to end (mostly Windows process start) | ~28 ms |
| New, renamed, edited or deleted file appears in results | Under one CLI round trip (~30 ms) |
| Name index on disk | 59 MB |
| Daemon memory | ~50 MB |

Index times and memory use depend on the number of files and the hardware.

---

## Administrator rights

As a normal user, Qasd indexes every folder you can open. It skips the few folders that only administrators can read.

If you run the daemon elevated, it also indexes those folders. It builds the index directly from each NTFS drive's master file table, which is several times faster.

To index everything without a UAC prompt at every start, run this once. It asks for administrator rights one time (UAC) and creates a sign-in task with the highest privileges:

```powershell
qasd install --login
```

The task runs a copy of its own in `Program Files\Qasd`. Only administrators can change that folder, so no other program can replace the file that runs as administrator.

Folders that were refused while Qasd ran as a normal user are rescanned the first time it runs as administrator.

The change journal (restart catch-up and overflow recovery) works with or without administrator rights.

---

## API and MCP

**JSON API.** The daemon listens on the named pipe `\\.\pipe\qasd-<hash>`. Only the current user can open it. You can also use `qasd stdio`. Paths on the wire use the index form, `/C:/Users/me/x.txt`, and requests accept either form.

```json
{"q": "qasd main", "limit": 20, "offset": 20}
{"q": "main.rs", "boost": true, "near": "C:\\Users\\me\\app\\src\\lib.rs", "git": true}
{"op": "open", "path": "C:\\Users\\me\\app\\src\\main.rs"}
{"op": "recent", "in": "~\\Projects\\app"}
```

**MCP server for coding agents.** `qasd mcp` runs an MCP server over stdio. It provides `find_files`.

```powershell
claude mcp add -s user qasd -- "%LOCALAPPDATA%\Qasd\bin\qasd.exe" mcp
```

**Other commands:**

| Command | Purpose |
| --- | --- |
| `qasd status` | Show daemon status |
| `qasd stop` | Stop the daemon |
| `qasd serve` | Run the daemon in the foreground |
| `qasd uninstall` | Remove Qasd |
| `qasd bench <query>` | Benchmark a query |

---

## Environment variables

| Variable | Effect |
| --- | --- |
| `QASD_DRIVES=C,D` | Index only these drives (default: all fixed and removable drives) |
| `QASD_NO_REMOVABLE=1` | Leave out USB drives and memory cards |
| `QASD_SKIP=D:\VMs;E:\backup` | Leave out these folders |

---

## How it works on Windows

| fsearch (macOS) | Qasd (Windows) |
| --- | --- |
| `getattrlistbulk` crawl | As administrator: each NTFS drive's `$MFT` is read and parsed directly (names, parents, sizes, times, links). Otherwise: `FindFirstFileExW` with `FindExInfoBasic` and `LARGE_FETCH`, with folders crawled in parallel using rayon. |
| FSEvents | `ReadDirectoryChangesW` on each drive root, covering the whole subtree |
| FSEvents replay after restart or dropped events | NTFS change journal (USN), readable without administrator rights. Only folders changed since the last run are relisted. Folder modification times are used where the journal cannot say. |
| Unix socket | Named pipe with overlapped I/O, ACL limited to the current user and SYSTEM |
| malloc space-efficient mode | mimalloc, with `mi_collect` when idle |
| launchd LaunchAgent | Task Scheduler sign-in task |
| `~/Library/Application Support/FSearch` | `%LOCALAPPDATA%\Qasd` |
| `/Users/me/x` | `/C:/Users/me/x` internally (one tree, drives under `/`); `C:\Users\me\x` on screen |

Symbolic links, junctions and mount points are listed as links and never followed. Paths are stored as WTF-8, so any NTFS file name round-trips correctly.

---

## Qasd or Everything?

[Everything](https://www.voidtools.com/) by voidtools is the best-known file search on Windows, and it is free. Qasd is a different tool with a different focus. Use this table to choose:

| | Everything | Qasd |
| --- | --- | --- |
| Price and license | Freeware | MIT, open source |
| Search by file name | Yes, instant | Yes, with typo tolerance |
| Search inside files | Yes, through `content:`, but files are not indexed and the search is slow | No: names and formats only, to stay light |
| Regex | Yes | Yes, on names (`re:`) |
| Boolean operators | Yes (`\|`, `!`, default AND) | Yes (`!` for exclusion, plus `'exact`, `^prefix`, `suffix$`) |
| Git status filters | No | Yes (`git:modified`, `git:staged`, and others) |
| Disk usage view | Not in its documentation | Yes (Ctrl+U) |
| Preview pane | Not in its documentation | Yes (Ctrl+P) |
| Remote access | HTTP and ETP servers, and a command-line client (es.exe), in the full version | JSON API over a named pipe, and an MCP server for coding agents |
| Maturity | Established, with versions running from Windows XP to Windows 11 | New project, first public release |

**Measured side by side** on the same Windows 11 PC, both indexing the same 2.18 million files and folders, both asked for 50 results through their command-line clients:

![Name search: Qasd 26.3 ms, Everything 44.9 ms](assets/vs-everything.svg)

Both times are mostly the cost of starting a Windows process; each tool's own lookup takes about a millisecond. To repeat it: start Everything and Qasd, then run `.\examples\bench_everything.ps1 -Es path\to\es.exe`.

**Choose Everything** if you mainly search by file name, want the most mature tool, or need network and SDK integrations.

**Choose Qasd** if you want one tool that combines name search, typo tolerance, Arabic spellings, duplicate files and disk usage, and you want to read or change the code.

**Notes on the comparison:**

- All speed numbers are from one machine. The side-by-side test covers name search only, end to end from the command line; it does not compare indexing time or memory.
- "Not in its documentation" means the features are not described in Everything's official FAQ. It does not mean they are impossible.

---

## Limitations

- Qasd searches names and formats only, not the text inside files.
- Files that exist only in OneDrive's cloud are never downloaded by a search or a preview.
- Index times on the first run depend on the number of files. Without administrator rights, the first index of a large drive is slower (see [Speed](#speed)).

---

## Contributing

Contributions are welcome from any developer: bug reports, fixes, features, and documentation. Read [CONTRIBUTING.md](https://github.com/alimwork85-web/qasd/blob/main/CONTRIBUTING.md) for how to report an issue, set up the project, and open a pull request.

Short version: open an issue for bugs and ideas, run `cargo fmt` and `cargo test`, and open a pull request.

---

## بالعربية

**قصد** أداة بحث فائقة السرعة في كل أقراص ويندوز، وهي نسخة لويندوز من أداة fsearch التي تعمل على ماك فقط. تبحث في أسماء الملفات وصيغها بتسامح مع الأخطاء الإملائية.

**التثبيت:** نزّل ملف zip من صفحة [الإصدارات](https://github.com/alimwork85-web/qasd/releases)، ثم فك الضغط واضغط مرتين على `install.cmd`.

**نافذة البحث:** اضغط **Alt+Q** في أي مكان واكتب اسم الملف، فتظهر النتائج أثناء الكتابة.

- **Enter** يفتح الملف، و**Ctrl+1..Ctrl+9** يفتح النتيجة الأولى إلى التاسعة، و**Ctrl+Shift+Enter** (أو «تشغيل كمسؤول» في القائمة) يشغّل التطبيق أو الملف التنفيذي بصلاحيات المدير، و**Ctrl+Enter** يفتح مجلده، و**Ctrl+C** ينسخ مساره، و**Esc** يغلق النافذة.
- النقر بالزر الأيمن على أي نتيجة يعرض قائمة الملف نفسها التي تظهر في المستكشف.
- اسحب أي نتيجة وأفلتها في برنامج آخر.
- **اختيار عدة نتائج:** انقر مع **Ctrl** لإضافة نتيجة أو إزالتها، أو مع **Shift** لاختيار كل ما بينهما (أو Shift مع السهمين). ثم اسحبها معاً، أو انسخ مساراتها بـ **Ctrl+C**، أو انقلها إلى سلة المحذوفات بـ **Delete** بعد سؤال واحد. وما لا يمكن نقله إلى السلة يبقى في مكانه. والنقر العادي يعيدك إلى نتيجة واحدة.
- **آلة حسابية مدمجة:** اكتب عملية مثل `15% * 80` أو `٢٠٠ + ١٠٪` لنسخ الناتج فوراً بـ Enter أو Ctrl+1 (مع تجاهل التواريخ وأرقام الهاتف).
- **إعدادات Windows:** ابحث عن 55 صفحة من إعدادات ويندوز بالعربية أو الإنجليزية أو بلغة الكيبورد الخطأ (مثل «الشاشة» أو `display`).
- **سحب النافذة وتعدد الشاشات:** اسحب النافذة من أي مساحة فارغة لحفظ موقعها، مع خيار «إعادة للمنتصف» في القائمة، وتقييدها داخل حدود الشاشة بسلاسة عبر الشاشات.
- **Ctrl+P** يُظهر لوحة المعاينة أو يخفيها.
- **Enter** وبقية المفاتيح تعمل دائماً على نتائج النص المكتوب الآن، فإن ضُغطت قبل وصولها انتظرتها.
- **التمرير** بالعجلة أو لوحة اللمس أو الإصبع أو بسحب علامة التمرير، و**Home/End** لأول نتيجة وآخرها حين يكون المربع فارغاً.
- بعد إزالة برنامج تظهر المجلدات التي تركها أعلى مربع البحث الفارغ وأعلى `app:`، ولا يُحذف منها شيء دون سؤالك.
- **البحث بكلام عادي:** اكتب «صور أمس» أو «pdf الشهر الماضي» (حسب آخر تعديل) أو «أكبر من 500 ميجا»، وأضف «الأحدث» أو «الأكبر» في الآخر لترتيب النتائج، مثل «تقرير الأحدث». الكلمة وحدها («أمس») أو ما بين علامتي تنصيص («"صور أمس"») يُبحث عنها في الأسماء فقط، والملف الذي يحمل اسمه الكلمات كلها بترتيبها يظهر أولاً.
- عندما يكون مربع البحث فارغاً تظهر عمليات البحث السابقة.
- **حركة قصيرة وسريعة:** التحديد ينزلق بين النتائج، والقائمة تنساب عند التمرير، والنافذة تكبر وتصغر مع عدد النتائج، ولوحة المعاينة تنزلق من جانبها، ومجلدات «حجم المجلدات» تدخل من الجهة التي ذهبت إليها، والخريطة تكبر داخل المجلد الذي تفتحه، والصف المحذوف يتلاشى وتصعد الصفوف التي تحته، والنافذة تتلاشى حين تختفي.

**حجم المجلدات:** اضغط **Ctrl+U** لمعرفة ما يشغل مساحة القرص: المحتويات من الأكبر إلى الأصغر (مع استثناء ملفات OneDrive السحابية والروابط الصلبة المكررة من حجم القرص)، مع شريط مسار تفاعلي وتاريخ تنقل (`Alt+Left/Right` و`Alt+Up` و`F5`). وإذا استُدعي «قصد» من داخل مستكشف ويندوز فسيفتح `Ctrl+U` مباشرة على مجلد التبويب النشط. وبجانب القائمة **خريطة**: مستطيل لكل عنصر بقدر حجمه، والمجلدات أغمق، والآمن للحذف بالأخضر. انقر المستطيل لتحديده، وانقر المجلد مرتين لدخوله، و**Ctrl+M** يخفي الخريطة. وعلى الشاشات الضيقة تظهر القائمة وحدها. وهذا كله يُحسب من الفهرس دون قراءة القرص.

**البحث من الطرفية:**

```powershell
qasd تقرير                          # بالاسم
qasd "in:~\Desktop pdf"             # داخل مجلد محدد
qasd "dupe: in:~\Pictures"         # الصور المكررة
qasd "صور أمس"                      # صور عُدّلت أمس
```

**التشغيل التلقائي:** `qasd install --login` يجعل الخدمة تعمل عند تسجيل الدخول. وإذا شغّلته من طرفية بصلاحيات المدير فستُفهرَس أيضاً المجلدات التي لا يقرؤها إلا المدير. وتشغّل مهمة الدخول نسخة خاصة بها في `Program Files\Qasd` لا يغيّرها إلا المدير، فلا يستطيع برنامج آخر استبدال الملف الذي يعمل بصلاحيته.

**الأقراص الخارجية:** تُفهرس أسماء الملفات على الأقراص الثابتة وعلى أقراص USB وبطاقات الذاكرة تلقائياً. القرص المتصل يُفهرس خلال ثانية، والمفصول يختفي من النتائج.

**تنبيه امتلاء القرص:** إذا بقي في قرص داخلي أقل من 10 جيجابايت (أو أقل من عُشر القرص الصغير) يظهر إشعار واحد صامت، والنقر عليه يفتح عرض المساحة على ذلك القرص. ولا يتكرر حتى يتسع القرص من جديد، ويوقَف من قائمة أيقونة «قصد» قرب الساعة.

---

## License and credits

MIT License. Copyright © 2026 **Ali Alhumedi**. Built on fsearch, copyright © 2026 Noah Dunnagan.

See [LICENSE](https://github.com/alimwork85-web/qasd/blob/main/LICENSE).
