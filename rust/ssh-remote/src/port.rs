//! The Rust port of `electron/ssh-remote.cjs`.

#![forbid(unsafe_code)]

use crate::js;
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;

fn config_paths() -> (PathBuf, PathBuf) {
    let base = std::env::var("USERPROFILE")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| std::env::var("HOME").ok().filter(|s| !s.is_empty()))
        .unwrap_or_default();
    let dir = PathBuf::from(base).join(".winsur");
    let cfg = dir.join("ssh-remotes.json");
    (dir, cfg)
}

fn ensure_config() -> (PathBuf, PathBuf) {
    let (dir, cfg) = config_paths();
    let _ = fs::create_dir_all(&dir);
    if !cfg.exists() {
        let _ = fs::write(&cfg, "{\n  \"remotes\": []\n}");
    }
    (dir, cfg)
}

fn load_remotes() -> Vec<Value> {
    let (_, cfg) = ensure_config();
    fs::read_to_string(cfg)
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.get("remotes").and_then(Value::as_array).cloned())
        .unwrap_or_default()
}

fn save_remotes(remotes: &[Value]) {
    let (_, cfg) = ensure_config();
    if let Ok(s) = serde_json::to_string_pretty(&json!({ "remotes": remotes })) {
        let _ = fs::write(cfg, s);
    }
}

fn slug_id(raw: &str) -> String {
    let mut out = String::new();
    let mut in_dash = false;
    for ch in raw.to_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            in_dash = false;
        } else if !in_dash {
            out.push('-');
            in_dash = true;
        }
    }
    out.chars().take(32).collect()
}

/// Port of `listRemotes` (`electron/ssh-remote.cjs:51`).
pub fn list_remotes() -> Result<Value, String> {
    let rows = load_remotes()
        .into_iter()
        .map(|mut r| {
            if let Some(m) = r.as_object_mut() {
                m.insert("connected".into(), Value::Bool(false));
            }
            r
        })
        .collect();
    Ok(Value::Array(rows))
}

/// Port of `disconnectRemote` (`electron/ssh-remote.cjs:107`).
pub fn disconnect_remote(id: Value) -> Result<Value, String> {
    let _ = id;
    Ok(json!({ "ok": true }))
}

/// Port of `addRemote` (`electron/ssh-remote.cjs:124`).
pub fn add_remote(remote: Value) -> Result<Value, String> {
    if remote.is_null() || js::is_undefined(&remote) {
        return Err("TypeError: Cannot read properties of null (reading 'host')".into());
    }
    let host_val = remote.get("host").cloned().unwrap_or(Value::Null);
    let host_str = match &host_val {
        Value::String(s) => s.trim().to_string(),
        _ => String::new(),
    };
    if host_str.is_empty() || host_str.starts_with('-') || host_str.chars().any(char::is_whitespace)
    {
        return Err("Error: Invalid host: use user@hostname".into());
    }
    let mut remotes = load_remotes();
    let id = remote
        .get("id")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            let src = remote
                .get("name")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or(&host_str);
            slug_id(src)
        });
    let name = remote
        .get("name")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or(&id)
        .to_string();
    let remote_port = remote
        .get("remotePort")
        .and_then(Value::as_u64)
        .filter(|&p| p != 0)
        .unwrap_or(18900);
    let enabled = remote
        .get("enabled")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let row = json!({
        "id": id,
        "name": name,
        "host": host_val,
        "remotePort": remote_port,
        "enabled": enabled,
    });
    if let Some(pos) = remotes
        .iter()
        .position(|x| x.get("id").and_then(Value::as_str) == Some(id.as_str()))
    {
        remotes[pos] = row;
    } else {
        remotes.push(row);
    }
    save_remotes(&remotes);
    list_remotes()
}

/// Port of `removeRemote` (`electron/ssh-remote.cjs:150`).
pub fn remove_remote(id: Value) -> Result<Value, String> {
    let target = id.as_str();
    let next: Vec<Value> = load_remotes()
        .into_iter()
        .filter(|x| target.is_none_or(|t| x.get("id").and_then(Value::as_str) != Some(t)))
        .collect();
    save_remotes(&next);
    list_remotes()
}

/// Port of `getRemoteDeployScript` (`electron/ssh-remote.cjs:157`).
pub fn get_remote_deploy_script() -> Result<Value, String> {
    let lines = [
        "#!/usr/bin/env bash",
        "# Run on the REMOTE machine where agents live.",
        "# Point agent hooks at: http://127.0.0.1:18900/hooks/event",
        "# Then from your Windows PC, connect this host in Winsur SSH panel",
        "# (reverse tunnel publishes remote :18900 to your local Winsur).",
        "echo \"Configure agent hooks to http://127.0.0.1:18900/hooks/event\"",
        "echo \"Keep SSH reverse tunnel connected from Winsur.\"",
        "",
    ];
    Ok(Value::String(lines.join("\n")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_dash_and_empty_hosts() {
        assert!(add_remote(json!({"host": "-oProxyCommand=calc"})).is_err());
        assert!(add_remote(json!({"host": "  "})).is_err());
        assert!(
            add_remote(Value::Null)
                .unwrap_err()
                .starts_with("TypeError:")
        );
    }

    #[test]
    fn slug_normalizes_non_alnum_runs() {
        assert_eq!(slug_id("Lab Server 1!"), "lab-server-1-");
    }
}
