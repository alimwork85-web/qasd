//! Everyday Arabic in a query: «صور أمس», «أكبر من 500 ميجا», «تقرير الأحدث».
//!
//! These words are also names, so a fixed rule tells which is meant:
//! - one word alone is a name («أمس» finds files called أمس);
//! - a time, a size or an order counts at the end, after the name
//!   («تقرير أمس»; in «صور اليوم الوطني» اليوم is part of the name);
//! - a type («صور») counts when no name is left: with one it is a name too;
//! - anything in quotes is a name («"صور أمس"»).
//!
//! Whatever is understood, the entries with all the words in their names are
//! still found, and come first (`Query::named`).

/// The order asked for, in place of best match first.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Sort {
    Newest,
    Largest,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum When {
    Today,
    Yesterday,
    ThisWeek,
    LastWeek,
    ThisMonth,
    LastMonth,
    ThisYear,
    LastYear,
}

/// What the words mean, as `Query` filters.
#[derive(Clone, PartialEq, Debug)]
pub struct Natural {
    /// The query less the words understood.
    pub rest: String,
    /// What names all the words as typed have: a regex, for the words in
    /// that order in any Arabic spelling...
    pub name: String,
    /// ...and the filters, and words marked as `'names`.
    pub filters: String,
    pub when: Option<When>,
    pub size: Option<(u64, u64)>,
    pub sort: Option<Sort>,
    /// Names in `query::TYPES`.
    pub types: Vec<&'static str>,
    pub exts: Vec<String>,
    /// «ملفات» (false) or «مجلدات» (true).
    pub folders: Option<bool>,
}

enum Item {
    When(When),
    Size(u64, u64),
    Sort(Sort),
    Type(&'static str),
    Ext(String),
    Folders(bool),
}

/// Formats known by name, when nothing else is a name («pdf الشهر الماضي»).
#[rustfmt::skip]
const EXTS: &[&str] = &[
    "pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "txt", "csv", "epub", "jpg", "jpeg", "png", "gif", "webp", "svg", "psd",
    "mp4", "mkv", "avi", "mov", "mp3", "wav", "m4a", "zip", "rar", "7z", "iso", "exe", "msi",
];

/// What `s` asks for in everyday words, None if it is only names and
/// filters.
pub fn read(s: &str) -> Option<Natural> {
    // Every phrase has an Arabic word.
    if s.is_ascii() {
        return None;
    }
    let raw = split_raw(s);
    let words: Vec<(usize, String)> = raw.iter().enumerate().filter(|(_, w)| !is_filter(w)).map(|(i, w)| (i, plain(w))).collect();
    // (A limit describes nothing.)
    if raw.iter().filter(|w| !w.starts_with("limit:")).count() < 2 {
        return None;
    }
    let texts: Vec<&str> = words.iter().map(|w| w.1.as_str()).collect();
    // The longest end that is all phrases; from the first word on, types too.
    let (from, items) = (0..texts.len()).find_map(|k| Some((k, phrases(&texts[k..], k == 0)?)))?;
    let mut n = Natural {
        rest: String::new(),
        name: String::new(),
        filters: String::new(),
        when: None,
        size: None,
        sort: None,
        types: Vec::new(),
        exts: Vec::new(),
        folders: None,
    };
    for item in items {
        // Two times or two orders contradict each other: names, then.
        match item {
            Item::When(w) if n.when.is_none() => n.when = Some(w),
            Item::Sort(o) if n.sort.is_none() => n.sort = Some(o),
            Item::Size(lo, hi) => {
                let (a, b) = n.size.unwrap_or((0, u64::MAX));
                n.size = Some((a.max(lo), b.min(hi)));
            }
            Item::Type(t) => n.types.push(t),
            Item::Ext(e) => n.exts.push(e),
            Item::Folders(d) if n.folders.is_none() => n.folders = Some(d),
            _ => return None,
        }
    }
    // Sizes are of files.
    let sized = n.size.is_some() || n.sort == Some(Sort::Largest);
    if n.size.is_some_and(|(lo, hi)| lo > hi) || (n.folders == Some(true) && (sized || !n.types.is_empty() || !n.exts.is_empty())) {
        return None;
    }
    let used = |i: usize| words[from..].iter().any(|w| w.0 == i);
    let join =
        |keep: &dyn Fn(usize, &str) -> bool| raw.iter().enumerate().filter(|(i, w)| keep(*i, w)).map(|(_, w)| *w).collect::<Vec<_>>().join(" ");
    let marked = |w: &str| is_filter(w) || w.starts_with(['\'', '^']) || w.ends_with('$') || w.contains('/');
    n.rest = join(&|i, _| !used(i));
    n.filters = join(&|_, w| marked(w));
    let name: Vec<String> = raw.iter().filter(|w| !marked(w)).map(|w| spellings(w)).collect();
    n.name = format!("(?i){}", name.join("(?s-u:.)*"));
    Some(n)
}

/// `words` as phrases from end to end, one of them a time, a size or an
/// order. `alone`: no name comes before them.
fn phrases(words: &[&str], alone: bool) -> Option<Vec<Item>> {
    let (mut out, mut i) = (Vec::new(), 0);
    while i < words.len() {
        let (n, item) = phrase(&words[i..], alone)?;
        out.push(item);
        i += n;
    }
    out.iter().any(|x| matches!(x, Item::When(_) | Item::Size(..) | Item::Sort(_))).then_some(out)
}

/// The phrase `w` starts with, and how many words it takes.
fn phrase(w: &[&str], alone: bool) -> Option<(usize, Item)> {
    let two = (w[0], w.get(1).copied().unwrap_or(""));
    if let Some(when) = match two {
        ("هذا", "اليوم") => Some(When::Today),
        ("هذا", "الاسبوع") => Some(When::ThisWeek),
        ("الاسبوع", "الماضي") => Some(When::LastWeek),
        ("هذا", "الشهر") => Some(When::ThisMonth),
        ("الشهر", "الماضي") => Some(When::LastMonth),
        ("هذا", "العام") | ("هذه", "السنه") => Some(When::ThisYear),
        ("العام", "الماضي") | ("السنه", "الماضيه") => Some(When::LastYear),
        _ => None,
    } {
        return Some((2, Item::When(when)));
    }
    // «صور من أمس»
    if two.0 == "من" && !two.1.is_empty() {
        return phrase(&w[1..], false).filter(|x| matches!(x.1, Item::When(_))).map(|(n, x)| (n + 1, x));
    }
    if alone && matches!(two, ("ملفات", "مضغوطه") | ("الملفات", "المضغوطه")) {
        return Some((2, Item::Type("archive")));
    }
    let more = match two {
        ("اكبر" | "اكثر", "من") => Some(true),
        ("اصغر" | "اقل", "من") => Some(false),
        _ => None,
    };
    if let Some(more) = more {
        let (n, bytes) = amount(&w[2..])?;
        return Some((2 + n, if more { Item::Size(bytes, u64::MAX) } else { Item::Size(0, bytes) }));
    }
    let item = match w[0] {
        "اليوم" => Item::When(When::Today),
        "امس" | "البارحه" => Item::When(When::Yesterday),
        "الاحدث" => Item::Sort(Sort::Newest),
        "الاكبر" => Item::Sort(Sort::Largest),
        _ if !alone => return None,
        "احدث" => Item::Sort(Sort::Newest),
        "اكبر" => Item::Sort(Sort::Largest),
        x if EXTS.contains(&x) => Item::Ext(x.to_string()),
        x => match x.strip_prefix("ال").unwrap_or(x) {
            "صور" | "صوره" => Item::Type("image"),
            "فيديو" | "فيديوهات" | "مقاطع" => Item::Type("video"),
            "صوتيات" | "اغاني" => Item::Type("audio"),
            "مستندات" | "مستند" => Item::Type("doc"),
            "ملفات" | "ملف" => Item::Folders(false),
            "مجلدات" | "مجلد" => Item::Folders(true),
            _ => return None,
        },
    };
    Some((1, item))
}

/// "500 ميجا", "500ميجابايت", "1.5 gb" or «جيجا» (one): the words it takes
/// and the bytes, in the units of `size:`.
fn amount(w: &[&str]) -> Option<(usize, u64)> {
    let first = w.first()?;
    let cut = first.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(first.len());
    let (num, glued) = first.split_at(cut);
    let (mut n, unit) = if glued.is_empty() { (2, *w.get(1)?) } else { (1, glued) };
    let short = match unit.strip_suffix("بايت").unwrap_or(unit) {
        "كيلو" => "k",
        "ميجا" | "ميغا" | "ميقا" => "m",
        "جيجا" | "غيغا" | "جيغا" | "قيقا" => "g",
        "تيرا" => "t",
        u @ ("kb" | "mb" | "gb" | "tb") => u,
        _ => return None,
    };
    if w.get(n) == Some(&"بايت") {
        n += 1;
    }
    let bytes = crate::query::parse_size(&format!("{}{short}", if num.is_empty() { "1" } else { num }))?;
    Some((n, bytes))
}

/// Is `w` part of the query language rather than a word?
fn is_filter(w: &str) -> bool {
    w.contains([':', '*', '?', '[', '{']) || w.starts_with('!') || (w.len() > 1 && w.ends_with('/'))
}

/// `w` as the phrases above are spelled: lowercase, no diacritics or
/// tatweel, ا for أ إ آ, ه for ة, ي for ى, 0-9 for ٠-٩.
fn plain(w: &str) -> String {
    w.chars()
        .filter(|c| !matches!(c, '\u{064B}'..='\u{0652}' | '\u{0640}'))
        .map(|c| match c {
            'أ' | 'إ' | 'آ' => 'ا',
            'ة' => 'ه',
            'ى' => 'ي',
            '٠'..='٩' => (b'0' + (c as u32 - '٠' as u32) as u8) as char,
            '٫' => '.',
            _ => c.to_ascii_lowercase(),
        })
        .collect()
}

/// A regex for the spellings of `w` in names: any alef for another, ه for a
/// final ة, ي for a final ى, and the other way round.
fn spellings(w: &str) -> String {
    let w: Vec<char> = w.chars().filter(|c| !matches!(c, '\u{064B}'..='\u{0652}' | '\u{0640}' | '"')).collect();
    let last = w.len().saturating_sub(1);
    let one = |(i, c): (usize, &char)| match c {
        'ا' | 'أ' | 'إ' | 'آ' => "[اأإآ]".to_string(),
        'ه' | 'ة' if i == last => "[هة]".to_string(),
        'ي' | 'ى' if i == last => "[يى]".to_string(),
        c => regex::escape(c.encode_utf8(&mut [0; 4])),
    };
    w.iter().enumerate().map(one).collect()
}

/// `s` split on spaces as `query::split_words` does, the quotes kept.
fn split_raw(s: &str) -> Vec<&str> {
    let mut quoted = false;
    s.split(|c| {
        quoted ^= c == '"';
        c == ' ' && !quoted
    })
    .filter(|w| !w.is_empty())
    .collect()
}

/// A day: 24 hours in seconds.
const DAY: u32 = 86_400;

/// The modification times `when` covers at `now`. Days, months and years are
/// the calendar's, in local time: `date` gives a moment's (year, month, day)
/// and `start` the moment one begins. Weeks are the last 7 days, as in the
/// window's «هذا الأسبوع» button, and the 7 before them. Up to now reaches a
/// day further: a clock may be a little ahead.
pub fn span(when: When, now: u32, date: impl Fn(u32) -> (u16, u16, u16), start: impl Fn(u16, u16, u16) -> u32) -> (u32, u32) {
    let (y, m, d) = date(now);
    let today = start(y, m, d);
    let late = now.saturating_add(DAY);
    match when {
        When::Today => (today, late),
        When::Yesterday => {
            // Noon or so of the day before, whatever the clock change.
            let (y, m, d) = date(today.saturating_sub(DAY / 2));
            (start(y, m, d), today.saturating_sub(1))
        }
        When::ThisWeek => (now.saturating_sub(7 * DAY), late),
        When::LastWeek => (now.saturating_sub(14 * DAY), now.saturating_sub(7 * DAY + 1)),
        When::ThisMonth => (start(y, m, 1), late),
        When::LastMonth => (if m == 1 { start(y - 1, 12, 1) } else { start(y, m - 1, 1) }, start(y, m, 1).saturating_sub(1)),
        When::ThisYear => (start(y, 1, 1), late),
        When::LastYear => (start(y - 1, 1, 1), start(y, 1, 1).saturating_sub(1)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(s: &str) -> Natural {
        read(s).unwrap_or_else(|| panic!("{s}: only names"))
    }

    #[test]
    fn times() {
        for (s, when) in [
            ("ملفات اليوم", When::Today),
            ("ملفات هذا اليوم", When::Today),
            ("صور أمس", When::Yesterday),
            ("صور من امس", When::Yesterday),
            ("صور البارحة", When::Yesterday),
            ("صور هذا الأسبوع", When::ThisWeek),
            ("الصور الاسبوع الماضي", When::LastWeek),
            ("مستندات هذا الشهر", When::ThisMonth),
            ("pdf الشهر الماضي", When::LastMonth),
            ("PDF الشَّهر الماضى", When::LastMonth),
            ("فيديو هذه السنة", When::ThisYear),
            ("فيديو هذا العام", When::ThisYear),
            ("فيديو السنة الماضية", When::LastYear),
            ("فيديو من العام الماضي", When::LastYear),
        ] {
            let n = n(s);
            assert_eq!((n.when, n.rest.as_str(), n.sort, n.size), (Some(when), "", None, None), "{s}");
        }
        assert_eq!((n("صور أمس").types, n("pdf الشهر الماضي").exts), (vec!["image"], vec!["pdf".to_string()]));
        assert_eq!((n("مجلدات أمس").folders, n("ملفات أمس").folders), (Some(true), Some(false)));
        assert_eq!((n("ملفات مضغوطة أمس").types, n("ملفات مضغوطة أمس").folders), (vec!["archive"], None));
    }

    #[test]
    fn sizes() {
        const M: u64 = 1_000_000;
        for (s, size) in [
            ("أكبر من 500 ميجا", (500 * M, u64::MAX)),
            ("اكبر من ٥٠٠ ميجابايت", (500 * M, u64::MAX)),
            ("أكثر من 500ميغا", (500 * M, u64::MAX)),
            ("ملفات أكبر من 1.5 جيجا بايت", (1500 * M, u64::MAX)),
            ("أكبر من ١٫٥ جيجا", (1500 * M, u64::MAX)),
            ("أكبر من جيجا", (1000 * M, u64::MAX)),
            ("أصغر من 100 KB", (0, M / 10)),
            ("أقل من 2gb", (0, 2000 * M)),
            ("أكبر من 1 جيجا أصغر من 2 جيجا", (1000 * M, 2000 * M)),
        ] {
            assert_eq!((n(s).size, n(s).rest.as_str()), (Some(size), ""), "{s}");
        }
        // No unit, or nothing fits: names.
        assert_eq!((read("أكبر من 500"), read("أكبر من أخيه"), read("أكبر من 2 جيجا أصغر من 1 جيجا")), (None, None, None));
    }

    #[test]
    fn orders() {
        let of = |s: &str| (n(s).rest, n(s).sort);
        assert_eq!(of("صور الأحدث"), ("".into(), Some(Sort::Newest)));
        assert_eq!(of("أحدث الصور"), ("".into(), Some(Sort::Newest)));
        assert_eq!(of("أكبر الملفات"), ("".into(), Some(Sort::Largest)));
        assert_eq!(of("تقرير المبيعات الأحدث"), ("تقرير المبيعات".into(), Some(Sort::Newest)));
        assert_eq!(of("report الأكبر"), ("report".into(), Some(Sort::Largest)));
        let all = n("صور أمس أكبر من 5 ميجا الأكبر");
        assert_eq!((all.when, all.size, all.sort), (Some(When::Yesterday), Some((5_000_000, u64::MAX)), Some(Sort::Largest)));
    }

    /// Words that are names stay names.
    #[test]
    fn names() {
        for s in [
            "",
            "report 2025",
            // One word alone.
            "أمس",
            "الأحدث",
            "صور",
            " اليوم ",
            // A name goes on after it, or only types.
            "صور اليوم الوطني",
            "أمس كان",
            "الأحدث في العالم",
            "صور العيد",
            "ملفات العمل",
            "صور pdf",
            // أحدث and أكبر begin names too.
            "تقرير أحدث",
            "أحدث الأخبار",
            // Quoted, or marked as a name.
            "\"صور أمس\"",
            "صور \"أمس\"",
            "صور 'أمس",
            "تقرير !أمس",
            // Against itself.
            "الأحدث الأكبر",
            "مجلدات أكبر من 5 ميجا",
        ] {
            assert_eq!(read(s), None, "{s}");
        }
    }

    /// The time at the end is one, the words before it a name, types among them.
    #[test]
    fn after_a_name() {
        let of = |s: &str| (n(s).rest, n(s).when, n(s).types.len() + n(s).exts.len());
        assert_eq!(of("تقرير أمس"), ("تقرير".into(), Some(When::Yesterday), 0));
        assert_eq!(of("صور العيد السنة الماضية"), ("صور العيد".into(), Some(When::LastYear), 0));
        assert_eq!(of("تقرير pdf أمس"), ("تقرير pdf".into(), Some(When::Yesterday), 0));
        assert_eq!(of("\"صور أمس\" اليوم"), ("\"صور أمس\"".into(), Some(When::Today), 0));
        // Filters stand anywhere, and stay.
        assert_eq!(of("تقرير أمس in:~\\Documents"), ("تقرير in:~\\Documents".into(), Some(When::Yesterday), 0));
        assert_eq!(of("in:\"C:\\My Files\" صور أمس !*.png"), ("in:\"C:\\My Files\" !*.png".into(), Some(When::Yesterday), 1));
    }

    /// Days of a calendar whose months all have 30 days and years 12 months,
    /// day 1 of year 1 at 0.
    #[test]
    fn spans() {
        let date = |s: u32| {
            let d = s / DAY;
            ((d / 360 + 1) as u16, (d / 30 % 12 + 1) as u16, (d % 30 + 1) as u16)
        };
        let start = |y: u16, m: u16, d: u16| ((y as u32 - 1) * 360 + (m as u32 - 1) * 30 + d as u32 - 1) * DAY;
        let now = start(3, 1, 1) + 5000;
        let of = |w| span(w, now, date, start);
        assert_eq!(of(When::Today), (start(3, 1, 1), now + DAY));
        assert_eq!(of(When::Yesterday), (start(2, 12, 30), start(3, 1, 1) - 1));
        assert_eq!(of(When::ThisWeek), (now - 7 * DAY, now + DAY));
        assert_eq!(of(When::LastWeek), (now - 14 * DAY, now - 7 * DAY - 1));
        assert_eq!(of(When::ThisMonth), (start(3, 1, 1), now + DAY));
        assert_eq!(of(When::LastMonth), (start(2, 12, 1), start(3, 1, 1) - 1));
        assert_eq!(of(When::ThisYear), (start(3, 1, 1), now + DAY));
        assert_eq!(of(When::LastYear), (start(2, 1, 1), start(3, 1, 1) - 1));
    }
}
