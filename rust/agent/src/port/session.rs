//! Pure Rust port of `SessionManager` (`electron/agent.cjs:212-716`).

use super::{display_key, infer_agent_type, normalize_hook_payload, pinned};
use serde_json::{Map, Value};
use std::collections::VecDeque;

pub const IDLE_AFTER_MS: u64 = 6_000;

#[derive(Clone, Debug, PartialEq)]
pub struct PendingPermission {
    pub tool_name: String,
    pub tool_input: Value,
    pub description: String,
    pub timestamp: String,
}

impl PendingPermission {
    pub fn to_value(&self) -> Value {
        let mut m = Map::new();
        m.insert("tool_name".into(), Value::String(self.tool_name.clone()));
        m.insert("tool_input".into(), self.tool_input.clone());
        m.insert(
            "description".into(),
            Value::String(self.description.clone()),
        );
        m.insert("timestamp".into(), Value::String(self.timestamp.clone()));
        Value::Object(m)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PendingPlan {
    pub markdown: String,
    pub title: String,
    pub timestamp: String,
}

impl PendingPlan {
    pub fn to_value(&self) -> Value {
        let mut m = Map::new();
        m.insert("markdown".into(), Value::String(self.markdown.clone()));
        m.insert("title".into(), Value::String(self.title.clone()));
        m.insert("timestamp".into(), Value::String(self.timestamp.clone()));
        Value::Object(m)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct AgentSession {
    pub id: String,
    pub agent_type: String,
    pub status: String,
    pub name: String,
    pub cwd: String,
    pub started_at: String,
    pub last_event_at: String,
    pub pending_permission: Option<PendingPermission>,
    pub pending_question: Option<String>,
    pub pending_plan: Option<PendingPlan>,
    pub last_tool: Option<String>,
    pub remote_host: Option<String>,
    pub last_event_ms: i64,
    pub last_seq: u64,
    /// What the session is working on: the first line of its first prompt. Shown by the notch;
    /// not part of the HTTP session JSON, which keeps the original's shape.
    pub title: Option<String>,
}

/// Longest task title kept, in characters, including the ellipsis.
pub const TITLE_MAX_CHARS: usize = 80;

/// The task title a prompt gives: its first non-blank line, whitespace collapsed, cut to
/// `TITLE_MAX_CHARS`. Slash commands (`/compact`, `/clear`) name no task.
fn title_from_prompt(prompt: &str) -> Option<String> {
    let line = prompt.lines().map(str::trim).find(|l| !l.is_empty())?;
    if line.starts_with('/') {
        return None;
    }
    let collapsed = line.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= TITLE_MAX_CHARS {
        return Some(collapsed);
    }
    let cut: String = collapsed.chars().take(TITLE_MAX_CHARS - 1).collect();
    Some(format!("{}…", cut.trim_end()))
}

impl AgentSession {
    pub fn to_value(&self) -> Value {
        let mut m = Map::new();
        m.insert("id".into(), Value::String(self.id.clone()));
        m.insert("agent_type".into(), Value::String(self.agent_type.clone()));
        m.insert("status".into(), Value::String(self.status.clone()));
        m.insert("name".into(), Value::String(self.name.clone()));
        m.insert("cwd".into(), Value::String(self.cwd.clone()));
        m.insert("started_at".into(), Value::String(self.started_at.clone()));
        m.insert(
            "last_event_at".into(),
            Value::String(self.last_event_at.clone()),
        );
        m.insert(
            "pending_permission".into(),
            self.pending_permission
                .as_ref()
                .map_or(Value::Null, PendingPermission::to_value),
        );
        m.insert(
            "pending_question".into(),
            self.pending_question
                .clone()
                .map_or(Value::Null, Value::String),
        );
        m.insert(
            "pending_plan".into(),
            self.pending_plan
                .as_ref()
                .map_or(Value::Null, PendingPlan::to_value),
        );
        m.insert(
            "last_tool".into(),
            self.last_tool.clone().map_or(Value::Null, Value::String),
        );
        m.insert(
            "remote_host".into(),
            self.remote_host.clone().map_or(Value::Null, Value::String),
        );
        Value::Object(m)
    }
}

#[derive(Clone, Debug)]
struct HeldEntry {
    req_id: u64,
    perm: PendingPermission,
}

#[derive(Default)]
pub struct SessionManager {
    /// Insertion-ordered map simulated cleanly with Vec of entries (small N, preserves exact JS Map order).
    sessions: Vec<AgentSession>,
    display_index: Vec<(String, String)>,
    permission_queues: Vec<(String, VecDeque<HeldEntry>)>,
    next_req_id: u64,
    next_seq: u64,
}

fn now_ms_iso() -> (i64, String) {
    let ms = pinned::now_ms() as i64;
    (ms, format_iso_utc(ms))
}

pub fn format_iso_utc(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    let millis = ms.rem_euclid(1000);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let hour = rem / 3_600;
    let min = (rem % 3_600) / 60;
    let sec = rem % 60;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{min:02}:{sec:02}.{millis:03}Z")
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    (y + i64::from(m <= 2), m, d)
}

fn norm_cwd_str(cwd: &str) -> String {
    cwd.trim()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

fn last_segment(cwd: &str) -> Option<String> {
    cwd.split(['/', '\\'])
        .rfind(|s| !s.is_empty())
        .map(str::to_string)
}

fn str_field(v: &Value, key: &str) -> String {
    match v.get(key) {
        Some(Value::String(s)) => s.clone(),
        _ => String::new(),
    }
}

fn opt_str_field(v: &Value, key: &str) -> Option<String> {
    match v.get(key) {
        Some(Value::String(s)) if !s.is_empty() => Some(s.clone()),
        _ => None,
    }
}

pub fn is_noise_idle_message(msg: &str, ntype: &str) -> bool {
    let t = ntype.to_lowercase().replace(['-', '_'], "");
    if matches!(
        t.as_str(),
        "idleprompt" | "idle" | "agentidle" | "turncomplete" | "complete"
    ) {
        return true;
    }
    let m = msg.to_lowercase();
    let trimmed = m.trim();
    if trimmed.is_empty() {
        return true;
    }
    const NOISE: &[&str] = &[
        "waiting for your input",
        "awaiting your input",
        "waiting for input",
        "needs your input",
        "need your input",
        "needs your attention",
        "ready for your",
        "your input...",
        "awaiting input",
        "idle",
        "turn complete",
        "task complete",
        "finished",
    ];
    NOISE.iter().any(|n| trimmed.contains(n))
}

pub fn describe_tool_input(tool_input: &Value) -> String {
    let Some(obj) = tool_input.as_object() else {
        return String::new();
    };
    for key in [
        "command",
        "file_path",
        "notebook_path",
        "path",
        "pattern",
        "url",
    ] {
        if let Some(val) = obj.get(key)
            && !val.is_null()
        {
            match val {
                Value::String(s) if !s.is_empty() => return s.clone(),
                Value::String(_) => {}
                other => return other.to_string(),
            }
        }
    }
    serde_json::to_string(tool_input).unwrap_or_default()
}

fn gen_uuid() -> String {
    let a = pinned::next_u32();
    let b = pinned::next_u32();
    let c = pinned::next_u32();
    let d = pinned::next_u32();
    format!(
        "{:08x}-{:04x}-4{:03x}-{:04x}-{:04x}{:08x}",
        a,
        b >> 16,
        b & 0x0fff,
        (c >> 16) & 0x3fff | 0x8000,
        c & 0xffff,
        d
    )
}

impl SessionManager {
    pub fn new() -> Self {
        Self::default()
    }

    fn set_display_index(&mut self, key: String, id: String) {
        if let Some((_, existing)) = self.display_index.iter_mut().find(|(k, _)| k == &key) {
            *existing = id;
        } else {
            self.display_index.push((key, id));
        }
    }

    fn get_display_index(&self, key: &str) -> Option<&str> {
        self.display_index
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    fn session_idx(&self, id: &str) -> Option<usize> {
        self.sessions.iter().position(|s| s.id == id)
    }

    fn queue_len(&self, id: &str) -> usize {
        self.permission_queues
            .iter()
            .find(|(k, _)| k == id)
            .map_or(0, |(_, q)| q.len())
    }

    fn queue_mut(&mut self, id: &str) -> &mut VecDeque<HeldEntry> {
        if let Some(pos) = self.permission_queues.iter().position(|(k, _)| k == id) {
            return &mut self.permission_queues[pos].1;
        }
        self.permission_queues
            .push((id.to_string(), VecDeque::new()));
        let last = self.permission_queues.len() - 1;
        &mut self.permission_queues[last].1
    }

    fn get_or_create_idx(&mut self, payload: &Value) -> usize {
        let agent_type = infer_agent_type(payload.clone())
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_else(|| "unknown".into());
        let cwd = str_field(payload, "cwd");
        let remote = opt_str_field(payload, "remote_host");
        let key = display_key(
            Value::String(agent_type.clone()),
            Value::String(cwd.clone()),
            remote.clone().map_or(Value::Null, Value::String),
        )
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default();

        if let Some(existing_id) = self.get_display_index(&key).map(str::to_string)
            && let Some(idx) = self.session_idx(&existing_id)
        {
            return idx;
        }

        let raw_id = str_field(payload, "session_id");
        if !raw_id.is_empty()
            && let Some(idx) = self.session_idx(&raw_id)
        {
            let sid = self.sessions[idx].id.clone();
            self.set_display_index(key, sid);
            return idx;
        }

        if agent_type != "unknown" {
            let single_product =
                matches!(agent_type.as_str(), "grok-build" | "claude-code" | "codex");
            for idx in 0..self.sessions.len() {
                if self.sessions[idx].agent_type != agent_type
                    || self.sessions[idx].status == "disconnected"
                {
                    continue;
                }
                let same_folder = cwd.is_empty()
                    || self.sessions[idx].cwd.is_empty()
                    || norm_cwd_str(&self.sessions[idx].cwd) == norm_cwd_str(&cwd);
                if same_folder || (single_product && cwd.is_empty()) {
                    let sid = self.sessions[idx].id.clone();
                    if !cwd.is_empty() && self.sessions[idx].cwd.is_empty() {
                        self.sessions[idx].cwd = cwd;
                    }
                    self.set_display_index(key, sid);
                    return idx;
                }
            }
        }

        let name = last_segment(&cwd).unwrap_or_else(|| {
            if agent_type.is_empty() {
                "Agent".into()
            } else {
                agent_type.clone()
            }
        });
        let id = if raw_id.is_empty() {
            gen_uuid()
        } else {
            raw_id
        };
        let (ms, iso) = now_ms_iso();
        self.next_seq += 1;
        let seq = self.next_seq;
        self.sessions.push(AgentSession {
            id: id.clone(),
            agent_type,
            status: "idle".into(),
            name,
            cwd,
            started_at: iso.clone(),
            last_event_at: iso,
            pending_permission: None,
            pending_question: None,
            pending_plan: None,
            last_tool: None,
            remote_host: remote,
            last_event_ms: ms,
            last_seq: seq,
            title: None,
        });
        self.set_display_index(key, id);
        self.sessions.len() - 1
    }

    /// Handle an incoming hook payload and return `(session, schedule_idle)`.
    pub fn handle_event(&mut self, raw_payload: Value) -> (AgentSession, bool) {
        let mut payload = normalize_hook_payload(raw_payload.clone())
            .unwrap_or_else(|_| Value::Object(Map::new()));
        if !payload
            .get("agent_type")
            .is_some_and(|v| !v.is_null() && v != "")
            && (raw_payload.get("sessionId").is_some_and(|v| !v.is_null())
                || raw_payload
                    .get("workspaceRoot")
                    .is_some_and(|v| !v.is_null()))
            && let Some(m) = payload.as_object_mut()
        {
            m.insert("agent_type".into(), Value::String("grok-build".into()));
        }

        let event_name =
            opt_str_field(&payload, "hook_event_name").unwrap_or_else(|| "Unknown".into());
        let idx = self.get_or_create_idx(&payload);
        let sid = self.sessions[idx].id.clone();

        let inferred = infer_agent_type(payload.clone())
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_else(|| "unknown".into());
        if !inferred.is_empty() && inferred != "unknown" {
            self.sessions[idx].agent_type = inferred;
        }
        let p_cwd = str_field(&payload, "cwd");
        if !p_cwd.is_empty() {
            if let Some(seg) = last_segment(&p_cwd) {
                self.sessions[idx].name = seg;
            }
            self.sessions[idx].cwd = p_cwd;
        }
        if let Some(rh) = opt_str_field(&payload, "remote_host") {
            self.sessions[idx].remote_host = Some(rh);
        }

        let key = display_key(
            Value::String(self.sessions[idx].agent_type.clone()),
            Value::String(self.sessions[idx].cwd.clone()),
            self.sessions[idx]
                .remote_host
                .clone()
                .map_or(Value::Null, Value::String),
        )
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default();
        self.set_display_index(key, sid.clone());

        let (ms, iso) = now_ms_iso();
        self.next_seq += 1;
        self.sessions[idx].last_event_at = iso.clone();
        self.sessions[idx].last_event_ms = ms;
        self.sessions[idx].last_seq = self.next_seq;

        let mut want_idle = false;
        match event_name.as_str() {
            "SessionStart" => {
                self.sessions[idx].status = "idle".into();
                self.sessions[idx].last_tool = None;
                self.sessions[idx].title = None;
            }
            "UserPromptSubmit" => {
                self.sessions[idx].status = "thinking".into();
                self.sessions[idx].last_tool = Some("prompt".into());
                self.sessions[idx].pending_question = None;
                if self.sessions[idx].title.is_none() {
                    self.sessions[idx].title = opt_str_field(&payload, "prompt")
                        .as_deref()
                        .and_then(title_from_prompt);
                }
                want_idle = true;
            }
            "PreToolUse" => {
                let tn = opt_str_field(&payload, "tool_name").unwrap_or_else(|| "tool".into());
                self.sessions[idx].last_tool = Some(tn);
                self.sessions[idx].pending_question = None;
                if self.sessions[idx].pending_permission.is_none() {
                    self.sessions[idx].status = "thinking".into();
                }
            }
            "PostToolUse" | "PostToolUseFailure" => {
                self.sessions[idx].status = "thinking".into();
                if let Some(tn) = opt_str_field(&payload, "tool_name") {
                    self.sessions[idx].last_tool = Some(tn);
                }
                self.sessions[idx].pending_question = None;
                want_idle = true;
            }
            "PermissionRequest" => {
                self.sessions[idx].status = "waiting".into();
                if self.queue_len(&sid) == 0 {
                    let ti = payload
                        .get("tool_input")
                        .filter(|v| !v.is_null())
                        .cloned()
                        .unwrap_or_else(|| Value::Object(Map::new()));
                    let desc = opt_str_field(&payload, "message")
                        .unwrap_or_else(|| describe_tool_input(&ti));
                    self.sessions[idx].pending_permission = Some(PendingPermission {
                        tool_name: str_field(&payload, "tool_name"),
                        tool_input: ti,
                        description: desc,
                        timestamp: iso,
                    });
                }
            }
            "Notification" => {
                let ntype = str_field(&payload, "notification_type");
                let msg = opt_str_field(&payload, "message")
                    .or_else(|| opt_str_field(&payload, "title"))
                    .unwrap_or_default();
                let nnorm = ntype.to_lowercase();
                if nnorm == "permission_prompt" || nnorm == "permission" {
                    self.sessions[idx].status = "waiting".into();
                    self.sessions[idx].pending_permission = Some(PendingPermission {
                        tool_name: opt_str_field(&payload, "title")
                            .unwrap_or_else(|| "Permission".into()),
                        tool_input: Value::Object(Map::new()),
                        description: msg,
                        timestamp: iso,
                    });
                } else if is_noise_idle_message(&msg, &ntype) || nnorm.contains("idle") {
                    self.sessions[idx].status = "idle".into();
                    self.sessions[idx].pending_question = None;
                    self.sessions[idx].last_tool = None;
                } else if matches!(
                    nnorm.as_str(),
                    "elicitation_dialog" | "elicitation" | "ask_user"
                ) {
                    if !is_noise_idle_message(&msg, &ntype) {
                        self.sessions[idx].status = "waiting".into();
                        self.sessions[idx].pending_question = Some(if msg.is_empty() {
                            "Agent needs a response".into()
                        } else {
                            msg
                        });
                    } else {
                        self.sessions[idx].status = "idle".into();
                        self.sessions[idx].pending_question = None;
                        self.sessions[idx].last_tool = None;
                    }
                }
            }
            "Question" | "AskUser" => {
                let msg = str_field(&payload, "message");
                if is_noise_idle_message(&msg, "question") {
                    self.sessions[idx].status = "idle".into();
                    self.sessions[idx].pending_question = None;
                    self.sessions[idx].last_tool = None;
                } else {
                    self.sessions[idx].status = "waiting".into();
                    self.sessions[idx].pending_question = Some(if msg.is_empty() {
                        "Agent needs a response".into()
                    } else {
                        msg
                    });
                }
            }
            "SubagentStart" => {
                self.sessions[idx].status = "thinking".into();
                self.sessions[idx].last_tool = Some("subagent".into());
            }
            "SubagentStop" => {
                self.sessions[idx].status = "thinking".into();
                self.sessions[idx].last_tool = Some("subagent done".into());
                want_idle = true;
            }
            "Stop" | "StopFailure" => {
                self.sessions[idx].status = "idle".into();
                if self.queue_len(&sid) > 0 {
                    self.refresh_permission(&sid);
                } else {
                    self.sessions[idx].pending_permission = None;
                    self.sessions[idx].pending_question = None;
                    self.sessions[idx].last_tool = None;
                }
            }
            "SessionEnd" => {
                self.sessions[idx].status = "disconnected".into();
                self.sessions[idx].last_tool = None;
            }
            "Plan" | "ExitPlanMode" | "plan_submit" | "PlanSubmit" | "ShowPlan" => {
                let text = opt_str_field(&payload, "plan")
                    .or_else(|| opt_str_field(&payload, "message"))
                    .or_else(|| {
                        payload
                            .get("tool_input")
                            .and_then(|v| opt_str_field(v, "plan"))
                    })
                    .or_else(|| {
                        payload
                            .get("toolInput")
                            .and_then(|v| opt_str_field(v, "plan"))
                    })
                    .unwrap_or_default();
                if text.trim().len() > 8 {
                    self.sessions[idx].status = "waiting".into();
                    self.sessions[idx].pending_plan = Some(PendingPlan {
                        markdown: text,
                        title: opt_str_field(&payload, "title")
                            .unwrap_or_else(|| "Plan review".into()),
                        timestamp: iso,
                    });
                }
            }
            _ => {
                let tool = str_field(&payload, "tool_name").to_lowercase();
                let has_body = payload.get("tool_input").is_some_and(|v| !v.is_null())
                    || payload.get("message").is_some_and(|v| !v.is_null());
                if (tool.contains("plan") || tool == "exitplanmode") && has_body {
                    let text = payload
                        .get("tool_input")
                        .and_then(|v| opt_str_field(v, "plan"))
                        .or_else(|| opt_str_field(&payload, "message"))
                        .unwrap_or_else(|| {
                            serde_json::to_string_pretty(
                                payload
                                    .get("tool_input")
                                    .unwrap_or(&Value::Object(Map::new())),
                            )
                            .unwrap_or_default()
                        });
                    if text.len() > 40 {
                        self.sessions[idx].status = "waiting".into();
                        self.sessions[idx].pending_plan = Some(PendingPlan {
                            markdown: text,
                            title: opt_str_field(&payload, "tool_name")
                                .unwrap_or_else(|| "Plan".into()),
                            timestamp: iso,
                        });
                    }
                }
            }
        }
        (self.sessions[idx].clone(), want_idle)
    }

    pub fn get_sessions(&self) -> Vec<AgentSession> {
        let mut by_key: Vec<(String, AgentSession)> = Vec::new();
        for s in &self.sessions {
            if s.status == "disconnected" {
                continue;
            }
            let key = display_key(
                Value::String(s.agent_type.clone()),
                Value::String(s.cwd.clone()),
                s.remote_host.clone().map_or(Value::Null, Value::String),
            )
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_default();
            if let Some((_, prev)) = by_key.iter_mut().find(|(k, _)| k == &key) {
                if (s.last_event_ms, s.last_seq) > (prev.last_event_ms, prev.last_seq) {
                    *prev = s.clone();
                }
            } else {
                by_key.push((key, s.clone()));
            }
        }
        let mut out: Vec<AgentSession> = by_key.into_iter().map(|(_, s)| s).collect();
        out.sort_by_key(|a| std::cmp::Reverse((a.last_event_ms, a.last_seq)));
        out
    }

    pub fn find_session(&self, session_id: &str) -> Option<AgentSession> {
        self.sessions
            .iter()
            .find(|s| s.id == session_id && s.status != "disconnected")
            .cloned()
    }

    pub fn enqueue_permission(&mut self, mut payload: Value) -> (AgentSession, u64) {
        if let Some(m) = payload.as_object_mut() {
            m.insert(
                "hook_event_name".into(),
                Value::String("PermissionRequest".into()),
            );
        }
        let (session, _) = self.handle_event(payload.clone());
        let p = normalize_hook_payload(payload).unwrap_or_else(|_| Value::Object(Map::new()));
        let ti = p
            .get("tool_input")
            .filter(|v| !v.is_null())
            .cloned()
            .unwrap_or_else(|| Value::Object(Map::new()));
        let perm = PendingPermission {
            tool_name: str_field(&p, "tool_name"),
            tool_input: ti.clone(),
            description: opt_str_field(&p, "message").unwrap_or_else(|| describe_tool_input(&ti)),
            timestamp: format_iso_utc(pinned::now_ms() as i64),
        };
        self.next_req_id += 1;
        let req_id = self.next_req_id;
        self.queue_mut(&session.id)
            .push_back(HeldEntry { req_id, perm });
        self.refresh_permission(&session.id);
        let updated = self.find_session(&session.id).unwrap_or(session);
        (updated, req_id)
    }

    pub fn settle_request(&mut self, session_id: &str, req_id: u64) -> bool {
        let mut removed = false;
        if let Some((_, q)) = self
            .permission_queues
            .iter_mut()
            .find(|(k, _)| k == session_id)
            && let Some(pos) = q.iter().position(|e| e.req_id == req_id)
        {
            q.remove(pos);
            removed = true;
        }
        if removed {
            self.refresh_permission(session_id);
        }
        removed
    }

    pub fn pop_head_permission(&mut self, session_id: &str) -> Option<u64> {
        let req_id = self
            .permission_queues
            .iter_mut()
            .find(|(k, _)| k == session_id)
            .and_then(|(_, q)| q.pop_front().map(|e| e.req_id));
        if req_id.is_some() {
            self.refresh_permission(session_id);
        } else if let Some(idx) = self.session_idx(session_id) {
            self.sessions[idx].pending_permission = None;
            self.sessions[idx].status = "thinking".into();
        }
        req_id
    }

    pub fn refresh_permission(&mut self, session_id: &str) {
        let Some(idx) = self.session_idx(session_id) else {
            return;
        };
        let head = self
            .permission_queues
            .iter()
            .find(|(k, _)| k == session_id)
            .and_then(|(_, q)| q.front().map(|e| e.perm.clone()));
        if let Some(perm) = head {
            self.sessions[idx].pending_permission = Some(perm);
            self.sessions[idx].status = "waiting".into();
            return;
        }
        self.sessions[idx].pending_permission = None;
        if self.sessions[idx].status == "waiting"
            && self.sessions[idx].pending_question.is_none()
            && self.sessions[idx].pending_plan.is_none()
        {
            self.sessions[idx].status = "thinking".into();
        }
    }

    pub fn mark_idle_if_thinking(&mut self, session_id: &str) -> Option<AgentSession> {
        let idx = self.session_idx(session_id)?;
        let s = &mut self.sessions[idx];
        if s.status == "thinking"
            && s.pending_permission.is_none()
            && s.pending_question.is_none()
            && s.pending_plan.is_none()
        {
            s.status = "idle".into();
            s.last_tool = None;
            let (ms, iso) = now_ms_iso();
            self.next_seq += 1;
            let seq = self.next_seq;
            let s = &mut self.sessions[idx];
            s.last_event_at = iso;
            s.last_event_ms = ms;
            s.last_seq = seq;
            return Some(s.clone());
        }
        None
    }

    pub fn clear_all(&mut self) {
        self.sessions.clear();
        self.display_index.clear();
        self.permission_queues.clear();
    }

    pub fn remove_session(&mut self, session_id: &str) -> bool {
        let before = self.sessions.len();
        self.sessions.retain(|s| s.id != session_id);
        self.display_index.retain(|(_, sid)| sid != session_id);
        self.permission_queues.retain(|(sid, _)| sid != session_id);
        self.sessions.len() != before
    }

    pub fn clear_plan(&mut self, session_id: &str) -> Option<AgentSession> {
        let idx = self.session_idx(session_id)?;
        let s = &mut self.sessions[idx];
        s.pending_plan = None;
        if s.pending_permission.is_none() && s.pending_question.is_none() && s.status == "waiting" {
            s.status = "thinking".into();
        }
        Some(s.clone())
    }

    pub fn clear_question(&mut self, session_id: &str) -> Option<AgentSession> {
        let idx = self.session_idx(session_id)?;
        let s = &mut self.sessions[idx];
        s.pending_question = None;
        if s.pending_permission.is_none() && s.pending_plan.is_none() && s.status == "waiting" {
            s.status = "thinking".into();
        }
        Some(s.clone())
    }

    pub fn mark_reply_sent(&mut self, session_id: &str) -> Option<AgentSession> {
        let idx = self.session_idx(session_id)?;
        let (ms, iso) = now_ms_iso();
        self.next_seq += 1;
        let seq = self.next_seq;
        let s = &mut self.sessions[idx];
        s.pending_question = None;
        s.pending_plan = None;
        if s.pending_permission.is_none() {
            s.status = "thinking".into();
        }
        s.last_tool = Some("reply sent".into());
        s.last_event_at = iso;
        s.last_event_ms = ms;
        s.last_seq = seq;
        Some(s.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn call_ev(cmd: &str) -> Value {
        json!({
            "hook_event_name": "PreToolUse",
            "session_id": "claude-1",
            "cwd": "C:\\work\\app",
            "agent_type": "claude-code",
            "tool_name": "Bash",
            "tool_input": { "command": cmd }
        })
    }

    #[test]
    fn fifo_permission_queue_and_parallel_activity_preserve_card() {
        let mut sm = SessionManager::new();
        let (s1, req1) = sm.enqueue_permission(call_ev("npm test"));
        let (_, req2) = sm.enqueue_permission(call_ev("npm run build"));
        // Parallel activity PreToolUse must not erase pending_permission
        sm.handle_event(call_ev("npm test"));
        let card = sm.find_session(&s1.id).unwrap();
        assert_eq!(card.status, "waiting");
        assert_eq!(
            card.pending_permission.as_ref().unwrap().description,
            "npm test"
        );

        assert_eq!(sm.pop_head_permission(&s1.id), Some(req1));
        let next = sm.find_session(&s1.id).unwrap();
        assert_eq!(
            next.pending_permission.as_ref().unwrap().description,
            "npm run build"
        );

        assert!(sm.settle_request(&s1.id, req2));
        let done = sm.find_session(&s1.id).unwrap();
        assert!(done.pending_permission.is_none());
        assert_eq!(done.status, "thinking");
    }

    fn prompt_ev(prompt: &str) -> Value {
        json!({
            "hook_event_name": "UserPromptSubmit",
            "session_id": "c1",
            "cwd": "C:\\work\\api",
            "agent_type": "claude-code",
            "prompt": prompt
        })
    }

    #[test]
    fn first_prompt_becomes_the_task_title() {
        let mut sm = SessionManager::new();
        let (s, _) = sm.handle_event(prompt_ev(
            "  Rate limit the login endpoint\nUse a token bucket.",
        ));
        assert_eq!(s.title.as_deref(), Some("Rate limit the login endpoint"));

        let (s, _) = sm.handle_event(prompt_ev("also add tests"));
        assert_eq!(
            s.title.as_deref(),
            Some("Rate limit the login endpoint"),
            "a follow-up prompt must not rename the task"
        );
    }

    #[test]
    fn slash_commands_and_blank_prompts_do_not_become_titles() {
        let mut sm = SessionManager::new();
        let (s, _) = sm.handle_event(prompt_ev("/compact"));
        assert_eq!(s.title, None);
        let (s, _) = sm.handle_event(prompt_ev("   \n  "));
        assert_eq!(s.title, None);
        let (s, _) = sm.handle_event(prompt_ev("Fix the flaky upload test"));
        assert_eq!(s.title.as_deref(), Some("Fix the flaky upload test"));
    }

    #[test]
    fn a_new_session_in_the_same_folder_starts_a_new_title() {
        let mut sm = SessionManager::new();
        sm.handle_event(prompt_ev("Old task"));
        let (s, _) = sm.handle_event(json!({"hook_event_name": "SessionStart", "session_id": "c1", "cwd": "C:\\work\\api", "agent_type": "claude-code"}));
        assert_eq!(s.title, None);
        let (s, _) = sm.handle_event(prompt_ev("New task"));
        assert_eq!(s.title.as_deref(), Some("New task"));
    }

    #[test]
    fn long_titles_are_cut_with_an_ellipsis() {
        let mut sm = SessionManager::new();
        let long = "word ".repeat(60);
        let (s, _) = sm.handle_event(prompt_ev(&long));
        let title = s.title.expect("title");
        assert!(title.chars().count() <= TITLE_MAX_CHARS, "{title}");
        assert!(title.ends_with('…'));
    }

    #[test]
    fn the_task_title_stays_out_of_the_http_session_json() {
        let mut sm = SessionManager::new();
        let (s, _) = sm.handle_event(prompt_ev("Secret plan"));
        assert!(s.to_value().get("title").is_none());
    }

    #[test]
    fn find_session_is_exact_and_excludes_disconnected() {
        let mut sm = SessionManager::new();
        sm.handle_event(json!({"hook_event_name": "SessionStart", "session_id": "c1", "cwd": "C:\\a", "agent_type": "claude-code"}));
        assert!(sm.find_session("missing").is_none());
        assert_eq!(sm.find_session("c1").unwrap().id, "c1");
        sm.handle_event(json!({"hook_event_name": "SessionEnd", "session_id": "c1"}));
        assert!(sm.find_session("c1").is_none());
        assert!(sm.get_sessions().is_empty());
    }
}
