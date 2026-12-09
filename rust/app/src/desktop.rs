//! In-process bridge uniting `units::agent`, `win-ops`, `hooks`, `usage`, `ssh-remote`, and `win-ui`.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use axum::serve::ListenerExt;
use serde_json::{Value, json};
use tokio::runtime::Handle;
use win_ui::{HookHostItem, HookSummary, SshRemoteItem, UiSettings, UsageRowItem, WinsurBackend};

use crate::units::agent as http_agent;

const ICON_ICO: &[u8] = include_bytes!("../../../build/icon.ico");

pub struct LocalDesktopBackend {
    rt: Handle,
    server_task: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl LocalDesktopBackend {
    pub fn new(rt: Handle) -> Arc<Self> {
        Arc::new(Self {
            rt,
            server_task: Mutex::new(None),
        })
    }

    pub fn start_http_server(&self, port: u16) -> Result<u16, String> {
        let addr = SocketAddr::from(([127, 0, 0, 1], port));
        let bound = self
            .rt
            .block_on(async { tokio::net::TcpListener::bind(addr).await });
        match bound {
            Ok(listener) => {
                let actual = listener.local_addr().map(|a| a.port()).unwrap_or(port);
                let listener = listener.tap_io(|tcp| {
                    let _ = tcp.set_nodelay(true);
                });
                let app = http_agent::standalone_service();
                let join = self.rt.spawn(async move {
                    let _ = axum::serve(listener, app).await;
                });
                if let Ok(mut slot) = self.server_task.lock() {
                    if let Some(prev) = slot.take() {
                        prev.abort();
                    }
                    *slot = Some(join);
                }
                http_agent::set_server_bind_status(actual, None);
                Ok(actual)
            }
            Err(err) => {
                let msg = format!("Port {port} busy: {err}");
                http_agent::set_server_bind_status(port, Some(msg.clone()));
                Err(msg)
            }
        }
    }
}

fn settings_path() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").map(|h| PathBuf::from(h).join(".winsur").join("settings.json"))
}

fn rewrite_ps1_hooks_to_native_exe() -> Result<usize, String> {
    let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    let exe_str = exe.to_string_lossy().replace('"', "");
    let Value::Array(hosts) = hooks::port::get_agent_hosts()? else {
        return Ok(0);
    };
    let mut updated = 0usize;
    for host in hosts {
        let Some(cfg) = host.get("configPath").and_then(Value::as_str) else {
            continue;
        };
        let path = PathBuf::from(cfg);
        if !path.is_file() || !cfg.to_ascii_lowercase().ends_with(".json") {
            continue;
        }
        let Ok(raw) = std::fs::read_to_string(&path) else {
            continue;
        };
        if !raw.contains("winsur-hook.ps1") {
            continue;
        }
        let Ok(mut doc) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        let type_id = host
            .get("typeId")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if replace_ps1_commands_in_value(&mut doc, &exe_str, &type_id)
            && let Ok(pretty) = serde_json::to_string_pretty(&doc)
        {
            let _ = std::fs::write(&path, pretty);
            updated += 1;
        }
    }
    Ok(updated)
}

fn replace_ps1_commands_in_value(val: &mut Value, exe: &str, type_id: &str) -> bool {
    let mut changed = false;
    match val {
        Value::Object(map) => {
            for (k, v) in map.iter_mut() {
                if (k == "command" || k == "commandWindows")
                    && let Some(cmd) = v.as_str()
                    && cmd.contains("winsur-hook.ps1")
                {
                    let tokens: Vec<&str> = cmd.split_whitespace().collect();
                    let ev = tokens
                        .iter()
                        .rev()
                        .find(|t| {
                            !t.ends_with(".ps1")
                                && !t.ends_with('\'')
                                && !t.ends_with('"')
                                && *t != &type_id
                        })
                        .copied()
                        .unwrap_or("PreToolUse");
                    let suffix = if type_id.is_empty() {
                        String::new()
                    } else {
                        format!(" {type_id}")
                    };
                    *v = Value::String(format!("\"{exe}\" hook {ev}{suffix} winsur-hook"));
                    changed = true;
                } else if replace_ps1_commands_in_value(v, exe, type_id) {
                    changed = true;
                }
            }
        }
        Value::Array(arr) => {
            for item in arr.iter_mut() {
                if replace_ps1_commands_in_value(item, exe, type_id) {
                    changed = true;
                }
            }
        }
        _ => {}
    }
    changed
}

impl WinsurBackend for LocalDesktopBackend {
    fn get_sessions(&self) -> Vec<agent::port::session::AgentSession> {
        http_agent::snapshot_sessions()
    }

    fn respond_permission(&self, session_id: &str, decision: &str) -> bool {
        http_agent::respond_permission_inproc(session_id, decision)
    }

    fn dismiss_agent(&self, session_id: &str) {
        http_agent::remove_session_inproc(session_id);
    }

    fn clear_all(&self) {
        http_agent::clear_sessions_inproc();
    }

    fn focus_terminal(&self, session_id: &str) -> Result<String, String> {
        let Some(s) = http_agent::find_session_by_id(session_id) else {
            return Err("session not found".into());
        };
        use win_ui::model::ShowPlan;
        let plan = win_ui::model::show_plan(&s);
        // The window the session runs in, learned from its hooks; the link then switches its
        // app to this very session.
        if let ShowPlan::Window { hwnd, link } = &plan
            && win_ops::win32::is_valid_hwnd(*hwnd)
        {
            let shown = win_ops::win32::focus_window(*hwnd);
            if let Some(link) = link {
                win_ops::origin::open_app_link(link)?;
            }
            return shown;
        }
        match plan {
            ShowPlan::Window {
                link: Some(link), ..
            }
            | ShowPlan::Link(link) => {
                win_ops::origin::open_app_link(&link).map(|()| "OK|link".to_string())
            }
            // Sessions inside a desktop app jump to that app's window, never to a terminal.
            ShowPlan::App(procs) => win_ops::win32::focus_app_window(procs, &s.name),
            ShowPlan::Window { link: None, .. } => {
                // The window it ran in is gone: look for its app, or its terminal, by name.
                let mut moved = s.clone();
                if let Some(origin) = moved.origin.as_mut() {
                    origin.window = None;
                }
                match win_ui::model::show_plan(&moved) {
                    ShowPlan::App(procs) => win_ops::win32::focus_app_window(procs, &s.name),
                    _ => win_ops::win32::focus_terminal(&s.cwd, &s.name, &s.agent_type),
                }
            }
            ShowPlan::Terminal => win_ops::win32::focus_terminal(&s.cwd, &s.name, &s.agent_type),
        }
    }

    fn reply_question(&self, session_id: &str, message: &str) -> Result<String, String> {
        let Some(s) = http_agent::find_session_by_id(session_id) else {
            return Err("no active agent session".into());
        };
        let res = win_ops::win32::send_text_to_window(&s.cwd, &s.name, &s.agent_type, message)?;
        http_agent::mark_reply_sent_inproc(&s.id, Some(&self.rt));
        Ok(res)
    }

    fn respond_plan(
        &self,
        session_id: &str,
        approve: bool,
        feedback: &str,
    ) -> Result<String, String> {
        let Some(s) = http_agent::find_session_by_id(session_id) else {
            return Err("session not found".into());
        };
        let text = if !feedback.trim().is_empty() {
            feedback.trim().to_string()
        } else if approve {
            "Plan approved. Proceed.".into()
        } else {
            "Please revise the plan.".into()
        };
        let res = win_ops::win32::send_text_to_window(&s.cwd, &s.name, &s.agent_type, &text)?;
        http_agent::clear_plan_inproc(&s.id);
        Ok(res)
    }

    fn dismiss_plan(&self, session_id: &str) {
        http_agent::clear_plan_inproc(session_id);
    }

    fn check_hooks(&self) -> HookSummary {
        let Ok(Value::Object(map)) = hooks::port::check_hooks_status() else {
            return HookSummary::default();
        };
        let mut hosts = Vec::new();
        let mut detected = 0usize;
        let mut installed = 0usize;
        for (k, v) in map {
            if k == "hook_script" || k == "agent_count" {
                continue;
            }
            let Some(obj) = v.as_object() else {
                continue;
            };
            let is_det = obj
                .get("detected")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let is_inst = obj
                .get("installed")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if is_det {
                detected += 1;
            }
            if is_inst {
                installed += 1;
            }
            let name = obj
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or(&k)
                .to_string();
            hosts.push(HookHostItem {
                key: k,
                name,
                detected: is_det,
                installed: is_inst,
            });
        }
        HookSummary {
            total: hosts.len(),
            detected,
            installed,
            native_mode: true,
            hosts,
            message: None,
        }
    }

    fn install_hooks(&self, native_rust: bool) -> Result<String, String> {
        let Value::String(msg) = hooks::port::install_all_hooks()? else {
            return Ok("Installed".into());
        };
        if native_rust {
            let swapped = rewrite_ps1_hooks_to_native_exe().unwrap_or(0);
            if swapped > 0 {
                return Ok(format!(
                    "{msg}\nUpgraded {swapped} command host(s) to native winsur.exe hook"
                ));
            }
        }
        Ok(msg)
    }

    fn uninstall_hooks(&self) -> Result<String, String> {
        match hooks::port::uninstall_all_hooks()? {
            Value::String(s) => Ok(s),
            _ => Ok("Hooks removed".into()),
        }
    }

    fn collect_usage(&self) -> Vec<UsageRowItem> {
        let Ok(rows) = usage::port::collect_usage() else {
            return Vec::new();
        };
        rows.into_iter()
            .filter_map(|v| {
                let obj = v.as_object()?;
                Some(UsageRowItem {
                    id: obj
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    label: obj
                        .get("label")
                        .or_else(|| obj.get("name"))
                        .and_then(Value::as_str)
                        .unwrap_or("Usage")
                        .to_string(),
                    used: obj.get("used").and_then(Value::as_f64),
                    limit: obj.get("limit").and_then(Value::as_f64),
                    remaining: obj.get("remaining").and_then(Value::as_f64),
                    detail: obj
                        .get("detail")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    ok: obj.get("ok").and_then(Value::as_bool).unwrap_or(false),
                })
            })
            .collect()
    }

    fn list_remotes(&self) -> Vec<SshRemoteItem> {
        let Ok(Value::Array(arr)) = ssh_remote::port::list_remotes() else {
            return Vec::new();
        };
        parse_remotes(arr)
    }

    fn add_remote(&self, name: &str, host: &str) -> Result<Vec<SshRemoteItem>, String> {
        let Value::Array(arr) = ssh_remote::port::add_remote(json!({
            "name": name,
            "host": host,
        }))?
        else {
            return Ok(Vec::new());
        };
        Ok(parse_remotes(arr))
    }

    fn remove_remote(&self, id: &str) -> Result<Vec<SshRemoteItem>, String> {
        let Value::Array(arr) = ssh_remote::port::remove_remote(Value::String(id.into()))? else {
            return Ok(Vec::new());
        };
        Ok(parse_remotes(arr))
    }

    fn get_settings(&self) -> UiSettings {
        let (bound_port, bind_error) = http_agent::get_server_bind_status();
        let mut settings = UiSettings {
            http_port: bound_port,
            bind_error,
            ..Default::default()
        };
        if let Some(p) = settings_path()
            && p.is_file()
            && let Ok(raw) = std::fs::read_to_string(&p)
            && let Ok(v) = serde_json::from_str::<Value>(&raw)
        {
            if let Some(port) = v.get("httpPort").and_then(Value::as_u64)
                && settings.bind_error.is_none()
            {
                settings.http_port = u16::try_from(port).unwrap_or(bound_port);
            }
            if let Some(en) = v.get("soundEnabled").and_then(Value::as_bool) {
                settings.sound_enabled = en;
            }
            if let Some(vol) = v.get("soundVolume").and_then(Value::as_u64) {
                settings.sound_volume = vol.min(100) as u8;
            }
        }
        settings
    }

    fn save_settings(&self, settings: &UiSettings) {
        let Some(p) = settings_path() else {
            return;
        };
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let mut obj = p
            .is_file()
            .then(|| std::fs::read_to_string(&p).ok())
            .flatten()
            .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default();
        obj.insert("httpPort".into(), json!(settings.http_port));
        obj.insert("soundEnabled".into(), json!(settings.sound_enabled));
        obj.insert("soundVolume".into(), json!(settings.sound_volume));
        if let Ok(pretty) = serde_json::to_string_pretty(&Value::Object(obj)) {
            let _ = std::fs::write(&p, pretty);
        }
    }

    fn retry_bind_server(&self) -> Result<u16, String> {
        let port = self.get_settings().http_port;
        self.start_http_server(port)
    }
}

fn parse_remotes(arr: Vec<Value>) -> Vec<SshRemoteItem> {
    arr.into_iter()
        .filter_map(|v| {
            let obj = v.as_object()?;
            Some(SshRemoteItem {
                id: obj
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                name: obj
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                host: obj
                    .get("host")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                enabled: obj.get("enabled").and_then(Value::as_bool).unwrap_or(true),
            })
        })
        .collect()
}

pub fn launch_desktop_ui(start_expanded: bool) -> i32 {
    let rt = tokio::runtime::Runtime::new().expect("tokio runtime for desktop");
    let backend = LocalDesktopBackend::new(rt.handle().clone());
    let port = std::env::var("PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or_else(|| backend.get_settings().http_port);

    let _ = backend.start_http_server(port);

    let wake = win_ui::UiWakeHandle::new();
    http_agent::set_ui_wake(wake.clone());

    match win_ui::run_island(backend, wake, Some(ICON_ICO), start_expanded) {
        Ok(()) => 0,
        Err(err) => {
            eprintln!("winsur ui error: {err}");
            1
        }
    }
}
