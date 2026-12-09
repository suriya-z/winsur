//! Names agents give their sessions, read from the files they write: Claude Code's transcript
//! (its generated `ai-title`, and a `custom-title` when the user or the Claude app renames the
//! session) and Codex's `session_index.jsonl` (one `thread_name` per line, newest last).

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::session::clean_title;

/// The first read of a long transcript starts this far from its end: titles are written again
/// as the session goes on, so the newest ones are near the end.
pub const FIRST_READ_MAX: u64 = 8 * 1024 * 1024;

/// The complete lines appended to a file since the last read.
struct NewLines {
    /// The file was rewritten (it got shorter): forget what earlier reads found.
    reset: bool,
    data: Vec<u8>,
}

impl NewLines {
    fn lines(&self) -> impl Iterator<Item = &[u8]> {
        self.data.split(|&b| b == b'\n').filter(|l| !l.is_empty())
    }
}

/// Reads the complete lines appended to `path` since `*offset` and moves `*offset` past the
/// last one: a line still being written waits for the next call. A file shorter than `*offset`
/// was rewritten and is read again from the start. A first read (offset 0) of a file longer
/// than `first_max` starts that far from the end. A missing or unreadable file reads as nothing.
fn read_new_lines(path: &Path, offset: &mut u64, first_max: u64) -> NewLines {
    let mut out = NewLines {
        reset: false,
        data: Vec::new(),
    };
    let Ok(mut file) = File::open(path) else {
        return out;
    };
    let Ok(len) = file.metadata().map(|m| m.len()) else {
        return out;
    };
    if len < *offset {
        *offset = 0;
        out.reset = true;
    }
    let mut from = *offset;
    let skip_partial = from == 0 && len > first_max;
    if skip_partial {
        from = len - first_max;
    }
    let mut buf = Vec::new();
    if file.seek(SeekFrom::Start(from)).is_err()
        || file.take(len - from).read_to_end(&mut buf).is_err()
    {
        return out;
    }
    let start = if skip_partial {
        // The cut landed inside a line: skip to the next one rather than misread it.
        match buf.iter().position(|&b| b == b'\n') {
            Some(nl) => nl + 1,
            None => return out,
        }
    } else {
        0
    };
    let end = buf
        .iter()
        .rposition(|&b| b == b'\n')
        .map_or(start, |nl| (nl + 1).max(start));
    *offset = from + end as u64;
    buf.truncate(end);
    buf.drain(..start);
    out.data = buf;
    out
}

fn contains(line: &[u8], needle: &[u8]) -> bool {
    line.windows(needle.len()).any(|w| w == needle)
}

/// The string field `name` of a JSON line, cleaned up as a title.
fn title_field(line: &[u8], name: &str) -> Option<String> {
    let v: Value = serde_json::from_slice(line).ok()?;
    clean_title(v.get(name)?.as_str()?)
}

/// A transcript's title, read incrementally. Not thread safe: one read at a time.
#[derive(Debug, Default)]
pub struct TranscriptTitle {
    offset: u64,
    ai: Option<String>,
    custom: Option<String>,
}

impl TranscriptTitle {
    pub fn new() -> Self {
        Self::default()
    }

    /// Reads what was appended since the last call and returns the session's title: a rename
    /// wins over the generated one.
    pub fn read(&mut self, path: &Path) -> Option<String> {
        self.read_with_limit(path, FIRST_READ_MAX)
    }

    fn read_with_limit(&mut self, path: &Path, first_max: u64) -> Option<String> {
        let new = read_new_lines(path, &mut self.offset, first_max);
        if new.reset {
            (self.ai, self.custom) = (None, None);
        }
        for line in new.lines() {
            if contains(line, br#""type":"ai-title""#) {
                self.ai = title_field(line, "aiTitle").or(self.ai.take());
            } else if contains(line, br#""type":"custom-title""#) {
                self.custom = title_field(line, "customTitle").or(self.custom.take());
            }
        }
        self.custom.clone().or_else(|| self.ai.clone())
    }
}

/// Codex thread names by thread id, read incrementally.
#[derive(Debug, Default)]
pub struct CodexNames {
    offset: u64,
    names: HashMap<String, String>,
}

impl CodexNames {
    pub fn new() -> Self {
        Self::default()
    }

    /// Reads the lines appended since the last call.
    pub fn read(&mut self, path: &Path) {
        let new = read_new_lines(path, &mut self.offset, u64::MAX);
        if new.reset {
            self.names.clear();
        }
        for line in new.lines() {
            let Ok(v) = serde_json::from_slice::<Value>(line) else {
                continue;
            };
            if let (Some(id), Some(name)) = (
                v.get("id").and_then(Value::as_str),
                v.get("thread_name")
                    .and_then(Value::as_str)
                    .and_then(clean_title),
            ) {
                self.names.insert(id.to_string(), name);
            }
        }
    }

    pub fn get(&self, thread_id: &str) -> Option<&str> {
        self.names.get(thread_id).map(String::as_str)
    }
}

/// `$CODEX_HOME/session_index.jsonl`, else `~/.codex/session_index.jsonl`.
pub fn codex_index_path() -> Option<PathBuf> {
    let non_empty = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
    let dir = non_empty("CODEX_HOME").map(PathBuf::from).or_else(|| {
        non_empty("USERPROFILE")
            .or_else(|| non_empty("HOME"))
            .map(|home| Path::new(&home).join(".codex"))
    })?;
    Some(dir.join("session_index.jsonl"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn temp_file(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("winsur-titles-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join(name);
        let _ = std::fs::remove_file(&p);
        p
    }

    fn append(p: &Path, text: &str) {
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(p)
            .unwrap();
        f.write_all(text.as_bytes()).unwrap();
    }

    #[test]
    fn a_rename_beats_the_generated_title_and_later_lines_win() {
        let p = temp_file("t1.jsonl");
        append(
            &p,
            "{\"type\":\"user\",\"message\":{\"content\":\"can you look at login\"}}\n",
        );
        append(
            &p,
            "{\"type\":\"ai-title\",\"aiTitle\":\"Fix login\",\"sessionId\":\"s\"}\n",
        );
        let mut t = TranscriptTitle::new();
        assert_eq!(t.read(&p).as_deref(), Some("Fix login"));

        append(
            &p,
            "{\"type\":\"custom-title\",\"customTitle\":\"Login rate limit\",\"sessionId\":\"s\"}\n",
        );
        append(
            &p,
            "{\"type\":\"ai-title\",\"aiTitle\":\"Something newer\",\"sessionId\":\"s\"}\n",
        );
        assert_eq!(t.read(&p).as_deref(), Some("Login rate limit"));

        append(
            &p,
            "{\"type\":\"custom-title\",\"customTitle\":\"  Login   limits  \",\"sessionId\":\"s\"}\n",
        );
        assert_eq!(t.read(&p).as_deref(), Some("Login limits"));
    }

    #[test]
    fn a_line_still_being_written_waits_for_the_next_read() {
        let p = temp_file("t2.jsonl");
        append(&p, "{\"type\":\"ai-title\",\"aiTitle\":\"Half");
        let mut t = TranscriptTitle::new();
        assert_eq!(t.read(&p), None);
        append(&p, " done\"}\n");
        assert_eq!(t.read(&p).as_deref(), Some("Half done"));
    }

    #[test]
    fn the_first_read_of_a_long_transcript_starts_near_its_end() {
        let p = temp_file("t3.jsonl");
        append(
            &p,
            "{\"type\":\"ai-title\",\"aiTitle\":\"Old title far back\"}\n",
        );
        append(&p, &"{\"type\":\"user\",\"x\":\"padding\"}\n".repeat(200));
        append(&p, "{\"type\":\"ai-title\",\"aiTitle\":\"Recent title\"}\n");
        let mut t = TranscriptTitle::new();
        // The limit cuts into a line: that partial line is skipped, not misread.
        assert_eq!(t.read_with_limit(&p, 500).as_deref(), Some("Recent title"));
        assert!(t.ai.is_some() && t.custom.is_none());
    }

    #[test]
    fn a_missing_transcript_reads_as_no_title() {
        let mut t = TranscriptTitle::new();
        assert_eq!(t.read(Path::new("C:/no/such/transcript.jsonl")), None);
    }

    #[test]
    fn codex_thread_names_follow_renames_and_rewrites() {
        let p = temp_file("session_index.jsonl");
        append(
            &p,
            "{\"id\":\"t-1\",\"thread_name\":\"Upgrade Terraform\",\"updated_at\":\"x\"}\n",
        );
        append(
            &p,
            "{\"id\":\"t-2\",\"thread_name\":\"Docs\",\"updated_at\":\"x\"}\n",
        );
        let mut n = CodexNames::new();
        n.read(&p);
        assert_eq!(n.get("t-1"), Some("Upgrade Terraform"));

        append(
            &p,
            "{\"id\":\"t-1\",\"thread_name\":\"Upgrade the Terraform providers\"}\n{\"id\":\"t-3\",\"thread_",
        );
        n.read(&p);
        assert_eq!(n.get("t-1"), Some("Upgrade the Terraform providers"));
        assert_eq!(n.get("t-3"), None, "partial line");

        std::fs::write(&p, "{\"id\":\"t-9\",\"thread_name\":\"Fresh\"}\n").unwrap();
        n.read(&p);
        assert_eq!(
            n.get("t-9"),
            Some("Fresh"),
            "a rewritten index is read again"
        );
        assert_eq!(n.get("t-1"), None);
    }

    #[test]
    fn the_codex_index_lives_in_codex_home() {
        let p = codex_index_path().expect("a home folder");
        assert!(p.ends_with("session_index.jsonl"), "{}", p.display());
    }
}
