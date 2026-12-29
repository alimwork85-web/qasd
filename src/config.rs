//! Persistent user settings shared between `qasd` (daemon/CLI) and `qasdw`
//! (search window), stored in `%LOCALAPPDATA%\Qasd\settings.txt`.

use std::path::{Path, PathBuf};

pub const MOD_ALT: u32 = 0x0001;
pub const MOD_CONTROL: u32 = 0x0002;
pub const MOD_SHIFT: u32 = 0x0004;
pub const MOD_WIN: u32 = 0x0008;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Config {
    pub preview: bool,
    /// Fixed drive letters to index (empty = all fixed drives).
    pub drives: Vec<char>,
    /// Whether to index removable media (USB sticks, SD cards).
    pub removable: bool,
    /// Folder paths to exclude from indexing.
    pub skip: Vec<String>,
    /// Global hotkey string (default `Alt+Q`).
    pub hotkey: String,
    /// Saved top-left window position (`None` = centered on cursor monitor).
    pub window_pos: Option<(i32, i32)>,
    /// The window's width (at 96 DPI) when it was put there.
    pub window_w: Option<i32>,
    /// Show the map in the disk usage view.
    pub map: bool,
    /// Tell when a drive is low on space.
    pub low_space: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            preview: true,
            drives: Vec::new(),
            removable: true,
            skip: Vec::new(),
            hotkey: "Alt+Q".to_string(),
            window_pos: None,
            window_w: None,
            map: true,
            low_space: true,
        }
    }
}

impl Config {
    pub fn path(dir: &Path) -> PathBuf {
        dir.join("settings.txt")
    }

    pub fn load() -> Self {
        if cfg!(test) {
            return Self::default();
        }
        Self::load_from(&Self::path(&crate::default_dir(&crate::sys::home())))
    }

    pub fn load_from(path: &Path) -> Self {
        let mut cfg = Self::default();
        let Ok(raw) = std::fs::read_to_string(path) else {
            return cfg;
        };
        for line in raw.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else { continue };
            let (k, v) = (k.trim(), v.trim());
            match k {
                "preview" => cfg.preview = v != "0",
                "map" => cfg.map = v != "0",
                "low_space" => cfg.low_space = v != "0",
                "window_w" => cfg.window_w = v.parse().ok().filter(|w| (200..=4000).contains(w)),
                "removable" => cfg.removable = v != "0",
                "drives" => {
                    cfg.drives = v
                        .split([',', ';', ' '])
                        .filter_map(|s| s.trim().chars().next())
                        .filter(|c| c.is_ascii_alphabetic())
                        .map(|c| c.to_ascii_uppercase())
                        .collect();
                    cfg.drives.sort_unstable();
                    cfg.drives.dedup();
                }
                "skip" => {
                    cfg.skip = v.split(';').map(str::trim).filter(|s| !s.is_empty()).map(str::to_string).collect();
                }
                "hotkey" if !v.is_empty() && parse_hotkey(v).is_some() => {
                    cfg.hotkey = v.to_string();
                }
                "window_pos" => {
                    if let Some((xs, ys)) = v.split_once(',')
                        && let (Ok(x), Ok(y)) = (xs.trim().parse::<i32>(), ys.trim().parse::<i32>())
                    {
                        cfg.window_pos = Some((x, y));
                    }
                }
                _ => {}
            }
        }
        cfg
    }

    pub fn save(&self) -> std::io::Result<()> {
        let dir = crate::default_dir(&crate::sys::home());
        self.save_to(&Self::path(&dir))
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut drives: Vec<char> = self.drives.iter().copied().filter(|c| c.is_ascii_alphabetic()).map(|c| c.to_ascii_uppercase()).collect();
        drives.sort_unstable();
        drives.dedup();
        let drives_str: String = drives.iter().map(|c| c.to_string()).collect::<Vec<_>>().join(",");
        let skip_str = self.skip.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(";");
        let hotkey = if parse_hotkey(&self.hotkey).is_some() { self.hotkey.as_str() } else { "Alt+Q" };
        let pos_line = match self.window_pos {
            Some((x, y)) => format!("window_pos={x},{y}\n{}", self.window_w.map(|w| format!("window_w={w}\n")).unwrap_or_default()),
            None => String::new(),
        };
        let body = format!(
            "preview={}\nmap={}\nlow_space={}\ndrives={drives_str}\nremovable={}\nskip={skip_str}\nhotkey={hotkey}\n{pos_line}",
            self.preview as u8, self.map as u8, self.low_space as u8, self.removable as u8
        );
        std::fs::write(path, body)
    }
}

/// Parse a hotkey string like `"Alt+Q"` or `"Ctrl+Space"` into `(mods, vk)`.
pub fn parse_hotkey(s: &str) -> Option<(u32, u32)> {
    let mut mods = 0u32;
    let mut key: Option<u32> = None;
    for part in s.split('+').map(str::trim).filter(|p| !p.is_empty()) {
        match part.to_ascii_lowercase().as_str() {
            "alt" => mods |= MOD_ALT,
            "ctrl" | "control" => mods |= MOD_CONTROL,
            "shift" => mods |= MOD_SHIFT,
            "win" | "super" => mods |= MOD_WIN,
            other => {
                if key.is_some() {
                    return None;
                }
                key = parse_vk(other);
                key?;
            }
        }
    }
    if mods == 0 {
        return None;
    }
    Some((mods, key?))
}

/// Format `(mods, vk)` into a canonical string like `"Ctrl+Alt+Q"`.
pub fn format_hotkey(mods: u32, vk: u32) -> Option<String> {
    if mods == 0 {
        return None;
    }
    let key = format_vk(vk)?;
    let mut parts = Vec::new();
    if mods & MOD_CONTROL != 0 {
        parts.push("Ctrl");
    }
    if mods & MOD_ALT != 0 {
        parts.push("Alt");
    }
    if mods & MOD_SHIFT != 0 {
        parts.push("Shift");
    }
    if mods & MOD_WIN != 0 {
        parts.push("Win");
    }
    parts.push(&key);
    Some(parts.join("+"))
}

fn parse_vk(s: &str) -> Option<u32> {
    if s.len() == 1 {
        let b = s.as_bytes()[0].to_ascii_uppercase();
        if matches!(b, b'A'..=b'Z' | b'0'..=b'9') {
            return Some(b as u32);
        }
    }
    if let Some(rest) = s.strip_prefix('f')
        && let Ok(n) = rest.parse::<u32>()
        && (1..=12).contains(&n)
    {
        return Some(0x70 + n - 1);
    }
    Some(match s {
        "space" => 0x20,
        "tab" => 0x09,
        "enter" | "return" => 0x0D,
        "backspace" | "back" => 0x08,
        "insert" | "ins" => 0x2D,
        "delete" | "del" => 0x2E,
        "home" => 0x24,
        "end" => 0x23,
        "pageup" | "pgup" => 0x21,
        "pagedown" | "pgdn" => 0x22,
        "up" => 0x26,
        "down" => 0x28,
        "left" => 0x25,
        "right" => 0x27,
        ";" | "semicolon" => 0xBA,
        "=" | "plus" => 0xBB,
        "," | "comma" => 0xBC,
        "-" | "minus" => 0xBD,
        "." | "period" => 0xBE,
        "/" | "slash" => 0xBF,
        "`" | "grave" | "tilde" => 0xC0,
        _ => return None,
    })
}

fn format_vk(vk: u32) -> Option<String> {
    if matches!(vk, 0x30..=0x39 | 0x41..=0x5A) {
        return Some((vk as u8 as char).to_string());
    }
    if (0x70..=0x7B).contains(&vk) {
        return Some(format!("F{}", vk - 0x70 + 1));
    }
    Some(
        match vk {
            0x20 => "Space",
            0x09 => "Tab",
            0x0D => "Enter",
            0x08 => "Backspace",
            0x2D => "Insert",
            0x2E => "Delete",
            0x24 => "Home",
            0x23 => "End",
            0x21 => "PageUp",
            0x22 => "PageDown",
            0x26 => "Up",
            0x28 => "Down",
            0x25 => "Left",
            0x27 => "Right",
            0xBA => ";",
            0xBB => "=",
            0xBC => ",",
            0xBD => "-",
            0xBE => ".",
            0xBF => "/",
            0xC0 => "`",
            _ => return None,
        }
        .to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_legacy_settings() {
        let dir = std::env::temp_dir().join(format!("qasd-config-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let p = Config::path(&dir);

        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(&p, "preview=0\n").unwrap();
        let legacy = Config::load_from(&p);
        assert!(!legacy.preview);
        assert!(legacy.removable);
        assert!(legacy.drives.is_empty());
        assert_eq!(legacy.hotkey, "Alt+Q");
        assert_eq!(legacy.window_pos, None);
        assert_eq!((legacy.window_w, legacy.map), (None, true));
        assert!(legacy.low_space);

        let cfg = Config {
            preview: false,
            drives: vec!['d', 'C', 'd'],
            removable: false,
            skip: vec![r"D:\VMs".into(), r"E:\backup".into()],
            hotkey: "Ctrl+Space".into(),
            window_pos: Some((-1200, 150)),
            window_w: Some(1080),
            map: false,
            low_space: false,
        };
        cfg.save_to(&p).unwrap();
        let loaded = Config::load_from(&p);
        assert_eq!(loaded.preview, false);
        assert_eq!(loaded.drives, vec!['C', 'D']);
        assert_eq!(loaded.removable, false);
        assert_eq!(loaded.skip, vec![r"D:\VMs", r"E:\backup"]);
        assert_eq!(loaded.hotkey, "Ctrl+Space");
        assert_eq!(loaded.window_pos, Some((-1200, 150)));
        assert_eq!((loaded.window_w, loaded.map), (Some(1080), false));
        assert!(!loaded.low_space);

        std::fs::write(&p, "window_pos=bad\n").unwrap();
        assert_eq!(Config::load_from(&p).window_pos, None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hotkey_parse_and_format() {
        assert_eq!(parse_hotkey("Alt+Q"), Some((MOD_ALT, b'Q' as u32)));
        assert_eq!(parse_hotkey("ctrl+alt+space"), Some((MOD_CONTROL | MOD_ALT, 0x20)));
        assert_eq!(parse_hotkey("Q"), None);
        assert_eq!(parse_hotkey("Alt"), None);
        assert_eq!(format_hotkey(MOD_CONTROL | MOD_SHIFT, 0x74), Some("Ctrl+Shift+F5".to_string()));
    }
}
