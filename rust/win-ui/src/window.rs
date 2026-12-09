//! Win32 `WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW` Dynamic Island window, tray icon, and event loop.

use std::ffi::c_void;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Arc, mpsc};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForSystem, GetDpiForWindow,
    GetSystemMetricsForDpi, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_BACK,
    VK_CONTROL, VK_ESCAPE, VK_RETURN,
};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu,
    DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW, GetWindowLongPtrW, HICON,
    HWND_NOTOPMOST, HWND_TOPMOST, IDI_APPLICATION, LoadCursorW, LoadIconW, MF_STRING, MSG,
    PostMessageW, PostQuitMessage, RegisterClassExW, SW_HIDE, SW_SHOW, SW_SHOWNOACTIVATE,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetForegroundWindow, SetTimer, SetWindowLongPtrW,
    SetWindowPos, ShowWindow, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TrackPopupMenu, TranslateMessage,
    WM_APP, WM_CHAR, WM_COMMAND, WM_CREATE, WM_DESTROY, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONUP, WM_TIMER, WNDCLASSEXW, WS_EX_LAYERED,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
const WM_MOUSELEAVE: u32 = 0x02A3;
use windows::core::PCWSTR;

use crate::frame_clock::{FrameClock, Pace};
use crate::model::{
    ActiveInput, HitAction, IslandState, SettingsTab, TextFieldKind, WinsurBackend,
};
use crate::renderer::{
    D2dRenderer, EXPANDED_W, MARGIN_X, desktop_work_area, load_hicon_from_ico_bytes, wide_null,
};
use crate::sound::{SoundCue, play_cue};

const WM_APP_WAKE: u32 = WM_APP + 1;
const WM_APP_ASYNC_DONE: u32 = WM_APP + 2;
const WM_APP_TRAY: u32 = WM_APP + 3;
/// One animation frame, posted by the frame clock once per display refresh.
const WM_APP_FRAME: u32 = WM_APP + 4;

const TIMER_TICK_ID: usize = 2;

const MENU_TOGGLE_VIS: usize = 1001;
const MENU_TOGGLE_EXPAND: usize = 1002;
const MENU_INSTALL_HOOKS: usize = 1003;
const MENU_CLEAR: usize = 1004;
const MENU_QUIT: usize = 1005;

#[derive(Clone, Debug)]
pub struct UiWakeHandle {
    hwnd_raw: Arc<AtomicIsize>,
}

impl UiWakeHandle {
    pub fn new() -> Self {
        Self {
            hwnd_raw: Arc::new(AtomicIsize::new(0)),
        }
    }

    fn set_hwnd(&self, hwnd: HWND) {
        self.hwnd_raw.store(hwnd.0 as isize, Ordering::Release);
    }

    pub fn wake(&self) {
        let raw = self.hwnd_raw.load(Ordering::Acquire);
        if raw != 0 {
            let hwnd = HWND(raw as *mut c_void);
            // SAFETY: Thread-safe `PostMessageW` to custom `WM_APP_WAKE` message on UI window.
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_APP_WAKE, WPARAM(0), LPARAM(0));
            }
        }
    }
}

impl Default for UiWakeHandle {
    fn default() -> Self {
        Self::new()
    }
}

enum AsyncEvent {
    Status {
        text: String,
        is_err: bool,
        cue: Option<SoundCue>,
        refresh_hooks: bool,
        refresh_usage: bool,
        refresh_remotes: bool,
        clear_banner_only: bool,
    },
    RestoreAfterFocus {
        steal_focus: bool,
        banner: Option<(String, bool)>,
        cue: Option<SoundCue>,
    },
    ServerRebound {
        res: Result<u16, String>,
    },
}

struct WindowCtx<B: WinsurBackend> {
    hwnd: HWND,
    backend: Arc<B>,
    renderer: D2dRenderer,
    state: IslandState,
    async_tx: mpsc::Sender<AsyncEvent>,
    async_rx: mpsc::Receiver<AsyncEvent>,
    center_x: i32,
    win_x: i32,
    win_y: i32,
    phys_w: i32,
    phys_h: i32,
    dpi_scale: f32,
    mouse_down: bool,
    dragging: bool,
    drag_no_drag: bool,
    drag_start_cursor: POINT,
    drag_start_win_x: i32,
    drag_start_win_y: i32,
    clock: Option<FrameClock>,
    pace: Pace,
    last_frame: Option<std::time::Instant>,
    tracking_leave: bool,
    tray_icon: Option<HICON>,
}

impl<B: WinsurBackend> WindowCtx<B> {
    fn redraw(&mut self) {
        if !self.state.visible {
            return;
        }
        // Keep horizontal center anchored across pill/expanded width transitions while clamping to desktop.
        let prev_center = self.center_x;
        let next_phys_w = ((self.state.current_w + MARGIN_X * 2.0) * self.dpi_scale).round() as i32;
        let rc = desktop_work_area();
        let max_x = (rc.right - next_phys_w).max(rc.left);
        self.win_x = (prev_center - next_phys_w / 2).clamp(rc.left, max_x);

        if let Ok((pw, ph)) = self.renderer.render_and_present(
            self.hwnd,
            &mut self.state,
            self.win_x,
            self.win_y,
            self.dpi_scale,
        ) {
            self.phys_w = pw;
            self.phys_h = ph;
        }
        self.sync_frame_clock();
    }

    /// Asks the frame clock for frames at the pace the state needs: every refresh while the
    /// panel changes size, ~24 a second for ambient effects, none when still.
    fn sync_frame_clock(&mut self) {
        let pace = if !self.state.visible {
            Pace::Off
        } else if self.state.is_transitioning() {
            Pace::Transition
        } else if self.state.needs_animation() {
            Pace::Ambient
        } else {
            Pace::Off
        };
        let was = std::mem::replace(&mut self.pace, pace);
        let Some(clock) = &self.clock else {
            return;
        };
        clock.set(pace);
        if pace == Pace::Off {
            self.last_frame = None;
        } else if pace == Pace::Transition && was != Pace::Transition {
            // Answer the input in this refresh: the first frame steps one refresh ahead.
            self.last_frame =
                Some(std::time::Instant::now() - std::time::Duration::from_micros(16_667));
            clock.kick();
        }
    }

    fn on_frame(&mut self) {
        if let Some(clock) = &self.clock {
            clock.frame_handled();
        }
        let now = std::time::Instant::now();
        let dt_ms = self
            .last_frame
            .map_or(16.667, |t| now.duration_since(t).as_secs_f32() * 1000.0);
        self.last_frame = Some(now);
        if self.state.step_animation(dt_ms) {
            self.redraw();
        } else {
            self.sync_frame_clock();
        }
    }

    fn sync_from_backend(&mut self) {
        let next = self.backend.get_sessions();
        if let Some(cue) = self.state.apply_sessions(next) {
            play_cue(
                cue.into(),
                self.state.settings.sound_enabled,
                self.state.settings.sound_volume,
            );
        }
        self.state.settings = self.backend.get_settings();
        self.redraw();
    }

    fn hide_for_terminal_op(&mut self) {
        // SAFETY: Drops topmost and hides island cleanly so `SetForegroundWindow` & `SendInput` never target us.
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_NOTOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    fn restore_after_terminal_op(&mut self, steal_focus: bool) {
        self.state.visible = true;
        // SAFETY: Re-asserts screen-saver topmost overlay after Win32 focus/send completes.
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
            let _ = ShowWindow(
                self.hwnd,
                if steal_focus {
                    SW_SHOW
                } else {
                    SW_SHOWNOACTIVATE
                },
            );
        }
        self.redraw();
    }

    fn to_dip(&self, px: i32, py: i32) -> (f32, f32) {
        ((px as f32) / self.dpi_scale, (py as f32) / self.dpi_scale)
    }

    fn perform_action(&mut self, action: HitAction) {
        match action {
            HitAction::ExpandIsland => {
                self.state.is_expanded = true;
                self.sync_from_backend();
            }
            HitAction::CollapseIsland => {
                self.state.is_expanded = false;
                self.state.show_settings = false;
                self.state.active_input = None;
                self.redraw();
            }
            HitAction::ToggleSettings => {
                self.state.show_settings = !self.state.show_settings;
                self.state.active_input = None;
                self.state.scroll_y = 0.0;
                if self.state.show_settings {
                    self.refresh_settings_async(true, true, true);
                }
                self.redraw();
            }
            HitAction::SelectHost(host) => {
                self.state.host_tab = host;
                self.state.scroll_y = 0.0;
                self.redraw();
            }
            HitAction::SelectTab(tab) => {
                self.state.active_tab = tab;
                self.state.active_input = None;
                self.state.scroll_y = 0.0;
                match tab {
                    SettingsTab::Agents => self.refresh_settings_async(true, false, false),
                    SettingsTab::Usage => self.refresh_settings_async(false, true, false),
                    SettingsTab::Ssh => self.refresh_settings_async(false, false, true),
                    SettingsTab::Sound => {}
                }
                self.redraw();
            }
            HitAction::RetryServerBind => {
                let backend = Arc::clone(&self.backend);
                let tx = self.async_tx.clone();
                let hwnd_raw = self.hwnd.0 as usize;
                std::thread::spawn(move || {
                    let res = backend.retry_bind_server();
                    let _ = tx.send(AsyncEvent::ServerRebound { res });
                    unsafe {
                        let _ = PostMessageW(
                            Some(HWND(hwnd_raw as *mut c_void)),
                            WM_APP_ASYNC_DONE,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                });
            }
            HitAction::AllowPermission(sid) => {
                let _ = self.backend.respond_permission(&sid, "allow");
                play_cue(
                    SoundCue::Send,
                    self.state.settings.sound_enabled,
                    self.state.settings.sound_volume,
                );
                self.sync_from_backend();
            }
            HitAction::DenyPermission(sid) => {
                let _ = self.backend.respond_permission(&sid, "deny");
                self.sync_from_backend();
            }
            HitAction::ToggleComposer(sid) => {
                let cur = self
                    .state
                    .composer_open_for
                    .get(&sid)
                    .copied()
                    .unwrap_or(false);
                self.state.composer_open_for.insert(sid.clone(), !cur);
                if !cur {
                    self.state.active_input = Some(ActiveInput {
                        kind: TextFieldKind::AgentReply,
                        session_id: sid,
                        text: String::new(),
                    });
                    // SAFETY: Allow typing directly inside input box when opened by click.
                    unsafe {
                        let _ = SetForegroundWindow(self.hwnd);
                    }
                } else if self
                    .state
                    .active_input
                    .as_ref()
                    .is_some_and(|i| i.session_id == sid)
                {
                    self.state.active_input = None;
                }
                self.redraw();
            }
            HitAction::DismissAgent(sid) => {
                self.backend.dismiss_agent(&sid);
                self.state.composer_open_for.remove(&sid);
                self.sync_from_backend();
            }
            HitAction::DismissPlan(sid) => {
                self.backend.dismiss_plan(&sid);
                self.sync_from_backend();
            }
            HitAction::FocusInput(kind, sid) => {
                let existing = match kind {
                    TextFieldKind::SshName => self.state.ssh_name_buf.clone(),
                    TextFieldKind::SshHost => self.state.ssh_host_buf.clone(),
                    _ => self
                        .state
                        .active_input
                        .as_ref()
                        .filter(|i| i.kind == kind && i.session_id == sid)
                        .map(|i| i.text.clone())
                        .unwrap_or_default(),
                };
                self.state.active_input = Some(ActiveInput {
                    kind,
                    session_id: sid,
                    text: existing,
                });
                // SAFETY: Focus layered window on explicit input click so keyboard typing works.
                unsafe {
                    let _ = SetForegroundWindow(self.hwnd);
                }
                self.redraw();
            }
            HitAction::FocusTerminal(sid) => {
                self.hide_for_terminal_op();
                let backend = Arc::clone(&self.backend);
                let tx = self.async_tx.clone();
                let hwnd_raw = self.hwnd.0 as usize;
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(40));
                    let res = backend.focus_terminal(&sid);
                    let event = match res {
                        Ok(_) => AsyncEvent::RestoreAfterFocus {
                            steal_focus: false,
                            banner: None,
                            cue: Some(SoundCue::Jump),
                        },
                        Err(err) => AsyncEvent::RestoreAfterFocus {
                            steal_focus: true,
                            banner: Some((format!("Jump failed: {err}"), true)),
                            cue: Some(SoundCue::Error),
                        },
                    };
                    let _ = tx.send(event);
                    unsafe {
                        let _ = PostMessageW(
                            Some(HWND(hwnd_raw as *mut c_void)),
                            WM_APP_ASYNC_DONE,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                });
            }
            HitAction::SendQuestion(sid) => {
                let text = self
                    .state
                    .active_input
                    .as_ref()
                    .filter(|i| i.session_id == sid && i.kind == TextFieldKind::AgentReply)
                    .map(|i| i.text.trim().to_string())
                    .unwrap_or_default();
                if text.is_empty() {
                    self.state.status_banner = Some(("Type a message first".into(), true));
                    self.redraw();
                    return;
                }
                self.state.active_input = None;
                self.state.composer_open_for.insert(sid.clone(), false);
                self.hide_for_terminal_op();
                let backend = Arc::clone(&self.backend);
                let tx = self.async_tx.clone();
                let hwnd_raw = self.hwnd.0 as usize;
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(40));
                    let res = backend.reply_question(&sid, &text);
                    let event = match res {
                        Ok(_) => AsyncEvent::RestoreAfterFocus {
                            steal_focus: true,
                            banner: Some(("Sent to terminal".into(), false)),
                            cue: Some(SoundCue::Send),
                        },
                        Err(err) => AsyncEvent::RestoreAfterFocus {
                            steal_focus: true,
                            banner: Some((format!("Send failed: {err}"), true)),
                            cue: Some(SoundCue::Error),
                        },
                    };
                    let _ = tx.send(event);
                    unsafe {
                        let _ = PostMessageW(
                            Some(HWND(hwnd_raw as *mut c_void)),
                            WM_APP_ASYNC_DONE,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                });
            }
            HitAction::ApprovePlan(_) | HitAction::FeedbackPlan(_) => {}
            HitAction::InstallHooks { native_rust } => {
                self.state.status_banner = Some(("Installing hooks…".into(), false));
                self.redraw();
                let backend = Arc::clone(&self.backend);
                let tx = self.async_tx.clone();
                let hwnd_raw = self.hwnd.0 as usize;
                std::thread::spawn(move || {
                    let res = backend.install_hooks(native_rust);
                    let event = match res {
                        Ok(msg) => AsyncEvent::Status {
                            text: msg,
                            is_err: false,
                            cue: Some(SoundCue::Done),
                            refresh_hooks: true,
                            refresh_usage: false,
                            refresh_remotes: false,
                            clear_banner_only: false,
                        },
                        Err(e) => AsyncEvent::Status {
                            text: e,
                            is_err: true,
                            cue: Some(SoundCue::Error),
                            refresh_hooks: true,
                            refresh_usage: false,
                            refresh_remotes: false,
                            clear_banner_only: false,
                        },
                    };
                    let _ = tx.send(event);
                    unsafe {
                        let _ = PostMessageW(
                            Some(HWND(hwnd_raw as *mut c_void)),
                            WM_APP_ASYNC_DONE,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                });
            }
            HitAction::UninstallHooks => {
                self.state.status_banner = Some(("Removing hooks…".into(), false));
                self.redraw();
                let backend = Arc::clone(&self.backend);
                let tx = self.async_tx.clone();
                let hwnd_raw = self.hwnd.0 as usize;
                std::thread::spawn(move || {
                    let res = backend.uninstall_hooks();
                    let event = match res {
                        Ok(msg) => AsyncEvent::Status {
                            text: msg,
                            is_err: false,
                            cue: Some(SoundCue::Send),
                            refresh_hooks: true,
                            refresh_usage: false,
                            refresh_remotes: false,
                            clear_banner_only: false,
                        },
                        Err(e) => AsyncEvent::Status {
                            text: e,
                            is_err: true,
                            cue: Some(SoundCue::Error),
                            refresh_hooks: true,
                            refresh_usage: false,
                            refresh_remotes: false,
                            clear_banner_only: false,
                        },
                    };
                    let _ = tx.send(event);
                    unsafe {
                        let _ = PostMessageW(
                            Some(HWND(hwnd_raw as *mut c_void)),
                            WM_APP_ASYNC_DONE,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                });
            }
            HitAction::RefreshHooks => {
                self.refresh_settings_async(true, false, false);
            }
            HitAction::AddSshRemote => {
                let host = self.state.ssh_host_buf.trim().to_string();
                if host.is_empty() {
                    self.state.status_banner = Some(("Enter user@host first".into(), true));
                    self.redraw();
                    return;
                }
                let name = if self.state.ssh_name_buf.trim().is_empty() {
                    host.clone()
                } else {
                    self.state.ssh_name_buf.trim().to_string()
                };
                match self.backend.add_remote(&name, &host) {
                    Ok(remotes) => {
                        self.state.remotes = remotes;
                        self.state.ssh_name_buf.clear();
                        self.state.ssh_host_buf.clear();
                        self.state.active_input = None;
                        self.state.status_banner = Some((format!("Added {host}"), false));
                    }
                    Err(e) => {
                        self.state.status_banner = Some((e, true));
                    }
                }
                self.redraw();
            }
            HitAction::RemoveSshRemote(id) => {
                if let Ok(remotes) = self.backend.remove_remote(&id) {
                    self.state.remotes = remotes;
                }
                self.redraw();
            }
            HitAction::ToggleSound => {
                self.state.settings.sound_enabled = !self.state.settings.sound_enabled;
                self.backend.save_settings(&self.state.settings);
                self.redraw();
            }
            HitAction::VolumeDelta(delta) => {
                let cur = i16::from(self.state.settings.sound_volume) + i16::from(delta);
                self.state.settings.sound_volume = cur.clamp(0, 100) as u8;
                self.backend.save_settings(&self.state.settings);
                play_cue(
                    SoundCue::Jump,
                    self.state.settings.sound_enabled,
                    self.state.settings.sound_volume,
                );
                self.redraw();
            }
            HitAction::TestSound => {
                play_cue(
                    SoundCue::Done,
                    self.state.settings.sound_enabled,
                    self.state.settings.sound_volume,
                );
            }
            HitAction::ClearAllSessions => {
                self.backend.clear_all();
                self.state.composer_open_for.clear();
                self.state.active_input = None;
                self.state.status_banner = Some(("Cleared active agent cards".into(), false));
                self.sync_from_backend();
            }
        }
    }

    fn perform_plan_action(&mut self, sid: String, approve: bool) {
        let feedback = self
            .state
            .active_input
            .as_ref()
            .filter(|i| i.session_id == sid && i.kind == TextFieldKind::PlanFeedback)
            .map(|i| i.text.trim().to_string())
            .unwrap_or_default();
        self.state.active_input = None;
        self.hide_for_terminal_op();
        let backend = Arc::clone(&self.backend);
        let tx = self.async_tx.clone();
        let hwnd_raw = self.hwnd.0 as usize;
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(40));
            let res = backend.respond_plan(&sid, approve, &feedback);
            let event = match res {
                Ok(_) => AsyncEvent::RestoreAfterFocus {
                    steal_focus: true,
                    banner: Some((
                        if approve {
                            "Plan approved & sent".into()
                        } else {
                            "Plan feedback sent".into()
                        },
                        false,
                    )),
                    cue: Some(SoundCue::Send),
                },
                Err(err) => AsyncEvent::RestoreAfterFocus {
                    steal_focus: true,
                    banner: Some((format!("Plan send failed: {err}"), true)),
                    cue: Some(SoundCue::Error),
                },
            };
            let _ = tx.send(event);
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(hwnd_raw as *mut c_void)),
                    WM_APP_ASYNC_DONE,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        });
    }

    fn refresh_settings_async(&self, do_hooks: bool, do_usage: bool, do_remotes: bool) {
        let backend = Arc::clone(&self.backend);
        let tx = self.async_tx.clone();
        let hwnd_raw = self.hwnd.0 as usize;
        std::thread::spawn(move || {
            if do_hooks {
                let h = backend.check_hooks();
                let _ = tx.send(AsyncEvent::Status {
                    text: format!(
                        "{}/{} hosts connected ({} detected)",
                        h.installed,
                        h.hosts.len(),
                        h.detected
                    ),
                    is_err: false,
                    cue: None,
                    refresh_hooks: true,
                    refresh_usage: do_usage,
                    refresh_remotes: do_remotes,
                    clear_banner_only: true,
                });
            } else {
                let _ = tx.send(AsyncEvent::Status {
                    text: String::new(),
                    is_err: false,
                    cue: None,
                    refresh_hooks: false,
                    refresh_usage: do_usage,
                    refresh_remotes: do_remotes,
                    clear_banner_only: true,
                });
            }
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(hwnd_raw as *mut c_void)),
                    WM_APP_ASYNC_DONE,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        });
    }

    fn drain_async_events(&mut self) {
        let mut need_redraw = false;
        while let Ok(ev) = self.async_rx.try_recv() {
            match ev {
                AsyncEvent::Status {
                    text,
                    is_err,
                    cue,
                    refresh_hooks,
                    refresh_usage,
                    refresh_remotes,
                    clear_banner_only,
                } => {
                    if refresh_hooks {
                        self.state.hooks = self.backend.check_hooks();
                    }
                    if refresh_usage {
                        self.state.usage = self.backend.collect_usage();
                    }
                    if refresh_remotes {
                        self.state.remotes = self.backend.list_remotes();
                    }
                    if !clear_banner_only && !text.is_empty() {
                        self.state.status_banner = Some((text, is_err));
                    }
                    if let Some(c) = cue {
                        play_cue(
                            c,
                            self.state.settings.sound_enabled,
                            self.state.settings.sound_volume,
                        );
                    }
                    need_redraw = true;
                }
                AsyncEvent::RestoreAfterFocus {
                    steal_focus,
                    banner,
                    cue,
                } => {
                    if let Some(b) = banner {
                        self.state.status_banner = Some(b);
                    }
                    if let Some(c) = cue {
                        play_cue(
                            c,
                            self.state.settings.sound_enabled,
                            self.state.settings.sound_volume,
                        );
                    }
                    self.restore_after_terminal_op(steal_focus);
                    self.sync_from_backend();
                    need_redraw = false;
                }
                AsyncEvent::ServerRebound { res } => {
                    self.state.settings = self.backend.get_settings();
                    match res {
                        Ok(p) => {
                            self.state.status_banner =
                                Some((format!("Listening on 127.0.0.1:{p}"), false));
                        }
                        Err(e) => {
                            self.state.status_banner = Some((e, true));
                        }
                    }
                    need_redraw = true;
                }
            }
        }
        if need_redraw {
            self.redraw();
        }
    }

    fn handle_key_down(&mut self, vk: u16) {
        // Ctrl+V paste into active text input
        let ctrl_down = unsafe { GetKeyState(i32::from(VK_CONTROL.0)) < 0 };
        if ctrl_down && vk == b'V' as u16 && self.state.active_input.is_some() {
            if let Some(clip) = crate::renderer::clipboard_text() {
                for ch in clip.chars().filter(|c| !c.is_control()) {
                    self.state.push_char_to_active_input(ch);
                }
                self.redraw();
            }
            return;
        }
        if self.state.active_input.is_some() {
            match vk {
                x if x == VK_BACK.0 => {
                    self.state.backspace_active_input();
                    self.redraw();
                }
                x if x == VK_RETURN.0 => {
                    if let Some(inp) = self.state.active_input.clone() {
                        match inp.kind {
                            TextFieldKind::AgentReply => {
                                self.perform_action(HitAction::SendQuestion(inp.session_id));
                            }
                            TextFieldKind::PlanFeedback => {
                                self.perform_plan_action(inp.session_id, false);
                            }
                            TextFieldKind::SshName | TextFieldKind::SshHost => {
                                self.perform_action(HitAction::AddSshRemote);
                            }
                        }
                    }
                }
                x if x == VK_ESCAPE.0 => {
                    self.state.active_input = None;
                    self.redraw();
                }
                _ => {}
            }
            return;
        }

        // Global permission / collapse shortcuts
        let pending_sid = self
            .state
            .sessions
            .iter()
            .find(|s| s.pending_permission.is_some())
            .map(|s| s.id.clone());
        match vk {
            x if x == VK_RETURN.0 => {
                if let Some(sid) = pending_sid {
                    self.perform_action(HitAction::AllowPermission(sid));
                }
            }
            x if x == VK_ESCAPE.0 => {
                if let Some(sid) = pending_sid {
                    self.perform_action(HitAction::DenyPermission(sid));
                } else if self.state.is_expanded {
                    self.perform_action(HitAction::CollapseIsland);
                }
            }
            _ => {}
        }
    }

    fn show_tray_menu(&mut self) {
        // SAFETY: Standard Win32 `TrackPopupMenu` on UI thread.
        unsafe {
            let Ok(menu) = CreatePopupMenu() else {
                return;
            };
            let add_item = |id: usize, text: &str| {
                let w = wide_null(text);
                let _ = AppendMenuW(menu, MF_STRING, id, PCWSTR(w.as_ptr()));
            };
            add_item(
                MENU_TOGGLE_VIS,
                if self.state.visible {
                    "Hide Island"
                } else {
                    "Show Island"
                },
            );
            add_item(
                MENU_TOGGLE_EXPAND,
                if self.state.is_expanded {
                    "Collapse Panel"
                } else {
                    "Expand Panel"
                },
            );
            add_item(MENU_INSTALL_HOOKS, "Install Native Hooks");
            add_item(MENU_CLEAR, "Clear Active Cards");
            add_item(MENU_QUIT, "Quit Winsur");

            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(self.hwnd);
            let _ = TrackPopupMenu(
                menu,
                TPM_LEFTALIGN | TPM_BOTTOMALIGN,
                pt.x,
                pt.y,
                Some(0),
                self.hwnd,
                None,
            );
            let _ = DestroyMenu(menu);
        }
    }
}

fn dispatch_action<B: WinsurBackend>(ctx: &mut WindowCtx<B>, action: HitAction) {
    match action {
        HitAction::ApprovePlan(sid) => ctx.perform_plan_action(sid, true),
        HitAction::FeedbackPlan(sid) => ctx.perform_plan_action(sid, false),
        other => ctx.perform_action(other),
    }
}

unsafe extern "system" fn wnd_proc<B: WinsurBackend>(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_CREATE {
        let cs = unsafe {
            &*(lparam.0 as *const windows::Win32::UI::WindowsAndMessaging::CREATESTRUCTW)
        };
        unsafe {
            SetWindowLongPtrW(
                hwnd,
                windows::Win32::UI::WindowsAndMessaging::GWLP_USERDATA,
                cs.lpCreateParams as isize,
            );
        }
        return LRESULT(0);
    }

    let ptr =
        unsafe { GetWindowLongPtrW(hwnd, windows::Win32::UI::WindowsAndMessaging::GWLP_USERDATA) }
            as *mut WindowCtx<B>;
    if ptr.is_null() {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    let ctx = unsafe { &mut *ptr };

    match msg {
        WM_APP_WAKE => {
            ctx.sync_from_backend();
            LRESULT(0)
        }
        WM_APP_ASYNC_DONE => {
            ctx.drain_async_events();
            LRESULT(0)
        }
        WM_APP_FRAME => {
            ctx.on_frame();
            LRESULT(0)
        }
        WM_TIMER => {
            match wparam.0 {
                TIMER_TICK_ID if ctx.state.is_expanded && !ctx.state.sessions.is_empty() => {
                    ctx.redraw();
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if !ctx.tracking_leave {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                unsafe {
                    let _ = TrackMouseEvent(&mut tme);
                }
                ctx.tracking_leave = true;
            }
            if ctx.mouse_down && !ctx.drag_no_drag {
                let mut cur = POINT::default();
                unsafe {
                    let _ = GetCursorPos(&mut cur);
                }
                let dx = cur.x - ctx.drag_start_cursor.x;
                let dy = cur.y - ctx.drag_start_cursor.y;
                if !ctx.dragging && (dx.abs() >= 5 || dy.abs() >= 5) {
                    ctx.dragging = true;
                }
                if ctx.dragging {
                    let rc = desktop_work_area();
                    let next_x = (ctx.drag_start_win_x + dx)
                        .clamp(rc.left, (rc.right - ctx.phys_w).max(rc.left));
                    let next_y = (ctx.drag_start_win_y + dy)
                        .clamp(rc.top, (rc.bottom - ctx.phys_h).max(rc.top));
                    ctx.win_x = next_x;
                    ctx.win_y = next_y;
                    ctx.center_x = next_x + ctx.phys_w / 2;
                    unsafe {
                        let _ = SetWindowPos(
                            hwnd,
                            Some(HWND_TOPMOST),
                            ctx.win_x,
                            ctx.win_y,
                            0,
                            0,
                            SWP_NOSIZE | SWP_NOACTIVATE,
                        );
                    }
                }
                return LRESULT(0);
            }

            let px = (lparam.0 & 0xFFFF) as i16 as i32;
            let py = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let (dx, dy) = ctx.to_dip(px, py);
            let next_hover = ctx
                .state
                .hit_regions
                .iter()
                .rposition(|r| r.contains(dx, dy));
            if next_hover != ctx.state.hover_idx {
                ctx.state.hover_idx = next_hover;
                ctx.redraw();
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            ctx.tracking_leave = false;
            if ctx.state.hover_idx.is_some() {
                ctx.state.hover_idx = None;
                ctx.redraw();
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let px = (lparam.0 & 0xFFFF) as i16 as i32;
            let py = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            let (dx, dy) = ctx.to_dip(px, py);
            let hit_no_drag = ctx.state.hit_test(dx, dy).is_some_and(|r| r.is_no_drag);
            ctx.mouse_down = true;
            ctx.dragging = false;
            ctx.drag_no_drag = hit_no_drag;
            unsafe {
                let _ = GetCursorPos(&mut ctx.drag_start_cursor);
                let _ = SetCapture(hwnd);
            }
            ctx.drag_start_win_x = ctx.win_x;
            ctx.drag_start_win_y = ctx.win_y;
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if ctx.mouse_down {
                ctx.mouse_down = false;
                unsafe {
                    let _ = ReleaseCapture();
                }
                if !ctx.dragging {
                    let px = (lparam.0 & 0xFFFF) as i16 as i32;
                    let py = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                    let (dx, dy) = ctx.to_dip(px, py);
                    if let Some(hit) = ctx.state.hit_test(dx, dy).cloned() {
                        dispatch_action(ctx, hit.action);
                    }
                }
                ctx.dragging = false;
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            if ctx.state.is_expanded && ctx.state.max_scroll_y > 0.0 {
                let delta = ((wparam.0 >> 16) as u16) as i16;
                let step = -(f32::from(delta) / 120.0) * 32.0;
                ctx.state.scroll_y = (ctx.state.scroll_y + step).clamp(0.0, ctx.state.max_scroll_y);
                ctx.redraw();
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            ctx.handle_key_down(wparam.0 as u16);
            LRESULT(0)
        }
        WM_CHAR => {
            if ctx.state.active_input.is_some()
                && let Some(ch) = char::from_u32(wparam.0 as u32)
                && !ch.is_control()
            {
                ctx.state.push_char_to_active_input(ch);
                ctx.redraw();
            }
            LRESULT(0)
        }
        WM_APP_TRAY => {
            let ev = (lparam.0 & 0xFFFF) as u32;
            if ev == WM_LBUTTONUP {
                ctx.state.visible = !ctx.state.visible;
                unsafe {
                    let _ = ShowWindow(
                        hwnd,
                        if ctx.state.visible {
                            SW_SHOWNOACTIVATE
                        } else {
                            SW_HIDE
                        },
                    );
                }
                if ctx.state.visible {
                    ctx.redraw();
                }
            } else if ev == WM_RBUTTONUP {
                ctx.show_tray_menu();
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            match wparam.0 & 0xFFFF {
                MENU_TOGGLE_VIS => {
                    ctx.state.visible = !ctx.state.visible;
                    unsafe {
                        let _ = ShowWindow(
                            hwnd,
                            if ctx.state.visible {
                                SW_SHOWNOACTIVATE
                            } else {
                                SW_HIDE
                            },
                        );
                    }
                    if ctx.state.visible {
                        ctx.redraw();
                    }
                }
                MENU_TOGGLE_EXPAND => {
                    ctx.state.visible = true;
                    ctx.state.is_expanded = !ctx.state.is_expanded;
                    unsafe {
                        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                    }
                    ctx.sync_from_backend();
                }
                MENU_INSTALL_HOOKS => {
                    ctx.state.visible = true;
                    ctx.state.is_expanded = true;
                    ctx.perform_action(HitAction::InstallHooks { native_rust: true });
                }
                MENU_CLEAR => {
                    ctx.perform_action(HitAction::ClearAllSessions);
                }
                MENU_QUIT => unsafe {
                    let _ = DestroyWindow(hwnd);
                },
                _ => {}
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            let nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: 1,
                ..Default::default()
            };
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
                if let Some(ic) = ctx.tray_icon.take() {
                    let _ = DestroyIcon(ic);
                }
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

pub fn run_island<B: WinsurBackend>(
    backend: Arc<B>,
    wake_handle: UiWakeHandle,
    icon_bytes: Option<&'static [u8]>,
    start_expanded: bool,
) -> Result<(), String> {
    // SAFETY: Standard Win32 UI thread initialization & message loop.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);

        let renderer = D2dRenderer::new()?;
        let settings = backend.get_settings();
        let mut state = IslandState::new(settings);
        state.is_expanded = start_expanded;
        if start_expanded {
            state.current_w = EXPANDED_W;
            state.current_h = 136.0;
        }
        let _ = state.apply_sessions(backend.get_sessions());
        renderer.update_targets(&mut state);

        let hinstance = GetModuleHandleW(None).map_err(|e| format!("GetModuleHandleW: {e}"))?;
        let cls_name = wide_null("WinsurNativeIslandWnd");
        let title_name = wide_null("Winsur");
        // The tray draws small icons: take the image made for that size at this scale.
        let tray_px = GetSystemMetricsForDpi(
            windows::Win32::UI::WindowsAndMessaging::SM_CXSMICON,
            GetDpiForSystem(),
        );
        let tray_icon = load_hicon_from_ico_bytes(icon_bytes, tray_px)
            .or_else(|| LoadIconW(None, IDI_APPLICATION).ok());
        let cursor = LoadCursorW(None, windows::Win32::UI::WindowsAndMessaging::IDC_ARROW)
            .unwrap_or_default();

        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(wnd_proc::<B>),
            hInstance: hinstance.into(),
            hIcon: tray_icon.unwrap_or_default(),
            hCursor: cursor,
            lpszClassName: PCWSTR(cls_name.as_ptr()),
            ..Default::default()
        };
        let atom = RegisterClassExW(&wc);
        if atom == 0 {
            return Err("RegisterClassExW failed".into());
        }

        let work = desktop_work_area();
        let center_x = (work.left + work.right) / 2;
        let win_y = work.top + 8;

        let (async_tx, async_rx) = mpsc::channel();
        let mut boxed_ctx = Box::new(WindowCtx {
            hwnd: HWND::default(),
            backend: Arc::clone(&backend),
            renderer,
            state,
            async_tx,
            async_rx,
            center_x,
            win_x: center_x - 140,
            win_y,
            phys_w: 280,
            phys_h: 64,
            dpi_scale: 1.0,
            mouse_down: false,
            dragging: false,
            drag_no_drag: false,
            drag_start_cursor: POINT::default(),
            drag_start_win_x: 0,
            drag_start_win_y: 0,
            clock: None,
            pace: Pace::Off,
            last_frame: None,
            tracking_leave: false,
            tray_icon,
        });

        let raw_ctx = (&mut *boxed_ctx) as *mut WindowCtx<B> as *const c_void;
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            PCWSTR(cls_name.as_ptr()),
            PCWSTR(title_name.as_ptr()),
            WS_POPUP,
            boxed_ctx.win_x,
            boxed_ctx.win_y,
            boxed_ctx.phys_w,
            boxed_ctx.phys_h,
            None,
            None,
            Some(hinstance.into()),
            Some(raw_ctx),
        )
        .map_err(|e| format!("CreateWindowExW: {e}"))?;

        boxed_ctx.hwnd = hwnd;
        boxed_ctx.clock = Some(FrameClock::start(hwnd.0 as isize, WM_APP_FRAME));
        let dpi = GetDpiForWindow(hwnd);
        boxed_ctx.dpi_scale = if dpi > 0 { (dpi as f32) / 96.0 } else { 1.0 };

        // Register system tray icon cleanly
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: WM_APP_TRAY,
            hIcon: tray_icon.unwrap_or_default(),
            ..Default::default()
        };
        let tip: Vec<u16> = "Winsur — Native Rust Control Surface"
            .encode_utf16()
            .collect();
        let tip_len = tip.len().min(nid.szTip.len() - 1);
        nid.szTip[..tip_len].copy_from_slice(&tip[..tip_len]);
        let _ = Shell_NotifyIconW(NIM_ADD, &nid);

        let _ = SetTimer(Some(hwnd), TIMER_TICK_ID, 2000, None);
        wake_handle.set_hwnd(hwnd);

        // Kick off non-blocking hook check immediately so startup stays instant!
        boxed_ctx.refresh_settings_async(true, false, false);
        boxed_ctx.redraw();
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        drop(boxed_ctx);
        CoUninitialize();
    }
    Ok(())
}
