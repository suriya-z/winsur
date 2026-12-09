//! The Rust port of `electron/usage.cjs`.

#![forbid(unsafe_code)]

use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};

fn home() -> PathBuf {
    let up = std::env::var("USERPROFILE").unwrap_or_default();
    if !up.is_empty() {
        return PathBuf::from(up);
    }
    PathBuf::from(std::env::var("HOME").unwrap_or_default())
}

fn safe_read_json(path: &Path) -> Option<Value> {
    let raw = fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}

fn first_non_null(vals: &[Option<&Value>]) -> Value {
    for v in vals.iter().flatten() {
        if !v.is_null() {
            return (*v).clone();
        }
    }
    Value::Null
}

fn first_truthy_str(vals: &[Option<&Value>]) -> Value {
    for v in vals.iter().flatten() {
        let truthy = match v {
            Value::Null => false,
            Value::Bool(b) => *b,
            Value::Number(n) => n.as_f64().is_some_and(|x| x != 0.0),
            Value::String(s) => !s.is_empty(),
            _ => true,
        };
        if truthy {
            return (*v).clone();
        }
    }
    Value::Null
}

fn num_val(v: &Value) -> Value {
    if v.is_number() {
        v.clone()
    } else {
        Value::Null
    }
}

fn calc_remaining(used: &Value, limit: &Value, clamp: bool) -> Value {
    match (used.as_f64(), limit.as_f64()) {
        (Some(u), Some(l)) => json!(if clamp { (l - u).max(0.0) } else { l - u }),
        _ => Value::Null,
    }
}

struct Metrics {
    used: Value,
    limit: Value,
    remaining: Value,
    resets_at: Value,
}

impl Metrics {
    fn empty() -> Self {
        Self {
            used: Value::Null,
            limit: Value::Null,
            remaining: Value::Null,
            resets_at: Value::Null,
        }
    }
}

fn make_row(meta: (&str, &str, &str), m: Metrics, detail: String, ok: bool) -> Value {
    json!({
        "id": meta.0,
        "name": meta.1,
        "label": meta.2,
        "used": m.used,
        "limit": m.limit,
        "remaining": m.remaining,
        "resetsAt": m.resets_at,
        "detail": detail,
        "ok": ok,
    })
}

fn simple_row(
    h: &Path,
    meta: (&str, &str, &str),
    dirs: &[&str],
    ok_msg: &str,
    miss_msg: &str,
) -> Value {
    let found = dirs
        .iter()
        .find_map(|d| safe_read_json(&h.join(d).join("usage.json")));
    match found {
        Some(j) => {
            let used = j.get("used").cloned().unwrap_or(Value::Null);
            let limit = j.get("limit").cloned().unwrap_or(Value::Null);
            let remaining = calc_remaining(&used, &limit, false);
            let resets_at = first_truthy_str(&[j.get("resetsAt")]);
            make_row(
                meta,
                Metrics {
                    used,
                    limit,
                    remaining,
                    resets_at,
                },
                ok_msg.into(),
                true,
            )
        }
        None => make_row(meta, Metrics::empty(), miss_msg.into(), false),
    }
}

/// Port of `collectUsage` (`electron/usage.cjs:31`).
pub fn collect_usage() -> Result<Vec<Value>, String> {
    let h = home();
    let mut rows = Vec::with_capacity(6);

    let claude_paths = [
        h.join(".claude").join("stats-cache.json"),
        h.join(".claude").join("usage.json"),
        h.join(".claude").join("session-env.json"),
    ];
    if let Some((path, d)) = claude_paths
        .iter()
        .find_map(|p| safe_read_json(p).map(|d| (p, d)))
    {
        let fh = d.get("five_hour");
        let used = num_val(&first_non_null(&[
            d.get("used"),
            d.get("tokensUsed"),
            fh.and_then(|v| v.get("used")),
        ]));
        let limit = num_val(&first_non_null(&[
            d.get("limit"),
            d.get("tokensLimit"),
            fh.and_then(|v| v.get("limit")),
        ]));
        let remaining = calc_remaining(&used, &limit, true);
        let resets_at = first_truthy_str(&[
            d.get("resetsAt"),
            d.get("reset_at"),
            fh.and_then(|v| v.get("resetsAt")),
        ]);
        rows.push(make_row(
            ("claude", "Claude", "Claude Code"),
            Metrics {
                used,
                limit,
                remaining,
                resets_at,
            },
            path.to_string_lossy().into_owned(),
            true,
        ));
    } else {
        rows.push(make_row(
            ("claude", "Claude", "Claude Code"),
            Metrics::empty(),
            "No local usage file (sign in / use Claude CLI first)".into(),
            false,
        ));
    }

    let codex = safe_read_json(&h.join(".codex").join("usage.json"))
        .or_else(|| safe_read_json(&h.join(".codex").join("session.json")));
    if let Some(j) = codex {
        let pw = j.get("primary_window");
        let used = first_non_null(&[j.get("used"), pw.and_then(|v| v.get("used"))]);
        let limit = first_non_null(&[j.get("limit"), pw.and_then(|v| v.get("limit"))]);
        let remaining = calc_remaining(&used, &limit, true);
        let resets_at = first_truthy_str(&[j.get("resetsAt"), pw.and_then(|v| v.get("resetsAt"))]);
        rows.push(make_row(
            ("codex", "Codex", "Codex CLI"),
            Metrics {
                used,
                limit,
                remaining,
                resets_at,
            },
            "local codex usage".into(),
            true,
        ));
    } else {
        rows.push(make_row(
            ("codex", "Codex", "Codex CLI"),
            Metrics::empty(),
            "No local Codex usage file".into(),
            false,
        ));
    }

    rows.push(simple_row(
        &h,
        ("kimi", "Kimi", "Kimi Code"),
        &[".kimi", ".moonshot"],
        "local kimi usage",
        "No local Kimi usage file",
    ));
    rows.push(simple_row(
        &h,
        ("deepseek", "DeepSeek", "DeepSeek"),
        &[".deepseek"],
        "local deepseek usage",
        "No local DeepSeek usage file",
    ));
    rows.push(simple_row(
        &h,
        ("glm", "GLM", "GLM"),
        &[".glm", ".zhipu"],
        "local glm usage",
        "No local GLM usage file",
    ));

    let grok_ok = safe_read_json(&h.join(".grok").join("auth.json")).is_some();
    let grok_detail = if grok_ok {
        "Signed in locally (quota not exposed in files)"
    } else {
        "Not signed in / no auth.json"
    };
    rows.push(make_row(
        ("grok", "Grok", "Grok Build"),
        Metrics::empty(),
        grok_detail.into(),
        grok_ok,
    ));

    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remaining_clamps_only_when_requested() {
        assert_eq!(calc_remaining(&json!(120), &json!(100), true), json!(0.0));
        assert_eq!(
            calc_remaining(&json!(120), &json!(100), false),
            json!(-20.0)
        );
        assert_eq!(calc_remaining(&Value::Null, &json!(100), true), Value::Null);
    }

    #[test]
    fn missing_and_present_usage_files_match_shape() {
        let dir = std::env::temp_dir().join(format!("winsur-usage-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join(".deepseek")).unwrap();
        fs::write(
            dir.join(".deepseek").join("usage.json"),
            r#"{"used": 25, "limit": 100}"#,
        )
        .unwrap();
        let row = simple_row(
            &dir,
            ("deepseek", "DeepSeek", "DeepSeek"),
            &[".deepseek"],
            "local deepseek usage",
            "No local DeepSeek usage file",
        );
        assert_eq!(row["ok"], true);
        assert_eq!(row["remaining"], json!(75.0));
        let _ = fs::remove_dir_all(&dir);
    }
}
