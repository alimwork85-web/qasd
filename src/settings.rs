//! Windows Settings pages (`ms-settings:`), found by their Arabic or English
//! names and opened from the search window. The table is compile-time and
//! static: no registry scan, no background work.

/// One Settings page: what Windows calls it in both languages, the URI that
/// opens it, and the words people search for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Setting {
    pub ar: &'static str,
    pub en: &'static str,
    pub uri: &'static str,
    /// Arabic synonyms, including the spellings with and without the article.
    pub ar_keywords: &'static [&'static str],
    /// English synonyms.
    pub en_keywords: &'static [&'static str],
}

impl Setting {
    /// The label in the language the query was typed in.
    pub fn label(&self, arabic: bool) -> &'static str {
        if arabic { self.ar } else { self.en }
    }

    /// Everything a query is matched against: labels, synonyms, and the
    /// general words "settings" / "إعدادات" that every page answers to.
    fn search_text(&self) -> String {
        let mut s = String::with_capacity(160);
        s.push_str(self.ar);
        s.push(' ');
        // Arabic synonyms early, so an Arabic query ranks its own page first.
        for k in self.ar_keywords {
            s.push_str(k);
            s.push(' ');
        }
        s.push_str(self.en);
        for k in self.en_keywords {
            s.push(' ');
            s.push_str(k);
        }
        s.push_str(" settings إعدادات الإعدادات");
        s
    }
}

macro_rules! setting {
    ($ar:expr, $en:expr, $uri:expr, [$($ak:expr),* $(,)?], [$($ek:expr),* $(,)?]) => {
        Setting { ar: $ar, en: $en, uri: $uri, ar_keywords: &[$($ak),*], en_keywords: &[$($ek),*] }
    };
}

/// 55 pages shared by Windows 10 and Windows 11. URIs are the documented
/// `ms-settings:` ones both versions open.
pub static SETTINGS: &[Setting] = &[
    setting!(
        "الشاشة",
        "Display",
        "ms-settings:display",
        ["العرض", "شاشة العرض", "دقة الشاشة", "السطوع"],
        ["screen", "monitor", "resolution", "brightness"]
    ),
    setting!(
        "الشبكة والإنترنت",
        "Network & internet",
        "ms-settings:network",
        ["الشبكة", "الإنترنت", "الاتصال", "حالة الشبكة"],
        ["network", "internet", "connection", "network status"]
    ),
    setting!(
        "الواي فاي",
        "Wi-Fi",
        "ms-settings:network-wifi",
        ["الشبكة اللاسلكية", "اللاسلكي", "الإنترنت", "واي فاي"],
        ["wifi", "wireless", "wlan", "network", "internet"]
    ),
    setting!("الشبكة السلكية", "Ethernet", "ms-settings:network-ethernet", ["الكابل", "اتصال سلكي", "الشبكة"], ["lan", "cable", "wired", "network"]),
    setting!("شبكة VPN", "VPN", "ms-settings:network-vpn", ["الشبكة الافتراضية", "اتصال آمن"], ["virtual private network", "vpn"]),
    setting!("الوكيل", "Proxy", "ms-settings:network-proxy", ["خادم الوكيل", "بروكسي", "الشبكة"], ["proxy server", "proxy"]),
    setting!("وضع الطيران", "Airplane mode", "ms-settings:network-airplanemode", ["الطيران", "قطع الاتصال"], ["flight mode", "airplane"]),
    setting!("البلوتوث", "Bluetooth", "ms-settings:bluetooth", ["بلوتوث", "الأجهزة", "الاقتران"], ["pair device", "bluetooth"]),
    setting!("الصوت", "Sound", "ms-settings:sound", ["السماعات", "مكبر الصوت", "مستوى الصوت"], ["speaker", "volume", "audio", "headphones"]),
    setting!(
        "أجهزة الصوت",
        "Sound devices",
        "ms-settings:sound-devices",
        ["السماعة", "الميكروفون", "مكبر الصوت"],
        ["speakers", "microphone", "output", "input"]
    ),
    setting!("موفر البطارية", "Battery saver", "ms-settings:batterysaver", ["البطارية", "الطاقة", "توفير الطاقة"], ["battery", "power", "saver"]),
    setting!(
        "الطاقة والسكون",
        "Power & sleep",
        "ms-settings:powersleep",
        ["الطاقة", "السكون", "إيقاف التشغيل", "مهلة الشاشة"],
        ["power", "sleep", "shutdown", "screen timeout"]
    ),
    setting!("تحديث Windows", "Windows Update", "ms-settings:windowsupdate", ["التحديثات", "تحديث النظام"], ["update", "updates", "windows update"]),
    setting!(
        "تطبيقات بدء التشغيل",
        "Startup apps",
        "ms-settings:startupapps",
        ["بدء التشغيل", "التطبيقات التلقائية"],
        ["startup", "boot", "autostart"]
    ),
    setting!(
        "التطبيقات المثبتة",
        "Installed apps",
        "ms-settings:appsfeatures",
        ["البرامج", "إزالة تثبيت", "التطبيقات"],
        ["apps", "programs", "uninstall", "installed apps"]
    ),
    setting!("الميزات الاختيارية", "Optional features", "ms-settings:optionalfeatures", ["الميزات", "إضافات Windows"], ["features", "optional"]),
    setting!(
        "التطبيقات الافتراضية",
        "Default apps",
        "ms-settings:defaultapps",
        ["البرامج الافتراضية", "فتح باستخدام"],
        ["default apps", "file associations", "open with"]
    ),
    setting!("التخصيص", "Personalization", "ms-settings:personalization", ["المظهر", "إعدادات المظهر"], ["appearance", "personalize"]),
    setting!(
        "الخلفية",
        "Background",
        "ms-settings:personalization-background",
        ["خلفية سطح المكتب", "صورة الخلفية"],
        ["wallpaper", "background", "desktop"]
    ),
    setting!(
        "الألوان",
        "Colors",
        "ms-settings:personalization-colors",
        ["لون التمييز", "الوضع الداكن", "الوضع الفاتح"],
        ["accent color", "dark mode", "light mode", "theme color"]
    ),
    setting!("السمات", "Themes", "ms-settings:themes", ["الثيمات", "المظهر"], ["theme", "themes"]),
    setting!("شاشة القفل", "Lock screen", "ms-settings:lockscreen", ["قفل الشاشة", "الشاشة"], ["lockscreen", "lock screen"]),
    setting!("شريط المهام", "Taskbar", "ms-settings:taskbar", ["أزرار شريط المهام", "شريط المهام"], ["taskbar"]),
    setting!("الإشعارات", "Notifications", "ms-settings:notifications", ["التنبيهات", "الإشعارات"], ["notifications", "alerts"]),
    setting!(
        "التركيز",
        "Focus assist",
        "ms-settings:quiethours",
        ["عدم الإزعاج", "الصمت", "التركيز"],
        ["focus", "quiet hours", "do not disturb", "dnd"]
    ),
    setting!("الخصوصية", "Privacy", "ms-settings:privacy", ["الأذونات", "الخصوصية"], ["privacy", "permissions"]),
    setting!("الكاميرا", "Camera", "ms-settings:privacy-webcam", ["كاميرا", "كاميرا الويب"], ["camera", "webcam"]),
    setting!("الميكروفون", "Microphone", "ms-settings:privacy-microphone", ["ميكروفون", "المايك"], ["microphone", "mic"]),
    setting!("الموقع", "Location", "ms-settings:privacy-location", ["الموقع الجغرافي", "الموقع"], ["location", "gps"]),
    setting!("إمكانية الوصول", "Accessibility", "ms-settings:easeofaccess", ["سهولة الوصول", "الوصول"], ["accessibility", "ease of access"]),
    setting!("اللغة", "Language", "ms-settings:regionlanguage", ["اللغات", "لغة العرض"], ["language", "languages", "keyboard layout"]),
    setting!("لوحة المفاتيح", "Keyboard", "ms-settings:keyboard", ["الكيبورد", "لوحة المفاتيح"], ["keyboard", "keyboard shortcuts", "repeat delay"]),
    setting!(
        "التاريخ والوقت",
        "Date & time",
        "ms-settings:dateandtime",
        ["التاريخ", "الوقت", "المنطقة الزمنية"],
        ["date", "time", "time zone", "clock"]
    ),
    setting!("المنطقة", "Region", "ms-settings:regionformatting", ["التنسيق الإقليمي", "المنطقة"], ["region", "format", "locale"]),
    setting!(
        "التخزين",
        "Storage",
        "ms-settings:storagesense",
        ["مساحة التخزين", "مساحة القرص", "التخزين"],
        ["storage", "disk space", "storage sense"]
    ),
    setting!("النظام", "System", "ms-settings:system", ["إعدادات النظام", "النظام"], ["system", "system settings"]),
    setting!(
        "حول",
        "About",
        "ms-settings:about",
        ["معلومات النظام", "حول الجهاز", "المواصفات"],
        ["about", "system info", "specifications", "device info"]
    ),
    setting!("الاسترداد", "Recovery", "ms-settings:recovery", ["إعادة تعيين", "استرداد", "استعادة"], ["recovery", "reset pc", "advanced startup"]),
    setting!("التنشيط", "Activation", "ms-settings:activation", ["تنشيط Windows", "الترخيص"], ["activation", "license", "product key"]),
    setting!("الحسابات", "Accounts", "ms-settings:accounts", ["الحساب", "حسابات المستخدمين"], ["accounts", "user accounts"]),
    setting!(
        "خيارات تسجيل الدخول",
        "Sign-in options",
        "ms-settings:signinoptions",
        ["تسجيل الدخول", "كلمة المرور", "Windows Hello", "PIN"],
        ["sign in", "login", "password", "pin", "windows hello"]
    ),
    setting!(
        "أمان Windows",
        "Windows Security",
        "ms-settings:windowsdefender",
        ["الحماية", "مكافح الفيروسات", "الأمان"],
        ["security", "defender", "antivirus", "firewall"]
    ),
    setting!("الفأرة", "Mouse", "ms-settings:mousetouchpad", ["الماوس", "المؤشر", "الفأرة"], ["mouse", "cursor", "pointer"]),
    setting!("لوحة اللمس", "Touchpad", "ms-settings:devices-touchpad", ["اللمس", "لوحة اللمس"], ["touchpad", "trackpad"]),
    setting!(
        "الطابعات والماسحات",
        "Printers & scanners",
        "ms-settings:printers",
        ["الطابعة", "الماسح الضوئي", "الطباعة"],
        ["printer", "scanner", "print"]
    ),
    setting!("الألعاب", "Gaming", "ms-settings:gaming-gamebar", ["Game Bar", "الألعاب", "إكس بوكس"], ["gaming", "game bar", "xbox"]),
    setting!("وضع الألعاب", "Game Mode", "ms-settings:gaming-gamemode", ["وضع اللعب", "الألعاب"], ["game mode", "gaming"]),
    setting!("إعدادات المطور", "Developer settings", "ms-settings:developers", ["المطور", "وضع المطور"], ["developer", "developer mode", "dev"]),
    setting!("تعدد المهام", "Multitasking", "ms-settings:multitasking", ["النوافذ", "تعدد المهام"], ["multitasking", "snap windows"]),
    setting!(
        "التوصيل إلى شاشة",
        "Projecting",
        "ms-settings:project",
        ["العرض", "العرض على شاشة", "شاشة خارجية", "التوصيل"],
        ["project", "projector", "second screen", "duplicate"]
    ),
    setting!("المشاركة القريبة", "Nearby sharing", "ms-settings:nearbysharing", ["مشاركة الملفات", "المشاركة"], ["nearby sharing", "share files"]),
    setting!("الحافظة", "Clipboard", "ms-settings:clipboard", ["سجل الحافظة", "النسخ واللصق"], ["clipboard", "copy paste"]),
    setting!("استكشاف الأخطاء", "Troubleshoot", "ms-settings:troubleshoot", ["استكشاف الأخطاء وإصلاحها", "المشاكل"], ["troubleshoot", "fix problems"]),
    setting!("النسخ الاحتياطي", "Backup", "ms-settings:backup", ["نسخ احتياطي", "النسخ"], ["backup", "restore"]),
    setting!(
        "سطح المكتب البعيد",
        "Remote Desktop",
        "ms-settings:remotedesktop",
        ["الاتصال البعيد", "سطح المكتب البعيد"],
        ["remote desktop", "rdp", "remote connection"]
    ),
];

/// Most settings a general search may show: normal file search stays first.
pub const GENERAL_MAX: usize = 2;

/// The Settings pages `q` finds, best first, at most `max`.
///
/// This uses `apps::rank`, so the query gets Qasd's Arabic normalization
/// (أ/إ/آ/ا, ة/ه, ى/ي, diacritics) and its other-keyboard-layout matching.
/// Queries shorter than two letters, or carrying a search filter (`ext:`),
/// are left to the file search.
pub fn find(q: &str, max: usize) -> Vec<&'static Setting> {
    let q = q.trim();
    let q = q.strip_prefix("ms-settings:").unwrap_or(q).trim();
    if q.is_empty() || max == 0 || q.contains(':') || q.chars().filter(|c| c.is_alphanumeric()).count() < 2 {
        return Vec::new();
    }
    let texts: Vec<String> = SETTINGS.iter().map(Setting::search_text).collect();
    let names: Vec<&str> = texts.iter().map(String::as_str).collect();
    crate::apps::rank(&names, q).into_iter().take(max).map(|i| &SETTINGS[i]).collect()
}

/// What a general (non-`app:`) search may show: at most `GENERAL_MAX`.
/// None for a search in everyday words («صور أمس»): it is for files, in their
/// own order.
pub fn general(q: &str) -> Vec<&'static Setting> {
    if crate::natural::read(q).is_some() {
        return Vec::new();
    }
    find(q, GENERAL_MAX)
}

/// `find`, for callers that call it search.
pub fn search(q: &str, max: usize) -> Vec<&'static Setting> {
    find(q, max)
}

/// `general`, for callers that read better with the longer name.
pub fn in_general_search(q: &str) -> Vec<&'static Setting> {
    general(q)
}

/// `general`, under the name the search window uses.
pub fn for_general_search(q: &str) -> Vec<&'static Setting> {
    general(q)
}

/// Open `s` in Windows Settings. False if Windows refused (or has no
/// `ms-settings:` handler).
pub fn open(s: &Setting) -> bool {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let verb: Vec<u16> = "open\0".encode_utf16().collect();
    let uri: Vec<u16> = s.uri.encode_utf16().chain([0]).collect();
    let h = unsafe { ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), uri.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL) };
    h as isize > 32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn first(q: &str) -> &'static Setting {
        *find(q, 4).first().unwrap_or_else(|| panic!("{q:?} found no setting"))
    }

    #[test]
    fn table_is_complete_and_unique() {
        assert!((50..=55).contains(&SETTINGS.len()), "{} settings", SETTINGS.len());
        for s in SETTINGS {
            assert!(s.uri.starts_with("ms-settings:"), "{}", s.uri);
            assert!(!s.ar.is_empty() && !s.en.is_empty());
            assert!(!s.ar_keywords.is_empty() && !s.en_keywords.is_empty(), "{}", s.uri);
        }
        let mut uris: Vec<&str> = SETTINGS.iter().map(|s| s.uri).collect();
        uris.sort();
        uris.dedup();
        assert_eq!(uris.len(), SETTINGS.len(), "a duplicate URI");
    }

    #[test]
    fn arabic_matching() {
        assert!(find("العرض", 4).iter().any(|s| s.uri == "ms-settings:display"));
        assert_eq!(first("الواي فاي").uri, "ms-settings:network-wifi");
        assert_eq!(first("البلوتوث").uri, "ms-settings:bluetooth");
        assert_eq!(first("لوحة المفاتيح").uri, "ms-settings:keyboard");
        assert!(find("شاشة القفل", 4).iter().any(|s| s.uri == "ms-settings:lockscreen"));
        assert!(find("الاعدادات", 4).len() > 0);
    }

    #[test]
    fn english_matching() {
        assert_eq!(first("display").uri, "ms-settings:display");
        assert_eq!(first("wi-fi").uri, "ms-settings:network-wifi");
        assert_eq!(first("bluetooth").uri, "ms-settings:bluetooth");
        assert_eq!(first("windows update").uri, "ms-settings:windowsupdate");
        assert_eq!(first("default apps").uri, "ms-settings:defaultapps");
        assert_eq!(first("ms-settings:display").uri, "ms-settings:display");
    }

    #[test]
    fn arabic_normalization_and_wrong_layout() {
        // ة/ه: الشاشه is how many people type الشاشة.
        assert!(find("الشاشه", 4).iter().any(|s| s.uri == "ms-settings:display"));
        // "display" typed with the Arabic layout on: يهسحشم.
        assert_eq!(first("يهسحشم").uri, "ms-settings:display");
        // Arabic typed with the English layout on: hguvq is العرض.
        assert!(find("hguvq", 4).iter().any(|s| s.uri == "ms-settings:display"));
    }

    #[test]
    fn general_search_is_capped() {
        for q in ["settings", "إعدادات", "الشبكة", "windows", "apps", "الصوت"] {
            let found = general(q);
            assert!(found.len() <= GENERAL_MAX, "{q:?} showed {}", found.len());
        }
        assert_eq!(general("settings").len(), GENERAL_MAX);
        assert_eq!(in_general_search("display").len(), 1);
        // A single letter or a file filter never brings in Settings pages.
        assert!(general("d").is_empty());
        assert!(general("ext:rs").is_empty());
        // Nor does everyday Arabic; a setting's name still does.
        assert!(general("صور أمس").is_empty() && general("ملفات اليوم").is_empty());
        assert!(!general("الشبكة").is_empty());
    }
}
