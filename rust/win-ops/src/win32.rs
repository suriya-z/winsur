//! Pure Rust Win32 window discovery, process-tree ancestor walk, focus & input injection.
//! Replaces `electron/window.cjs` (`runPsFile` + runtime `csc.exe` + 16x WMI queries).

use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug)]
pub struct WinInfo {
    pub hwnd: usize,
    pub pid: u32,
    pub title: String,
    pub class_name: String,
    pub proc_name: String,
    pub score: i32,
}

pub fn prefer_name(agent_type: &str) -> &'static str {
    match agent_type {
        "grok-build" => "grok",
        "claude-code" | "claude-desktop" => "claude",
        "codex" => "codex",
        "cursor" => "cursor",
        "hermes" => "hermes",
        _ => "grok",
    }
}

pub fn build_needle_list(cwd: &str, name: &str, agent_type: &str) -> Vec<String> {
    let blocked = [
        "users",
        "documents",
        "desktop",
        "downloads",
        "acer",
        "admin",
        "user",
        "onedrive",
    ];
    let is_blocked = |s: &str| blocked.iter().any(|b| b.eq_ignore_ascii_case(s));
    let mut out: Vec<String> = agent_type_hints(agent_type);
    if name.chars().count() >= 4 && !is_blocked(name) && !out.iter().any(|x| x == name) {
        out.push(name.to_string());
    }
    if let Some(last) = cwd.split(['/', '\\']).rfind(|s| !s.is_empty())
        && last.chars().count() >= 4
        && !is_blocked(last)
        && !out.iter().any(|x| x == last)
    {
        out.push(last.to_string());
    }
    out
}

fn agent_type_hints(agent_type: &str) -> Vec<String> {
    let mut hints: Vec<String> = agents_registry::port::get_agent_registry()
        .ok()
        .and_then(|v| v.as_array().cloned())
        .and_then(|arr| {
            arr.into_iter()
                .find(|item| item.get("typeId").and_then(|t| t.as_str()) == Some(agent_type))
        })
        .and_then(|item| item.get("windowHints").and_then(|h| h.as_array()).cloned())
        .unwrap_or_default()
        .into_iter()
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect();

    if let Ok(term) = agents_registry::port::get_terminal_hints()
        && let Some(arr) = term.as_array()
    {
        for v in arr {
            if let Some(s) = v.as_str()
                && !hints.iter().any(|x| x == s)
            {
                hints.push(s.to_string());
            }
        }
    }
    hints
}

pub fn score_windows(
    wins: &[WinInfo],
    needles: &[String],
    prefer_agent: &str,
    agent_tree: &HashSet<u32>,
    allow_any_console: bool,
) -> Vec<WinInfo> {
    let prefer = prefer_agent.to_lowercase();
    let mut scored = Vec::new();
    for w in wins {
        let tl = w.title.to_lowercase();
        let pn = w.proc_name.to_lowercase();
        let cls = w.class_name.to_lowercase();
        let is_host = [
            "windowsterminal",
            "cmd",
            "powershell",
            "pwsh",
            "wezterm",
            "alacritty",
        ]
        .iter()
        .any(|k| pn.contains(k))
            || ["cascadia", "consolewindowclass", "mintty"]
                .iter()
                .any(|k| cls.contains(k));
        let title_agent = [
            "grok",
            "claude",
            "codex",
            "cursor",
            "terminal",
            "powershell",
            "cmd.exe",
            "pwsh",
        ]
        .iter()
        .any(|k| tl.contains(k));
        if !is_host
            && !title_agent
            && !pn.contains("code")
            && !pn.contains("cursor")
            && !pn.contains("devenv")
        {
            continue;
        }

        let mut score: i32 = 0;
        for n in needles {
            if n.trim().is_empty() {
                continue;
            }
            if tl.contains(&n.to_lowercase()) {
                score += 10 + (n.chars().count().min(20) as i32);
            }
        }
        if tl.contains("grok") {
            score += 130;
        }
        if tl.contains("claude") {
            score += 90;
        }
        if tl.contains("codex") {
            score += 90;
        }
        if tl.contains("hermes") && prefer == "grok" {
            score -= 150;
        }
        if tl.contains("rainmeter") || tl.contains("player.ini") {
            score -= 250;
        }
        if !prefer.is_empty() && tl.contains(&prefer) {
            score += 200;
        }
        if !prefer.is_empty() && pn.contains(&prefer) {
            score += 80;
        }
        if agent_tree.contains(&w.pid) {
            score += 400;
        }
        // Only award terminal-host tiebreaker bonuses after an identity/needle/tree signal matched,
        // so unrelated idle Command Prompt/PowerShell windows never win `send_text_to_window`.
        if score > 0 {
            if pn.contains("windowsterminal") {
                score += 30;
            }
            if cls.contains("cascadia") {
                score += 20;
            }
            if matches!(pn.as_str(), "cmd" | "powershell" | "pwsh") {
                score += 12;
            }
            if matches!(pn.as_str(), "code" | "cursor") {
                score += 8;
            }
        }
        if score > 0 {
            let mut row = w.clone();
            row.score = score;
            scored.push(row);
        }
    }

    if scored.is_empty() && allow_any_console {
        for w in wins {
            let pn = w.proc_name.to_lowercase();
            let cls = w.class_name.to_lowercase();
            let console_hit = ["windowsterminal", "cmd", "powershell", "pwsh", "wezterm"]
                .iter()
                .any(|k| pn.contains(k))
                || cls.contains("cascadia")
                || cls.contains("consolewindowclass");
            if console_hit {
                let tl = w.title.to_lowercase();
                let mut score = if !prefer.is_empty() && tl.contains(&prefer) {
                    250
                } else {
                    5
                };
                if agent_tree.contains(&w.pid) {
                    score += 400;
                }
                let mut row = w.clone();
                row.score = score;
                scored.push(row);
            }
        }
    }
    scored.sort_by_key(|w| std::cmp::Reverse(w.score));
    scored
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::ffi::c_void;
    use std::mem::size_of;
    use windows_sys::Win32::Foundation::{
        CloseHandle, HANDLE, HWND, INVALID_HANDLE_VALUE, LPARAM, WPARAM,
    };
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        AttachThreadInput, GetCurrentThreadId, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    };
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, SendInput,
        VK_MENU, VK_RETURN,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, BringWindowToTop, EnumWindows, GetClassNameW,
        GetForegroundWindow, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId,
        IsIconic, IsWindow, IsWindowVisible, PostMessageW, SC_RESTORE, SW_RESTORE, SW_SHOW,
        SetForegroundWindow, ShowWindow, WM_SYSCOMMAND,
    };
    use windows_sys::core::BOOL;

    pub fn snapshot_process_tree(prefer_agent: &str) -> (u32, HashSet<u32>, HashMap<u32, String>) {
        let mut parents: HashMap<u32, u32> = HashMap::with_capacity(256);
        let mut names: HashMap<u32, String> = HashMap::with_capacity(256);
        let mut exact_pid: u32 = 0;
        let mut fuzzy_pid: u32 = 0;
        let prefer = prefer_agent.to_lowercase();

        // SAFETY: TH32CS_SNAPPROCESS snapshot handle is checked against INVALID_HANDLE_VALUE and closed before return.
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snap != INVALID_HANDLE_VALUE {
                let mut pe: PROCESSENTRY32W = std::mem::zeroed();
                pe.dwSize = size_of::<PROCESSENTRY32W>() as u32;
                if Process32FirstW(snap, &mut pe) != 0 {
                    loop {
                        let len = pe.szExeFile.iter().position(|&c| c == 0).unwrap_or(0);
                        let exe = String::from_utf16_lossy(&pe.szExeFile[..len]);
                        let stem = exe.strip_suffix(".exe").unwrap_or(&exe).to_string();
                        let stem_low = stem.to_lowercase();
                        if !prefer.is_empty() {
                            if exact_pid == 0 && stem_low == prefer {
                                exact_pid = pe.th32ProcessID;
                            } else if fuzzy_pid == 0 && stem_low.contains(&prefer) {
                                fuzzy_pid = pe.th32ProcessID;
                            }
                        }
                        parents.insert(pe.th32ProcessID, pe.th32ParentProcessID);
                        names.insert(pe.th32ProcessID, stem);
                        if Process32NextW(snap, &mut pe) == 0 {
                            break;
                        }
                    }
                }
                CloseHandle(snap);
            }
        }

        let agent_pid = if exact_pid != 0 { exact_pid } else { fuzzy_pid };
        let mut tree = HashSet::new();
        let mut cur = agent_pid;
        for _ in 0..16 {
            if cur == 0 {
                break;
            }
            tree.insert(cur);
            match parents.get(&cur) {
                Some(&ppid) if ppid != 0 && ppid != cur => cur = ppid,
                _ => break,
            }
        }
        (agent_pid, tree, names)
    }

    struct EnumCtx<'a> {
        proc_names: &'a HashMap<u32, String>,
        rows: Vec<WinInfo>,
    }

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        // SAFETY: `lparam` points to stack-owned `EnumCtx` alive for the synchronous duration of `EnumWindows`.
        let ctx = unsafe { &mut *(lparam as *mut EnumCtx<'_>) };
        // SAFETY: Win32 window queries on `hwnd` passed from `EnumWindows`.
        let len = unsafe { GetWindowTextLengthW(hwnd) };
        if len <= 0 {
            return 1;
        }
        let mut tbuf = vec![0u16; (len + 2) as usize];
        // SAFETY: `tbuf` is sized to `len + 2` UTF-16 code units.
        let got = unsafe { GetWindowTextW(hwnd, tbuf.as_mut_ptr(), tbuf.len() as i32) };
        if got <= 0 {
            return 1;
        }
        let title = String::from_utf16_lossy(&tbuf[..got as usize]);
        let tl = title.to_lowercase();
        if title == "Default IME"
            || title == "MSCTFIME UI"
            || title == "DDE Server Window"
            || tl.contains("winsur")
            || tl.contains("vibe island")
        {
            return 1;
        }

        let mut cbuf = [0u16; 256];
        // SAFETY: `cbuf` is stack-allocated 256-element UTF-16 buffer.
        let clen = unsafe { GetClassNameW(hwnd, cbuf.as_mut_ptr(), cbuf.len() as i32) };
        let class_name = if clen > 0 {
            String::from_utf16_lossy(&cbuf[..clen as usize])
        } else {
            String::new()
        };

        let mut pid: u32 = 0;
        // SAFETY: `pid` is stack-owned u32.
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        let proc_name = ctx.proc_names.get(&pid).cloned().unwrap_or_else(|| {
            // SAFETY: Query process image name only with limited info access, closing valid handle immediately.
            unsafe {
                let h: HANDLE = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
                if h.is_null() {
                    return String::new();
                }
                let mut pbuf = [0u16; 260];
                let mut sz = pbuf.len() as u32;
                let ok = QueryFullProcessImageNameW(h, 0, pbuf.as_mut_ptr(), &mut sz);
                CloseHandle(h);
                if ok != 0 {
                    let full = String::from_utf16_lossy(&pbuf[..sz as usize]);
                    full.rsplit('\\')
                        .next()
                        .unwrap_or("")
                        .trim_end_matches(".exe")
                        .to_string()
                } else {
                    String::new()
                }
            }
        });

        let pl = proc_name.to_lowercase();
        let cl = class_name.to_lowercase();
        let is_term_host = [
            "windowsterminal",
            "powershell",
            "pwsh",
            "wezterm",
            "alacritty",
            "openconsole",
        ]
        .iter()
        .any(|k| pl.contains(k))
            || pl == "cmd"
            || cl.contains("cascadia")
            || cl.contains("consolewindowclass");

        // SAFETY: `IsWindowVisible` is read-only on `hwnd`.
        if unsafe { IsWindowVisible(hwnd) } == 0 && !is_term_host {
            return 1;
        }
        let skip = [
            "rainmeter",
            "wallpaper",
            "chrome",
            "msedge",
            "firefox",
            "discord",
            "spotify",
            "slack",
            "telegram",
            "notepad",
            "applicationframehost",
            "systemsettings",
            "textinputhost",
            "searchhost",
            "shellexperiencehost",
            "startmenuexperiencehost",
        ]
        .iter()
        .any(|k| pl.contains(k))
            || pl == "explorer";
        if skip {
            return 1;
        }

        ctx.rows.push(WinInfo {
            hwnd: hwnd as usize,
            pid,
            title,
            class_name,
            proc_name,
            score: 0,
        });
        1
    }

    pub fn list_top_windows(proc_names: &HashMap<u32, String>) -> Vec<WinInfo> {
        let mut ctx = EnumCtx {
            proc_names,
            rows: Vec::with_capacity(64),
        };
        // SAFETY: `enum_proc` reads `ctx` only during synchronous `EnumWindows` traversal.
        unsafe {
            EnumWindows(Some(enum_proc), (&mut ctx as *mut EnumCtx<'_>) as LPARAM);
        }
        ctx.rows
    }

    fn key_input(vk: u16, scan: u16, flags: u32) -> INPUT {
        INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: scan,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    pub fn force_foreground(hwnd_val: usize) -> bool {
        let hwnd = hwnd_val as HWND;
        if hwnd.is_null() {
            return false;
        }
        // SAFETY: Win32 foreground/window activation sequence on validated `hwnd`.
        unsafe {
            if IsWindow(hwnd) == 0 {
                return false;
            }
            AllowSetForegroundWindow(u32::MAX);
            if IsIconic(hwnd) != 0 {
                PostMessageW(hwnd, WM_SYSCOMMAND, SC_RESTORE as WPARAM, 0);
                ShowWindow(hwnd, SW_RESTORE);
                std::thread::sleep(std::time::Duration::from_millis(60));
            } else {
                ShowWindow(hwnd, SW_SHOW);
            }
            let alt = [
                key_input(VK_MENU, 0, 0),
                key_input(VK_MENU, 0, KEYEVENTF_KEYUP),
            ];
            SendInput(alt.len() as u32, alt.as_ptr(), size_of::<INPUT>() as i32);

            let fg = GetForegroundWindow();
            let fg_tid = GetWindowThreadProcessId(fg, std::ptr::null_mut());
            let cur_tid = GetCurrentThreadId();
            let tgt_tid = GetWindowThreadProcessId(hwnd, std::ptr::null_mut());
            let a1 = fg_tid != 0 && fg_tid != cur_tid && AttachThreadInput(cur_tid, fg_tid, 1) != 0;
            let a2 = tgt_tid != 0
                && tgt_tid != cur_tid
                && tgt_tid != fg_tid
                && AttachThreadInput(cur_tid, tgt_tid, 1) != 0;
            BringWindowToTop(hwnd);
            let ok = SetForegroundWindow(hwnd) != 0;
            if a2 {
                AttachThreadInput(cur_tid, tgt_tid, 0);
            }
            if a1 {
                AttachThreadInput(cur_tid, fg_tid, 0);
            }
            GetForegroundWindow() == hwnd || ok
        }
    }

    pub fn send_unicode_text_and_enter(text: &str) {
        let mut inputs = Vec::with_capacity(text.len() * 2 + 2);
        for unit in text.encode_utf16() {
            inputs.push(key_input(0, unit, KEYEVENTF_UNICODE));
            inputs.push(key_input(0, unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
        }
        inputs.push(key_input(VK_RETURN, 0, 0));
        inputs.push(key_input(VK_RETURN, 0, KEYEVENTF_KEYUP));
        // SAFETY: `inputs` is a valid slice of Win32 `INPUT` structs.
        unsafe {
            SendInput(
                inputs.len() as u32,
                inputs.as_ptr(),
                size_of::<INPUT>() as i32,
            );
        }
    }

    pub fn is_fg(hwnd_val: usize) -> bool {
        // SAFETY: `GetForegroundWindow` returns an opaque window handle or null.
        unsafe { GetForegroundWindow() == (hwnd_val as HWND) }
    }

    pub fn is_valid_hwnd(hwnd: usize) -> bool {
        // SAFETY: Read-only Win32 window check.
        hwnd != 0 && unsafe { IsWindow(hwnd as *mut c_void) != 0 }
    }
}

/// Validates whether a cached HWND still points to a live Win32 window.
pub fn is_valid_hwnd(hwnd: usize) -> bool {
    #[cfg(windows)]
    {
        platform::is_valid_hwnd(hwnd)
    }
    #[cfg(not(windows))]
    {
        let _ = hwnd;
        false
    }
}

pub fn pick_terminal_window(
    cwd: &str,
    name: &str,
    agent_type: &str,
    allow_any_console: bool,
) -> (Option<WinInfo>, usize, u32) {
    #[cfg(windows)]
    {
        let prefer = prefer_name(agent_type);
        let (agent_pid, tree, names) = platform::snapshot_process_tree(prefer);
        let wins = platform::list_top_windows(&names);
        let win_count = wins.len();
        let needles = build_needle_list(cwd, name, agent_type);
        let scored = score_windows(&wins, &needles, prefer, &tree, allow_any_console);
        (scored.into_iter().next(), win_count, agent_pid)
    }
    #[cfg(not(windows))]
    {
        let _ = (cwd, name, agent_type, allow_any_console);
        (None, 0, 0)
    }
}

pub fn focus_terminal(cwd: &str, name: &str, agent_type: &str) -> Result<String, String> {
    let (best, win_count, _agent_pid) = pick_terminal_window(cwd, name, agent_type, true);
    let Some(win) = best else {
        return Err(format!("FAIL|NO_WINDOW|wins={win_count}"));
    };
    #[cfg(windows)]
    {
        let ok = platform::force_foreground(win.hwnd);
        let fg = platform::is_fg(win.hwnd);
        if ok || fg {
            Ok(format!(
                "OK|{ok}|{fg}|{}|score={}|{}",
                win.proc_name, win.score, win.title
            ))
        } else {
            Err(format!("FAIL|NO_FOCUS|title={}", win.title))
        }
    }
    #[cfg(not(windows))]
    Err("not supported outside Windows".into())
}

/// The window to bring forward for a session that runs inside a desktop app (Cursor, Windsurf,
/// Claude App...). Only windows of that app's processes qualify; the one whose title names the
/// project wins. Never falls back to a terminal or another app.
pub fn pick_app_window(wins: &[WinInfo], proc_names: &[&str], needle: &str) -> Option<WinInfo> {
    let needle = needle.trim().to_lowercase();
    let mut own: Vec<&WinInfo> = wins
        .iter()
        .filter(|w| {
            proc_names
                .iter()
                .any(|p| w.proc_name.eq_ignore_ascii_case(p))
        })
        .collect();
    if needle.chars().count() >= 3
        && let Some(pos) = own
            .iter()
            .position(|w| w.title.to_lowercase().contains(&needle))
    {
        return Some(own.swap_remove(pos).clone());
    }
    own.first().map(|w| (*w).clone())
}

/// Brings a window the notch already knows forward (the one a session runs in).
pub fn focus_window(hwnd: usize) -> Result<String, String> {
    #[cfg(windows)]
    {
        if !platform::is_valid_hwnd(hwnd) {
            return Err("FAIL|NO_WINDOW".into());
        }
        if platform::force_foreground(hwnd) || platform::is_fg(hwnd) {
            Ok("OK|window".into())
        } else {
            Err("FAIL|NO_FOCUS".into())
        }
    }
    #[cfg(not(windows))]
    {
        let _ = hwnd;
        Err("not supported outside Windows".into())
    }
}

/// Brings a desktop app's window forward (see `pick_app_window`).
pub fn focus_app_window(proc_names: &[&str], needle: &str) -> Result<String, String> {
    #[cfg(windows)]
    {
        let (_, _, names) = platform::snapshot_process_tree("");
        let wins = platform::list_top_windows(&names);
        let Some(win) = pick_app_window(&wins, proc_names, needle) else {
            return Err(format!("FAIL|NO_APP_WINDOW|{}", proc_names.join(",")));
        };
        if platform::force_foreground(win.hwnd) || platform::is_fg(win.hwnd) {
            Ok(format!("OK|{}|{}", win.proc_name, win.title))
        } else {
            Err(format!("FAIL|NO_FOCUS|title={}", win.title))
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (proc_names, needle);
        Err("not supported outside Windows".into())
    }
}

pub fn send_text_to_window(
    cwd: &str,
    name: &str,
    agent_type: &str,
    text: &str,
) -> Result<String, String> {
    if text.trim().is_empty() {
        return Err("empty message".into());
    }
    let (best, win_count, _agent_pid) = pick_terminal_window(cwd, name, agent_type, false);
    let Some(win) = best else {
        return Err(format!("FAIL|NO_WINDOW|wins={win_count}"));
    };
    #[cfg(windows)]
    {
        let ok = platform::force_foreground(win.hwnd);
        if !platform::is_fg(win.hwnd) && !ok {
            return Err(format!("FAIL|NO_FOCUS|title={}", win.title));
        }
        platform::send_unicode_text_and_enter(text);
        Ok(format!(
            "OK|force={ok}|proc={}|title={}",
            win.proc_name, win.title
        ))
    }
    #[cfg(not(windows))]
    Err("not supported outside Windows".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn send_never_falls_back_to_unrelated_console() {
        let wins = vec![WinInfo {
            hwnd: 1,
            pid: 100,
            title: "Administrator: Command Prompt".into(),
            class_name: "ConsoleWindowClass".into(),
            proc_name: "cmd".into(),
            score: 0,
        }];
        let needles = vec!["my-special-repo".into()];
        let picked_send = score_windows(&wins, &needles, "claude", &HashSet::new(), false);
        assert!(picked_send.is_empty());
        let picked_jump = score_windows(&wins, &needles, "claude", &HashSet::new(), true);
        assert_eq!(picked_jump.len(), 1);
    }

    fn win(hwnd: usize, proc_name: &str, title: &str) -> WinInfo {
        WinInfo {
            hwnd,
            pid: hwnd as u32,
            title: title.into(),
            class_name: "Chrome_WidgetWin_1".into(),
            proc_name: proc_name.into(),
            score: 0,
        }
    }

    #[test]
    fn app_jump_prefers_the_window_of_that_project() {
        let wins = vec![
            win(1, "WindowsTerminal", "api - claude"),
            win(2, "Cursor", "landing-page - Cursor"),
            win(3, "Cursor", "api - Cursor"),
        ];
        let picked = pick_app_window(&wins, &["cursor"], "api").expect("a Cursor window");
        assert_eq!(picked.hwnd, 3);
    }

    #[test]
    fn app_jump_falls_back_to_any_window_of_that_app_but_never_another_app() {
        let wins = vec![
            win(1, "WindowsTerminal", "api - claude"),
            win(2, "Cursor", "landing-page - Cursor"),
        ];
        assert_eq!(
            pick_app_window(&wins, &["cursor"], "api").map(|w| w.hwnd),
            Some(2)
        );
        assert!(pick_app_window(&wins, &["windsurf"], "api").is_none());
    }

    #[test]
    fn needle_list_blocks_generic_folder_names() {
        let needles = build_needle_list("C:\\Users\\acer\\Desktop", "acer", "claude-code");
        assert!(
            !needles
                .iter()
                .any(|n| n.eq_ignore_ascii_case("desktop") || n.eq_ignore_ascii_case("acer"))
        );
    }
}
