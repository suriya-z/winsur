//! The Rust port of `electron/agents-registry.cjs`.

#![forbid(unsafe_code)]

use serde_json::{Value, json};
use std::path::PathBuf;

fn env_var(key: &str) -> String {
    std::env::var(key).unwrap_or_default()
}

#[derive(Clone, Copy)]
enum Root {
    Home,
    AppData,
    LocalAppData,
}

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
    Option<&'static [&'static str]>,
    &'static [&'static str],
);

use Root::{AppData as A, Home as H, LocalAppData as L};

#[rustfmt::skip]
const AGENTS: &[AgentRow] = &[
    ("Claude Code", "claude_code", "claude-code", "settings", (H, &[".claude", "settings.json"]), "hooks", &[(H, &[".claude"])], Some(&["claude"]), &["claude", "Claude Code"]),
    ("Claude Desktop", "claude_desktop", "claude-desktop", "settings", (A, &["Claude", "settings.json"]), "hooks", &[(A, &["Claude"])], None, &["Claude"]),
    ("Codex CLI", "codex", "codex", "codex", (H, &[".codex", "hooks.json"]), "hooks", &[(H, &[".codex"])], Some(&["codex"]), &["codex", "Codex"]),
    ("Grok Build", "grok_build", "grok-build", "grok", (H, &[".grok", "hooks", "winsur.json"]), "hooks", &[(H, &[".grok"])], Some(&["grok"]), &["grok", "Grok", "xAI"]),
    ("Cursor", "cursor", "cursor", "cursor", (H, &[".cursor", "hooks.json"]), "hooks", &[(H, &[".cursor"]), (A, &["Cursor"])], Some(&["cursor"]), &["Cursor"]),
    ("Windsurf", "windsurf", "windsurf", "settings", (A, &["Windsurf", "User", "settings.json"]), "hooks", &[(A, &["Windsurf"]), (H, &[".codeium"])], Some(&["windsurf"]), &["Windsurf"]),
    ("Antigravity", "antigravity", "antigravity", "antigravity", (H, &[".gemini", "config", "hooks.json"]), "winsur", &[(H, &[".gemini", "antigravity"]), (H, &[".antigravity"]), (H, &[".antigravity-ide"]), (A, &["Antigravity"]), (A, &["Antigravity IDE"]), (L, &["Programs", "Antigravity IDE"])], Some(&["antigravity"]), &["antigravity", "Antigravity"]),
    ("OpenCode", "opencode", "opencode", "opencode", (H, &[".config", "opencode", "plugins", "winsur.js"]), "plugin", &[(H, &[".config", "opencode"]), (H, &[".local", "share", "opencode"]), (H, &[".opencode"])], Some(&["opencode"]), &["opencode", "OpenCode"]),
    ("Qwen Code", "qwen", "qwen-code", "settings", (H, &[".qwen", "settings.json"]), "hooks", &[(H, &[".qwen"]), (H, &[".qwen-code"])], Some(&["qwen"]), &["qwen", "Qwen"]),
    ("Gemini CLI", "gemini", "gemini", "settings", (H, &[".gemini", "settings.json"]), "hooks", &[(H, &[".gemini"])], Some(&["gemini"]), &["gemini", "Gemini"]),
    ("ZCode", "zcode", "zcode", "settings", (H, &[".zcode", "settings.json"]), "hooks", &[(H, &[".zcode"])], Some(&["zcode"]), &["zcode", "ZCode"]),
    ("Trae", "trae", "trae", "settings", (A, &["Trae", "config.json"]), "hooks", &[(A, &["Trae"]), (H, &[".trae"])], Some(&["trae"]), &["Trae", "trae"]),
    ("MiMoCode", "mimocode", "mimocode", "settings", (H, &[".mimocode", "config.json"]), "hooks", &[(H, &[".mimocode"])], Some(&["mimocode"]), &["mimocode", "MiMo"]),
    ("Droid", "droid", "droid", "settings", (H, &[".droid", "config.json"]), "hooks", &[(H, &[".droid"]), (H, &[".factory"])], Some(&["droid"]), &["droid", "Droid", "Factory"]),
    ("Qoder", "qoder", "qoder", "settings", (H, &[".qoder", "config.json"]), "hooks", &[(H, &[".qoder"])], Some(&["qoder"]), &["qoder", "Qoder"]),
    ("Kimi Code", "kimi", "kimi", "settings", (H, &[".kimi", "settings.json"]), "hooks", &[(H, &[".kimi"]), (H, &[".moonshot"])], Some(&["kimi"]), &["kimi", "Kimi", "Moonshot"]),
    ("DeepSeek", "deepseek", "deepseek", "settings", (H, &[".deepseek", "settings.json"]), "hooks", &[(H, &[".deepseek"])], Some(&["deepseek"]), &["deepseek", "DeepSeek"]),
    ("Mistral Vibe", "mistral", "mistral", "settings", (H, &[".mistral", "config.json"]), "hooks", &[(H, &[".mistral"]), (H, &[".vibe"])], Some(&["vibe"]), &["mistral", "Mistral", "vibe"]),
    ("GitHub Copilot", "copilot", "copilot", "settings", (A, &["GitHub Copilot", "config.json"]), "hooks", &[(A, &["GitHub Copilot"]), (H, &[".copilot"])], Some(&["github-copilot-cli"]), &["Copilot", "Visual Studio Code"]),
    ("CodeBuddy", "codebuddy", "code-buddy", "settings", (H, &[".codebuddy", "config.json"]), "hooks", &[(H, &[".codebuddy"])], Some(&["codebuddy"]), &["codebuddy", "CodeBuddy"]),
    ("WorkBuddy", "workbuddy", "workbuddy", "settings", (H, &[".workbuddy", "config.json"]), "hooks", &[(H, &[".workbuddy"])], Some(&["workbuddy"]), &["workbuddy", "WorkBuddy"]),
    ("Kiro", "kiro", "kiro", "settings", (H, &[".kiro", "config.json"]), "hooks", &[(H, &[".kiro"]), (A, &["Kiro"])], Some(&["kiro"]), &["kiro", "Kiro"]),
    ("Hermes", "hermes", "hermes", "hermes", (L, &["hermes", "plugins", "winsur", "__init__.py"]), "hooks", &[(L, &["hermes"]), (H, &[".hermes"]), (A, &["Hermes"])], Some(&["hermes"]), &["hermes", "Hermes"]),
    ("Amp", "amp", "amp", "settings", (H, &[".amp", "config.json"]), "hooks", &[(H, &[".amp"]), (H, &[".sourcegraph"])], Some(&["amp"]), &["amp", "Amp", "Sourcegraph"]),
    ("Pi Agent", "pi", "pi-agent", "settings", (H, &[".pi", "config.json"]), "hooks", &[(H, &[".pi"]), (H, &[".pi-agent"])], Some(&["pi"]), &["pi", "Pi Agent"]),
    ("Oh My Pi", "oh_my_pi", "oh-my-pi", "settings", (H, &[".oh-my-pi", "config.json"]), "hooks", &[(H, &[".oh-my-pi"])], None, &["oh my pi", "Oh My Pi"]),
    ("Gajae Code", "gajae", "gajae", "settings", (H, &[".gajae", "config.json"]), "hooks", &[(H, &[".gajae"])], None, &["gajae", "Gajae"]),
];

/// Port of `getAgentRegistry` (`electron/agents-registry.cjs:38`).
pub fn get_agent_registry() -> Result<Value, String> {
    let entries = AGENTS
        .iter()
        .map(
            |&(name, key, type_id, kind, cfg, hooks_key, dirs, bins, hints)| {
                let mut obj = serde_json::Map::new();
                obj.insert("name".into(), json!(name));
                obj.insert("key".into(), json!(key));
                obj.insert("typeId".into(), json!(type_id));
                obj.insert("kind".into(), json!(kind));
                obj.insert(
                    "configPath".into(),
                    join_root(cfg.0, cfg.1).map_or(Value::Null, Value::String),
                );
                obj.insert("hooksKey".into(), json!(hooks_key));
                let d: Vec<Value> = dirs
                    .iter()
                    .map(|&(r, p)| join_root(r, p).map_or(Value::Null, Value::String))
                    .collect();
                obj.insert("detectDirs".into(), Value::Array(d));
                if let Some(b) = bins {
                    obj.insert("binNames".into(), json!(b));
                }
                obj.insert("windowHints".into(), json!(hints));
                Value::Object(obj)
            },
        )
        .collect();
    Ok(Value::Array(entries))
}

/// Port of `getTerminalHints` (`electron/agents-registry.cjs:70`).
pub fn get_terminal_hints() -> Result<Value, String> {
    Ok(json!([
        "Windows Terminal",
        "Terminal",
        "wt",
        "cmd",
        "powershell",
        "pwsh",
        "WezTerm",
        "wezterm",
        "Alacritty",
        "Kitty",
        "Hyper",
        "ConEmu",
        "Cmder",
        "Fluent Terminal",
        "Tabby",
        "VS Code",
        "Code",
        "Cursor",
        "Windsurf",
        "Visual Studio Code",
        "Warp",
        "Ghostty",
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_has_all_27_agents_with_expected_keys() {
        let reg = get_agent_registry().unwrap();
        let arr = reg.as_array().unwrap();
        assert_eq!(arr.len(), 27);
        assert_eq!(arr[0]["key"], "claude_code");
        assert_eq!(arr[26]["key"], "gajae");
        assert!(arr[1].get("binNames").is_none());
        assert_eq!(arr[0]["binNames"], json!(["claude"]));
    }

    #[test]
    fn terminal_hints_count_and_order() {
        let hints = get_terminal_hints().unwrap();
        let arr = hints.as_array().unwrap();
        assert_eq!(arr.len(), 22);
        assert_eq!(arr[0], "Windows Terminal");
        assert_eq!(arr[21], "Ghostty");
    }
}
