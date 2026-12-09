//! Glue from the front door (`rust/app`) to `agent::port` (`SessionManager`, normalization).

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use axum::Router;
use axum::body::{Body, to_bytes};
use axum::extract::Request;
use axum::http::{Method, StatusCode, header};
use axum::response::Response;
use axum::routing::{get, post};
use serde_json::{Map, Value, json};
use tokio::sync::oneshot;

use agent::port::normalize_hook_payload;
use agent::port::session::{AgentSession, IDLE_AFTER_MS, SessionManager};

const MAX_BODY_BYTES: usize = 32 * 1024 * 1024;
const PERMISSION_TIMEOUT_MS: u64 = 300_000;

struct HookState {
    manager: SessionManager,
    recent_events: VecDeque<String>,
    pending_decisions: HashMap<u64, oneshot::Sender<&'static str>>,
    idle_gen: HashMap<String, u64>,
    ui_wake: Option<win_ui::UiWakeHandle>,
    bound_port: u16,
    bind_error: Option<String>,
}

impl HookState {
    fn new() -> Self {
        Self {
            manager: SessionManager::new(),
            recent_events: VecDeque::with_capacity(50),
            pending_decisions: HashMap::new(),
            idle_gen: HashMap::new(),
            ui_wake: None,
            bound_port: 18900,
            bind_error: None,
        }
    }

    fn notify_ui(&self) {
        if let Some(ref wake) = self.ui_wake {
            wake.wake();
        }
    }

    fn push_log(&mut self, line: String) {
        if self.recent_events.len() >= 50 {
            self.recent_events.pop_front();
        }
        self.recent_events.push_back(line);
    }
}

pub fn set_ui_wake(wake: win_ui::UiWakeHandle) {
    if let Ok(mut st) = global_state().lock() {
        st.ui_wake = Some(wake);
    }
}

pub fn set_server_bind_status(port: u16, err: Option<String>) {
    if let Ok(mut st) = global_state().lock() {
        st.bound_port = port;
        st.bind_error = err;
        st.notify_ui();
    }
}

pub fn get_server_bind_status() -> (u16, Option<String>) {
    global_state()
        .lock()
        .map_or((18900, None), |st| (st.bound_port, st.bind_error.clone()))
}

pub fn snapshot_sessions() -> Vec<AgentSession> {
    global_state()
        .lock()
        .map_or_else(|_| Vec::new(), |st| st.manager.get_sessions())
}

pub fn find_session_by_id(session_id: &str) -> Option<AgentSession> {
    global_state()
        .lock()
        .ok()
        .and_then(|st| st.manager.find_session(session_id))
}

pub fn respond_permission_inproc(session_id: &str, decision: &str) -> bool {
    let norm: &'static str = match decision.to_ascii_lowercase().as_str() {
        "allow" | "approve" | "yes" | "y" => "allow",
        _ => "deny",
    };
    if let Ok(mut st) = global_state().lock() {
        let ok = if let Some(req_id) = st.manager.pop_head_permission(session_id)
            && let Some(tx) = st.pending_decisions.remove(&req_id)
        {
            let _ = tx.send(norm);
            true
        } else {
            false
        };
        st.notify_ui();
        ok
    } else {
        false
    }
}

pub fn remove_session_inproc(session_id: &str) {
    if let Ok(mut st) = global_state().lock() {
        st.manager.remove_session(session_id);
        st.notify_ui();
    }
}

pub fn clear_sessions_inproc() {
    if let Ok(mut st) = global_state().lock() {
        st.manager = SessionManager::new();
        st.pending_decisions.clear();
        st.idle_gen.clear();
        st.recent_events.clear();
        st.notify_ui();
    }
}

pub fn clear_plan_inproc(session_id: &str) {
    if let Ok(mut st) = global_state().lock() {
        st.manager.clear_plan(session_id);
        st.notify_ui();
    }
}

pub fn mark_reply_sent_inproc(session_id: &str, rt: Option<&tokio::runtime::Handle>) {
    let state = Arc::clone(global_state());
    if let Ok(mut st) = state.lock() {
        st.manager.mark_reply_sent(session_id);
        let next_gen = st.idle_gen.get(session_id).copied().unwrap_or(0) + 1;
        st.idle_gen.insert(session_id.to_string(), next_gen);
        st.notify_ui();
        if let Some(handle) = rt {
            let sid = session_id.to_string();
            let s_arc = Arc::clone(&state);
            handle.spawn(async move {
                tokio::time::sleep(Duration::from_millis(IDLE_AFTER_MS)).await;
                if let Ok(mut guard) = s_arc.lock()
                    && guard.idle_gen.get(&sid).copied() == Some(next_gen)
                {
                    guard.manager.mark_idle_if_thinking(&sid);
                    guard.notify_ui();
                }
            });
        }
    }
}

fn global_state() -> &'static Arc<Mutex<HookState>> {
    static STATE: OnceLock<Arc<Mutex<HookState>>> = OnceLock::new();
    STATE.get_or_init(|| Arc::new(Mutex::new(HookState::new())))
}

pub fn is_loopback_host(host: Option<&str>) -> bool {
    let raw = host.unwrap_or("").trim();
    let without_port = match raw.rsplit_once(':') {
        Some((prefix, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => {
            prefix
        }
        _ => raw,
    };
    matches!(
        without_port.to_ascii_lowercase().as_str(),
        "127.0.0.1" | "localhost" | "[::1]"
    )
}

fn json_resp(status: StatusCode, body: String) -> Response {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(body))
        .unwrap_or_else(|_| Response::new(Body::empty()))
}

fn text_resp(status: StatusCode, body: impl Into<Body>) -> Response {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "text/plain")
        .body(body.into())
        .unwrap_or_else(|_| Response::new(Body::empty()))
}

struct CancelGuard {
    state: Arc<Mutex<HookState>>,
    session_id: String,
    req_id: u64,
    armed: bool,
}

impl Drop for CancelGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        if let Ok(mut st) = self.state.lock() {
            st.pending_decisions.remove(&self.req_id);
            st.manager.settle_request(&self.session_id, self.req_id);
            st.notify_ui();
        }
    }
}

fn field_str(v: &Value, keys: &[&str], fallback: &str) -> String {
    for k in keys {
        if let Some(Value::String(s)) = v.get(*k)
            && !s.is_empty()
        {
            return s.clone();
        }
    }
    fallback.to_string()
}

fn schedule_idle(state: Arc<Mutex<HookState>>, session_id: String, gen_id: u64) {
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(IDLE_AFTER_MS)).await;
        if let Ok(mut st) = state.lock()
            && st.idle_gen.get(&session_id).copied() == Some(gen_id)
        {
            st.manager.mark_idle_if_thinking(&session_id);
            st.notify_ui();
        }
    });
}

fn local_time_stamp() -> String {
    #[cfg(windows)]
    {
        #[repr(C)]
        #[derive(Default)]
        struct SystemTimeWin {
            year: u16,
            month: u16,
            day_of_week: u16,
            day: u16,
            hour: u16,
            minute: u16,
            second: u16,
            millis: u16,
        }
        unsafe extern "system" {
            fn GetLocalTime(lpSystemTime: *mut SystemTimeWin);
        }
        let mut st = SystemTimeWin::default();
        // SAFETY: `st` is a valid mutable stack-allocated SYSTEMTIME struct passed to Win32 GetLocalTime.
        unsafe { GetLocalTime(&mut st) };
        let ampm = if st.hour >= 12 { "pm" } else { "am" };
        let h12 = match st.hour % 12 {
            0 => 12,
            h => h,
        };
        format!("{h12}:{:02}:{:02} {ampm}", st.minute, st.second)
    }
    #[cfg(not(windows))]
    {
        "12:00:00 pm".to_string()
    }
}

/// `route` is the route as wired (`GET /health`, `POST /hooks/event`, or `*`).
pub async fn handle(route: &str, _params: HashMap<String, String>, req: Request) -> Response {
    let host_hdr = req
        .headers()
        .get(header::HOST)
        .and_then(|v| v.to_str().ok());
    if !is_loopback_host(host_hdr) {
        return json_resp(
            StatusCode::FORBIDDEN,
            r#"{"error":"forbidden host"}"#.into(),
        );
    }

    let raw_path = req
        .uri()
        .path_and_query()
        .map_or("/", |pq| pq.as_str())
        .to_string();

    match (route, raw_path.as_str()) {
        ("GET /health", "/health") => text_resp(StatusCode::OK, "Winsur Hook Server OK"),
        ("GET /debug/events", "/debug/events") => {
            let text = match global_state().lock() {
                Ok(st) if !st.recent_events.is_empty() => st
                    .recent_events
                    .iter()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("\n"),
                _ => "No events received yet.\nHooks configured? Check ~/.claude/settings.json"
                    .to_string(),
            };
            text_resp(StatusCode::OK, text)
        }
        ("GET /agents", "/agents")
        | ("GET /hooks/sessions", "/hooks/sessions")
        | ("GET /sessions", "/sessions") => {
            let list: Vec<Value> = global_state()
                .lock()
                .map(|st| {
                    st.manager
                        .get_sessions()
                        .iter()
                        .map(AgentSession::to_value)
                        .collect()
                })
                .unwrap_or_default();
            json_resp(
                StatusCode::OK,
                serde_json::to_string(&list).unwrap_or_else(|_| "[]".into()),
            )
        }
        ("POST /hooks/event", "/hooks/event") | ("POST /hooks/permission", "/hooks/permission") => {
            let ctype = req
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_ascii_lowercase();
            if !ctype.starts_with("application/json") {
                return json_resp(
                    StatusCode::UNSUPPORTED_MEDIA_TYPE,
                    r#"{"error":"expected application/json"}"#.into(),
                );
            }

            let Ok(bytes) = to_bytes(req.into_body(), MAX_BODY_BYTES).await else {
                return json_resp(StatusCode::OK, "{}".into());
            };
            let payload: Value = if bytes.is_empty() {
                Value::Object(Map::new())
            } else {
                match serde_json::from_slice(&bytes) {
                    Ok(v) => v,
                    Err(_) => return json_resp(StatusCode::OK, "{}".into()),
                }
            };

            let normalized = normalize_hook_payload(payload.clone()).unwrap_or(Value::Null);
            let ev_name = field_str(
                &normalized,
                &["hook_event_name", "hookEventName"],
                &field_str(&payload, &["hook_event_name", "hookEventName"], "?"),
            );
            let ntype = field_str(
                &normalized,
                &["notification_type", "notificationType"],
                &field_str(&payload, &["notification_type", "notificationType"], ""),
            );
            let tool = field_str(
                &normalized,
                &["tool_name", "toolName"],
                &field_str(&payload, &["tool_name", "toolName"], ""),
            );
            let sid = field_str(
                &normalized,
                &["session_id", "sessionId"],
                &field_str(&payload, &["session_id", "sessionId"], "?"),
            );
            let stamp = local_time_stamp();
            let log_line = format!("{stamp} | event={ev_name} ntype={ntype} tool={tool} sid={sid}");

            let state = Arc::clone(global_state());
            if route == "POST /hooks/permission" {
                let (session_id, req_id, rx) = {
                    let Ok(mut st) = state.lock() else {
                        return json_resp(StatusCode::OK, "{}".into());
                    };
                    st.push_log(log_line);
                    let (session, req_id) = st.manager.enqueue_permission(payload);
                    let (tx, rx) = oneshot::channel();
                    st.pending_decisions.insert(req_id, tx);
                    st.notify_ui();
                    (session.id, req_id, rx)
                };

                let mut guard = CancelGuard {
                    state: Arc::clone(&state),
                    session_id: session_id.clone(),
                    req_id,
                    armed: true,
                };
                let decision = tokio::select! {
                    res = rx => res.unwrap_or("cancel"),
                    () = tokio::time::sleep(Duration::from_millis(PERMISSION_TIMEOUT_MS)) => {
                        if let Ok(mut st) = state.lock() {
                            st.pending_decisions.remove(&req_id);
                            st.manager.settle_request(&session_id, req_id);
                            st.notify_ui();
                        }
                        "deny"
                    }
                };
                guard.armed = false;
                if decision == "cancel" {
                    return json_resp(StatusCode::OK, "{}".into());
                }
                let reason = if decision == "allow" {
                    "Allowed in Winsur"
                } else {
                    "Denied in Winsur"
                };
                let body = json!({
                    "hookSpecificOutput": {
                        "hookEventName": "PreToolUse",
                        "permissionDecision": if decision == "allow" { "allow" } else { "deny" },
                        "permissionDecisionReason": reason,
                    }
                });
                return json_resp(StatusCode::OK, body.to_string());
            }

            if let Ok(mut st) = state.lock() {
                st.push_log(log_line);
                let (session, want_idle) = st.manager.handle_event(payload);
                let next_gen = st.idle_gen.get(&session.id).copied().unwrap_or(0) + 1;
                st.idle_gen.insert(session.id.clone(), next_gen);
                if want_idle {
                    schedule_idle(Arc::clone(&state), session.id, next_gen);
                }
                st.notify_ui();
            }
            json_resp(StatusCode::OK, "{}".into())
        }
        _ => {
            if route == "*" {
                return handle_control_route(req, &raw_path).await;
            }
            text_resp(StatusCode::NOT_FOUND, "Not found")
        }
    }
}

/// Standalone pure-Rust Axum router without fallback sidecar process.
pub fn standalone_router() -> Router {
    Router::new()
        .route(
            "/health",
            get(|req| handle("GET /health", HashMap::new(), req)),
        )
        .route(
            "/debug/events",
            get(|req| handle("GET /debug/events", HashMap::new(), req)),
        )
        .route(
            "/agents",
            get(|req| handle("GET /agents", HashMap::new(), req)),
        )
        .route(
            "/hooks/sessions",
            get(|req| handle("GET /hooks/sessions", HashMap::new(), req)),
        )
        .route(
            "/sessions",
            get(|req| handle("GET /sessions", HashMap::new(), req)),
        )
        .route(
            "/hooks/event",
            post(|req| handle("POST /hooks/event", HashMap::new(), req)),
        )
        .route(
            "/hooks/permission",
            post(|req| handle("POST /hooks/permission", HashMap::new(), req)),
        )
        .fallback(|req| handle("*", HashMap::new(), req))
}

async fn read_json_object(req: Request) -> Result<Value, Response> {
    let ctype = req
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    if !ctype.starts_with("application/json") {
        return Err(json_resp(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            r#"{"error":"expected application/json"}"#.into(),
        ));
    }
    let Ok(bytes) = to_bytes(req.into_body(), MAX_BODY_BYTES).await else {
        return Ok(Value::Object(Map::new()));
    };
    if bytes.is_empty() {
        return Ok(Value::Object(Map::new()));
    }
    serde_json::from_slice(&bytes).map_err(|_| {
        json_resp(
            StatusCode::BAD_REQUEST,
            r#"{"error":"invalid json"}"#.into(),
        )
    })
}

fn query_param(raw_path: &str, key: &str) -> String {
    let Some((_, query)) = raw_path.split_once('?') else {
        return String::new();
    };
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=')
            && k == key
        {
            return percent_decode(v);
        }
    }
    String::new()
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                    out.push((hi << 4) | lo);
                    i += 3;
                    continue;
                }
                out.push(bytes[i]);
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

async fn handle_control_route(req: Request, raw_path: &str) -> Response {
    let path_only = raw_path.split('?').next().unwrap_or(raw_path);
    match (req.method().clone(), path_only) {
        (Method::POST, "/hooks/permission/respond") => {
            let body = match read_json_object(req).await {
                Ok(v) => v,
                Err(resp) => return resp,
            };
            let decision_str = field_str(&body, &["decision"], "deny");
            let decision: &'static str = match decision_str.to_ascii_lowercase().as_str() {
                "allow" | "approve" | "yes" | "y" => "allow",
                _ => "deny",
            };
            let explicit_sid = field_str(&body, &["sessionId", "session_id"], "");
            let mut settled = false;
            let mut target_sid = explicit_sid.clone();

            if let Ok(mut st) = global_state().lock() {
                if target_sid.is_empty() {
                    target_sid = st
                        .manager
                        .get_sessions()
                        .into_iter()
                        .find(|s| s.pending_permission.is_some())
                        .map(|s| s.id)
                        .unwrap_or_default();
                }
                if !target_sid.is_empty()
                    && let Some(req_id) = st.manager.pop_head_permission(&target_sid)
                    && let Some(tx) = st.pending_decisions.remove(&req_id)
                {
                    let _ = tx.send(decision);
                    settled = true;
                }
                st.notify_ui();
            }
            json_resp(
                StatusCode::OK,
                json!({
                    "ok": settled,
                    "sessionId": target_sid,
                    "decision": decision,
                })
                .to_string(),
            )
        }
        (Method::POST, "/sessions/clear") => {
            if let Ok(mut st) = global_state().lock() {
                st.manager = SessionManager::new();
                st.pending_decisions.clear();
                st.idle_gen.clear();
                st.recent_events.clear();
                st.notify_ui();
            }
            json_resp(StatusCode::OK, r#"{"ok":true}"#.into())
        }
        (Method::GET, "/win/pick") => {
            let cwd = query_param(raw_path, "cwd");
            let name = query_param(raw_path, "name");
            let agent_type = query_param(raw_path, "agentType");
            let allow_any = matches!(query_param(raw_path, "allowAny").as_str(), "1" | "true");
            let res = tokio::task::spawn_blocking(move || {
                win_ops::win32::pick_terminal_window(&cwd, &name, &agent_type, allow_any)
            })
            .await;
            match res {
                Ok((best, win_count, agent_pid)) => {
                    let best_json = best.map(|w| {
                        json!({
                            "hwnd": w.hwnd,
                            "pid": w.pid,
                            "title": w.title,
                            "className": w.class_name,
                            "procName": w.proc_name,
                            "score": w.score,
                        })
                    });
                    json_resp(
                        StatusCode::OK,
                        json!({
                            "matched": best_json.is_some(),
                            "wins": win_count,
                            "agentPid": agent_pid,
                            "best": best_json,
                        })
                        .to_string(),
                    )
                }
                Err(e) => json_resp(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    json!({ "error": e.to_string() }).to_string(),
                ),
            }
        }
        (Method::POST, "/win/focus") => {
            let body = match read_json_object(req).await {
                Ok(v) => v,
                Err(resp) => return resp,
            };
            let cwd = field_str(&body, &["cwd"], "");
            let name = field_str(&body, &["name"], "");
            let agent_type = field_str(&body, &["agentType", "agent_type"], "");
            match tokio::task::spawn_blocking(move || {
                win_ops::win32::focus_terminal(&cwd, &name, &agent_type)
            })
            .await
            {
                Ok(Ok(detail)) => json_resp(
                    StatusCode::OK,
                    json!({ "ok": true, "detail": detail }).to_string(),
                ),
                Ok(Err(err)) => json_resp(
                    StatusCode::NOT_FOUND,
                    json!({ "ok": false, "error": err }).to_string(),
                ),
                Err(e) => json_resp(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    json!({ "ok": false, "error": e.to_string() }).to_string(),
                ),
            }
        }
        (Method::POST, "/win/send") => {
            let body = match read_json_object(req).await {
                Ok(v) => v,
                Err(resp) => return resp,
            };
            let cwd = field_str(&body, &["cwd"], "");
            let name = field_str(&body, &["name"], "");
            let agent_type = field_str(&body, &["agentType", "agent_type"], "");
            let message = field_str(&body, &["message", "text"], "");
            match tokio::task::spawn_blocking(move || {
                win_ops::win32::send_text_to_window(&cwd, &name, &agent_type, &message)
            })
            .await
            {
                Ok(Ok(detail)) => json_resp(
                    StatusCode::OK,
                    json!({ "ok": true, "detail": detail }).to_string(),
                ),
                Ok(Err(err)) => json_resp(
                    StatusCode::NOT_FOUND,
                    json!({ "ok": false, "error": err }).to_string(),
                ),
                Err(e) => json_resp(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    json!({ "ok": false, "error": e.to_string() }).to_string(),
                ),
            }
        }
        _ => text_resp(StatusCode::NOT_FOUND, "Not found"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn spawn_test_server() -> (String, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("ephemeral bind");
        let addr = listener.local_addr().expect("local addr");
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, standalone_router()).await;
        });
        (format!("http://{addr}"), handle)
    }

    async fn post_json(client: &reqwest::Client, url: &str, body: Value) -> reqwest::Response {
        client
            .post(url)
            .header("Content-Type", "application/json")
            .body(body.to_string())
            .send()
            .await
            .expect("http post")
    }

    #[tokio::test]
    async fn security_headers_and_permission_fifo_and_disconnect() {
        let (base, server_task) = spawn_test_server().await;
        let client = reqwest::Client::builder()
            .no_proxy()
            .build()
            .expect("reqwest client");

        // Clear any shared state first
        let _ = post_json(&client, &format!("{base}/sessions/clear"), json!({})).await;

        // 1. Non-loopback Host header must 403
        let forb = client
            .get(format!("{base}/health"))
            .header("Host", "evil.example:18900")
            .send()
            .await
            .expect("forbidden host call");
        assert_eq!(forb.status(), StatusCode::FORBIDDEN);

        // 2. Non-JSON Content-Type on hook endpoint must 415
        let wrong_ct = client
            .post(format!("{base}/hooks/event"))
            .header("Content-Type", "text/plain")
            .body("{}")
            .send()
            .await
            .expect("wrong content-type call");
        assert_eq!(wrong_ct.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);

        // 3. Concurrent permission hold + FIFO allow/deny settlement
        let sid = "test-fifo-session";
        let c1 = client.clone();
        let u1 = format!("{base}/hooks/permission");
        let h1 = tokio::spawn(async move {
            post_json(
                &c1,
                &u1,
                json!({
                    "session_id": sid,
                    "hook_event_name": "PermissionRequest",
                    "tool_name": "Bash",
                    "tool_input": { "command": "echo first" },
                    "cwd": "C:\\repo"
                }),
            )
            .await
            .text()
            .await
            .expect("h1 body")
        });

        tokio::time::sleep(Duration::from_millis(40)).await;
        let c2 = client.clone();
        let u2 = format!("{base}/hooks/permission");
        let h2 = tokio::spawn(async move {
            post_json(
                &c2,
                &u2,
                json!({
                    "session_id": sid,
                    "hook_event_name": "PermissionRequest",
                    "tool_name": "Edit",
                    "tool_input": { "file_path": "a.rs" },
                    "cwd": "C:\\repo"
                }),
            )
            .await
            .text()
            .await
            .expect("h2 body")
        });

        tokio::time::sleep(Duration::from_millis(40)).await;
        let sess_text = client
            .get(format!("{base}/sessions"))
            .send()
            .await
            .expect("sessions")
            .text()
            .await
            .expect("sessions text");
        let sessions: Vec<Value> = serde_json::from_str(&sess_text).expect("json array");
        let s = sessions
            .iter()
            .find(|item| item["id"] == sid)
            .expect("session present");
        assert_eq!(s["status"], "waiting");
        assert_eq!(s["pending_permission"]["tool_name"], "Bash");

        // Settle head -> allow
        let r1 = post_json(
            &client,
            &format!("{base}/hooks/permission/respond"),
            json!({ "sessionId": sid, "decision": "allow" }),
        )
        .await
        .text()
        .await
        .expect("r1 text");
        assert!(r1.contains(r#""ok":true"#), "r1: {r1}");
        let body1: Value = serde_json::from_str(&h1.await.expect("h1 join")).expect("h1 json");
        assert_eq!(body1["hookSpecificOutput"]["permissionDecision"], "allow");

        // Second item advances to queue head
        tokio::time::sleep(Duration::from_millis(20)).await;
        let sess_text2 = client
            .get(format!("{base}/sessions"))
            .send()
            .await
            .expect("sessions 2")
            .text()
            .await
            .expect("sessions text 2");
        let sessions2: Vec<Value> = serde_json::from_str(&sess_text2).expect("json 2");
        let s2 = sessions2
            .iter()
            .find(|item| item["id"] == sid)
            .expect("session 2");
        assert_eq!(s2["pending_permission"]["tool_name"], "Edit");

        // Disconnect / abort third held permission and verify CancelGuard cleans up
        let c3 = client.clone();
        let u3 = format!("{base}/hooks/permission");
        let h3 = tokio::spawn(async move {
            let _ = post_json(
                &c3,
                &u3,
                json!({
                    "session_id": sid,
                    "hook_event_name": "PermissionRequest",
                    "tool_name": "Write",
                    "tool_input": { "file_path": "b.rs" },
                    "cwd": "C:\\repo"
                }),
            )
            .await;
        });
        tokio::time::sleep(Duration::from_millis(30)).await;

        // Settle second -> deny
        let _ = post_json(
            &client,
            &format!("{base}/hooks/permission/respond"),
            json!({ "sessionId": sid, "decision": "deny" }),
        )
        .await;
        let body2: Value = serde_json::from_str(&h2.await.expect("h2 join")).expect("h2 json");
        assert_eq!(body2["hookSpecificOutput"]["permissionDecision"], "deny");

        // Abort the third HTTP client mid-hold and wait briefly for CancelGuard drop
        h3.abort();
        tokio::time::sleep(Duration::from_millis(60)).await;

        let sess_text3 = client
            .get(format!("{base}/sessions"))
            .send()
            .await
            .expect("sessions 3")
            .text()
            .await
            .expect("sessions text 3");
        let sessions3: Vec<Value> = serde_json::from_str(&sess_text3).expect("json 3");
        let s3 = sessions3
            .iter()
            .find(|item| item["id"] == sid)
            .expect("session 3");
        assert!(
            s3["pending_permission"].is_null(),
            "CancelGuard should clear aborted request, got: {s3}"
        );
        assert_eq!(s3["status"], "thinking");

        let _ = post_json(&client, &format!("{base}/sessions/clear"), json!({})).await;
        server_task.abort();
    }
}
