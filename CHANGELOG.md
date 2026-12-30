# Changelog / سجل التغييرات

Qasd — by **Ali Alhumedi**. Built on [fsearch](https://github.com/noahdunnagan/fsearch) (MIT).

---

## Next version (not released) / الإصدار القادم (لم يُنشر)

### English

**Search in everyday Arabic:** `صور أمس`, `pdf الشهر الماضي` or `أكبر من 500 ميجا` now work as they read: a type, a time (the day a file was last modified) and a size. End with `الأحدث` or `الأكبر` to sort by newest or largest. One word alone, or words in quotes, are still a file's name, and a file named with all the words, in that order, comes first.

**Low disk space notice:** when an internal drive has less than 10 GB free (or less than a tenth of a small drive), Qasd shows one silent notification, and a click on it opens disk usage for that drive. It is not repeated until the drive has 15 GB free again (half as much again as its limit) and then runs low once more. To turn it off, right-click the tray icon and clear `التنبيه عند امتلاء القرص`. USB sticks, memory cards and drives left out of the index have no notice.

**Choose several results:** Ctrl+click adds a result or takes it away, Shift+click takes every one up to it, and Shift with ↑, ↓, PgUp or PgDn does the same from the keyboard. Then drag them together, copy their paths (Ctrl+C, one on each line), or move them to the Recycle Bin (Delete, or the right-click menu). One question comes first, with how many they are, their size and what will stay. Nothing among several is ever deleted for good: what can't go to the Recycle Bin stays in its place, and Qasd says which and why. A plain click or an arrow goes back to one result.

**Deleting one result is as safe as deleting several:** it goes to the Recycle Bin, or it stays in its place and Qasd says why. Before, a file on a drive with no Recycle Bin (such as a USB stick), or one too large for the bin, could be deleted for good without a word, and a file in a OneDrive folder could be taken for a link and deleted without going to the bin. Clearing a known cache is still permanent, and the question still says so.

**The administrator copy is out of reach of other programs:** the sign-in task ran Qasd as administrator from a folder in your account, where any program could replace its file and so get administrator rights at the next sign-in. The task now runs a copy of its own in `Program Files\Qasd`, which only administrators can change. The rest stays where it was, and an update asks for administrator rights once, as before. `qasd uninstall` removes that copy too.

**Update:** unzip and run `install.cmd`, and accept the administrator question: until you do, the old sign-in task stays as it was.

Developer / المطوّر: **Ali Alhumedi**

### بالعربية

**البحث بكلام عادي:** صار «صور أمس» و«pdf الشهر الماضي» و«أكبر من 500 ميجا» يُفهم كما يُقرأ: النوع والوقت (يوم آخر تعديل للملف) والحجم. واختم بـ«الأحدث» أو «الأكبر» لترتيب النتائج. والكلمة وحدها، أو ما بين علامتي تنصيص، تبقى اسم ملف، والملف الذي يحمل اسمه الكلمات كلها بترتيبها يظهر أولاً.

**تنبيه امتلاء القرص:** إذا بقي في قرص داخلي أقل من 10 جيجابايت (أو أقل من عُشر القرص الصغير) يظهر إشعار واحد صامت، والنقر عليه يفتح عرض المساحة على ذلك القرص. ولا يتكرر حتى يعود في القرص 15 جيجابايت فارغة (مرة ونصف حدّه) ثم تقلّ من جديد. ولإيقافه انقر أيقونة «قصد» قرب الساعة بالزر الأيمن وأزل علامة «التنبيه عند امتلاء القرص». ولا تنبيه لذواكر USB وبطاقات الذاكرة ولا للأقراص المستثناة من الفهرس.

**اختيار عدة نتائج:** النقر مع Ctrl يضيف نتيجة أو يزيلها، والنقر مع Shift يختار كل ما بينهما، وكذلك Shift مع ↑ و↓ وPgUp وPgDn من لوحة المفاتيح. ثم اسحبها معاً، أو انسخ مساراتها (Ctrl+C، كل مسار في سطر)، أو انقلها إلى سلة المحذوفات (Delete أو قائمة الزر الأيمن) بعد سؤال واحد يذكر عددها وحجمها وما لن يُنقل. ولا يُحذف شيء من المجموعة نهائياً: ما لا يمكن نقله إلى السلة يبقى في مكانه، ويخبرك «قصد» به وبالسبب. والنقر العادي أو السهم يعيدك إلى نتيجة واحدة.

**حذف نتيجة واحدة صار آمناً كحذف المجموعة:** تُنقل إلى سلة المحذوفات، أو تبقى في مكانها ويخبرك «قصد» بالسبب. وكان الملف على قرص بلا سلة (كذاكرة USB) أو الأكبر من سعتها قد يُحذف نهائياً بلا تنبيه، وكان ملف في مجلد OneDrive قد يُعامل كأنه رابط فيُحذف دون المرور بالسلة. أما مسح الكاش المعروف فيبقى نهائياً كما كان، والسؤال قبله يقول ذلك.

**نسخة المسؤول صارت بعيدة عن البرامج الأخرى:** كانت مهمة الدخول تشغّل «قصد» بصلاحية المسؤول من مجلد داخل حسابك، فيستطيع أي برنامج أن يستبدل ملفه ويأخذ صلاحية المسؤول عند الدخول التالي. صارت المهمة تشغّل نسخة خاصة بها في `Program Files\Qasd` لا يغيّرها إلا المسؤول. ويبقى كل ما عداها في مكانه، ويطلب التحديث صلاحية المسؤول مرة واحدة كما كان. ويزيل `qasd uninstall` هذه النسخة أيضاً.

**التحديث:** فكّ الضغط وشغّل `install.cmd` ووافق على طلب صلاحية المسؤول، فإلى أن توافق تبقى مهمة الدخول القديمة كما هي.

المطوّر / الناشر: **Ali Alhumedi**

---

## v0.13.1 — 2026-12-24

### English

**Administrator rights on battery:** On a laptop running on battery, Windows did not start Qasd's sign-in task, so Qasd ran without administrator rights and left out the folders only administrators can read. It now starts the same way on battery and on mains power, at normal priority.

**Update:** unzip and run `install.cmd` (it corrects the sign-in task).

Developer / المطوّر: **Ali Alhumedi**

### بالعربية

**صلاحية المسؤول على البطارية:** كان ويندوز لا يشغّل مهمة «قصد» عند الدخول والحاسوب المحمول على البطارية، فيعمل «قصد» بلا صلاحية المسؤول ولا يفهرس المجلدات التي لا يقرؤها إلا المسؤول. صار يعمل بالطريقة نفسها على البطارية والكهرباء، وبأولوية عادية.

**التحديث:** فكّ الضغط وشغّل `install.cmd` (وهو يصحّح المهمة).

المطوّر / الناشر: **Ali Alhumedi**

---

## v0.13.0 — 2026-12-23

### English

**Disk usage map:** `Ctrl+U` now shows a map beside the list: each item is a rectangle as large as its share, and what is safe to delete is green. Click to select, double-click a folder to zoom into it, `Ctrl+M` to hide the map.

**Smoother motion:** Animations follow the screen's own refresh, and nothing runs when nothing moves. A deleted row fades and the rows below close the gap, a check mark confirms a copy, a thin line shows when a search takes longer than about 0.2 s, and rows and buttons light up softly under the mouse.

**Scrolling:** Touchpads scroll by their small steps, touch screens by a finger, and the scroll mark can be dragged. `Home` and `End` go to the first and last result when the search box is empty.

**Settings window:** It fits any screen and zoom, scrolls when it has to, keeps Save and Cancel in view, and works from the keyboard (`Tab`, `Shift+Tab`, `Space`, `Enter`).

**Fixes:**

- `Enter`, `Ctrl+1..9`, copy, delete and the menus no longer act on the results of an earlier search when you type fast.
- Holding `Enter` opens a file once, and holding `Esc` in disk usage no longer closes the window too.
- The window keeps its width and its exact place when the preview opens and closes.
- The search text no longer flickers during animations.
- The window no longer stays on top after a menu or question closes because you clicked another program.
- Removing a program no longer brings the window up or erases what you typed. The folders it left are offered once it is really gone.
- Disk usage says why a folder can't be shown, and tries again by itself while the first index is being built.
- `Esc` out of disk usage brings back what you had typed.
- A slow `dupe:` search no longer holds up the searches typed after it.
- Questions show long paths whole, and a program's publisher on a line of its own.
- Drive names read correctly in the settings, long Arabic names end with their dots on the correct side, and the keys shown in disk usage are the ones that do something there.

**Update:** unzip and run `install.cmd`.

Developer / المطوّر: **Ali Alhumedi**

### بالعربية

**خريطة حجم المجلدات:** صار `Ctrl+U` يعرض خريطة بجانب القائمة: مستطيل لكل عنصر بقدر حجمه، والآمن للحذف بالأخضر. انقر لتحدد، وانقر المجلد مرتين لتدخله، و`Ctrl+M` يخفي الخريطة.

**حركة أنعم:** الحركة تتبع تحديث الشاشة نفسها، ولا يعمل شيء حين لا يتحرك شيء. الصف المحذوف يتلاشى وتصعد الصفوف التي تحته، وعلامة صح تؤكد النسخ، وخط رفيع يظهر إذا تجاوز البحث نحو 0.2 ثانية، والصفوف والأزرار تضيء بلطف تحت المؤشر.

**التمرير:** لوحة اللمس تمرّر بخطواتها الصغيرة، وشاشة اللمس بالإصبع، وعلامة التمرير تُسحب. و`Home` و`End` لأول نتيجة وآخرها حين يكون مربع البحث فارغاً.

**نافذة الإعدادات:** تتسع لها أي شاشة وأي تكبير، وتُمرَّر عند الحاجة، ويبقى «حفظ» و«إلغاء» ظاهرين، وتعمل بلوحة المفاتيح (`Tab` و`Shift+Tab` و`Space` و`Enter`).

**إصلاحات:**

- لم يعد `Enter` و`Ctrl+1..9` والنسخ والحذف والقوائم تعمل على نتائج بحث سابق عند الكتابة السريعة.
- إبقاء `Enter` مضغوطاً يفتح الملف مرة واحدة، وإبقاء `Esc` مضغوطاً في «حجم المجلدات» لا يغلق النافذة أيضاً.
- النافذة تحافظ على عرضها وموضعها بالضبط عند إظهار المعاينة وإخفائها.
- لم يعد نص البحث يومض أثناء الحركة.
- لم تعد النافذة تبقى فوق البرامج بعد إغلاق قائمة أو سؤال بالنقر على برنامج آخر.
- إزالة برنامج لم تعد تُظهر النافذة ولا تمسح ما كتبته، والمجلدات التي تركها تُعرض عليك بعد اكتمال إزالته فعلاً.
- «حجم المجلدات» يقول لماذا تعذّر عرض مجلد، ويعيد المحاولة وحده أثناء بناء الفهرس الأول.
- الخروج من «حجم المجلدات» بـ `Esc` يعيد ما كنت كتبته.
- بحث `dupe:` البطيء لم يعد يؤخر ما تكتبه بعده.
- الأسئلة تعرض المسارات الطويلة كاملة، وناشر البرنامج في سطر وحده.
- أسماء الأقراص تُقرأ صحيحة في الإعدادات، ونقاط الأسماء العربية الطويلة في جهتها الصحيحة، والمفاتيح المعروضة في «حجم المجلدات» هي التي تعمل فيه فقط، والأعداد مثل «2000 عنصر» بصيغتها الصحيحة.

المطوّر / الناشر: **Ali Alhumedi**

---

## v0.12.0 — 2026-12-21

### English

**Smooth motion:** The selection glides between rows instead of jumping, and the list scrolls smoothly past its eighth row, with the arrow keys held down too. The window grows and shrinks with its results, the preview pane slides in from its side (text previews now fade in like images), and in disk usage (`Ctrl+U`) a folder's list comes in from the left when you go deeper and from the right when you go up. `Esc` fades the window out instead of cutting it off.

**Motion always on:** Motion no longer turns off with Windows' "Animation effects" setting. Every animation is short (about 0.1–0.2 s), and new results still appear at once while you type.

**Update:** unzip and run `install.cmd`.

Developer / المطوّر: **Ali Alhumedi**

### بالعربية

**حركة ناعمة:** التحديد ينزلق بين الصفوف بدل القفز، والقائمة تنساب عند التمرير بعد الصف الثامن، حتى مع إبقاء السهم مضغوطاً. والنافذة تكبر وتصغر مع عدد النتائج، ولوحة المعاينة تنزلق من جانبها (ومعاينات النصوص صارت تتلاشى عند ظهورها كالصور)، وفي «حجم المجلدات» (`Ctrl+U`) تدخل قائمة المجلد من اليسار حين تتعمق ومن اليمين حين تصعد. و`Esc` يُخفي النافذة بتلاشٍ سريع بدل الاختفاء المفاجئ.

**الحركة تعمل دائماً:** لم تعد الحركة تتوقف بإعداد «تأثيرات الحركة» في ويندوز. كل حركة قصيرة (نحو 0.1 إلى 0.2 ثانية)، والنتائج الجديدة تظهر فوراً أثناء الكتابة.

المطوّر / الناشر: **Ali Alhumedi**

---

## v0.11.0 — 2026-12-21

### English

**Accurate size on disk:** Cloud-only files (such as OneDrive placeholders) and duplicate NTFS hard links (such as `C:\Windows\WinSxS` / `System32`) are counted as `0 B` in disk usage (`Ctrl+U`) and folder sizes, while preserving their logical size for search results and `size:` filters. Index format bumped to `FSIDX015` (rebuilds automatically once).

**Explorer-aware disk usage:** When Qasd is opened while Windows File Explorer is the active window, pressing `Ctrl+U` immediately opens disk usage on the active Explorer tab's folder (queried via `IShellWindows` with a 50 ms timeout so network shares never stall the UI), while keeping general search whole-disk.

**Upgraded disk usage navigation:** Added interactive clickable breadcrumbs above the list, history navigation (`Alt+Left` / `Alt+Right`), parent navigation (`Alt+Up` alongside `Backspace`), live refresh (`F5`), and instant bar/total updates after deleting an item.

**Update:** unzip and run `install.cmd`.

Developer / المطوّر: **Ali Alhumedi**

### بالعربية

**دقة الحجم الفعلي على القرص:** الملفات السحابية الخالصة (مثل ملفات `OneDrive` غير المنزّلة) والروابط الصلبة المكررة في `NTFS` (مثل `C:\Windows\WinSxS` و`System32`) تُحسب بصفر بايت في تحليل المساحة (`Ctrl+U`) وأحجام المجلدات، مع إبقاء حجمها المنطقي محفوظًا لنتائج البحث وفلتر `size:`. رُقِّي تنسيق الفهرس إلى `FSIDX015` (يعيد البناء تلقائيًا مرة واحدة).

**فتح تحليل المساحة على مجلد المستكشف النشط:** عند استدعاء «قَصْد» ونافذة مستكشف ويندوز هي الأمامية، يفتح `Ctrl+U` تحليل المساحة مباشرة على مجلد التبويب النشط (عبر `IShellWindows` بمهلة 50 مللي ثانية كي لا تتجمد الواجهة على مجلدات الشبكة)، مع إبقاء البحث العام على الجهاز كله.

**ترقية التنقل في شاشة المساحة:** أُضيف شريط مسار تفاعلي قابل للنقر أعلى القائمة، وتاريخ رجوع وتقدم (`Alt+Left` / `Alt+Right`)، وصعود للمجلد الأب (`Alt+Up` إلى جانب `Backspace`)، وتحديث فوري (`F5`)، وتحديث مباشر لأشرطة النسب والإجمالي بعد حذف عنصر.

المطوّر / الناشر: **Ali Alhumedi**

---

## v0.10.0 — 2026-12-06

### بالعربية

**آلة حسابية داخل البحث:** اكتب العملية في نافذة Alt+Q (مثل `15% * 80` أو `200 + 10%` أو `٢٠٠ + ١٠٪`) فيظهر الناتج أعلى النتائج، وEnter أو Ctrl+1 ينسخه. تدعم `+ - * / % ^` والأقواس والإشارات والكسور والأرقام العربية، وتترك التواريخ مثل `2026-11-16` وأرقام الهاتف بلا حساب إلا بعد `=` أو بمسافات حول الشرطة.

**إعدادات Windows:** ابحث عن 55 صفحة من إعدادات ويندوز بالعربية أو الإنجليزية أو بلغة الكيبورد الخطأ، مثل «الشاشة» أو display. تظهر نتيجتان على الأكثر، بعد التطبيقات والملفات التي تفتحها كثيراً، وEnter يفتح الصفحة.

**تشغيل سريع وكمسؤول:** Ctrl+1 إلى Ctrl+9 يشغّل النتيجة الأولى إلى التاسعة (وينسخ نتيجة الحاسبة). وCtrl+Shift+Enter، أو «تشغيل كمسؤول» في القائمة، يشغّل التطبيق أو الملف التنفيذي بصلاحيات المدير.

**سحب النافذة وتعدد الشاشات:** اسحب نافذة Alt+Q من أي مساحة فارغة لتغيير موقعها، ويُحفظ الموقع تلقائياً بين الجلسات مع خيار «إعادة للمنتصف» في قائمة الزر الأيمن أو أيقونة شريط المهام، وتُقيَّد النافذة داخل حدود الشاشة بسلاسة عند اختلاف الـ DPI بين الشاشات.

## English

**Inline calculator:** type an expression in Alt+Q (`15% * 80`, `200 + 10%`, `٢٠٠ + ١٠٪`) and the result shows as the first row; Enter or Ctrl+1 copies it. It handles `+ - * / % ^`, brackets, signs, decimals and Arabic-Indic digits, and leaves dates like `2026-11-16` and phone numbers alone unless prefixed with `=` or spaced around the hyphen.

**Windows Settings:** 55 Settings pages searchable in Arabic, English, or the wrong keyboard layout («الشاشة», display). At most two show, ranked below apps and the files you open often; Enter opens the page.

**Quick launch and run as administrator:** Ctrl+1..Ctrl+9 opens the 1st..9th result (copying the calculator's result). Ctrl+Shift+Enter, or "Run as administrator" in the context menu, starts the selected app or executable elevated.

**Draggable window & multi-monitor clamping:** drag the Alt+Q window from any empty area to reposition it; its position is remembered across sessions with a "Reset to center" option in the right-click and tray menus, clamped within the monitor's work area, with smooth DPI handoff across monitors.

**Update:** unzip and run `install.cmd`.

Developer / المطوّر: **Ali Alhumedi**

---

## v0.9.0 — 2026-11-16

### بالعربية

**شكل جديد للنافذة (Alt+Q)، والوظائف كما هي:**

1. **أيقونة جديدة:** حرف Q عريض يقطع ذيلُه الحلقة، فهو أول حرف من اسم Qasd وعدسة بحث في الوقت نفسه. وفي شريط المهام رمز أبيض أو أسود يتبع لون الشريط.
2. **حواف ناعمة** لكل العناصر المستديرة، بعد أن كانت مسنّنة، وزاوية واحدة موحّدة في كل مكان.
3. **ألوان من الأيقونة:** أزرق واحد للتمييز، ورماديات مائلة إلى الزرقة، وإطار رفيع حول النافذة.
4. **الجزء المطابق من اسم الملف يظهر بالأزرق**، فتُقرأ النتائج أسرع.
5. **خطوط أوضح:** Segoe UI Variable لأسماء الملفات، ونص عربي أكبر قليلًا في الأزرار والتذييل.
6. **سجل البحث** صار سطرًا واحدًا لكل عملية بحث سابقة، فيتسع لعدد أكبر.
7. **أيقونات لأزرار البحث الجاهز**، ومفاتيح الاختصار في التذييل داخل إطارات صغيرة.
8. **مؤشر تمرير** رفيع عند وجود نتائج أكثر مما يظهر، وشاشة واضحة عند عدم وجود نتائج.
9. **رسائل التأكيد** (الحذف وإزالة البرامج) بشكل قصد نفسه وبالوضع الداكن، بدل رسائل ويندوز القديمة. وقوائم الزر الأيمن داكنة في الوضع الداكن.
10. **حركة قليلة ومقصودة:** النافذة تظهر بتلاشٍ قصير، وأشرطة حجم القرص تمتلئ، والمعاينة تظهر بتلاشٍ. تتوقف كلها إذا أُطفئت «تأثيرات الحركة» في ويندوز.
11. **زر إغلاق المعاينة** انتقل إلى جانب اسم الملف، فلم يعد يغطي النص.

## English

**A new look for the window (Alt+Q); nothing else changed:** a new icon (a bold Q whose tail cuts the ring) and a one-colour tray icon that follows the taskbar; smooth rounded corners with one radius; colours taken from the icon and a thin window border; the matched part of each name in blue; Segoe UI Variable for names and larger Arabic labels; one-line recent searches; icons on the ready-made searches and key caps in the footer; a scroll mark and a "no results" state; confirmations in Qasd's own look, and dark menus in dark mode; a short fade-in, growing disk usage bars and fading previews (off with Windows' animation setting).

**Update:** unzip and run `install.cmd`.

Developer / المطوّر: **Ali Alhumedi**

---

## v0.8.0 — 2026-11-16

### بالعربية

**البحث:**

1. **الأسماء العربية بكل كتاباتها:** «اسامة» تجد «أسامة»، و«مدرسه» تجد «مدرسة». تتطابق أ/إ/آ/ا وة/ه وى/ي، ويُتجاهل التشكيل والتطويل.
2. **الكتابة بلغة الكيبورد الخطأ:** «ثقشيئث» تجد readme، والعكس كذلك.
3. **الملفات المكررة:** `dupe:` يعرض الملفات التي لها نسخة مطابقة (1 ميغابايت فأكثر)، ويتركّب مع الفلاتر الأخرى، مثل `dupe: in:~\Pictures`.
4. **أُزيل البحث داخل محتوى الملفات** ليبقى قصد خفيفاً: يبحث في الأسماء والصيغ فقط.
5. **البحث عن التطبيقات المثبتة:** اكتب «الحاسبة» فيظهر تطبيق الحاسبة أعلى النتائج، والنقر يفتحه. ويجدها كذلك باسمها الإنجليزي: `notepad` تجد «المفكرة»، و`calculator` تجد «الحاسبة».
6. **التطبيقات من الطرفية وMCP:** `qasd apps <كلمات>`، وأداة `find_apps` لوكلاء البرمجة.

**النافذة (Alt+Q):**

7. **بحث جاهز بنقرة:** تحت مربع البحث الفارغ أزرار «صور هذا الأسبوع» و«مستندات هذا الأسبوع» و«ملفات كبيرة» و«ملفات مكررة» و«البرامج المثبتة». كل زر يكتب استعلامه في المربع.
8. **علامة «آمن للحذف»** على مجلدات الكاش المعروفة (مثل `%TEMP%` وكاش Chrome وEdge وBrave وFirefox)، في النتائج وفي شاشة حجم القرص. يُعرف الكاش من مكانه المعروف، لا من اسمه.
9. **الحذف من داخل قصد:** زر Delete أو «حذف…» في القائمة. تظهر رسالة تأكيد بالاسم والمسار والحجم والوجهة. ملفاتك تذهب إلى سلة المحذوفات، ومحتوى الكاش يُحذف نهائياً (ويبقى مجلد الكاش نفسه). لا يمكن حذف جذر القرص ولا Windows ولا Program Files ولا ProgramData ولا Users ولا مجلد المستخدم ولا AppData نفسه. الروابط ونقاط الربط يُحذف الرابط وحده، والملفات المستخدمة الآن تُتخطّى ويُبلَّغ عنها.
10. **البرامج المثبتة وإزالتها:** `app:` (أو زر «البرامج المثبتة») يعرض البرامج من قائمة ويندوز. Delete يشغّل مزيل البرنامج الرسمي، وبعد انتهائه يعرض قصد البقايا المحتملة في AppData وProgramData ومجلد التثبيت لتختار منها ما تحذفه إلى السلة، ولا يُحذف شيء تلقائياً. تطبيقات المتجر لا تظهر في هذه القائمة.

**الفهرسة:**

11. **فهرسة كل المجلدات بصلاحية المدير:** `qasd install --login` يطلب موافقة UAC مرة واحدة، ثم تعمل الخدمة عند تسجيل الدخول بصلاحية المدير وتقرأ الفهرس من MFT مباشرة.
12. **مقارنة مع Everything** في صفحة المشروع، برسم بياني من قياس فعلي.

### English

**Search:**

1. **Arabic names in all their spellings:** أ/إ/آ/ا, ة/ه and ى/ي match each other; diacritics and tatweel are ignored.
2. **The wrong keyboard layout:** typing «ثقشيئث» finds readme, and the other way round.
3. **Duplicates:** `dupe:` lists files with an identical copy (1 MB and up), and combines with other filters.
4. **Content search removed**, to keep Qasd light: it searches names and formats only.
5. **Installed apps** show on top of the results, by the name Windows shows and by their English name too (`notepad` finds المفكرة).
6. **Apps from the CLI and MCP:** `qasd apps <words> [--json]`, and the `find_apps` MCP tool.

**The window (Alt+Q):**

7. **Ready-made searches:** buttons under the empty search box fill in a query (images this week, documents this week, large files, duplicates, installed programs).
8. **"Safe to delete"** on known cache folders (`%TEMP%`, Chrome/Edge/Brave/Firefox caches...), in the results and the disk usage view. A cache is known by where it is, not by its name.
9. **Delete from Qasd:** the Delete key or the menu, after a confirmation with the name, path, size and destination. Files go to the Recycle Bin; cache contents go for good (the cache folder itself stays). Drive roots, Windows, Program Files, ProgramData, Users, the user folder and AppData itself are refused. Links are removed as links, never followed; files in use are skipped and listed.
10. **Installed programs:** `app:` lists them from Windows' Uninstall keys. Delete runs the program's own uninstaller; afterwards the window offers what it may have left (AppData, ProgramData, the install folder) to pick and send to the Recycle Bin. Nothing is deleted on its own. Store apps are not listed.

**Indexing:**

11. **Every folder indexed, as administrator:** `qasd install --login` asks UAC once; the daemon then runs elevated at sign-in and reads the MFT.
12. **A benchmark against Everything** on the project page, with a chart of real measurements.

---

## v0.7.1 — 2026-10-15

### بالعربية

**المشاكل التي حللناها:**

1. **نافذة سوداء تظهر عند تشغيل الكمبيوتر**
   كانت مهمة تسجيل الدخول تشغّل خدمة الفهرسة `qasd.exe` مباشرة. ولأنه برنامج طرفية، كان ويندوز يفتح له نافذة سوداء تعرض سجلّ الفهرسة وتبقى مفتوحة. صارت المهمة تشغّل `qasdw.exe --daemon`، وهو برنامج لا يفتح نافذة طرفية: يشغّل الخدمة مخفية بصلاحيات المدير نفسها ثم يُغلق. تتم الأرشفة الآن في الخلفية دون أي نافذة، ويُكتب سجلّها في `%LOCALAPPDATA%\Qasd\daemon.log`.

2. **توقّف الخدمة تلقائياً بعد 3 أيام**
   المهمة المجدولة في ويندوز تُوقف ما تشغّله بعد 72 ساعة افتراضياً، فكانت الخدمة ستتوقف لو بقي الكمبيوتر يعمل 3 أيام متواصلة. الآن تنتهي المهمة نفسها فوراً بعد تشغيل الخدمة، فلا ينطبق عليها هذا الحد.

**التحديث:** ثبّت الإصدار الجديد بـ `install.cmd` كالعادة، فتُحدَّث مهمة تسجيل الدخول تلقائياً.

**أخرى:** صورة تعريفية ورسم بياني لسرعة الفهرسة في صفحة المشروع.

### English

**Fixed:**

1. **A black console window opened at sign-in.**
   The sign-in task ran the daemon, `qasd.exe serve`, directly; it's a console program, so Windows gave it a console window that showed the indexing log and stayed open. The task now runs `qasdw.exe --daemon`, a window-subsystem program that starts the daemon hidden, with the same administrator rights, and exits. Indexing runs in the background with no window; its log goes to `%LOCALAPPDATA%\Qasd\daemon.log`.

2. **The daemon would have been stopped after 3 days.**
   Task Scheduler ends what a task runs after 72 hours by default. The task now ends right after starting the daemon, so that limit no longer applies to it.

**Updating:** install the new version with `install.cmd` as usual; the sign-in task is updated automatically.

**Also:** a banner and an indexing-speed chart on the project page.

---

## v0.7.0 — 2026-10-15

### بالعربية

**الإضافات الجديدة:**

1. **قائمة الزر الأيمن الكاملة في نافذة البحث**
   النقر بالزر الأيمن على أي نتيجة (أو زر القائمة في لوحة المفاتيح، أو Shift+F10) يعرض قائمة الملف الحقيقية نفسها التي تظهر في مستكشف ويندوز: فتح باستخدام، إرسال إلى، قص، نسخ، إنشاء اختصار، حذف، خصائص، وإضافات البرامج المثبتة عندك (مثل NanaZip و7-Zip). وفي أعلاها ثلاثة عناصر خاصة بقصد: "فتح موقع الملف"، و"نسخ المسار"، و"ما الذي يشغل المساحة؟" للمجلدات. وShift مع الزر الأيمن يعرض القائمة الموسّعة كما في المستكشف.

2. **دعم الأقراص الخارجية (USB وبطاقات الذاكرة)**
   صارت الأقراص الخارجية تُفهرس تلقائياً لحظة توصيلها، خلال نحو ربع ثانية، وتختفي من النتائج لحظة فصلها. ويتابع قصد التغييرات عليها مثل الأقراص الداخلية. وعندما تطلب "إخراج الجهاز بأمان" يترك قصد القرص فوراً، فلا تظهر رسالة "الجهاز قيد الاستخدام". وإذا كنت تشغّله بصلاحيات المدير يُقرأ القرص الخارجي من جدول ملفاته (MFT) أيضاً.

3. **السحب والإفلات**
   اسحب أي نتيجة وأفلتها في أي برنامج: رسالة بريد، أو محرر، أو محادثة، أو مجلد. الملف يُسحب كما يُسحب من المستكشف تماماً، نسخاً أو نقلاً أو اختصاراً.

4. **لوحة معاينة الملف**
   لوحة على يمين النتائج تعرض الصورة المصغّرة الحقيقية للملف المحدد (صور، فيديو، PDF، مجلدات)، أو أول أسطر الملفات النصية والبرمجية بخط ثابت العرض، أو أيقونته، ومعها الاسم والنوع والحجم والتاريخ. تُحضَّر المعاينة في خيط مستقل، فلا تبطئ الكتابة. ولا يُنزَّل أي ملف موجود في سحابة OneDrive فقط من أجل معاينته.

5. **زرّا إظهار المعاينة وإخفائها**
   زر ✕ في زاوية لوحة المعاينة لإغلاقها، وزر داخل مربع البحث لإعادتها، يُضاء بالأزرق ما دامت ظاهرة. ويعمل Ctrl+P أيضاً، ويتذكر البرنامج اختيارك.

6. **سجل عمليات البحث السابقة**
   عندما يكون مربع البحث فارغاً تظهر آخر عمليات بحثك (حتى 30) بأيقونة ساعة. Enter يعيد البحث، وDelete يحذفه من السجل. ويُحفظ البحث فقط عندما تستفيد من نتائجه، أي حين تفتح أو تنسخ أو تسحب نتيجة، لا عند كل حرف تكتبه.

7. **حجم كل ملف وتاريخه، وحجم المجلدات كاملة**
   تعرض كل نتيجة حجمها وتاريخ آخر تعديل. وحجم المجلد يشمل كل ما بداخله على أي عمق، ويُحسب من الفهرس مباشرة دون قراءة القرص، ويطابق حساب PowerShell.

8. **ما الذي يشغل مساحة القرص؟** (بديل Filelight)
   افتحه بـ Ctrl+U، أو بزر الدائرة في مربع البحث، أو بالزر الأيمن على مجلد. يعرض محتويات المجلد من الأكبر إلى الأصغر، مع الحجم والنسبة وشريط يوضح نصيب كل عنصر. Enter يدخل المجلد، وBackspace يصعد مستوى، وEsc يعود إلى البحث. ويُحسب قرص C: كاملاً (مليونا ملف) في نحو 8 أجزاء من الألف من الثانية، من الفهرس دون قراءة القرص، فلا تتأثر سرعة البحث.

9. **اسم المطوّر وحقوقه**
   صار اسم المطوّر **Ali Alhumedi** في خصائص الملف (الشركة وحقوق النشر والمنتج والإصدار). وصار قصد يظهر في "التطبيقات المثبتة" في ويندوز وبرامج إزالة التثبيت، والناشر فيها Ali Alhumedi، ومعه الإصدار والأيقونة والحجم وتاريخ التثبيت.

10. **إزالة تثبيت كاملة من إعدادات ويندوز**
    زر "إلغاء التثبيت" في التطبيقات المثبتة يزيل كل شيء: البرنامج، ومهمة التشغيل عند الدخول، والتشغيل مع ويندوز، وإدخال PATH، والفهرس والإعدادات. ويطلب صلاحيات المدير مرة واحدة إن احتاجها.

11. **خيارات جديدة للنافذة**
    `qasdw --usage [مجلد]` يفتح النافذة مباشرة على عرض المساحة، ويفيد في عمل اختصار على سطح المكتب.

**المشاكل التي حللناها:**

1. **المعاينة كانت تعرض أيقونة نوع الملف بدل الصورة نفسها**
   إذا طُلبت صورة مصغّرة أكبر من الصورة الأصلية، يرد ويندوز بأيقونة النوع. صار قصد يطلب الصورة المصغّرة الحقيقية أولاً، ولا يرجع إلى الأيقونة إلا إن لم توجد صورة.
2. **أمر `qasd stdio` كان يعلق ولا ينتهي**
   الأنابيب المسماة في ويندوز لا تستطيع إغلاق اتجاه واحد فقط، فكانت الخدمة تنتظر طلبات إلى الأبد. صار السطر الفارغ إشارة نهاية الطلبات، فتغلق الخدمة الاتصال بعد الرد.
3. **ترتيب كلمات شريط الحالة كان مقلوباً**
   امتزاج العربية بالإنجليزية في سطر واحد جعل "ms 0.9" و"GB" تظهر في غير مكانها. صارت الأجزاء اللاتينية معزولة باتجاهها الصحيح. واستُعملت علامات الاتجاه القديمة (LRE/PDF)، لأن علامات العزل الأحدث تظهر في ويندوز مربعاتٍ فارغة.
4. **نافذة البحث كانت تنهار عند رسم نص فارغ**
   دالة الرسم في ويندوز تقرأ مؤشر النص حتى لو كان فارغاً. صار النص الفارغ لا يُمرَّر إليها أصلاً.
5. **مسارات الأقراص الافتراضية (subst)**
   كان تغيير على قرص افتراضي يُسجَّل على القرص الحقيقي الذي يشير إليه. صار يُسجَّل على حرف القرص الذي حدث عليه التغيير.
6. **أمر الإزالة ومهمة المدير**
   إزالة التثبيت من حساب عادي لم تكن تستطيع إيقاف الخدمة التي تعمل بصلاحيات المدير. صارت تطلب الصلاحية بنافذة UAC واحدة ثم تكمل.

### English

**New:**

1. **The full right-click menu in the search window.** Right-click a result (or the menu key, or Shift+F10) for the file's real Explorer menu: open with, send to, cut, copy, create shortcut, delete, properties and your shell extensions (NanaZip, 7-Zip...). On top: open file location, copy path, and "what takes the space?" for folders. Shift+right-click shows the extended menu.
2. **USB drives and memory cards.** A drive plugged in is indexed and watched within about a quarter of a second; one unplugged leaves the results. Qasd lets go of a drive the moment Windows is asked to eject it, so "Safely Remove" never finds it in use. As administrator, an NTFS drive plugged in is read from its MFT too.
3. **Drag and drop.** Drag any result into another program (a mail, an editor, a chat, a folder): the file itself, copied, moved or linked, exactly as Explorer drags it.
4. **Preview pane.** The selected file's real thumbnail (images, videos, PDFs, folders), a text or code file's first lines in a monospaced font, or its icon; with its name, type, size and date. Made on its own thread, so typing never waits; cloud-only OneDrive files are never downloaded to preview them.
5. **Close and show buttons for the preview.** An ✕ in the pane's corner, and a preview button in the search box (lit while it shows). Ctrl+P too; the choice is remembered.
6. **Search history.** With an empty box, your last 30 searches: Enter runs one again, Delete forgets it. A search is kept when you act on a result (open, copy, drag), not on every keystroke.
7. **Size and date on every result, and whole folder sizes.** A folder's size is everything in it, at any depth, summed from the index with no disk access, and matches PowerShell's count.
8. **What takes the space** (a Filelight replacement). Ctrl+U, the pie button, or right-click a folder: its contents largest first with size, share and a bar; Enter goes in, Backspace up, Esc back to searching. All of C: (2 million entries) in about 8 ms from the index, so searching is not slowed at all.
9. **Developer and rights.** The EXEs' properties name **Ali Alhumedi** (company, copyright, product, version), and Qasd is listed in Windows' Installed apps (and uninstaller tools) with **Ali Alhumedi** as publisher, its version, icon, size and install date.
10. **Full uninstall from Windows Settings.** Uninstall in Installed apps removes everything: the program, the sign-in task, the start with Windows, the PATH entry, the index and settings, asking for administrator rights once if needed.
11. **`qasdw --usage [folder]`** opens the window straight on the disk usage view (handy for a desktop shortcut).

**Fixed:**

1. **The preview showed the file type's icon instead of the picture.** Asked for a thumbnail bigger than the image, the shell answers with the type icon; Qasd now asks for the thumbnail itself first and falls back to the icon only when there is none.
2. **`qasd stdio` never exited.** A named pipe can't close one direction, so the daemon waited for more requests forever; an empty line now ends the session and the daemon closes after answering.
3. **Mixed Arabic/English status lines came out of order** ("ms 0.9", "GB" in the wrong place). Latin runs are now kept left-to-right, with LRE/PDF marks (GDI draws the newer LRI/PDI isolates as boxes).
4. **The search window could crash drawing an empty string** (DrawTextW reads the pointer even for an empty string); empty strings are no longer passed to it.
5. **subst drives:** a change seen through a subst drive was recorded on the real drive it points to; it now stays on the drive letter it came from.
6. **Uninstall from a normal account couldn't stop the elevated daemon;** it now asks for administrator rights (one UAC prompt) and finishes.

---

## v0.3.1 — 2026-10-14

**بالعربية:** إصلاح استهلاك الذاكرة: بعد بناء الفهرس عبر MFT كانت الخدمة تحتفظ بنحو 650 ميغا بلا حاجة، لأن مدير الذاكرة لا يعيد الذاكرة إلا من الخيط الذي يطلب ذلك، بينما كانت خيوط التحليل المتوازية نائمة. صار التنظيف يجري على كل الخيوط، فتنزل الذاكرة من 983 ميغا إلى 10 ميغا.

**English:** After an MFT build the daemon kept ~650 MB committed: mimalloc returns pages only from the thread that collects, and the parser pool's threads were asleep. Every pool thread now collects too: 983 MB → 10 MB.

## v0.3.0 — 2026-10-14

**بالعربية:**
- **قراءة جدول ملفات NTFS (MFT) مباشرة** عند التشغيل بصلاحيات المدير: بناء الفهرس الكامل لمليوني ملف في 5.3 ثانية بدل 34 ثانية عند التشغيل الأول.
- **سجل تغييرات NTFS (USN Journal)** بدون صلاحيات مدير: بعد إعادة التشغيل يلحق قصد بالتغييرات في 0.08 ثانية بدل 3.4 ثوانٍ، ويستعيد ما يفوته إذا جاءت تغييرات كثيرة دفعة واحدة.
- **مشاكل حُلّت:** جدول MFT المجزأ (أماكنه المسجلة في سجلات إضافية عبر ATTRIBUTE_LIST)، والقراءة بلا ذاكرة مؤقتة وبعناوين محاذاة، ومنع ظهور نسخة الخدمة العادية قبل نسخة المدير أثناء التثبيت.

**English:**
- **Index straight from each NTFS drive's MFT** as administrator: a full index of 2 million entries in 5.3 s instead of 34 s on a cold first run.
- **Catch up from the NTFS change journal** (USN), no admin rights needed: after a restart, 0.08 s instead of 3.4 s; overflowed change notifications are replayed from it too.
- **Fixed:** fragmented $MFT (runs continued in extension records via $ATTRIBUTE_LIST); unbuffered, sector-aligned reads; install now starts the elevated daemon before the window.

## v0.2.0 — 2026-10-14

**بالعربية:** نافذة البحث بالاختصار **Alt+Q**: تظهر فوق ما تعمل عليه، والنتائج أثناء الكتابة مع أيقونات الملفات. Enter يفتح، وCtrl+Enter يفتح المجلد، وCtrl+C ينسخ المسار، وEsc يغلق. فيها أيقونة في شريط المهام، وتعمل مع تشغيل ويندوز، وتتبع المظهر الفاتح والداكن ودقة الشاشة. وفيها أيقونة البرنامج الجديدة.

**English:** The **Alt+Q** search window: over whatever you're doing, results as you type with file icons; Enter opens, Ctrl+Enter shows the folder, Ctrl+C copies the path, Esc closes. Tray icon, start with Windows, light/dark theme, per-monitor DPI, and the app's own icon.

## v0.1.0 — 2026-10-13

**بالعربية:** أول إصدار لويندوز. بحث في أسماء الملفات بتسامح مع الأخطاء الإملائية في كل الأقراص، وبحث مفهرس داخل الملفات، وتحديث لحظي، وفلاتر (ext: in: size: mtime: git: ...)، وخادم MCP لأدوات البرمجة. ومن المشاكل التي حُلّت: استُبدلت مقابس يونكس (AF_UNIX) بالأنابيب المسماة لأنها غير موثوقة في ويندوز، ونُقل رقم العملية إلى ملف مستقل لأن الملف المقفل لا يُقرأ في ويندوز، وتُحذف ملفات المقابس القديمة.

**English:** First Windows release: typo-tolerant name search on every drive, indexed search inside files, live updates, filters (ext: in: size: mtime: git: ...), an MCP server for coding agents. Fixed along the way: AF_UNIX sockets replaced by named pipes (unreliable on Windows); the pid moved to its own file (a locked file can't be read on Windows); stale socket files removed.
