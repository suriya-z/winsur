//! The Rust port of `electron/hooks.cjs` (with single-pass PATH binary caching).

#![forbid(unsafe_code)]

use crate::js;
use serde_json::{Map, Value, json};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

const HOOK_URL: &str = "http://127.0.0.1:18900/hooks/event";
const PERMISSION_URL: &str = "http://127.0.0.1:18900/hooks/permission";
const GATED_TOOLS: &str = "Bash|Write|Edit|NotebookEdit";
const PERMISSION_TIMEOUT_SEC: u64 = 310;
const EVENT_TIMEOUT_SEC: u64 = 5;
const HOOK_EVENTS: &[&str] = &[
    "PreToolUse",
    "PostToolUse",
    "Notification",
    "Stop",
    "SessionStart",
    "SessionEnd",
];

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
        _ => false,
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

fn find_hooks_dir() -> PathBuf {
    let mut candidates = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("hooks"));
        if let Some(p) = cwd.parent() {
            candidates.push(p.join("hooks"));
            if let Some(pp) = p.parent() {
                candidates.push(pp.join("hooks"));
            }
        }
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.join("hooks"));
    }
    if let Some(repo_root) = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
    {
        candidates.push(repo_root.join("hooks"));
    }
    for dir in &candidates {
        if dir.join("winsur-hook.ps1").is_file() {
            return dir.clone();
        }
    }
    candidates
        .into_iter()
        .next()
        .unwrap_or_else(|| PathBuf::from("hooks"))
}

/// Port of `getHookScriptPath` (`electron/hooks.cjs:53`).
pub fn get_hook_script_path() -> Result<Value, String> {
    let p = find_hooks_dir().join("winsur-hook.ps1");
    if p.exists() {
        Ok(Value::String(p.to_string_lossy().into_owned()))
    } else {
        Ok(Value::Null)
    }
}

fn env_var(key: &str) -> String {
    std::env::var(key).unwrap_or_default()
}

#[derive(Clone, Copy)]
enum Root {
    Home,
    AppData,
    LocalAppData,
}

use Root::{AppData as A, Home as H, LocalAppData as L};

fn join_root(root: Root, parts: &[&str]) -> Option<String> {
    let base = match root {
        Root::Home => {
            let up = env_var("USERPROFILE");
            if up.is_empty() { env_var("HOME") } else { up }
        }
        Root::AppData => env_var("APPDATA"),
        Root::LocalAppData => env_var("LOCALAPPDATA"),
    };
    if base.is_empty() {
        return None;
    }
    let mut path = PathBuf::from(base);
    for p in parts {
        path.push(p);
    }
    Some(path.to_string_lossy().into_owned())
}

type PathSpec = (Root, &'static [&'static str]);
type AgentRow = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    PathSpec,
    &'static str,
    &'static [PathSpec],
    &'static [&'static str],
);

#[rustfmt::skip]
const AGENTS: &[AgentRow] = &[
    ("Claude Code", "claude_code", "claude-code", "settings", (H, &[".claude", "settings.json"]), "hooks", &[(H, &[".claude"])], &["claude"]),
    ("Claude Desktop", "claude_desktop", "claude-desktop", "settings", (A, &["Claude", "settings.json"]), "hooks", &[(A, &["Claude"])], &[]),
    ("Codex CLI", "codex", "codex", "codex", (H, &[".codex", "hooks.json"]), "hooks", &[(H, &[".codex"])], &["codex"]),
    ("Grok Build", "grok_build", "grok-build", "grok", (H, &[".grok", "hooks", "winsur.json"]), "hooks", &[(H, &[".grok"])], &["grok"]),
    ("Cursor", "cursor", "cursor", "cursor", (H, &[".cursor", "hooks.json"]), "hooks", &[(H, &[".cursor"]), (A, &["Cursor"])], &["cursor"]),
    ("Windsurf", "windsurf", "windsurf", "settings", (A, &["Windsurf", "User", "settings.json"]), "hooks", &[(A, &["Windsurf"]), (H, &[".codeium"])], &["windsurf"]),
    ("Antigravity", "antigravity", "antigravity", "antigravity", (H, &[".gemini", "config", "hooks.json"]), "winsur", &[(H, &[".gemini", "antigravity"]), (H, &[".antigravity"]), (H, &[".antigravity-ide"]), (A, &["Antigravity"]), (A, &["Antigravity IDE"]), (L, &["Programs", "Antigravity IDE"])], &["antigravity"]),
    ("OpenCode", "opencode", "opencode", "opencode", (H, &[".config", "opencode", "plugins", "winsur.js"]), "plugin", &[(H, &[".config", "opencode"]), (H, &[".local", "share", "opencode"]), (H, &[".opencode"])], &["opencode"]),
    ("Qwen Code", "qwen", "qwen-code", "settings", (H, &[".qwen", "settings.json"]), "hooks", &[(H, &[".qwen"]), (H, &[".qwen-code"])], &["qwen"]),
    ("Gemini CLI", "gemini", "gemini", "settings", (H, &[".gemini", "settings.json"]), "hooks", &[(H, &[".gemini"])], &["gemini"]),
    ("ZCode", "zcode", "zcode", "settings", (H, &[".zcode", "settings.json"]), "hooks", &[(H, &[".zcode"])], &["zcode"]),
    ("Trae", "trae", "trae", "settings", (A, &["Trae", "config.json"]), "hooks", &[(A, &["Trae"]), (H, &[".trae"])], &["trae"]),
    ("MiMoCode", "mimocode", "mimocode", "settings", (H, &[".mimocode", "config.json"]), "hooks", &[(H, &[".mimocode"])], &["mimocode"]),
    ("Droid", "droid", "droid", "settings", (H, &[".droid", "config.json"]), "hooks", &[(H, &[".droid"]), (H, &[".factory"])], &["droid"]),
    ("Qoder", "qoder", "qoder", "settings", (H, &[".qoder", "config.json"]), "hooks", &[(H, &[".qoder"])], &["qoder"]),
    ("Kimi Code", "kimi", "kimi", "settings", (H, &[".kimi", "settings.json"]), "hooks", &[(H, &[".kimi"]), (H, &[".moonshot"])], &["kimi"]),
    ("DeepSeek", "deepseek", "deepseek", "settings", (H, &[".deepseek", "settings.json"]), "hooks", &[(H, &[".deepseek"])], &["deepseek"]),
    ("Mistral Vibe", "mistral", "mistral", "settings", (H, &[".mistral", "config.json"]), "hooks", &[(H, &[".mistral"]), (H, &[".vibe"])], &["vibe"]),
    ("GitHub Copilot", "copilot", "copilot", "settings", (A, &["GitHub Copilot", "config.json"]), "hooks", &[(A, &["GitHub Copilot"]), (H, &[".copilot"])], &["github-copilot-cli"]),
    ("CodeBuddy", "codebuddy", "code-buddy", "settings", (H, &[".codebuddy", "config.json"]), "hooks", &[(H, &[".codebuddy"])], &["codebuddy"]),
    ("WorkBuddy", "workbuddy", "workbuddy", "settings", (H, &[".workbuddy", "config.json"]), "hooks", &[(H, &[".workbuddy"])], &["workbuddy"]),
    ("Kiro", "kiro", "kiro", "settings", (H, &[".kiro", "config.json"]), "hooks", &[(H, &[".kiro"]), (A, &["Kiro"])], &["kiro"]),
    ("Hermes", "hermes", "hermes", "hermes", (L, &["hermes", "plugins", "winsur", "__init__.py"]), "hooks", &[(L, &["hermes"]), (H, &[".hermes"]), (A, &["Hermes"])], &["hermes"]),
    ("Amp", "amp", "amp", "settings", (H, &[".amp", "config.json"]), "hooks", &[(H, &[".amp"]), (H, &[".sourcegraph"])], &["amp"]),
    ("Pi Agent", "pi", "pi-agent", "settings", (H, &[".pi", "config.json"]), "hooks", &[(H, &[".pi"]), (H, &[".pi-agent"])], &["pi"]),
    ("Oh My Pi", "oh_my_pi", "oh-my-pi", "settings", (H, &[".oh-my-pi", "config.json"]), "hooks", &[(H, &[".oh-my-pi"])], &[]),
    ("Gajae Code", "gajae", "gajae", "settings", (H, &[".gajae", "config.json"]), "hooks", &[(H, &[".gajae"])], &[]),
];

/// Port of `getAgentHosts` (`electron/hooks.cjs:29`).
pub fn get_agent_hosts() -> Result<Value, String> {
    let hosts = AGENTS
        .iter()
        .map(|&(name, key, tid, kind, cfg, hkey, dirs, bins)| {
            let mut m = Map::new();
            m.insert("name".into(), Value::String(name.into()));
            m.insert("key".into(), Value::String(key.into()));
            m.insert(
                "configPath".into(),
                join_root(cfg.0, cfg.1).map_or(Value::Null, Value::String),
            );
            m.insert("hooksKey".into(), Value::String(hkey.into()));
            m.insert("kind".into(), Value::String(kind.into()));
            m.insert("typeId".into(), Value::String(tid.into()));
            let d: Vec<Value> = dirs
                .iter()
                .map(|&(r, p)| join_root(r, p).map_or(Value::Null, Value::String))
                .collect();
            m.insert("detectDirs".into(), Value::Array(d));
            m.insert("binNames".into(), json!(bins));
            Value::Object(m)
        })
        .collect();
    Ok(Value::Array(hosts))
}

/// Single-pass PATH directory index so 27-agent detection avoids N*M*5 stat syscalls.
fn build_path_index() -> HashSet<String> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    if let Ok(appdata) = std::env::var("APPDATA")
        && !appdata.is_empty()
    {
        let npm = PathBuf::from(appdata).join("npm");
        if !dirs.contains(&npm) {
            dirs.push(npm);
        }
    }
    let mut seen = HashSet::new();
    for dir in dirs {
        if let Ok(entries) = fs::read_dir(&dir) {
            for ent in entries.flatten() {
                if let Some(name) = ent.file_name().to_str() {
                    seen.insert(name.to_ascii_lowercase());
                }
            }
        }
    }
    seen
}

fn is_detected(host: &Value, path_bins: &HashSet<String>) -> bool {
    if let Some(cp) = host.get("configPath").and_then(Value::as_str)
        && Path::new(cp).exists()
    {
        return true;
    }
    if let Some(dirs) = host.get("detectDirs").and_then(Value::as_array) {
        for d in dirs {
            if let Some(s) = d.as_str()
                && !s.is_empty()
                && Path::new(s).exists()
            {
                return true;
            }
        }
    }
    if let Some(bins) = host.get("binNames").and_then(Value::as_array) {
        for b in bins {
            if let Some(name) = b.as_str() {
                let low = name.to_ascii_lowercase();
                for ext in [".exe", ".cmd", ".ps1", ".bat", ""] {
                    if path_bins.contains(&format!("{low}{ext}")) {
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// Port of `hookCommand` (`electron/hooks.cjs:105`).
pub fn hook_command(
    script_path: Value,
    event_name: Value,
    host_type_id: Value,
) -> Result<Value, String> {
    let has_space = match &script_path {
        Value::String(s) => s.contains(' '),
        Value::Array(arr) => arr.iter().any(|x| x.as_str() == Some(" ")),
        _ => return Err("TypeError: scriptPath.includes is not a function".into()),
    };
    let s = js_to_string(&script_path);
    let ev = js_to_string(&event_name);
    let suffix = if is_truthy(&host_type_id) {
        format!(" {}", js_to_string(&host_type_id))
    } else {
        String::new()
    };
    let cmd = if has_space {
        let quoted = s.replace('\'', "''");
        format!(
            "powershell -ExecutionPolicy Bypass -NoProfile -Command \"& '{quoted}' {ev}{suffix}\""
        )
    } else {
        format!("powershell -ExecutionPolicy Bypass -NoProfile -File {s} {ev}{suffix}")
    };
    Ok(Value::String(cmd))
}

/// An HTTP hook. Its header carries the Claude app's id for the session (empty outside the
/// app), which lets "Show" open that very session in the app.
fn http_hook(url: &str, timeout: u64) -> Value {
    json!({
        "type": "http",
        "url": url,
        "timeout": timeout,
        "headers": { "X-Winsur-Host-Session": "$CLAUDE_CODE_HOST_SESSION_ID" },
        "allowedEnvVars": ["CLAUDE_CODE_HOST_SESSION_ID"]
    })
}

/// Port of `buildHttpHooks` (`electron/hooks.cjs:121`).
pub fn build_http_hooks(gate: bool) -> Result<Value, String> {
    let relay = http_hook(HOOK_URL, EVENT_TIMEOUT_SEC);
    let mut hooks = Map::new();
    for &ev in HOOK_EVENTS {
        hooks.insert(ev.into(), json!([{ "hooks": [relay.clone()] }]));
    }
    if gate && let Some(Value::Array(arr)) = hooks.get_mut("PreToolUse") {
        arr.insert(
            0,
            json!({
                "matcher": GATED_TOOLS,
                "hooks": [http_hook(PERMISSION_URL, PERMISSION_TIMEOUT_SEC)]
            }),
        );
    }
    Ok(Value::Object(hooks))
}

fn is_winsur_handler(h: &Value) -> bool {
    let get_s = |k: &str| h.get(k).and_then(Value::as_str).unwrap_or("");
    let cmd = get_s("command");
    let cmd_win = get_s("commandWindows");
    let url = get_s("url");
    cmd.contains("vibe-island")
        || cmd.contains("winsur-hook")
        || cmd_win.contains("winsur-hook")
        || url.contains("18900")
}

/// Port of `stripWinsurHooks` (`electron/hooks.cjs:174`).
pub fn strip_winsur_hooks(groups: Value) -> Result<Value, String> {
    let Some(arr) = groups.as_array() else {
        return Ok(Value::Array(Vec::new()));
    };
    let mut out = Vec::new();
    for group in arr {
        let Some(obj) = group.as_object() else {
            continue;
        };
        match obj.get("hooks").and_then(Value::as_array) {
            None => {
                if !is_winsur_handler(group) {
                    out.push(group.clone());
                }
            }
            Some(inner) => {
                let kept: Vec<Value> = inner
                    .iter()
                    .filter(|h| !is_winsur_handler(h))
                    .cloned()
                    .collect();
                if !kept.is_empty() {
                    let mut updated = obj.clone();
                    updated.insert("hooks".into(), Value::Array(kept));
                    out.push(Value::Object(updated));
                }
            }
        }
    }
    Ok(Value::Array(out))
}

fn read_json_config(path: &Path) -> Result<Map<String, Value>, String> {
    if !path.exists() {
        return Ok(Map::new());
    }
    let raw = fs::read_to_string(path).map_err(|e| format!("Error: {e}"))?;
    let trimmed = raw.strip_prefix('\u{FEFF}').unwrap_or(&raw).trim();
    if trimmed.is_empty() {
        return Ok(Map::new());
    }
    let parsed: Value = serde_json::from_str(trimmed).map_err(|e| {
        format!(
            "Error: {} is not plain JSON ({e}); left unchanged",
            path.display()
        )
    })?;
    Ok(parsed.as_object().cloned().unwrap_or_default())
}

fn write_json(path: &Path, val: &Value) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("Error: {e}"))?;
    }
    let text = serde_json::to_string_pretty(val).map_err(|e| format!("Error: {e}"))?;
    fs::write(path, text).map_err(|e| format!("Error: {e}"))
}

fn build_cmd_hooks(script: &str, type_id: &str) -> Result<Map<String, Value>, String> {
    let mut hooks = Map::new();
    for &ev in HOOK_EVENTS {
        let cmd = hook_command(json!(script), json!(ev), json!(type_id))?;
        hooks.insert(
            ev.into(),
            json!([{ "hooks": [{ "type": "command", "command": cmd, "commandWindows": cmd }] }]),
        );
    }
    Ok(hooks)
}

fn merge_hooks_into(
    path: &Path,
    hooks_key: &str,
    new_hooks: Map<String, Value>,
) -> Result<(), String> {
    let mut settings = read_json_config(path)?;
    let mut existing = settings
        .get(hooks_key)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    for (ev, groups) in new_hooks {
        let stripped = strip_winsur_hooks(existing.get(&ev).cloned().unwrap_or(Value::Null))?;
        let mut combined = stripped.as_array().cloned().unwrap_or_default();
        if let Some(add) = groups.as_array() {
            combined.extend(add.iter().cloned());
        }
        existing.insert(ev, Value::Array(combined));
    }
    settings.insert(hooks_key.into(), Value::Object(existing));
    write_json(path, &Value::Object(settings))
}

fn install_host(host: &Value, script: &str) -> Result<(), String> {
    let cp = PathBuf::from(host.get("configPath").and_then(Value::as_str).unwrap_or(""));
    let kind = host
        .get("kind")
        .and_then(Value::as_str)
        .unwrap_or("settings");
    let hkey = host
        .get("hooksKey")
        .and_then(Value::as_str)
        .unwrap_or("hooks");
    let key = host.get("key").and_then(Value::as_str).unwrap_or("");
    let tid = host.get("typeId").and_then(Value::as_str).unwrap_or("");
    match kind {
        "grok" => {
            let r = || json!([{ "hooks": [{ "type": "http", "url": HOOK_URL, "timeout": EVENT_TIMEOUT_SEC }] }]);
            let mut m = Map::new();
            for ev in [
                "SessionStart",
                "UserPromptSubmit",
                "PreToolUse",
                "PostToolUse",
                "PostToolUseFailure",
                "Stop",
                "Notification",
                "SubagentStart",
                "SubagentStop",
                "SessionEnd",
            ] {
                m.insert(ev.into(), r());
            }
            write_json(&cp, &json!({ "hooks": m }))?;
            if let Some(dir) = cp.parent() {
                let _ = fs::remove_file(dir.join("vibe-island.json"));
            }
        }
        "cursor" => merge_hooks_into(&cp, "hooks", build_cmd_hooks(script, "cursor")?)?,
        "codex" => {
            let mut m = Map::new();
            for ev in [
                "SessionStart",
                "UserPromptSubmit",
                "PreToolUse",
                "PostToolUse",
                "Stop",
                "SessionEnd",
            ] {
                let cmd = hook_command(json!(script), json!(ev), json!("codex"))?;
                m.insert(ev.into(), json!([{ "hooks": [{ "type": "command", "command": cmd, "commandWindows": cmd, "timeout": EVENT_TIMEOUT_SEC }] }]));
            }
            merge_hooks_into(&cp, "hooks", m)?;
        }
        "antigravity" => {
            let mut s = read_json_config(&cp)?;
            let c = |ev: &str| hook_command(json!(script), json!(ev), json!("antigravity"));
            s.insert("winsur".into(), json!({
                "PreToolUse": [{ "matcher": ".*", "hooks": [{ "type": "command", "command": c("PreToolUse")? }] }],
                "PostToolUse": [{ "matcher": ".*", "hooks": [{ "type": "command", "command": c("PostToolUse")? }] }],
                "PreInvocation": [{ "type": "command", "command": c("SessionStart")? }],
                "Stop": [{ "type": "command", "command": c("Stop")? }],
            }));
            write_json(&cp, &Value::Object(s))?;
        }
        "opencode" => {
            if let Some(dir) = cp.parent() {
                fs::create_dir_all(dir).map_err(|e| format!("Error: {e}"))?;
            }
            let src = format!(
                "// Winsur zero-config plugin for OpenCode\nconst HOOK_URL = \"{HOOK_URL}\";\nexport default async () => ({{}});\n"
            );
            fs::write(&cp, src).map_err(|e| format!("Error: {e}"))?;
        }
        "hermes" => {
            if let Some(dir) = cp.parent() {
                fs::create_dir_all(dir).map_err(|e| format!("Error: {e}"))?;
                fs::write(dir.join("plugin.yaml"), "name: winsur\nversion: 0.1.1\n")
                    .map_err(|e| format!("Error: {e}"))?;
                fs::write(
                    dir.join("__init__.py"),
                    format!("HOOK_URL = \"{HOOK_URL}\"\n"),
                )
                .map_err(|e| format!("Error: {e}"))?;
            }
        }
        _ => {
            let prefer_http =
                matches!(key, "claude_code" | "claude_desktop") || tid == "claude-code";
            let map = if prefer_http {
                build_http_hooks(key == "claude_code")?
                    .as_object()
                    .cloned()
                    .unwrap_or_default()
            } else {
                build_cmd_hooks(script, tid)?
            };
            merge_hooks_into(&cp, hkey, map)?;
        }
    }
    Ok(())
}

/// Port of `installAllHooks` (`electron/hooks.cjs:655`).
pub fn install_all_hooks() -> Result<Value, String> {
    let Value::String(script) = get_hook_script_path()? else {
        return Err("Error: Cannot find hooks/winsur-hook.ps1".into());
    };
    let hosts = get_agent_hosts()?;
    let bins = build_path_index();
    let (mut installed, mut skipped, mut errors) = (Vec::new(), Vec::new(), Vec::new());
    for host in hosts.as_array().into_iter().flatten() {
        let name = host
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if host.get("configPath").and_then(Value::as_str).is_none() || !is_detected(host, &bins) {
            skipped.push(name);
            continue;
        }
        match install_host(host, &script) {
            Ok(()) => installed.push(name),
            Err(e) => errors.push(format!(
                "{name}: {}",
                e.strip_prefix("Error: ").unwrap_or(&e)
            )),
        }
    }
    let mut parts = Vec::new();
    if !installed.is_empty() {
        parts.push(format!("Installed: {}", installed.join(", ")));
    }
    if !skipped.is_empty() {
        let head: Vec<_> = skipped.iter().take(8).cloned().collect();
        let tail = if skipped.len() > 8 { "..." } else { "" };
        parts.push(format!(
            "Not detected ({}): {}{}",
            skipped.len(),
            head.join(", "),
            tail
        ));
    }
    if !errors.is_empty() {
        parts.push(format!("Failed: {}", errors.join("; ")));
    }
    let msg = if parts.is_empty() {
        "Nothing to install".into()
    } else {
        parts.join("\n")
    };
    if installed.is_empty() && !errors.is_empty() {
        return Err(format!("Error: {msg}"));
    }
    Ok(Value::String(msg))
}

/// Port of `uninstallAllHooks` (`electron/hooks.cjs:719`).
pub fn uninstall_all_hooks() -> Result<Value, String> {
    let hosts = get_agent_hosts()?;
    let mut out = Vec::new();
    for host in hosts.as_array().into_iter().flatten() {
        let Some(cp_str) = host.get("configPath").and_then(Value::as_str) else {
            continue;
        };
        let cp = Path::new(cp_str);
        let name = host
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let kind = host
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("settings");
        let hkey = host
            .get("hooksKey")
            .and_then(Value::as_str)
            .unwrap_or("hooks");
        match kind {
            "grok" | "opencode" if cp.exists() => {
                if fs::remove_file(cp).is_ok() {
                    out.push(name);
                }
            }
            "hermes" => {
                if let Some(dir) = cp.parent()
                    && dir.exists()
                    && fs::remove_dir_all(dir).is_ok()
                {
                    out.push(name);
                }
            }
            "antigravity" if cp.exists() => {
                if let Ok(mut cfg) = read_json_config(cp)
                    && cfg.shift_remove("winsur").is_some()
                {
                    let _ = write_json(cp, &Value::Object(cfg));
                    out.push(name);
                }
            }
            _ if cp.exists() => {
                if let Ok(mut cfg) = read_json_config(cp)
                    && let Some(Value::Object(hm)) = cfg.get_mut(hkey)
                {
                    for ev in hm.keys().cloned().collect::<Vec<_>>() {
                        let cleaned =
                            strip_winsur_hooks(hm.get(&ev).cloned().unwrap_or(Value::Null))?;
                        hm.insert(ev, cleaned);
                    }
                    let _ = write_json(cp, &Value::Object(cfg));
                    out.push(name);
                }
            }
            _ => {}
        }
    }
    Ok(Value::String(if out.is_empty() {
        "No hooks to uninstall".into()
    } else {
        format!("Uninstalled: {}", out.join(", "))
    }))
}

/// Port of `checkHooksStatus` (`electron/hooks.cjs:750`).
pub fn check_hooks_status() -> Result<Value, String> {
    let hosts = get_agent_hosts()?;
    let bins = build_path_index();
    let arr = hosts.as_array().cloned().unwrap_or_default();
    let count = arr.len();
    let mut status = Map::new();
    for host in arr {
        let key = host
            .get("key")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let cp_val = host.get("configPath").cloned().unwrap_or(Value::Null);
        let installed = cp_val
            .as_str()
            .filter(|s| Path::new(s).exists())
            .and_then(|s| fs::read_to_string(s).ok())
            .is_some_and(|c| {
                [
                    "vibe-island",
                    "winsur-hook",
                    "winsur.json",
                    "18900",
                    "Winsur",
                ]
                .iter()
                .any(|m| c.contains(m))
            });
        status.insert(
            key,
            json!({
                "installed": installed,
                "detected": is_detected(&host, &bins),
                "path": cp_val,
                "name": host.get("name").cloned().unwrap_or(Value::Null),
                "typeId": host.get("typeId").cloned().unwrap_or(Value::Null),
            }),
        );
    }
    status.insert("hook_script".into(), get_hook_script_path()?);
    status.insert("agent_count".into(), json!(count));
    Ok(Value::Object(status))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hook_command_escapes_spaces_and_apostrophes() {
        let cmd = hook_command(
            json!("C:\\Users\\O'Neil Kumar\\hooks\\winsur-hook.ps1"),
            json!("Stop"),
            Value::Null,
        )
        .unwrap();
        assert!(
            cmd.as_str()
                .unwrap()
                .contains("'C:\\Users\\O''Neil Kumar\\hooks\\winsur-hook.ps1'")
        );
    }

    #[test]
    fn http_hooks_send_the_claude_apps_id_for_the_session() {
        let built = build_http_hooks(true).unwrap();
        for (event, groups) in built.as_object().unwrap() {
            for group in groups.as_array().unwrap() {
                for hook in group["hooks"].as_array().unwrap() {
                    assert_eq!(
                        hook["headers"]["X-Winsur-Host-Session"], "$CLAUDE_CODE_HOST_SESSION_ID",
                        "{event}"
                    );
                    assert_eq!(
                        hook["allowedEnvVars"],
                        json!(["CLAUDE_CODE_HOST_SESSION_ID"]),
                        "{event}"
                    );
                }
            }
        }
    }

    #[test]
    fn strip_and_build_preserve_user_hooks_and_gate_tools() {
        let built = build_http_hooks(true).unwrap();
        let pre = built["PreToolUse"].as_array().unwrap();
        assert_eq!(pre[0]["matcher"], GATED_TOOLS);
        let kept = strip_winsur_hooks(json!([
            { "hooks": [{ "type": "http", "url": PERMISSION_URL }, { "type": "command", "command": "echo user" }] }
        ])).unwrap();
        assert_eq!(
            kept.as_array().unwrap()[0]["hooks"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
    }
}
