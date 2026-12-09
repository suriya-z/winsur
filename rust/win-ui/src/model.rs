//! Pure-Rust UI state machine, 27-agent metadata, hit regions, and backend trait.

use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use agent::port::session::AgentSession;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiSettings {
    pub http_port: u16,
    pub sound_enabled: bool,
    pub sound_volume: u8,
    pub bind_error: Option<String>,
}

impl Default for UiSettings {
    fn default() -> Self {
        Self {
            http_port: 18900,
            sound_enabled: true,
            sound_volume: 80,
            bind_error: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct HookHostItem {
    pub key: String,
    pub name: String,
    pub detected: bool,
    pub installed: bool,
}

#[derive(Clone, Debug, Default)]
pub struct HookSummary {
    pub total: usize,
    pub detected: usize,
    pub installed: usize,
    pub native_mode: bool,
    pub hosts: Vec<HookHostItem>,
    pub message: Option<String>,
}

#[derive(Clone, Debug)]
pub struct UsageRowItem {
    pub id: String,
    pub label: String,
    pub used: Option<f64>,
    pub limit: Option<f64>,
    pub remaining: Option<f64>,
    pub detail: String,
    pub ok: bool,
}

#[derive(Clone, Debug)]
pub struct SshRemoteItem {
    pub id: String,
    pub name: String,
    pub host: String,
    pub enabled: bool,
}

/// Abstract backend bridge implemented by `rust/app`, decoupled from `win-ui` rendering.
pub trait WinsurBackend: Send + Sync + 'static {
    fn get_sessions(&self) -> Vec<AgentSession>;
    fn respond_permission(&self, session_id: &str, decision: &str) -> bool;
    fn dismiss_agent(&self, session_id: &str);
    fn clear_all(&self);
    fn focus_terminal(&self, session_id: &str) -> Result<String, String>;
    fn reply_question(&self, session_id: &str, message: &str) -> Result<String, String>;
    fn respond_plan(
        &self,
        session_id: &str,
        approve: bool,
        feedback: &str,
    ) -> Result<String, String>;
    fn dismiss_plan(&self, session_id: &str);
    fn check_hooks(&self) -> HookSummary;
    fn install_hooks(&self, native_rust: bool) -> Result<String, String>;
    fn uninstall_hooks(&self) -> Result<String, String>;
    fn collect_usage(&self) -> Vec<UsageRowItem>;
    fn list_remotes(&self) -> Vec<SshRemoteItem>;
    fn add_remote(&self, name: &str, host: &str) -> Result<Vec<SshRemoteItem>, String>;
    fn remove_remote(&self, id: &str) -> Result<Vec<SshRemoteItem>, String>;
    fn get_settings(&self) -> UiSettings;
    fn save_settings(&self, settings: &UiSettings);
    fn retry_bind_server(&self) -> Result<u16, String>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsTab {
    Agents,
    Usage,
    Ssh,
    Sound,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextFieldKind {
    AgentReply,
    PlanFeedback,
    SshName,
    SshHost,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActiveInput {
    pub kind: TextFieldKind,
    pub session_id: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum HitAction {
    ExpandIsland,
    CollapseIsland,
    ToggleSettings,
    SelectTab(SettingsTab),
    RetryServerBind,
    InstallHooks { native_rust: bool },
    UninstallHooks,
    RefreshHooks,
    AllowPermission(String),
    DenyPermission(String),
    ToggleComposer(String),
    DismissAgent(String),
    FocusTerminal(String),
    FocusInput(TextFieldKind, String),
    SendQuestion(String),
    ApprovePlan(String),
    FeedbackPlan(String),
    DismissPlan(String),
    AddSshRemote,
    RemoveSshRemote(String),
    ToggleSound,
    VolumeDelta(i8),
    TestSound,
    ClearAllSessions,
}

#[derive(Clone, Debug)]
pub struct HitRegion {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub action: HitAction,
    pub is_no_drag: bool,
}

impl HitRegion {
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotifyKind {
    Permission,
    Plan,
    Question,
    Done,
}

pub struct IslandState {
    pub sessions: Vec<AgentSession>,
    pub prev_snapshot: HashMap<String, (String, bool, bool, bool)>,
    pub is_expanded: bool,
    pub show_settings: bool,
    pub active_tab: SettingsTab,
    pub composer_open_for: HashMap<String, bool>,
    pub active_input: Option<ActiveInput>,
    pub status_banner: Option<(String, bool)>,
    pub hooks: HookSummary,
    pub usage: Vec<UsageRowItem>,
    pub remotes: Vec<SshRemoteItem>,
    pub ssh_name_buf: String,
    pub ssh_host_buf: String,
    pub settings: UiSettings,
    pub scroll_y: f32,
    pub max_scroll_y: f32,
    pub hit_regions: Vec<HitRegion>,
    pub hover_idx: Option<usize>,
    pub current_w: f32,
    pub current_h: f32,
    pub target_w: f32,
    pub target_h: f32,
    pub pulse_phase: f32,
    pub done_flash_ticks: u32,
    pub visible: bool,
}

impl Default for IslandState {
    fn default() -> Self {
        Self::new(UiSettings::default())
    }
}

impl IslandState {
    pub fn new(settings: UiSettings) -> Self {
        Self {
            sessions: Vec::new(),
            prev_snapshot: HashMap::new(),
            is_expanded: false,
            show_settings: false,
            active_tab: SettingsTab::Agents,
            composer_open_for: HashMap::new(),
            active_input: None,
            status_banner: None,
            hooks: HookSummary::default(),
            usage: Vec::new(),
            remotes: Vec::new(),
            ssh_name_buf: String::new(),
            ssh_host_buf: String::new(),
            settings,
            scroll_y: 0.0,
            max_scroll_y: 0.0,
            hit_regions: Vec::new(),
            hover_idx: None,
            current_w: 220.0,
            current_h: 38.0,
            target_w: 220.0,
            target_h: 38.0,
            pulse_phase: 0.0,
            done_flash_ticks: 0,
            visible: true,
        }
    }

    pub fn has_pending_permission(&self) -> bool {
        self.sessions.iter().any(|s| s.pending_permission.is_some())
    }

    pub fn has_any_pending(&self) -> bool {
        self.sessions.iter().any(|s| {
            s.pending_permission.is_some()
                || s.pending_question.is_some()
                || s.pending_plan.is_some()
        })
    }

    pub fn attention_count(&self) -> usize {
        self.sessions
            .iter()
            .filter(|s| {
                s.pending_permission.is_some()
                    || s.pending_question.is_some()
                    || s.pending_plan.is_some()
            })
            .count()
    }

    pub fn active_count(&self) -> usize {
        self.sessions
            .iter()
            .filter(|s| s.status != "disconnected")
            .count()
    }

    pub fn working_count(&self) -> usize {
        self.sessions
            .iter()
            .filter(|s| s.status == "thinking")
            .count()
    }

    /// Syncs session snapshot, handles auto-expand/collapse on required actions, and returns notification sound cue.
    pub fn apply_sessions(&mut self, next: Vec<AgentSession>) -> Option<NotifyKind> {
        let was_any_pending = self.has_any_pending();
        let mut notify = None;

        for s in &next {
            let cur_perm = s.pending_permission.is_some();
            let cur_q = s.pending_question.is_some() && s.status == "waiting";
            let cur_plan = s.pending_plan.is_some() && s.status == "waiting";

            match self.prev_snapshot.get(&s.id) {
                Some((prev_status, prev_perm, prev_q, prev_plan)) => {
                    if cur_perm && !*prev_perm {
                        notify = Some(NotifyKind::Permission);
                    } else if cur_plan && !*prev_plan {
                        notify = Some(NotifyKind::Plan);
                    } else if cur_q && !*prev_q {
                        notify = Some(NotifyKind::Question);
                    } else if s.status == "idle"
                        && prev_status != "idle"
                        && prev_status != "disconnected"
                        && notify.is_none()
                    {
                        notify = Some(NotifyKind::Done);
                    }
                }
                None => {
                    if cur_perm {
                        notify = Some(NotifyKind::Permission);
                    } else if cur_plan {
                        notify = Some(NotifyKind::Plan);
                    } else if cur_q {
                        notify = Some(NotifyKind::Question);
                    }
                }
            }
        }

        self.prev_snapshot = next
            .iter()
            .map(|s| {
                (
                    s.id.clone(),
                    (
                        s.status.clone(),
                        s.pending_permission.is_some(),
                        s.pending_question.is_some() && s.status == "waiting",
                        s.pending_plan.is_some() && s.status == "waiting",
                    ),
                )
            })
            .collect();
        self.sessions = next;

        // Clean stale active input if that session vanished
        if let Some(ref input) = self.active_input
            && matches!(
                input.kind,
                TextFieldKind::AgentReply | TextFieldKind::PlanFeedback
            )
            && !self.sessions.iter().any(|s| s.id == input.session_id)
        {
            self.active_input = None;
        }

        let now_pending = self.has_any_pending();
        if now_pending {
            self.is_expanded = true;
        } else if was_any_pending && !now_pending && self.active_input.is_none() {
            self.is_expanded = false;
        }
        if matches!(notify, Some(NotifyKind::Done)) && !self.is_expanded {
            self.done_flash_ticks = 90;
        }
        notify
    }

    pub fn push_char_to_active_input(&mut self, ch: char) {
        if ch.is_control() {
            return;
        }
        let Some(ref mut input) = self.active_input else {
            return;
        };
        if input.text.len() >= 2048 {
            return;
        }
        input.text.push(ch);
        match input.kind {
            TextFieldKind::SshName => self.ssh_name_buf = input.text.clone(),
            TextFieldKind::SshHost => self.ssh_host_buf = input.text.clone(),
            _ => {}
        }
    }

    pub fn backspace_active_input(&mut self) {
        let Some(ref mut input) = self.active_input else {
            return;
        };
        input.text.pop();
        match input.kind {
            TextFieldKind::SshName => self.ssh_name_buf = input.text.clone(),
            TextFieldKind::SshHost => self.ssh_host_buf = input.text.clone(),
            _ => {}
        }
    }

    pub fn hit_test(&self, px: f32, py: f32) -> Option<&HitRegion> {
        self.hit_regions.iter().rev().find(|r| r.contains(px, py))
    }

    pub fn needs_animation(&self) -> bool {
        (self.current_w - self.target_w).abs() > 0.35
            || (self.current_h - self.target_h).abs() > 0.35
            || self.has_any_pending()
            || self.working_count() > 0
            || self.done_flash_ticks > 0
    }

    pub fn step_animation(&mut self) -> bool {
        let mut changed = false;
        let dw = self.target_w - self.current_w;
        let dh = self.target_h - self.current_h;
        if dw.abs() > 0.35 {
            self.current_w += dw * 0.28;
            changed = true;
        } else if (self.current_w - self.target_w).abs() > f32::EPSILON {
            self.current_w = self.target_w;
            changed = true;
        }
        if dh.abs() > 0.35 {
            self.current_h += dh * 0.28;
            changed = true;
        } else if (self.current_h - self.target_h).abs() > f32::EPSILON {
            self.current_h = self.target_h;
            changed = true;
        }
        if self.has_any_pending() || self.working_count() > 0 {
            self.pulse_phase = (self.pulse_phase + 0.10) % std::f32::consts::TAU;
            changed = true;
        } else if self.pulse_phase != 0.0 {
            self.pulse_phase = 0.0;
            changed = true;
        }
        if self.done_flash_ticks > 0 {
            self.done_flash_ticks -= 1;
            changed = true;
        }
        changed
    }

    pub fn collapsed_summary(&self) -> (String, u32, u32) {
        if self.has_pending_permission() {
            return ("Winsur · permission".into(), 0xFFFB_BF24, 0xFFFB_BF24);
        }
        if self.has_any_pending() {
            return ("Winsur · action needed".into(), 0xFF94_A3B8, 0xFF94_A3B8);
        }
        let w = self.working_count();
        if w > 0 {
            return (format!("Winsur · {w} working"), 0xFFA1_A1AA, 0xFF94_A3B8);
        }
        let a = self.active_count();
        if a > 0 {
            let s = if a == 1 { "agent" } else { "agents" };
            return (format!("Winsur · {a} {s}"), 0xFF4A_DE80, 0xFF4A_DE80);
        }
        if self.settings.bind_error.is_some() {
            return (
                format!("Winsur · port {} busy", self.settings.http_port),
                0xFFFB_BF24,
                0xFFFB_BF24,
            );
        }
        ("Winsur · listening".into(), 0xFFA1_A1AA, 0xFF3F_3F46)
    }

    pub fn collapsed_target_width(&self) -> f32 {
        let base = 186.0 + (self.sessions.len() as f32) * 24.0;
        base.clamp(224.0, 360.0)
    }
}

pub fn agent_color_argb(agent_type: &str) -> u32 {
    match agent_type {
        "claude-code" => 0xFFD4_A574,
        "codex" | "zcode" => 0xFFC4_B5FD,
        "cursor" | "copilot" => 0xFF94_A3B8,
        "antigravity" | "pi-agent" => 0xFFA7_8BFA,
        "claude-desktop" => 0xFFA8_A29E,
        "opencode" => 0xFF86_EFAC,
        "qwen-code" => 0xFF7D_D3FC,
        "code-buddy" => 0xFFFC_D34D,
        "windsurf" => 0xFFFC_A5A5,
        "grok-build" => 0xFFE4_E4E7,
        "gemini" => 0xFF60_A5FA,
        "trae" => 0xFFF4_72B6,
        "mimocode" => 0xFF34_D399,
        "droid" => 0xFFFB_923C,
        "qoder" => 0xFFA3_E635,
        "kimi" => 0xFF22_D3EE,
        "deepseek" => 0xFF81_8CF8,
        "mistral" => 0xFFF9_7316,
        "workbuddy" => 0xFFEA_B308,
        "kiro" => 0xFFE8_79F9,
        "hermes" => 0xFF2D_D4BF,
        "amp" => 0xFFF4_3F5E,
        "oh-my-pi" => 0xFFC0_84FC,
        "gajae" => 0xFF4A_DE80,
        _ => 0xFF71_717A,
    }
}

pub fn agent_label(agent_type: &str) -> &'static str {
    match agent_type {
        "claude-code" => "Claude",
        "codex" => "Codex",
        "cursor" => "Cursor",
        "antigravity" => "Antigravity",
        "claude-desktop" => "Claude App",
        "opencode" => "OpenCode",
        "qwen-code" => "Qwen",
        "code-buddy" => "CodeBuddy",
        "windsurf" => "Windsurf",
        "grok-build" => "Grok Build",
        "gemini" => "Gemini",
        "zcode" => "ZCode",
        "trae" => "Trae",
        "mimocode" => "MiMo",
        "droid" => "Droid",
        "qoder" => "Qoder",
        "kimi" => "Kimi",
        "deepseek" => "DeepSeek",
        "mistral" => "Mistral",
        "copilot" => "Copilot",
        "workbuddy" => "WorkBuddy",
        "kiro" => "Kiro",
        "hermes" => "Hermes",
        "amp" => "Amp",
        "pi-agent" => "Pi",
        "oh-my-pi" => "Oh My Pi",
        "gajae" => "Gajae",
        _ => "Agent",
    }
}

pub fn status_dot_argb(status: &str) -> u32 {
    match status {
        "thinking" => 0xFF94_A3B8,
        "waiting" => 0xFFFB_BF24,
        "error" => 0xFFF8_7171,
        "idle" => 0xFF4A_DE80,
        _ => 0xFF3F_3F46,
    }
}

pub fn short_cwd(cwd: &str) -> String {
    let parts: Vec<&str> = cwd.split(['\\', '/']).filter(|s| !s.is_empty()).collect();
    if parts.len() <= 2 {
        parts.join("/")
    } else {
        parts[parts.len() - 2..].join("/")
    }
}

pub fn elapsed_label(last_event_ms: i64) -> String {
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64);
    let mins = ((now_ms - last_event_ms).max(0)) / 60_000;
    if mins < 1 {
        "now".into()
    } else if mins < 60 {
        format!("{mins}m")
    } else {
        format!("{}h", mins / 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agent::port::session::PendingPermission;
    use serde_json::{Map, Value};

    fn make_session(id: &str, status: &str, with_perm: bool) -> AgentSession {
        AgentSession {
            id: id.into(),
            agent_type: "claude-code".into(),
            status: status.into(),
            name: "winsur-rust".into(),
            cwd: "C:\\Users\\acer\\winsur-rust".into(),
            started_at: "2026-12-08T00:00:00.000Z".into(),
            last_event_at: "2026-12-08T00:00:00.000Z".into(),
            pending_permission: with_perm.then(|| PendingPermission {
                tool_name: "Bash".into(),
                tool_input: Value::Object(Map::new()),
                description: "cargo test".into(),
                timestamp: "2026-12-08T00:00:00.000Z".into(),
            }),
            pending_question: None,
            pending_plan: None,
            last_tool: Some("Bash".into()),
            remote_host: None,
            last_event_ms: 0,
            last_seq: 1,
        }
    }

    #[test]
    fn auto_expands_on_permission_and_collapses_when_cleared() {
        let mut st = IslandState::default();
        assert!(!st.is_expanded);

        let cue = st.apply_sessions(vec![make_session("s1", "waiting", true)]);
        assert_eq!(cue, Some(NotifyKind::Permission));
        assert!(st.is_expanded);
        assert_eq!(st.attention_count(), 1);

        let cue2 = st.apply_sessions(vec![make_session("s1", "thinking", false)]);
        assert_eq!(cue2, None);
        assert!(!st.is_expanded);

        let cue3 = st.apply_sessions(vec![make_session("s1", "idle", false)]);
        assert_eq!(cue3, Some(NotifyKind::Done));
        assert!(st.done_flash_ticks > 0);
    }

    #[test]
    fn text_input_and_reverse_hit_test_priority() {
        let mut st = IslandState {
            active_input: Some(ActiveInput {
                kind: TextFieldKind::AgentReply,
                session_id: "s1".into(),
                text: String::new(),
            }),
            ..Default::default()
        };
        st.push_char_to_active_input('o');
        st.push_char_to_active_input('k');
        st.push_char_to_active_input('\x08');
        st.backspace_active_input();
        assert_eq!(st.active_input.as_ref().unwrap().text, "o");

        st.hit_regions = vec![
            HitRegion {
                x: 0.0,
                y: 0.0,
                w: 400.0,
                h: 100.0,
                action: HitAction::FocusTerminal("s1".into()),
                is_no_drag: false,
            },
            HitRegion {
                x: 300.0,
                y: 10.0,
                w: 40.0,
                h: 24.0,
                action: HitAction::DismissAgent("s1".into()),
                is_no_drag: true,
            },
        ];
        let hit = st.hit_test(310.0, 20.0).unwrap();
        assert_eq!(hit.action, HitAction::DismissAgent("s1".into()));
    }
}
