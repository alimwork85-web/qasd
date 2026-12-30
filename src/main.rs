mod frecency;
mod git;
mod mcp;
mod server;

use qasd::{index, live, query, sys};

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::time::Instant;

/// See `qasd::alloc`.
#[global_allocator]
static GLOBAL: qasd::alloc::Alloc = qasd::alloc::Alloc;

const USAGE: &str = "qasd - whole-disk file search for Windows

usage:
  qasd <query...> [--json]   search (starts the daemon if needed)
  qasd stdio                 JSON lines on stdin/stdout
  qasd mcp                   MCP server on stdin/stdout, for coding agents
  qasd serve                 run the daemon in the foreground
  qasd apps <words> [--json] find installed apps (Start menu) by name; open one with
                             explorer \"shell:AppsFolder\\<id>\"
  qasd status
  qasd stop                  stop the daemon (keeps the index)
  qasd install [--login]     copy qasd and the search window to %LOCALAPPDATA%\\Qasd\\bin,
                             add it to PATH, start the window (Alt+Q) with Windows;
                             --login also starts the daemon at sign-in
                             as administrator (asks once, UAC), to index every folder from the MFT,
                             from a copy of its own in Program Files\\Qasd
  qasd uninstall             remove the sign-in task and the window's start with Windows (keeps the index)
  qasd bench <query...>      time a query in-process against the saved index

examples:
  qasd qasd main                       find files by name (typos forgiven)
  qasd \"dupe: in:~\\Pictures\"         files with an identical copy
  qasd \"report in:~\\Documents\"        inside a folder
  qasd \"type:image size:>5mb mtime:<7d\"";

/// The Task Scheduler task that starts the daemon at sign-in.
const TASK: &str = "Qasd Daemon";

fn home() -> String {
    sys::home()
}

fn data_dir() -> PathBuf {
    let d = qasd::default_dir(&home());
    std::fs::create_dir_all(&d).ok();
    d
}

fn main() {
    // Arabic and other non-ASCII paths print right in the console.
    unsafe { windows_sys::Win32::System::Console::SetConsoleOutputCP(65001) };
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None | Some("-h" | "--help" | "help") => eprintln!("{USAGE}"),
        Some("serve") => server::serve(data_dir(), home()),
        Some("stdio") => stdio(),
        Some("mcp") => mcp::run(data_dir()),
        Some("status") => print_one(&serde_json::json!({"op": "status"}), true),
        Some("stop") => match server::stop(&data_dir()) {
            Ok(()) => println!("stopped"),
            Err(e) => die(&e),
        },
        Some("bench") => bench(&args[1..].join(" ")),
        Some("apps") => apps(&args[1..]),
        Some("install") => install(args.iter().any(|a| a == "--login")),
        Some("uninstall") => uninstall(args.iter().any(|a| a == "--purge")),
        Some(_) => {
            let json = args.iter().any(|a| a == "--json");
            let q: Vec<&str> = args.iter().map(String::as_str).filter(|a| *a != "--json").collect();
            // The folder `git:` filters and globs are about, unless `in:` says.
            let cwd = std::env::current_dir().map(|d| String::from_utf8_lossy(&sys::bytes(d)).into_owned()).unwrap_or_default();
            print_one(&serde_json::json!({"q": q.join(" "), "cwd": cwd}), json);
        }
    }
}

/// `qasd apps <words>`: the Start menu's apps the words find (all, for none).
fn apps(args: &[String]) {
    let json = args.iter().any(|a| a == "--json");
    let q = args.iter().filter(|a| *a != "--json").cloned().collect::<Vec<_>>().join(" ");
    let all = qasd::apps::list();
    let found: Vec<&qasd::apps::App> = if q.trim().is_empty() { all.iter().collect() } else { qasd::apps::find(&all, &q, 20) };
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    for a in found {
        let _ = if json {
            writeln!(out, "{}", serde_json::json!({"name": a.name, "id": a.id, "open": a.target()}))
        } else {
            writeln!(out, "{}	{}", a.name, a.target())
        };
    }
    let _ = out.flush();
}

fn print_one(req: &serde_json::Value, raw: bool) {
    let mut s = server::connect(&data_dir()).unwrap_or_else(|e| die(&format!("cannot reach daemon: {e}")));
    s.write_all(format!("{req}\n").as_bytes()).unwrap();
    // One request only: the daemon needn't keep the cores warm for a next one.
    let _ = s.shutdown(std::net::Shutdown::Write);
    let mut line = String::new();
    BufReader::new(&mut s).read_line(&mut line).unwrap();
    if raw {
        print!("{line}");
        return;
    }
    let v: serde_json::Value = serde_json::from_str(&line).unwrap_or_default();
    if v["ok"] != true {
        die(v["error"].as_str().unwrap_or("error"));
    }
    let show = |p: &serde_json::Value| sys::display(p.as_str().unwrap_or("").as_bytes());
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    for h in v["hits"].as_array().into_iter().flatten() {
        let _ = writeln!(out, "{}", show(&h["path"]));
    }
    for f in v["files"].as_array().into_iter().flatten() {
        for m in f["matches"].as_array().into_iter().flatten() {
            let _ = writeln!(out, "{}:{}: {}", show(&f["path"]), m["line"], m["text"].as_str().unwrap_or("").trim());
        }
    }
    let _ = out.flush();
}

fn stdio() {
    let s = server::connect(&data_dir()).unwrap_or_else(|e| die(&format!("cannot reach daemon: {e}")));
    let mut up = s.try_clone().unwrap();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if writeln!(up, "{line}").is_err() {
                break;
            }
        }
        let _ = up.shutdown(std::net::Shutdown::Write);
    });
    let mut out = std::io::stdout().lock();
    for line in BufReader::new(s).lines() {
        let Ok(line) = line else { break };
        if writeln!(out, "{line}").and_then(|_| out.flush()).is_err() {
            break;
        }
    }
}

fn bench(qs: &str) {
    let dir = data_dir();
    let idx = index::Index::load(&dir.join("index.bin")).unwrap_or_else(|| die("no index yet; run qasd serve"));
    let live = live::Live::new(idx);
    let home = home();
    let q = query::Query::parse(qs, &home).unwrap_or_else(|e| die(&e));
    // Like the daemon: high-priority threads, paths included.
    let pool = rayon::ThreadPoolBuilder::new()
        .start_handler(|_| {
            sys::priority_interactive();
            qasd::alloc::keep_on_this_thread();
        })
        .build()
        .unwrap();
    let run = || -> Vec<String> {
        let mut p = Vec::new();
        let hits = pool.install(|| query::Searcher { live: &live }.search(&q));
        hits.iter()
            .map(|h| {
                live.base.path(h.idx as usize, &mut p);
                format!("{:5} {}", h.score, sys::display(&p))
            })
            .collect()
    };
    // Between runs, another name search: a repeat would be answered from
    // the names cache, which only a repeat of the last query hits.
    let other = query::Query::parse("zzzzzz", &home).unwrap();
    let mut times = Vec::new();
    let mut out = Vec::new();
    for _ in 0..20 {
        pool.install(|| query::Searcher { live: &live }.search(&other));
        let t = Instant::now();
        out = run();
        times.push(t.elapsed());
    }
    for l in out.iter().take(10) {
        println!("{l}");
    }
    let first = times[0];
    times.sort();
    eprintln!("first {first:.2?}  median {:.2?}  min {:.2?}", times[times.len() / 2], times[0]);
}

fn bin_dir() -> PathBuf {
    data_dir().join("bin")
}

/// Where the sign-in task's own copy of the program is: `Program Files\Qasd`,
/// which only administrators can write to. The task runs as administrator, so
/// it must never run a file from `bin_dir`, which any program can replace.
/// Asked of Windows, not of %ProgramFiles%: any program can set a variable.
fn protected_dir() -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::{FOLDERID_ProgramFiles, SHGetKnownFolderPath};
    let mut p: windows_sys::core::PWSTR = std::ptr::null_mut();
    unsafe {
        let ok = SHGetKnownFolderPath(&FOLDERID_ProgramFiles, 0, std::ptr::null_mut(), &mut p) == 0;
        let dir = (ok && !p.is_null()).then(|| {
            let len = (0..).take_while(|&i| *p.add(i) != 0).count();
            PathBuf::from(std::ffi::OsString::from_wide(std::slice::from_raw_parts(p, len))).join("Qasd")
        });
        CoTaskMemFree(p.cast());
        dir
    }
}

/// What the sign-in task runs, from its own copy in `dir`. Through
/// qasdw.exe, which opens no console window; it starts the daemon beside it
/// hidden and exits (so the task's 72-hour limit never ends it).
fn task_command(dir: &std::path::Path, has_window: bool) -> String {
    if has_window { format!("\"{}\" --daemon", dir.join("qasdw.exe").display()) } else { format!("\"{}\" serve", dir.join("qasd.exe").display()) }
}

/// Remove the sign-in task's copy (needs an administrator): only the files
/// `install` put there, then the folder if nothing else is in it. Gone?
fn remove_protected(dir: &std::path::Path) -> bool {
    // The daemon was ended just now: its file can stay in use for a moment.
    for _ in 0..20 {
        for f in ["qasd.exe", "qasdw.exe", "qasd.new", "qasdw.new"] {
            let _ = std::fs::remove_file(dir.join(f));
        }
        let _ = std::fs::remove_dir(dir);
        if !dir.join("qasd.exe").exists() && !dir.join("qasdw.exe").exists() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    false
}

/// Run a program quietly; did it succeed?
fn run_quiet(prog: &str, args: &[&str]) -> bool {
    use std::os::windows::process::CommandExt;
    std::process::Command::new(prog)
        .args(args)
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn task_exists() -> bool {
    run_quiet("schtasks", &["/Query", "/TN", TASK])
}

/// What `schtasks` has no flags for: by default Windows doesn't start a task
/// on battery, and runs it (and the daemon it starts) below normal priority.
fn task_settings(task: &str) -> String {
    format!(
        "$ErrorActionPreference='Stop'; $t = Get-ScheduledTask -TaskPath '\\' -TaskName '{task}'; $s = $t.Settings; \
         $s.DisallowStartIfOnBatteries = $false; $s.StopIfGoingOnBatteries = $false; $s.Priority = 5; \
         Set-ScheduledTask -InputObject $t"
    )
}

/// Add `dir` to the user's PATH (HKCU\Environment), through PowerShell so
/// the change is broadcast to new terminals.
fn add_to_path(dir: &str) -> bool {
    let script = format!(
        "$d='{dir}'; $p=[Environment]::GetEnvironmentVariable('Path','User'); \
         if (-not $p) {{ $p='' }}; \
         if (($p -split ';') -notcontains $d) {{ [Environment]::SetEnvironmentVariable('Path', ($p.TrimEnd(';') + ';' + $d).TrimStart(';'), 'User') }}"
    );
    run_quiet("powershell", &["-NoProfile", "-NonInteractive", "-Command", &script])
}

const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
/// The Installed apps entry (Settings > Apps, Programs and Features).
const APP_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Qasd";
const PUBLISHER: &str = "Ali Alhumedi";
/// The shortcuts' name (desktop and Start menu).
const SHORTCUT: &str = "Qasd";

/// Take `dir` off the user's PATH.
fn remove_from_path(dir: &str) -> bool {
    let script = format!(
        "$d='{dir}'; $p=[Environment]::GetEnvironmentVariable('Path','User'); \
         if ($p) {{ [Environment]::SetEnvironmentVariable('Path', (($p -split ';') | Where-Object {{ $_ -and $_ -ne $d }}) -join ';', 'User') }}"
    );
    run_quiet("powershell", &["-NoProfile", "-NonInteractive", "-Command", &script])
}

/// List Qasd in Installed apps, published by Ali Alhumedi, with a full
/// uninstall (`qasd uninstall --purge`).
fn register_app(bin: &std::path::Path, win: &std::path::Path) {
    let size_kb = [bin, win].iter().filter_map(|p| std::fs::metadata(p).ok()).map(|m| m.len()).sum::<u64>() / 1024;
    let uninstall = format!("\"{}\" uninstall --purge", bin.display());
    let icon = format!("{},0", if win.exists() { win } else { bin }.display());
    let today = {
        let s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()) as i64;
        // Days since 1970 to a civil date (Western digits, yyyymmdd).
        let z = s / 86400 + 719_468;
        let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
        format!("{:04}{m:02}{d:02}", yoe + era * 400 + (m <= 2) as i64)
    };
    let location = bin_dir().display().to_string();
    let size = size_kb.to_string();
    let values: [(&str, &str, &str); 11] = [
        ("DisplayName", "REG_SZ", "Qasd (قصد)"),
        ("DisplayVersion", "REG_SZ", env!("CARGO_PKG_VERSION")),
        ("Publisher", "REG_SZ", PUBLISHER),
        ("DisplayIcon", "REG_SZ", &icon),
        ("InstallLocation", "REG_SZ", &location),
        ("InstallDate", "REG_SZ", &today),
        ("UninstallString", "REG_SZ", &uninstall),
        ("URLInfoAbout", "REG_SZ", "https://github.com/alimwork85-web/qasd"),
        ("EstimatedSize", "REG_DWORD", &size),
        ("NoModify", "REG_DWORD", "1"),
        ("NoRepair", "REG_DWORD", "1"),
    ];
    for (name, kind, data) in values {
        run_quiet("reg", &["add", APP_KEY, "/v", name, "/t", kind, "/d", data, "/f"]);
    }
}

/// Run this same command again as administrator (a UAC prompt), and wait.
fn rerun_elevated(args: &str) -> bool {
    use windows_sys::Win32::UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
    let w = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (exe, verb, params) = (w(&std::env::current_exe().unwrap().display().to_string()), w("runas"), w(args));
    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOCLOSEPROCESS;
    info.lpVerb = verb.as_ptr();
    info.lpFile = exe.as_ptr();
    info.lpParameters = params.as_ptr();
    info.nShow = 0;
    if unsafe { ShellExecuteExW(&mut info) } == 0 {
        return false;
    }
    unsafe {
        windows_sys::Win32::System::Threading::WaitForSingleObject(info.hProcess, u32::MAX);
        windows_sys::Win32::Foundation::CloseHandle(info.hProcess);
    }
    true
}

/// Copy `from` over `to` (through a temp name, so a reinstall from the
/// installed copy works too).
fn put(from: &std::path::Path, to: &std::path::Path) {
    if from.canonicalize().ok() == to.canonicalize().ok() {
        return;
    }
    let tmp = to.with_extension("new");
    std::fs::copy(from, &tmp).and_then(|_| std::fs::rename(&tmp, to)).unwrap_or_else(|e| die(&format!("copy {}: {e}", to.display())));
}

/// Start the search window as the signed-in user. From an elevated
/// terminal it goes through Explorer, so files it opens don't run as
/// administrator.
fn start_window(win: &std::path::Path) {
    let w = win.display().to_string();
    if sys::elevated() {
        run_quiet("explorer.exe", &[&w]);
    } else {
        use std::os::windows::process::CommandExt;
        let _ = std::process::Command::new(win).creation_flags(0x0000_0008).spawn(); // DETACHED_PROCESS
    }
}

fn install(login: bool) {
    // A plain reinstall keeps an existing sign-in task.
    let login = login || task_exists();
    // The sign-in task needs an administrator: ask once (UAC) and let the
    // elevated copy install everything. Declined: install without it below.
    if login && !sys::elevated() {
        println!("asking for administrator rights once, to index every folder from the MFT at sign-in...");
        if rerun_elevated("install --login") && task_exists() {
            println!("done: the daemon starts at sign-in as administrator; search window: Alt+Q");
            return;
        }
    }
    let bin = bin_dir().join("qasd.exe");
    let win = bin_dir().join("qasdw.exe");
    // Stop the old daemon and window so the new binaries can replace them.
    run_quiet("schtasks", &["/End", "/TN", TASK]);
    run_quiet("taskkill", &["/F", "/IM", "qasdw.exe"]);
    server::stop(&data_dir()).unwrap_or_else(|e| die(&e));
    std::fs::create_dir_all(bin_dir()).unwrap();
    let exe = std::env::current_exe().unwrap();
    put(&exe, &bin);
    let win_src = exe.with_file_name("qasdw.exe");
    let has_window = win_src.exists() || win.exists();
    if win_src.exists() {
        put(&win_src, &win);
    }
    let on_path = add_to_path(&bin_dir().display().to_string());
    let agents = format!("for coding agents: claude mcp add -s user qasd -- \"{}\" mcp", bin.display());
    let path_note = if on_path { "added to PATH (open a new terminal)" } else { "could not add it to PATH; add it by hand" };
    println!("installed {} ({path_note})", bin.display());
    // A sign-in task needs an administrator; without one, the search window
    // (or the first search) starts the daemon.
    if login && sys::elevated() {
        // At sign-in, with the highest rights: every folder is indexed (from
        // the MFT), and no UAC prompt shows each time.
        // The old task goes first: up to 0.13.1 it ran the copy in `bin_dir`,
        // and it must not stay if a step below fails.
        run_quiet("schtasks", &["/Delete", "/F", "/TN", TASK]);
        let safe = protected_dir().unwrap_or_else(|| die("cannot find the Program Files folder"));
        std::fs::create_dir_all(&safe).unwrap_or_else(|e| die(&format!("create {}: {e}", safe.display())));
        put(&exe, &safe.join("qasd.exe"));
        let safe_win = safe.join("qasdw.exe");
        if win_src.exists() {
            put(&win_src, &safe_win);
        }
        let tr = task_command(&safe, safe_win.exists());
        let args = ["/Create", "/F", "/TN", TASK, "/SC", "ONLOGON", "/RL", "HIGHEST", "/TR", &tr];
        if !run_quiet("schtasks", &args) {
            die("schtasks /Create failed");
        }
        if !run_quiet("powershell", &["-NoProfile", "-NonInteractive", "-Command", &task_settings(TASK)]) {
            println!("could not change the sign-in task's power settings: on battery, the daemon will start without administrator rights");
        }
        run_quiet("schtasks", &["/Run", "/TN", TASK]);
        println!("the daemon starts at sign-in as administrator");
    } else {
        let note = if login { " (a sign-in task needs an administrator terminal; the search window starts the daemon instead)" } else { "" };
        println!("the daemon starts on first use{note}");
    }
    if has_window {
        // The search window starts with Windows; Alt+Q opens it. Started
        // last, so it finds the elevated daemon instead of starting its own.
        let val = format!("\"{}\"", win.display());
        run_quiet("reg", &["add", RUN_KEY, "/v", "Qasd", "/t", "REG_SZ", "/d", &val, "/f"]);
        std::thread::sleep(std::time::Duration::from_millis(500));
        start_window(&win);
        println!("search window: press Alt+Q (starts with Windows; tray icon to quit)");
    }
    register_app(&bin, &win);
    if has_window {
        shortcuts(Some(&win));
        println!("shortcuts: on the desktop and in the Start menu");
    }
    println!("listed in Installed apps (publisher: {PUBLISHER})\n{agents}");
}

/// The search window's shortcuts, on the desktop and in the Start menu
/// (`None`: remove them).
fn shortcuts(win: Option<&std::path::Path>) {
    // Through PowerShell's WScript.Shell: no COM code here for two links.
    let script = match win {
        Some(w) => format!(
            "$s = New-Object -ComObject WScript.Shell; foreach ($d in [Environment]::GetFolderPath('Desktop'), [Environment]::GetFolderPath('Programs')) {{ $l = $s.CreateShortcut((Join-Path $d '{SHORTCUT}.lnk')); $l.TargetPath = '{w}'; $l.Arguments = '--show'; $l.IconLocation = '{w},0'; $l.Description = 'Qasd - {PUBLISHER}'; $l.Save() }}",
            w = w.display()
        ),
        None => format!(
            "foreach ($d in [Environment]::GetFolderPath('Desktop'), [Environment]::GetFolderPath('Programs')) {{ Remove-Item -LiteralPath (Join-Path $d '{SHORTCUT}.lnk') -ErrorAction SilentlyContinue }}"
        ),
    };
    run_quiet("powershell", &["-NoProfile", "-NonInteractive", "-Command", &script]);
}

/// Undo `install`. `purge` (from Installed apps): everything, the program
/// and its index too.
fn uninstall(purge: bool) {
    // The sign-in task and the daemon it started belong to the administrator
    // side: ask for it (UAC) to remove them.
    let safe = protected_dir().filter(|d| d.exists());
    if (task_exists() || safe.is_some()) && !sys::elevated() && rerun_elevated(if purge { "uninstall --purge" } else { "uninstall" }) {
        return;
    }
    run_quiet("schtasks", &["/End", "/TN", TASK]);
    let removed = run_quiet("schtasks", &["/Delete", "/F", "/TN", TASK]);
    run_quiet("reg", &["delete", RUN_KEY, "/v", "Qasd", "/f"]);
    run_quiet("taskkill", &["/F", "/IM", "qasdw.exe"]);
    let _ = server::stop(&data_dir());
    if let Some(d) = safe
        && !remove_protected(&d)
    {
        println!("could not remove {}: run this again as administrator", d.display());
    }
    if !purge {
        let what = if removed { format!("the sign-in task \"{TASK}\" and ") } else { String::new() };
        println!("removed {what}the search window's start with Windows; index kept in {}", data_dir().display());
        return;
    }
    run_quiet("reg", &["delete", APP_KEY, "/f"]);
    shortcuts(None);
    remove_from_path(&bin_dir().display().to_string());
    // This program is one of the files to delete: a detached cmd does it
    // once we have exited.
    use std::os::windows::process::CommandExt;
    let dir = data_dir().display().to_string();
    let _ = std::process::Command::new("cmd")
        .raw_arg(format!("/c ping -n 3 127.0.0.1 >nul & rmdir /s /q \"{dir}\""))
        .creation_flags(0x0800_0000 | 0x0000_0008) // CREATE_NO_WINDOW | DETACHED_PROCESS
        .spawn();
    println!("Qasd removed: the program, its index and settings ({dir})");
}

fn die(msg: &str) -> ! {
    eprintln!("qasd: {msg}");
    std::process::exit(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The sign-in task runs as administrator: what it runs is in Program
    /// Files whatever the variables say, never in the user's own folders.
    #[test]
    fn task_runs_the_protected_copy() {
        let dir = protected_dir().unwrap();
        assert!(dir.is_absolute() && dir.ends_with("Qasd"));
        assert!(!dir.starts_with(sys::os(home().as_bytes())) && !dir.starts_with(data_dir()));
        assert_eq!(task_command(&dir, true), format!("\"{}\\qasdw.exe\" --daemon", dir.display()));
        assert_eq!(task_command(&dir, false), format!("\"{}\\qasd.exe\" serve", dir.display()));
        // Tests run one process, so a child says what a changed variable does.
        if std::env::var_os("QASD_TEST_CHILD").is_none() {
            let out = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["task_runs_the_protected_copy", "--nocapture"])
                .env("QASD_TEST_CHILD", "1")
                .env("ProgramFiles", std::env::temp_dir())
                .output()
                .unwrap();
            let said = String::from_utf8_lossy(&out.stdout).into_owned();
            assert!(out.status.success() && said.contains(&format!("dir={}", dir.display())), "{said}");
        } else {
            println!("dir={}", dir.display());
        }
    }

    /// Only its own files go; anything else in the folder stays.
    #[test]
    fn remove_protected_takes_only_its_files() {
        let d = std::env::temp_dir().join(format!("qasd-protected-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        for f in ["qasd.exe", "qasdw.exe", "other.txt"] {
            std::fs::write(d.join(f), "x").unwrap();
        }
        assert!(remove_protected(&d) && d.join("other.txt").exists());
        std::fs::remove_file(d.join("other.txt")).unwrap();
        assert!(remove_protected(&d) && !d.exists());
    }
}
