//! qasdw: Qasd's search window. Lives in the tray; Alt+Q shows a search box
//! over whatever you're doing, results update as you type, Enter opens.
//!
//! Plain Win32: one popup window drawn by hand (double-buffered GDI) with a
//! single EDIT control for input. Right-click (or the menu key) on a
//! result shows the shell's own menu for the file, as Explorer does; a
//! result drags out to any program; a pane previews the selected file
//! (thumbnail or first lines); an empty box lists your recent searches.
//! Searches go to the daemon over its named pipe on a worker thread, and
//! previews are made on another, so typing never waits on either.

#![windows_subsystem = "windows"]

use qasd::picks::Picks;
use qasd::pipe::Conn;
use qasd::space::Space;
use qasd::sys;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::{DwmFlush, DwmSetWindowAttribute};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::Graphics::GdiPlus as gdip;
use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL};
use windows_sys::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Controls::{HIMAGELIST, ILD_NORMAL, ImageList_GetIcon};
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Input::Pointer::GetPointerType;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CLASS: &str = "QasdSearchWindow";
const HOTKEY_ID: i32 = 1;
/// Results arrived from the worker (lparam: Box<Answer>).
const WM_RESULTS: u32 = WM_APP + 1;
/// Tray icon events.
const WM_TRAY: u32 = WM_APP + 2;
/// Another qasdw was started: show this one.
const WM_SHOW_ME: u32 = WM_APP + 3;
/// A preview is ready (lparam: Box<Preview>).
const WM_PREVIEW: u32 = WM_APP + 4;
/// A deletion finished (lparam: Box<Deleted>).
const WM_DELETED: u32 = WM_APP + 5;
/// An uninstaller finished (lparam: Box<Uninstalled>).
const WM_UNINSTALLED: u32 = WM_APP + 6;
/// Draw the next frame of what is moving (from `pacer`, once per screen refresh).
const WM_FRAME: u32 = WM_APP + 7;
/// The first list of apps is ready.
const WM_APPS: u32 = WM_APP + 8;
/// The room on each drive (lparam: Box<Vec<Space>>).
const WM_SPACE: u32 = WM_APP + 9;
/// Several results went to the Recycle Bin (lparam: Box<DeletedAll>).
const WM_DELETED_ALL: u32 = WM_APP + 10;
const TIMER_RETRY: usize = 1;
/// Results are late: show that work is going on.
const TIMER_BUSY: usize = 2;
/// The copied mark has been seen: fade it out.
const TIMER_COPIED: usize = 3;
/// After a menu or a question: is another program in front now?
const TIMER_FRONT: usize = 4;
const LIMIT: usize = 60;
const MAX_ROWS: usize = 8;
const CMD_SHOW: usize = 100;
const CMD_EXIT: usize = 101;
const CMD_STARTUP: usize = 102;
const CMD_SETTINGS: usize = 103;
const CMD_RESET_POS: usize = 104;
const CMD_LOW_SPACE: usize = 105;
const VK_OEM_COMMA: u16 = 0xBC;
const EM_SETCUEBANNER: u32 = 0x1501;
/// WM_MOUSELEAVE (not in these bindings).
const MOUSE_LEFT: u32 = 0x02A3;
const EM_GETSEL: u32 = 0x00B0;
const EM_SETSEL: u32 = 0x00B1;

fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// `QASD_TEST=name`: a copy run for testing next to the installed one. It has its own window
/// class and lock, and no tray icon or global hotkey. (Its data and daemon follow LOCALAPPDATA.)
fn test_name() -> Option<String> {
    std::env::var("QASD_TEST").ok().filter(|v| !v.is_empty())
}

/// In a test copy, a number from the environment: `QASD_DPI=192`.
fn test_dpi() -> Option<u32> {
    test_name().and(std::env::var("QASD_DPI").ok()?.parse().ok())
}

/// In a test copy, a smaller screen: `QASD_SCREEN=1366x768`.
fn test_screen() -> Option<(i32, i32)> {
    let v = test_name().and(std::env::var("QASD_SCREEN").ok())?;
    let (w, h) = v.split_once('x')?;
    Some((w.parse().ok()?, h.parse().ok()?))
}

/// The part of `mon` windows may use (without the taskbar).
fn work_area(mon: HMONITOR) -> RECT {
    let mut mi: MONITORINFO = unsafe { std::mem::zeroed() };
    mi.cbSize = size_of::<MONITORINFO>() as u32;
    unsafe { GetMonitorInfoW(mon, &mut mi) };
    let mut r = mi.rcWork;
    if let Some((w, h)) = test_screen() {
        (r.right, r.bottom) = (r.right.min(r.left + w), r.bottom.min(r.top + h));
    }
    r
}

/// One result row.
struct Item {
    /// As Windows shows it: C:\x\y.txt
    path: String,
    name: String,
    dir: String,
    is_dir: bool,
    /// Bytes (a folder: everything in it), if known.
    size: Option<u64>,
    /// Last write, unix seconds (0: unknown).
    mtime: u32,
    /// A past search (shown while the box is empty): `name` is the query.
    history: bool,
    /// Disk usage view: this row's part of its folder (0..1), and the part its bar grows from.
    share: f32,
    share_from: f32,
    /// An installed app: `path` is `shell:AppsFolder\<id>`.
    app: bool,
    /// A known cache folder, or inside one: safe to delete.
    cache: bool,
    /// An installed program (`app:`): `path` is its icon file.
    program: Option<Box<qasd::programs::Program>>,
    /// The calculator's result: `path` is the text to copy.
    calc: bool,
    /// A Windows Settings page: `path` is its `ms-settings:` URI.
    setting: Option<&'static qasd::settings::Setting>,
    /// What a removed program left behind: `path` is the program's name.
    leftover: bool,
}

/// What a key or a menu asks of a result. While the results of the text in the box are still
/// on their way it waits for them, so it never acts on a row of the search before.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Act {
    Open {
        reveal: bool,
    },
    RunAs,
    /// Ctrl+1..9.
    Nth(usize),
    Copy,
    Delete,
    Usage,
    Menu,
}

/// The one request waiting for results, and the search it was made for.
#[derive(Default)]
struct Pending(Option<(u64, Act)>);

impl Pending {
    fn ask(&mut self, seq: u64, act: Act) {
        self.0 = Some((seq, act));
    }
    /// Results of `seq` arrived: what was asked of them. A request for another search is dropped.
    fn due(&mut self, seq: u64) -> Option<Act> {
        self.0.take().filter(|&(s, _)| s == seq).map(|(_, act)| act)
    }
    fn cancel(&mut self) {
        self.0 = None;
    }
}

struct Answer {
    seq: u64,
    items: Vec<Item>,
    error: Option<String>,
    took: Duration,
    /// A disk usage answer: the folder (index form, `/C:/x`) and its total.
    usage: Option<(String, u64)>,
    /// The error is only that the first index is still being built.
    indexing: bool,
}

enum Job {
    /// Start the daemon (and load its index) before the first keystroke.
    Warm,
    Search(u64, String),
    /// What takes the space in a folder (index form; "/": the drives).
    Usage(u64, String),
    Opened(String),
    Rebuild,
}

struct Theme {
    bg: u32,
    input: u32,
    text: u32,
    sub: u32,
    sel: u32,
    line: u32,
    /// Under the mouse: a row or a button.
    hover: u32,
    /// The ready-made searches' fill.
    chip: u32,
    /// The window's edge.
    border: u32,
    /// From the icon's blue: the search glyph, the selection bar, lit buttons.
    accent: u32,
    /// The "safe to delete" tag: its text and its fill.
    safe: u32,
    safe_bg: u32,
}

/// COLORREF from 0xRRGGBB.
const fn rgb(c: u32) -> u32 {
    ((c & 0xFF) << 16) | (c & 0xFF00) | ((c >> 16) & 0xFF)
}

// Cool neutrals with a touch of the icon's blue, so the window and the icon belong together.
fn theme(light: bool) -> Theme {
    if light {
        Theme {
            bg: rgb(0xF6F7F9),
            input: rgb(0xFFFFFF),
            text: rgb(0x16181D),
            sub: rgb(0x5A6170),
            sel: rgb(0xE2ECFC),
            line: rgb(0xE3E6EB),
            hover: rgb(0xECEEF2),
            chip: rgb(0xECEEF2),
            border: rgb(0xD5D9E0),
            accent: rgb(0x2563EB),
            safe: rgb(0x166534),
            safe_bg: rgb(0xDCFCE7),
        }
    } else {
        Theme {
            bg: rgb(0x1C1D21),
            input: rgb(0x27292E),
            text: rgb(0xF2F3F5),
            sub: rgb(0x9CA1AB),
            sel: rgb(0x223650),
            line: rgb(0x303238),
            hover: rgb(0x2B2D33),
            chip: rgb(0x2B2D33),
            border: rgb(0x3A3D45),
            accent: rgb(0x4FB3F6),
            safe: rgb(0x86EFAC),
            safe_bg: rgb(0x173A26),
        }
    }
}

fn system_light() -> bool {
    // QASD_THEME=light|dark overrides (for screenshots of both themes).
    match std::env::var("QASD_THEME").as_deref() {
        Ok("light") => return true,
        Ok("dark") => return false,
        _ => {}
    }
    let key = w(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let val = w("AppsUseLightTheme");
    let mut v = 1u32;
    let mut n = 4u32;
    unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), val.as_ptr(), RRF_RT_REG_DWORD, std::ptr::null_mut(), (&raw mut v).cast(), &mut n) };
    v != 0
}

struct Fonts {
    input: HFONT,
    name: HFONT,
    sub: HFONT,
    /// Arabic labels (chips, tags, footer): a size up, as Arabic reads smaller.
    ui: HFONT,
    glyph: HFONT,
    /// The preview pane's close mark.
    glyph_small: HFONT,
    /// The chips' glyphs.
    glyph_chip: HFONT,
    /// The empty state's glyph.
    glyph_large: HFONT,
    /// Text files in the preview.
    mono: HFONT,
}

fn font(px: i32, weight: i32, face: &str) -> HFONT {
    let f = w(face);
    unsafe { CreateFontW(-px, 0, 0, 0, weight, 0, 0, 0, DEFAULT_CHARSET as u32, 0, 0, CLEARTYPE_QUALITY as u32, 0, f.as_ptr()) }
}

impl Fonts {
    fn new(dpi: u32) -> Fonts {
        let s = |px: i32| px * dpi as i32 / 96;
        // Windows 11's own UI face for file names (Arabic falls back to Segoe UI).
        let name_face = if Path::new(r"C:\Windows\Fonts\SegUIVar.ttf").exists() { "Segoe UI Variable Text" } else { "Segoe UI" };
        let glyph_face = if Path::new(r"C:\Windows\Fonts\SegoeIcons.ttf").exists() { "Segoe Fluent Icons" } else { "Segoe MDL2 Assets" };
        Fonts {
            input: font(s(20), 400, "Segoe UI"),
            name: font(s(15), 600, name_face),
            sub: font(s(12), 400, "Segoe UI"),
            ui: font(s(13), 400, "Segoe UI"),
            glyph: font(s(18), 400, glyph_face),
            glyph_small: font(s(11), 400, glyph_face),
            glyph_chip: font(s(14), 400, glyph_face),
            glyph_large: font(s(36), 400, glyph_face),
            mono: font(s(12), 400, "Consolas"),
        }
    }
    fn free(&self) {
        unsafe {
            DeleteObject(self.input);
            DeleteObject(self.name);
            DeleteObject(self.sub);
            DeleteObject(self.ui);
            DeleteObject(self.glyph);
            DeleteObject(self.glyph_small);
            DeleteObject(self.glyph_chip);
            DeleteObject(self.glyph_large);
            DeleteObject(self.mono);
        }
    }
}

struct App {
    hwnd: HWND,
    edit: HWND,
    dpi: u32,
    fonts: Fonts,
    light: bool,
    edit_brush: HBRUSH,
    items: Vec<Item>,
    sel: usize,
    /// Several rows chosen together (`sel` is one of them); empty when only `sel` is.
    picks: Picks,
    /// The selected row was chosen by hand, not just the first one of a new list.
    sel_by_hand: bool,
    /// The first row shown; part of a row when a touchpad or a finger stops there.
    top: f32,
    hover: Option<usize>,
    status: String,
    seq: u64,
    shown_seq: u64,
    jobs: Sender<Job>,
    slow_jobs: Sender<Job>,
    icons: HashMap<String, i32>,
    images: HIMAGELIST,
    query: String,
    tray_icon: HICON,
    taskbar_created: u32,
    /// A right-click menu (or what it runs) is up: losing focus to it
    /// doesn't hide the window.
    menu_up: bool,
    /// The preview pane is wanted (Ctrl+P; remembered).
    preview_on: bool,
    hotkey_mods: u32,
    hotkey_vk: u32,
    hotkey_label: String,
    /// What it shows now, and where previews are asked for.
    preview: Option<Preview>,
    previews: Sender<(u64, String, bool, i32)>,
    preview_seq: u64,
    /// The button under the mouse: the preview toggle or its close.
    hover_btn: Option<Btn>,
    /// The disk usage view is up: the folder shown (index form) and its total.
    usage: Option<(String, u64)>,
    /// Going up: the folder we came from, to select it again.
    usage_select: Option<String>,
    /// Disk usage navigation history (Alt+Left / Alt+Right).
    usage_back: Vec<String>,
    usage_fwd: Vec<String>,
    /// Active File Explorer folder (index form) captured when the window opened.
    explorer_dir: Option<String>,
    /// Setting the search box's text ourselves: not a search.
    quiet: bool,
    /// A key pressed before its results arrived, and the arrow keys pressed meanwhile.
    pending: Pending,
    pending_move: isize,
    /// The row clicked while older results were still shown.
    picked: Option<String>,
    /// What was in the box before disk usage took its place.
    typed: String,
    /// Where Alt+Left/Right led before the folder asked for, until it is shown.
    usage_hist: Option<(Vec<String>, Vec<String>)>,
    /// Messages that would change the rows under an open menu or question, kept until it closes.
    held: Vec<(u32, LPARAM)>,
    /// The folder last asked for in disk usage, until a search is.
    usage_asked: Option<String>,
    /// The result pressed last: a double-click opens it only if it is still under the mouse.
    pressed: String,
    /// The room windows have on this monitor.
    work: RECT,
    /// Where the window belongs: the left, width and top it was put at. Other sizes are placed from here.
    anchor: (i32, i32, i32),
    /// The scroll mark being dragged: where in it the mouse holds it.
    bar_drag: Option<i32>,
    touch: Option<Touch>,
    last_tap: Option<(Instant, String)>,
    /// The mouse is over the window.
    mouse_in: bool,
    /// Rows and buttons lighting up under the mouse, or fading after it.
    glows: Vec<(Lit, Glide)>,
    /// Programs removed lately that left folders behind.
    leftovers: Vec<Uninstalled>,
    /// The row just deleted, fading while the ones below close the gap.
    gone_row: Option<(Instant, usize, Item)>,
    /// The result just copied: since when its mark shows (or fades, when the last is true).
    copied: Option<(Instant, String, bool)>,
    /// The line under the search box: since when, while results are late.
    busy: Option<Instant>,
    /// The first index is still being built.
    indexing: bool,
    /// The disk usage map is wanted (Ctrl+M; remembered).
    map_on: bool,
    map_anim: Option<MapAnim>,
    /// The window coming in: when it started, and where it lands (top).
    show_anim: Option<(Instant, i32)>,
    /// The disk usage bars growing: since when.
    bars_anim: Option<Instant>,
    /// The preview fading in: since when.
    preview_anim: Option<Instant>,
    /// Where the selection and the list's first row are drawn (they glide to `sel`, `top`).
    sel_glide: Glide,
    top_glide: Glide,
    /// The window growing or shrinking to its contents: since when, from where, to where.
    win_t0: Option<Instant>,
    win_from: RECT,
    win_to: RECT,
    /// The preview pane sliding in: since when; and whether it showed at the last layout.
    pane_anim: Option<Instant>,
    pane_shown: bool,
    /// The disk usage list coming in from a side (-1: from the left, deeper; 1: from the right, up; 0: fading in).
    list_slide: Option<(Instant, i32)>,
    /// The side the next disk usage list comes from, set when it is asked for.
    usage_dir: i32,
    /// The window fading out: since when, and its opacity then.
    hide_anim: Option<(Instant, u8)>,
    /// A new list came in: draw it in place, without gliding from the old one.
    snap_list: bool,
    /// Saved top-left window position (`None` = centered on cursor monitor).
    window_pos: Option<(i32, i32)>,
    /// How wide (96 DPI) the window was when it was put there.
    window_w: Option<i32>,
    /// Drives told to be low on space, and what a click on the last notice opens (index form).
    low_told: Vec<char>,
    low_dir: String,
}

/// A finger on the results.
struct Touch {
    id: u32,
    x: i32,
    y: i32,
    /// The list's first row when it came down.
    top: f32,
    moved: bool,
    since: Instant,
}

/// What lights up under the mouse.
#[derive(Clone, Copy, PartialEq)]
enum Lit {
    Row(usize),
    Btn(Btn),
    Bar,
}

#[derive(Clone, Copy, PartialEq)]
enum Btn {
    /// In the search box: what takes the space (disk usage).
    Usage,
    /// In the search box: show or hide the preview.
    Toggle,
    /// On the preview pane: close it.
    Close,
    /// Under an empty search box: a ready-made search (index in CHIPS).
    Chip(usize),
    /// In the disk usage view: a clickable breadcrumb segment.
    Crumb(usize),
    /// In the disk usage view: show or hide the map.
    Map,
}

/// Ready-made searches, one click each: (label, query). They only fill
/// the box; the query language does the rest.
const CHIPS: &[(&str, &str, &str)] = &[
    ("صور هذا الأسبوع", "type:image mtime:<7d", "\u{E91B}"),
    ("مستندات هذا الأسبوع", "type:doc mtime:<7d", "\u{E8A5}"),
    ("ملفات كبيرة", "size:>1gb", "\u{EDA2}"),
    ("ملفات مكررة", "dupe:", "\u{E8C8}"),
    ("البرامج المثبتة", "app:", "\u{E71D}"),
];
/// A chip's glyph, and the room it takes (96 DPI).
const CHIP_GLYPH: i32 = 22;
/// The strip of CHIPS, under the search box (96 DPI).
const CHIPS_H: i32 = 40;

/// The chips show while the box is empty (and not in the disk usage view).
fn chips_shown() -> bool {
    let a = app();
    a.usage.is_none() && a.query.trim().is_empty() && a.items.iter().all(|it| it.history || it.leftover)
}

/// Where the results start: under the search box, and the chips or breadcrumbs if shown.
fn head() -> i32 {
    scale(HEAD) + if chips_shown() || app().usage.is_some() { scale(CHIPS_H) } else { 0 }
}

/// Breadcrumb segments for disk usage `dir` (index form): `(label, target_dir)`.
fn usage_crumbs(dir: &str) -> Vec<(String, String)> {
    let mut out = vec![("كل الأقراص".to_string(), "/".to_string())];
    if dir == "/" || dir.is_empty() {
        return out;
    }
    let mut acc = String::new();
    for part in dir.trim_start_matches('/').split('/').filter(|s| !s.is_empty()) {
        acc.push('/');
        acc.push_str(part);
        out.push((part.to_string(), acc.clone()));
    }
    out
}

/// The breadcrumb pills' rectangles (right to left), clipped from the middle if too wide.
fn crumb_rects() -> Vec<(RECT, String, String)> {
    let a = app();
    let Some((dir, _)) = &a.usage else { return Vec::new() };
    let all = usage_crumbs(dir);
    let mut rc: RECT = unsafe { std::mem::zeroed() };
    unsafe { GetClientRect(a.hwnd, &mut rc) };
    let max_right = rc.right - scale(12);
    let min_left = map_btn_rect().right + scale(12);
    let avail = (max_right - min_left).max(scale(120));
    let (top, bottom) = (scale(HEAD) + scale(4), scale(HEAD) + scale(CHIPS_H) - scale(6));
    let sep_w = scale(16);
    let mut widths = Vec::with_capacity(all.len());
    unsafe {
        let dc = GetDC(a.hwnd);
        let old = SelectObject(dc, a.fonts.ui);
        for (label, _) in &all {
            let t: Vec<u16> = label.encode_utf16().collect();
            let mut sz = SIZE { cx: 0, cy: 0 };
            GetTextExtentPoint32W(dc, t.as_ptr(), t.len() as i32, &mut sz);
            widths.push(sz.cx + scale(18));
        }
        SelectObject(dc, old);
        ReleaseDC(a.hwnd, dc);
    }
    // Always keep root (0) and the last segment; keep as many trailing segments as fit.
    let mut shown: Vec<usize> = (0..all.len()).collect();
    let total_w = |idxs: &[usize]| -> i32 { idxs.iter().map(|&i| widths[i]).sum::<i32>() + (idxs.len().saturating_sub(1) as i32) * sep_w };
    if total_w(&shown) > avail && all.len() > 2 {
        let mut tail = vec![all.len() - 1];
        let mut used = widths[0] + sep_w + widths[all.len() - 1];
        for i in (1..all.len() - 1).rev() {
            if used + sep_w + widths[i] <= avail {
                used += sep_w + widths[i];
                tail.push(i);
            } else {
                break;
            }
        }
        tail.reverse();
        shown = std::iter::once(0).chain(tail).collect();
    }
    let mut right = max_right;
    let mut out = Vec::with_capacity(shown.len());
    for i in shown {
        let wd = widths[i];
        let (label, target) = all[i].clone();
        out.push((RECT { left: (right - wd).max(min_left), top, right, bottom }, label, target));
        right -= wd + sep_w;
    }
    out
}

/// The chips' rectangles, right to left from the right edge (Arabic).
fn chip_rects() -> Vec<RECT> {
    let a = app();
    let mut rc: RECT = unsafe { std::mem::zeroed() };
    unsafe { GetClientRect(a.hwnd, &mut rc) };
    let mut right = rc.right - scale(12);
    let (top, bottom) = (scale(HEAD) + scale(2), scale(HEAD) + scale(CHIPS_H) - scale(8));
    let mut out = Vec::new();
    unsafe {
        let dc = GetDC(a.hwnd);
        let old = SelectObject(dc, a.fonts.ui);
        for (label, _, _) in CHIPS {
            let t: Vec<u16> = label.encode_utf16().collect();
            let mut sz = SIZE { cx: 0, cy: 0 };
            GetTextExtentPoint32W(dc, t.as_ptr(), t.len() as i32, &mut sz);
            let wd = sz.cx + scale(24 + CHIP_GLYPH);
            out.push(RECT { left: right - wd, top, right, bottom });
            right -= wd + scale(8);
        }
        SelectObject(dc, old);
        ReleaseDC(a.hwnd, dc);
    }
    out
}

/// Put chip `i`'s query in the box (it runs as typed).
fn apply_chip(i: usize) {
    let a = app();
    let q = CHIPS[i].1;
    let n = q.encode_utf16().count();
    unsafe {
        SetWindowTextW(a.edit, w(q).as_ptr());
        SendMessageW(a.edit, EM_SETSEL, n, n as isize);
    }
}

/// The preview button, at the right end of the search box.
fn toggle_rect() -> RECT {
    let mut rc: RECT = unsafe { std::mem::zeroed() };
    unsafe { GetClientRect(app().hwnd, &mut rc) };
    let (r, top, bottom) = (rc.right - scale(16), scale(14), scale(HEAD) - scale(14));
    RECT { left: r - (bottom - top), top, right: r, bottom }
}

/// The disk usage button, left of the preview button.
fn usage_rect() -> RECT {
    let t = toggle_rect();
    let w = t.right - t.left;
    RECT { left: t.left - w - scale(6), top: t.top, right: t.left - scale(6), bottom: t.bottom }
}

/// The close button, at the top corner of the preview pane.
fn close_rect() -> RECT {
    let mut rc: RECT = unsafe { std::mem::zeroed() };
    unsafe { GetClientRect(app().hwnd, &mut rc) };
    let (right, top) = (rc.right - scale(12), rc.bottom - scale(FOOT) - scale(84) - scale(3));
    RECT { left: right - scale(28), top, right, bottom: top + scale(28) }
}

/// The map button, at the left end of the breadcrumbs' strip (it shows only while a map would fit).
fn map_btn_rect() -> RECT {
    let a = app();
    let (top, bottom) = (scale(HEAD) + scale(4), scale(HEAD) + scale(CHIPS_H) - scale(6));
    if !map_fits() {
        return RECT { left: 0, top, right: 0, bottom };
    }
    let w = unsafe {
        let dc = GetDC(a.hwnd);
        let w = text_w(dc, a.fonts.ui, MAP_LABEL) + scale(24 + CHIP_GLYPH);
        ReleaseDC(a.hwnd, dc);
        w
    };
    RECT { left: scale(12), top, right: scale(12) + w, bottom }
}

fn inside(r: &RECT, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

/// The button at a client point, if one is shown there.
fn btn_at(x: i32, y: i32) -> Option<Btn> {
    if inside(&toggle_rect(), x, y) {
        Some(Btn::Toggle)
    } else if inside(&usage_rect(), x, y) {
        Some(Btn::Usage)
    } else if pane() == Pane::Preview && inside(&close_rect(), x, y) {
        Some(Btn::Close)
    } else if chips_shown() && y < head() {
        chip_rects().iter().position(|r| inside(r, x, y)).map(Btn::Chip)
    } else if app().usage.is_some() && inside(&map_btn_rect(), x, y) {
        Some(Btn::Map)
    } else if app().usage.is_some() && y >= scale(HEAD) && y < head() {
        crumb_rects().iter().position(|(r, _, _)| inside(r, x, y)).map(Btn::Crumb)
    } else {
        None
    }
}

static APP: AtomicPtr<App> = AtomicPtr::new(std::ptr::null_mut());
/// The newest search asked for: the worker skips older ones.
static LATEST: AtomicU64 = AtomicU64::new(0);

fn app() -> &'static mut App {
    // Safety: set once before the message loop; only the UI thread uses it.
    unsafe { &mut *APP.load(Ordering::Relaxed) }
}

fn scale(v: i32) -> i32 {
    v * app().dpi as i32 / 96
}

// Layout, at 96 DPI.
const WIDTH: i32 = 720;
/// The preview pane, right of the results.
const PREVIEW_W: i32 = 360;
/// Rows of height the list keeps while the preview shows (room for it).
const PREVIEW_ROWS: i32 = 7;
const HEAD: i32 = 60;
const ROW: i32 = 50;
const HIST_ROW: i32 = 38;
/// The empty state's height ("no results").
const EMPTY_H: i32 = 110;
const FOOT: i32 = 30;
const PAD: i32 = 10;
/// The least room left between the window and the screen's edges.
const EDGE: i32 = 8;
/// Corners: one radius for boxes, rows and buttons (as a diameter, 96 DPI);
/// chips, tags and bars are pills.
const R: i32 = 12;
const PILL: i32 = i32::MAX;

fn data_dir() -> PathBuf {
    qasd::default_dir(&sys::home())
}

/// qasd.exe next to this exe: it runs the daemon.
fn daemon_exe() -> PathBuf {
    std::env::current_exe().map(|p| p.with_file_name("qasd.exe")).unwrap_or_else(|_| PathBuf::from("qasd.exe"))
}

fn worker(jobs: Receiver<Job>, hwnd: usize) {
    // Listing the apps takes a while: on a thread of its own, while searches use the last list.
    let apps = Arc::new(Mutex::new(Vec::new()));
    let mut apps_at: Option<Instant> = None;
    let (list_apps, asked) = std::sync::mpsc::channel::<()>();
    let shared = apps.clone();
    std::thread::spawn(move || {
        while asked.recv().is_ok() {
            let list = qasd::apps::list();
            let first = std::mem::replace(&mut *shared.lock().unwrap(), list).is_empty();
            if first {
                unsafe { PostMessageW(hwnd as HWND, WM_APPS, 0, 0) };
            }
        }
    });
    let (mut progs, mut progs_at): (Vec<qasd::programs::Program>, Option<Instant>) = (Vec::new(), None);
    let mut conn: Option<(Conn, BufReader<Conn>)> = None;
    let mut ask = |req: &Value| -> Result<Value, String> {
        for attempt in 0..2 {
            if conn.is_none() {
                let c = qasd::pipe::connect_or_start(&data_dir(), &daemon_exe()).map_err(|e| format!("تعذّر تشغيل الخدمة: {e}"))?;
                let r = c.try_clone().map_err(|e| e.to_string())?;
                conn = Some((c, BufReader::new(r)));
            }
            let (c, r) = conn.as_mut().unwrap();
            let mut line = String::new();
            let ok = c.write_all(format!("{req}\n").as_bytes()).is_ok() && r.read_line(&mut line).is_ok_and(|n| n > 0);
            if ok {
                return serde_json::from_str(&line).map_err(|e| e.to_string());
            }
            conn = None;
            if attempt == 1 {
                return Err("انقطع الاتصال بالخدمة".into());
            }
        }
        unreachable!()
    };
    while let Ok(job) = jobs.recv() {
        match job {
            Job::Warm => {
                let _ = list_apps.send(());
                apps_at = Some(Instant::now());
                let _ = ask(&json!({"op": "status"}));
            }
            Job::Opened(p) => {
                let _ = ask(&json!({"op": "open", "path": p}));
            }
            Job::Rebuild => {
                let _ = ask(&json!({"op": "rebuild"}));
            }
            Job::Usage(seq, path) => {
                if seq < LATEST.load(Ordering::Relaxed) {
                    continue;
                }
                let t = Instant::now();
                let mut a = Answer { seq, items: Vec::new(), error: None, took: Duration::ZERO, usage: None, indexing: false };
                match ask(&json!({"op": "usage", "path": path, "limit": 2000})) {
                    Ok(v) if v["ok"] == true => {
                        let dir = v["path"].as_str().unwrap_or("/").to_string();
                        let total = v["total"].as_u64().unwrap_or(0);
                        for i in v["items"].as_array().into_iter().flatten() {
                            let name = i["name"].as_str().unwrap_or("");
                            let child = if dir == "/" { format!("/{name}") } else { format!("{dir}/{name}") };
                            let mut it = item(&child, i["kind"] == "dir");
                            it.size = i["size"].as_u64();
                            it.mtime = i["mtime"].as_u64().unwrap_or(0) as u32;
                            it.share = if total > 0 { it.size.unwrap_or(0) as f32 / total as f32 } else { 0.0 };
                            a.items.push(it);
                        }
                        a.usage = Some((dir, total));
                    }
                    // A folder it does not know: is there no index at all yet, or just not this folder?
                    Ok(_) => match ask(&json!({"op": "status"})) {
                        Ok(v) if v["ok"] == true => a.error = Some(format!("هذا المجلد ليس في الفهرس: {}", ltr(&sys::display(path.as_bytes())))),
                        Ok(v) => {
                            a.error = Some(v["error"].as_str().unwrap_or("error").to_string());
                            a.indexing = true;
                        }
                        Err(e) => a.error = Some(e),
                    },
                    Err(e) => a.error = Some(e),
                }
                a.took = t.elapsed();
                let p = Box::into_raw(Box::new(a));
                if unsafe { PostMessageW(hwnd as HWND, WM_RESULTS, 0, p as isize) } == 0 {
                    drop(unsafe { Box::from_raw(p) });
                }
            }
            Job::Search(seq, q) => {
                if seq < LATEST.load(Ordering::Relaxed) {
                    continue;
                }
                let t = Instant::now();
                let mut a = Answer { seq, items: Vec::new(), error: None, took: Duration::ZERO, usage: None, indexing: false };
                if let Some(rest) = programs_query(&q) {
                    // Re-read after a few seconds: one may have just been removed.
                    if progs_at.is_none_or(|t: Instant| t.elapsed() > Duration::from_secs(5)) {
                        progs = qasd::programs::list();
                        progs_at = Some(Instant::now());
                    }
                    a.items = program_items(&progs, rest);
                } else if !q.trim().is_empty() {
                    // shortcut: re-listed at most once a minute; an app installed just now shows within a minute.
                    if !slow(&q) && apps_at.is_none_or(|t| t.elapsed() > Duration::from_secs(60)) {
                        let _ = list_apps.send(());
                        apps_at = Some(Instant::now());
                    }
                    match ask(&json!({"q": q, "limit": LIMIT, "boost": true, "cwd": sys::home()})) {
                        Ok(v) if v["ok"] == true => {
                            let found = app_items(&apps.lock().unwrap(), &q);
                            let mut files = items(&v);
                            // An app's own Start menu shortcut would show twice.
                            files.retain(|f| {
                                !(f.name.to_lowercase().ends_with(".lnk")
                                    && found.iter().any(|x| f.name[..f.name.len() - 4].eq_ignore_ascii_case(&x.name)))
                            });
                            a.items = assemble(calc_item(&q), found, files, setting_items(&q), &q);
                        }
                        Ok(v) => {
                            let e = v["error"].as_str().unwrap_or("error").to_string();
                            a.indexing = e.starts_with("indexing"); // (other errors may quote what was typed)
                            a.error = Some(e);
                            a.items = calc_item(&q).into_iter().chain(setting_items(&q)).collect();
                        }
                        Err(e) => {
                            a.error = Some(e);
                            a.items = calc_item(&q).into_iter().chain(setting_items(&q)).collect();
                        }
                    }
                }
                a.took = t.elapsed();
                let p = Box::into_raw(Box::new(a));
                if unsafe { PostMessageW(hwnd as HWND, WM_RESULTS, 0, p as isize) } == 0 {
                    drop(unsafe { Box::from_raw(p) });
                }
            }
        }
    }
}

fn item(path: &str, is_dir: bool) -> Item {
    let path = sys::display(path.as_bytes());
    let cut = path.rfind('\\').map_or(0, |i| i + 1);
    let (dir, name) = (path[..cut.saturating_sub(1).max(if cut == 3 { 3 } else { 0 })].to_string(), path[cut..].to_string());
    let dir = if dir.is_empty() { path[..cut].to_string() } else { dir };
    let cache = qasd::clean::is_cache(&path);
    Item {
        name: if name.is_empty() { path.clone() } else { name },
        dir,
        path,
        is_dir,
        size: None,
        mtime: 0,
        history: false,
        share: 0.0,
        share_from: 0.0,
        app: false,
        cache,
        program: None,
        calc: false,
        setting: None,
        leftover: false,
    }
}

/// `app: words`: the installed programs (the words narrow them).
fn programs_query(q: &str) -> Option<&str> {
    let t = q.trim_start();
    (t.len() >= 4 && t[..4].eq_ignore_ascii_case("app:")).then(|| t[4..].trim())
}

/// The installed programs `q` finds (all of them for no words), best first.
fn program_items(progs: &[qasd::programs::Program], q: &str) -> Vec<Item> {
    let names: Vec<&str> = progs.iter().map(|p| p.name.as_str()).collect();
    let order: Vec<usize> = if q.is_empty() { (0..progs.len()).collect() } else { qasd::apps::rank(&names, q) };
    order
        .into_iter()
        .map(|i| {
            let p = &progs[i];
            let dir = [p.publisher.as_str(), p.version.as_str()].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join("  ·  ");
            let path = p.icon.clone().or_else(|| p.location.clone()).unwrap_or_default();
            Item {
                path,
                name: p.name.clone(),
                dir,
                is_dir: false,
                size: p.size,
                mtime: 0,
                history: false,
                share: 0.0,
                share_from: 0.0,
                app: false,
                cache: false,
                program: Some(Box::new(p.clone())),
                calc: false,
                setting: None,
                leftover: false,
            }
        })
        .collect()
}

/// The apps whose names `q` finds, best first (at most 4).
fn app_items(apps: &[qasd::apps::App], q: &str) -> Vec<Item> {
    qasd::apps::find(apps, q, 4)
        .into_iter()
        .map(|x| Item {
            path: x.target(),
            name: x.name.clone(),
            dir: "تطبيق".into(),
            is_dir: false,
            size: None,
            mtime: 0,
            history: false,
            share: 0.0,
            share_from: 0.0,
            app: true,
            cache: false,
            program: None,
            calc: false,
            setting: None,
            leftover: false,
        })
        .collect()
}

/// The calculator's row: the formatted result, first in the list.
fn calc_item(q: &str) -> Option<Item> {
    let text = qasd::calc::result(q)?;
    Some(Item {
        path: text.clone(),
        name: text,
        dir: "نتيجة حسابية — Enter ينسخها".into(),
        is_dir: false,
        size: None,
        mtime: 0,
        history: false,
        share: 0.0,
        share_from: 0.0,
        app: false,
        cache: false,
        program: None,
        calc: true,
        setting: None,
        leftover: false,
    })
}

fn is_arabic(s: &str) -> bool {
    s.chars().any(|c| matches!(c as u32, 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF))
}

/// The matching Settings pages (at most two), labelled in the query's script.
fn setting_items(q: &str) -> Vec<Item> {
    let arabic = is_arabic(q);
    qasd::settings::general(q)
        .into_iter()
        .map(|s| Item {
            path: s.uri.to_string(),
            name: s.label(arabic).to_string(),
            dir: if arabic { format!("إعداد Windows  ·  {}", s.en) } else { format!("Windows Settings  ·  {}", s.ar) },
            is_dir: false,
            size: None,
            mtime: 0,
            history: false,
            share: 0.0,
            share_from: 0.0,
            app: false,
            cache: false,
            program: None,
            calc: false,
            setting: Some(s),
            leftover: false,
        })
        .collect()
}

/// Paths in the daemon's frecency file: the files you opened lately, which
/// Settings rows must stay below.
fn frecency_paths() -> HashSet<Vec<u8>> {
    let text = std::fs::read(data_dir().join("frecency")).unwrap_or_default();
    text.split(|&b| b == b'\n')
        .filter_map(|line| {
            let mut f = line.splitn(3, |&b| b == b'\t');
            let (Some(_score), Some(_time), Some(p)) = (f.next(), f.next(), f.next()) else { return None };
            Some(if p.first() == Some(&b'"') { serde_json::from_slice::<String>(p).ok()?.into_bytes() } else { p.to_vec() })
        })
        .collect()
}

/// A file whose own name is exactly what was typed outranks Settings too.
fn exact_file(it: &Item, q: &str) -> bool {
    let q = q.trim();
    if q.is_empty() || q.contains(':') || q.starts_with('=') {
        return false;
    }
    let q = q.to_lowercase();
    let name = it.name.to_lowercase();
    name == q || name.rsplit_once('.').is_some_and(|(stem, _)| stem == q)
}

/// The result list: calculator first, then apps, then the files the daemon
/// ranked (frequent ones and exact names ahead of Settings), then at most
/// two Settings pages, then the rest of the files. So typing a file name is
/// never hijacked by a Settings page.
fn assemble(calc: Option<Item>, apps: Vec<Item>, files: Vec<Item>, settings: Vec<Item>, q: &str) -> Vec<Item> {
    let mut out = Vec::with_capacity(apps.len() + files.len() + settings.len() + 1);
    out.extend(calc);
    out.extend(apps);
    if settings.is_empty() {
        out.extend(files);
        return out;
    }
    let frequent = frecency_paths();
    let mut rest = Vec::with_capacity(files.len());
    for f in files {
        if exact_file(&f, q) || frequent.contains(&sys::from_user(&f.path)) {
            out.push(f);
        } else {
            rest.push(f);
        }
    }
    out.extend(settings);
    out.extend(rest);
    out
}

fn items(v: &Value) -> Vec<Item> {
    let mut out = Vec::new();
    for h in v["hits"].as_array().into_iter().flatten() {
        let mut it = item(h["path"].as_str().unwrap_or(""), h["kind"] == "dir");
        it.size = h["size"].as_u64();
        it.mtime = h["mtime"].as_u64().unwrap_or(0) as u32;
        out.push(it);
    }
    out.truncate(2000);
    out
}

/// "1.4 MB": bytes for people, Western digits.
fn human_size(n: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let (mut v, mut u) = (n as f64, 0);
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 {
        format!("{n} B")
    } else if v < 10.0 {
        format!("{v:.1} {}", UNITS[u])
    } else {
        format!("{v:.0} {}", UNITS[u])
    }
}

/// "2026-10-14 23:05" in local time, Western digits.
fn local_time(secs: u32) -> String {
    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    if secs == 0 {
        return String::new();
    }
    let t = (secs as u64 + 11_644_473_600) * 10_000_000;
    let ft = FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 };
    let (mut utc, mut local): (SYSTEMTIME, SYSTEMTIME) = unsafe { (std::mem::zeroed(), std::mem::zeroed()) };
    unsafe {
        if FileTimeToSystemTime(&ft, &mut utc) == 0 || SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) == 0 {
            return String::new();
        }
    }
    format!("{:04}-{:02}-{:02} {:02}:{:02}", local.wYear, local.wMonth, local.wDay, local.wHour, local.wMinute)
}

/// Searches you acted on (opened, copied, dragged a result of), newest
/// first, kept in history.txt next to the index.
mod history {
    const MAX: usize = 30;

    fn file() -> std::path::PathBuf {
        super::data_dir().join("history.txt")
    }

    pub fn load() -> Vec<String> {
        std::fs::read_to_string(file())
            .map(|s| s.lines().filter(|l| !l.trim().is_empty()).take(MAX).map(str::to_string).collect())
            .unwrap_or_default()
    }

    fn save(v: &[String]) {
        let _ = std::fs::create_dir_all(super::data_dir());
        let _ = std::fs::write(file(), v.join("\n") + "\n");
    }

    pub fn remember(q: &str) {
        let q = q.trim();
        if q.is_empty() {
            return;
        }
        let mut v = load();
        v.retain(|x| x != q);
        v.insert(0, q.to_string());
        v.truncate(MAX);
        save(&v);
    }

    pub fn forget(q: &str) {
        let mut v = load();
        v.retain(|x| x != q);
        save(&v);
    }
}

/// The preview pane's content for one file, made on the preview thread.
struct Preview {
    seq: u64,
    path: String,
    /// A thumbnail or big icon (32-bit, premultiplied alpha), or null.
    bitmap: HBITMAP,
    /// A text file's first lines.
    text: Option<Vec<String>>,
    /// "Text Document", "JPEG image"...: Explorer's type name.
    kind: String,
}

/// The newest preview asked for: the preview thread skips older ones.
static LATEST_PREVIEW: AtomicU64 = AtomicU64::new(0);

/// Extensions read as text, whatever their contents look like.
const TEXT_EXTS: &[&str] = &[
    "txt",
    "md",
    "markdown",
    "rs",
    "py",
    "js",
    "mjs",
    "cjs",
    "ts",
    "tsx",
    "jsx",
    "json",
    "jsonc",
    "toml",
    "yaml",
    "yml",
    "xml",
    "html",
    "htm",
    "css",
    "scss",
    "less",
    "c",
    "h",
    "cc",
    "cpp",
    "hpp",
    "cs",
    "java",
    "kt",
    "go",
    "rb",
    "php",
    "sh",
    "bash",
    "ps1",
    "psm1",
    "bat",
    "cmd",
    "ini",
    "cfg",
    "conf",
    "log",
    "csv",
    "tsv",
    "sql",
    "swift",
    "lua",
    "r",
    "m",
    "vue",
    "svelte",
    "dart",
    "gradle",
    "properties",
    "env",
    "gitignore",
    "editorconfig",
    "srt",
    "vtt",
    "tex",
    "rst",
    "lock",
    "svg",
];

/// Make the preview of `path` (a Windows path) at about `px` pixels wide.
fn make_preview(seq: u64, path: &str, is_dir: bool, px: i32) -> Preview {
    use windows::Win32::Foundation::SIZE;
    use windows::Win32::UI::Shell::{IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_ICONONLY, SIIGBF_RESIZETOFIT, SIIGBF_THUMBNAILONLY};
    let mut p = Preview { seq, path: path.to_string(), bitmap: std::ptr::null_mut(), text: None, kind: String::new() };
    let wpath = w(path);
    // Explorer's type name.
    let mut fi: SHFILEINFOW = unsafe { std::mem::zeroed() };
    if unsafe { SHGetFileInfoW(wpath.as_ptr(), 0, &mut fi, size_of::<SHFILEINFOW>() as u32, SHGFI_TYPENAME) } != 0 {
        let n = fi.szTypeName.iter().position(|&c| c == 0).unwrap_or(0);
        p.kind = String::from_utf16_lossy(&fi.szTypeName[..n]);
    }
    let attrs = unsafe { windows_sys::Win32::Storage::FileSystem::GetFileAttributesW(wpath.as_ptr()) };
    // A OneDrive file only in the cloud: never download it to preview it.
    let online_only = attrs != u32::MAX && attrs & (0x0040_0000 | 0x0000_1000) != 0;
    let ext = path.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
    if !is_dir && !online_only && TEXT_EXTS.contains(&ext.as_str()) {
        p.text = read_text(path);
        if p.text.is_some() {
            return p;
        }
    }
    unsafe {
        if let Ok(f) = SHCreateItemFromParsingName::<_, _, IShellItemImageFactory>(windows::core::PCWSTR(wpath.as_ptr()), None) {
            let size = SIZE { cx: px, cy: px };
            // The thumbnail itself, at the size it has if smaller: asked
            // "thumbnail or icon" for more pixels than an image has, the
            // shell gives the file type's icon instead. No thumbnail (or a
            // cloud-only file): the big icon.
            let thumb = if online_only { None } else { f.GetImage(size, SIIGBF_THUMBNAILONLY).ok() };
            if let Some(b) = thumb.or_else(|| f.GetImage(size, SIIGBF_ICONONLY).ok()).or_else(|| f.GetImage(size, SIIGBF_RESIZETOFIT).ok()) {
                p.bitmap = b.0 as HBITMAP;
            }
        }
    }
    p
}

/// The first lines of a text file (UTF-8, or UTF-16 with its mark), if it
/// reads as text. Opened without recalling cloud files.
fn read_text(path: &str) -> Option<Vec<String>> {
    use std::io::Read;
    let mut f = qasd::sys::open_regular(&sys::from_user(path))?;
    let mut buf = vec![0u8; 16 * 1024];
    let n = f.read(&mut buf).ok()?;
    buf.truncate(n);
    let text = if buf.starts_with(&[0xFF, 0xFE]) {
        let w: Vec<u16> = buf[2..].chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        String::from_utf16_lossy(&w)
    } else {
        if buf.contains(&0) {
            return None;
        }
        String::from_utf8_lossy(buf.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&buf)).into_owned()
    };
    Some(text.lines().take(80).map(|l| l.replace('\t', "    ").chars().take(240).collect()).collect())
}

fn preview_thread(rx: Receiver<(u64, String, bool, i32)>, hwnd: usize) {
    // Thumbnail providers are COM objects.
    let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    while let Ok((seq, path, is_dir, px)) = rx.recv() {
        // Arrow keys held down: only the last one matters.
        if seq < LATEST_PREVIEW.load(Ordering::Relaxed) {
            continue;
        }
        let p = Box::into_raw(Box::new(make_preview(seq, &path, is_dir, px)));
        if unsafe { PostMessageW(hwnd as HWND, WM_PREVIEW, 0, p as isize) } == 0 {
            let p = unsafe { Box::from_raw(p) };
            if !p.bitmap.is_null() {
                unsafe { DeleteObject(p.bitmap) };
            }
        }
    }
}

/// The history as rows, for an empty search box.
fn history_items() -> Vec<Item> {
    history::load()
        .into_iter()
        .map(|q| Item {
            path: String::new(),
            name: q,
            dir: String::new(),
            is_dir: false,
            size: None,
            mtime: 0,
            history: true,
            share: 0.0,
            share_from: 0.0,
            app: false,
            cache: false,
            program: None,
            calc: false,
            setting: None,
            leftover: false,
        })
        .collect()
}

/// `n` and its noun: 3 to 10 take the plural, 11 to 99 `many`, whole hundreds (and 1 or 2 over) `whole`.
fn counted(n: u64, plural: &str, many: &str, whole: &str) -> String {
    let noun = match n % 100 {
        3..=10 => plural,
        11..=99 => many,
        _ => whole,
    };
    format!("{n} {noun}")
}

/// "3 نتائج": Arabic counted nouns, Western digits.
fn results_ar(n: usize) -> String {
    match n {
        0 => "لا نتائج".into(),
        1 => "نتيجة واحدة".into(),
        2 => "نتيجتان".into(),
        _ => counted(n as u64, "نتائج", "نتيجة", "نتيجة"),
    }
}

fn edit_text(edit: HWND) -> String {
    let n = unsafe { GetWindowTextLengthW(edit) } as usize;
    let mut b = vec![0u16; n + 1];
    let got = unsafe { GetWindowTextW(edit, b.as_mut_ptr(), b.len() as i32) } as usize;
    String::from_utf16_lossy(&b[..got])
}

/// A row's height (96 DPI): past searches are one line, so shorter.
fn row_h() -> i32 {
    if app().items.iter().any(|it| it.history) { HIST_ROW } else { ROW }
}

/// The empty state: something was searched and nothing came back.
fn nothing_found() -> bool {
    let a = app();
    a.items.is_empty() && a.usage.is_none() && !a.query.trim().is_empty()
}

/// Rows of `row` height that fit under `head` on a screen `screen` high (all at 96 DPI), at most MAX_ROWS.
fn fit_rows(screen: i32, head: i32, row: i32) -> i32 {
    ((screen - head - FOOT - PAD - 2 * EDGE) / row).clamp(2, MAX_ROWS as i32)
}

/// The room this monitor has, at 96 DPI.
fn work_size() -> (i32, i32) {
    let a = app();
    let f = |v: i32| v * 96 / a.dpi as i32;
    (f(a.work.right - a.work.left), f(a.work.bottom - a.work.top))
}

/// How many rows show at once.
fn max_rows() -> usize {
    fit_rows(work_size().1, head() * 96 / app().dpi as i32, row_h()) as usize
}

fn rows_shown() -> usize {
    app().items.len().min(max_rows())
}

/// The list's last scroll position.
fn max_top() -> f32 {
    app().items.len().saturating_sub(max_rows()) as f32
}

/// What stands beside the results. One thing at a time: in the disk usage view the map
/// takes the preview's place, so the window never needs room for both.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Pane {
    None,
    Preview,
    Map,
}

/// The widths of the results and of what stands beside them on a screen `avail` wide (96 DPI).
/// Where both don't fit, the results take it all.
fn columns(avail: i32, side: Pane) -> (i32, i32) {
    let avail = avail - 2 * EDGE;
    let both = (WIDTH + PREVIEW_W).min(avail);
    match side {
        Pane::None => (WIDTH.min(avail), 0),
        _ if both < 800 => (WIDTH.min(avail), 0),
        Pane::Preview => {
            let side = (both - WIDTH).clamp(260, PREVIEW_W);
            (both - side, side)
        }
        Pane::Map => (both - both * 4 / 9, both * 4 / 9),
    }
}

fn map_fits() -> bool {
    columns(work_size().0, Pane::Map).1 > 0
}

/// What the window makes room for: it depends on the view, never on the selected row,
/// so the window keeps its width while you type and move.
fn side() -> Pane {
    let a = app();
    let want = if a.usage.is_some() && a.map_on && map_fits() {
        Pane::Map
    } else if a.preview_on {
        Pane::Preview
    } else {
        Pane::None
    };
    if columns(work_size().0, want).1 > 0 { want } else { Pane::None }
}

/// What shows beside the results now (nothing while there are none).
fn pane() -> Pane {
    if app().items.is_empty() { Pane::None } else { side() }
}

/// The results' width when something stands beside them.
fn list_w() -> i32 {
    scale(columns(work_size().0, side()).0)
}

fn side_w() -> i32 {
    scale(columns(work_size().0, side()).1)
}

/// The selected result has a file (or an icon) to preview.
fn has_preview(it: &Item) -> bool {
    !it.history && !it.calc && it.setting.is_none() && !it.leftover
}

fn total_width() -> i32 {
    list_w() + side_w()
}

fn window_height() -> i32 {
    let rows = rows_shown() as i32;
    let body = if rows > 0 {
        let full = fit_rows(work_size().1, head() * 96 / app().dpi as i32, ROW);
        let least = match pane() {
            Pane::None => 0,
            Pane::Preview => full.min(PREVIEW_ROWS) * ROW,
            Pane::Map => full * ROW,
        };
        (rows * row_h()).max(least) + PAD
    } else if nothing_found() {
        EMPTY_H
    } else {
        0
    };
    head() + scale(body + if has_foot() { FOOT } else { 0 })
}

/// How many results are chosen together, and their size.
fn picks_status() -> String {
    let a = app();
    let paths = picked_paths();
    // (what is in a chosen folder is already counted in it)
    let rows: Vec<&Item> = a.picks.rows().filter_map(|i| a.items.get(i)).collect();
    let bytes: u64 = qasd::picks::outermost(&paths).into_iter().filter_map(|i| rows[i].size).sum();
    let count = format!("اختير {}", items_ar(paths.len()));
    if bytes == 0 { count } else { format!("{count}  ·  {}", ltr(&human_size(bytes))) }
}

/// The footer shows with results, a search, or something to say.
fn has_foot() -> bool {
    let a = app();
    !(a.query.trim().is_empty() && a.items.is_empty() && a.status.is_empty())
}

fn clamp_to_work(x: i32, y: i32, w: i32, h: i32, wr: RECT) -> (i32, i32) {
    let max_x = (wr.right - w).max(wr.left);
    let max_y = (wr.bottom - h).max(wr.top);
    (x.clamp(wr.left, max_x), y.clamp(wr.top, max_y))
}

/// Where a window `w` by `h` goes, for the place (left, width, top) it belongs to: around the same
/// middle, inside `wr`. The place itself never moves, so the same size always lands on the same spot.
fn place_at((left, width, top): (i32, i32, i32), w: i32, h: i32, wr: RECT) -> (i32, i32) {
    clamp_to_work(left + (width - w) / 2, top, w, h, wr)
}

/// The place of a window that was not put anywhere: centered, a quarter down.
fn centered(wr: RECT) -> (i32, i32, i32) {
    let wd = total_width();
    (wr.left + (wr.right - wr.left - wd) / 2, wd, wr.top + (wr.bottom - wr.top) / 4)
}

/// Remember where the window was put (`pos`, with its width now), or forget it.
fn save_window_pos(pos: Option<(i32, i32)>) {
    let a = app();
    a.window_pos = pos;
    a.window_w = pos.map(|_| total_width() * 96 / a.dpi as i32);
    let mut cfg = qasd::config::Config::load();
    cfg.window_pos = pos;
    cfg.window_w = a.window_w;
    let _ = cfg.save();
}

fn reset_window_pos() {
    save_window_pos(None);
    let a = app();
    a.win_t0 = None;
    if unsafe { IsWindowVisible(a.hwnd) } == 0 {
        return;
    }
    a.work = work_area(unsafe { MonitorFromWindow(a.hwnd, MONITOR_DEFAULTTONEAREST) });
    a.anchor = centered(a.work);
    layout();
}

/// Size the window to its contents, around the place it belongs to.
fn layout() {
    let a = app();
    let mut r: RECT = unsafe { std::mem::zeroed() };
    unsafe { GetWindowRect(a.hwnd, &mut r) };
    a.work = work_area(unsafe { MonitorFromWindow(a.hwnd, MONITOR_DEFAULTTONEAREST) });
    let (wd, h) = (total_width(), window_height());
    let (x, y) = place_at(a.anchor, wd, h, a.work);
    let to = RECT { left: x, top: y, right: x + wd, bottom: y + h };
    let visible = unsafe { IsWindowVisible(a.hwnd) } != 0;
    let same = |p: &RECT, q: &RECT| (p.left, p.top, p.right, p.bottom) == (q.left, q.top, q.right, q.bottom);
    // (while the window is coming in, anim_tick places the top)
    let coming = a.show_anim.is_some();
    if let Some((_, top)) = &mut a.show_anim {
        *top = y;
    }
    if a.win_t0.is_some() && same(&to, &a.win_to) {
        // already on its way there
    } else if visible && !same(&to, &RECT { top: if coming { y } else { r.top }, bottom: if coming { y + r.bottom - r.top } else { r.bottom }, ..r })
    {
        // A new size glides from the one drawn now (anim_tick moves the window and the box).
        a.win_from = r;
        a.win_to = to;
        a.win_t0 = Some(Instant::now());
        anim_start();
    } else {
        a.win_t0 = None;
        let y = if coming { r.top } else { y };
        unsafe { SetWindowPos(a.hwnd, std::ptr::null_mut(), x, y, wd, h, SWP_NOZORDER | SWP_NOACTIVATE) };
        place_edit(wd);
    }
    // What stands beside the results slides in from its side.
    let pv = pane() != Pane::None;
    if pv && !a.pane_shown && visible {
        a.pane_anim = Some(Instant::now());
        anim_start();
    }
    a.pane_shown = pv;
    unsafe { InvalidateRect(a.hwnd, std::ptr::null(), 0) };
}

/// The search box across a window `wd` wide (room at the right for the buttons).
fn place_edit(wd: i32) {
    let a = app();
    let eh = scale(30);
    unsafe { MoveWindow(a.edit, scale(52), (scale(HEAD) - eh) / 2, wd - scale(52) - scale(110), eh, 1) };
}

/// Ask for the selected file's preview, unless it is shown already.
fn request_preview() {
    let a = app();
    let Some(it) = a.items.get(a.sel).filter(|it| pane() == Pane::Preview && has_preview(it)) else { return };
    if a.preview.as_ref().is_some_and(|p| p.path == it.path) {
        return;
    }
    a.preview_seq += 1;
    LATEST_PREVIEW.store(a.preview_seq, Ordering::Relaxed);
    let _ = a.previews.send((a.preview_seq, it.path.clone(), it.is_dir, side_w() - scale(40)));
}

fn on_preview(p: Box<Preview>) {
    let a = app();
    if p.seq != a.preview_seq {
        if !p.bitmap.is_null() {
            unsafe { DeleteObject(p.bitmap) };
        }
        return;
    }
    if let Some(old) = a.preview.take()
        && !old.bitmap.is_null()
    {
        unsafe { DeleteObject(old.bitmap) };
    }
    if !p.bitmap.is_null() || p.text.is_some() {
        a.preview_anim = Some(Instant::now());
        anim_start();
    }
    a.preview = Some(*p);
    unsafe { InvalidateRect(a.hwnd, std::ptr::null(), 0) };
}

fn toggle_preview() {
    let a = app();
    if !room_for(Pane::Preview) {
        return;
    }
    if pane() == Pane::Map {
        // The map is in its place: swap them.
        a.map_on = false;
        a.preview_on = true;
    } else {
        a.preview_on = !a.preview_on;
    }
    save_panes();
}

/// Is this screen wide enough for `what`? If not, say so rather than do nothing.
fn room_for(what: Pane) -> bool {
    let a = app();
    let fits = columns(work_size().0, what).1 > 0;
    if !fits {
        a.status = "الشاشة أضيق من أن تتسع لها بجانب النتائج".into();
        layout();
    }
    fits
}

/// Show or hide the disk usage map.
fn toggle_map() {
    let a = app();
    if !room_for(Pane::Map) {
        return;
    }
    a.map_on = !a.map_on;
    a.pane_anim = (side() != Pane::None).then(Instant::now);
    save_panes();
}

fn save_panes() {
    let a = app();
    let mut cfg = qasd::config::Config::load();
    cfg.preview = a.preview_on;
    cfg.map = a.map_on;
    let _ = cfg.save();
    a.map_anim = None;
    layout();
    anim_start();
    request_preview();
}

fn set_fonts(dpi: u32) {
    let a = app();
    let dpi = test_dpi().unwrap_or(dpi);
    if a.dpi == dpi && !a.fonts.input.is_null() {
        return;
    }
    a.fonts.free();
    a.dpi = dpi;
    a.fonts = Fonts::new(dpi);
    unsafe { SendMessageW(a.edit, WM_SETFONT, a.fonts.input as usize, 1) };
}

/// Decode a `file:///...` URL from Explorer into a Windows filesystem path.
fn decode_file_url(url: &str) -> Option<String> {
    let rest = url.strip_prefix("file:///")?;
    let mut bytes = Vec::with_capacity(rest.len());
    let s = rest.as_bytes();
    let mut i = 0;
    while i < s.len() {
        if s[i] == b'%' && i + 2 < s.len() {
            let hi = (s[i + 1] as char).to_digit(16);
            let lo = (s[i + 2] as char).to_digit(16);
            if let (Some(h), Some(l)) = (hi, lo) {
                bytes.push(((h << 4) | l) as u8);
                i += 3;
                continue;
            }
        }
        bytes.push(if s[i] == b'/' { b'\\' } else { s[i] });
        i += 1;
    }
    let path = String::from_utf8(bytes).ok()?;
    (path.len() >= 2 && path.as_bytes()[1] == b':').then_some(path)
}

/// If `fg` is a File Explorer window (`CabinetWClass`), return its active folder
/// in index form (`/C:/...`), bounded to 50 ms so hung network shares never stall UI.
fn active_explorer_dir(fg: HWND) -> Option<String> {
    if fg.is_null() {
        return None;
    }
    let mut cls = [0u16; 64];
    let n = unsafe { GetClassNameW(fg, cls.as_mut_ptr(), cls.len() as i32) } as usize;
    if String::from_utf16_lossy(&cls[..n]) != "CabinetWClass" {
        return None;
    }
    let tab_cls = w("ShellTabWindowClass");
    let active_tab = unsafe { FindWindowExW(fg, std::ptr::null_mut(), tab_cls.as_ptr(), std::ptr::null()) } as usize;
    let fg_val = fg as isize;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        use windows::Win32::System::Com::{CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize, IServiceProvider};
        use windows::Win32::UI::Shell::{IShellBrowser, IShellWindows, IWebBrowserApp, SID_STopLevelBrowser, ShellWindows};
        use windows::core::{Interface, VARIANT};
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let res = (|| -> Option<String> {
            let sw: IShellWindows = unsafe { CoCreateInstance(&ShellWindows, None, CLSCTX_ALL) }.ok()?;
            let count = unsafe { sw.Count() }.ok()?;
            let mut fallback: Option<String> = None;
            for i in 0..count {
                let Ok(disp) = (unsafe { sw.Item(&VARIANT::from(i)) }) else { continue };
                let Ok(wb) = disp.cast::<IWebBrowserApp>() else { continue };
                let Ok(h) = (unsafe { wb.HWND() }) else { continue };
                if h.0 != fg_val {
                    continue;
                }
                let url = unsafe { wb.LocationURL() }.ok().map(|b| b.to_string()).unwrap_or_default();
                let Some(win_path) = decode_file_url(&url) else { continue };
                let idx_path = String::from_utf8_lossy(&sys::from_user(&win_path)).into_owned();
                if active_tab != 0
                    && let Ok(sp) = wb.cast::<IServiceProvider>()
                    && let Ok(sb) = (unsafe { sp.QueryService::<IShellBrowser>(&SID_STopLevelBrowser) })
                    && let Ok(th) = (unsafe { sb.GetWindow() })
                    && th.0 as usize == active_tab
                {
                    return Some(idx_path);
                }
                if fallback.is_none() {
                    fallback = Some(idx_path);
                }
            }
            fallback
        })();
        unsafe { CoUninitialize() };
        let _ = tx.send(res);
    });
    rx.recv_timeout(Duration::from_millis(50)).ok().flatten()
}

fn show() {
    let a = app();
    a.hide_anim = None;
    a.win_t0 = None;
    a.gone_row = None;
    a.copied = None;
    a.glows.clear();
    let fg = unsafe { GetForegroundWindow() };
    a.explorer_dir = active_explorer_dir(fg);
    let saved_mon = a.window_pos.and_then(|(px, py)| {
        let m = unsafe { MonitorFromPoint(POINT { x: px, y: py }, MONITOR_DEFAULTTONULL) };
        if m.is_null() { None } else { Some((m, px, py)) }
    });
    let mon = match saved_mon {
        Some((m, _, _)) => m,
        None => {
            let mut pt = POINT { x: 0, y: 0 };
            unsafe { GetCursorPos(&mut pt) };
            unsafe { MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST) }
        }
    };
    a.work = work_area(mon);
    let (mut dx, mut dy) = (96u32, 96u32);
    unsafe { GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy) };
    set_fonts(dx);
    let light = system_light();
    if light != a.light {
        a.light = light;
        set_theme();
    }
    let width = total_width();
    let height = window_height();
    // (saved before 0.13 without a width: it was put there as wide as it is now)
    a.anchor = saved_mon.map_or_else(|| centered(a.work), |(_, px, py)| (px, a.window_w.map_or(width, scale), py));
    let (x, y) = place_at(a.anchor, width, height, a.work);
    let anchor = a.anchor;
    unsafe {
        // Coming in: from transparent, 6px above where it lands.
        SetLayeredWindowAttributes(a.hwnd, 0, 0, LWA_ALPHA);
        SetWindowPos(a.hwnd, HWND_TOPMOST, x, y - scale(6), width, height, SWP_SHOWWINDOW);
    }
    // (arriving on a screen of another zoom, WM_DPICHANGED took the place above for it)
    a.anchor = anchor;
    a.show_anim = Some((Instant::now(), y));
    anim_start();
    layout();
    unsafe {
        ShowWindow(a.hwnd, SW_SHOW);
        SetForegroundWindow(a.hwnd);
        SetFocus(a.edit);
        SendMessageW(a.edit, EM_SETSEL, 0, -1);
    }
    // Fresh results for what's typed (files may have changed meanwhile).
    search();
}

/// Ease-out (cubic) progress, 0..1, of an animation `ms` long started at `t0`.
fn eased(t0: Instant, ms: u64) -> f32 {
    let p = (t0.elapsed().as_secs_f32() * 1000.0 / ms as f32).clamp(0.0, 1.0);
    1.0 - (1.0 - p).powi(3)
}

const SHOW_MS: u64 = 120;
/// The selection gliding to its row; short, since arrows are held down too.
const SEL_MS: u64 = 110;
/// The list scrolling to its first row.
const SCROLL_MS: u64 = 140;
/// The window growing or shrinking to its contents.
const WIN_MS: u64 = 140;
/// The preview pane sliding in.
const PANE_MS: u64 = 180;
/// A disk usage folder's list coming in.
const LIST_MS: u64 = 180;
/// The window fading out.
const HIDE_MS: u64 = 90;

/// Lays `color` over `r` at `alpha`, so what is drawn there fades in from the background as alpha falls.
fn veil(dc: HDC, r: &RECT, color: u32, alpha: u8) {
    if alpha == 0 {
        return;
    }
    unsafe {
        let src = CreateCompatibleDC(dc);
        let bmp = CreateCompatibleBitmap(dc, 1, 1);
        let old = SelectObject(src, bmp);
        SetPixel(src, 0, 0, color);
        let blend = BLENDFUNCTION { BlendOp: 0, BlendFlags: 0, SourceConstantAlpha: alpha, AlphaFormat: 0 };
        AlphaBlend(dc, r.left, r.top, r.right - r.left, r.bottom - r.top, src, 0, 0, 1, 1, blend);
        SelectObject(src, old);
        DeleteObject(bmp);
        DeleteDC(src);
    }
}

/// `a` moved toward `b` by `f` (0..1), as colors.
fn mix(a: u32, b: u32, f: f32) -> u32 {
    let f = f.clamp(0.0, 1.0);
    let ch = |s: u32| {
        let (p, q) = (((a >> s) & 0xFF) as f32, ((b >> s) & 0xFF) as f32);
        ((p + (q - p) * f).round() as u32) << s
    };
    ch(0) | ch(8) | ch(16)
}

/// What is left of an animation `ms` long started at `t0` (1 at the start, 0 when done), as 0..255.
fn left_alpha(t0: Instant, ms: u64) -> u8 {
    ((1.0 - eased(t0, ms)) * 255.0) as u8
}

/// A position in rows (the selection's, the list's scroll) that glides to where it is set
/// from wherever it is drawn at that moment, so a held arrow key chases smoothly.
#[derive(Clone, Copy)]
struct Glide {
    from: f32,
    to: f32,
    t0: Option<Instant>,
}

impl Glide {
    const fn at(v: f32) -> Self {
        Glide { from: v, to: v, t0: None }
    }
    fn now(&self, ms: u64) -> f32 {
        self.t0.map_or(self.to, |t0| self.from + (self.to - self.from) * eased(t0, ms))
    }
    /// Head for `to`; true when it starts moving.
    fn aim(&mut self, to: f32, ms: u64) -> bool {
        if to == self.to {
            return false;
        }
        self.from = self.now(ms);
        self.to = to;
        self.t0 = Some(Instant::now());
        true
    }
    /// Still moving after this frame?
    fn moving(&mut self, ms: u64) -> bool {
        if self.t0.is_some_and(|t0| eased(t0, ms) >= 1.0) {
            self.t0 = None;
        }
        self.t0.is_some()
    }
}
const BARS_MS: u64 = 300;
const PREVIEW_MS: u64 = 120;
/// A row or a button lighting up under the mouse, and fading after it.
const HOVER_MS: u64 = 110;
/// A deleted row fading while the ones below close the gap.
const DELETE_MS: u64 = 200;
/// The map growing into a folder, or shrinking out of it.
const MAP_MS: u64 = 240;
/// The copied mark coming and going, and how long it stays in between.
const COPIED_MS: u64 = 120;
const COPIED_STAY_MS: u32 = 800;
/// The line under the search box: late results show it, and one pass of it.
const BUSY_AFTER_MS: u32 = 200;
const BUSY_PASS_MS: u64 = 1300;

/// One frame of whatever is moving; the frames stop when all are done.
fn anim_tick() {
    let a = app();
    if let Some((t0, from)) = a.hide_anim {
        let e = eased(t0, HIDE_MS);
        unsafe { SetLayeredWindowAttributes(a.hwnd, 0, (from as f32 * (1.0 - e)) as u8, LWA_ALPHA) };
        if e >= 1.0 {
            a.hide_anim = None;
            a.win_t0 = None;
            unsafe { ShowWindow(a.hwnd, SW_HIDE) };
        }
    }
    let mut redraw = false;
    // The window's size (and its left, kept centered) gliding, and its top coming in, moved in one call.
    let mut r: RECT = unsafe { std::mem::zeroed() };
    unsafe { GetWindowRect(a.hwnd, &mut r) };
    let mut place = None;
    if let Some(t0) = a.win_t0 {
        let e = eased(t0, WIN_MS);
        let (f, t) = (a.win_from, a.win_to);
        let mix = |p: i32, q: i32| p + ((q - p) as f32 * e).round() as i32;
        let (w, h) = (mix(f.right - f.left, t.right - t.left), mix(f.bottom - f.top, t.bottom - t.top));
        place = Some((mix(f.left, t.left), mix(f.top, t.top), w, h));
        if f.right - f.left != t.right - t.left {
            place_edit(w);
        }
        redraw = true;
        if e >= 1.0 {
            a.win_t0 = None;
        }
    }
    if let Some((t0, top)) = a.show_anim {
        let e = eased(t0, SHOW_MS);
        unsafe { SetLayeredWindowAttributes(a.hwnd, 0, (e * 255.0) as u8, LWA_ALPHA) };
        let y = top - ((1.0 - e) * scale(6) as f32) as i32;
        place = Some(place.map_or((r.left, y, 0, 0), |(x, _, w, h)| (x, y, w, h)));
        if e >= 1.0 {
            a.show_anim = None;
        }
    }
    if let Some((x, y, w, h)) = place {
        let size = if w == 0 { SWP_NOSIZE } else { 0 };
        unsafe { SetWindowPos(a.hwnd, std::ptr::null_mut(), x, y, w, h, size | SWP_NOZORDER | SWP_NOACTIVATE) };
    }
    if let Some(t0) = a.pane_anim {
        redraw = true;
        if eased(t0, PANE_MS) >= 1.0 {
            a.pane_anim = None;
        }
    }
    if let Some((t0, _)) = a.list_slide {
        redraw = true;
        if eased(t0, LIST_MS) >= 1.0 {
            a.list_slide = None;
        }
    }
    if let Some(t0) = a.bars_anim {
        redraw = true;
        if eased(t0, BARS_MS) >= 1.0 {
            a.bars_anim = None;
        }
    }
    if let Some(t0) = a.preview_anim {
        redraw = true;
        if eased(t0, PREVIEW_MS) >= 1.0 {
            a.preview_anim = None;
        }
    }
    if let Some((t0, ..)) = a.gone_row {
        redraw = true;
        if eased(t0, DELETE_MS) >= 1.0 {
            a.gone_row = None;
        }
    }
    if let Some(an) = &a.map_anim {
        redraw = true;
        if eased(an.t0, MAP_MS) >= 1.0 {
            a.map_anim = None;
        }
    }
    // (between coming and going the copied mark stands still: no frames)
    let mut marking = false;
    if let Some((t0, _, leaving)) = a.copied {
        marking = eased(t0, COPIED_MS) < 1.0;
        redraw |= marking || t0.elapsed() < Duration::from_millis(COPIED_MS + 60);
        if leaving && !marking {
            a.copied = None;
            redraw = true;
        }
    }
    // (moving at the last frame counts: this one draws where it stops)
    redraw |= a.glows.iter().any(|(_, g)| g.t0.is_some());
    a.glows.retain_mut(|(_, g)| g.moving(HOVER_MS) || g.to > 0.0);
    let lighting = a.glows.iter().any(|(_, g)| g.t0.is_some());
    let busy = a.busy.is_some() && unsafe { IsWindowVisible(a.hwnd) } != 0;
    // Moving at the last frame: draw this one too, which is where it stops when it is done.
    redraw |= a.sel_glide.t0.is_some() || a.top_glide.t0.is_some();
    let gliding = a.sel_glide.moving(SEL_MS) | a.top_glide.moving(SCROLL_MS);
    if a.top_glide.t0.is_some() {
        // The list moves under a still mouse.
        hover_here();
    }
    if redraw {
        unsafe { InvalidateRect(a.hwnd, std::ptr::null(), 0) };
    } else if busy {
        let mut rc: RECT = unsafe { std::mem::zeroed() };
        unsafe {
            GetClientRect(a.hwnd, &mut rc);
            InvalidateRect(a.hwnd, &busy_strip(rc.right), 0);
        }
    }
    let windowing = a.win_t0.is_some() || a.hide_anim.is_some() || a.pane_anim.is_some() || a.list_slide.is_some();
    let listing = gliding || a.bars_anim.is_some() || a.gone_row.is_some() || marking || lighting || busy;
    if a.show_anim.is_none() && a.preview_anim.is_none() && a.map_anim.is_none() && !listing && !windowing {
        MOVING.store(false, Ordering::Release);
    }
}

/// Something is moving: `pacer` sends frames.
static MOVING: AtomicBool = AtomicBool::new(false);
/// A frame is on its way or being drawn: no other until it is done.
static FRAME_DUE: AtomicBool = AtomicBool::new(false);
static PACER: OnceLock<std::thread::Thread> = OnceLock::new();

/// A frame for each refresh of the screen while something moves, asleep the rest of the time.
/// (A timer runs at its own beat, about 64 a second at best, so some refreshes show the same
/// frame twice.)
fn pacer(hwnd: usize) {
    loop {
        while !MOVING.load(Ordering::Acquire) {
            std::thread::park();
        }
        let t = Instant::now();
        // It returns at once when nothing is being composed (the screen is off).
        if unsafe { DwmFlush() } != 0 || t.elapsed() < Duration::from_millis(1) {
            std::thread::sleep(Duration::from_millis(8));
        }
        if !FRAME_DUE.swap(true, Ordering::AcqRel) && unsafe { PostMessageW(hwnd as HWND, WM_FRAME, 0, 0) } == 0 {
            FRAME_DUE.store(false, Ordering::Release);
        }
    }
}

/// Start the frames.
fn anim_start() {
    if !MOVING.swap(true, Ordering::AcqRel)
        && let Some(t) = PACER.get()
    {
        t.unpark();
    }
}

/// The row or button under the mouse is this one now: it lights up, and the one before fades.
fn set_hover(row: Option<usize>, btn: Option<Btn>, bar: bool) {
    let a = app();
    a.hover = row;
    a.hover_btn = btn;
    let now: Vec<Lit> = [row.map(Lit::Row), btn.map(Lit::Btn), bar.then_some(Lit::Bar)].into_iter().flatten().collect();
    let mut moved = false;
    for (lit, g) in &mut a.glows {
        moved |= g.aim(if now.contains(lit) { 1.0 } else { 0.0 }, HOVER_MS);
    }
    for lit in now {
        if !a.glows.iter().any(|(l, _)| *l == lit) {
            let mut g = Glide::at(0.0);
            g.aim(1.0, HOVER_MS);
            a.glows.push((lit, g));
            moved = true;
        }
    }
    if moved {
        unsafe { InvalidateRect(a.hwnd, std::ptr::null(), 0) };
        anim_start();
    }
}

/// How lit a row or a button is, 0..1.
fn lit(what: Lit) -> f32 {
    app().glows.iter().find(|(l, _)| *l == what).map_or(0.0, |(_, g)| g.now(HOVER_MS))
}

/// New rows: none of them is under the mouse until it moves.
fn unhover_rows() {
    let a = app();
    a.hover = None;
    a.glows.retain(|(l, _)| !matches!(l, Lit::Row(_)));
}

fn hover_at(x: i32, y: i32) {
    let bar = bar_at(x, y) || app().bar_drag.is_some();
    set_hover(if bar { None } else { item_at(x, y) }, btn_at(x, y), bar);
}

/// Light what is under the mouse, which did not move itself.
fn hover_here() {
    let a = app();
    if a.mouse_in && a.bar_drag.is_none() {
        let mut p = POINT { x: 0, y: 0 };
        unsafe {
            GetCursorPos(&mut p);
            ScreenToClient(a.hwnd, &mut p);
        }
        hover_at(p.x, p.y);
    }
}

/// Results are asked for: if they take long, say so (`TIMER_BUSY`).
fn expect_results() {
    let a = app();
    if a.busy.is_none() {
        unsafe { SetTimer(a.hwnd, TIMER_BUSY, BUSY_AFTER_MS, None) };
    }
}

/// The line under the search box, on or off.
fn set_busy(on: bool) {
    let a = app();
    unsafe { KillTimer(a.hwnd, TIMER_BUSY) };
    if on && a.busy.is_none() {
        a.busy = Some(Instant::now());
        anim_start();
    } else if !on && a.busy.take().is_some() {
        unsafe { InvalidateRect(a.hwnd, std::ptr::null(), 0) };
    }
}

/// While a menu, a question or a drag is up: losing focus to it doesn't hide the window, and
/// messages that would change the rows wait. Dropped, it lets them in, and hides the window if
/// another program was brought to the front meanwhile.
struct Modal(bool);

impl Modal {
    fn new() -> Modal {
        Modal(std::mem::replace(&mut app().menu_up, true))
    }
}

impl Drop for Modal {
    fn drop(&mut self) {
        let a = app();
        a.menu_up = self.0;
        if self.0 {
            return;
        }
        for (msg, lp) in std::mem::take(&mut a.held) {
            unsafe { PostMessageW(a.hwnd, msg, 0, lp) };
        }
        hide_if_behind();
        // (the click that closed the menu may still be on its way to the other program)
        unsafe { SetTimer(a.hwnd, TIMER_FRONT, 150, None) };
    }
}

/// Another program's window is in front.
fn behind() -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        let mut pid = 0;
        GetWindowThreadProcessId(fg, &mut pid);
        !fg.is_null() && pid != windows_sys::Win32::System::Threading::GetCurrentProcessId()
    }
}

fn hide_if_behind() {
    if !app().menu_up && behind() {
        hide();
    }
}

/// Fades out quickly, then hides (anim_tick); show() during the fade takes it back.
fn hide() {
    let a = app();
    if unsafe { IsWindowVisible(a.hwnd) } == 0 || a.hide_anim.is_some() {
        return;
    }
    let mut alpha = 255u8;
    if let Some((t0, _)) = a.show_anim.take() {
        alpha = (eased(t0, SHOW_MS) * 255.0) as u8;
    }
    a.hide_anim = Some((Instant::now(), alpha));
    a.pending.cancel();
    a.bar_drag = None;
    a.touch = None;
    set_busy(false);
    unsafe { KillTimer(a.hwnd, TIMER_RETRY) };
    anim_start();
}

/// Menus (the right-click menu, the tray's) in the theme's colors: uxtheme
/// exports SetPreferredAppMode (#135) and FlushMenuThemes (#136) by number
/// only, as Notepad++ and others use them; if they are missing, menus stay light.
fn menu_theme(light: bool) {
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    unsafe {
        let ux = LoadLibraryW(w("uxtheme.dll").as_ptr());
        if ux.is_null() {
            return;
        }
        if let Some(f) = GetProcAddress(ux, 135 as _) {
            let set: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(f);
            set(if light { 3 } else { 2 }); // ForceLight / ForceDark
        }
        if let Some(f) = GetProcAddress(ux, 136 as _) {
            let flush: unsafe extern "system" fn() = std::mem::transmute(f);
            flush();
        }
    }
}

fn set_theme() {
    let a = app();
    let t = theme(a.light);
    menu_theme(a.light);
    unsafe {
        if !a.edit_brush.is_null() {
            DeleteObject(a.edit_brush);
        }
        a.edit_brush = CreateSolidBrush(t.input);
        // Dark scrollbars/caret etc. where the system draws them.
        let dark: i32 = (!a.light) as i32;
        DwmSetWindowAttribute(a.hwnd, 20, (&raw const dark).cast(), 4); // DWMWA_USE_IMMERSIVE_DARK_MODE
        DwmSetWindowAttribute(a.hwnd, 34, (&raw const t.border).cast(), 4); // DWMWA_BORDER_COLOR
        InvalidateRect(a.edit, std::ptr::null(), 1);
    }
}

fn search() {
    let a = app();
    a.query = edit_text(a.edit);
    a.usage_asked = None;
    next_seq();
    let jobs = if slow(&a.query) { &a.slow_jobs } else { &a.jobs };
    let _ = jobs.send(Job::Search(a.seq, a.query.clone()));
}

/// `dupe:` reads files, for as long as it takes: it has a worker of its own, so the next search doesn't wait for it.
fn slow(q: &str) -> bool {
    q.to_lowercase().split_whitespace().any(|x| x.starts_with("dupe:") || x.starts_with("dupes:"))
}

/// A new request to the worker: what the last one's results were waited for is off.
fn next_seq() {
    let a = app();
    expect_results();
    unsafe { KillTimer(a.hwnd, TIMER_RETRY) };
    a.pending.cancel();
    a.pending_move = 0;
    a.picked = None;
    a.picks.clear();
    a.seq += 1;
    LATEST.store(a.seq, Ordering::Relaxed);
}

/// Ask again for what the unfinished index could not answer, keeping the key that waits for it.
fn retry() {
    let a = app();
    let (waiting, picked) = (a.pending.0.take(), a.picked.take());
    match a.usage_asked.clone() {
        Some(dir) => open_usage(dir),
        None => search(),
    }
    if let Some((_, act)) = waiting {
        a.pending.ask(a.seq, act);
    }
    a.picked = picked;
}

/// The rows shown are not (yet) those of the text in the box.
fn stale() -> bool {
    app().seq != app().shown_seq
}

/// Do `act` on the selected result: at once, or when the results of what is typed arrive.
fn act(act: Act) {
    let a = app();
    if stale() {
        a.pending.ask(a.seq, act);
        return;
    }
    let i = a.sel;
    match act {
        Act::Open { reveal } => open(i, reveal),
        Act::RunAs if a.items.get(i).is_some_and(runnable) => run_as_admin(i),
        Act::RunAs => open(i, false),
        Act::Nth(n) => quick_launch(n),
        Act::Copy if several() => copy_paths(),
        Act::Copy => copy_path(i),
        Act::Delete if several() => delete_picks(),
        Act::Delete => delete_selected(),
        Act::Usage => usage_of_selection(),
        Act::Menu => context_menu(i, None),
    }
}

fn on_results(mut ans: Box<Answer>) {
    let a = app();
    if ans.seq < a.shown_seq || ans.seq != a.seq {
        return;
    }
    a.shown_seq = ans.seq;
    a.indexing = ans.indexing;
    unsafe { KillTimer(a.hwnd, TIMER_RETRY) };
    if a.indexing {
        // The very first index is still being built: try again shortly.
        unsafe { SetTimer(a.hwnd, TIMER_RETRY, 1000, None) };
    }
    set_busy(a.indexing);
    let failed_usage = ans.error.is_some() && a.usage_asked.is_some();
    if failed_usage && (a.usage.is_some() || !a.query.trim().is_empty()) {
        // The folder can't be shown: stay where we are, and say why.
        if let Some((back, fwd)) = a.usage_hist.take_if(|_| !ans.indexing) {
            (a.usage_back, a.usage_fwd) = (back, fwd);
        }
        a.usage_dir = 2;
        a.usage_select = None;
        a.pending.cancel();
        a.status = failure(&ans);
        layout();
        return;
    }
    a.usage_hist = None;
    let map_before = if pane() == Pane::Map { map_tiles() } else { Vec::new() };
    let from = a.usage.take().map(|(dir, _)| dir);
    a.usage = ans.usage.take();
    a.gone_row = None;
    a.copied = None;
    a.top = 0.0;
    a.sel = 0;
    a.picks.clear();
    a.sel_by_hand = a.picked.is_some() || a.pending_move != 0;
    a.snap_list = true;
    unhover_rows();
    if let Some((dir, total)) = a.usage.clone() {
        // The disk usage view: largest first, the folder said below.
        // An empty box, so Backspace goes up a level; what was typed is back when the view closes.
        if from.is_none() {
            a.typed = std::mem::take(&mut a.query);
        }
        set_box("");
        a.items = std::mem::take(&mut ans.items);
        a.bars_anim = Some(Instant::now());
        if a.usage_dir != 2 {
            a.list_slide = Some((Instant::now(), a.usage_dir));
        }
        a.map_anim = from.map(|cur| MapAnim::new(&cur, &dir, map_before));
        a.usage_dir = 2;
        anim_start();
        let place = if dir == "/" { "كل الأقراص".to_string() } else { sys::display(dir.as_bytes()) };
        // (Latin parts isolated left-to-right, so the line reads in order.)
        a.status = format!("{}  ·  {}  ·  {}", items_ar(a.items.len()), ltr(&human_size(total)), ltr(&place));
        let back = a.usage_select.take();
        a.sel = back.and_then(|n| a.items.iter().position(|it| it.name.trim_end_matches('\\') == n)).unwrap_or(0);
    } else if ans.error.is_some() {
        a.status = failure(&ans);
        // The local calculator and Settings rows still work while the index is unavailable.
        a.items = if failed_usage && !a.indexing { history_items() } else { ans.items };
    } else if a.query.trim().is_empty() {
        a.items = leftover_items("");
        a.items.extend(history_items());
        a.status = if a.items.iter().any(|it| it.history) { "عمليات البحث الأخيرة".into() } else { String::new() };
    } else if let Some(words) = programs_query(&a.query) {
        a.items = leftover_items(words);
        a.status = format!("{}  ·  تطبيقات المتجر لا تظهر هنا: أزلها من إعدادات Windows", programs_ar(ans.items.len()));
        a.items.extend(ans.items);
    } else {
        a.items = ans.items;
        a.status = format!("{}  ·  {}", results_ar(a.items.len()), ltr(&format!("{:.1} ms", ans.took.as_secs_f64() * 1000.0)));
    }
    // A row clicked meanwhile stays the selected one; if it is gone, so is what was asked of it.
    if let Some(p) = a.picked.clone().filter(|_| !(a.indexing && a.items.is_empty())) {
        a.picked = None;
        match a.items.iter().position(|it| it.path == p) {
            Some(i) => a.sel = i,
            None => a.pending.cancel(),
        }
    }
    // The arrow keys pressed while these were on their way count from here.
    a.sel = a.sel.saturating_add_signed(a.pending_move).min(a.items.len().saturating_sub(1));
    a.pending_move = 0;
    ensure_visible();
    layout();
    request_preview();
    if a.indexing && a.items.is_empty() {
        return; // (the request waits for the index too)
    }
    if let Some(x) = a.pending.due(a.seq) {
        act(x);
    }
}

/// What to say when there are no results because of an error.
fn failure(ans: &Answer) -> String {
    let e = ans.error.as_deref().unwrap_or_default();
    if ans.indexing { format!("جارٍ فهرسة الأقراص لأول مرة… ({})", ltr(e)) } else { e.to_string() }
}

/// `s` as a left-to-right run in right-to-left text (LRE ... PDF: GDI
/// draws the newer isolates LRI/PDI as boxes).
fn ltr(s: &str) -> String {
    format!("\u{202A}{s}\u{202C}")
}

/// "3 برامج": Arabic counted nouns, Western digits.
fn programs_ar(n: usize) -> String {
    match n {
        0 => "لا برامج".into(),
        1 => "برنامج واحد".into(),
        2 => "برنامجان".into(),
        _ => counted(n as u64, "برامج", "برنامجاً", "برنامج"),
    }
}

/// "3 مجلدات": Arabic counted nouns, Western digits.
fn folders_ar(n: usize) -> String {
    match n {
        1 => "مجلد واحد".into(),
        2 => "مجلدان".into(),
        _ => counted(n as u64, "مجلدات", "مجلداً", "مجلد"),
    }
}

/// "3 عناصر": Arabic counted nouns, Western digits.
fn items_ar(n: usize) -> String {
    match n {
        0 => "فارغ".into(),
        1 => "عنصر واحد".into(),
        2 => "عنصران".into(),
        _ => counted(n as u64, "عناصر", "عنصراً", "عنصر"),
    }
}

/// Show what takes the space in `dir` (index form; "/": the drives).
fn open_usage(dir: String) {
    let a = app();
    a.usage_dir = a.usage.as_ref().map_or(2, |(cur, _)| usage_side(cur, &dir));
    next_seq();
    a.usage_asked = Some(dir.clone());
    let _ = a.jobs.send(Job::Usage(a.seq, dir));
}

/// Put `text` in the box without searching for it, the caret after it.
fn set_box(text: &str) {
    let a = app();
    let n = text.encode_utf16().count();
    a.quiet = true;
    unsafe {
        SetWindowTextW(a.edit, w(text).as_ptr());
        SendMessageW(a.edit, EM_SETSEL, n, n as isize);
    }
    a.quiet = false;
    a.query = text.to_string();
}

/// The side a folder's list comes in from, after `cur`: deeper -1 (the left, where the path
/// grows), up 1, elsewhere 0 (it fades in), the same folder 2 (it stays still).
fn usage_side(cur: &str, dir: &str) -> i32 {
    let under = |inner: &str, outer: &str| inner != outer && (outer == "/" || inner.starts_with(&format!("{outer}/")));
    if cur == dir {
        2
    } else if under(dir, cur) {
        -1
    } else if under(cur, dir) {
        1
    } else {
        0
    }
}

/// The visited folders as they are, to go back to if the folder asked for can't be shown.
fn keep_usage_hist() {
    let a = app();
    // (asked for another before the last one came: that one was never visited)
    if let Some((back, fwd)) = a.usage_hist.take() {
        (a.usage_back, a.usage_fwd) = (back, fwd);
    }
    a.usage_hist = Some((a.usage_back.clone(), a.usage_fwd.clone()));
}

/// Navigate to `dir` in disk usage, recording the previous folder in back history.
fn navigate_usage(dir: String) {
    let a = app();
    keep_usage_hist();
    if let Some((cur, _)) = &a.usage
        && *cur != dir
    {
        a.usage_back.push(cur.clone());
        a.usage_fwd.clear();
    }
    open_usage(dir);
}

/// Disk usage of the selected folder, or the active Explorer folder, or every drive.
fn usage_of_selection() {
    let a = app();
    let dir = match a.items.get(a.sel) {
        Some(it) if it.is_dir && !it.history => String::from_utf8_lossy(&sys::from_user(&it.path)).into_owned(),
        _ => a.explorer_dir.clone().unwrap_or_else(|| "/".to_string()),
    };
    a.usage_hist = None;
    a.usage_back.clear();
    a.usage_fwd.clear();
    open_usage(dir);
}

/// One level up in the disk usage view, selecting where we came from.
fn usage_up() {
    let a = app();
    let Some((dir, _)) = a.usage.clone() else { return };
    if dir == "/" {
        return;
    }
    let (parent, name) = match dir.rfind('/') {
        Some(0) => ("/".to_string(), dir[1..].to_string()),
        Some(i) => (dir[..i].to_string(), dir[i + 1..].to_string()),
        None => ("/".to_string(), dir.clone()),
    };
    a.usage_select = Some(name);
    navigate_usage(parent);
}

/// Alt+Left in disk usage: go to the previous visited folder.
fn usage_back() {
    let a = app();
    keep_usage_hist();
    let Some(prev) = a.usage_back.pop() else { return };
    if let Some((cur, _)) = &a.usage {
        a.usage_fwd.push(cur.clone());
    }
    open_usage(prev);
}

/// Alt+Right in disk usage: go forward in visited folders.
fn usage_forward() {
    let a = app();
    keep_usage_hist();
    let Some(next) = a.usage_fwd.pop() else { return };
    if let Some((cur, _)) = &a.usage {
        a.usage_back.push(cur.clone());
    }
    open_usage(next);
}

/// F5 in disk usage: re-query the current folder from the live index.
fn usage_refresh() {
    if let Some((dir, _)) = app().usage.clone() {
        keep_usage_hist();
        open_usage(dir);
    }
}

/// Back to searching, with what was typed before.
fn exit_usage() {
    let a = app();
    a.usage = None;
    a.map_anim = None;
    a.usage_hist = None;
    a.usage_back.clear();
    a.usage_fwd.clear();
    let typed = std::mem::take(&mut a.typed);
    if edit_text(a.edit).is_empty() {
        set_box(&typed);
    }
    search();
}

/// Put a past search back in the box (it runs as typed).
fn apply_history(i: usize) {
    let a = app();
    let Some(q) = a.items.get(i).filter(|it| it.history).map(|it| it.name.clone()) else { return };
    let ws = w(&q);
    let n = q.encode_utf16().count();
    unsafe {
        SetWindowTextW(a.edit, ws.as_ptr());
        SendMessageW(a.edit, EM_SETSEL, n, n as isize);
    }
}

fn ensure_visible() {
    let a = app();
    let (sel, rows) = (a.sel as f32, max_rows() as f32);
    a.top = a.top.clamp((sel + 1.0 - rows).max(0.0), sel).min(max_top());
}

/// Scroll the list to `top`: gliding, or (following a finger, a touchpad or the scroll mark) at once.
fn scroll_to(top: f32, glide: bool) {
    let a = app();
    a.top = top.clamp(0.0, max_top());
    if !glide {
        a.top_glide = Glide::at(a.top);
        hover_here();
    }
    unsafe { InvalidateRect(a.hwnd, std::ptr::null(), 0) };
}

/// How many rows a wheel message scrolls: three for a notch, and that part of it for a
/// touchpad's small steps. Rows are fractions, so small steps add up instead of rounding up.
fn wheel_rows(delta: i32) -> f32 {
    -delta as f32 / WHEEL_DELTA as f32 * 3.0
}

/// The scroll mark at the list's edge: its track's top and height, then its own.
fn bar_geom() -> Option<(i32, i32, i32, i32)> {
    let (n, rows) = (app().items.len(), max_rows());
    if n <= rows {
        return None;
    }
    let track = rows as i32 * scale(row_h());
    let h = (track * rows as i32 / n as i32).max(scale(28));
    let top = head() + scale(PAD) / 2;
    Some((top, track, top + ((track - h) as f32 * app().top_glide.now(SCROLL_MS) / max_top()).round() as i32, h))
}

/// The list's right edge.
fn list_right() -> i32 {
    if pane() != Pane::None {
        return list_w();
    }
    let mut rc: RECT = unsafe { std::mem::zeroed() };
    unsafe { GetClientRect(app().hwnd, &mut rc) };
    rc.right
}

/// Is the scroll mark's strip at this client point?
fn bar_at(x: i32, y: i32) -> bool {
    let right = list_right();
    bar_geom().is_some_and(|(top, h, ..)| x >= right - scale(12) && x < right && y >= top && y < top + h)
}

/// Drag the scroll mark so that `y` holds it `grip` below its top.
fn drag_bar(y: i32, grip: i32) {
    if let Some((top, track, _, h)) = bar_geom() {
        scroll_to((y - grip - top) as f32 / (track - h).max(1) as f32 * max_top(), false);
    }
}

fn move_sel(d: isize) {
    let a = app();
    if stale() {
        a.pending_move = a.pending_move.saturating_add(d);
    }
    if a.items.is_empty() {
        return;
    }
    a.sel = a.sel.saturating_add_signed(d).min(a.items.len() - 1);
    a.picks.clear();
    a.sel_by_hand = true;
    ensure_visible();
    unsafe { InvalidateRect(a.hwnd, std::ptr::null(), 0) };
    request_preview();
}

/// Can this result be chosen together with others? Files and folders only.
fn groupable(it: &Item) -> bool {
    !it.history && !it.app && it.program.is_none() && !it.calc && it.setting.is_none() && !it.leftover
}

/// Several results are chosen, and what is asked is asked of them all.
fn several() -> bool {
    let a = app();
    a.picks.has(a.sel)
}

/// The paths of the results chosen together.
fn picked_paths() -> Vec<String> {
    let a = app();
    a.picks.rows().filter_map(|i| a.items.get(i)).map(|it| it.path.clone()).collect()
}

/// Shift with an arrow: move the selected row, choosing every one passed.
fn extend_sel(d: isize) {
    let a = app();
    let fit = |i: usize| a.items.get(i).is_some_and(groupable);
    if stale() || !fit(a.sel) {
        return move_sel(d);
    }
    extend_to(qasd::picks::step(a.sel, d, a.items.len(), fit));
}

/// Choose every file and folder from where the choice began to row `to`.
fn extend_to(to: usize) {
    let a = app();
    a.picks.range(a.sel, to, |i| a.items.get(i).is_some_and(groupable));
    a.sel = to;
    a.sel_by_hand = true;
    ensure_visible();
    unsafe { InvalidateRect(a.hwnd, std::ptr::null(), 0) };
    request_preview();
}

/// A click on row `i`: with Ctrl it is chosen beside the others (or no longer), with Shift all
/// the rows up to it are, and alone, or on what isn't a file, it is the only one selected.
fn click_select(i: usize, ctrl: bool, shift: bool) {
    let a = app();
    let fit = |i: usize| a.items.get(i).is_some_and(groupable);
    if stale() || !(ctrl || shift) {
        select(i);
    } else if !fit(i) {
        // (among several it can't join them, and must not end the choice either)
        if !several() {
            select(i);
        }
    } else if shift {
        extend_to(i);
    } else if !a.sel_by_hand || !fit(a.sel) {
        // The first row is selected in every new list: it isn't one they chose.
        select(i);
    } else {
        a.sel = a.picks.toggle(i, a.sel);
        ensure_visible();
        unsafe { InvalidateRect(a.hwnd, std::ptr::null(), 0) };
        request_preview();
    }
}

/// Open `path` (or show it in its folder) from a thread of its own, so a slow program can't
/// keep the window up and taking keys.
fn shell_open(path: String, reveal: bool) {
    // What opens may come to the front, though the window is gone by then.
    unsafe { AllowSetForegroundWindow(u32::MAX) }; // ASFW_ANY
    std::thread::spawn(move || {
        use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
        let p = w(&path);
        unsafe {
            let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
            if reveal {
                let pidl = ILCreateFromPathW(p.as_ptr());
                if !pidl.is_null() {
                    SHOpenFolderAndSelectItems(pidl, 0, std::ptr::null(), 0);
                    ILFree(pidl);
                }
            } else {
                let verb = w("open");
                let mut sei: SHELLEXECUTEINFOW = std::mem::zeroed();
                sei.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
                sei.fMask = SEE_MASK_NOASYNC; // (this thread ends right after)
                sei.lpVerb = verb.as_ptr();
                sei.lpFile = p.as_ptr();
                sei.nShow = SW_SHOWNORMAL;
                ShellExecuteExW(&mut sei);
            }
            if com {
                CoUninitialize();
            }
        }
    });
}

fn open(i: usize, reveal: bool) {
    let a = app();
    let Some(it) = a.items.get(i) else { return };
    if it.history {
        apply_history(i);
        return;
    }
    if it.leftover {
        show_leftovers(&it.path.clone());
        return;
    }
    // The calculator's result is copied, not opened; a Settings page is
    // opened by its URI.
    if it.calc || it.setting.is_some() {
        let setting = it.setting;
        let text = it.path.clone();
        if let Some(s) = setting {
            if qasd::settings::open(s) {
                history::remember(&a.query);
                hide();
            } else {
                a.status = "تعذّر فتح إعدادات Windows".into();
                unsafe { InvalidateRect(a.hwnd, std::ptr::null(), 0) };
            }
        } else {
            copy_result(&text, a.hwnd);
            history::remember(&a.query);
            hide();
        }
        return;
    }
    if a.usage.is_some() && it.is_dir && !reveal {
        navigate_usage(String::from_utf8_lossy(&sys::from_user(&it.path)).into_owned());
        return;
    }
    // A program: where it is installed (never run it from here).
    let (path, reveal) = match &it.program {
        Some(p) => match p.location.as_ref().filter(|l| Path::new(l).is_dir()) {
            Some(l) => (l.clone(), false),
            None if Path::new(&it.path).exists() => (it.path.clone(), true),
            None => return,
        },
        None => (it.path.clone(), reveal),
    };
    // Ranked higher next time ("boost"), and the search remembered.
    if !it.app && it.program.is_none() {
        let _ = a.jobs.send(Job::Opened(it.path.clone()));
    }
    history::remember(&a.query);
    shell_open(path, reveal);
    hide();
}

/// Put `text` on the clipboard as Unicode text.
fn copy_text(hwnd: HWND, text: &str) -> bool {
    if test_name().is_some() {
        return true; // (the clipboard is the person's, not the test's)
    }
    let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
    unsafe {
        if OpenClipboard(hwnd) == 0 {
            return false;
        }
        EmptyClipboard();
        let h = GlobalAlloc(GMEM_MOVEABLE, text.len() * 2);
        if !h.is_null() {
            let p = GlobalLock(h) as *mut u16;
            std::ptr::copy_nonoverlapping(text.as_ptr(), p, text.len());
            GlobalUnlock(h);
            SetClipboardData(13, h); // CF_UNICODETEXT
        }
        CloseClipboard();
    }
    true
}

/// Copy the calculator's result, saying so in the footer.
fn copy_result(text: &str, hwnd: HWND) {
    let a = app();
    if copy_text(hwnd, text) {
        a.status = "نُسخ الناتج".into();
        unsafe { InvalidateRect(hwnd, std::ptr::null(), 0) };
    }
}

fn copy_path(i: usize) {
    let a = app();
    let Some(it) = a.items.get(i).filter(|it| !it.history && !it.leftover) else { return };
    history::remember(&a.query);
    if copy_text(a.hwnd, &it.path) {
        // A check on the row, for a moment.
        a.copied = Some((Instant::now(), it.path.clone(), false));
        unsafe { SetTimer(a.hwnd, TIMER_COPIED, COPIED_MS as u32 + COPIED_STAY_MS, None) };
        anim_start();
        let status = if it.calc {
            "نُسخ الناتج"
        } else if it.setting.is_some() {
            "نُسخ عنوان الإعداد"
        } else {
            "نُسخ المسار"
        };
        a.status = status.into();
        unsafe { InvalidateRect(a.hwnd, std::ptr::null(), 0) };
    }
}

/// Copy the paths of the results chosen together, one on each line.
fn copy_paths() {
    let a = app();
    let paths = picked_paths();
    history::remember(&a.query);
    let text = paths.join("\r\n");
    if copy_text(a.hwnd, &text) {
        a.status = match paths.len() {
            2 => "نُسخ مساران".into(),
            n => format!("نُسخت {}", counted(n as u64, "مسارات", "مساراً", "مسار")),
        };
        a.copied = Some((Instant::now(), text, false));
        unsafe { SetTimer(a.hwnd, TIMER_COPIED, COPIED_MS as u32 + COPIED_STAY_MS, None) };
        anim_start();
        unsafe { InvalidateRect(a.hwnd, std::ptr::null(), 0) };
    }
}

/// Can this result be started elevated? Apps, and executables/scripts (or
/// shortcuts to them), yes; files and Settings pages, no.
fn runnable(it: &Item) -> bool {
    if it.history || it.calc || it.setting.is_some() || it.program.is_some() || it.is_dir || it.leftover {
        return false;
    }
    if it.app {
        return true;
    }
    let ext = it.name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    matches!(ext.as_str(), "exe" | "bat" | "cmd" | "com" | "msi" | "lnk" | "appref-ms" | "ps1")
}

/// `Ctrl+Shift+Enter` and the context menu's "Run as administrator": start
/// the selected app/executable through `ShellExecuteW`'s `runas` verb.
fn run_as_admin(i: usize) {
    let a = app();
    let Some(it) = a.items.get(i).filter(|it| runnable(*it)) else { return };
    let target = it.path.clone();
    let reveal = it.app;
    let t = w(&target);
    let verb = w("runas");
    // (the question Windows asks takes the front: stay up until it is answered)
    let modal = Modal::new();
    let r = unsafe { ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), t.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL) };
    drop(modal);
    if r as isize <= 32 {
        a.status = if reveal { "تعذّر تشغيل التطبيق كمسؤول".into() } else { "تعذّر التشغيل كمسؤول".into() };
        unsafe { InvalidateRect(a.hwnd, std::ptr::null(), 0) };
    } else {
        history::remember(&a.query);
        hide();
    }
}

/// `Ctrl+1`..`Ctrl+9`: act on the 1st..9th result at once. The calculator
/// result is copied, a Settings page opens, and a file or app opens.
fn quick_launch(n: usize) {
    let a = app();
    let Some(i) = n.checked_sub(1).filter(|&i| i < a.items.len()) else { return };
    a.sel = i;
    a.picks.clear();
    ensure_visible();
    unsafe { InvalidateRect(a.hwnd, std::ptr::null(), 0) };
    if a.items[i].history {
        apply_history(i);
    } else {
        open(i, false);
    }
}

/// Ctrl+Backspace: delete the word before the caret (a single-line EDIT
/// would insert a box character).
fn delete_word() {
    let a = app();
    let t: Vec<char> = edit_text(a.edit).chars().collect();
    let mut end = t.len();
    while end > 0 && t[end - 1] == ' ' {
        end -= 1;
    }
    while end > 0 && !matches!(t[end - 1], ' ' | '\\' | '/' | '.' | '_' | '-') {
        end -= 1;
    }
    let s: String = t[..end].iter().collect();
    let ws = w(&s);
    unsafe {
        SetWindowTextW(a.edit, ws.as_ptr());
        SendMessageW(a.edit, EM_SETSEL, end, end as isize);
    }
}

/// Do repeats of a held key count? For moving and for deleting text, yes. Anything else is
/// done once a press: one Enter opens one file, and one Esc goes back one step.
fn repeats(vk: u16, ctrl: bool, alt: bool) -> bool {
    !alt && matches!(vk, VK_UP | VK_DOWN | VK_PRIOR | VK_NEXT | VK_HOME | VK_END) || ctrl && vk == VK_BACK
}

/// Delete on the selected row: what it means depends on the row.
fn delete_selected() {
    let a = app();
    let Some(it) = a.items.get(a.sel) else { return };
    if it.history {
        history::forget(&it.name);
        search();
    } else if it.leftover {
        let name = it.path.clone();
        a.leftovers.retain(|u| u.name != name);
        search();
    } else if it.program.is_some() {
        uninstall(a.sel);
    } else {
        delete_item(a.sel);
    }
}

/// Handles keys typed in the search box before the EDIT sees them (`repeat`: a held key's repeats).
fn key(vk: u32, repeat: bool) -> bool {
    let a = app();
    let ctrl = unsafe { GetKeyState(VK_CONTROL as i32) } < 0;
    let shift = unsafe { GetKeyState(VK_SHIFT as i32) } < 0;
    let alt = unsafe { GetKeyState(VK_MENU as i32) } < 0;
    if a.hide_anim.is_some() {
        return true; // (going away: nothing on it can be chosen any more)
    }
    let vk = vk as u16;
    if repeat && !repeats(vk, ctrl, alt) {
        // Not again; but a repeat that edits the text, or that we don't handle, is the box's.
        return match vk {
            VK_RETURN | VK_ESCAPE | VK_F5 | VK_APPS => true,
            VK_BACK => a.query.is_empty(),
            VK_DELETE => caret_at_end(),
            VK_LEFT | VK_RIGHT => alt,
            VK_F10 => shift,
            k => {
                ctrl && (matches!(k, 0x31..=0x39 | VK_OEM_COMMA)
                    || [b'U', b'P', b'M'].contains(&(k as u8))
                    || k == b'C' as u16 && !selection_in_edit())
            }
        };
    }
    match vk {
        VK_ESCAPE if a.usage.is_some() => exit_usage(),
        VK_ESCAPE => hide(),
        VK_BACK if a.usage.is_some() && a.query.is_empty() && !ctrl => usage_up(),
        VK_LEFT if a.usage.is_some() && alt => usage_back(),
        VK_RIGHT if a.usage.is_some() && alt => usage_forward(),
        VK_UP if a.usage.is_some() && alt => usage_up(),
        VK_F5 if a.usage.is_some() => usage_refresh(),
        k if ctrl && k == b'U' as u16 => {
            if a.usage.is_some() {
                exit_usage()
            } else {
                act(Act::Usage)
            }
        }
        k if ctrl && k == b'M' as u16 && a.usage.is_some() => toggle_map(),
        VK_RETURN if ctrl && shift => act(Act::RunAs),
        VK_RETURN => act(Act::Open { reveal: ctrl }),
        // With Shift, the rows passed are chosen together.
        VK_DOWN if shift => extend_sel(1),
        VK_UP if shift => extend_sel(-1),
        VK_NEXT if shift => extend_sel(max_rows() as isize),
        VK_PRIOR if shift => extend_sel(-(max_rows() as isize)),
        VK_HOME if shift && a.query.is_empty() => extend_sel(isize::MIN),
        VK_END if shift && a.query.is_empty() => extend_sel(isize::MAX),
        VK_DOWN => move_sel(1),
        VK_UP => move_sel(-1),
        VK_NEXT => move_sel(max_rows() as isize),
        VK_PRIOR => move_sel(-(max_rows() as isize)),
        // The caret's, unless there is no text for it to move in.
        VK_HOME if a.query.is_empty() => move_sel(isize::MIN),
        VK_END if a.query.is_empty() => move_sel(isize::MAX),
        VK_BACK if ctrl => delete_word(),
        // Delete on a result: only with nothing after the caret to delete in the box.
        VK_DELETE if caret_at_end() && (stale() || a.items.get(a.sel).is_some_and(|it| !it.app && !it.calc && it.setting.is_none())) => {
            act(Act::Delete)
        }
        k if ctrl && k == b'P' as u16 => toggle_preview(),
        k if ctrl && k == VK_OEM_COMMA => open_settings(),
        k if ctrl && (0x31..=0x39).contains(&k) => act(Act::Nth((k - 0x30) as usize)),
        VK_APPS => act(Act::Menu),
        VK_F10 if shift => act(Act::Menu),
        k if ctrl && k == b'C' as u16 && !selection_in_edit() => act(Act::Copy),
        _ => return false,
    }
    true
}

/// The caret is at the end of the search box, nothing selected.
fn caret_at_end() -> bool {
    let (mut s, mut e) = (0u32, 0u32);
    unsafe { SendMessageW(app().edit, EM_GETSEL, (&raw mut s) as usize, (&raw mut e) as isize) };
    s == e && e as usize == edit_text(app().edit).encode_utf16().count()
}

fn selection_in_edit() -> bool {
    let (mut s, mut e) = (0u32, 0u32);
    unsafe { SendMessageW(app().edit, EM_GETSEL, (&raw mut s) as usize, (&raw mut e) as isize) };
    s != e
}

/// The system image list index of a file's icon (by extension; the file
/// itself for programs and shortcuts, whose icons are their own).
fn icon_index(it: &Item) -> i32 {
    let a = app();
    let ext = it.name.rsplit_once('.').map(|(_, e)| e.to_lowercase()).unwrap_or_default();
    let prog_icon = it.program.is_some() && {
        let l = it.path.to_lowercase();
        (l.ends_with(".exe") || l.ends_with(".ico")) && Path::new(&it.path).exists()
    };
    let ext = if it.program.is_some() && !prog_icon { "exe".to_string() } else { ext };
    let own = prog_icon || (it.program.is_none() && matches!(ext.as_str(), "exe" | "lnk" | "ico" | "url" | "appref-ms"));
    let key = if it.is_dir {
        "<dir>".to_string()
    } else if own || it.app {
        it.path.clone()
    } else {
        format!(".{ext}")
    };
    if let Some(&i) = a.icons.get(&key) {
        return i;
    }
    let mut fi: SHFILEINFOW = unsafe { std::mem::zeroed() };
    if it.app {
        // A shell item, not a file: its icon by its item id list.
        let mut i = -1;
        let mut pidl = std::ptr::null_mut();
        let p = w(&it.path);
        if unsafe { SHParseDisplayName(p.as_ptr(), std::ptr::null_mut(), &mut pidl, 0, std::ptr::null_mut()) } == 0 && !pidl.is_null() {
            let list = unsafe { SHGetFileInfoW(pidl as *const u16, 0, &mut fi, size_of::<SHFILEINFOW>() as u32, SHGFI_SYSICONINDEX | SHGFI_PIDL) };
            unsafe { ILFree(pidl) };
            if list != 0 {
                if a.images == 0 {
                    a.images = list as HIMAGELIST;
                }
                i = fi.iIcon;
            }
        }
        a.icons.insert(key, i);
        return i;
    }
    let (p, attrs, flags) = if own {
        (w(&it.path), 0, SHGFI_SYSICONINDEX)
    } else if it.is_dir {
        (w("folder"), FILE_ATTRIBUTE_DIRECTORY, SHGFI_SYSICONINDEX | SHGFI_USEFILEATTRIBUTES)
    } else {
        (w(&format!("x.{ext}")), FILE_ATTRIBUTE_NORMAL, SHGFI_SYSICONINDEX | SHGFI_USEFILEATTRIBUTES)
    };
    let list = unsafe { SHGetFileInfoW(p.as_ptr(), attrs, &mut fi, size_of::<SHFILEINFOW>() as u32, flags) };
    if a.images == 0 && list != 0 {
        // The 32 px system list.
        a.images = list as HIMAGELIST;
    }
    let i = if list == 0 { -1 } else { fi.iIcon };
    a.icons.insert(key, i);
    i
}

fn draw_text(dc: HDC, s: &str, r: &mut RECT, flags: u32) {
    // (DrawTextW reads an empty string's pointer anyway: never hand it a dangling one.)
    if s.is_empty() {
        return;
    }
    let ws: Vec<u16> = s.encode_utf16().chain([0]).collect();
    let mut flags = flags | DT_NOPREFIX | DT_SINGLELINE;
    if flags & DT_END_ELLIPSIS != 0 && flags & DT_RTLREADING == 0 && starts_rtl(s) {
        let mut sz = SIZE { cx: 0, cy: 0 };
        unsafe { GetTextExtentPoint32W(dc, ws.as_ptr(), ws.len() as i32 - 1, &mut sz) };
        if sz.cx > r.right - r.left {
            // An Arabic name cut short ends at the left: its dots go there.
            flags |= DT_RTLREADING;
        }
    }
    unsafe { DrawTextW(dc, ws.as_ptr(), ws.len() as i32 - 1, r, flags) };
}

/// Is the first letter of `s` a right-to-left one?
fn starts_rtl(s: &str) -> bool {
    s.chars().find(|c| c.is_alphabetic()).is_some_and(|c| is_arabic(c.encode_utf8(&mut [0; 4])))
}

/// Where the query's plain words show in `name` (UTF-16 ranges, merged).
/// Filters (`type:`, `size:>1gb`, ...) and words found only by spelling or layout fixes mark nothing.
fn matches(name: &[u16], query: &str) -> Vec<(usize, usize)> {
    let low: Vec<u16> = String::from_utf16_lossy(name).to_lowercase().encode_utf16().collect();
    if low.len() != name.len() {
        return Vec::new();
    }
    let mut out: Vec<(usize, usize)> = Vec::new();
    for word in query.split_whitespace().filter(|q| !q.contains(':') && !q.starts_with('-')) {
        let wl: Vec<u16> = word.trim_matches(['"', '*', '?']).to_lowercase().encode_utf16().collect();
        if wl.is_empty() {
            continue;
        }
        if let Some(i) = low.windows(wl.len()).position(|win| win == wl.as_slice()) {
            out.push((i, i + wl.len()));
        }
    }
    out.sort();
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for (a, b) in out {
        match merged.last_mut() {
            Some(last) if a <= last.1 => last.1 = last.1.max(b),
            _ => merged.push((a, b)),
        }
    }
    merged
}

/// A result's name, the part the query matched in the accent color.
/// Right-to-left names and names that don't fit are drawn plain (split
/// pieces would break Arabic joining and the ellipsis).
fn draw_name(dc: HDC, name: &str, mut r: RECT, query: &str, color: u32, accent: u32) {
    let ws: Vec<u16> = name.encode_utf16().collect();
    let rtl = name.chars().any(|c| matches!(c as u32, 0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF));
    let marks = if rtl { Vec::new() } else { matches(&ws, query) };
    let mut sz = SIZE { cx: 0, cy: 0 };
    unsafe { GetTextExtentPoint32W(dc, ws.as_ptr(), ws.len() as i32, &mut sz) };
    unsafe { SetTextColor(dc, color) };
    if marks.is_empty() || sz.cx > r.right - r.left {
        draw_text(dc, name, &mut r, DT_LEFT | DT_END_ELLIPSIS);
        return;
    }
    let mut x = r.left;
    let mut at = 0;
    let piece = |from: usize, to: usize, c: u32, x: &mut i32| {
        if from >= to {
            return;
        }
        let part = &ws[from..to];
        unsafe {
            SetTextColor(dc, c);
            let mut pr = RECT { left: *x, top: r.top, right: r.right, bottom: r.bottom };
            DrawTextW(dc, part.as_ptr(), part.len() as i32, &mut pr, DT_LEFT | DT_NOPREFIX | DT_SINGLELINE);
            let mut ps = SIZE { cx: 0, cy: 0 };
            GetTextExtentPoint32W(dc, part.as_ptr(), part.len() as i32, &mut ps);
            *x += ps.cx;
        }
    };
    for &(a, b) in &marks {
        piece(at, a, color, &mut x);
        piece(a, b, accent, &mut x);
        at = b;
    }
    piece(at, ws.len(), color, &mut x);
}

/// `s`'s width in `font`.
fn text_w(dc: HDC, font: HFONT, s: &str) -> i32 {
    let ws: Vec<u16> = s.encode_utf16().collect();
    let mut sz = SIZE { cx: 0, cy: 0 };
    unsafe {
        let old = SelectObject(dc, font);
        GetTextExtentPoint32W(dc, ws.as_ptr(), ws.len() as i32, &mut sz);
        SelectObject(dc, old);
    }
    sz.cx
}

/// The footer's keys: each key in a small cap, its action beside it, read
/// right to left from `right`. Hints that don't fit are left out, last first.
fn draw_keys(dc: HDC, hints: &[(&str, &str)], left: i32, right: i32, top: i32, bottom: i32, t: &Theme) {
    let a = app();
    let (pad, gap, inner) = (scale(6), scale(16), scale(5));
    let width = |k: &str, l: &str| text_w(dc, a.fonts.ui, l) + if k.is_empty() { 0 } else { text_w(dc, a.fonts.sub, k) + 2 * pad + inner };
    let mut shown = hints.len();
    while shown > 0 && hints[..shown].iter().map(|(k, l)| width(k, l) + gap).sum::<i32>() - gap > right - left {
        shown -= 1;
    }
    let mid = (top + bottom) / 2;
    let mut x = right;
    for &(k, l) in &hints[..shown] {
        if !k.is_empty() {
            let kw = text_w(dc, a.fonts.sub, k) + 2 * pad;
            let cap = RECT { left: x - kw, top: mid - scale(10), right: x, bottom: mid + scale(10) };
            round_fill(dc, &cap, t.input, scale(8));
            round_stroke(dc, &cap, t.border, scale(8));
            unsafe {
                SelectObject(dc, a.fonts.sub);
                SetTextColor(dc, t.text);
            }
            let mut kr = cap;
            draw_text(dc, k, &mut kr, DT_CENTER | DT_VCENTER);
            x -= kw + inner;
        }
        let lw = text_w(dc, a.fonts.ui, l);
        unsafe {
            SelectObject(dc, a.fonts.ui);
            SetTextColor(dc, t.sub);
        }
        let mut lr = RECT { left: x - lw, top, right: x, bottom };
        draw_text(dc, l, &mut lr, DT_RIGHT | DT_VCENTER | DT_RTLREADING);
        x -= lw + gap;
    }
}

fn fill(dc: HDC, r: &RECT, color: u32) {
    unsafe {
        let b = CreateSolidBrush(color);
        FillRect(dc, r, b);
        DeleteObject(b);
    }
}

/// A rounded rectangle path for GDI+ (`d`: the corners' diameter).
unsafe fn round_path(r: &RECT, d: i32) -> *mut gdip::GpPath {
    let (x, y, w, h) = (r.left as f32, r.top as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32);
    let d = (d as f32).min(w).min(h).max(0.0);
    let mut path = std::ptr::null_mut();
    unsafe {
        gdip::GdipCreatePath(gdip::FillModeAlternate, &mut path);
        if d < 1.0 {
            gdip::GdipAddPathRectangle(path, x, y, w, h);
        } else {
            gdip::GdipAddPathArc(path, x, y, d, d, 180.0, 90.0);
            gdip::GdipAddPathArc(path, x + w - d, y, d, d, 270.0, 90.0);
            gdip::GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
            gdip::GdipAddPathArc(path, x, y + h - d, d, d, 90.0, 90.0);
        }
        gdip::GdipClosePathFigure(path);
    }
    path
}

/// GDI+ on `dc`, smoothed (GDI's RoundRect has jagged corners).
unsafe fn smooth(dc: HDC) -> *mut gdip::GpGraphics {
    let mut g = std::ptr::null_mut();
    unsafe {
        gdip::GdipCreateFromHDC(dc, &mut g);
        gdip::GdipSetSmoothingMode(g, gdip::SmoothingModeAntiAlias);
        gdip::GdipSetPixelOffsetMode(g, gdip::PixelOffsetModeHalf);
    }
    g
}

/// COLORREF to GDI+'s opaque ARGB.
fn argb(c: u32) -> u32 {
    0xFF00_0000 | ((c & 0xFF) << 16) | (c & 0xFF00) | ((c >> 16) & 0xFF)
}

/// A filled rounded rectangle with smooth corners (`radius`: the corners' diameter).
fn round_fill(dc: HDC, r: &RECT, color: u32, radius: i32) {
    round_fill_alpha(dc, r, color, radius, 255);
}

fn round_fill_alpha(dc: HDC, r: &RECT, color: u32, radius: i32, alpha: u8) {
    unsafe {
        let g = smooth(dc);
        let mut b = std::ptr::null_mut();
        gdip::GdipCreateSolidFill(argb(color) & 0x00FF_FFFF | (alpha as u32) << 24, &mut b);
        let p = round_path(r, radius);
        gdip::GdipFillPath(g, b.cast(), p);
        gdip::GdipDeletePath(p);
        gdip::GdipDeleteBrush(b.cast());
        gdip::GdipDeleteGraphics(g);
    }
}

/// A 1px rounded outline, inside `r`.
fn round_stroke(dc: HDC, r: &RECT, color: u32, radius: i32) {
    unsafe {
        let g = smooth(dc);
        let mut pen = std::ptr::null_mut();
        gdip::GdipCreatePen1(argb(color), 1.0, gdip::UnitPixel, &mut pen);
        let inner = RECT { left: r.left, top: r.top, right: r.right - 1, bottom: r.bottom - 1 };
        let p = round_path(&inner, radius);
        gdip::GdipDrawPath(g, pen, p);
        gdip::GdipDeletePath(p);
        gdip::GdipDeletePen(pen);
        gdip::GdipDeleteGraphics(g);
    }
}

/// The strip under the search box where the line of late results runs.
fn busy_strip(cw: i32) -> RECT {
    let bottom = scale(HEAD);
    RECT { left: scale(8) + scale(R) / 2, top: bottom - scale(6), right: cw - scale(8) - scale(R) / 2, bottom: bottom - scale(4) }
}

/// Results are late: a short line runs under the search box, from the right as Arabic reads.
fn paint_busy(dc: HDC, cw: i32, t: &Theme) {
    let Some(t0) = app().busy else { return };
    let track = busy_strip(cw);
    let on = eased(t0, 160);
    round_fill(dc, &track, mix(t.bg, t.line, on), PILL);
    let at = (t0.elapsed().as_millis() as u64 % BUSY_PASS_MS) as f32 / BUSY_PASS_MS as f32;
    let (l, r) = (track.left, track.right);
    let x = r - ((r - l + (r - l) / 4) as f32 * at) as i32;
    let part = RECT { left: x.max(l), right: (x + (r - l) / 4).min(r), ..track };
    if part.right > part.left {
        round_fill(dc, &part, mix(t.bg, t.accent, on), PILL);
    }
}

fn paint() {
    let a = app();
    let t = theme(a.light);
    let mut ps: PAINTSTRUCT = unsafe { std::mem::zeroed() };
    let hdc = unsafe { BeginPaint(a.hwnd, &mut ps) };
    let mut rc: RECT = unsafe { std::mem::zeroed() };
    unsafe { GetClientRect(a.hwnd, &mut rc) };
    let (cw, ch) = (rc.right, rc.bottom);
    // Only that line moves: it can run for long (`dupe:`), so the rest isn't drawn for it.
    let strip = busy_strip(cw);
    let p = ps.rcPaint;
    if p.left >= strip.left && p.right <= strip.right && p.top >= strip.top && p.bottom <= strip.bottom {
        unsafe {
            let dc = CreateCompatibleDC(hdc);
            let bmp = CreateCompatibleBitmap(hdc, cw, strip.bottom);
            let old = SelectObject(dc, bmp);
            fill(dc, &strip, t.bg);
            paint_busy(dc, cw, &t);
            BitBlt(hdc, strip.left, strip.top, strip.right - strip.left, strip.bottom - strip.top, dc, strip.left, strip.top, SRCCOPY);
            SelectObject(dc, old);
            DeleteObject(bmp);
            DeleteDC(dc);
            EndPaint(a.hwnd, &ps);
        }
        return;
    }
    // The results take the left WIDTH; the preview, if any, the rest.
    let pane_now = pane();
    let lw = if pane_now == Pane::None { cw } else { list_w() };
    unsafe {
        let dc = CreateCompatibleDC(hdc);
        let bmp = CreateCompatibleBitmap(hdc, cw, ch);
        let old = SelectObject(dc, bmp);
        SetBkMode(dc, TRANSPARENT as i32);
        fill(dc, &rc, t.bg);

        // The search box.
        let head = scale(HEAD);
        let mut boxr = RECT { left: scale(8), top: scale(8), right: cw - scale(8), bottom: head - scale(8) };
        round_fill(dc, &boxr, t.input, scale(R));
        SelectObject(dc, a.fonts.glyph);
        SetTextColor(dc, t.accent);
        boxr.left = scale(20);
        boxr.right = scale(48);
        draw_text(dc, "\u{E721}", &mut boxr, DT_CENTER | DT_VCENTER);
        // The preview button: lit while the preview is on.
        let tr = toggle_rect();
        let on = side() == Pane::Preview;
        round_fill(dc, &tr, if on { t.sel } else { mix(t.input, t.hover, lit(Lit::Btn(Btn::Toggle))) }, scale(R));
        let mut tg = tr;
        SetTextColor(dc, if on { t.accent } else { mix(t.sub, t.text, lit(Lit::Btn(Btn::Toggle))) });
        draw_text(dc, "\u{E8A1}", &mut tg, DT_CENTER | DT_VCENTER);
        // The disk usage button: lit while that view is up.
        let ur = usage_rect();
        let glow = lit(Lit::Btn(Btn::Usage));
        round_fill(dc, &ur, if a.usage.is_some() { t.sel } else { mix(t.input, t.hover, glow) }, scale(R));
        let mut ug = ur;
        SetTextColor(dc, if a.usage.is_some() { t.accent } else { mix(t.sub, t.text, glow) });
        draw_text(dc, "\u{EB05}", &mut ug, DT_CENTER | DT_VCENTER);

        paint_busy(dc, cw, &t);

        // The ready-made searches, while the box is empty.
        if chips_shown() {
            SelectObject(dc, a.fonts.ui);
            for (i, r) in chip_rects().iter().enumerate() {
                let glow = lit(Lit::Btn(Btn::Chip(i)));
                round_fill(dc, r, mix(t.chip, t.sel, glow), PILL);
                // The glyph at the start (right), the label after it.
                let mut gr = RECT { left: r.right - scale(12 + CHIP_GLYPH), top: r.top, right: r.right - scale(10), bottom: r.bottom };
                SelectObject(dc, a.fonts.glyph_chip);
                SetTextColor(dc, mix(t.sub, t.accent, glow));
                draw_text(dc, CHIPS[i].2, &mut gr, DT_CENTER | DT_VCENTER);
                SelectObject(dc, a.fonts.ui);
                SetTextColor(dc, mix(t.text, t.accent, glow));
                let mut tr = RECT { left: r.left + scale(12), top: r.top, right: r.right - scale(12 + CHIP_GLYPH), bottom: r.bottom };
                draw_text(dc, CHIPS[i].0, &mut tr, DT_CENTER | DT_VCENTER | DT_RTLREADING);
            }
        } else if a.usage.is_some() {
            // The map's button, at the other end of the strip.
            let mr = map_btn_rect();
            if mr.right > 0 {
                let on = pane_now == Pane::Map;
                let glow = lit(Lit::Btn(Btn::Map));
                round_fill(dc, &mr, if on { t.sel } else { mix(t.chip, t.sel, glow) }, PILL);
                SetTextColor(dc, if on { t.accent } else { mix(t.sub, t.accent, glow) });
                SelectObject(dc, a.fonts.glyph_chip);
                let mut gr = RECT { left: mr.right - scale(12 + CHIP_GLYPH), top: mr.top, right: mr.right - scale(10), bottom: mr.bottom };
                draw_text(dc, "\u{F0E2}", &mut gr, DT_CENTER | DT_VCENTER);
                SelectObject(dc, a.fonts.ui);
                if !on {
                    SetTextColor(dc, mix(t.text, t.accent, glow));
                }
                let mut lr = RECT { left: mr.left + scale(12), top: mr.top, right: mr.right - scale(12 + CHIP_GLYPH), bottom: mr.bottom };
                draw_text(dc, MAP_LABEL, &mut lr, DT_CENTER | DT_VCENTER | DT_RTLREADING);
            }
            // Interactive breadcrumbs for the disk usage view.
            SelectObject(dc, a.fonts.ui);
            let crumbs = crumb_rects();
            let last = crumbs.len().saturating_sub(1);
            for (i, (r, label, _)) in crumbs.iter().enumerate() {
                let glow = lit(Lit::Btn(Btn::Crumb(i)));
                round_fill(dc, r, mix(t.chip, t.sel, glow), PILL);
                SetTextColor(dc, if i == last { t.accent } else { mix(t.text, t.accent, glow) });
                let mut tr = *r;
                let display = if i == 0 { label.clone() } else { ltr(label) };
                draw_text(dc, &display, &mut tr, DT_CENTER | DT_VCENTER | DT_RTLREADING);
                if i < last {
                    let mut sr = RECT { left: r.left - scale(16), top: r.top, right: r.left, bottom: r.bottom };
                    SetTextColor(dc, t.sub);
                    draw_text(dc, "‹", &mut sr, DT_CENTER | DT_VCENTER);
                }
            }
        }

        // Results.
        let head = self::head();
        let mut y = head;
        if !a.items.is_empty() {
            fill(dc, &RECT { left: 0, top: y, right: cw, bottom: y + 1 }, t.line);
            y += scale(PAD) / 2;
        }
        let list_top = y;
        if std::mem::take(&mut a.snap_list) {
            a.sel_glide = Glide::at(a.sel as f32);
            a.top_glide = Glide::at(a.top as f32);
        } else if a.sel_glide.aim(a.sel as f32, SEL_MS) | a.top_glide.aim(a.top as f32, SCROLL_MS) {
            anim_start();
        }
        let rh = scale(row_h());
        let top_f = a.top_glide.now(SCROLL_MS);
        let first = top_f.floor() as usize;
        // Mid-scroll the rows sit part of a row up, and the list's edges cut them.
        y -= ((top_f - first as f32) * rh as f32).round() as i32;
        // A deleted row fades in its place, and the ones below come up over it.
        let gap = a.gone_row.as_ref().map_or(0.0, |(t0, ..)| 1.0 - eased(*t0, DELETE_MS));
        let rows = max_rows();
        let shown = (((a.items.len() as f32 + gap).min(rows as f32)) * rh as f32) as i32;
        SaveDC(dc);
        IntersectClipRect(dc, 0, list_top, lw, list_top + shown);
        if let Some((t0, side)) = a.list_slide {
            let dx = side as f32 * (1.0 - eased(t0, LIST_MS)) * scale(28) as f32;
            SetViewportOrgEx(dc, dx.round() as i32, 0, std::ptr::null_mut());
        }
        let many = several();
        if many {
            // The others chosen with the selected row, each on its own fill.
            for i in a.picks.rows().filter(|&i| i != a.sel && i >= first && i <= first + rows) {
                let ry = y + (i - first) as i32 * rh;
                round_fill(dc, &RECT { left: scale(8), top: ry, right: lw - scale(8), bottom: ry + rh }, t.sel, scale(R));
            }
        }
        if !a.items.is_empty() {
            let sy = list_top + ((a.sel_glide.now(SEL_MS) - top_f) * rh as f32).round() as i32;
            let row = RECT { left: scale(8), top: sy, right: lw - scale(8), bottom: sy + rh };
            round_fill(dc, &row, t.sel, scale(R));
            let inset = rh * 3 / 10;
            let bar = RECT { left: row.left, top: row.top + inset, right: row.left + scale(3), bottom: row.bottom - inset };
            round_fill(dc, &bar, t.accent, PILL);
        }
        if let Some((_, i, it)) = &a.gone_row
            && *i >= first
            && *i <= first + rows
        {
            let ry = y + (*i - first) as i32 * rh;
            draw_row(dc, &t, it, ry, lw);
            let on = if *i == a.sel { t.sel } else { t.bg };
            veil(dc, &RECT { left: scale(12), top: ry, right: lw - scale(12), bottom: ry + rh }, on, ((1.0 - gap * gap) * 255.0) as u8);
        }
        for i in first..(first + rows + 1).min(a.items.len()) {
            let ry = y + (i - first) as i32 * rh + if a.gone_row.as_ref().is_some_and(|(_, g, _)| i >= *g) { (gap * rh as f32) as i32 } else { 0 };
            let glow = lit(Lit::Row(i));
            if i != a.sel && glow > 0.0 && !(many && a.picks.has(i)) {
                round_fill(dc, &RECT { left: scale(8), top: ry, right: lw - scale(8), bottom: ry + rh }, mix(t.bg, t.hover, glow), scale(R));
            }
            draw_row(dc, &t, &a.items[i], ry, lw);
        }
        RestoreDC(dc, -1);
        if let Some((t0, _)) = a.list_slide {
            veil(dc, &RECT { left: 0, top: list_top, right: lw, bottom: list_top + shown }, t.bg, left_alpha(t0, LIST_MS));
        }

        // A thin scroll mark at the list's edge, when there is more than shows; wider under the mouse.
        if let Some((_, _, top, h)) = bar_geom() {
            let glow = lit(Lit::Bar);
            let wd = scale(3) + (glow * scale(4) as f32).round() as i32;
            round_fill(dc, &RECT { left: lw - scale(2) - wd, top, right: lw - scale(2), bottom: top + h }, mix(t.border, t.sub, glow), PILL);
        }

        // Nothing found: say so in the middle, under a large search glyph.
        if nothing_found() {
            let top = head + scale(14);
            SelectObject(dc, a.fonts.glyph_large);
            SetTextColor(dc, t.border);
            let mut gr = RECT { left: 0, top, right: cw, bottom: top + scale(44) };
            draw_text(dc, "\u{E721}", &mut gr, DT_CENTER | DT_VCENTER);
            SelectObject(dc, a.fonts.ui);
            SetTextColor(dc, t.sub);
            let msg = if a.status.starts_with(&results_ar(0)) { results_ar(0) } else { a.status.clone() };
            let mut mr = RECT { left: scale(24), top: top + scale(50), right: cw - scale(24), bottom: top + scale(74) };
            draw_text(dc, &msg, &mut mr, DT_CENTER | DT_VCENTER | DT_RTLREADING | DT_END_ELLIPSIS);
        }

        // Footer: the count at the right; the keys, each in a small cap, at the left.
        let fy = ch - scale(FOOT);
        let has_foot = has_foot();
        if has_foot {
            // (mid-resize the list can reach under it)
            fill(dc, &RECT { left: 0, top: fy, right: cw, bottom: ch }, t.bg);
            fill(dc, &RECT { left: 0, top: fy, right: cw, bottom: fy + 1 }, t.line);
            SelectObject(dc, a.fonts.ui);
            SetTextColor(dc, t.sub);
            let mut fr = RECT { left: scale(16), top: fy, right: cw - scale(16), bottom: ch };
            // (just copied: that is said first)
            let status = if many && a.copied.is_none() { picks_status() } else { a.status.clone() };
            draw_text(dc, &status, &mut fr, DT_RIGHT | DT_VCENTER | DT_RTLREADING | DT_END_ELLIPSIS);
            // Disk usage: only the keys that do something here (a drive can't be deleted, and nothing is above them all).
            let root = a.usage.as_ref().is_some_and(|(dir, _)| dir == "/");
            let picked = a.items.get(a.sel);
            let in_usage: Vec<(&str, &str)> = [
                (picked.is_some(), "Enter", if picked.is_some_and(|it| it.is_dir) { "فتح المجلد" } else { "فتح" }),
                (!root, "Backspace", "للأعلى"),
                (map_fits(), "Ctrl+M", "الخريطة"),
                (picked.is_some() && !root, "Delete", "حذف"),
                (true, "Esc", "رجوع للبحث"),
            ]
            .into_iter()
            .filter_map(|(on, key, what)| on.then_some((key, what)))
            .collect();
            let hints: &[(&str, &str)] = if many && root {
                &[("Ctrl+C", "نسخ المسارات")]
            } else if many {
                &[("Ctrl+C", "نسخ المسارات"), ("Delete", "إلى السلة"), ("", "اسحبها معاً إلى أي برنامج")]
            } else if a.usage.is_some() {
                &in_usage
            } else if a.items.get(a.sel).is_some_and(|it| it.calc) {
                &[("Enter", "نسخ الناتج"), ("Ctrl+1..9", "تشغيل سريع")]
            } else if a.items.get(a.sel).is_some_and(|it| it.setting.is_some()) {
                &[("Enter", "فتح الإعداد"), ("Ctrl+1..9", "تشغيل سريع")]
            } else if a.items.get(a.sel).is_some_and(|it| it.program.is_some()) {
                &[("Delete", "إزالة البرنامج"), ("Enter", "مجلد التثبيت")]
            } else if a.items.get(a.sel).is_some_and(|it| it.leftover) {
                &[("Enter", "عرض البقايا"), ("Delete", "إخفاء هذا الصف")]
            } else if a.items.get(a.sel).is_some_and(|it| it.history) {
                &[("Enter", "للبحث"), ("Delete", "للحذف من السجل")]
            } else if a.items.get(a.sel).is_some_and(|it| it.app) {
                &[("Enter", "فتح"), ("Ctrl+Shift+Enter", "كمسؤول"), ("Ctrl+1..9", "تشغيل سريع")]
            } else if a.items.get(a.sel).is_some_and(runnable) {
                &[("Enter", "فتح"), ("Ctrl+Shift+Enter", "كمسؤول"), ("Ctrl+Enter", "المجلد"), ("Delete", "حذف")]
            } else if !a.items.is_empty() {
                &[("Enter", "فتح"), ("Ctrl+Enter", "المجلد"), ("Ctrl+P", "المعاينة"), ("Delete", "حذف"), ("", "اسحب الملف إلى أي برنامج")]
            } else {
                &[]
            };
            let status_w = text_w(dc, a.fonts.ui, &status);
            draw_keys(dc, hints, scale(16), cw - scale(16) - status_w - scale(24), fy, ch, &t);
        }

        // The preview pane (sliding in from its side, while the window widens over it).
        let pane = RECT { left: lw, top: list_top - scale(PAD) / 2 + 1, right: cw, bottom: if has_foot { fy } else { ch } };
        if pane_now != Pane::None {
            SaveDC(dc);
            IntersectClipRect(dc, pane.left, pane.top, pane.right, pane.bottom);
            if let Some(t0) = a.pane_anim {
                SetViewportOrgEx(dc, ((1.0 - eased(t0, PANE_MS)) * scale(24) as f32).round() as i32, 0, std::ptr::null_mut());
            }
        }
        if pane_now == Pane::Map {
            fill(dc, &RECT { left: lw, top: pane.top, right: lw + 1, bottom: pane.bottom }, t.line);
            paint_map(dc, &t);
        }
        if pane_now == Pane::Preview && !has_preview(&a.items[a.sel]) {
            fill(dc, &RECT { left: lw, top: pane.top, right: lw + 1, bottom: pane.bottom }, t.line);
            paint_note(dc, &t, &a.items[a.sel], &RECT { left: lw, right: lw + side_w(), ..pane });
        } else if pane_now == Pane::Preview {
            let it = &a.items[a.sel];
            let bottom = if has_foot { fy } else { ch };
            fill(dc, &RECT { left: lw, top: list_top - scale(PAD) / 2 + 1, right: lw + 1, bottom }, t.line);
            // (laid out at its full width, so the widening window uncovers it rather than squeezing it)
            let (px, pr) = (lw + scale(16), lw + side_w() - scale(16));
            let info_h = scale(84);
            let area = RECT { left: px, top: list_top + scale(4), right: pr, bottom: bottom - info_h - scale(8) };
            let shown = a.preview.as_ref().filter(|p| p.path == it.path);
            match shown {
                Some(Preview { text: Some(lines), .. }) => {
                    round_fill(dc, &area, t.input, scale(R));
                    SelectObject(dc, a.fonts.mono);
                    SetTextColor(dc, t.text);
                    let lh = scale(16);
                    let mut ly = area.top + scale(8);
                    for l in lines {
                        if ly + lh > area.bottom - scale(6) {
                            break;
                        }
                        let mut lr = RECT { left: area.left + scale(10), top: ly, right: area.right - scale(8), bottom: ly + lh };
                        draw_text(dc, l, &mut lr, DT_LEFT | DT_END_ELLIPSIS | DT_EXPANDTABS);
                        ly += lh;
                    }
                    if let Some(t0) = a.preview_anim {
                        veil(dc, &area, t.bg, left_alpha(t0, PREVIEW_MS));
                    }
                }
                Some(p) if !p.bitmap.is_null() => {
                    draw_bitmap(dc, p.bitmap, &area, (a.preview_anim.map_or(1.0, |t0| eased(t0, PREVIEW_MS)) * 255.0) as u8)
                }
                _ => {}
            }
            // What it is.
            let mut iy = bottom - info_h;
            SelectObject(dc, a.fonts.name);
            SetTextColor(dc, t.text);
            let mut nr = RECT { left: px, top: iy, right: pr - scale(34), bottom: iy + scale(22) };
            draw_text(dc, &it.name, &mut nr, DT_LEFT | DT_END_ELLIPSIS);
            iy += scale(24);
            SelectObject(dc, a.fonts.sub);
            SetTextColor(dc, t.sub);
            let kind = shown.map(|p| p.kind.as_str()).unwrap_or("");
            let size = it.size.map(human_size).unwrap_or_default();
            for line in [kind.to_string(), size, local_time(it.mtime)] {
                if line.is_empty() {
                    continue;
                }
                let mut lr = RECT { left: px, top: iy, right: pr, bottom: iy + scale(18) };
                draw_text(dc, &line, &mut lr, DT_LEFT | DT_END_ELLIPSIS);
                iy += scale(19);
            }
        }

        // The preview's close button, over its corner.
        if pane_now == Pane::Preview {
            let cr = close_rect();
            let glow = lit(Lit::Btn(Btn::Close));
            round_fill(dc, &cr, mix(t.input, t.hover, glow), PILL);
            SelectObject(dc, a.fonts.glyph_small);
            SetTextColor(dc, mix(t.sub, t.text, glow));
            let mut c = cr;
            draw_text(dc, "\u{E711}", &mut c, DT_CENTER | DT_VCENTER);
        }
        if pane_now != Pane::None {
            RestoreDC(dc, -1);
            if let Some(t0) = a.pane_anim {
                veil(dc, &pane, t.bg, left_alpha(t0, PANE_MS));
            }
        }

        BitBlt(hdc, 0, 0, cw, ch, dc, 0, 0, SRCCOPY);
        SelectObject(dc, old);
        DeleteObject(bmp);
        DeleteDC(dc);
        EndPaint(a.hwnd, &ps);
    }
}

/// One result, its top at `y`, in a list `lw` wide.
fn draw_row(dc: HDC, t: &Theme, it: &Item, y: i32, lw: i32) {
    let a = app();
    let rh = scale(row_h());
    let left = scale(62);
    let mut right = lw - scale(20);
    let mut icon = RECT { left: scale(22), top: y, right: scale(50), bottom: y + rh };
    // Just copied: a check comes over its icon.
    let mark =
        a.copied.as_ref().filter(|(_, p, _)| (*p == it.path || p.lines().any(|p| p == it.path)) && !it.history).map_or(0.0, |&(t0, _, leaving)| {
            let e = eased(t0, COPIED_MS);
            if leaving { 1.0 - e } else { e }
        });
    unsafe {
        let glyph = if it.history {
            "\u{E81C}"
        } else if it.leftover {
            "\u{E74D}"
        } else if it.calc {
            "\u{E8EF}"
        } else if it.setting.is_some() {
            "\u{E713}"
        } else {
            ""
        };
        if !glyph.is_empty() {
            // Not files: a glyph in place of an icon.
            SelectObject(dc, a.fonts.glyph);
            SetTextColor(dc, if it.history { t.sub } else { t.accent });
            draw_text(dc, glyph, &mut icon, DT_CENTER | DT_VCENTER);
        } else {
            let idx = icon_index(it);
            if idx >= 0 && a.images != 0 {
                let hi = ImageList_GetIcon(a.images, idx, ILD_NORMAL);
                if !hi.is_null() {
                    let s = scale(28);
                    DrawIconEx(dc, scale(22), y + (rh - s) / 2, hi, s, s, 0, std::ptr::null_mut(), DI_NORMAL);
                    DestroyIcon(hi);
                }
            }
        }
        if mark > 0.0 {
            // It grows a little as it comes.
            let half = (scale(14) as f32 * (0.7 + 0.3 * mark)).round() as i32;
            let (cx, cy) = ((icon.left + icon.right) / 2, (icon.top + icon.bottom) / 2);
            let disc = RECT { left: cx - half, top: cy - half, right: cx + half, bottom: cy + half };
            round_fill_alpha(dc, &disc, t.accent, PILL, (mark * 255.0) as u8);
            if mark > 0.4 {
                SelectObject(dc, a.fonts.glyph_chip);
                SetTextColor(dc, on_accent(a.light));
                draw_text(dc, "\u{E73E}", &mut icon, DT_CENTER | DT_VCENTER);
            }
        }
        if row_h() == HIST_ROW {
            // One line: a past search, or what a removed program left.
            if it.leftover {
                SelectObject(dc, a.fonts.ui);
                SetTextColor(dc, t.sub);
                let mut dr = RECT { left: right - text_w(dc, a.fonts.ui, &it.dir), top: y, right, bottom: y + rh };
                draw_text(dc, &it.dir, &mut dr, DT_RIGHT | DT_VCENTER | DT_RTLREADING);
                right = dr.left - scale(12);
            }
            SelectObject(dc, a.fonts.name);
            SetTextColor(dc, t.text);
            let mut r1 = RECT { left, top: y, right, bottom: y + rh };
            draw_text(dc, &it.name, &mut r1, DT_LEFT | DT_VCENTER | DT_END_ELLIPSIS);
            return;
        }
        // Size and date at the right of the row.
        if it.size.is_some() || it.mtime != 0 {
            let col = scale(140);
            SelectObject(dc, a.fonts.sub);
            SetTextColor(dc, t.sub);
            let mut s1 = RECT { left: right - col, top: y + scale(8), right, bottom: y + scale(27) };
            draw_text(dc, &it.size.map(human_size).unwrap_or_default(), &mut s1, DT_RIGHT);
            let mut s2 = RECT { left: right - col, top: y + scale(27), right, bottom: y + scale(45) };
            draw_text(dc, &local_time(it.mtime), &mut s2, DT_RIGHT);
            right -= col + scale(10);
        }
        // A known cache: say it is safe to delete, at the end of the name line.
        let mut name_right = right;
        if it.cache {
            let label = "آمن للحذف";
            let tag = RECT { left: right - text_w(dc, a.fonts.ui, label) - scale(16), top: y + scale(8), right, bottom: y + scale(26) };
            round_fill(dc, &tag, t.safe_bg, PILL);
            SelectObject(dc, a.fonts.ui);
            SetTextColor(dc, t.safe);
            let mut tr = tag;
            draw_text(dc, label, &mut tr, DT_CENTER | DT_VCENTER | DT_RTLREADING);
            name_right = tag.left - scale(8);
        }
        // Name, then the folder.
        SelectObject(dc, a.fonts.name);
        SetTextColor(dc, t.text);
        let r1 = RECT { left, top: y + scale(6), right: name_right, bottom: y + scale(27) };
        draw_name(dc, &it.name, r1, &a.query, t.text, t.accent);
        SelectObject(dc, a.fonts.sub);
        SetTextColor(dc, t.sub);
        let mut r2 = RECT { left, top: y + scale(27), right, bottom: y + scale(45) };
        // The disk usage view: its part of the folder, as a bar.
        if a.usage.is_some() {
            let pct = format!("{:.1}%", it.share * 100.0);
            let span = (right - left - scale(64)).max(scale(20));
            let track = RECT { left, top: y + scale(32), right: left + span, bottom: y + scale(40) };
            round_fill(dc, &track, t.line, PILL);
            let grow = a.bars_anim.map_or(1.0, |t0| eased(t0, BARS_MS));
            let part = it.share_from + (it.share - it.share_from) * grow;
            let fillw = (span as f32 * part.clamp(0.0, 1.0)) as i32;
            if fillw > 0 {
                let bar = RECT { left, top: track.top, right: left + fillw.max(scale(4)), bottom: track.bottom };
                round_fill(dc, &bar, t.accent, PILL);
            }
            let mut pr2 = RECT { left: left + span + scale(8), top: y + scale(27), right, bottom: y + scale(45) };
            draw_text(dc, &pct, &mut pr2, DT_LEFT);
        } else {
            draw_text(dc, &it.dir, &mut r2, DT_LEFT | DT_PATH_ELLIPSIS);
        }
    }
}

/// Text on the accent color.
fn on_accent(light: bool) -> u32 {
    if light { rgb(0xFFFFFF) } else { rgb(0x111214) }
}

/// Beside a row that has no file: what it is, and what Enter does with it.
fn paint_note(dc: HDC, t: &Theme, it: &Item, area: &RECT) {
    let a = app();
    let (glyph, lines) = if it.calc {
        ("\u{E8EF}", vec![ltr(a.query.trim()), "Enter ينسخ الناتج".to_string()])
    } else if it.setting.is_some() {
        ("\u{E713}", vec!["صفحة في إعدادات Windows".to_string(), "Enter يفتحها".to_string()])
    } else if it.leftover {
        ("\u{E74D}", vec![it.dir.clone(), "Enter يعرضها لتختار ما تحذفه".to_string()])
    } else {
        ("\u{E81C}", vec!["بحث سابق".to_string(), "Enter يعيده".to_string()])
    };
    let (left, right) = (area.left + scale(20), area.right - scale(20));
    let mut y = area.top + (area.bottom - area.top - scale(132)) / 2;
    unsafe {
        SelectObject(dc, a.fonts.glyph_large);
        SetTextColor(dc, t.accent);
        let mut gr = RECT { left, top: y, right, bottom: y + scale(48) };
        draw_text(dc, glyph, &mut gr, DT_CENTER | DT_VCENTER);
        y += scale(58);
        SelectObject(dc, a.fonts.name);
        SetTextColor(dc, t.text);
        let mut nr = RECT { left, top: y, right, bottom: y + scale(24) };
        draw_text(dc, &it.name, &mut nr, DT_CENTER | DT_VCENTER | DT_END_ELLIPSIS);
        y += scale(28);
        SelectObject(dc, a.fonts.ui);
        SetTextColor(dc, t.sub);
        for l in &lines {
            let mut lr = RECT { left, top: y, right, bottom: y + scale(22) };
            draw_text(dc, l, &mut lr, DT_CENTER | DT_VCENTER | DT_RTLREADING | DT_END_ELLIPSIS);
            y += scale(23);
        }
    }
}

const MAP_LABEL: &str = "الخريطة";
/// The map's line of text under it: what is under the mouse, or selected.
const MAP_CAPTION: i32 = 26;
/// The smallest rectangle worth its own place (96 DPI), and the most of them; the rest go together.
const TILE_MIN: (i32, i32) = (46, 30);
const TILES_MAX: usize = 60;

/// One rectangle of the map, in pixels from its corner.
#[derive(Clone, Debug)]
struct Tile {
    r: [f32; 4],
    /// The result it stands for (the first of them, for `rest` small ones together).
    item: usize,
    rest: usize,
    name: String,
    size: u64,
    dir: bool,
    cache: bool,
}

/// Which results get a rectangle of their own, largest first, when one of at least `min` (a part
/// of the whole) is worth showing; the others share the last one. (their indexes, the others' size)
fn map_split(sizes: &[u64], total: u64, min: f64) -> (Vec<usize>, Vec<usize>) {
    let mut order: Vec<usize> = (0..sizes.len()).filter(|&i| sizes[i] > 0).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(sizes[i]));
    let own = order.iter().take(TILES_MAX).take_while(|&&i| sizes[i] as f64 >= min * total as f64).count().max(1).min(order.len());
    // (one left over is itself, however small)
    let own = if order.len() - own == 1 { order.len() } else { own };
    let rest = order.split_off(own);
    (order, rest)
}

/// Where the map is, beside the results (laid out at its full size while the window still grows).
fn map_area() -> RECT {
    let a = app();
    let mut rc: RECT = unsafe { std::mem::zeroed() };
    unsafe { GetClientRect(a.hwnd, &mut rc) };
    let bottom = if a.win_t0.is_some() { a.win_to.bottom - a.win_to.top } else { rc.bottom };
    let left = list_w();
    RECT {
        left: left + scale(12),
        top: head() + scale(PAD) / 2 + scale(2),
        right: left + side_w() - scale(12),
        bottom: bottom - scale(FOOT) - scale(MAP_CAPTION) - scale(4),
    }
}

/// The folder's contents as rectangles, from the sizes already listed.
fn map_tiles() -> Vec<Tile> {
    let a = app();
    let area = map_area();
    let (w, h) = ((area.right - area.left).max(1) as f64, (area.bottom - area.top).max(1) as f64);
    let sizes: Vec<u64> = a.items.iter().map(|it| it.size.unwrap_or(0)).collect();
    let listed: u64 = sizes.iter().sum();
    let total = a.usage.as_ref().map_or(listed, |(_, t)| *t).max(listed);
    let min = (scale(TILE_MIN.0) * scale(TILE_MIN.1)) as f64 / (w * h);
    let (mut own, mut rest) = map_split(&sizes, total, min);
    let (small, rects) = loop {
        // (what a very large folder has past the listed rows is with the small ones)
        let small = rest.iter().map(|&i| sizes[i]).sum::<u64>() + (total - listed);
        let mut weights: Vec<f64> = own.iter().map(|&i| sizes[i] as f64).collect();
        if small > 0 {
            weights.push(small as f64);
        }
        let rects = qasd::treemap::squarify(&weights, [0.0, 0.0, w, h]);
        // A strip too thin to read or click goes with the small ones too, if there are any.
        let thin = rects.iter().any(|r| r[2].min(r[3]) < scale(16) as f64);
        match own.pop_if(|_| thin && small > 0 && rects.len() > 2) {
            Some(i) => rest.insert(0, i),
            None => break (small, rects),
        }
    };
    let mut out = Vec::with_capacity(rects.len());
    for (n, r) in rects.into_iter().enumerate() {
        let r = r.map(|v| v as f32);
        out.push(match own.get(n) {
            Some(&i) => {
                let it = &a.items[i];
                Tile { r, item: i, rest: 0, name: it.name.clone(), size: sizes[i], dir: it.is_dir, cache: it.cache }
            }
            None => Tile {
                r,
                item: rest.first().copied().unwrap_or(0),
                rest: rest.len().max(1),
                name: "أخرى".into(),
                size: small,
                dir: false,
                cache: false,
            },
        });
    }
    out
}

/// The map's rectangle at a client point.
fn map_at(x: i32, y: i32) -> Option<Tile> {
    let area = map_area();
    if pane() != Pane::Map || !inside(&area, x, y) {
        return None;
    }
    let (x, y) = ((x - area.left) as f32, (y - area.top) as f32);
    map_tiles().into_iter().find(|t| x >= t.r[0] && x < t.r[0] + t.r[2] && y >= t.r[1] && y < t.r[1] + t.r[3])
}

/// The map going from one folder's contents to another's.
struct MapAnim {
    t0: Instant,
    step: MapStep,
    /// The rectangles it leaves.
    old: Vec<Tile>,
}

#[derive(Debug, PartialEq)]
enum MapStep {
    /// Into the folder of this name: its rectangle grows over the map.
    In(String),
    /// Out of it: the map shrinks into its rectangle in the folder above.
    Out(String),
    /// The same folder: each rectangle moves to its new place.
    Shift,
    /// Elsewhere: the new one fades in.
    Fade,
}

/// How the map goes from folder `cur` to `dir` (index form).
fn map_step(cur: &str, dir: &str) -> MapStep {
    // The part of `inner` right under `outer`: the rectangle that holds it there.
    let under = |inner: &str, outer: &str| inner[if outer == "/" { 1 } else { outer.len() + 1 }..].split('/').next().unwrap_or("").to_string();
    match usage_side(cur, dir) {
        2 => MapStep::Shift,
        -1 => MapStep::In(under(dir, cur)),
        1 => MapStep::Out(under(cur, dir)),
        _ => MapStep::Fade,
    }
}

impl MapAnim {
    fn new(cur: &str, dir: &str, old: Vec<Tile>) -> MapAnim {
        MapAnim { t0: Instant::now(), step: map_step(cur, dir), old }
    }
}

/// `r` as seen when `view` fills `full`.
fn zoomed(r: [f32; 4], view: [f32; 4], full: [f32; 4]) -> [f32; 4] {
    let (kx, ky) = (full[2] / view[2].max(1.0), full[3] / view[3].max(1.0));
    [(r[0] - view[0]) * kx, (r[1] - view[1]) * ky, r[2] * kx, r[3] * ky]
}

/// `p` moved toward `q` by `e`.
fn between(p: [f32; 4], q: [f32; 4], e: f32) -> [f32; 4] {
    std::array::from_fn(|i| p[i] + (q[i] - p[i]) * e)
}

/// A rectangle's color: folders deeper than files, a safe-to-delete cache in its tag's green.
/// (Never the color alone: folders have a glyph, caches their tag's words, and all have names.)
fn tile_color(t: &Theme, x: &Tile) -> u32 {
    if x.rest > 0 {
        t.chip
    } else if x.cache {
        mix(t.safe_bg, t.safe, 0.12)
    } else {
        mix(t.bg, t.accent, if x.dir { 0.30 } else { 0.13 })
    }
}

/// Draw one rectangle where `r` puts it, `fill`ed, its words at `words` (0..1) of their strength.
fn draw_tile(dc: HDC, t: &Theme, x: &Tile, r: [f32; 4], fill: u32, words: f32) {
    let a = app();
    let edge = |v: f32| v.round() as i32;
    let r = RECT { left: edge(r[0]) + 1, top: edge(r[1]) + 1, right: edge(r[0] + r[2]) - 1, bottom: edge(r[1] + r[3]) - 1 };
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    if w < 1 || h < 1 {
        return;
    }
    round_fill(dc, &r, fill, scale(8).min(w).min(h));
    if words <= 0.0 || w < scale(34) || h < scale(22) {
        return;
    }
    let (left, right) = (r.left + scale(7), r.right - scale(6));
    let ink = mix(fill, if x.cache { t.safe } else { t.text }, words);
    unsafe {
        SetTextColor(dc, ink);
        let mut top = r.top + scale(4);
        let mut nl = left;
        if x.dir {
            SelectObject(dc, a.fonts.glyph_chip);
            let mut gr = RECT { left, top, right: left + scale(16), bottom: top + scale(18) };
            draw_text(dc, "\u{E8B7}", &mut gr, DT_LEFT | DT_VCENTER);
            nl += scale(20);
        }
        SelectObject(dc, a.fonts.ui);
        // The first letters of a name say little: the folder's sign or the size alone says more.
        let named = right - nl >= scale(44) || text_w(dc, a.fonts.ui, &x.name) <= right - nl;
        if !named && !x.dir {
            top -= scale(18);
        }
        if named {
            let mut nr = RECT { left: nl, top, right, bottom: top + scale(18) };
            draw_text(dc, &x.name, &mut nr, DT_LEFT | DT_VCENTER | DT_END_ELLIPSIS);
        }
        SelectObject(dc, a.fonts.sub);
        let size = human_size(x.size);
        for line in [size.as_str(), if x.cache { "آمن للحذف" } else { "" }] {
            top += scale(18);
            if line.is_empty() || top + scale(18) > r.bottom || text_w(dc, a.fonts.sub, line) > right - left {
                break;
            }
            let mut sr = RECT { left, top, right, bottom: top + scale(16) };
            draw_text(dc, line, &mut sr, DT_LEFT | DT_VCENTER);
        }
    }
}

/// The disk usage map: the folder's contents as rectangles as large as they are.
fn paint_map(dc: HDC, t: &Theme) {
    let a = app();
    let area = map_area();
    let full = [0.0, 0.0, (area.right - area.left) as f32, (area.bottom - area.top) as f32];
    let tiles = map_tiles();
    let on = |x: &Tile| {
        if x.rest > 0 {
            a.items.get(a.sel).is_some_and(|it| !tiles.iter().any(|y| y.rest == 0 && a.items[y.item].path == it.path))
        } else {
            x.item == a.sel
        }
    };
    let color = |x: &Tile| {
        let c = tile_color(t, x);
        if x.rest > 0 { c } else { mix(c, t.accent, 0.12 * lit(Lit::Row(x.item))) }
    };
    unsafe {
        SaveDC(dc);
        IntersectClipRect(dc, area.left, area.top, area.right, area.bottom);
        // (on top of the pane's own slide)
        OffsetViewportOrgEx(dc, area.left, area.top, std::ptr::null_mut());
        // Where the selected rectangle is outlined, once the map stands still.
        let mut still = true;
        if let Some(an) = &a.map_anim {
            let e = eased(an.t0, MAP_MS);
            still = false;
            // The rectangle being entered or left, and the maps outside and inside it.
            let door = match &an.step {
                MapStep::In(n) => an.old.iter().find(|x| x.dir && x.name.trim_end_matches('\\') == n).map(|d| (d.clone(), &an.old, &tiles, e)),
                MapStep::Out(n) => tiles.iter().find(|x| x.dir && x.name.trim_end_matches('\\') == n).map(|d| (d.clone(), &tiles, &an.old, 1.0 - e)),
                _ => None,
            };
            match (door, &an.step) {
                (Some((d, outer, inner, k)), _) => {
                    let view = between(full, d.r, k);
                    for x in outer {
                        draw_tile(dc, t, x, zoomed(x.r, view, full), tile_color(t, x), 1.0 - k * 2.0);
                    }
                    let hole = zoomed(d.r, view, full);
                    let under = tile_color(t, &d);
                    let edge =
                        RECT { left: hole[0] as i32, top: hole[1] as i32, right: (hole[0] + hole[2]) as i32, bottom: (hole[1] + hole[3]) as i32 };
                    fill(dc, &edge, mix(under, t.bg, k));
                    for x in inner {
                        let r = [
                            hole[0] + x.r[0] * hole[2] / full[2],
                            hole[1] + x.r[1] * hole[3] / full[3],
                            x.r[2] * hole[2] / full[2],
                            x.r[3] * hole[3] / full[3],
                        ];
                        draw_tile(dc, t, x, r, mix(under, tile_color(t, x), k), k * 2.0 - 1.0);
                    }
                }
                (None, MapStep::Shift) => {
                    let same = |x: &Tile, list: &[Tile]| list.iter().find(|y| y.name == x.name && y.rest.min(1) == x.rest.min(1)).map(|y| y.r);
                    for x in an.old.iter().filter(|x| same(x, &tiles).is_none()) {
                        draw_tile(dc, t, x, x.r, mix(tile_color(t, x), t.bg, e), 1.0 - e * 2.0);
                    }
                    for x in &tiles {
                        match same(x, &an.old) {
                            // (rectangles pass over each other: no words while they do)
                            Some(from) => draw_tile(dc, t, x, between(from, x.r, e), color(x), if from == x.r { 1.0 } else { e * 4.0 - 3.0 }),
                            None => draw_tile(dc, t, x, x.r, mix(t.bg, color(x), e), e),
                        }
                    }
                }
                _ => {
                    for x in &tiles {
                        draw_tile(dc, t, x, x.r, mix(t.bg, color(x), e), e);
                    }
                }
            }
        } else {
            for x in &tiles {
                draw_tile(dc, t, x, x.r, color(x), 1.0);
            }
        }
        let picked = tiles.iter().find(|x| on(x));
        let others = tiles.iter().filter(|x| several() && x.rest == 0 && x.item != a.sel && a.picks.has(x.item));
        for x in picked.into_iter().chain(others).filter(|_| still) {
            let r = RECT {
                left: x.r[0].round() as i32 + 1,
                top: x.r[1].round() as i32 + 1,
                right: (x.r[0] + x.r[2]).round() as i32 - 1,
                bottom: (x.r[1] + x.r[3]).round() as i32 - 1,
            };
            for i in 0..scale(2).max(2) {
                let ring = RECT { left: r.left + i, top: r.top + i, right: r.right - i, bottom: r.bottom - i };
                if ring.right > ring.left + 1 && ring.bottom > ring.top + 1 {
                    round_stroke(dc, &ring, t.accent, (scale(8) - 2 * i).max(2));
                }
            }
        }
        RestoreDC(dc, -1);
        // Under it, the one under the mouse (or the selected one) in full: small rectangles have
        // no room for their name.
        if let Some(x) = a.hover.and_then(|i| tiles.iter().find(|x| x.rest == 0 && x.item == i)).or(picked) {
            let total = a.usage.as_ref().map_or(0, |(_, n)| *n).max(1);
            let part = format!("{}  ·  {:.1}%", human_size(x.size), x.size as f64 / total as f64 * 100.0);
            SelectObject(dc, a.fonts.ui);
            let pw = text_w(dc, a.fonts.ui, &part);
            let (top, bottom) = (area.bottom + scale(4), area.bottom + scale(MAP_CAPTION));
            SetTextColor(dc, t.sub);
            let mut pr = RECT { left: area.right - pw, top, right: area.right, bottom };
            draw_text(dc, &part, &mut pr, DT_RIGHT | DT_VCENTER);
            SetTextColor(dc, t.text);
            let name = if x.rest > 0 { format!("أخرى: {}", items_ar(x.rest)) } else { x.name.clone() };
            let mut nr = RECT { left: area.left, top, right: area.right - pw - scale(12), bottom };
            draw_text(dc, &name, &mut nr, DT_LEFT | DT_VCENTER | DT_END_ELLIPSIS);
        }
    }
}

/// A 32-bit premultiplied bitmap, scaled down to fit `area`, centered.
fn draw_bitmap(dc: HDC, b: HBITMAP, area: &RECT, alpha: u8) {
    unsafe {
        let mut bm: BITMAP = std::mem::zeroed();
        if GetObjectW(b, size_of::<BITMAP>() as i32, (&raw mut bm).cast()) == 0 || bm.bmWidth == 0 || bm.bmHeight == 0 {
            return;
        }
        let (aw, ah) = (area.right - area.left, area.bottom - area.top);
        let k = (aw as f64 / bm.bmWidth as f64).min(ah as f64 / bm.bmHeight as f64).min(1.0);
        let (w, h) = ((bm.bmWidth as f64 * k) as i32, (bm.bmHeight as f64 * k) as i32);
        let (x, y) = (area.left + (aw - w) / 2, area.top + (ah - h) / 2);
        let src = CreateCompatibleDC(dc);
        let old = SelectObject(src, b);
        let blend = BLENDFUNCTION { BlendOp: 0, BlendFlags: 0, SourceConstantAlpha: alpha, AlphaFormat: 1 };
        SetStretchBltMode(dc, HALFTONE);
        AlphaBlend(dc, x, y, w, h, src, 0, 0, bm.bmWidth, bm.bmHeight, blend);
        SelectObject(src, old);
        DeleteDC(src);
    }
}

/// The result row under a client point, as it is drawn now (mid-scroll too).
fn row_at(x: i32, y: i32) -> Option<usize> {
    let a = app();
    let (top, rh) = (head() + scale(PAD) / 2, scale(row_h()));
    if x >= list_right() || y < top || y >= top + max_rows() as i32 * rh {
        return None;
    }
    let i = (a.top_glide.now(SCROLL_MS) + (y - top) as f32 / rh as f32) as usize;
    (i < a.items.len()).then_some(i)
}

/// The result at a client point: its row, or its rectangle on the map.
fn item_at(x: i32, y: i32) -> Option<usize> {
    row_at(x, y).or_else(|| map_at(x, y).filter(|t| t.rest == 0).map(|t| t.item))
}

fn select(i: usize) {
    let a = app();
    a.sel = i;
    a.picks.clear();
    a.sel_by_hand = true;
    if stale() {
        a.picked = a.items.get(i).map(|it| it.path.clone());
        a.pending_move = 0;
    }
    ensure_visible();
    unsafe { InvalidateRect(a.hwnd, std::ptr::null(), 0) };
    request_preview();
}

/// Is this pointer message from a finger?
fn is_touch(wp: WPARAM) -> bool {
    let mut kind = 0;
    unsafe { GetPointerType((wp & 0xFFFF) as u32, &mut kind) != 0 && kind == PT_TOUCH }
}

/// A finger came and went on a result without scrolling.
fn tap(t: &Touch) {
    let a = app();
    let Some(i) = row_at(t.x, t.y) else { return };
    let path = a.items[i].path.clone();
    let again = a.last_tap.take().is_some_and(|(at, p)| p == path && at.elapsed() < Duration::from_millis(500));
    if a.items[i].history {
        apply_history(i);
    } else if t.since.elapsed() > Duration::from_millis(500) {
        let mut p = POINT { x: t.x, y: t.y };
        unsafe { ClientToScreen(a.hwnd, &mut p) };
        context_menu(i, Some(p));
    } else if again {
        open(i, false);
    } else {
        a.last_tap = Some((Instant::now(), path));
        select(i);
    }
}

/// The tray's one-colour Q for the taskbar's own theme (white on a dark
/// taskbar, black on a light one); the app icon if those are missing.
fn tray_glyph() -> HICON {
    let key = w(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let val = w("SystemUsesLightTheme");
    let (mut v, mut n) = (0u32, 4u32);
    unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), val.as_ptr(), RRF_RT_REG_DWORD, std::ptr::null_mut(), (&raw mut v).cast(), &mut n) };
    let id = if v != 0 { 3 } else { 2 };
    let (cx, cy) = unsafe { (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON)) };
    let h = unsafe { LoadImageW(GetModuleHandleW(std::ptr::null()), id as _, IMAGE_ICON, cx, cy, LR_SHARED) } as HICON;
    if h.is_null() { app().tray_icon } else { h }
}

/// A new tray glyph after a theme change.
fn tray_update() {
    let a = app();
    let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = a.hwnd;
    nid.uID = 1;
    nid.uFlags = NIF_ICON;
    nid.hIcon = tray_glyph();
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) };
}

fn tray_update_tip() {
    let a = app();
    let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = a.hwnd;
    nid.uID = 1;
    nid.uFlags = NIF_TIP;
    let tip = w(&format!("قصد — بحث سريع ({})", a.hotkey_label));
    nid.szTip[..tip.len().min(127)].copy_from_slice(&tip[..tip.len().min(127)]);
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) };
}

fn tray(add: bool) {
    if test_name().is_some() {
        return;
    }
    let a = app();
    let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = a.hwnd;
    nid.uID = 1;
    nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    nid.uCallbackMessage = WM_TRAY;
    nid.hIcon = tray_glyph();
    let tip = w(&format!("قصد — بحث سريع ({})", a.hotkey_label));
    nid.szTip[..tip.len().min(127)].copy_from_slice(&tip[..tip.len().min(127)]);
    unsafe { Shell_NotifyIconW(if add { NIM_ADD } else { NIM_DELETE }, &nid) };
}

/// Reads the room on the drives now and then, on a thread of its own: a failing disk may take
/// long to answer.
fn space_watch(hwnd: usize) {
    sys::priority_utility();
    // (not among all that starts at sign-in)
    std::thread::sleep(Duration::from_secs(60));
    loop {
        let p = Box::into_raw(Box::new(sys::fixed_space()));
        if unsafe { PostMessageW(hwnd as HWND, WM_SPACE, 0, p as isize) } == 0 {
            drop(unsafe { Box::from_raw(p) });
        }
        std::thread::sleep(Duration::from_secs(600));
    }
}

/// Is drive `letter` in the index? One left out has nothing to show in disk usage.
fn is_indexed(letter: char, cfg: &qasd::config::Config) -> bool {
    let root = format!("/{letter}:").into_bytes();
    (cfg.drives.is_empty() || cfg.drives.contains(&letter)) && !cfg.skip.iter().any(|s| sys::from_user(s) == root)
}

/// The drives already told, kept apart from the settings: a restart doesn't tell them again.
fn low_told_file() -> PathBuf {
    data_dir().join("low_drives.txt")
}

fn low_told_read() -> Vec<char> {
    std::fs::read_to_string(low_told_file()).unwrap_or_default().chars().filter(char::is_ascii_uppercase).collect()
}

fn low_told_save() {
    let _ = std::fs::write(low_told_file(), app().low_told.iter().collect::<String>());
}

/// The room on the drives, just read: a notice for those that became low.
fn on_space(drives: Vec<Space>) {
    let a = app();
    let cfg = qasd::config::Config::load();
    if !cfg.low_space {
        return;
    }
    let drives: Vec<Space> = drives.into_iter().filter(|d| is_indexed(d.letter, &cfg)).collect();
    let before = a.low_told.clone();
    let low = qasd::space::due(&drives, &mut a.low_told);
    if !low.is_empty() {
        let (title, text) = low_words(&low);
        // (no tray icon to show it from now: at the next look)
        if tray_notice(&title, &text) {
            a.low_told.extend(low.iter().map(|d| d.letter));
            a.low_dir = if let [d] = &low[..] { format!("/{}:", d.letter) } else { "/".into() };
        }
    }
    if a.low_told != before {
        low_told_save();
    }
}

/// The notice's title and text.
fn low_words(low: &[Space]) -> (String, String) {
    let left = |d: &Space| format!("بقي {} من {}", ltr(&human_size(d.free)), ltr(&human_size(d.total)));
    if let [d] = low {
        return (format!("المساحة تقل في القرص {}", d.letter), format!("{}. انقر لترى ما يشغل المساحة.", left(d)));
    }
    let lines: String = low.iter().map(|d| format!("القرص {}: {}\n", d.letter, left(d))).collect();
    ("المساحة تقل في أكثر من قرص".into(), format!("{lines}انقر لترى ما يشغل المساحة."))
}

/// A silent Windows notification from the tray icon. False if it was not taken.
fn tray_notice(title: &str, text: &str) -> bool {
    let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = app().hwnd;
    nid.uID = 1;
    nid.uFlags = NIF_INFO;
    nid.dwInfoFlags = NIIF_WARNING | NIIF_NOSOUND;
    let (title, text) = (w(title), w(text));
    nid.szInfoTitle[..title.len().min(63)].copy_from_slice(&title[..title.len().min(63)]);
    nid.szInfo[..text.len().min(255)].copy_from_slice(&text[..text.len().min(255)]);
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) != 0 }
}

/// The notice was clicked: what takes the space on that drive.
fn open_low_space() {
    show();
    let a = app();
    a.usage_hist = None;
    a.usage_back.clear();
    a.usage_fwd.clear();
    open_usage(a.low_dir.clone());
}

/// Turned on again, it starts afresh: a drive that is still low is told.
fn toggle_low_space() {
    let mut cfg = qasd::config::Config::load();
    cfg.low_space = !cfg.low_space;
    let _ = cfg.save();
    app().low_told.clear();
    low_told_save();
}

fn startup_key() -> (Vec<u16>, Vec<u16>) {
    (w(r"Software\Microsoft\Windows\CurrentVersion\Run"), w("Qasd"))
}

fn starts_with_windows() -> bool {
    let (k, v) = startup_key();
    let mut n = 0u32;
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            k.as_ptr(),
            v.as_ptr(),
            windows_sys::Win32::System::Registry::RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut n,
        ) == 0
    }
}

/// Start (or stop starting) with Windows: HKCU\...\Run\Qasd.
fn set_startup(on: bool) {
    use windows_sys::Win32::System::Registry::{KEY_SET_VALUE, REG_SZ, RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW};
    let (k, v) = startup_key();
    let mut h = std::ptr::null_mut();
    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, k.as_ptr(), 0, KEY_SET_VALUE, &mut h) != 0 {
            return;
        }
        if on {
            let exe = std::env::current_exe().unwrap_or_default();
            let val = w(&format!("\"{}\"", exe.display()));
            RegSetValueExW(h, v.as_ptr(), 0, REG_SZ, val.as_ptr().cast(), (val.len() * 2) as u32);
        } else {
            RegDeleteValueW(h, v.as_ptr());
        }
        RegCloseKey(h);
    }
}

fn register_hotkey(hwnd: HWND, mods: u32, vk: u32) -> bool {
    test_name().is_some() || unsafe { RegisterHotKey(hwnd, HOTKEY_ID, mods | MOD_NOREPEAT, vk) != 0 }
}

fn tray_menu() {
    let a = app();
    unsafe {
        let m = CreatePopupMenu();
        let open_label = w(&format!("فتح البحث\t{}", a.hotkey_label));
        let start = w("التشغيل مع ويندوز");
        let low = w("التنبيه عند امتلاء القرص");
        let settings = w("الإعدادات…");
        let exit = w("خروج");
        AppendMenuW(m, MF_STRING, CMD_SHOW, open_label.as_ptr());
        AppendMenuW(m, MF_STRING | if starts_with_windows() { MF_CHECKED } else { 0 }, CMD_STARTUP, start.as_ptr());
        AppendMenuW(m, MF_STRING | if qasd::config::Config::load().low_space { MF_CHECKED } else { 0 }, CMD_LOW_SPACE, low.as_ptr());
        AppendMenuW(m, MF_STRING, CMD_SETTINGS, settings.as_ptr());
        if a.window_pos.is_some() {
            let reset = w("إعادة النافذة للمنتصف");
            AppendMenuW(m, MF_STRING, CMD_RESET_POS, reset.as_ptr());
        }
        AppendMenuW(m, MF_SEPARATOR, 0, std::ptr::null());
        AppendMenuW(m, MF_STRING, CMD_EXIT, exit.as_ptr());
        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        SetForegroundWindow(a.hwnd);
        let cmd = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_LAYOUTRTL, pt.x, pt.y, 0, a.hwnd, std::ptr::null());
        DestroyMenu(m);
        match cmd as usize {
            CMD_SHOW => show(),
            CMD_STARTUP => set_startup(!starts_with_windows()),
            CMD_LOW_SPACE => toggle_low_space(),
            CMD_SETTINGS => open_settings(),
            CMD_RESET_POS => reset_window_pos(),
            CMD_EXIT => {
                tray(false);
                PostQuitMessage(0);
            }
            _ => {}
        }
    }
}

/// The shell's menu for the file being shown, while it is up: submenus like
/// "Open with" and "Send to" fill themselves through these messages.
mod shell_menu {
    use std::cell::RefCell;
    use windows::Win32::Foundation::{HWND as WHWND, LPARAM as WLPARAM, LRESULT as WLRESULT, POINT as WPOINT, WPARAM as WWPARAM};
    use windows::Win32::UI::Shell::Common::ITEMIDLIST;
    use windows::Win32::UI::Shell::{
        CMF_EXTENDEDVERBS, CMF_NORMAL, CMIC_MASK_PTINVOKE, CMINVOKECOMMANDINFO, CMINVOKECOMMANDINFOEX, IContextMenu, IContextMenu2, IContextMenu3,
        ILFree, IShellFolder, SHBindToParent, SHParseDisplayName,
    };
    use windows::Win32::UI::WindowsAndMessaging::HMENU as WHMENU;
    use windows::core::{Interface, PCSTR, PCWSTR};

    thread_local! {
        static ACTIVE: RefCell<Option<IContextMenu>> = const { RefCell::new(None) };
    }

    /// (Not in the bindings: the same bit as SEE_MASK_UNICODE.)
    const CMIC_MASK_UNICODE: u32 = 0x4000;

    /// The first id the shell's items take in our menu.
    pub const FIRST: u32 = 100;

    pub struct Menu {
        cm: IContextMenu,
        pidl: *mut ITEMIDLIST,
    }

    impl Drop for Menu {
        fn drop(&mut self) {
            ACTIVE.with_borrow_mut(|a| *a = None);
            unsafe { ILFree(Some(self.pidl)) };
        }
    }

    /// The shell's items for `path`, added to `menu` from position `at`.
    pub fn fill(path: &str, hwnd: *mut core::ffi::c_void, menu: *mut core::ffi::c_void, at: u32, extended: bool) -> Option<Menu> {
        let w: Vec<u16> = path.encode_utf16().chain([0]).collect();
        unsafe {
            let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
            SHParseDisplayName(PCWSTR(w.as_ptr()), None, &mut pidl, 0, None).ok()?;
            let mut child: *mut ITEMIDLIST = std::ptr::null_mut();
            let folder: IShellFolder = match SHBindToParent(pidl, Some(&mut child)) {
                Ok(f) => f,
                Err(_) => {
                    ILFree(Some(pidl));
                    return None;
                }
            };
            let cm: IContextMenu = match folder.GetUIObjectOf(WHWND(hwnd), &[child as *const ITEMIDLIST], None) {
                Ok(c) => c,
                Err(_) => {
                    ILFree(Some(pidl));
                    return None;
                }
            };
            let flags = CMF_NORMAL | if extended { CMF_EXTENDEDVERBS } else { 0 };
            if cm.QueryContextMenu(WHMENU(menu), at, FIRST, 0x7FFF, flags).is_err() {
                ILFree(Some(pidl));
                return None;
            }
            ACTIVE.with_borrow_mut(|a| *a = Some(cm.clone()));
            Some(Menu { cm, pidl })
        }
    }

    impl Menu {
        /// Run the shell's item `id` (as TrackPopupMenu returned it).
        pub fn invoke(&self, id: u32, hwnd: *mut core::ffi::c_void, x: i32, y: i32) {
            let off = (id - FIRST) as usize;
            let mut info: CMINVOKECOMMANDINFOEX = unsafe { std::mem::zeroed() };
            info.cbSize = size_of::<CMINVOKECOMMANDINFOEX>() as u32;
            info.fMask = CMIC_MASK_UNICODE | CMIC_MASK_PTINVOKE;
            info.hwnd = WHWND(hwnd);
            info.lpVerb = PCSTR(off as *const u8);
            info.lpVerbW = PCWSTR(off as *const u16);
            info.nShow = 1; // SW_SHOWNORMAL
            info.ptInvoke = WPOINT { x, y };
            unsafe {
                let _ = self.cm.InvokeCommand(&info as *const CMINVOKECOMMANDINFOEX as *const CMINVOKECOMMANDINFO);
                // "Copy"/"Cut" put the shell's data on the clipboard: make it
                // stay there after this menu is gone.
                let _ = windows::Win32::System::Ole::OleFlushClipboard();
            }
        }
    }

    /// The shell's data object for `path`: what a drag carries (the file
    /// itself, as Explorer drags it).
    pub fn data_object(path: &str, hwnd: *mut core::ffi::c_void) -> Option<windows::Win32::System::Com::IDataObject> {
        let w: Vec<u16> = path.encode_utf16().chain([0]).collect();
        unsafe {
            let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
            SHParseDisplayName(PCWSTR(w.as_ptr()), None, &mut pidl, 0, None).ok()?;
            let mut child: *mut ITEMIDLIST = std::ptr::null_mut();
            let r = SHBindToParent::<IShellFolder>(pidl, Some(&mut child))
                .and_then(|f| f.GetUIObjectOf(WHWND(hwnd), &[child as *const ITEMIDLIST], None));
            ILFree(Some(pidl));
            r.ok()
        }
    }

    /// Drag `path` out of our window: copy, move or link, as the target
    /// takes it. Whether something took it.
    pub fn drag(path: &str, hwnd: *mut core::ffi::c_void) -> bool {
        use windows::Win32::System::Ole::{DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, IDropSource};
        let Some(data) = data_object(path, hwnd) else { return false };
        unsafe {
            windows::Win32::UI::Shell::SHDoDragDrop(WHWND(hwnd), &data, None::<&IDropSource>, DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK)
                .is_ok_and(|e| e.0 != 0)
        }
    }

    /// Drag several paths out together, from whatever folders they are in. None: the shell
    /// didn't find one of them, or won't carry them together.
    pub fn drag_all(paths: &[String], hwnd: *mut core::ffi::c_void) -> Option<bool> {
        use windows::Win32::System::Ole::{DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, IDropSource};
        let data = data_object_all(paths)?;
        unsafe {
            windows::Win32::UI::Shell::SHDoDragDrop(WHWND(hwnd), &data, None::<&IDropSource>, DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK)
                .ok()
                .map(|e| e.0 != 0)
        }
    }

    fn data_object_all(paths: &[String]) -> Option<windows::Win32::System::Com::IDataObject> {
        use windows::Win32::System::Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL};
        use windows::Win32::UI::Shell::{BHID_DataObject, SHCreateShellItemArrayFromIDLists};
        let mut pidls: Vec<*const ITEMIDLIST> = Vec::with_capacity(paths.len());
        for path in paths {
            let w: Vec<u16> = path.encode_utf16().chain([0]).collect();
            let mut pidl: *mut ITEMIDLIST = std::ptr::null_mut();
            if unsafe { SHParseDisplayName(PCWSTR(w.as_ptr()), None, &mut pidl, 0, None) }.is_ok() {
                pidls.push(pidl);
            }
        }
        let data = if pidls.len() == paths.len() {
            unsafe { SHCreateShellItemArrayFromIDLists(&pidls).and_then(|all| all.BindToHandler::<_, IDataObject>(None, &BHID_DataObject)) }.ok()
        } else {
            None
        };
        pidls.iter().for_each(|p| unsafe { ILFree(Some(*p)) });
        let data = data?;
        // Most programs take files as a plain list of paths (CF_HDROP): give it if the shell's own object doesn't.
        let files = FORMATETC { cfFormat: 15, ptd: std::ptr::null_mut(), dwAspect: DVASPECT_CONTENT.0, lindex: -1, tymed: TYMED_HGLOBAL.0 as u32 };
        unsafe {
            if data.QueryGetData(&files).is_err() {
                let bytes = super::file_list(paths);
                let h = super::GlobalAlloc(super::GMEM_MOVEABLE, bytes.len());
                if h.is_null() {
                    return None;
                }
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), super::GlobalLock(h) as *mut u8, bytes.len());
                super::GlobalUnlock(h);
                let medium = STGMEDIUM {
                    tymed: TYMED_HGLOBAL.0 as u32,
                    u: STGMEDIUM_0 { hGlobal: windows::Win32::Foundation::HGLOBAL(h) },
                    pUnkForRelease: std::mem::ManuallyDrop::new(None),
                };
                // (taken, the memory is the object's)
                if data.SetData(&files, &medium, true).is_err() {
                    windows_sys::Win32::Foundation::GlobalFree(h);
                    return None;
                }
            }
        }
        Some(data)
    }

    /// Hand a menu message to the shell's menu while it is up (owner-drawn
    /// items, submenus filled on demand). Some(result) when it took it.
    pub fn message(msg: u32, wp: usize, lp: isize) -> Option<isize> {
        ACTIVE.with_borrow(|a| {
            let cm = a.as_ref()?;
            unsafe {
                if let Ok(cm3) = cm.cast::<IContextMenu3>() {
                    let mut r = WLRESULT(0);
                    cm3.HandleMenuMsg2(msg, WWPARAM(wp), WLPARAM(lp), Some(&mut r)).ok()?;
                    return Some(r.0);
                }
                let cm2 = cm.cast::<IContextMenu2>().ok()?;
                cm2.HandleMenuMsg(msg, WWPARAM(wp), WLPARAM(lp)).ok()?;
                Some(0)
            }
        })
    }
}

/// A list of files as programs take them from a drag (CF_HDROP): a DROPFILES, then each path
/// ending in a zero, and a last zero.
fn file_list(paths: &[String]) -> Vec<u8> {
    // pFiles (where the names start), pt.x, pt.y, fNC, fWide
    let head = [20u32, 0, 0, 0, 1];
    let names = paths.iter().flat_map(|p| p.encode_utf16().chain([0])).chain([0]);
    head.iter().flat_map(|n| n.to_le_bytes()).chain(names.flat_map(|c| c.to_le_bytes())).collect()
}

/// Drag the results chosen together. (What is inside a chosen folder goes in it.)
fn start_drag_all() {
    let a = app();
    let all = picked_paths();
    let paths: Vec<String> = qasd::picks::outermost(&all).into_iter().map(|i| all[i].clone()).collect();
    let modal = Modal::new();
    let took = shell_menu::drag_all(&paths, a.hwnd);
    drop(modal);
    match took {
        Some(true) => {
            history::remember(&a.query);
            hide();
        }
        Some(false) => {}
        None => {
            ask("تعذّر سحبها معاً\n\nقد يكون أحدها نُقل أو حُذف. أعد البحث ثم اخترها من جديد.", MB_OK | MB_ICONINFORMATION);
        }
    }
}

/// Drag result `i` to another program (a mail, an editor, a folder).
fn start_drag(i: usize) {
    let a = app();
    let Some(path) =
        a.items.get(i).filter(|it| !it.history && it.program.is_none() && !it.calc && it.setting.is_none() && !it.leftover).map(|it| it.path.clone())
    else {
        return;
    };
    // The target gets focus while dropping: don't hide meanwhile.
    let modal = Modal::new();
    let took = shell_menu::drag(&path, a.hwnd);
    drop(modal);
    if took {
        history::remember(&a.query);
        hide();
    }
}

const CMD_REVEAL: u32 = 1;
const CMD_COPY_PATH: u32 = 2;
const CMD_USAGE: u32 = 3;
const CMD_DELETE: u32 = 4;
const CMD_RUNAS: u32 = 5;

/// What moving several results to the Recycle Bin did, for the window.
struct DeletedAll {
    /// How many of those asked for went.
    went: usize,
    /// The paths no longer there (with what was inside a chosen folder).
    gone: Vec<String>,
    /// What stayed, and why.
    stayed: Vec<(String, String)>,
}

/// What a deletion did, for the window.
struct Deleted {
    path: String,
    name: String,
    way: qasd::clean::Way,
    report: qasd::clean::Report,
}

/// A message box over the window (which stays up meanwhile).
/// A question in the window's own look (theme, Arabic, rounded), in place
/// of the system's message box: the first paragraph is the question, the
/// rest its details. Takes MB_OK or MB_YESNO (with MB_DEFBUTTON2), and
/// MB_ICONWARNING or MB_ICONINFORMATION; answers like MessageBoxW.
fn ask(text: &str, flags: MESSAGEBOX_STYLE) -> MESSAGEBOX_RESULT {
    let _modal = Modal::new();
    dialog::run(text, flags)
}

mod dialog {
    use super::*;
    use std::cell::RefCell;

    struct State {
        title: String,
        body: String,
        yes_no: bool,
        warn: bool,
        /// The focused button: 0 yes/OK, 1 no.
        focus: usize,
        hover: Option<usize>,
        answer: Option<MESSAGEBOX_RESULT>,
    }

    thread_local! {
        static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    }

    const CLASS: &str = "QasdAsk";
    const W: i32 = 440;
    const PAD: i32 = 22;
    const BTN_H: i32 = 34;
    const BTN_W: i32 = 104;

    fn with<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
        STATE.with(|s| s.borrow_mut().as_mut().map(f))
    }

    /// The buttons, right to left: yes/OK first (index 0).
    fn buttons(hwnd: HWND, yes_no: bool) -> Vec<RECT> {
        let mut rc: RECT = unsafe { std::mem::zeroed() };
        unsafe { GetClientRect(hwnd, &mut rc) };
        let (bottom, mut right) = (rc.bottom - scale(PAD), rc.right - scale(PAD));
        let mut out = Vec::new();
        for _ in 0..if yes_no { 2 } else { 1 } {
            out.push(RECT { left: right - scale(BTN_W), top: bottom - scale(BTN_H), right, bottom });
            right -= scale(BTN_W) + scale(10);
        }
        out
    }

    fn body_rect(hwnd: HWND) -> RECT {
        let mut rc: RECT = unsafe { std::mem::zeroed() };
        unsafe { GetClientRect(hwnd, &mut rc) };
        RECT {
            left: scale(PAD),
            top: scale(PAD) + scale(34),
            right: rc.right - scale(PAD),
            bottom: rc.bottom - scale(PAD) - scale(BTN_H) - scale(16),
        }
    }

    /// The details' height at width `w`.
    fn body_h(dc: HDC, body: &str, w: i32) -> i32 {
        if body.is_empty() {
            return 0;
        }
        let ws: Vec<u16> = body.encode_utf16().collect();
        let mut r = RECT { left: 0, top: 0, right: w, bottom: 0 };
        unsafe {
            let old = SelectObject(dc, app().fonts.ui);
            DrawTextW(dc, ws.as_ptr(), ws.len() as i32, &mut r, DT_CALCRECT | DT_RTLREADING | DT_RIGHT | DT_NOPREFIX);
            SelectObject(dc, old);
        }
        r.bottom
    }

    /// `text` in lines that each `fit`, cut after a folder's `\` or a space where there is one.
    pub(super) fn pieces(text: &str, fit: impl Fn(&str) -> bool) -> Vec<String> {
        let (mut out, mut cur) = (Vec::new(), String::new());
        for c in text.chars() {
            let before = cur.len();
            cur.push(c);
            if before > 0 && !fit(&cur) {
                let cut = cur[..before].rfind(['\\', ' ']).map_or(before, |i| i + 1);
                let rest = cur.split_off(cut);
                out.push(std::mem::replace(&mut cur, rest));
            }
        }
        out.push(cur);
        out
    }

    /// The lines of a path too long to read whole: its start and its end.
    pub(super) fn shorten(mut lines: Vec<String>) -> Vec<String> {
        if lines.len() > 6 {
            let end = lines.split_off(lines.len() - 2);
            lines.truncate(3);
            lines.push("…".into());
            lines.extend(end);
        }
        lines
    }

    /// The details in lines no wider than `w`, a long path on lines of its own: Windows would cut the path,
    /// and breaks Arabic lines in the middle of a word.
    fn wrap(dc: HDC, body: &str, w: i32) -> String {
        let font = app().fonts.ui;
        let mut out: Vec<String> = Vec::new();
        for line in body.lines() {
            let path = line.split_once('\u{202A}').and_then(|(before, p)| Some((before, p.strip_suffix('\u{202C}')?)));
            match path {
                Some((before, p)) if text_w(dc, font, line) > w => {
                    if !before.trim().is_empty() {
                        out.push(before.trim_end().to_string());
                    }
                    out.extend(shorten(pieces(p, |s| text_w(dc, font, s) <= w)).iter().map(|s| ltr(s)));
                }
                _ => out.extend(pieces(line, |s| text_w(dc, font, s.trim_end()) <= w).iter().map(|s| s.trim_end().to_string())),
            }
        }
        out.join("\n")
    }

    pub fn run(text: &str, flags: MESSAGEBOX_STYLE) -> MESSAGEBOX_RESULT {
        let a = app();
        let (title, body) = match text.split_once("\n\n") {
            Some((t, b)) => (t.trim().to_string(), b.trim().to_string()),
            None => match text.split_once('\n') {
                Some((t, b)) => (t.trim().to_string(), b.trim().to_string()),
                None => (text.trim().to_string(), String::new()),
            },
        };
        let yes_no = flags & MB_YESNO != 0;
        let warn = flags & MB_ICONWARNING != 0;
        let focus = if yes_no && flags & MB_DEFBUTTON2 != 0 { 1 } else { 0 };
        STATE.with(|s| *s.borrow_mut() = Some(State { title, body: String::new(), yes_no, warn, focus, hover: None, answer: None }));
        let class = w(CLASS);
        unsafe {
            let hinst = GetModuleHandleW(std::ptr::null());
            let wc = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                style: CS_DROPSHADOW,
                lpfnWndProc: Some(proc_),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinst,
                hIcon: std::ptr::null_mut(),
                hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
                hbrBackground: std::ptr::null_mut(),
                lpszMenuName: std::ptr::null(),
                lpszClassName: class.as_ptr(),
                hIconSm: std::ptr::null_mut(),
            };
            RegisterClassExW(&wc); // (fails harmlessly once registered)
            // Height from the details, wrapped at the dialog's width.
            let dc = GetDC(a.hwnd);
            let inner = scale(W) - 2 * scale(PAD);
            let body = wrap(dc, &body, inner);
            let bh = body_h(dc, &body, inner);
            with(|s| s.body = body);
            ReleaseDC(a.hwnd, dc);
            let h = scale(PAD) + scale(34) + bh + if bh > 0 { scale(16) } else { 0 } + scale(BTN_H) + scale(PAD);
            let wd = scale(W);
            let mut or: RECT = std::mem::zeroed();
            GetWindowRect(a.hwnd, &mut or);
            let (x, y) = ((or.left + or.right) / 2 - wd / 2, (or.top + scale(70)).min(a.work.bottom - scale(EDGE) - h).max(a.work.top));
            let title = w("قصد");
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                class.as_ptr(),
                title.as_ptr(),
                WS_POPUP,
                x,
                y,
                wd,
                h,
                a.hwnd,
                std::ptr::null_mut(),
                hinst,
                std::ptr::null(),
            );
            if hwnd.is_null() {
                // No dialog of ours: the system's will do.
                return MessageBoxW(a.hwnd, w(text).as_ptr(), title.as_ptr(), flags | MB_RTLREADING | MB_RIGHT);
            }
            let round: i32 = 2;
            DwmSetWindowAttribute(hwnd, 33, (&raw const round).cast(), 4);
            let t = theme(a.light);
            let dark: i32 = (!a.light) as i32;
            DwmSetWindowAttribute(hwnd, 20, (&raw const dark).cast(), 4);
            DwmSetWindowAttribute(hwnd, 34, (&raw const t.border).cast(), 4);
            EnableWindow(a.hwnd, 0);
            ShowWindow(hwnd, SW_SHOW);
            SetForegroundWindow(hwnd);
            SetFocus(hwnd);
            let mut msg: MSG = std::mem::zeroed();
            while with(|s| s.answer.is_none()).unwrap_or(false) && GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            EnableWindow(a.hwnd, 1);
            // (closed because another program came to the front: leave it there)
            let left = behind();
            DestroyWindow(hwnd);
            if !left {
                SetForegroundWindow(a.hwnd);
                SetFocus(a.edit);
            }
        }
        let r = with(|s| s.answer).flatten().unwrap_or(if yes_no { IDNO } else { IDOK });
        STATE.with(|s| *s.borrow_mut() = None);
        r
    }

    fn answer(i: usize) {
        with(|s| {
            s.answer = Some(match (s.yes_no, i) {
                (true, 0) => IDYES,
                (true, _) => IDNO,
                _ => IDOK,
            })
        });
    }

    fn paint(hwnd: HWND) {
        let a = app();
        let t = theme(a.light);
        let Some((title, body, yes_no, warn, focus, hover)) = with(|s| (s.title.clone(), s.body.clone(), s.yes_no, s.warn, s.focus, s.hover)) else {
            return;
        };
        unsafe {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            let mut rc: RECT = std::mem::zeroed();
            GetClientRect(hwnd, &mut rc);
            let dc = CreateCompatibleDC(hdc);
            let bmp = CreateCompatibleBitmap(hdc, rc.right, rc.bottom);
            let old = SelectObject(dc, bmp);
            SetBkMode(dc, TRANSPARENT as i32);
            fill(dc, &rc, t.bg);
            // The sign, at the start (right), then the question.
            let danger = if a.light { rgb(0xC2410C) } else { rgb(0xFDBA74) };
            SelectObject(dc, a.fonts.glyph);
            SetTextColor(dc, if warn { danger } else { t.accent });
            let mut gr =
                RECT { left: rc.right - scale(PAD) - scale(26), top: scale(PAD), right: rc.right - scale(PAD), bottom: scale(PAD) + scale(26) };
            draw_text(dc, if warn { "\u{E7BA}" } else { "\u{E946}" }, &mut gr, DT_CENTER | DT_VCENTER);
            SelectObject(dc, a.fonts.name);
            SetTextColor(dc, t.text);
            let mut tr = RECT { left: scale(PAD), top: scale(PAD), right: rc.right - scale(PAD) - scale(36), bottom: scale(PAD) + scale(26) };
            draw_text(dc, &title, &mut tr, DT_RIGHT | DT_VCENTER | DT_RTLREADING | DT_END_ELLIPSIS);
            if !body.is_empty() {
                SelectObject(dc, a.fonts.ui);
                SetTextColor(dc, t.sub);
                let mut br = body_rect(hwnd);
                let ws: Vec<u16> = body.encode_utf16().collect();
                DrawTextW(dc, ws.as_ptr(), ws.len() as i32, &mut br, DT_RTLREADING | DT_RIGHT | DT_NOPREFIX);
            }
            // Buttons: the first one (yes/OK) filled; the focused one ringed.
            let labels: &[&str] = if yes_no { &["نعم", "لا"] } else { &["حسنًا"] };
            SelectObject(dc, a.fonts.ui);
            for (i, r) in buttons(hwnd, yes_no).iter().enumerate() {
                let primary = i == 0;
                let fillc = match (primary, hover == Some(i)) {
                    (true, _) => {
                        if warn && yes_no {
                            danger
                        } else {
                            t.accent
                        }
                    }
                    (false, true) => t.hover,
                    (false, false) => t.chip,
                };
                round_fill(dc, r, fillc, scale(R));
                if i == focus {
                    let ring = RECT { left: r.left - scale(3), top: r.top - scale(3), right: r.right + scale(3), bottom: r.bottom + scale(3) };
                    round_stroke(dc, &ring, t.accent, scale(R) + scale(6));
                }
                SetTextColor(dc, if primary { if a.light { rgb(0xFFFFFF) } else { rgb(0x111214) } } else { t.text });
                let mut lr = *r;
                draw_text(dc, labels[i], &mut lr, DT_CENTER | DT_VCENTER | DT_RTLREADING);
            }
            BitBlt(hdc, 0, 0, rc.right, rc.bottom, dc, 0, 0, SRCCOPY);
            SelectObject(dc, old);
            DeleteObject(bmp);
            DeleteDC(dc);
            EndPaint(hwnd, &ps);
        }
    }

    unsafe extern "system" fn proc_(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        let at = |lp: LPARAM| ((lp & 0xFFFF) as i16 as i32, ((lp >> 16) & 0xFFFF) as i16 as i32);
        let yes_no = with(|s| s.yes_no).unwrap_or(false);
        match msg {
            WM_PAINT => {
                paint(hwnd);
                0
            }
            WM_ERASEBKGND => 1,
            WM_KEYDOWN => {
                let n = if yes_no { 2 } else { 1 };
                match wp as u16 {
                    VK_RETURN | VK_SPACE => {
                        let f = with(|s| s.focus).unwrap_or(0);
                        answer(f);
                    }
                    VK_ESCAPE => answer(n - 1),
                    VK_LEFT | VK_RIGHT | VK_TAB => {
                        with(|s| s.focus = (s.focus + 1) % n);
                        unsafe { InvalidateRect(hwnd, std::ptr::null(), 0) };
                    }
                    _ => {}
                }
                0
            }
            WM_MOUSEMOVE => {
                let (x, y) = at(lp);
                let h = buttons(hwnd, yes_no).iter().position(|r| inside(r, x, y));
                if with(|s| std::mem::replace(&mut s.hover, h) != h).unwrap_or(false) {
                    unsafe { InvalidateRect(hwnd, std::ptr::null(), 0) };
                }
                0
            }
            WM_LBUTTONUP => {
                let (x, y) = at(lp);
                if let Some(i) = buttons(hwnd, yes_no).iter().position(|r| inside(r, x, y)) {
                    answer(i);
                }
                0
            }
            WM_CLOSE => {
                answer(if yes_no { 1 } else { 0 });
                0
            }
            // Clicking another program answers no: a question can't stay on top of other work.
            WM_ACTIVATE if (wp & 0xFFFF) as u32 == WA_INACTIVE => {
                unsafe { SetTimer(hwnd, 1, 120, None) };
                0
            }
            WM_TIMER => {
                unsafe { KillTimer(hwnd, 1) };
                if behind() {
                    answer(if yes_no { 1 } else { 0 });
                }
                0
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
        }
    }
}

fn open_settings() {
    let _modal = Modal::new();
    settings_win::run();
}

mod settings_win {
    use super::*;
    use std::cell::RefCell;

    const CLASS: &str = "QasdSettings";
    const W: i32 = 500;
    const PAD: i32 = 22;
    const ROW_H: i32 = 30;
    /// The excluded folders' box keeps room for this many; the window opens showing up to SKIP_OPEN.
    const SKIP_VIS: usize = 4;
    const SKIP_OPEN: usize = 8;
    const BTN_H: i32 = 34;
    const BTN_W: i32 = 96;

    #[derive(Clone, Copy, PartialEq, Debug)]
    pub(super) enum Hit {
        Hotkey,
        HotkeyReset,
        Removable,
        Drive(usize),
        SkipRemove(usize),
        AddSkip,
        Save,
        Cancel,
    }

    struct State {
        hwnd: HWND,
        drives: Vec<(qasd::sys::DriveInfo, bool)>,
        orig_drives: Vec<char>,
        removable: bool,
        orig_removable: bool,
        skip: Vec<String>,
        orig_skip: Vec<String>,
        /// The window's size.
        w: i32,
        h: i32,
        /// How far the page is scrolled, in pixels. All of it scrolls as one, over the buttons.
        scroll: f32,
        bar_drag: Option<i32>,
        /// A finger: its id, where it came down (client), the scroll then, and whether it moved.
        touch: Option<(u32, POINT, f32, bool)>,
        /// The control the keyboard is on, ringed once Tab is used.
        focus: Option<Hit>,
        ring: bool,
        hotkey_mods: u32,
        hotkey_vk: u32,
        hotkey_label: String,
        hotkey_unregistered: bool,
        capturing: bool,
        hover: Option<Hit>,
        error: Option<String>,
        done: bool,
    }

    thread_local! {
        static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    }

    fn with<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
        STATE.with(|s| s.borrow_mut().as_mut().map(f))
    }

    fn current_drives_setting(drives: &[(qasd::sys::DriveInfo, bool)]) -> Vec<char> {
        if drives.iter().all(|(_, on)| *on) { Vec::new() } else { drives.iter().filter(|(_, on)| *on).map(|(d, _)| d.letter).collect() }
    }

    fn indexing_dirty(s: &State) -> bool {
        current_drives_setting(&s.drives) != s.orig_drives || s.removable != s.orig_removable || s.skip != s.orig_skip
    }

    fn drive_cols(n: usize) -> usize {
        if n > 3 { 2 } else { 1 }
    }

    fn drive_rows(n: usize) -> i32 {
        let cols = drive_cols(n);
        n.div_ceil(cols) as i32
    }

    /// The height of what scrolls, with room for `rows` excluded folders.
    fn page_h(n_drives: usize, rows: usize) -> i32 {
        skip_top(n_drives) + rows.max(SKIP_VIS) as i32 * scale(ROW_H) + scale(8) + scale(14)
    }

    /// The buttons' strip at the bottom.
    fn foot_h() -> i32 {
        scale(14) + scale(BTN_H) + scale(PAD)
    }

    /// Where the excluded folders' box starts on the page.
    fn skip_top(n_drives: usize) -> i32 {
        let mut y = scale(PAD) + scale(34) + scale(12);
        y += scale(24) + scale(34) + scale(16);
        y += scale(24) + scale(ROW_H) + scale(6);
        y + drive_rows(n_drives).max(1) * scale(ROW_H) + scale(14) + scale(30)
    }

    fn max_scroll(s: &State) -> f32 {
        (page_h(s.drives.len(), s.skip.len()) - (s.h - foot_h())).max(0) as f32
    }

    fn scroll_to(s: &mut State, to: f32) {
        s.scroll = to.clamp(0.0, max_scroll(s));
        unsafe { InvalidateRect(s.hwnd, std::ptr::null(), 0) };
    }

    /// Scroll just enough to show `hit` whole.
    fn reveal(s: &mut State, hit: Hit) {
        if matches!(hit, Hit::Save | Hit::Cancel) {
            return;
        }
        if let Some((_, r)) = layout_rects(s).into_iter().find(|(h, _)| *h == hit) {
            let (top, bottom) = (scale(30), s.h - foot_h() - scale(8));
            let by = if r.top < top {
                r.top - top
            } else if r.bottom > bottom {
                r.bottom - bottom
            } else {
                0
            };
            scroll_to(s, s.scroll + by as f32);
        }
    }

    /// The scroll mark: its top and height, when the page is longer than the window.
    fn bar(s: &State) -> Option<(i32, i32)> {
        let (max, view) = (max_scroll(s), s.h - foot_h());
        if max <= 0.0 {
            return None;
        }
        let h = (view as f32 * view as f32 / (view as f32 + max)) as i32;
        Some((((view - h) as f32 * s.scroll / max) as i32, h))
    }

    fn drag_bar(s: &mut State, y: i32, grip: i32) {
        if let Some((_, h)) = bar(s) {
            let max = max_scroll(s);
            scroll_to(s, (y - grip) as f32 / (s.h - foot_h() - h).max(1) as f32 * max);
        }
    }

    /// Everything that can be clicked, in Tab's order, where it is now. The buttons stay at the bottom.
    fn layout_rects(s: &State) -> Vec<(Hit, RECT)> {
        let mut out = Vec::new();
        let left = scale(PAD);
        let right = s.w - scale(PAD);
        let mut y = scale(PAD) + scale(34) + scale(12) - s.scroll as i32;

        // Section 1: Hotkey
        y += scale(24); // section label
        let reset_w = scale(84);
        out.push((Hit::Hotkey, RECT { left: left + reset_w + scale(10), top: y, right, bottom: y + scale(34) }));
        out.push((Hit::HotkeyReset, RECT { left, top: y, right: left + reset_w, bottom: y + scale(34) }));
        y += scale(34) + scale(16);

        // Section 2: Drives + Removable
        y += scale(24);
        out.push((Hit::Removable, RECT { left, top: y, right, bottom: y + scale(ROW_H) }));
        y += scale(ROW_H) + scale(6);
        let cols = drive_cols(s.drives.len());
        let col_gap = scale(12);
        let col_w = (right - left - col_gap * (cols as i32 - 1)) / cols as i32;
        for (i, _) in s.drives.iter().enumerate() {
            let r = (i / cols) as i32;
            let c = (i % cols) as i32;
            let cr = right - c * (col_w + col_gap);
            out.push((Hit::Drive(i), RECT { left: cr - col_w, top: y + r * scale(ROW_H), right: cr, bottom: y + (r + 1) * scale(ROW_H) }));
        }
        y += drive_rows(s.drives.len()).max(1) * scale(ROW_H) + scale(14);

        // Section 3: Excluded folders
        out.push((Hit::AddSkip, RECT { left, top: y - scale(2), right: left + scale(116), bottom: y + scale(26) }));
        let boxr = skip_box_rect(s);
        for i in 0..s.skip.len() {
            let ry = boxr.top + scale(4) + i as i32 * scale(ROW_H);
            out.push((
                Hit::SkipRemove(i),
                RECT { left: left + scale(8), top: ry + scale(3), right: left + scale(32), bottom: ry + scale(ROW_H) - scale(3) },
            ));
        }

        // Footer buttons (RTL: Save on right, Cancel to its left)
        let y = s.h - scale(PAD) - scale(BTN_H);
        out.push((Hit::Save, RECT { left: right - scale(BTN_W), top: y, right, bottom: y + scale(BTN_H) }));
        out.push((
            Hit::Cancel,
            RECT { left: right - 2 * scale(BTN_W) - scale(10), top: y, right: right - scale(BTN_W) - scale(10), bottom: y + scale(BTN_H) },
        ));
        out
    }

    /// The control at a client point: nothing under the buttons' strip can be reached through it.
    fn hit_at(s: &State, x: i32, y: i32) -> Option<Hit> {
        let foot = y >= s.h - foot_h();
        layout_rects(s).into_iter().find(|(h, r)| inside(r, x, y) && matches!(h, Hit::Save | Hit::Cancel) == foot).map(|(h, _)| h)
    }

    fn skip_box_rect(s: &State) -> RECT {
        let top = skip_top(s.drives.len()) - s.scroll as i32;
        RECT { left: scale(PAD), top, right: s.w - scale(PAD), bottom: top + s.skip.len().max(SKIP_VIS) as i32 * scale(ROW_H) + scale(8) }
    }

    /// The control after (or before) `from` for Tab, round and round.
    pub(super) fn next_focus(order: &[Hit], from: Option<Hit>, back: bool) -> Option<Hit> {
        let n = order.len();
        let at = from.and_then(|f| order.iter().position(|h| *h == f));
        let to = match (at, back) {
            (Some(i), false) => i + 1,
            (Some(i), true) => i + n - 1,
            (None, false) => 0,
            (None, true) => n.max(1) - 1,
        };
        order.get(to % n.max(1)).copied()
    }

    fn pick_folder(owner: HWND) -> Option<String> {
        use windows::Win32::Foundation::HWND as WHWND;
        use windows::Win32::System::Com::{CLSCTX_ALL, CoCreateInstance, CoTaskMemFree};
        use windows::Win32::UI::Shell::{FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH};
        unsafe {
            let dlg: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL).ok()?;
            let opts = dlg.GetOptions().ok()?;
            dlg.SetOptions(opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM).ok()?;
            dlg.Show(WHWND(owner)).ok()?;
            let item = dlg.GetResult().ok()?;
            let pw = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
            let s = pw.to_string().ok();
            CoTaskMemFree(Some(pw.0.cast()));
            s
        }
    }

    pub fn run() {
        if with(|_| ()).is_some() {
            return;
        }
        let a = app();
        let cfg = qasd::config::Config::load();
        let fixed: Vec<qasd::sys::DriveInfo> = qasd::sys::list_drives().into_iter().filter(|d| !d.removable).collect();
        let drives: Vec<(qasd::sys::DriveInfo, bool)> = fixed
            .into_iter()
            .map(|d| {
                let on = cfg.drives.is_empty() || cfg.drives.contains(&d.letter);
                (d, on)
            })
            .collect();
        let n_drives = drives.len();
        let (mods, vk) = qasd::config::parse_hotkey(&cfg.hotkey).unwrap_or((a.hotkey_mods, a.hotkey_vk));
        let label = qasd::config::format_hotkey(mods, vk).unwrap_or_else(|| a.hotkey_label.clone());
        STATE.with(|st| {
            *st.borrow_mut() = Some(State {
                hwnd: std::ptr::null_mut(),
                drives,
                orig_drives: cfg.drives.clone(),
                removable: cfg.removable,
                orig_removable: cfg.removable,
                skip: cfg.skip.clone(),
                orig_skip: cfg.skip.clone(),
                w: 0,
                h: 0,
                scroll: 0.0,
                bar_drag: None,
                touch: None,
                focus: None,
                ring: false,
                hotkey_mods: mods,
                hotkey_vk: vk,
                hotkey_label: label,
                hotkey_unregistered: false,
                capturing: false,
                hover: None,
                error: None,
                done: false,
            });
        });

        let class = w(CLASS);
        unsafe {
            let hinst = GetModuleHandleW(std::ptr::null());
            let wc = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                style: CS_DROPSHADOW,
                lpfnWndProc: Some(proc_),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinst,
                hIcon: std::ptr::null_mut(),
                hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
                hbrBackground: std::ptr::null_mut(),
                lpszMenuName: std::ptr::null(),
                lpszClassName: class.as_ptr(),
                hIconSm: std::ptr::null_mut(),
            };
            RegisterClassExW(&wc);
            let mut pt = POINT { x: 0, y: 0 };
            GetCursorPos(&mut pt);
            let mon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
            let wr = work_area(mon);
            // No larger than the screen: what doesn't fit is scrolled to.
            let wd = scale(W).min(wr.right - wr.left - scale(16));
            let h = (page_h(n_drives, cfg.skip.len().min(SKIP_OPEN)) + foot_h()).min(wr.bottom - wr.top - scale(16));
            with(|s| (s.w, s.h) = (wd, h));
            let (x, y) = (wr.left + (wr.right - wr.left - wd) / 2, wr.top + (wr.bottom - wr.top - h) / 2);
            let title = w("إعدادات قصد");
            let parent_visible = IsWindowVisible(a.hwnd) != 0;
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                class.as_ptr(),
                title.as_ptr(),
                WS_POPUP,
                x,
                y,
                wd,
                h,
                if parent_visible { a.hwnd } else { std::ptr::null_mut() },
                std::ptr::null_mut(),
                hinst,
                std::ptr::null(),
            );
            if hwnd.is_null() {
                STATE.with(|s| *s.borrow_mut() = None);
                return;
            }
            with(|s| s.hwnd = hwnd);
            let round: i32 = 2;
            DwmSetWindowAttribute(hwnd, 33, (&raw const round).cast(), 4);
            let t = theme(a.light);
            let dark: i32 = (!a.light) as i32;
            DwmSetWindowAttribute(hwnd, 20, (&raw const dark).cast(), 4);
            DwmSetWindowAttribute(hwnd, 34, (&raw const t.border).cast(), 4);
            if parent_visible {
                EnableWindow(a.hwnd, 0);
            }
            ShowWindow(hwnd, SW_SHOW);
            SetForegroundWindow(hwnd);
            SetFocus(hwnd);
            let mut msg: MSG = std::mem::zeroed();
            while with(|s| !s.done).unwrap_or(false) && GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            if parent_visible {
                EnableWindow(a.hwnd, 1);
            }
            DestroyWindow(hwnd);
            if parent_visible {
                SetForegroundWindow(a.hwnd);
                SetFocus(a.edit);
            }
        }
        // If user cancelled while hotkey was unregistered during capture, restore the active one.
        if with(|s| s.hotkey_unregistered).unwrap_or(false) {
            let _ = register_hotkey(a.hwnd, a.hotkey_mods, a.hotkey_vk);
        }
        STATE.with(|s| *s.borrow_mut() = None);
    }

    fn save_and_close() {
        let a = app();
        let Some((drives, removable, skip, mods, vk, label, dirty, unreg)) = with(|s| {
            (
                current_drives_setting(&s.drives),
                s.removable,
                s.skip.clone(),
                s.hotkey_mods,
                s.hotkey_vk,
                s.hotkey_label.clone(),
                indexing_dirty(s),
                s.hotkey_unregistered,
            )
        }) else {
            return;
        };
        if drives.is_empty() && !removable && with(|s| s.drives.iter().all(|(_, on)| !*on)).unwrap_or(false) {
            with(|s| s.error = Some("اختر قرصاً واحداً على الأقل للفهرسة".into()));
            with(|s| unsafe { InvalidateRect(s.hwnd, std::ptr::null(), 0) });
            return;
        }
        let hotkey_changed = (mods, vk) != (a.hotkey_mods, a.hotkey_vk);
        if hotkey_changed || unreg {
            unsafe { UnregisterHotKey(a.hwnd, HOTKEY_ID) };
            if !register_hotkey(a.hwnd, mods, vk) {
                let _ = register_hotkey(a.hwnd, a.hotkey_mods, a.hotkey_vk);
                with(|s| {
                    s.hotkey_unregistered = false;
                    s.error = Some(format!("الاختصار {label} مستخدم من برنامج آخر"));
                    unsafe { InvalidateRect(s.hwnd, std::ptr::null(), 0) };
                });
                return;
            }
        }
        let cfg = qasd::config::Config {
            preview: a.preview_on,
            drives,
            removable,
            skip,
            hotkey: label.clone(),
            window_pos: a.window_pos,
            window_w: a.window_w,
            map: a.map_on,
            low_space: qasd::config::Config::load().low_space,
        };
        if let Err(e) = cfg.save() {
            with(|s| {
                s.error = Some(format!("تعذّر حفظ الإعدادات: {e}"));
                unsafe { InvalidateRect(s.hwnd, std::ptr::null(), 0) };
            });
            return;
        }
        a.hotkey_mods = mods;
        a.hotkey_vk = vk;
        a.hotkey_label = label;
        tray_update_tip();
        if dirty {
            let _ = a.jobs.send(Job::Rebuild);
            if unsafe { IsWindowVisible(a.hwnd) } != 0 {
                a.status = "جارٍ إعادة بناء الفهرس…".into();
                unsafe { InvalidateRect(a.hwnd, std::ptr::null(), 0) };
            }
        }
        with(|s| {
            s.hotkey_unregistered = false;
            s.done = true;
        });
    }

    fn draw_checkbox(dc: HDC, r: &RECT, checked: bool, label: &str, hovered: bool, t: &Theme) {
        let a = app();
        if hovered {
            round_fill(dc, r, t.hover, scale(8));
        }
        let box_sz = scale(18);
        let bx = r.right - scale(8) - box_sz;
        let by = (r.top + r.bottom - box_sz) / 2;
        let box_r = RECT { left: bx, top: by, right: bx + box_sz, bottom: by + box_sz };
        if checked {
            round_fill(dc, &box_r, t.accent, scale(6));
            unsafe {
                SelectObject(dc, a.fonts.glyph_small);
                SetTextColor(dc, if a.light { rgb(0xFFFFFF) } else { rgb(0x111214) });
            }
            let mut cr = box_r;
            draw_text(dc, "\u{E73E}", &mut cr, DT_CENTER | DT_VCENTER);
        } else {
            round_fill(dc, &box_r, t.input, scale(6));
            round_stroke(dc, &box_r, t.border, scale(6));
        }
        unsafe {
            SelectObject(dc, a.fonts.ui);
            SetTextColor(dc, t.text);
        }
        let mut tr = RECT { left: r.left + scale(8), top: r.top, right: bx - scale(10), bottom: r.bottom };
        draw_text(dc, label, &mut tr, DT_RIGHT | DT_VCENTER | DT_RTLREADING | DT_END_ELLIPSIS);
    }

    fn paint(hwnd: HWND) {
        let a = app();
        let t = theme(a.light);
        let Some((rects, skip_box, drives, removable, skip, scroll, bar, focus, hotkey_label, capturing, hover, error, dirty)) = with(|s| {
            (
                layout_rects(s),
                skip_box_rect(s),
                s.drives.clone(),
                s.removable,
                s.skip.clone(),
                s.scroll as i32,
                bar(s),
                s.focus.filter(|_| s.ring),
                s.hotkey_label.clone(),
                s.capturing,
                s.hover,
                s.error.clone(),
                indexing_dirty(s),
            )
        }) else {
            return;
        };
        unsafe {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            let mut rc: RECT = std::mem::zeroed();
            GetClientRect(hwnd, &mut rc);
            let dc = CreateCompatibleDC(hdc);
            let bmp = CreateCompatibleBitmap(hdc, rc.right, rc.bottom);
            let old = SelectObject(dc, bmp);
            SetBkMode(dc, TRANSPARENT as i32);
            fill(dc, &rc, t.bg);

            let left = scale(PAD);
            let right = rc.right - scale(PAD);

            // The page, cut at the buttons' strip.
            let page = rc.bottom - foot_h();
            SaveDC(dc);
            IntersectClipRect(dc, 0, 0, rc.right, page);

            // Title
            let y0 = scale(PAD) - scroll;
            SelectObject(dc, a.fonts.glyph);
            SetTextColor(dc, t.accent);
            let mut gr = RECT { left: right - scale(26), top: y0, right, bottom: y0 + scale(26) };
            draw_text(dc, "\u{E713}", &mut gr, DT_CENTER | DT_VCENTER);
            SelectObject(dc, a.fonts.name);
            SetTextColor(dc, t.text);
            let mut tr = RECT { left, top: y0, right: right - scale(34), bottom: y0 + scale(26) };
            draw_text(dc, "إعدادات قصد", &mut tr, DT_RIGHT | DT_VCENTER | DT_RTLREADING);

            // Section 1 label: Hotkey
            let mut y = y0 + scale(34) + scale(12);
            SelectObject(dc, a.fonts.ui);
            SetTextColor(dc, t.sub);
            let mut hl = RECT { left, top: y, right, bottom: y + scale(20) };
            draw_text(dc, "اختصار فتح البحث", &mut hl, DT_RIGHT | DT_VCENTER | DT_RTLREADING);
            y += scale(24) + scale(34) + scale(16);

            // Section 2 label: Drives
            let mut dl = RECT { left, top: y, right, bottom: y + scale(20) };
            draw_text(dc, "الأقراص المفهرسة", &mut dl, DT_RIGHT | DT_VCENTER | DT_RTLREADING);
            y += scale(24) + scale(ROW_H) + scale(6) + drive_rows(drives.len()).max(1) * scale(ROW_H) + scale(14);

            // Section 3 label: Excluded folders
            let mut sl = RECT { left: left + scale(126), top: y, right, bottom: y + scale(24) };
            draw_text(dc, "المجلدات المستثناة", &mut sl, DT_RIGHT | DT_VCENTER | DT_RTLREADING);

            // Excluded folders container
            round_fill(dc, &skip_box, t.input, scale(R));
            round_stroke(dc, &skip_box, t.border, scale(R));
            if skip.is_empty() {
                SelectObject(dc, a.fonts.ui);
                SetTextColor(dc, t.sub);
                let mut er = skip_box;
                draw_text(dc, "لا توجد مجلدات مستثناة", &mut er, DT_CENTER | DT_VCENTER | DT_RTLREADING);
            } else {
                for (i, folder) in skip.iter().enumerate() {
                    let ry = skip_box.top + scale(4) + i as i32 * scale(ROW_H);
                    SelectObject(dc, a.fonts.sub);
                    SetTextColor(dc, t.text);
                    let mut pr = RECT { left: skip_box.left + scale(38), top: ry, right: skip_box.right - scale(12), bottom: ry + scale(ROW_H) };
                    draw_text(dc, folder, &mut pr, DT_LEFT | DT_VCENTER | DT_PATH_ELLIPSIS);
                }
            }

            // Interactive elements
            for (hit, r) in &rects {
                let hovered = hover == Some(*hit);
                if *hit == Hit::Save {
                    // The buttons (the last two) stand over the page.
                    RestoreDC(dc, -1);
                    if bar.is_some() {
                        fill(dc, &RECT { left: 0, top: page, right: rc.right, bottom: page + 1 }, t.line);
                    }
                }
                match *hit {
                    Hit::Hotkey => {
                        round_fill(dc, r, t.input, scale(R));
                        round_stroke(
                            dc,
                            r,
                            if capturing {
                                t.accent
                            } else if hovered {
                                t.sub
                            } else {
                                t.border
                            },
                            scale(R),
                        );
                        SelectObject(dc, a.fonts.ui);
                        SetTextColor(dc, if capturing { t.accent } else { t.text });
                        let txt = if capturing { "اضغط الاختصار الجديد… (Esc للإلغاء)" } else { &hotkey_label };
                        let mut hr = *r;
                        draw_text(dc, txt, &mut hr, DT_CENTER | DT_VCENTER | if capturing { DT_RTLREADING } else { 0 });
                    }
                    Hit::HotkeyReset => {
                        round_fill(dc, r, if hovered { t.hover } else { t.chip }, scale(R));
                        SelectObject(dc, a.fonts.ui);
                        SetTextColor(dc, t.text);
                        let mut rr = *r;
                        draw_text(dc, "افتراضي", &mut rr, DT_CENTER | DT_VCENTER | DT_RTLREADING);
                    }
                    Hit::Removable => draw_checkbox(dc, r, removable, "فهرسة الأقراص الخارجية (USB وبطاقات الذاكرة)", hovered, &t),
                    Hit::Drive(i) => {
                        let (d, on) = &drives[i];
                        let label = if d.label.is_empty() { format!("{}:\\", d.letter) } else { format!("{}:\\ ({})", d.letter, d.label) };
                        draw_checkbox(dc, r, *on, &ltr(&label), hovered, &t);
                    }
                    Hit::AddSkip => {
                        round_fill(dc, r, if hovered { t.hover } else { t.chip }, scale(R));
                        SelectObject(dc, a.fonts.ui);
                        SetTextColor(dc, t.text);
                        let mut ar = *r;
                        draw_text(dc, "إضافة مجلد…", &mut ar, DT_CENTER | DT_VCENTER | DT_RTLREADING);
                    }
                    Hit::SkipRemove(_) => {
                        if hovered {
                            round_fill(dc, r, t.hover, PILL);
                        }
                        SelectObject(dc, a.fonts.glyph_small);
                        SetTextColor(dc, if hovered { t.text } else { t.sub });
                        let mut xr = *r;
                        draw_text(dc, "\u{E711}", &mut xr, DT_CENTER | DT_VCENTER);
                    }
                    Hit::Save => {
                        round_fill(dc, r, t.accent, scale(R));
                        SelectObject(dc, a.fonts.ui);
                        SetTextColor(dc, if a.light { rgb(0xFFFFFF) } else { rgb(0x111214) });
                        let mut sr = *r;
                        draw_text(dc, "حفظ", &mut sr, DT_CENTER | DT_VCENTER | DT_RTLREADING);
                    }
                    Hit::Cancel => {
                        round_fill(dc, r, if hovered { t.hover } else { t.chip }, scale(R));
                        SelectObject(dc, a.fonts.ui);
                        SetTextColor(dc, t.text);
                        let mut cr = *r;
                        draw_text(dc, "إلغاء", &mut cr, DT_CENTER | DT_VCENTER | DT_RTLREADING);
                    }
                }
                if focus == Some(*hit) {
                    let ring = RECT { left: r.left - scale(3), top: r.top - scale(3), right: r.right + scale(3), bottom: r.bottom + scale(3) };
                    for i in 0..scale(2).max(2) {
                        round_stroke(
                            dc,
                            &RECT { left: ring.left + i, top: ring.top + i, right: ring.right - i, bottom: ring.bottom - i },
                            t.accent,
                            scale(R) + scale(6) - 2 * i,
                        );
                    }
                }
            }
            if let Some((top, h)) = bar {
                round_fill(
                    dc,
                    &RECT { left: rc.right - scale(7), top: top + scale(3), right: rc.right - scale(3), bottom: top + h - scale(3) },
                    t.sub,
                    PILL,
                );
            }

            // Footer status/error message (left of Cancel button)
            let msg_right = right - 2 * scale(BTN_W) - scale(22);
            let msg_top = rc.bottom - scale(PAD) - scale(BTN_H);
            if let Some(err) = error {
                let danger = if a.light { rgb(0xC2410C) } else { rgb(0xFDBA74) };
                SelectObject(dc, a.fonts.sub);
                SetTextColor(dc, danger);
                let mut er = RECT { left, top: msg_top, right: msg_right, bottom: msg_top + scale(BTN_H) };
                draw_text(dc, &err, &mut er, DT_RIGHT | DT_VCENTER | DT_RTLREADING | DT_END_ELLIPSIS);
            } else if dirty {
                SelectObject(dc, a.fonts.sub);
                SetTextColor(dc, t.sub);
                let mut dr = RECT { left, top: msg_top, right: msg_right, bottom: msg_top + scale(BTN_H) };
                draw_text(dc, "سيُعاد بناء الفهرس عند الحفظ", &mut dr, DT_RIGHT | DT_VCENTER | DT_RTLREADING | DT_END_ELLIPSIS);
            }

            BitBlt(hdc, 0, 0, rc.right, rc.bottom, dc, 0, 0, SRCCOPY);
            SelectObject(dc, old);
            DeleteObject(bmp);
            DeleteDC(dc);
            EndPaint(hwnd, &ps);
        }
    }

    /// A click on `hit`, or its key.
    fn activate(hwnd: HWND, hit: Hit) {
        match hit {
            Hit::Hotkey => {
                let a = app();
                let need_unreg = with(|s| !s.hotkey_unregistered).unwrap_or(false);
                if need_unreg {
                    unsafe { UnregisterHotKey(a.hwnd, HOTKEY_ID) };
                }
                with(|s| {
                    s.hotkey_unregistered = true;
                    s.capturing = true;
                    s.error = None;
                });
            }
            Hit::HotkeyReset => {
                with(|s| {
                    s.hotkey_mods = qasd::config::MOD_ALT;
                    s.hotkey_vk = b'Q' as u32;
                    s.hotkey_label = "Alt+Q".into();
                    s.capturing = false;
                    s.error = None;
                });
            }
            Hit::Removable => {
                with(|s| {
                    s.removable = !s.removable;
                    s.error = None;
                });
            }
            Hit::Drive(i) => {
                with(|s| {
                    if let Some((_, on)) = s.drives.get_mut(i) {
                        *on = !*on;
                    }
                    s.error = None;
                });
            }
            Hit::SkipRemove(i) => {
                with(|s| {
                    if i < s.skip.len() {
                        s.skip.remove(i);
                        scroll_to(s, s.scroll);
                    }
                });
            }
            Hit::AddSkip => {
                if let Some(folder) = pick_folder(hwnd) {
                    with(|s| {
                        if !s.skip.iter().any(|p| p.eq_ignore_ascii_case(&folder)) {
                            s.skip.push(folder);
                            let last = Hit::SkipRemove(s.skip.len() - 1);
                            reveal(s, last);
                        }
                    });
                }
            }
            Hit::Save => save_and_close(),
            Hit::Cancel => {
                with(|s| s.done = true);
            }
        }
        unsafe { InvalidateRect(hwnd, std::ptr::null(), 0) };
    }

    unsafe extern "system" fn proc_(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        let at = |lp: LPARAM| ((lp & 0xFFFF) as i16 as i32, ((lp >> 16) & 0xFFFF) as i16 as i32);
        match msg {
            WM_PAINT => {
                paint(hwnd);
                0
            }
            WM_ERASEBKGND => 1,
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let vk = wp as u32;
                let capturing = with(|s| s.capturing).unwrap_or(false);
                let repeat = lp & (1 << 30) != 0;
                if capturing {
                    if repeat {
                        return 0; // (still the key that started it)
                    }
                    if vk == VK_ESCAPE as u32 {
                        with(|s| s.capturing = false);
                        unsafe { InvalidateRect(hwnd, std::ptr::null(), 0) };
                        return 0;
                    }
                    // Ignore lone modifier keys.
                    if matches!(
                        vk as u16,
                        VK_SHIFT | VK_CONTROL | VK_MENU | VK_LSHIFT | VK_RSHIFT | VK_LCONTROL | VK_RCONTROL | VK_LMENU | VK_RMENU | VK_LWIN | VK_RWIN
                    ) {
                        return 0;
                    }
                    let mut mods = 0u32;
                    unsafe {
                        if GetKeyState(VK_MENU as i32) < 0 {
                            mods |= qasd::config::MOD_ALT;
                        }
                        if GetKeyState(VK_CONTROL as i32) < 0 {
                            mods |= qasd::config::MOD_CONTROL;
                        }
                        if GetKeyState(VK_SHIFT as i32) < 0 {
                            mods |= qasd::config::MOD_SHIFT;
                        }
                        if GetKeyState(VK_LWIN as i32) < 0 || GetKeyState(VK_RWIN as i32) < 0 {
                            mods |= qasd::config::MOD_WIN;
                        }
                    }
                    match qasd::config::format_hotkey(mods, vk) {
                        Some(label) => {
                            with(|s| {
                                s.hotkey_mods = mods;
                                s.hotkey_vk = vk;
                                s.hotkey_label = label;
                                s.capturing = false;
                                s.error = None;
                            });
                        }
                        None => {
                            with(|s| s.error = Some("استخدم Ctrl أو Alt أو Shift أو Win مع المفتاح".into()));
                        }
                    }
                    unsafe { InvalidateRect(hwnd, std::ptr::null(), 0) };
                    return 0;
                }
                if msg == WM_SYSKEYDOWN {
                    return unsafe { DefWindowProcW(hwnd, msg, wp, lp) }; // (Alt+F4)
                }
                let page = with(|s| (s.h - foot_h() - scale(ROW_H)) as f32).unwrap_or(0.0);
                let by = |d: f32| {
                    with(|s| scroll_to(s, s.scroll + d));
                };
                match vk as u16 {
                    VK_TAB => {
                        let back = unsafe { GetKeyState(VK_SHIFT as i32) } < 0;
                        with(|s| {
                            let order: Vec<Hit> = layout_rects(s).into_iter().map(|(h, _)| h).collect();
                            s.focus = next_focus(&order, s.focus, back);
                            s.ring = true;
                            if let Some(h) = s.focus {
                                reveal(s, h);
                            }
                            unsafe { InvalidateRect(hwnd, std::ptr::null(), 0) };
                        });
                    }
                    VK_UP => by(-scale(ROW_H) as f32),
                    VK_DOWN => by(scale(ROW_H) as f32),
                    VK_PRIOR => by(-page),
                    VK_NEXT => by(page),
                    VK_HOME => by(-1e6),
                    VK_END => by(1e6),
                    _ if repeat => {}
                    VK_ESCAPE => {
                        with(|s| s.done = true);
                    }
                    // The ringed control; with none, Enter saves.
                    VK_RETURN | VK_SPACE => match with(|s| s.focus.filter(|_| s.ring)).flatten() {
                        Some(hit) => {
                            activate(hwnd, hit);
                            with(|s| {
                                // (a removed folder: on to the next one, or to the button that adds them)
                                if let Hit::SkipRemove(i) = hit {
                                    s.focus = Some(if s.skip.is_empty() { Hit::AddSkip } else { Hit::SkipRemove(i.min(s.skip.len() - 1)) });
                                    reveal(s, s.focus.unwrap());
                                }
                            });
                        }
                        None if vk as u16 == VK_RETURN => save_and_close(),
                        None => {}
                    },
                    _ => {}
                }
                0
            }
            WM_SYSCHAR | WM_CHAR => 0,
            WM_MOUSEMOVE => {
                let (x, y) = at(lp);
                with(|s| {
                    if let Some(grip) = s.bar_drag {
                        drag_bar(s, y, grip);
                        return;
                    }
                    let h = hit_at(s, x, y);
                    if std::mem::replace(&mut s.hover, h) != h {
                        unsafe { InvalidateRect(hwnd, std::ptr::null(), 0) };
                    }
                });
                0
            }
            WM_MOUSEWHEEL => {
                let delta = ((wp >> 16) & 0xFFFF) as i16 as i32;
                let mut p = POINT { x: (lp & 0xFFFF) as i16 as i32, y: ((lp >> 16) & 0xFFFF) as i16 as i32 };
                unsafe { ScreenToClient(hwnd, &mut p) };
                with(|s| {
                    scroll_to(s, s.scroll + wheel_rows(delta) * scale(ROW_H) as f32);
                    s.hover = hit_at(s, p.x, p.y);
                });
                0
            }
            WM_LBUTTONDOWN => {
                let (x, y) = at(lp);
                with(|s| {
                    if x >= s.w - scale(12)
                        && y < s.h - foot_h()
                        && let Some((top, h)) = bar(s)
                    {
                        let grip = if (top..top + h).contains(&y) { y - top } else { h / 2 };
                        s.bar_drag = Some(grip);
                        unsafe { SetCapture(hwnd) };
                        drag_bar(s, y, grip);
                    }
                });
                0
            }
            WM_CAPTURECHANGED => {
                with(|s| s.bar_drag = None);
                0
            }
            // A finger scrolls the page; a tap is a click.
            WM_POINTERDOWN if is_touch(wp) => {
                let mut p = POINT { x: (lp & 0xFFFF) as i16 as i32, y: ((lp >> 16) & 0xFFFF) as i16 as i32 };
                unsafe { ScreenToClient(hwnd, &mut p) };
                with(|s| s.touch = Some(((wp & 0xFFFF) as u32, p, s.scroll, false)));
                0
            }
            WM_POINTERUPDATE | WM_POINTERUP if with(|s| s.touch.is_some_and(|t| t.0 == (wp & 0xFFFF) as u32)).unwrap_or(false) => {
                let mut p = POINT { x: (lp & 0xFFFF) as i16 as i32, y: ((lp >> 16) & 0xFFFF) as i16 as i32 };
                unsafe { ScreenToClient(hwnd, &mut p) };
                let tapped = with(|s| {
                    let (_, from, scroll, moved) = s.touch.as_mut()?;
                    *moved |= (p.y - from.y).abs().max((p.x - from.x).abs()) > scale(8);
                    let (to, moved) = (*scroll + (from.y - p.y) as f32, *moved);
                    if moved {
                        scroll_to(s, to);
                    }
                    if msg == WM_POINTERUP {
                        s.touch = None;
                        return (!moved).then(|| hit_at(s, p.x, p.y)).flatten();
                    }
                    None
                })
                .flatten();
                if let Some(hit) = tapped {
                    activate(hwnd, hit);
                }
                0
            }
            WM_LBUTTONUP => {
                if with(|s| s.bar_drag.take().is_some()).unwrap_or(false) {
                    unsafe { ReleaseCapture() };
                    return 0;
                }
                let (x, y) = at(lp);
                match with(|s| hit_at(s, x, y)).flatten() {
                    Some(hit) => {
                        with(|s| (s.focus, s.ring) = (Some(hit), false));
                        activate(hwnd, hit);
                    }
                    None => {
                        with(|s| s.capturing = false);
                        unsafe { InvalidateRect(hwnd, std::ptr::null(), 0) };
                    }
                }
                0
            }
            WM_CLOSE => {
                with(|s| s.done = true);
                0
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
        }
    }
}

/// "3 ملفات": Arabic counted nouns, Western digits.
fn files_ar(n: u64) -> String {
    match n {
        0 => "لا ملفات".into(),
        1 => "ملف واحد".into(),
        2 => "ملفان".into(),
        _ => counted(n, "ملفات", "ملفاً", "ملف"),
    }
}

/// What is said when one result could not go to the Recycle Bin: it is still there, and why.
fn stayed_text(name: &str, why: &str) -> String {
    format!("لم يُنقل «{name}» إلى سلة المحذوفات\n\nبقي في مكانه: {why}")
}

/// Delete result `i`, after saying what, how big and where it goes.
/// Protected places are refused (see qasd::clean); what the Recycle Bin can't take stays where
/// it is, never deleted for good instead. The work runs off the UI thread.
fn delete_item(i: usize) {
    use qasd::clean::Way;
    let a = app();
    let Some(it) = a.items.get(i).filter(|it| !it.history && !it.app && !it.calc && it.setting.is_none() && !it.leftover) else { return };
    let (path, name, size) = (it.path.clone(), it.name.clone(), it.size);
    let way = match qasd::clean::check(&path) {
        Ok(Way::Recycle) if !qasd::clean::has_bin(&path) => {
            ask(&stayed_text(&name, "لا سلة محذوفات في قرصه"), MB_OK | MB_ICONINFORMATION);
            return;
        }
        Ok(way) => way,
        Err(why) => {
            ask(
                &format!(
                    "لا يمكن حذف «{name}»:
{why}"
                ),
                MB_OK | MB_ICONINFORMATION,
            );
            return;
        }
    };
    let dest = match way {
        Way::Recycle => "سلة المحذوفات (يمكن استرجاعه منها)",
        Way::Permanent => "حذف نهائي، لأنه داخل مجلد كاش (لا يمكن استرجاعه)",
        Way::EmptyCache => "إفراغ مجلد الكاش نهائياً، ويبقى المجلد نفسه (لا يمكن استرجاعه)",
        Way::Link => "حذف الرابط وحده، لا ما يشير إليه",
    };
    let size = size.map_or_else(|| "غير معروف".to_string(), |n| ltr(&human_size(n)));
    let text = format!(
        "حذف «{name}»؟

المسار: {}
الحجم: {size}
الوجهة: {dest}",
        ltr(&path)
    );
    if ask(&text, MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2) != IDYES {
        return;
    }
    a.status = "جارٍ الحذف…".into();
    unsafe { InvalidateRect(a.hwnd, std::ptr::null(), 0) };
    let hw = a.hwnd as usize;
    std::thread::spawn(move || {
        let report = qasd::clean::delete(&path, way);
        let p = Box::into_raw(Box::new(Deleted { path, name, way, report }));
        if unsafe { PostMessageW(hw as HWND, WM_DELETED, 0, p as isize) } == 0 {
            drop(unsafe { Box::from_raw(p) });
        }
    });
}

/// "نقل 3 عناصر", "نقل عنصرين": Arabic counted nouns, as what is acted on.
fn of_items_ar(n: usize) -> String {
    if n == 2 { "عنصرين".into() } else { items_ar(n) }
}

/// At most `max` of `lines`, and how many more there are.
fn some_of(lines: Vec<String>, max: usize) -> String {
    let more = lines.len().saturating_sub(max);
    let mut out = lines.into_iter().take(max).collect::<Vec<_>>();
    if more > 0 {
        out.push(format!("… و{more} غيرها"));
    }
    out.join("\n")
}

fn whys(list: &[(String, String)]) -> Vec<String> {
    list.iter().map(|(what, why)| format!("{what}: {why}")).collect()
}

/// What each of `items` (path, name) is called in a list: its name, or its whole path if another has the same name.
fn told_apart(items: &[(&str, &str)]) -> Vec<String> {
    let same = |name: &str| items.iter().filter(|(_, n)| n.eq_ignore_ascii_case(name)).count() > 1;
    items.iter().map(|(path, name)| if same(name) { ltr(path) } else { format!("«{name}»") }).collect()
}

/// The question before several results go to the Recycle Bin: how many, their size, which ones,
/// and what will stay (which, why).
fn delete_question(names: &[String], bytes: Option<u64>, left: &[(String, String)]) -> String {
    let size = bytes.map_or_else(|| "غير معروف".to_string(), |n| ltr(&human_size(n)));
    let list = some_of(names.to_vec(), 6);
    let mut text =
        format!("نقل {} إلى سلة المحذوفات؟\n\n{list}\n\nالحجم: {size}\nالوجهة: سلة المحذوفات (يمكن الاسترجاع منها)", of_items_ar(names.len()));
    if !left.is_empty() {
        text += &format!("\n\nلن يُنقل:\n{}", some_of(whys(left), 4));
    }
    text
}

/// Move the results chosen together to the Recycle Bin, after one question that says how many,
/// how big, and what stays: nothing among several is ever deleted for good.
fn delete_picks() {
    use qasd::clean::Way;
    let a = app();
    let chosen: Vec<&Item> = a.picks.rows().filter_map(|i| a.items.get(i)).collect();
    let all = picked_paths();
    let called = told_apart(&chosen.iter().map(|it| (it.path.as_str(), it.name.as_str())).collect::<Vec<_>>());
    let (mut go, mut left) = (Vec::new(), Vec::new());
    for i in qasd::picks::outermost(&all) {
        let (path, name, size) = (all[i].clone(), called[i].clone(), chosen[i].size);
        let why = match qasd::clean::check(&path) {
            Ok(Way::Recycle) if !qasd::clean::has_bin(&path) => "لا سلة محذوفات في قرصه".to_string(),
            Ok(Way::Recycle) => {
                go.push((path, name, size));
                continue;
            }
            Ok(Way::Link) => "رابط، احذفه وحده".to_string(),
            Ok(_) => "كاش يُحذف نهائياً لا إلى السلة، احذفه وحده".to_string(),
            Err(why) => why,
        };
        left.push((name, why));
    }
    if go.is_empty() {
        let why = some_of(whys(&left), 6);
        ask(&format!("لا يمكن نقلها إلى سلة المحذوفات\n\n{why}"), MB_OK | MB_ICONINFORMATION);
        return;
    }
    let names: Vec<String> = go.iter().map(|g| g.1.clone()).collect();
    let bytes = go.iter().map(|g| g.2).sum::<Option<u64>>();
    if ask(&delete_question(&names, bytes, &left), MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2) != IDYES {
        return;
    }
    a.picks.clear();
    a.copied = None;
    a.status = "جارٍ النقل إلى سلة المحذوفات…".into();
    unsafe { InvalidateRect(a.hwnd, std::ptr::null(), 0) };
    let hw = a.hwnd as usize;
    std::thread::spawn(move || {
        let paths: Vec<String> = go.into_iter().map(|g| g.0).collect();
        let done = qasd::clean::recycle_all(&paths);
        let went = done.iter().filter(|r| r.is_ok()).count();
        let stayed = names.into_iter().zip(done).filter_map(|(n, r)| Some((n, r.err()?))).collect();
        // (what was inside a folder that went is gone with it)
        let gone = all.iter().filter(|p| std::fs::symlink_metadata(p).is_err()).cloned().collect();
        let p = Box::into_raw(Box::new(DeletedAll { went, gone, stayed }));
        if unsafe { PostMessageW(hw as HWND, WM_DELETED_ALL, 0, p as isize) } == 0 {
            drop(unsafe { Box::from_raw(p) });
        }
    });
}

fn on_deleted_all(d: Box<DeletedAll>) {
    let a = app();
    a.status = match (d.went, d.stayed.len()) {
        (0, _) => "لم يُنقل شيء إلى سلة المحذوفات".into(),
        (n, 0) => format!("نُقل إلى سلة المحذوفات: {}", items_ar(n)),
        (n, m) => format!("نُقل إلى سلة المحذوفات: {}، وبقي {m}", items_ar(n)),
    };
    let map_before = if pane() == Pane::Map { map_tiles() } else { Vec::new() };
    let before = a.items.len();
    for p in &d.gone {
        if let Some(i) = a.items.iter().position(|it| it.path == *p) {
            a.items.remove(i);
            a.picks.removed(i);
            a.sel -= (a.sel > i) as usize;
        }
    }
    if a.items.len() != before {
        a.gone_row = None;
        a.sel = a.sel.min(a.items.len().saturating_sub(1));
        a.sel_by_hand = false;
        a.snap_list = true;
        unhover_rows();
        ensure_visible();
        usage_changed(map_before);
    }
    layout();
    request_preview();
    if !d.stayed.is_empty() {
        let list = some_of(whys(&d.stayed), 8);
        ask(&format!("{}\n\nبقي في مكانه:\n{list}", a.status), MB_OK | MB_ICONINFORMATION);
    }
}

/// A program that was removed, for the window.
struct Uninstalled {
    name: String,
    /// The folders it may have left, with their sizes.
    leftovers: Vec<(String, u64)>,
}

/// A folder's size, not following links (leftovers are small; capped).
fn dir_size(p: &Path) -> u64 {
    let (mut total, mut stack, mut seen) = (0u64, vec![p.to_path_buf()], 0u32);
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            seen += 1;
            if seen > 200_000 {
                return total;
            }
            let Ok(md) = std::fs::symlink_metadata(e.path()) else { continue };
            if md.is_dir() {
                stack.push(e.path());
            } else if md.is_file() {
                total += md.len();
            }
        }
    }
    total
}

/// Remove program `i` with its own uninstaller (as Windows' settings do),
/// then show what it may have left behind, for the person to pick from.
fn uninstall(i: usize) {
    use windows_sys::Win32::System::Threading::{INFINITE, WaitForSingleObject};
    let a = app();
    let Some(p) = a.items.get(i).and_then(|it| it.program.clone()) else { return };
    let publisher = if p.publisher.is_empty() { String::new() } else { format!("الناشر: {}\n", p.publisher) };
    let text = format!(
        "إزالة «{}»؟\n\n{publisher}سيعمل مزيل البرنامج الرسمي، كما في إعدادات Windows. بعد انتهائه يعرض قصد ما قد يبقى منه لتختار ما تحذفه.",
        p.name
    );
    if ask(&text, MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2) != IDYES {
        return;
    }
    let (file, args) = qasd::programs::split_command(&p.uninstall);
    let (file, args, verb) = (w(&file), w(&args), w("open"));
    let mut sei: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    sei.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
    sei.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_FLAG_NO_UI;
    sei.hwnd = a.hwnd;
    sei.lpVerb = verb.as_ptr();
    sei.lpFile = file.as_ptr();
    sei.lpParameters = args.as_ptr();
    sei.nShow = SW_SHOWNORMAL;
    let modal = Modal::new();
    let ok = unsafe { ShellExecuteExW(&mut sei) } != 0;
    drop(modal);
    if !ok {
        a.status = format!("لم يعمل مزيل «{}» (أُلغي أو لم يُعثر عليه)", p.name);
        unsafe { InvalidateRect(a.hwnd, std::ptr::null(), 0) };
        return;
    }
    hide();
    let (hw, process) = (a.hwnd as usize, sei.hProcess as usize);
    std::thread::spawn(move || {
        if process != 0 {
            unsafe {
                WaitForSingleObject(process as HANDLE, INFINITE);
                CloseHandle(process as HANDLE);
            }
        }
        // Some uninstallers hand over to a copy of themselves and exit, so it may leave the
        // list later. One that was cancelled never does: then there is nothing to say.
        if !wait_gone(|| qasd::programs::installed(&p.key), std::thread::sleep) {
            return;
        }
        let leftovers = qasd::programs::leftovers(&p).into_iter().map(|f| (dir_size(Path::new(&f)), f)).map(|(n, f)| (f, n)).collect();
        let u = Box::into_raw(Box::new(Uninstalled { name: p.name.clone(), leftovers }));
        if unsafe { PostMessageW(hw as HWND, WM_UNINSTALLED, 0, u as isize) } == 0 {
            drop(unsafe { Box::from_raw(u) });
        }
    });
}

/// Wait for a program to leave the installed ones (`installed`): often at first, then now and
/// then for two hours. False: it is still there, so its removal was cancelled.
fn wait_gone(mut installed: impl FnMut() -> bool, mut sleep: impl FnMut(Duration)) -> bool {
    let mut waited = Duration::ZERO;
    while installed() {
        if waited >= Duration::from_secs(2 * 3600) {
            return false;
        }
        let step = Duration::from_secs(if waited < Duration::from_secs(300) { 2 } else { 30 });
        sleep(step);
        waited += step;
    }
    true
}

/// A program is gone. The person may be busy elsewhere by now, or typing here: nothing opens
/// and nothing they wrote changes. What it left behind waits in a row on top of the recent
/// searches and of the installed programs.
fn on_uninstalled(u: Box<Uninstalled>) {
    let a = app();
    a.leftovers.retain(|x| x.name != u.name);
    if programs_query(&a.query).is_some() && a.usage.is_none() {
        let rest = if u.leftovers.is_empty() {
            "ولم يُعثر على بقايا"
        } else {
            "وتظهر بقاياه أعلى القائمة عند البحث التالي"
        };
        a.status = format!("أُزيل «{}»، {rest}", u.name);
        unsafe { InvalidateRect(a.hwnd, std::ptr::null(), 0) };
    }
    if !u.leftovers.is_empty() {
        a.leftovers.push(*u);
    }
}

/// One row for each removed program (named like `words`) that still has folders here.
fn leftover_items(words: &str) -> Vec<Item> {
    let a = app();
    a.leftovers.iter_mut().for_each(|u| u.leftovers.retain(|(f, _)| Path::new(f).is_dir()));
    a.leftovers.retain(|u| !u.leftovers.is_empty());
    let words = words.to_lowercase();
    a.leftovers
        .iter()
        .filter(|u| u.name.to_lowercase().contains(&words))
        .map(|u| {
            let total = u.leftovers.iter().map(|(_, n)| n).sum();
            Item {
                name: format!("بقايا «{}»", u.name),
                dir: format!("{}  ·  {}", folders_ar(u.leftovers.len()), ltr(&human_size(total))),
                leftover: true,
                ..blank(&u.name)
            }
        })
        .collect()
}

/// A row with nothing but its path.
fn blank(path: &str) -> Item {
    Item { path: path.to_string(), ..item("/", false) }
}

/// The folders program `name` left, as rows: Delete sends one to the Recycle Bin, after asking.
fn show_leftovers(name: &str) {
    let a = app();
    let Some(u) = a.leftovers.iter().find(|u| u.name == name) else { return };
    // Not a search: these rows are the answer.
    next_seq();
    a.shown_seq = a.seq;
    set_busy(false);
    a.items = u
        .leftovers
        .iter()
        .map(|(f, n)| {
            let mut it = item(&String::from_utf8_lossy(&sys::from_user(f)), true);
            it.size = Some(*n);
            it
        })
        .collect();
    a.status = format!("بقايا محتملة من «{name}»: اختر ما تحذفه بـ Delete (إلى سلة المحذوفات)");
    a.sel = 0;
    a.top = 0.0;
    a.snap_list = true;
    unhover_rows();
    layout();
    request_preview();
}

/// The rows of disk usage changed: its total, and the bars and the map moving from `map_before`.
fn usage_changed(map_before: Vec<Tile>) {
    let a = app();
    if let Some((_, total)) = a.usage.as_mut() {
        let new_total: u64 = a.items.iter().filter_map(|it| it.size).sum();
        *total = new_total;
        // The bars and the map move to the new parts from where they are.
        let grow = a.bars_anim.map_or(1.0, |t0| eased(t0, BARS_MS));
        for it in &mut a.items {
            it.share_from += (it.share - it.share_from) * grow;
            it.share = if new_total > 0 { it.size.unwrap_or(0) as f32 / new_total as f32 } else { 0.0 };
        }
        a.bars_anim = Some(Instant::now());
        a.map_anim = Some(MapAnim { t0: Instant::now(), step: MapStep::Shift, old: map_before });
        anim_start();
    }
}

fn on_deleted(d: Box<Deleted>) {
    use qasd::clean::Way;
    let a = app();
    let r = &d.report;
    a.status = match (&r.error, d.way) {
        (Some(e), Way::Recycle) => format!("بقي «{}» في مكانه: {e}", d.name),
        (Some(e), _) => e.clone(),
        (None, Way::Recycle) => format!("نُقل «{}» إلى سلة المحذوفات", d.name),
        (None, Way::Link) => "حُذف الرابط".into(),
        (None, _) => format!("حُذف نهائياً: {}، {}", files_ar(r.files), ltr(&human_size(r.bytes))),
    };
    if !r.skipped.is_empty() {
        a.status += &format!("  ·  تُخطّي {} (مستخدم الآن أو بلا صلاحية)", files_ar(r.skipped.len() as u64));
    }
    // Gone: off the list now (the index catches up by itself).
    let map_before = if pane() == Pane::Map { map_tiles() } else { Vec::new() };
    if r.error.is_none() && !Path::new(&d.path).exists() {
        if let Some(i) = a.items.iter().position(|it| it.path == d.path) {
            // It fades, and the rows below close the gap; the list never ends on an empty row.
            a.gone_row = Some((Instant::now(), i, a.items.remove(i)));
            unhover_rows();
            a.picks.removed(i);
            a.sel_by_hand = false;
            a.sel = if a.sel > i { a.sel - 1 } else { a.sel }.min(a.items.len().saturating_sub(1));
            ensure_visible();
            anim_start();
        }
    } else if let Some(it) = a.items.iter_mut().find(|it| it.path == d.path) {
        it.size = it.size.map(|n| n.saturating_sub(r.bytes));
    }
    usage_changed(map_before);
    layout();
    request_preview();
    if let (Some(e), Way::Recycle) = (&r.error, d.way) {
        ask(&stayed_text(&d.name, e), MB_OK | MB_ICONINFORMATION);
    }
    if !r.skipped.is_empty() {
        let mut list: Vec<String> = r.skipped.iter().take(12).map(|s| ltr(s)).collect();
        if r.skipped.len() > 12 {
            list.push(format!("… و{} غيرها", r.skipped.len() - 12));
        }
        ask(
            &format!(
                "{}

تُخطّي ما يلي لأنه مستخدم الآن أو بلا صلاحية:
{}",
                a.status,
                list.join(
                    "
"
                )
            ),
            MB_OK | MB_ICONINFORMATION,
        );
    }
}

/// Where a menu opened from the keyboard goes: under row `i`.
fn under_row(i: usize) -> POINT {
    let a = app();
    let row = (i as f32 + 1.0 - a.top).clamp(1.0, max_rows() as f32);
    let mut p = POINT { x: scale(62), y: head() + scale(PAD) / 2 + (row * scale(row_h()) as f32) as i32 - scale(8) };
    unsafe { ClientToScreen(a.hwnd, &mut p) };
    p
}

/// The right-click menu for the results chosen together.
fn picks_menu(pt: POINT) {
    let a = app();
    let cmd = unsafe {
        let m = CreatePopupMenu();
        let (copy, del) = (w("نسخ المسارات\tCtrl+C"), w("نقل إلى سلة المحذوفات…\tDelete"));
        AppendMenuW(m, MF_STRING, CMD_COPY_PATH as usize, copy.as_ptr());
        AppendMenuW(m, MF_STRING, CMD_DELETE as usize, del.as_ptr());
        let cmd = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_LAYOUTRTL, pt.x, pt.y, 0, a.hwnd, std::ptr::null()) as u32;
        DestroyMenu(m);
        cmd
    };
    match cmd {
        CMD_COPY_PATH => copy_paths(),
        CMD_DELETE => delete_picks(),
        _ => {}
    }
}

/// The right-click menu for result `i`: ours on top (open its location,
/// copy its path), then the shell's own, as in Explorer. At the
/// mouse, or under the row when opened from the keyboard.
fn context_menu(i: usize, at: Option<POINT>) {
    let a = app();
    let Some(it) = a.items.get(i).filter(|it| !it.history && !it.leftover) else { return };
    // (it holds back new results until the menu's choice is done, so `i` stays this row)
    let _modal = Modal::new();
    if several() && a.picks.has(i) {
        return picks_menu(at.unwrap_or_else(|| under_row(i)));
    }
    a.picks.clear();
    a.sel_by_hand = true;
    let path = it.path.clone();
    let program = it.program.is_some();
    let calc = it.calc;
    let setting = it.setting.is_some();
    let is_app = it.app;
    let is_dir = it.is_dir;
    let elevated = runnable(it);
    a.sel = i;
    unsafe { InvalidateRect(a.hwnd, std::ptr::null(), 0) };
    let pt = at.unwrap_or_else(|| under_row(i));
    // The calculator and Settings rows have one action each, not a file menu.
    if calc || setting {
        unsafe {
            let m = CreatePopupMenu();
            let label = w(if calc { "نسخ الناتج" } else { "فتح الإعداد" });
            AppendMenuW(m, MF_STRING, CMD_REVEAL as usize, label.as_ptr());
            let cmd = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_LAYOUTRTL, pt.x, pt.y, 0, a.hwnd, std::ptr::null()) as u32;
            DestroyMenu(m);
            if cmd == CMD_REVEAL {
                open(i, false);
            }
        }
        return;
    }
    if program {
        unsafe {
            let m = CreatePopupMenu();
            let (remove, folder) = (w("إزالة البرنامج…\tDelete"), w("فتح مجلد التثبيت"));
            AppendMenuW(m, MF_STRING, CMD_DELETE as usize, remove.as_ptr());
            AppendMenuW(m, MF_STRING, CMD_REVEAL as usize, folder.as_ptr());
            let cmd = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_LAYOUTRTL, pt.x, pt.y, 0, a.hwnd, std::ptr::null()) as u32;
            DestroyMenu(m);
            match cmd {
                CMD_DELETE => uninstall(i),
                CMD_REVEAL => open(i, false),
                _ => {}
            }
        }
        return;
    }
    unsafe {
        let m = CreatePopupMenu();
        let reveal = w("فتح موقع الملف");
        let copy = w("نسخ المسار");
        AppendMenuW(m, MF_STRING, CMD_REVEAL as usize, reveal.as_ptr());
        AppendMenuW(m, MF_STRING, CMD_COPY_PATH as usize, copy.as_ptr());
        let mut count = 2usize;
        if elevated {
            let runas = w("تشغيل كمسؤول\tCtrl+Shift+Enter");
            AppendMenuW(m, MF_STRING, CMD_RUNAS as usize, runas.as_ptr());
            count += 1;
        }
        let usage = w("ما الذي يشغل المساحة؟\tCtrl+U");
        if is_dir {
            AppendMenuW(m, MF_STRING, CMD_USAGE as usize, usage.as_ptr());
            count += 1;
        }
        let del = w("حذف…	Delete");
        if !is_app {
            AppendMenuW(m, MF_STRING, CMD_DELETE as usize, del.as_ptr());
            count += 1;
        }
        AppendMenuW(m, MF_SEPARATOR, 0, std::ptr::null());
        // Shift+right-click: the extended items too, as in Explorer.
        let extended = GetKeyState(VK_SHIFT as i32) < 0;
        let shell = shell_menu::fill(&path, a.hwnd, m, (count + 1) as u32, extended);
        let cmd = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_LAYOUTRTL, pt.x, pt.y, 0, a.hwnd, std::ptr::null()) as u32;
        match cmd {
            0 => {}
            CMD_REVEAL => open(i, true),
            CMD_COPY_PATH => copy_path(i),
            CMD_RUNAS => run_as_admin(i),
            CMD_USAGE => {
                a.sel = i;
                usage_of_selection();
            }
            CMD_DELETE => delete_item(i),
            id if id >= shell_menu::FIRST => {
                if let Some(s) = &shell {
                    s.invoke(id, a.hwnd, pt.x, pt.y);
                }
                history::remember(&a.query);
                // The file may be gone or renamed: done here.
                hide();
            }
            _ => {}
        }
        drop(shell);
        DestroyMenu(m);
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if APP.load(Ordering::Relaxed).is_null() {
        return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
    }
    let a = app();
    match msg {
        WM_PAINT => {
            paint();
            0
        }
        WM_ERASEBKGND => 1,
        WM_HOTKEY if wp as i32 == HOTKEY_ID => {
            if unsafe { IsWindowVisible(hwnd) } != 0 && unsafe { GetForegroundWindow() } == hwnd && a.hide_anim.is_none() {
                hide();
            } else {
                show();
            }
            0
        }
        WM_SHOW_ME => {
            show();
            0
        }
        WM_ACTIVATE => {
            if (wp & 0xFFFF) as u32 == WA_INACTIVE && !a.menu_up {
                hide();
            }
            0
        }
        WM_COMMAND => {
            // EN_CHANGE from the search box.
            if (wp >> 16) as u32 == EN_CHANGE && lp as HWND == a.edit && !a.quiet {
                search();
            }
            0
        }
        WM_CTLCOLOREDIT => {
            let t = theme(a.light);
            unsafe {
                SetTextColor(wp as HDC, t.text);
                SetBkColor(wp as HDC, t.input);
            }
            a.edit_brush as LRESULT
        }
        WM_RESULTS | WM_DELETED | WM_DELETED_ALL | WM_UNINSTALLED if a.menu_up => {
            a.held.push((msg, lp));
            0
        }
        WM_RESULTS => {
            let ans = unsafe { Box::from_raw(lp as *mut Answer) };
            on_results(ans);
            0
        }
        WM_FRAME => {
            anim_tick();
            // (painted before the next one is asked for: frames never pile up)
            unsafe { UpdateWindow(hwnd) };
            FRAME_DUE.store(false, Ordering::Release);
            0
        }
        WM_APPS => {
            // The first list of apps came after a search that needed it.
            if unsafe { IsWindowVisible(hwnd) } != 0
                && a.usage_asked.is_none()
                && !a.query.trim().is_empty()
                && !stale()
                && a.sel == 0
                && a.top == 0.0
                && !several()
            {
                search();
            }
            0
        }
        WM_TIMER if wp == TIMER_RETRY => {
            unsafe { KillTimer(hwnd, TIMER_RETRY) };
            if a.menu_up {
                unsafe { SetTimer(hwnd, TIMER_RETRY, 1000, None) };
            } else {
                retry();
            }
            0
        }
        WM_TIMER if wp == TIMER_BUSY => {
            set_busy(stale() && a.hide_anim.is_none() && unsafe { IsWindowVisible(hwnd) } != 0);
            0
        }
        WM_TIMER if wp == TIMER_COPIED => {
            unsafe { KillTimer(hwnd, TIMER_COPIED) };
            if let Some((t0, _, leaving)) = &mut a.copied {
                (*t0, *leaving) = (Instant::now(), true);
                anim_start();
            }
            0
        }
        WM_TIMER if wp == TIMER_FRONT => {
            unsafe { KillTimer(hwnd, TIMER_FRONT) };
            hide_if_behind();
            0
        }
        WM_MOUSEMOVE => {
            let (x, y) = ((lp & 0xFFFF) as i16 as i32, ((lp >> 16) & 0xFFFF) as i16 as i32);
            a.mouse_in = true;
            if let Some(grip) = a.bar_drag {
                drag_bar(y, grip);
            }
            hover_at(x, y);
            // Told when the mouse leaves, to unlight a button.
            let mut tme = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
            unsafe { TrackMouseEvent(&mut tme) };
            0
        }
        MOUSE_LEFT => {
            a.mouse_in = false;
            if a.bar_drag.is_none() {
                set_hover(None, None, false);
            }
            0
        }
        WM_SETCURSOR if (lp & 0xFFFF) as u32 == HTCLIENT && a.hover_btn.is_some() => {
            unsafe { SetCursor(LoadCursorW(std::ptr::null_mut(), IDC_HAND)) };
            1
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_RBUTTONUP | WM_MOUSEWHEEL if a.hide_anim.is_some() => 0,
        WM_LBUTTONUP | WM_CAPTURECHANGED => {
            if a.bar_drag.take().is_some() {
                unsafe { ReleaseCapture() };
                hover_here();
            }
            0
        }
        // A finger on the results scrolls them; a tap selects, as a click does, a second one opens,
        // and a long press is a right-click. (Elsewhere touches become mouse clicks by themselves.)
        WM_POINTERDOWN if a.hide_anim.is_none() && a.touch.is_none() && is_touch(wp) => {
            let mut p = POINT { x: (lp & 0xFFFF) as i16 as i32, y: ((lp >> 16) & 0xFFFF) as i16 as i32 };
            unsafe { ScreenToClient(hwnd, &mut p) };
            if row_at(p.x, p.y).is_none() || bar_at(p.x, p.y) {
                return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
            }
            a.touch = Some(Touch { id: (wp & 0xFFFF) as u32, x: p.x, y: p.y, top: a.top_glide.now(SCROLL_MS), moved: false, since: Instant::now() });
            0
        }
        WM_POINTERUPDATE | WM_POINTERUP | WM_POINTERCAPTURECHANGED if a.touch.as_ref().is_some_and(|t| t.id == (wp & 0xFFFF) as u32) => {
            let mut p = POINT { x: (lp & 0xFFFF) as i16 as i32, y: ((lp >> 16) & 0xFFFF) as i16 as i32 };
            unsafe { ScreenToClient(hwnd, &mut p) };
            if msg == WM_POINTERCAPTURECHANGED {
                a.touch = None;
                return 0;
            }
            if let Some(t) = &mut a.touch {
                t.moved |= (p.y - t.y).abs().max((p.x - t.x).abs()) > scale(8);
                if t.moved {
                    scroll_to(t.top + (t.y - p.y) as f32 / scale(row_h()) as f32, false);
                }
            }
            if msg == WM_POINTERUP
                && let Some(t) = a.touch.take()
                && !t.moved
            {
                tap(&t);
            }
            0
        }
        WM_LBUTTONDOWN => {
            let (x, y) = ((lp & 0xFFFF) as i16 as i32, ((lp >> 16) & 0xFFFF) as i16 as i32);
            a.pressed.clear();
            if bar_at(x, y) {
                // On the mark: hold it there. Elsewhere on its track: bring it under the mouse.
                if let Some((_, _, top, h)) = bar_geom() {
                    let grip = if (top..top + h).contains(&y) { y - top } else { h / 2 };
                    a.bar_drag = Some(grip);
                    unsafe { SetCapture(hwnd) };
                    drag_bar(y, grip);
                }
                return 0;
            }
            if let Some(b) = btn_at(x, y) {
                match b {
                    Btn::Usage if a.usage.is_some() => exit_usage(),
                    Btn::Usage => act(Act::Usage),
                    Btn::Map => toggle_map(),
                    // The toggle flips the preview both ways; ✕ closes it.
                    Btn::Toggle | Btn::Close => toggle_preview(),
                    Btn::Chip(i) => apply_chip(i),
                    Btn::Crumb(i) => {
                        if let Some((_, _, target)) = crumb_rects().into_iter().nth(i) {
                            navigate_usage(target);
                        }
                    }
                }
                unsafe { SetFocus(a.edit) };
                return 0;
            }
            if let Some(t) = map_at(x, y).filter(|t| t.rest > 0) {
                // The small ones together: the list goes to the first of them.
                select(t.item);
            } else if let Some(i) = item_at(x, y) {
                if a.items[i].history {
                    apply_history(i);
                } else {
                    a.pressed = a.items[i].path.clone();
                    let (ctrl, shift) = unsafe { (GetKeyState(VK_CONTROL as i32) < 0, GetKeyState(VK_SHIFT as i32) < 0) };
                    // On one of several, it may be the start of dragging them all: the click counts once it isn't.
                    let one_of_them = several() && a.picks.has(i) && !shift;
                    if !one_of_them {
                        click_select(i, ctrl, shift);
                    }
                    // Held and moved past the drag distance: drag the file out.
                    let mut p = POINT { x, y };
                    unsafe { ClientToScreen(hwnd, &mut p) };
                    if unsafe { DragDetect(hwnd, p) } != 0 {
                        if several() && a.picks.has(i) {
                            start_drag_all();
                        } else {
                            start_drag(i);
                        }
                    } else if one_of_them && a.items.get(i).is_some_and(|it| it.path == a.pressed) {
                        click_select(i, ctrl, false);
                    }
                }
            } else {
                let mut before: RECT = unsafe { std::mem::zeroed() };
                unsafe { GetWindowRect(hwnd, &mut before) };
                a.show_anim = None;
                a.win_t0 = None;
                // (new results wait: they would pull the window back to its old place)
                let modal = Modal::new();
                unsafe {
                    SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA);
                    ReleaseCapture();
                    SendMessageW(hwnd, WM_NCLBUTTONDOWN, HTCAPTION as usize, 0);
                }
                drop(modal);
                let mut after: RECT = unsafe { std::mem::zeroed() };
                unsafe { GetWindowRect(hwnd, &mut after) };
                if (after.left, after.top) != (before.left, before.top) {
                    a.anchor = (after.left, after.right - after.left, after.top);
                    save_window_pos(Some((after.left, after.top)));
                }
            }
            unsafe { SetFocus(a.edit) };
            0
        }
        WM_PREVIEW => {
            on_preview(unsafe { Box::from_raw(lp as *mut Preview) });
            0
        }
        WM_DELETED => {
            on_deleted(unsafe { Box::from_raw(lp as *mut Deleted) });
            0
        }
        WM_DELETED_ALL => {
            on_deleted_all(unsafe { Box::from_raw(lp as *mut DeletedAll) });
            0
        }
        WM_SPACE => {
            on_space(*unsafe { Box::from_raw(lp as *mut Vec<Space>) });
            0
        }
        WM_UNINSTALLED => {
            on_uninstalled(unsafe { Box::from_raw(lp as *mut Uninstalled) });
            0
        }
        WM_RBUTTONUP => {
            let (x, y) = ((lp & 0xFFFF) as i16 as i32, ((lp >> 16) & 0xFFFF) as i16 as i32);
            if let Some(i) = item_at(x, y) {
                let mut p = POINT { x, y };
                unsafe { ClientToScreen(hwnd, &mut p) };
                context_menu(i, Some(p));
            } else if a.window_pos.is_some() {
                let mut p = POINT { x, y };
                unsafe { ClientToScreen(hwnd, &mut p) };
                let modal = Modal::new();
                let cmd = unsafe {
                    let m = CreatePopupMenu();
                    let label = w("إعادة للمنتصف");
                    AppendMenuW(m, MF_STRING, CMD_RESET_POS, label.as_ptr());
                    let cmd = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_LAYOUTRTL, p.x, p.y, 0, hwnd, std::ptr::null());
                    DestroyMenu(m);
                    cmd
                };
                drop(modal);
                if cmd as usize == CMD_RESET_POS {
                    reset_window_pos();
                }
            }
            0
        }
        WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM | WM_MENUCHAR if a.menu_up => match shell_menu::message(msg, wp, lp) {
            Some(r) => r,
            None => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
        },
        WM_LBUTTONDBLCLK => {
            let (x, y) = ((lp & 0xFFFF) as i16 as i32, ((lp >> 16) & 0xFFFF) as i16 as i32);
            // (the rows may have changed between the clicks: only what was clicked first opens)
            if let Some(i) = item_at(x, y).filter(|&i| !a.items[i].history && a.items[i].path == a.pressed && !bar_at(x, y)) {
                let ctrl = unsafe { GetKeyState(VK_CONTROL as i32) } < 0;
                open(i, ctrl);
            }
            0
        }
        WM_MOUSEWHEEL => {
            let delta = ((wp >> 16) & 0xFFFF) as i16 as i32;
            // A wheel's notch glides; a touchpad's small steps are followed as they come.
            let notch = delta.unsigned_abs() >= WHEEL_DELTA;
            scroll_to(a.top + wheel_rows(delta), notch);
            0
        }
        WM_DPICHANGED => {
            set_fonts((wp & 0xFFFF) as u32);
            if lp != 0 {
                let sr = unsafe { &*(lp as *const RECT) };
                a.work = work_area(unsafe { MonitorFromRect(sr, MONITOR_DEFAULTTONEAREST) });
                a.anchor = (sr.left, total_width(), sr.top);
                unsafe { SetWindowPos(hwnd, std::ptr::null_mut(), sr.left, sr.top, total_width(), window_height(), SWP_NOZORDER | SWP_NOACTIVATE) };
            }
            layout();
            0
        }
        WM_SETTINGCHANGE => {
            tray_update();
            let light = system_light();
            if light != a.light {
                a.light = light;
                set_theme();
                unsafe { InvalidateRect(hwnd, std::ptr::null(), 0) };
            }
            0
        }
        WM_TRAY => {
            match (lp & 0xFFFF) as u32 {
                WM_LBUTTONUP => show(),
                NIN_BALLOONUSERCLICK => open_low_space(),
                WM_RBUTTONUP | WM_CONTEXTMENU => tray_menu(),
                _ => {}
            }
            0
        }
        WM_DESTROY => {
            tray(false);
            unsafe { PostQuitMessage(0) };
            0
        }
        m if m == a.taskbar_created && m != 0 => {
            // Explorer restarted: the tray icon is gone; add it back.
            tray(true);
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

fn main() {
    // No console here: a panic goes to %LOCALAPPDATA%\Qasd\window.log.
    std::panic::set_hook(Box::new(|info| {
        let _ = std::fs::create_dir_all(data_dir());
        let bt = std::backtrace::Backtrace::force_capture();
        let _ = std::fs::write(data_dir().join("window.log"), format!("{info}\n{bt}"));
    }));
    // `qasdw --daemon`: what the sign-in task runs. It starts the daemon
    // (with this process's rights) and exits; being a window-subsystem exe,
    // no console window shows at sign-in.
    if std::env::args().any(|a| a == "--daemon") {
        let _ = qasd::pipe::connect_or_start(&data_dir(), &daemon_exe());
        return;
    }
    // GDI+ for the smooth shapes (kept for the process's life).
    let mut token = 0usize;
    let input = gdip::GdiplusStartupInput { GdiplusVersion: 1, DebugEventCallback: 0, SuppressBackgroundThread: 0, SuppressExternalCodecs: 0 };
    unsafe { gdip::GdiplusStartup(&mut token, &input, std::ptr::null_mut()) };
    // OLE, not just COM: the shell's "Copy" puts a data object on the clipboard.
    let _ = unsafe { windows::Win32::System::Ole::OleInitialize(None) };
    let class = w(&format!("{CLASS}{}", test_name().unwrap_or_default()));
    // One instance: a second start shows the first one's window.
    let mutex = w(&format!(r"Local\QasdSearchWindow{}", test_name().unwrap_or_default()));
    unsafe {
        CreateMutexW(std::ptr::null(), 0, mutex.as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let other = FindWindowW(class.as_ptr(), std::ptr::null());
            if !other.is_null() {
                PostMessageW(other, WM_SHOW_ME, 0, 0);
            }
            return;
        }
    }
    let hinst = unsafe { GetModuleHandleW(std::ptr::null()) };
    let icon = unsafe { LoadImageW(hinst, 1 as _, IMAGE_ICON, 0, 0, LR_DEFAULTSIZE | LR_SHARED) } as HICON;
    let small = unsafe { LoadImageW(hinst, 1 as _, IMAGE_ICON, GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON), LR_SHARED) } as HICON;
    let wc = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        style: CS_DROPSHADOW | CS_DBLCLKS,
        lpfnWndProc: Some(wndproc),
        cbClsExtra: 0,
        cbWndExtra: 0,
        hInstance: hinst,
        hIcon: icon,
        hCursor: unsafe { LoadCursorW(std::ptr::null_mut(), IDC_ARROW) },
        hbrBackground: std::ptr::null_mut(),
        lpszMenuName: std::ptr::null(),
        lpszClassName: class.as_ptr(),
        hIconSm: small,
    };
    unsafe { RegisterClassExW(&wc) };
    let title = w("قصد");
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_LAYERED,
            class.as_ptr(),
            title.as_ptr(),
            WS_POPUP | WS_CLIPCHILDREN, // (painting over the search box would make its text blink)
            0,
            0,
            WIDTH,
            HEAD,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinst,
            std::ptr::null(),
        )
    };
    // Rounded corners (Windows 11).
    let round: i32 = 2; // DWMWCP_ROUND
    unsafe { DwmSetWindowAttribute(hwnd, 33, (&raw const round).cast(), 4) };
    let edit_class = w("EDIT");
    let edit = unsafe {
        CreateWindowExW(
            0,
            edit_class.as_ptr(),
            std::ptr::null(),
            WS_CHILD | WS_VISIBLE | ES_AUTOHSCROLL as u32,
            0,
            0,
            100,
            30,
            hwnd,
            std::ptr::null_mut(),
            hinst,
            std::ptr::null(),
        )
    };
    let cue = w("ابحث عن ملف أو مجلد…\u{200F}");
    unsafe { SendMessageW(edit, EM_SETCUEBANNER, 1, cue.as_ptr() as isize) };

    let (tx, rx) = std::sync::mpsc::channel();
    let hw = hwnd as usize;
    std::thread::spawn(move || worker(rx, hw));
    let (slow_tx, slow_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || worker(slow_rx, hw));
    let (ptx, prx) = std::sync::mpsc::channel();
    std::thread::spawn(move || preview_thread(prx, hw));
    let _ = PACER.set(std::thread::spawn(move || pacer(hw)).thread().clone());
    let dpi = test_dpi().unwrap_or(unsafe { GetDpiForWindow(hwnd) }.max(96));
    let cfg = qasd::config::Config::load();
    let (hotkey_mods, hotkey_vk) = qasd::config::parse_hotkey(&cfg.hotkey).unwrap_or((MOD_ALT, b'Q' as u32));
    let hotkey_label = qasd::config::format_hotkey(hotkey_mods, hotkey_vk).unwrap_or_else(|| "Alt+Q".to_string());
    let app = Box::new(App {
        hwnd,
        edit,
        dpi,
        fonts: Fonts::new(dpi),
        light: system_light(),
        edit_brush: std::ptr::null_mut(),
        items: Vec::new(),
        sel: 0,
        picks: Picks::default(),
        sel_by_hand: false,
        top: 0.0,
        pending: Pending::default(),
        pending_move: 0,
        picked: None,
        usage_hist: None,
        typed: String::new(),
        held: Vec::new(),
        usage_asked: None,
        pressed: String::new(),
        work: work_area(unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTOPRIMARY) }),
        anchor: (0, 0, 0),
        bar_drag: None,
        touch: None,
        last_tap: None,
        mouse_in: false,
        glows: Vec::new(),
        leftovers: Vec::new(),
        gone_row: None,
        copied: None,
        busy: None,
        indexing: false,
        map_on: cfg.map,
        map_anim: None,
        sel_glide: Glide::at(0.0),
        top_glide: Glide::at(0.0),
        win_t0: None,
        win_from: RECT { left: 0, top: 0, right: 0, bottom: 0 },
        win_to: RECT { left: 0, top: 0, right: 0, bottom: 0 },
        pane_anim: None,
        pane_shown: false,
        list_slide: None,
        usage_dir: 2,
        hide_anim: None,
        snap_list: true,
        hover: None,
        status: String::new(),
        seq: 0,
        shown_seq: 0,
        jobs: tx,
        slow_jobs: slow_tx,
        icons: HashMap::new(),
        images: 0,
        query: String::new(),
        tray_icon: small,
        taskbar_created: unsafe { RegisterWindowMessageW(w("TaskbarCreated").as_ptr()) },
        menu_up: false,
        preview_on: cfg.preview,
        hotkey_mods,
        hotkey_vk,
        hotkey_label: hotkey_label.clone(),
        preview: None,
        previews: ptx,
        preview_seq: 0,
        hover_btn: None,
        usage: None,
        usage_select: None,
        usage_back: Vec::new(),
        usage_fwd: Vec::new(),
        explorer_dir: None,
        quiet: false,
        show_anim: None,
        bars_anim: None,
        preview_anim: None,
        window_pos: cfg.window_pos,
        window_w: cfg.window_w,
        low_told: low_told_read(),
        low_dir: "/".into(),
    });
    APP.store(Box::into_raw(app), Ordering::Relaxed);
    unsafe { SendMessageW(edit, WM_SETFONT, crate::app().fonts.input as usize, 1) };
    set_theme();
    tray(true);
    if test_name().is_none() {
        std::thread::spawn(move || space_watch(hw));
    }
    // Warm the daemon (and its index) now, not on the first keystroke.
    let _ = crate::app().jobs.send(Job::Warm);

    if !register_hotkey(hwnd, hotkey_mods, hotkey_vk) {
        let text = w(&format!("الاختصار {hotkey_label} مستخدم من برنامج آخر.\nيمكنك فتح البحث أو تغييره من أيقونة قصد في شريط المهام."));
        let cap = w("قصد");
        unsafe { MessageBoxW(std::ptr::null_mut(), text.as_ptr(), cap.as_ptr(), MB_OK | MB_ICONWARNING | MB_RTLREADING | MB_RIGHT) };
    }
    // `qasdw --show [--query text]`: open right away (from a shortcut or script).
    let args: Vec<String> = std::env::args().collect();
    if let Some(q) = args.iter().position(|a| a == "--query").and_then(|i| args.get(i + 1)) {
        let ws = w(q);
        unsafe { SetWindowTextW(edit, ws.as_ptr()) };
    }
    if args.iter().any(|a| a == "--show" || a == "--query" || a == "--usage") {
        show();
    }
    // `qasdw --usage [folder]`: open on what takes the space (every drive).
    if let Some(i) = args.iter().position(|a| a == "--usage") {
        let dir = args
            .get(i + 1)
            .filter(|a| !a.starts_with("--"))
            .map_or_else(|| "/".to_string(), |p| String::from_utf8_lossy(&sys::from_user(p)).into_owned());
        open_usage(dir);
    }

    let mut msg: MSG = unsafe { std::mem::zeroed() };
    while unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {
        if matches!(msg.message, WM_KEYDOWN | WM_SYSKEYDOWN) && msg.hwnd == edit && key(msg.wParam as u32, msg.lParam & (1 << 30) != 0) {
            continue;
        }
        // (Enter and Esc would beep in a single-line EDIT.)
        if msg.message == WM_CHAR && msg.hwnd == edit && matches!(msg.wParam, 0x0D | 0x1B | 0x7F) {
            continue;
        }
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crumbs_split_root_and_nested() {
        assert_eq!(usage_crumbs("/"), vec![("كل الأقراص".into(), "/".into())]);
        assert_eq!(
            usage_crumbs("/C:/Users/suailali/Downloads"),
            vec![
                ("كل الأقراص".into(), "/".into()),
                ("C:".into(), "/C:".into()),
                ("Users".into(), "/C:/Users".into()),
                ("suailali".into(), "/C:/Users/suailali".into()),
                ("Downloads".into(), "/C:/Users/suailali/Downloads".into()),
            ]
        );
    }

    #[test]
    fn file_url_decodes_spaces_and_arabic() {
        assert_eq!(
            decode_file_url("file:///C:/Users/Ali%20H/Desktop/%D8%A7%D9%84%D9%85%D8%B3%D8%AA%D9%88%D8%AF%D8%B9").as_deref(),
            Some(r"C:\Users\Ali H\Desktop\المستودع")
        );
        assert_eq!(decode_file_url("https://example.com"), None);
    }

    #[test]
    fn usage_list_comes_from_the_side_you_went() {
        assert_eq!(usage_side("/", "/C:"), -1);
        assert_eq!(usage_side("/C:/Users", "/C:/Users/ali"), -1);
        assert_eq!(usage_side("/C:/Users/ali", "/C:/Users"), 1);
        assert_eq!(usage_side("/C:/Users", "/"), 1);
        assert_eq!(usage_side("/C:/Users", "/C:/Users2"), 0, "a sibling with the same start is not under it");
        assert_eq!(usage_side("/C:/Users", "/C:/Users"), 2);
    }

    #[test]
    fn glide_heads_on_from_where_it_is_drawn() {
        let mut g = Glide::at(2.0);
        assert!(!g.aim(2.0, 1000), "the same row is no move");
        assert!(g.aim(6.0, 1000));
        std::thread::sleep(std::time::Duration::from_millis(60));
        let mid = g.now(1000);
        assert!(mid > 2.0 && mid < 6.0, "{mid}");
        // A held key turns it back mid-way: it leaves from there, not from 6 or 2.
        g.aim(1.0, 1000);
        assert!((g.from - mid).abs() < 0.2, "{} vs {mid}", g.from);
        assert!(g.moving(1000));
        let mut g = Glide::at(0.0);
        g.aim(3.0, 5);
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert!(!g.moving(5), "a finished glide stops");
        assert_eq!(g.now(5), 3.0);
    }

    #[test]
    fn a_request_runs_only_on_the_results_it_was_made_for() {
        let open = Act::Open { reveal: false };
        let mut p = Pending::default();
        assert_eq!(p.due(1), None, "nothing was asked");
        p.ask(5, open);
        assert_eq!(p.due(5), Some(open));
        assert_eq!(p.due(5), None, "one press, one open");
        p.ask(5, open);
        assert_eq!(p.due(6), None, "the text changed: another search answered");
        assert_eq!(p.due(5), None, "and it does not come back");
        p.ask(7, open);
        p.cancel();
        assert_eq!(p.due(7), None, "the window closed");
        p.ask(8, open);
        p.ask(8, Act::Copy);
        assert_eq!(p.due(8), Some(Act::Copy), "the last key pressed wins");
    }

    #[test]
    fn small_wheel_steps_add_up_to_a_notch() {
        assert_eq!(wheel_rows(-120), 3.0);
        assert_eq!(wheel_rows(240), -6.0);
        let mut top = 0.0;
        (0..40).for_each(|_| top += wheel_rows(-3));
        assert!((top - 3.0f32).abs() < 1e-3, "forty steps of 3 are one notch, not forty: {top}");
        assert!(wheel_rows(-1).abs() < 0.03);
    }

    #[test]
    fn only_moving_and_deleting_text_repeat() {
        for k in [VK_UP, VK_DOWN, VK_PRIOR, VK_NEXT] {
            assert!(repeats(k, false, false));
        }
        assert!(repeats(VK_BACK, true, false), "Ctrl+Backspace deletes word after word");
        for k in [VK_RETURN, VK_ESCAPE, VK_DELETE, VK_BACK, VK_F5, b'U' as u16, b'1' as u16] {
            assert!(!repeats(k, k > 0x30, false), "{k:#x}");
        }
        assert!(!repeats(VK_UP, false, true), "Alt+Up goes up one folder a press");
    }

    #[test]
    fn a_window_returns_to_the_exact_place_it_was_put() {
        let wr = RECT { left: 0, top: 0, right: 1920, bottom: 1040 };
        // Put at 1180,500 while 720 wide; then the preview widens it, and closes again.
        let home = (1180, 720, 500);
        assert_eq!(place_at(home, 720, 500, wr), (1180, 500));
        assert_eq!(place_at(home, 1080, 500, wr), (840, 500), "widened, kept on the screen");
        assert_eq!(place_at(home, 720, 900, wr), (1180, 140), "taller, kept on the screen");
        assert_eq!(place_at(home, 720, 500, wr), (1180, 500));
        // Another monitor, left of the first.
        let left = RECT { left: -1920, top: 0, right: 0, bottom: 1040 };
        assert_eq!(place_at((-1900, 720, 40), 1080, 500, left), (-1920, 40));
    }

    #[test]
    fn nothing_is_wider_or_taller_than_the_screen() {
        assert_eq!(columns(1920, Pane::Preview), (720, 360));
        assert_eq!(columns(1920, Pane::Map), (600, 480), "the map takes the preview's place, not more");
        assert_eq!(columns(1920, Pane::None), (720, 0));
        assert_eq!(columns(683, Pane::Map), (667, 0), "no room for both: the results alone");
        for avail in 400..2000 {
            for side in [Pane::None, Pane::Preview, Pane::Map] {
                let (l, s) = columns(avail, side);
                assert!(l + s + 2 * EDGE <= avail && l >= 380, "{avail} {side:?}: {l} {s}");
            }
        }
        assert_eq!(fit_rows(1040, HEAD, ROW), 8);
        assert_eq!(fit_rows(384, HEAD + CHIPS_H, ROW), 4);
        assert_eq!(fit_rows(200, HEAD, ROW), 2);
    }

    #[test]
    fn the_map_groups_what_is_too_small_to_see() {
        let sizes = [500, 0, 300, 5, 150, 4, 3];
        let total = sizes.iter().sum();
        assert_eq!(map_split(&sizes, total, 0.01), (vec![0, 2, 4], vec![3, 5, 6]), "largest first; empty ones left out");
        assert_eq!(map_split(&[500, 300, 1], 801, 0.01), (vec![0, 1, 2], vec![]), "one left over is itself");
        assert_eq!(map_split(&[1, 1, 1], 1_000_000, 0.01).0.len(), 1, "never only a group");
        assert_eq!(map_split(&[], 0, 0.01), (vec![], vec![]));
        assert_eq!(map_split(&[0, 0], 0, 0.01), (vec![], vec![]));
        let (own, rest) = map_split(&vec![10; 2000], 20_000, 0.0);
        assert_eq!((own.len(), rest.len()), (TILES_MAX, 2000 - TILES_MAX));
    }

    #[test]
    fn the_map_goes_through_the_folder_you_open_or_leave() {
        assert_eq!(map_step("/", "/C:"), MapStep::In("C:".into()));
        assert_eq!(map_step("/C:", "/C:/a/b"), MapStep::In("a".into()), "from two levels up");
        assert_eq!(map_step("/C:/a/b", "/C:"), MapStep::Out("a".into()));
        assert_eq!(map_step("/D:/x", "/"), MapStep::Out("D:".into()));
        assert_eq!(map_step("/C:/a", "/C:/a"), MapStep::Shift);
        assert_eq!(map_step("/C:/a", "/D:"), MapStep::Fade);
        let (full, door) = ([0.0, 0.0, 400.0, 300.0], [100.0, 50.0, 80.0, 60.0]);
        assert_eq!(zoomed(door, full, full), door, "nothing moved yet");
        assert_eq!(zoomed(door, between(full, door, 1.0), full), full, "at the end the folder fills the map");
    }

    #[test]
    fn a_cancelled_uninstall_says_nothing_and_a_late_one_is_caught() {
        let mut asked = 0;
        // It hands over to a copy of itself and leaves the list 20 minutes later.
        let mut waited = Duration::ZERO;
        let mut slept = 0;
        assert!(wait_gone(
            || {
                asked += 1;
                asked < 180
            },
            |d| {
                waited += d;
                slept += 1;
            }
        ));
        assert!(waited > Duration::from_secs(300), "{waited:?}");
        assert!(!wait_gone(|| true, |_| slept += 1), "still installed: cancelled");
        assert!(wait_gone(|| false, |_| panic!("gone at once: no waiting")));
    }

    #[test]
    fn tab_goes_round_the_settings_both_ways() {
        use settings_win::{Hit, next_focus};
        let order = [Hit::Hotkey, Hit::Removable, Hit::Drive(0), Hit::Save, Hit::Cancel];
        assert_eq!(next_focus(&order, None, false), Some(Hit::Hotkey));
        assert_eq!(next_focus(&order, None, true), Some(Hit::Cancel));
        assert_eq!(next_focus(&order, Some(Hit::Cancel), false), Some(Hit::Hotkey));
        assert_eq!(next_focus(&order, Some(Hit::Hotkey), true), Some(Hit::Cancel));
        assert_eq!(next_focus(&order, Some(Hit::SkipRemove(3)), false), Some(Hit::Hotkey), "one that is gone");
        assert_eq!(next_focus(&[], None, true), None);
    }

    #[test]
    fn colors_mix_channel_by_channel() {
        assert_eq!(mix(0x000000, 0xFFFFFF, 0.0), 0x000000);
        assert_eq!(mix(0x000000, 0xFFFFFF, 1.0), 0xFFFFFF);
        assert_eq!(mix(0x102030, 0x304050, 0.5), 0x203040);
        assert_eq!(mix(0xFF0000, 0x0000FF, 2.0), 0x0000FF, "never past the end");
    }

    #[test]
    fn a_low_space_notice_names_its_drives_and_fits() {
        let at = |letter, free: u64, total: u64| Space { letter, free: free << 30, total: total << 30 };
        let (title, text) = low_words(&[at('C', 8, 476)]);
        assert_eq!(title, "المساحة تقل في القرص C");
        assert_eq!(text, format!("بقي {} من {}. انقر لترى ما يشغل المساحة.", ltr("8.0 GB"), ltr("476 GB")));
        let (title, text) = low_words(&[at('C', 8, 476), at('D', 1, 931), at('E', 2, 931), at('F', 3, 931)]);
        assert!(title.encode_utf16().count() < 64 && text.encode_utf16().count() < 256, "Windows cuts what is longer");
        assert!(text.contains("القرص C") && text.contains("القرص F"));
    }

    #[test]
    fn a_drive_out_of_the_index_has_no_notice() {
        let mut cfg = qasd::config::Config::default();
        assert!(is_indexed('C', &cfg) && is_indexed('D', &cfg));
        cfg.skip = vec![r"D:\".into(), r"C:\VMs".into()];
        assert!(is_indexed('C', &cfg) && !is_indexed('D', &cfg));
        cfg.drives = vec!['D', 'E'];
        assert!(!is_indexed('C', &cfg) && is_indexed('E', &cfg));
    }

    #[test]
    fn nouns_follow_their_numbers() {
        let of = |n| items_ar(n);
        assert_eq!(
            [of(2), of(3), of(11), of(100), of(103), of(1986), of(2000)],
            ["عنصران", "3 عناصر", "11 عنصراً", "100 عنصر", "103 عناصر", "1986 عنصراً", "2000 عنصر"]
        );
    }

    #[test]
    fn long_paths_break_at_folders() {
        let fit = |s: &str| s.chars().count() <= 10;
        assert_eq!(dialog::pieces(r"C:\ab\cdef\gh.txt", fit), [r"C:\ab\", r"cdef\", "gh.txt"]);
        assert_eq!(dialog::pieces("abcdefghijklm", fit), ["abcdefghij", "klm"]);
        let long = dialog::shorten(dialog::pieces(&"x".repeat(200), fit));
        assert_eq!((long.len(), long[3].as_str()), (6, "…"));
    }

    #[test]
    fn only_duplicate_searches_are_slow() {
        assert!(slow("DUPE: in:x") && slow("photo dupes:all"));
        assert!(!slow("dupe") && !slow("size:>1gb report"));
    }

    #[test]
    fn a_drag_carries_a_list_of_files() {
        let b = file_list(&["C:\\أ".to_string(), "D:\\b".to_string()]);
        assert_eq!(b[..4], 20u32.to_le_bytes(), "the names start after the head");
        assert_eq!(b[16..20], 1u32.to_le_bytes(), "wide");
        let names: Vec<u16> = b[20..].chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        assert_eq!(String::from_utf16(&names).unwrap(), "C:\\أ\0D:\\b\0\0");
    }

    #[test]
    fn one_that_stays_is_said_with_its_reason() {
        assert_eq!(stayed_text("a.zip", "سبب"), "لم يُنقل «a.zip» إلى سلة المحذوفات\n\nبقي في مكانه: سبب");
    }

    #[test]
    fn several_are_asked_about_with_their_count_and_what_stays() {
        let names: Vec<String> = (1..=8).map(|n| format!("«{n}.txt»")).collect();
        let q = delete_question(&names, Some(2048), &[("«Temp»".into(), "كاش".into())]);
        assert!(q.starts_with("نقل 8 عناصر إلى سلة المحذوفات؟\n\n«1.txt»\n"), "{q}");
        assert!(q.contains("«6.txt»\n… و2 غيرها\n") && !q.contains("«7.txt»"), "{q}");
        assert!(q.ends_with("لن يُنقل:\n«Temp»: كاش"), "{q}");
        assert!(delete_question(&names[..2], None, &[]).starts_with("نقل عنصرين إلى سلة المحذوفات؟"));
        assert_eq!(
            told_apart(&[(r"C:\a\x.txt", "x.txt"), (r"D:\X.txt", "X.txt"), (r"C:\y", "y")]),
            [ltr(r"C:\a\x.txt"), ltr(r"D:\X.txt"), "«y»".into()]
        );
    }
}
