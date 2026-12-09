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
    SelectHost(AgentHost),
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

/// Where a session runs, and which tab of the notch lists it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentHost {
    /// A CLI agent in a terminal window (Claude Code, Codex, Grok Build...).
    Terminal,
    /// An agent inside a desktop app (Cursor, Windsurf, Claude App...).
    App,
}

/// Process names (exe without `.exe`) of the desktop app an agent type runs inside. Empty for
/// terminal agents. This one table decides both the tab and the window "Show" brings forward.
pub fn app_process_names(agent_type: &str) -> &'static [&'static str] {
    match agent_type {
        "cursor" => &["Cursor"],
        "windsurf" => &["Windsurf"],
        "antigravity" => &["Antigravity"],
        "claude-desktop" => &["Claude"],
        "trae" => &["Trae"],
        "kiro" => &["Kiro"],
        "qoder" => &["Qoder"],
        "copilot" => &["Code", "Code - Insiders"],
        _ => &[],
    }
}

pub fn agent_host(agent_type: &str) -> AgentHost {
    if app_process_names(agent_type).is_empty() {
        AgentHost::Terminal
    } else {
        AgentHost::App
    }
}

/// The app a session runs inside, by the id `win_ops::origin` gives it, as the notch names it.
fn app_label(app: &str) -> &'static str {
    match app {
        "claude-app" => "Claude",
        "codex-app" => "Codex",
        "cursor" => "Cursor",
        "vscode" => "VS Code",
        "windsurf" => "Windsurf",
        "antigravity" => "Antigravity",
        "trae" => "Trae",
        "kiro" => "Kiro",
        "qoder" => "Qoder",
        _ => "app",
    }
}

/// Process names (exe without `.exe`) of the app with that id.
fn app_window_processes(app: &str) -> &'static [&'static str] {
    match app {
        "claude-app" => &["Claude"],
        "codex-app" => &["Codex"],
        "cursor" => &["Cursor"],
        "vscode" => &["Code", "Code - Insiders"],
        "windsurf" => &["Windsurf"],
        "antigravity" => &["Antigravity"],
        "trae" => &["Trae"],
        "kiro" => &["Kiro"],
        "qoder" => &["Qoder"],
        _ => &[],
    }
}

/// The tab a session is listed on: where it runs (learned from the process that sent its
/// hooks), else what its agent usually runs in.
pub fn session_host(s: &AgentSession) -> AgentHost {
    match &s.origin {
        Some(o) if o.app.is_some() => AgentHost::App,
        Some(_) => AgentHost::Terminal,
        None => agent_host(&s.agent_type),
    }
}

/// What "Show" does for a session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShowPlan {
    /// Bring this window forward, then open the link that switches its app to the session.
    Window { hwnd: usize, link: Option<String> },
    /// Open the link: the app comes forward on the session.
    Link(String),
    /// Bring forward the window of an app with one of these process names.
    App(&'static [&'static str]),
    /// Find the session's terminal window.
    Terminal,
}

pub fn show_plan(s: &AgentSession) -> ShowPlan {
    if let Some(o) = &s.origin {
        if let Some(hwnd) = o.window {
            return ShowPlan::Window {
                hwnd,
                link: o.link.clone(),
            };
        }
        if let Some(link) = &o.link {
            return ShowPlan::Link(link.clone());
        }
        let procs = o.app.as_deref().map_or(&[][..], app_window_processes);
        return if procs.is_empty() {
            ShowPlan::Terminal
        } else {
            ShowPlan::App(procs)
        };
    }
    let procs = app_process_names(&s.agent_type);
    if procs.is_empty() {
        ShowPlan::Terminal
    } else {
        ShowPlan::App(procs)
    }
}

/// Card heading: the task the session works on, else its folder, else the agent's name.
pub fn card_title(s: &AgentSession) -> String {
    s.named_title
        .clone()
        .filter(|t| !t.is_empty())
        .or_else(|| s.title.clone().filter(|t| !t.is_empty()))
        .or_else(|| (!s.name.is_empty()).then(|| s.name.clone()))
        .unwrap_or_else(|| agent_label(&s.agent_type).to_string())
}

/// What "Show" brings forward: the app by name, or the session's terminal.
pub fn jump_target(s: &AgentSession) -> &'static str {
    match session_host(s) {
        AgentHost::App => s
            .origin
            .as_ref()
            .and_then(|o| o.app.as_deref())
            .map_or_else(|| agent_label(&s.agent_type), app_label),
        AgentHost::Terminal => "terminal",
    }
}

/// `text` cut to at most `max` characters, ending in an ellipsis when cut. Card text wraps,
/// so one-line fields are fitted before they are drawn.
pub fn fit_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let cut: String = text.chars().take(max.saturating_sub(1)).collect();
    format!("{}…", cut.trim_end())
}

// The palette: Winsur's monochrome brand (the zinc scale its Electron UI used, accent
// #e4e4e7), amber only for "needs you", red only for errors. Agents and apps bring their own
// colour through their icons; the interface adds none.
/// Primary text, and the working state.
pub const INK: u32 = 0xFFF4_F4F5;
/// Secondary text.
pub const INK2: u32 = 0xFFA1_A1AA;
/// Tertiary text: still 5:1 on the card colour.
pub const INK3: u32 = 0xFF8A_8A93;
/// Quiet marks: done and offline dots.
pub const MUTED: u32 = 0xFF52_525B;
/// Needs you: a permission, a question, a plan, a busy port.
pub const AMBER: u32 = 0xFFFB_BF24;
/// Errors.
pub const RED: u32 = 0xFFF8_7171;

/// 0: needs you (a permission, question or plan); 1: working; 2: everything else.
fn urgency(s: &AgentSession) -> u8 {
    if s.pending_permission.is_some() || s.pending_question.is_some() || s.pending_plan.is_some() {
        0
    } else if s.status == "thinking" {
        1
    } else {
        2
    }
}

/// How the pill names a session: its folder, else its agent.
fn pill_name(s: &AgentSession) -> String {
    if s.name.is_empty() {
        agent_label(&s.agent_type).to_string()
    } else {
        s.name.clone()
    }
}

/// How long the "done" flash on the collapsed pill lasts.
const DONE_FLASH_MS: f32 = 1400.0;
/// The working pulse breathes once every 1.8 s.
const PULSE_RAD_PER_S: f32 = std::f32::consts::TAU / 1.8;
/// Within this distance (DIP) and speed (DIP/s) of its target, an axis snaps and rests.
const SETTLE_DIP: f32 = 0.35;
const SETTLE_SPEED: f32 = 6.0;

fn axis_settled(pos: f32, vel: f32, target: f32) -> bool {
    (target - pos).abs() <= SETTLE_DIP && vel.abs() <= SETTLE_SPEED
}

/// One axis of the panel's size as a damped spring, integrated in steps of at most 4 ms so it
/// moves the same at any frame rate. Growing is slightly underdamped (about 2% overshoot, the
/// panel "lands"); shrinking is critically damped, so the pill never dips under its size and
/// clips its text. Both settle in about 0.3 s.
fn spring_axis(pos: &mut f32, vel: &mut f32, target: f32, growing: bool, dt: f32) -> bool {
    if axis_settled(*pos, *vel, target) {
        let moved = *pos != target;
        *pos = target;
        *vel = 0.0;
        return moved;
    }
    let (w0, zeta) = if growing { (22.0, 0.78) } else { (27.0, 1.0) };
    let steps = (dt / 0.004).ceil().max(1.0);
    let h = dt / steps;
    for _ in 0..steps as u32 {
        let accel = w0 * w0 * (target - *pos) - 2.0 * zeta * w0 * *vel;
        *vel += accel * h;
        *pos += *vel * h;
    }
    if axis_settled(*pos, *vel, target) {
        *pos = target;
        *vel = 0.0;
    }
    true
}

fn duration_label(ms: i64) -> Option<String> {
    let mins = ms.max(0) / 60_000;
    match mins {
        0 => None,
        1..=59 => Some(format!("{mins}m")),
        _ => Some(format!("{}h", mins / 60)),
    }
}

fn now_epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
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
    /// Time left of the "done" flash on the collapsed pill, in ms.
    pub done_flash_ms: f32,
    /// Size animation velocity, in DIP per second.
    pub vel_w: f32,
    pub vel_h: f32,
    /// Whether each axis is growing toward its target (a little bounce) or shrinking
    /// (critically damped), decided when its target moves.
    grow_w: bool,
    grow_h: bool,
    last_target_w: f32,
    last_target_h: f32,
    pub visible: bool,
    /// Which agents the expanded notch lists: terminal CLIs or desktop apps.
    pub host_tab: AgentHost,
    /// Session id -> (status, epoch ms when the notch first saw that status).
    pub status_since: HashMap<String, (String, i64)>,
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
            done_flash_ms: 0.0,
            vel_w: 0.0,
            vel_h: 0.0,
            grow_w: true,
            grow_h: true,
            last_target_w: 0.0,
            last_target_h: 0.0,
            visible: true,
            host_tab: AgentHost::Terminal,
            status_since: HashMap::new(),
        }
    }

    /// Sessions on the selected tab, in backend order.
    /// The current tab's sessions, the ones that need you first, then those working, then the
    /// rest; most recent first within each.
    pub fn visible_sessions(&self) -> Vec<&AgentSession> {
        let mut list: Vec<&AgentSession> = self
            .sessions
            .iter()
            .filter(|s| session_host(s) == self.host_tab)
            .collect();
        list.sort_by_key(|s| urgency(s));
        list
    }

    /// `(terminal sessions, app sessions)`.
    pub fn host_counts(&self) -> (usize, usize) {
        let apps = self
            .sessions
            .iter()
            .filter(|s| session_host(s) == AgentHost::App)
            .count();
        (self.sessions.len() - apps, apps)
    }

    pub fn host_has_pending(&self, host: AgentHost) -> bool {
        self.sessions.iter().any(|s| {
            session_host(s) == host
                && (s.pending_permission.is_some()
                    || s.pending_question.is_some()
                    || s.pending_plan.is_some())
        })
    }

    /// "Working for 3m · Bash", "Done 12m ago": how long the session has been in its status.
    pub fn status_detail(&self, s: &AgentSession, now_ms: i64) -> String {
        let since = self
            .status_since
            .get(&s.id)
            .filter(|(status, _)| status == &s.status)
            .map_or(now_ms, |(_, at)| *at);
        let held_for = duration_label(now_ms - since);
        match s.status.as_str() {
            "thinking" => {
                let head =
                    held_for.map_or_else(|| "Working".to_string(), |d| format!("Working for {d}"));
                match s.last_tool.as_deref() {
                    Some(tool) if !tool.is_empty() && tool != "prompt" => {
                        format!("{head} · {tool}")
                    }
                    _ => head,
                }
            }
            "idle" => {
                held_for.map_or_else(|| "Done just now".to_string(), |d| format!("Done {d} ago"))
            }
            "waiting" => "Waiting".into(),
            "error" => "Error".into(),
            _ => "Offline".into(),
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
        self.apply_sessions_at(next, now_epoch_ms())
    }

    /// `apply_sessions` with the clock passed in.
    pub fn apply_sessions_at(
        &mut self,
        next: Vec<AgentSession>,
        now_ms: i64,
    ) -> Option<NotifyKind> {
        let was_any_pending = self.has_any_pending();
        let mut notify = None;
        // The tab of the session that most recently started needing the user.
        let mut attention_host = None;

        let mut since = HashMap::with_capacity(next.len());
        for s in &next {
            let at = match self.status_since.get(&s.id) {
                Some((status, at)) if status == &s.status => *at,
                Some(_) => now_ms,
                // First sight: its last event is the best guess at when this status began.
                None if s.last_event_ms > 0 => s.last_event_ms.min(now_ms),
                None => now_ms,
            };
            since.insert(s.id.clone(), (s.status.clone(), at));
        }
        self.status_since = since;

        for s in &next {
            let cur_perm = s.pending_permission.is_some();
            let cur_q = s.pending_question.is_some() && s.status == "waiting";
            let cur_plan = s.pending_plan.is_some() && s.status == "waiting";
            let became_pending = match self.prev_snapshot.get(&s.id) {
                Some((_, prev_perm, prev_q, prev_plan)) => {
                    (cur_perm && !*prev_perm) || (cur_plan && !*prev_plan) || (cur_q && !*prev_q)
                }
                None => cur_perm || cur_plan || cur_q,
            };
            if became_pending {
                attention_host = Some(session_host(s));
            }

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
        if let Some(host) = attention_host {
            self.host_tab = host;
        }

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
            self.done_flash_ms = DONE_FLASH_MS;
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

    /// Anything moving: a size transition, or an ambient effect (the working pulse, the done
    /// flash), which the window may draw at a lower frame rate.
    pub fn needs_animation(&self) -> bool {
        self.is_transitioning()
            || self.has_any_pending()
            || self.working_count() > 0
            || self.done_flash_ms > 0.0
    }

    /// The panel is changing size: draw every display refresh.
    pub fn is_transitioning(&self) -> bool {
        !axis_settled(self.current_w, self.vel_w, self.target_w)
            || !axis_settled(self.current_h, self.vel_h, self.target_h)
    }

    /// Advances every animation by `dt_ms` of real time. True when something changed.
    pub fn step_animation(&mut self, dt_ms: f32) -> bool {
        let dt = (dt_ms / 1000.0).clamp(0.0, 0.05);
        if (self.target_w - self.last_target_w).abs() > 1.0 {
            self.grow_w = self.target_w > self.current_w;
            self.last_target_w = self.target_w;
        }
        if (self.target_h - self.last_target_h).abs() > 1.0 {
            self.grow_h = self.target_h > self.current_h;
            self.last_target_h = self.target_h;
        }
        let mut changed = spring_axis(
            &mut self.current_w,
            &mut self.vel_w,
            self.target_w,
            self.grow_w,
            dt,
        );
        changed |= spring_axis(
            &mut self.current_h,
            &mut self.vel_h,
            self.target_h,
            self.grow_h,
            dt,
        );
        if self.has_any_pending() || self.working_count() > 0 {
            self.pulse_phase = (self.pulse_phase + dt * PULSE_RAD_PER_S) % std::f32::consts::TAU;
            changed = true;
        } else if self.pulse_phase != 0.0 {
            self.pulse_phase = 0.0;
            changed = true;
        }
        if self.done_flash_ms > 0.0 {
            self.done_flash_ms = (self.done_flash_ms - dt_ms).max(0.0);
            changed = true;
        }
        changed
    }

    /// The pill's line: what is happening, the most urgent first, and the app's name only
    /// when there is nothing to report. Returns `(text, text colour, dot colour)`.
    pub fn collapsed_summary(&self) -> (String, u32, u32) {
        let waiting: Vec<&AgentSession> =
            self.sessions.iter().filter(|s| urgency(s) == 0).collect();
        match waiting.as_slice() {
            [] => {}
            [one] if one.pending_permission.is_some() => {
                return (format!("{} needs you", pill_name(one)), AMBER, AMBER);
            }
            [one] => return (format!("{} asks you", pill_name(one)), AMBER, AMBER),
            many => return (format!("{} agents need you", many.len()), AMBER, AMBER),
        }
        let working: Vec<&AgentSession> = self
            .sessions
            .iter()
            .filter(|s| s.status == "thinking")
            .collect();
        match working.as_slice() {
            [] => {}
            [one] => {
                return (format!("{} is working", pill_name(one)), INK, INK);
            }
            many => {
                return (format!("{} agents working", many.len()), INK, INK);
            }
        }
        let done: Vec<&AgentSession> = self
            .sessions
            .iter()
            .filter(|s| s.status != "disconnected")
            .collect();
        match done.as_slice() {
            [] => {}
            [one] => {
                return (format!("{} is done", pill_name(one)), INK2, MUTED);
            }
            many => {
                return (format!("{} agents done", many.len()), INK2, MUTED);
            }
        }
        if self.settings.bind_error.is_some() {
            return (
                format!("Port {} is busy", self.settings.http_port),
                AMBER,
                AMBER,
            );
        }
        ("Winsur".into(), INK3, MUTED)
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
    use agent::port::session::{PendingPermission, SessionOrigin};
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
            title: None,
            waiting_tool: None,
            origin: None,
            named_title: None,
        }
    }

    fn typed(id: &str, agent_type: &str, status: &str) -> AgentSession {
        AgentSession {
            agent_type: agent_type.into(),
            ..make_session(id, status, false)
        }
    }

    const MIN: i64 = 60_000;

    #[test]
    fn desktop_apps_and_terminal_clis_land_on_different_tabs() {
        for app in [
            "cursor",
            "windsurf",
            "antigravity",
            "claude-desktop",
            "trae",
            "kiro",
        ] {
            assert_eq!(agent_host(app), AgentHost::App, "{app}");
            assert!(
                !app_process_names(app).is_empty(),
                "{app} needs a process to jump to"
            );
        }
        for cli in [
            "claude-code",
            "codex",
            "grok-build",
            "gemini",
            "opencode",
            "unknown",
        ] {
            assert_eq!(agent_host(cli), AgentHost::Terminal, "{cli}");
        }
    }

    #[test]
    fn each_tab_lists_only_its_own_sessions() {
        let mut st = IslandState::default();
        st.apply_sessions_at(
            vec![
                typed("t1", "claude-code", "thinking"),
                typed("a1", "cursor", "thinking"),
                typed("t2", "codex", "idle"),
            ],
            0,
        );
        assert_eq!(st.host_counts(), (2, 1));
        let ids = |st: &IslandState| -> Vec<String> {
            st.visible_sessions().iter().map(|s| s.id.clone()).collect()
        };
        assert_eq!(st.host_tab, AgentHost::Terminal);
        assert_eq!(ids(&st), ["t1", "t2"]);
        st.host_tab = AgentHost::App;
        assert_eq!(ids(&st), ["a1"]);
    }

    #[test]
    fn a_new_permission_switches_to_the_tab_that_needs_you() {
        let mut st = IslandState::default();
        st.apply_sessions_at(vec![typed("t1", "claude-code", "thinking")], 0);
        assert_eq!(st.host_tab, AgentHost::Terminal);

        let mut asking = typed("a1", "cursor", "waiting");
        asking.pending_question = Some("Which port?".into());
        st.apply_sessions_at(vec![typed("t1", "claude-code", "thinking"), asking], MIN);
        assert_eq!(st.host_tab, AgentHost::App);
        assert!(st.host_has_pending(AgentHost::App));
        assert!(!st.host_has_pending(AgentHost::Terminal));
    }

    #[test]
    fn status_line_says_how_long_a_session_has_worked_or_been_done() {
        let mut st = IslandState::default();
        st.apply_sessions_at(vec![typed("s1", "claude-code", "idle")], 0);
        st.apply_sessions_at(vec![typed("s1", "claude-code", "thinking")], 10 * MIN);
        let s = &st.sessions[0];
        assert_eq!(st.status_detail(s, 10 * MIN + 20_000), "Working · Bash");
        assert_eq!(st.status_detail(s, 13 * MIN), "Working for 3m · Bash");

        // Unchanged status keeps its start time.
        st.apply_sessions_at(vec![typed("s1", "claude-code", "thinking")], 14 * MIN);
        assert_eq!(
            st.status_detail(&st.sessions[0], 15 * MIN),
            "Working for 5m · Bash"
        );

        st.apply_sessions_at(vec![typed("s1", "claude-code", "idle")], 20 * MIN);
        let s = &st.sessions[0];
        assert_eq!(st.status_detail(s, 20 * MIN + 5_000), "Done just now");
        assert_eq!(st.status_detail(s, 32 * MIN), "Done 12m ago");
        assert_eq!(st.status_detail(s, 20 * MIN + 125 * MIN), "Done 2h ago");
    }

    #[test]
    fn card_title_prefers_the_task_then_the_folder() {
        let mut s = typed("s1", "claude-code", "thinking");
        assert_eq!(card_title(&s), "winsur-rust");
        s.title = Some("Rate limit the login endpoint".into());
        assert_eq!(card_title(&s), "Rate limit the login endpoint");
        s.title = None;
        s.name = String::new();
        assert_eq!(card_title(&s), "Claude");
    }

    #[test]
    fn fit_chars_cuts_long_text_with_an_ellipsis() {
        assert_eq!(fit_chars("short", 10), "short");
        assert_eq!(
            fit_chars("Rate limit the login endpoint", 12),
            "Rate limit…"
        );
        assert_eq!(
            fit_chars("Rate limit the login endpoint", 12)
                .chars()
                .count(),
            11
        );
    }

    fn in_app(id: &str, agent_type: &str, app: Option<&str>) -> AgentSession {
        AgentSession {
            origin: Some(SessionOrigin {
                app: app.map(Into::into),
                window: Some(0x50),
                ..Default::default()
            }),
            ..typed(id, agent_type, "thinking")
        }
    }

    #[test]
    fn where_a_session_runs_decides_its_tab_not_which_agent_it_is() {
        assert_eq!(
            session_host(&in_app("a", "claude-code", Some("claude-app"))),
            AgentHost::App
        );
        assert_eq!(
            session_host(&in_app("b", "codex", Some("codex-app"))),
            AgentHost::App
        );
        assert_eq!(
            session_host(&in_app("c", "claude-code", Some("cursor"))),
            AgentHost::App
        );
        // An app maker's CLI agent run in a terminal is a terminal session.
        assert_eq!(
            session_host(&in_app("d", "cursor", None)),
            AgentHost::Terminal
        );
        // Where it runs is unknown: the agent decides, as before.
        assert_eq!(session_host(&typed("e", "cursor", "idle")), AgentHost::App);
        assert_eq!(
            session_host(&typed("f", "claude-code", "idle")),
            AgentHost::Terminal
        );
    }

    #[test]
    fn claude_code_in_the_claude_app_is_listed_under_apps() {
        let mut st = IslandState::default();
        st.apply_sessions_at(
            vec![
                in_app("a", "claude-code", Some("claude-app")),
                typed("t", "claude-code", "thinking"),
            ],
            0,
        );
        assert_eq!(st.host_counts(), (1, 1));
        st.host_tab = AgentHost::App;
        let ids: Vec<&str> = st
            .visible_sessions()
            .iter()
            .map(|s| s.id.as_str())
            .collect();
        assert_eq!(ids, ["a"]);
    }

    #[test]
    fn an_app_session_that_needs_you_opens_the_apps_tab() {
        let mut st = IslandState::default();
        let mut s = in_app("a", "claude-code", Some("claude-app"));
        s.pending_permission = make_session("x", "waiting", true).pending_permission;
        s.status = "waiting".into();
        st.apply_sessions_at(vec![s], 0);
        assert_eq!(st.host_tab, AgentHost::App);
    }

    #[test]
    fn show_names_the_app_the_session_runs_in() {
        assert_eq!(
            jump_target(&in_app("a", "claude-code", Some("claude-app"))),
            "Claude"
        );
        assert_eq!(
            jump_target(&in_app("b", "codex", Some("codex-app"))),
            "Codex"
        );
        assert_eq!(
            jump_target(&in_app("c", "claude-code", Some("vscode"))),
            "VS Code"
        );
        assert_eq!(jump_target(&in_app("d", "cursor", None)), "terminal");
    }

    #[test]
    fn show_brings_the_sessions_own_window_forward_then_opens_its_link() {
        let link = "claude://code/continue?session=local_x".to_string();
        let mut s = in_app("a", "claude-code", Some("claude-app"));
        s.origin.as_mut().unwrap().link = Some(link.clone());
        assert_eq!(
            show_plan(&s),
            ShowPlan::Window {
                hwnd: 0x50,
                link: Some(link.clone())
            }
        );
        s.origin.as_mut().unwrap().window = None;
        assert_eq!(show_plan(&s), ShowPlan::Link(link));

        let mut s = in_app("b", "claude-code", Some("cursor"));
        s.origin.as_mut().unwrap().window = None;
        assert_eq!(show_plan(&s), ShowPlan::App(&["Cursor"]));
        assert_eq!(
            show_plan(&in_app("c", "claude-code", None)),
            ShowPlan::Window {
                hwnd: 0x50,
                link: None
            }
        );
        // Where it runs is unknown: as before.
        assert_eq!(
            show_plan(&typed("d", "cursor", "idle")),
            ShowPlan::App(&["Cursor"])
        );
        assert_eq!(
            show_plan(&typed("e", "claude-code", "idle")),
            ShowPlan::Terminal
        );
    }

    #[test]
    fn the_name_an_agent_gives_a_session_comes_before_its_first_prompt() {
        let mut s = typed("s1", "claude-code", "thinking");
        s.title = Some("can you look at the login thing".into());
        s.named_title = Some("Login rate limit".into());
        assert_eq!(card_title(&s), "Login rate limit");
    }

    #[test]
    fn jump_target_names_the_app_or_says_terminal() {
        assert_eq!(jump_target(&typed("a", "cursor", "idle")), "Cursor");
        assert_eq!(jump_target(&typed("t", "codex", "idle")), "terminal");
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
        assert!(st.done_flash_ms > 0.0);
    }

    /// Runs the size animation at a fixed frame interval until it settles. Returns the time it
    /// took (ms), the first frame's progress and the largest overshoot past the target, both as
    /// fractions of the distance.
    fn run_motion(from: f32, to: f32, frame_ms: f32) -> (f32, f32, f32) {
        let mut st = IslandState {
            current_h: from,
            target_h: from,
            current_w: 300.0,
            target_w: 300.0,
            ..IslandState::default()
        };
        st.step_animation(frame_ms);
        st.target_h = to;
        let (dist, mut t, mut first, mut over) = (to - from, 0.0, None, 0.0f32);
        while st.is_transitioning() {
            st.step_animation(frame_ms);
            t += frame_ms;
            let progress = (st.current_h - from) / dist;
            first.get_or_insert(progress);
            over = over.max(progress - 1.0);
            assert!(t < 2000.0, "never settled");
        }
        assert_eq!(st.current_h, to);
        (t, first.unwrap_or(1.0), over)
    }

    #[test]
    fn transitions_settle_in_about_a_third_of_a_second_at_any_frame_rate() {
        for (from, to) in [(38.0, 320.0), (320.0, 38.0)] {
            let times: Vec<f32> = [8.33, 16.67, 33.33]
                .iter()
                .map(|&f| run_motion(from, to, f).0)
                .collect();
            for &t in &times {
                assert!((220.0..=420.0).contains(&t), "{from}->{to}: {times:?}");
            }
            let spread = times.iter().cloned().fold(0.0, f32::max)
                - times.iter().cloned().fold(f32::MAX, f32::min);
            assert!(spread <= 40.0, "frame rate changes the timing: {times:?}");
        }
    }

    #[test]
    fn motion_starts_from_rest_instead_of_jumping() {
        let (_, first, _) = run_motion(38.0, 320.0, 16.67);
        assert!(
            first < 0.12,
            "first frame already {:.0}% of the way",
            first * 100.0
        );
    }

    #[test]
    fn expanding_overshoots_a_little_and_collapsing_never_dips_under() {
        let (_, _, over) = run_motion(38.0, 320.0, 16.67);
        assert!((0.01..=0.04).contains(&over), "expand overshoot {over}");
        let (_, _, over) = run_motion(320.0, 38.0, 16.67);
        assert!(over <= 0.0005, "collapse overshoot {over}");
    }

    #[test]
    fn ambient_animation_is_not_a_transition() {
        let mut st = IslandState::default();
        st.apply_sessions(vec![make_session("s1", "thinking", false)]);
        st.current_w = st.target_w;
        st.current_h = st.target_h;
        st.step_animation(16.67);
        assert!(!st.is_transitioning());
        assert!(st.needs_animation(), "the working pulse still animates");
    }

    #[test]
    fn the_done_flash_lasts_the_same_time_at_any_frame_rate() {
        for frame_ms in [8.33f32, 16.67, 33.33] {
            let mut st = IslandState::default();
            st.apply_sessions(vec![make_session("s1", "thinking", false)]);
            st.apply_sessions(vec![make_session("s1", "idle", false)]);
            let mut t = 0.0;
            while st.done_flash_ms > 0.0 {
                st.step_animation(frame_ms);
                t += frame_ms;
            }
            assert!((1300.0..=1450.0).contains(&t), "{frame_ms}: {t}");
        }
    }

    fn named(id: &str, name: &str, status: &str, perm: bool) -> AgentSession {
        AgentSession {
            name: name.into(),
            ..make_session(id, status, perm)
        }
    }

    #[test]
    fn the_pill_says_what_is_happening_instead_of_the_apps_name() {
        let summary = |sessions: Vec<AgentSession>| {
            let mut st = IslandState::default();
            st.apply_sessions(sessions);
            st.collapsed_summary().0
        };
        assert_eq!(summary(vec![]), "Winsur");
        assert_eq!(
            summary(vec![named("a", "api", "waiting", true)]),
            "api needs you"
        );
        let mut asks = named("a", "api", "waiting", false);
        asks.pending_question = Some("Postgres or SQLite?".into());
        assert_eq!(summary(vec![asks]), "api asks you");
        assert_eq!(
            summary(vec![
                named("a", "api", "waiting", true),
                named("b", "web", "waiting", true)
            ]),
            "2 agents need you"
        );
        assert_eq!(
            summary(vec![named("a", "api", "thinking", false)]),
            "api is working"
        );
        assert_eq!(
            summary(vec![
                named("a", "api", "thinking", false),
                named("b", "web", "thinking", false)
            ]),
            "2 agents working"
        );
        assert_eq!(
            summary(vec![named("a", "api", "idle", false)]),
            "api is done"
        );
    }

    #[test]
    fn the_notch_speaks_in_its_monochrome_brand_and_amber_only_when_it_needs_you() {
        let allowed = [INK, INK2, INK3, MUTED, AMBER, RED];
        let mut asks = named("q", "api", "waiting", false);
        asks.pending_question = Some("Postgres or SQLite?".into());
        for sessions in [
            vec![],
            vec![named("a", "api", "thinking", false)],
            vec![named("a", "api", "idle", false)],
            vec![named("a", "api", "waiting", true)],
            vec![asks],
        ] {
            let mut st = IslandState::default();
            st.apply_sessions(sessions);
            let (text, _, dot) = st.collapsed_summary();
            assert!(allowed.contains(&dot), "pill dot #{dot:08X} for {text:?}");
            let (_, text_col, _) = st.collapsed_summary();
            assert!(
                allowed.contains(&text_col),
                "pill text #{text_col:08X} for {text:?}"
            );
        }
    }

    #[test]
    fn a_question_turns_the_pill_amber_like_a_permission() {
        let mut st = IslandState::default();
        let mut asks = named("a", "api", "waiting", false);
        asks.pending_question = Some("Postgres or SQLite?".into());
        st.apply_sessions(vec![asks]);
        let (_, text, dot) = st.collapsed_summary();
        assert_eq!((text, dot), (0xFFFB_BF24, 0xFFFB_BF24));
    }

    #[test]
    fn sessions_that_need_you_come_first_then_working_then_done() {
        let mut st = IslandState::default();
        st.apply_sessions_at(
            vec![
                named("done", "web", "idle", false),
                named("work", "infra", "thinking", false),
                named("perm", "api", "waiting", true),
            ],
            0,
        );
        let ids: Vec<&str> = st
            .visible_sessions()
            .iter()
            .map(|s| s.id.as_str())
            .collect();
        assert_eq!(ids, ["perm", "work", "done"]);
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
