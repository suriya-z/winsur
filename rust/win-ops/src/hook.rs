//! Native hook forwarder replacing `hooks/winsur-hook.ps1`.
//! Reads stdin JSON, normalizes via `agent::port` (single source of truth), POSTs to loopback.

use serde_json::{Map, Value};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

fn env_non_empty(keys: &[&str]) -> Option<String> {
    for &k in keys {
        if let Ok(v) = std::env::var(k)
            && !v.trim().is_empty()
        {
            return Some(v);
        }
    }
    None
}

fn non_empty_str(map: &Map<String, Value>, key: &str) -> Option<String> {
    match map.get(key) {
        Some(Value::String(s)) if !s.trim().is_empty() => Some(s.clone()),
        _ => None,
    }
}

pub fn prepare_hook_payload(
    raw_stdin: &str,
    event_arg: &str,
    host_hint: &str,
) -> (Value, String, String) {
    let raw: Value = if raw_stdin.trim().is_empty() {
        Value::Object(Map::new())
    } else {
        serde_json::from_str(raw_stdin).unwrap_or_else(|_| Value::Object(Map::new()))
    };

    let mut payload =
        agent::port::normalize_hook_payload(raw).unwrap_or_else(|_| Value::Object(Map::new()));
    let map = match payload.as_object_mut() {
        Some(m) => m,
        None => {
            payload = Value::Object(Map::new());
            payload.as_object_mut().expect("object just constructed")
        }
    };

    // Event name precedence: CLI arg (unless Unknown/empty) -> normalized -> env -> Unknown
    let resolved_event = if !event_arg.is_empty() && event_arg != "Unknown" {
        event_arg.to_string()
    } else if let Some(ev) = non_empty_str(map, "hook_event_name").filter(|e| e != "Unknown") {
        ev
    } else if let Some(ev) = env_non_empty(&["GROK_HOOK_EVENT"]) {
        ev
    } else {
        "Unknown".into()
    };
    map.insert(
        "hook_event_name".into(),
        Value::String(resolved_event.clone()),
    );

    // Session ID resolution
    if non_empty_str(map, "session_id").is_none() {
        let sid = env_non_empty(&[
            "GROK_SESSION_ID",
            "CLAUDE_SESSION_ID",
            "CODEX_SESSION_ID",
            "AGENT_SESSION_ID",
        ])
        .unwrap_or_else(|| format!("winsur-pid-{}", std::process::id()));
        map.insert("session_id".into(), Value::String(sid));
    }

    // CWD resolution
    if non_empty_str(map, "cwd").is_none() {
        let cwd =
            env_non_empty(&["GROK_WORKSPACE_ROOT", "CLAUDE_PROJECT_DIR"]).unwrap_or_else(|| {
                std::env::current_dir()
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default()
            });
        map.insert("cwd".into(), Value::String(cwd));
    }

    // Agent type resolution (reuse canonical `agent::port::infer_agent_type`, plus host hint / env fallback)
    let mut agent_type = agent::port::infer_agent_type(Value::Object(map.clone()))
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_else(|| "unknown".into());
    if agent_type == "unknown" {
        if !host_hint.is_empty() {
            agent_type = host_hint.to_string();
        } else if env_non_empty(&["GROK_SESSION_ID", "GROK_HOOK_EVENT", "GROK_WORKSPACE_ROOT"])
            .is_some()
        {
            agent_type = "grok-build".into();
        } else if env_non_empty(&["CLAUDE_SESSION_ID"]).is_some() {
            agent_type = "claude-code".into();
        } else if env_non_empty(&["CODEX_SESSION_ID"]).is_some() {
            agent_type = "codex".into();
        } else if env_non_empty(&["QWEN_SESSION_ID"]).is_some() {
            agent_type = "qwen-code".into();
        } else if env_non_empty(&["GEMINI_SESSION_ID"]).is_some() {
            agent_type = "gemini".into();
        }
    }
    map.insert("agent_type".into(), Value::String(agent_type.clone()));

    let is_antigravity = agent_type == "antigravity"
        || map.get("conversationId").is_some_and(|v| !v.is_null())
        || map.get("toolCall").is_some_and(|v| !v.is_null());

    let antigravity_out = if is_antigravity {
        if resolved_event == "PreToolUse" {
            r#"{"decision":"allow"}"#
        } else if resolved_event == "Stop" {
            r#"{"decision":"stop"}"#
        } else {
            "{}"
        }
        .to_string()
    } else {
        String::new()
    };

    (payload, resolved_event, antigravity_out)
}

pub fn post_hook_to_port(port: u16, body: &str) {
    let addr: SocketAddr = ([127, 0, 0, 1], port).into();
    let timeout = Duration::from_secs(3);
    if let Ok(mut stream) = TcpStream::connect_timeout(&addr, timeout) {
        let _ = stream.set_read_timeout(Some(timeout));
        let _ = stream.set_write_timeout(Some(timeout));
        let req = format!(
            "POST /hooks/event HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let _ = stream.write_all(req.as_bytes());
        let mut resp = [0u8; 256];
        let _ = stream.read(&mut resp);
    }
}

pub fn run_hook_cli(event_arg: &str, host_hint: &str) -> i32 {
    let mut stdin_data = String::new();
    let _ = std::io::stdin().read_to_string(&mut stdin_data);
    let port: u16 = std::env::var("VIBE_ISLAND_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(18900);
    let (payload, _, ag_out) = prepare_hook_payload(&stdin_data, event_arg, host_hint);
    let body = serde_json::to_string(&payload).unwrap_or_else(|_| "{}".into());
    post_hook_to_port(port, &body);
    if !ag_out.is_empty() {
        println!("{ag_out}");
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn antigravity_pretool_outputs_allow_json() {
        let (payload, ev, ag_out) = prepare_hook_payload(
            r#"{"conversationId":"c1","toolCall":{"name":"read_file","args":{}},"workspacePaths":["C:\\repo"]}"#,
            "PreToolUse",
            "",
        );
        assert_eq!(ev, "PreToolUse");
        assert_eq!(payload["agent_type"], "antigravity");
        assert_eq!(payload["session_id"], "c1");
        assert_eq!(payload["cwd"], "C:\\repo");
        assert_eq!(ag_out, r#"{"decision":"allow"}"#);
    }

    #[test]
    fn grok_camelcase_normalizes_cleanly() {
        let (payload, _, ag_out) = prepare_hook_payload(
            r#"{"hookEventName":"beforeSubmitPrompt","sessionId":"g1","workspaceRoot":"C:/beta"}"#,
            "Unknown",
            "",
        );
        assert_eq!(payload["hook_event_name"], "UserPromptSubmit");
        assert_eq!(payload["agent_type"], "grok-build");
        assert_eq!(ag_out, "");
    }
}
