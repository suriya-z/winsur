//! Where an agent session runs, learned from the process that sent its hook: the agent's own
//! process (watched, so a closed terminal takes its rows with it), the window "Show" brings
//! forward, and the app around it (the Claude or Codex app, an editor) or a terminal.
//!
//! The sender is found from the hook's TCP connection (the OS table of loopback connections),
//! never from the request body, so a hook cannot claim to be somewhere it is not.

use agent::port::session::SessionOrigin;

/// One process on the way from the hook's sender up to the desktop.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcNode {
    pub pid: u32,
    /// Full path of its exe.
    pub exe: String,
    /// Its visible top-level window, if it has one.
    pub window: Option<usize>,
}

/// Shells and hook runners between an agent and its hook: stepped over, never the agent.
const HELPERS: &[&str] = &[
    "powershell.exe",
    "pwsh.exe",
    "cmd.exe",
    "conhost.exe",
    "openconsole.exe",
    "winsur.exe",
    "bash.exe",
    "sh.exe",
    "wsl.exe",
];

/// Agent executables. Only these are watched: a session goes when its agent exits.
const AGENTS: &[&str] = &[
    "claude.exe",
    "codex.exe",
    "node.exe",
    "bun.exe",
    "deno.exe",
    "gemini.exe",
    "qwen.exe",
    "grok.exe",
    "opencode.exe",
    "kimi.exe",
    "copilot.exe",
    "droid.exe",
    "amp.exe",
    "cursor-agent.exe",
    "hermes.exe",
];

/// Runtimes many agents run on: their icon names the runtime, not the agent.
const RUNTIMES: &[&str] = &[
    "node.exe",
    "bun.exe",
    "deno.exe",
    "python.exe",
    "pythonw.exe",
];

/// A walk up the tree stops here: the desktop and system processes own no session, and
/// Explorer's own windows are never the one to show.
const STOPS: &[&str] = &[
    "explorer.exe",
    "svchost.exe",
    "services.exe",
    "wininit.exe",
    "winlogon.exe",
    "sihost.exe",
    "runtimebroker.exe",
    "userinit.exe",
];

/// Terminal windows: an agent under one of these runs in a terminal, whatever is above it.
const TERMINALS: &[&str] = &[
    "windowsterminal.exe",
    "wt.exe",
    "wezterm-gui.exe",
    "alacritty.exe",
    "mintty.exe",
    "conemu.exe",
    "conemu64.exe",
    "tabby.exe",
    "hyper.exe",
    "warp.exe",
    "kitty.exe",
    "rio.exe",
    "ghostty.exe",
];

const CLAUDE_LINK: &str = "claude://code/continue?session=";
const CODEX_LINK: &str = "codex://threads/";

fn file_name(exe: &str) -> String {
    exe.rsplit(['\\', '/'])
        .next()
        .unwrap_or(exe)
        .to_ascii_lowercase()
}

/// The app a process belongs to, by its exe. The Claude app and its CLI share the name
/// `claude.exe`; only the app lives in its package or Squirrel folder.
fn app_of(node: &ProcNode) -> Option<&'static str> {
    let exe = node.exe.to_ascii_lowercase();
    if exe.contains(r"\windowsapps\openai.codex_") {
        return Some("codex-app");
    }
    let name = file_name(&exe);
    if name == "claude.exe"
        && (exe.contains(r"\windowsapps\claude_") || exe.contains(r"\anthropicclaude\"))
    {
        return Some("claude-app");
    }
    Some(match name.as_str() {
        "cursor.exe" => "cursor",
        "code.exe" | "code - insiders.exe" => "vscode",
        "windsurf.exe" => "windsurf",
        "antigravity.exe" => "antigravity",
        "trae.exe" => "trae",
        "kiro.exe" => "kiro",
        "qoder.exe" => "qoder",
        _ => return None,
    })
}

/// The Claude app's id for a session: `local_` and up to 64 letters, digits and dashes.
fn is_host_session_id(id: &str) -> bool {
    id.strip_prefix("local_").is_some_and(|rest| {
        (1..=64).contains(&rest.len())
            && rest.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}

fn is_uuid(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => b == b'-',
            _ => b.is_ascii_hexdigit(),
        })
}

/// Where a session whose hook came from `chain[0]` runs. `chain` goes from the sender up
/// through its ancestors. `host_session` is the Claude app's id for the session (the
/// `CLAUDE_CODE_HOST_SESSION_ID` its HTTP hooks send); `session_id` is the agent's own.
pub fn classify(chain: &[ProcNode], host_session: Option<&str>, session_id: &str) -> SessionOrigin {
    let mut origin = SessionOrigin::default();
    let upto = chain
        .iter()
        .position(|n| STOPS.contains(&file_name(&n.exe).as_str()))
        .unwrap_or(chain.len());
    let chain = &chain[..upto];
    let Some(start) = chain
        .iter()
        .position(|n| !HELPERS.contains(&file_name(&n.exe).as_str()))
    else {
        return origin;
    };
    let agent = &chain[start];
    let above = &chain[start..];

    // An agent is a known agent exe with no window of its own (the Claude app, which shares
    // the CLI's name, has one).
    if agent.window.is_none()
        && AGENTS.contains(&file_name(&agent.exe).as_str())
        && app_of(agent) != Some("claude-app")
    {
        origin.agent_pid = Some(agent.pid);
    }
    let window_node = above.iter().find(|n| n.window.is_some());
    origin.window = window_node.and_then(|n| n.window);
    let mut app_node = None;
    for node in above {
        if TERMINALS.contains(&file_name(&node.exe).as_str()) {
            break;
        }
        if let Some(app) = app_of(node) {
            origin.app = Some(app.into());
            app_node = Some(node);
            break;
        }
    }
    // The icon: the app's window owner (the app itself, not a helper process of it), else
    // the agent's own executable, never a runtime that many agents share.
    origin.icon_exe = match app_node {
        Some(app) => Some(
            window_node
                .filter(|w| app_of(w).is_some())
                .unwrap_or(app)
                .exe
                .clone(),
        ),
        None if origin.agent_pid.is_some()
            && !RUNTIMES.contains(&file_name(&agent.exe).as_str()) =>
        {
            Some(agent.exe.clone())
        }
        None => None,
    };

    origin.link = match origin.app.as_deref() {
        // Only when the app itself started the agent: a session started from inside an app
        // session (a shell, a tool) inherits the outer session's id.
        Some("claude-app")
            if chain.get(start + 1).and_then(app_of) == Some("claude-app")
                && host_session.is_some_and(is_host_session_id) =>
        {
            host_session.map(|id| format!("{CLAUDE_LINK}{id}"))
        }
        Some("codex-app") if app_of(agent) == Some("codex-app") && is_uuid(session_id) => {
            Some(format!("{CODEX_LINK}{session_id}"))
        }
        _ => None,
    };
    origin
}

/// Only the two kinds of link `classify` makes are ever opened.
pub fn is_app_link(url: &str) -> bool {
    url.strip_prefix(CLAUDE_LINK)
        .is_some_and(is_host_session_id)
        || url.strip_prefix(CODEX_LINK).is_some_and(is_uuid)
}

/// Where the session whose hook arrived over the loopback connection from `peer` runs.
/// `None` when the sender cannot be found (it closed the connection, or runs elevated).
pub fn detect(
    peer: std::net::SocketAddr,
    host_session: Option<&str>,
    session_id: &str,
) -> Option<SessionOrigin> {
    let pid = sender_pid(peer)?;
    Some(classify(&process_chain(pid), host_session, session_id))
}

/// The process that owns the client end of a loopback TCP connection.
pub fn sender_pid(peer: std::net::SocketAddr) -> Option<u32> {
    #[cfg(windows)]
    {
        platform::sender_pid(peer)
    }
    #[cfg(not(windows))]
    {
        let _ = peer;
        None
    }
}

/// `pid` and its ancestors, nearest first, each with its exe and visible window.
pub fn process_chain(pid: u32) -> Vec<ProcNode> {
    #[cfg(windows)]
    {
        platform::process_chain(pid)
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
        Vec::new()
    }
}

/// Blocks until process `pid` exits. False when it cannot be watched (gone already, or
/// out of reach): its sessions then go only on `SessionEnd`.
pub fn wait_for_exit(pid: u32) -> bool {
    #[cfg(windows)]
    {
        platform::wait_for_exit(pid)
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
        false
    }
}

/// Opens a link `classify` made in its app.
pub fn open_app_link(url: &str) -> Result<(), String> {
    if !is_app_link(url) {
        return Err("not a session link".into());
    }
    #[cfg(windows)]
    {
        platform::open_url(url)
    }
    #[cfg(not(windows))]
    {
        Err("not supported".into())
    }
}

#[cfg(windows)]
mod platform {
    use super::ProcNode;
    use std::collections::HashMap;
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};
    use windows_sys::Win32::Foundation::{
        CloseHandle, FILETIME, HWND, INVALID_HANDLE_VALUE, LPARAM,
    };
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCPROW_OWNER_PID, TCP_TABLE_OWNER_PID_CONNECTIONS,
    };
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, INFINITE, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        PROCESS_SYNCHRONIZE, QueryFullProcessImageNameW, WaitForSingleObject,
    };
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GW_OWNER, GWL_EXSTYLE, GetWindow, GetWindowLongPtrW, GetWindowTextLengthW,
        GetWindowThreadProcessId, IsWindowVisible, SW_SHOWNORMAL, WS_EX_TOOLWINDOW,
    };
    use windows_sys::core::BOOL;

    const AF_INET: u32 = 2;
    const MAX_HOPS: usize = 12;

    pub fn sender_pid(peer: SocketAddr) -> Option<u32> {
        let IpAddr::V4(peer_ip) = peer.ip() else {
            return None;
        };
        let mut size: u32 = 0;
        // SAFETY: a null buffer asks for the size needed; the second call gets a buffer of at
        // least that size, kept alive and 4-byte aligned (a Vec<u32>) while it is read.
        unsafe {
            GetExtendedTcpTable(
                std::ptr::null_mut(),
                &mut size,
                0,
                AF_INET,
                TCP_TABLE_OWNER_PID_CONNECTIONS,
                0,
            );
            for _ in 0..4 {
                let mut buf = vec![0u32; (size as usize).div_ceil(4) + 1];
                size = (buf.len() * 4) as u32;
                let rc = GetExtendedTcpTable(
                    buf.as_mut_ptr().cast(),
                    &mut size,
                    0,
                    AF_INET,
                    TCP_TABLE_OWNER_PID_CONNECTIONS,
                    0,
                );
                if rc == 122 {
                    continue; // ERROR_INSUFFICIENT_BUFFER: connections were added meanwhile
                }
                if rc != 0 {
                    return None;
                }
                let count = buf[0] as usize;
                let rows = std::slice::from_raw_parts(
                    buf.as_ptr().add(1).cast::<MIB_TCPROW_OWNER_PID>(),
                    count,
                );
                return rows
                    .iter()
                    .find(|r| {
                        Ipv4Addr::from(r.dwLocalAddr.to_ne_bytes()) == peer_ip
                            && u16::from_be((r.dwLocalPort & 0xFFFF) as u16) == peer.port()
                    })
                    .map(|r| r.dwOwningPid);
            }
            None
        }
    }

    fn filetime(ft: FILETIME) -> u64 {
        (u64::from(ft.dwHighDateTime) << 32) | u64::from(ft.dwLowDateTime)
    }

    /// Full exe path and creation time of `pid`; `None` when it is gone or out of reach.
    fn exe_and_start(pid: u32) -> Option<(String, u64)> {
        // SAFETY: the handle is checked and closed; buffers outlive the calls that fill them.
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if h.is_null() {
                return None;
            }
            let mut buf = [0u16; 1024];
            let mut len = buf.len() as u32;
            let exe = (QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len) != 0)
                .then(|| String::from_utf16_lossy(&buf[..len as usize]));
            let zero = FILETIME {
                dwLowDateTime: 0,
                dwHighDateTime: 0,
            };
            let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
            let start = (GetProcessTimes(h, &mut created, &mut exited, &mut kernel, &mut user)
                != 0)
                .then(|| filetime(created));
            CloseHandle(h);
            Some((exe?, start.unwrap_or(0)))
        }
    }

    /// Parent pid and exe name of every process.
    fn snapshot() -> HashMap<u32, (u32, String)> {
        let mut out = HashMap::with_capacity(256);
        // SAFETY: the snapshot handle is checked against INVALID_HANDLE_VALUE and closed.
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snap == INVALID_HANDLE_VALUE {
                return out;
            }
            let mut pe: PROCESSENTRY32W = std::mem::zeroed();
            pe.dwSize = size_of::<PROCESSENTRY32W>() as u32;
            if Process32FirstW(snap, &mut pe) != 0 {
                loop {
                    let len = pe.szExeFile.iter().position(|&c| c == 0).unwrap_or(0);
                    let name = String::from_utf16_lossy(&pe.szExeFile[..len]);
                    out.insert(pe.th32ProcessID, (pe.th32ParentProcessID, name));
                    if Process32NextW(snap, &mut pe) == 0 {
                        break;
                    }
                }
            }
            CloseHandle(snap);
        }
        out
    }

    unsafe extern "system" fn collect_window(hwnd: HWND, lparam: LPARAM) -> BOOL {
        // SAFETY: `lparam` is the `&mut HashMap` passed to `EnumWindows`, alive for its call;
        // the window queries are read-only on the `hwnd` it hands over.
        unsafe {
            let first = &mut *(lparam as *mut HashMap<u32, usize>);
            let shown = IsWindowVisible(hwnd) != 0
                && GetWindow(hwnd, GW_OWNER).is_null()
                && GetWindowTextLengthW(hwnd) > 0
                && (GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW) == 0;
            if shown {
                let mut pid = 0u32;
                GetWindowThreadProcessId(hwnd, &mut pid);
                // Windows come front to back: the first is the one used last.
                first.entry(pid).or_insert(hwnd as usize);
            }
        }
        1
    }

    /// Each process's front-most visible, unowned, titled window.
    fn windows_by_pid() -> HashMap<u32, usize> {
        let mut first: HashMap<u32, usize> = HashMap::new();
        // SAFETY: the callback only uses `lparam` as the map above, which outlives the call.
        unsafe {
            EnumWindows(Some(collect_window), &mut first as *mut _ as LPARAM);
        }
        first
    }

    pub fn process_chain(pid: u32) -> Vec<ProcNode> {
        let procs = snapshot();
        let windows = windows_by_pid();
        let mut chain = Vec::new();
        let mut cur = pid;
        let mut child_start = u64::MAX;
        for _ in 0..MAX_HOPS {
            let Some((parent, name)) = procs.get(&cur) else {
                break;
            };
            let (exe, start) = exe_and_start(cur).unwrap_or_else(|| (name.clone(), 0));
            // A parent that started after its child is a later process that got a dead
            // parent's id: the real ancestry ends here.
            if start > child_start {
                break;
            }
            chain.push(ProcNode {
                pid: cur,
                exe,
                window: windows.get(&cur).copied(),
            });
            if *parent == 0 || *parent == cur || chain.iter().any(|n| n.pid == *parent) {
                break;
            }
            if start != 0 {
                child_start = start;
            }
            cur = *parent;
        }
        chain
    }

    pub fn wait_for_exit(pid: u32) -> bool {
        // SAFETY: the handle is checked and closed after the wait.
        unsafe {
            let h = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
            if h.is_null() {
                return false;
            }
            WaitForSingleObject(h, INFINITE);
            CloseHandle(h);
        }
        true
    }

    pub fn open_url(url: &str) -> Result<(), String> {
        let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
        let (verb, file) = (wide("open"), wide(url));
        // SAFETY: both strings are NUL-terminated and outlive the call.
        let rc = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                verb.as_ptr(),
                file.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        if rc as isize > 32 {
            Ok(())
        } else {
            Err(format!("opening the session link failed ({})", rc as isize))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLI: &str =
        r"C:\Users\u\AppData\Local\Claude-Data\claude_x\claude-code\2.1.335\b4\claude.exe";
    const APP: &str =
        r"C:\Program Files\WindowsApps\Claude_18.3.2.0_x64__pzs8sxrjxfjjc\app\Claude.exe";
    const HOST_ID: &str = "local_1b2c3d4e-5f60-7182-93a4-b5c6d7e8f901";
    const CODEX_CLI: &str = r"C:\Program Files\WindowsApps\OpenAI.Codex_1.2.0.0_x64__2p2nqsd0c76g0\app\resources\codex.exe";
    const CODEX_APP: &str =
        r"C:\Program Files\WindowsApps\OpenAI.Codex_1.2.0.0_x64__2p2nqsd0c76g0\app\Codex.exe";
    const THREAD: &str = "01a0cd5a-6035-7df3-aa81-f26facbbfb43";

    fn p(pid: u32, exe: &str, window: Option<usize>) -> ProcNode {
        ProcNode {
            pid,
            exe: exe.into(),
            window,
        }
    }

    fn explorer() -> ProcNode {
        p(4000, r"C:\Windows\explorer.exe", Some(0x9))
    }

    #[test]
    fn claude_code_inside_the_claude_app_is_an_app_session_that_links_to_itself() {
        let chain = [
            p(100, CLI, None),
            p(90, APP, None),
            p(80, APP, Some(0x500)),
            explorer(),
        ];
        assert_eq!(
            classify(
                &chain,
                Some(HOST_ID),
                "b785364e-a847-458d-a3c6-ea5d9759fac7"
            ),
            SessionOrigin {
                agent_pid: Some(100),
                window: Some(0x500),
                app: Some("claude-app".into()),
                link: Some(format!("claude://code/continue?session={HOST_ID}")),
                icon_exe: Some(APP.into()),
            }
        );
    }

    #[test]
    fn claude_code_in_windows_terminal_is_a_terminal_session() {
        let chain = [
            p(100, r"C:\Users\u\.local\bin\claude.exe", None),
            p(90, r"C:\Program Files\PowerShell\7\pwsh.exe", None),
            p(
                80,
                r"C:\Program Files\WindowsApps\Microsoft.WindowsTerminal_1.21\WindowsTerminal.exe",
                Some(0x700),
            ),
            explorer(),
        ];
        // An inherited host id (a terminal started from an app session) makes no link.
        assert_eq!(
            classify(&chain, Some(HOST_ID), "s"),
            SessionOrigin {
                agent_pid: Some(100),
                window: Some(0x700),
                app: None,
                link: None,
                icon_exe: Some(r"C:\Users\u\.local\bin\claude.exe".into()),
            }
        );
    }

    #[test]
    fn an_agent_in_an_editors_terminal_panel_belongs_to_that_editor() {
        let cursor = r"C:\Users\u\AppData\Local\Programs\cursor\Cursor.exe";
        let chain = [
            p(100, r"C:\Users\u\.local\bin\claude.exe", None),
            p(
                90,
                r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe",
                None,
            ),
            p(80, cursor, None),
            p(70, cursor, Some(0x800)),
            explorer(),
        ];
        let o = classify(&chain, None, "s");
        assert_eq!((o.app.as_deref(), o.window), (Some("cursor"), Some(0x800)));

        let code = r"C:\Users\u\AppData\Local\Programs\Microsoft VS Code\Code.exe";
        let chain = [
            p(100, r"C:\x\codex.exe", None),
            p(80, code, Some(0x810)),
            explorer(),
        ];
        assert_eq!(classify(&chain, None, "s").app.as_deref(), Some("vscode"));
    }

    #[test]
    fn a_session_started_inside_an_app_session_shows_in_the_app_but_gets_no_link() {
        let chain = [
            p(200, r"C:\Users\u\.local\bin\claude.exe", None),
            p(190, r"C:\Program Files\Git\usr\bin\bash.exe", None),
            p(100, CLI, None),
            p(90, APP, None),
            p(80, APP, Some(0x500)),
            explorer(),
        ];
        let o = classify(&chain, Some(HOST_ID), "s");
        assert_eq!(o.agent_pid, Some(200));
        assert_eq!(o.app.as_deref(), Some("claude-app"));
        assert_eq!(o.window, Some(0x500));
        assert_eq!(o.link, None, "the host id belongs to the outer session");
    }

    #[test]
    fn codex_app_threads_link_by_their_id() {
        let chain = [
            p(300, CODEX_CLI, None),
            p(290, CODEX_APP, Some(0x900)),
            explorer(),
        ];
        let o = classify(&chain, None, THREAD);
        assert_eq!(o.app.as_deref(), Some("codex-app"));
        assert_eq!(o.agent_pid, Some(300));
        assert_eq!(o.link, Some(format!("codex://threads/{THREAD}")));
        assert_eq!(classify(&chain, None, "not-a-uuid").link, None);
    }

    #[test]
    fn a_session_shows_its_apps_icon_or_its_agents_never_a_runtimes() {
        let chain = [
            p(300, CODEX_CLI, None),
            p(290, CODEX_APP, Some(0x900)),
            explorer(),
        ];
        assert_eq!(
            classify(&chain, None, THREAD).icon_exe.as_deref(),
            Some(CODEX_APP)
        );
        let cursor = r"C:\Users\u\AppData\Local\Programs\cursor\Cursor.exe";
        let chain = [
            p(100, r"C:\Users\u\.local\bin\claude.exe", None),
            p(80, cursor, None),
            p(70, cursor, Some(0x800)),
        ];
        assert_eq!(
            classify(&chain, None, "s").icon_exe.as_deref(),
            Some(cursor)
        );
        // Gemini CLI runs on node.exe: the Node icon would name the wrong thing.
        let wt = r"C:\Program Files\WindowsApps\Microsoft.WindowsTerminal_1.21\WindowsTerminal.exe";
        let chain = [
            p(100, r"C:\Program Files\nodejs\node.exe", None),
            p(80, wt, Some(0x700)),
        ];
        assert_eq!(classify(&chain, None, "s").icon_exe, None);
    }

    #[test]
    fn hook_scripts_are_stepped_over_to_find_the_agent() {
        let chain = [
            p(
                500,
                r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe",
                None,
            ),
            p(
                400,
                r"C:\Users\u\AppData\Roaming\npm\node_modules\@openai\codex\codex.exe",
                None,
            ),
            p(390, r"C:\Program Files\PowerShell\7\pwsh.exe", None),
            p(
                380,
                r"C:\Program Files\WindowsApps\Microsoft.WindowsTerminal_1.21\WindowsTerminal.exe",
                Some(0x700),
            ),
            explorer(),
        ];
        let o = classify(&chain, None, THREAD);
        assert_eq!(
            (o.agent_pid, o.window, o.app, o.link),
            (Some(400), Some(0x700), None, None)
        );
    }

    #[test]
    fn unknown_senders_are_not_watched_and_the_desktop_is_never_the_window() {
        let chain = [
            p(600, r"C:\Windows\System32\curl.exe", None),
            p(590, r"C:\Program Files\Git\usr\bin\bash.exe", None),
            explorer(),
        ];
        assert_eq!(classify(&chain, None, "s"), SessionOrigin::default());
        assert_eq!(classify(&[], None, "s"), SessionOrigin::default());
    }

    #[test]
    fn the_claude_app_itself_is_never_taken_for_an_agent() {
        let chain = [p(80, APP, Some(0x500)), explorer()];
        let o = classify(&chain, Some(HOST_ID), "s");
        assert_eq!(o.agent_pid, None);
        assert_eq!(o.app.as_deref(), Some("claude-app"));
    }

    #[test]
    fn a_forged_host_id_never_reaches_a_link() {
        let chain = [p(100, CLI, None), p(90, APP, None), p(80, APP, Some(0x500))];
        for bad in [
            "local_abc&x=1",
            "local_../../evil",
            "remote_abc",
            "local_",
            "local_a b",
            &format!("local_{}", "a".repeat(80)),
        ] {
            assert_eq!(classify(&chain, Some(bad), "s").link, None, "{bad}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn the_sender_of_a_loopback_connection_is_found_from_the_connection() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let _client = std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (_conn, peer) = listener.accept().unwrap();
        assert_eq!(sender_pid(peer), Some(std::process::id()));
        assert_eq!(sender_pid("127.0.0.1:1".parse().unwrap()), None);
    }

    #[cfg(windows)]
    #[test]
    fn the_chain_starts_at_the_sender_and_walks_up_its_ancestors() {
        let me = std::process::id();
        let chain = process_chain(me);
        assert!(chain.len() >= 2, "{chain:?}");
        assert_eq!(chain[0].pid, me);
        assert_eq!(
            chain[0].exe.to_lowercase(),
            std::env::current_exe()
                .unwrap()
                .to_string_lossy()
                .to_lowercase()
        );
        assert!(chain.iter().all(|n| !n.exe.is_empty()), "{chain:?}");
    }

    #[cfg(windows)]
    #[test]
    fn waiting_for_an_exit_returns_once_the_process_is_gone() {
        let mut child = std::process::Command::new("cmd")
            .args(["/c", "ping -n 2 127.0.0.1 >nul"])
            .spawn()
            .unwrap();
        let started = std::time::Instant::now();
        assert!(wait_for_exit(child.id()));
        assert!(started.elapsed() >= std::time::Duration::from_millis(500));
        let _ = child.wait();
        assert!(!wait_for_exit(0xFFFF_FFF0), "no such process");
    }

    #[test]
    fn only_the_links_classify_makes_are_opened() {
        assert!(is_app_link(&format!(
            "claude://code/continue?session={HOST_ID}"
        )));
        assert!(is_app_link(&format!("codex://threads/{THREAD}")));
        for bad in [
            "https://example.com",
            "claude://code/continue?session=local_a&cmd=x",
            "codex://threads/../../x",
            "file:///C:/Windows/System32/calc.exe",
            "claude://code/continue?session=remote_x",
        ] {
            assert!(!is_app_link(bad), "{bad}");
        }
    }
}
