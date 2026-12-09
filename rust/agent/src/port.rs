//! The Rust port of `electron/agent.cjs`.

#![forbid(unsafe_code)]

mod pinned;
pub mod session;
pub mod titles;

use crate::js;
use serde_json::{Map, Value};

fn is_nullish(v: &Value) -> bool {
    v.is_null() || js::is_undefined(v)
}

fn is_truthy(v: &Value) -> bool {
    if is_nullish(v) {
        return false;
    }
    if let Some(n) = js::as_number(v) {
        return n != 0.0 && !n.is_nan();
    }
    match v {
        Value::Bool(b) => *b,
        Value::String(s) => !s.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
        Value::Null | Value::Number(_) => false,
    }
}

fn js_to_string(v: &Value) -> String {
    if js::is_undefined(v) {
        return "undefined".into();
    }
    if let Some(n) = js::as_number(v) {
        return js::number_to_string(n);
    }
    match v {
        Value::Null => "null".into(),
        Value::Bool(b) => if *b { "true" } else { "false" }.into(),
        Value::String(s) => s.clone(),
        Value::Array(items) => items
            .iter()
            .map(|e| {
                if is_nullish(e) {
                    String::new()
                } else {
                    js_to_string(e)
                }
            })
            .collect::<Vec<_>>()
            .join(","),
        Value::Object(_) => "[object Object]".into(),
        Value::Number(_) => String::new(),
    }
}

fn or_empty_string(v: &Value) -> String {
    if is_truthy(v) {
        js_to_string(v)
    } else {
        String::new()
    }
}

fn prop<'a>(obj: &'a Value, key: &str) -> &'a Value {
    obj.as_object()
        .and_then(|m| m.get(key))
        .unwrap_or(&Value::Null)
}

fn prop_raw<'a>(obj: &'a Value, key: &str) -> Option<&'a Value> {
    obj.as_object().and_then(|m| m.get(key))
}

fn is_present(obj: &Value, key: &str) -> bool {
    prop_raw(obj, key).is_some_and(|v| !is_nullish(v))
}

fn norm_cwd(cwd: &Value) -> String {
    let s = or_empty_string(cwd);
    s.trim()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

const EVENT_ALIASES: &[(&str, &str)] = &[
    ("pre_tool_use", "PreToolUse"),
    ("post_tool_use", "PostToolUse"),
    ("post_tool_use_failure", "PostToolUseFailure"),
    ("pre_tool_call", "PreToolUse"),
    ("post_tool_call", "PostToolUse"),
    ("pre_llm_call", "UserPromptSubmit"),
    ("post_llm_call", "PostToolUse"),
    ("on_session_start", "SessionStart"),
    ("on_session_end", "SessionEnd"),
    ("on_session_finalize", "Stop"),
    ("on_stream_end", "Stop"),
    ("session_start", "SessionStart"),
    ("session_end", "SessionEnd"),
    ("user_prompt_submit", "UserPromptSubmit"),
    ("stop", "Stop"),
    ("stop_failure", "StopFailure"),
    ("notification", "Notification"),
    ("subagent_start", "SubagentStart"),
    ("subagent_stop", "SubagentStop"),
    ("subagent_end", "SubagentStop"),
    ("pre_compact", "PreCompact"),
    ("post_compact", "PostCompact"),
    ("permission_denied", "PermissionDenied"),
    ("sessionStart", "SessionStart"),
    ("sessionEnd", "SessionEnd"),
    ("preToolUse", "PreToolUse"),
    ("postToolUse", "PostToolUse"),
    ("postToolUseFailure", "PostToolUseFailure"),
    ("beforeSubmitPrompt", "UserPromptSubmit"),
    ("subagentStart", "SubagentStart"),
    ("subagentStop", "SubagentStop"),
    ("preCompact", "PreCompact"),
];

const AGENT_MAP: &[(&str, &str)] = &[
    ("grok-build", "grok-build"),
    ("grok", "grok-build"),
    ("claude-code", "claude-code"),
    ("claude", "claude-code"),
    ("codex", "codex"),
    ("codex-cli", "codex"),
    ("cursor", "cursor"),
    ("antigravity", "antigravity"),
    ("claude-desktop", "claude-desktop"),
    ("opencode", "opencode"),
    ("qwen-code", "qwen-code"),
    ("qwen", "qwen-code"),
    ("code-buddy", "code-buddy"),
    ("codebuddy", "code-buddy"),
    ("windsurf", "windsurf"),
    ("gemini", "gemini"),
    ("gemini-cli", "gemini"),
    ("zcode", "zcode"),
    ("trae", "trae"),
    ("mimocode", "mimocode"),
    ("droid", "droid"),
    ("qoder", "qoder"),
    ("kimi", "kimi"),
    ("deepseek", "deepseek"),
    ("mistral", "mistral"),
    ("copilot", "copilot"),
    ("github-copilot", "copilot"),
    ("workbuddy", "workbuddy"),
    ("kiro", "kiro"),
    ("hermes", "hermes"),
    ("amp", "amp"),
    ("pi-agent", "pi-agent"),
    ("pi", "pi-agent"),
    ("oh-my-pi", "oh-my-pi"),
    ("gajae", "gajae"),
];

const PATH_CHECKS: &[(&str, &str)] = &[
    (".grok", "grok-build"),
    ("grok", "grok-build"),
    (".claude", "claude-code"),
    ("claude", "claude-code"),
    (".codex", "codex"),
    ("codex", "codex"),
    (".cursor", "cursor"),
    ("antigravity", "antigravity"),
    ("opencode", "opencode"),
    ("qwen", "qwen-code"),
    ("codebuddy", "code-buddy"),
    ("windsurf", "windsurf"),
    ("gemini", "gemini"),
    ("zcode", "zcode"),
    ("trae", "trae"),
    ("kimi", "kimi"),
    ("deepseek", "deepseek"),
    ("mistral", "mistral"),
    ("hermes", "hermes"),
    ("copilot", "copilot"),
    ("kiro", "kiro"),
];

/// Port of `inferAgentType` (`electron/agent.cjs:121`).
pub fn infer_agent_type(payload: Value) -> Result<Value, String> {
    if is_nullish(&payload) {
        return Err("TypeError: Cannot read properties of null (reading 'agent_type')".into());
    }
    let at = or_empty_string(prop(&payload, "agent_type"))
        .to_lowercase()
        .replace('_', "-");
    if let Some(&(_, mapped)) = AGENT_MAP.iter().find(|&&(k, _)| k == at) {
        return Ok(Value::String(mapped.into()));
    }
    if is_present(&payload, "conversationId")
        || is_present(&payload, "toolCall")
        || is_present(&payload, "artifactDirectoryPath")
    {
        return Ok(Value::String("antigravity".into()));
    }
    if is_present(&payload, "delivery_id") && is_present(&payload, "profile") {
        return Ok(Value::String("hermes".into()));
    }

    let tp_src = match prop_raw(&payload, "transcript_path") {
        Some(v) if is_truthy(v) => v,
        _ => prop(&payload, "cwd"),
    };
    let tpath = or_empty_string(tp_src).to_lowercase();
    if let Some(&(_, id)) = PATH_CHECKS
        .iter()
        .find(|&&(needle, _)| tpath.contains(needle))
    {
        return Ok(Value::String(id.into()));
    }

    if is_present(&payload, "permission_mode") && !is_present(&payload, "workspaceRoot") {
        return Ok(Value::String("claude-code".into()));
    }

    let model_src = match prop_raw(&payload, "model") {
        Some(v) if is_truthy(v) => v,
        _ => prop(&payload, "modelName"),
    };
    let model = or_empty_string(model_src).to_lowercase();
    for (needle, id) in [
        ("grok", "grok-build"),
        ("claude", "claude-code"),
        ("gpt", "codex"),
        ("codex", "codex"),
        ("gemini", "gemini"),
        ("qwen", "qwen-code"),
    ] {
        if model.contains(needle) {
            return Ok(Value::String(id.into()));
        }
    }

    if is_present(&payload, "sessionId") || is_present(&payload, "workspaceRoot") {
        return Ok(Value::String("grok-build".into()));
    }
    Ok(Value::String("unknown".into()))
}

fn copy_if_missing(p: &mut Map<String, Value>, dst: &str, src: &str) {
    let missing = p.get(dst).is_none_or(is_nullish);
    if missing && let Some(val) = p.get(src).filter(|v| !is_nullish(v)).cloned() {
        p.insert(dst.into(), val);
    }
}

/// Port of `normalizeHookPayload` (`electron/agent.cjs:92`).
pub fn normalize_hook_payload(raw: Value) -> Result<Value, String> {
    let mut p = match &raw {
        Value::Object(m) if !js::is_undefined(&raw) && js::as_number(&raw).is_none() => m.clone(),
        Value::Array(arr) => arr
            .iter()
            .enumerate()
            .map(|(i, v)| (i.to_string(), v.clone()))
            .collect(),
        _ => return Ok(Value::Object(Map::new())),
    };

    for (dst, src) in [
        ("hook_event_name", "hookEventName"),
        ("session_id", "sessionId"),
        ("session_id", "conversationId"),
        ("tool_name", "toolName"),
    ] {
        copy_if_missing(&mut p, dst, src);
    }
    if p.get("tool_name").is_none_or(is_nullish)
        && let Some(name) = p
            .get("toolCall")
            .and_then(|tc| tc.as_object())
            .and_then(|tc| tc.get("name"))
            .filter(|v| !is_nullish(v))
            .cloned()
    {
        p.insert("tool_name".into(), name);
    }
    copy_if_missing(&mut p, "tool_input", "toolInput");
    if p.get("tool_input").is_none_or(is_nullish)
        && let Some(args) = p
            .get("toolCall")
            .and_then(|tc| tc.as_object())
            .and_then(|tc| tc.get("args"))
            .filter(|v| !is_nullish(v))
            .cloned()
    {
        p.insert("tool_input".into(), args);
    }
    for (dst, src) in [
        ("tool_response", "toolResponse"),
        ("transcript_path", "transcriptPath"),
        ("notification_type", "notificationType"),
        ("agent_type", "agentType"),
        ("permission_mode", "permissionMode"),
    ] {
        copy_if_missing(&mut p, dst, src);
    }

    if !p.get("cwd").is_some_and(is_truthy)
        && let Some(wr) = p.get("workspaceRoot").filter(|v| is_truthy(v)).cloned()
    {
        p.insert("cwd".into(), wr);
    }
    if !p.get("cwd").is_some_and(is_truthy)
        && let Some(wr) = p.get("workspace_root").filter(|v| is_truthy(v)).cloned()
    {
        p.insert("cwd".into(), wr);
    }
    if !p.get("cwd").is_some_and(is_truthy)
        && let Some(first) = p
            .get("workspacePaths")
            .and_then(|w| w.as_array())
            .and_then(|a| a.first())
            .cloned()
    {
        p.insert("cwd".into(), first);
    }

    let mut ev = match p.get("hook_event_name") {
        Some(v) if is_truthy(v) => v.clone(),
        _ => match p.get("hookEventName") {
            Some(v) if is_truthy(v) => v.clone(),
            _ => Value::String("Unknown".into()),
        },
    };
    let ev_key = js_to_string(&ev);
    if let Some(&(_, mapped)) = EVENT_ALIASES.iter().find(|&&(k, _)| k == ev_key) {
        ev = Value::String(mapped.into());
    }
    p.insert("hook_event_name".into(), ev);
    Ok(Value::Object(p))
}

/// Port of `displayKey` (`electron/agent.cjs:18`).
pub fn display_key(agent_type: Value, cwd: Value, remote_host: Value) -> Result<Value, String> {
    let at = if is_truthy(&agent_type) {
        js_to_string(&agent_type)
    } else {
        "unknown".into()
    };
    let c = norm_cwd(&cwd);
    let r = or_empty_string(&remote_host);
    Ok(Value::String(format!("{at}|{c}|{r}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn infer_agent_type_errors_on_null_and_maps_variants() {
        assert!(
            infer_agent_type(Value::Null)
                .unwrap_err()
                .starts_with("TypeError:")
        );
        assert_eq!(
            infer_agent_type(json!({"conversationId": "c1"})).unwrap(),
            "antigravity"
        );
        assert_eq!(
            infer_agent_type(json!({"delivery_id": "d1", "profile": "p"})).unwrap(),
            "hermes"
        );
        assert_eq!(
            infer_agent_type(json!({"permission_mode": "default"})).unwrap(),
            "claude-code"
        );
        assert_eq!(
            infer_agent_type(json!({"model": "gpt-5"})).unwrap(),
            "codex"
        );
        assert_eq!(
            infer_agent_type(json!({"sessionId": "s1"})).unwrap(),
            "grok-build"
        );
    }

    #[test]
    fn normalize_and_display_key_preserve_js_semantics() {
        let out = normalize_hook_payload(json!({
            "hookEventName": "beforeSubmitPrompt",
            "conversationId": "ag-1",
            "workspacePaths": ["C:/work/demo"]
        }))
        .unwrap();
        assert_eq!(out["hook_event_name"], "UserPromptSubmit");
        assert_eq!(out["session_id"], "ag-1");
        assert_eq!(out["cwd"], "C:/work/demo");
        assert_eq!(
            display_key(json!("claude-code"), json!("C:/work/App///"), Value::Null).unwrap(),
            "claude-code|c:\\work\\app|"
        );
    }
}
