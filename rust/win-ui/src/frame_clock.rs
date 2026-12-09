//! Paces animation frames to the display. A thread waits for each desktop composition
//! (`DwmFlush`, once per refresh) and posts one frame message to the window, so frames land on
//! refreshes instead of on `WM_TIMER`, whose 16 ms request rounds up to the 15.6 ms system tick
//! and fires every ~31 ms. Size transitions get every refresh; ambient effects (the working
//! pulse, the done flash) about 24 times a second, which reads the same for a slow breath and
//! costs far less CPU. With nothing moving the thread sleeps.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU8, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// How often frames are wanted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pace {
    Off = 0,
    /// About 24 frames a second.
    Ambient = 1,
    /// Every display refresh.
    Transition = 2,
}

/// Shortest gap between ambient frames.
pub const AMBIENT_FRAME: Duration = Duration::from_micros(41_667);

/// Whether a refresh at which `since_last` passed since the last posted frame gets a frame.
pub fn fires(pace: Pace, since_last: Duration) -> bool {
    match pace {
        Pace::Off => false,
        Pace::Ambient => since_last + Duration::from_millis(2) >= AMBIENT_FRAME,
        Pace::Transition => true,
    }
}

pub struct FrameClock {
    pace: Arc<AtomicU8>,
    /// A frame message is queued and not handled yet: never queue a second one.
    pending: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    hwnd: Arc<AtomicIsize>,
    msg: u32,
    thread: Option<JoinHandle<()>>,
}

impl FrameClock {
    /// Starts the clock for window `hwnd`, which receives `msg` once per frame.
    pub fn start(hwnd: isize, msg: u32) -> Self {
        let pace = Arc::new(AtomicU8::new(Pace::Off as u8));
        let pending = Arc::new(AtomicBool::new(false));
        let stop = Arc::new(AtomicBool::new(false));
        let target = Arc::new(AtomicIsize::new(hwnd));
        let (p, q, s, t) = (
            Arc::clone(&pace),
            Arc::clone(&pending),
            Arc::clone(&stop),
            Arc::clone(&target),
        );
        let thread = std::thread::Builder::new()
            .name("winsur-frame-clock".into())
            .spawn(move || run(&p, &q, &s, &t, msg))
            .ok();
        Self {
            pace,
            pending,
            stop,
            hwnd: target,
            msg,
            thread,
        }
    }

    pub fn set(&self, pace: Pace) {
        let was = self.pace.swap(pace as u8, Ordering::AcqRel);
        if was == Pace::Off as u8
            && pace != Pace::Off
            && let Some(t) = &self.thread
        {
            t.thread().unpark();
        }
    }

    /// The window handled the frame message: the next refresh may post another.
    pub fn frame_handled(&self) {
        self.pending.store(false, Ordering::Release);
    }

    /// Posts a frame now, without waiting for the next refresh: the first frame of a
    /// transition answers the input that started it.
    pub fn kick(&self) {
        if !self.pending.swap(true, Ordering::AcqRel) {
            post(self.hwnd.load(Ordering::Acquire), self.msg);
        }
    }
}

impl Drop for FrameClock {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            t.thread().unpark();
            let _ = t.join();
        }
    }
}

fn run(pace: &AtomicU8, pending: &AtomicBool, stop: &AtomicBool, hwnd: &AtomicIsize, msg: u32) {
    let mut last_post = Instant::now();
    while !stop.load(Ordering::Acquire) {
        let now_pace = match pace.load(Ordering::Acquire) {
            2 => Pace::Transition,
            1 => Pace::Ambient,
            _ => Pace::Off,
        };
        if now_pace == Pace::Off {
            std::thread::park_timeout(Duration::from_millis(500));
            continue;
        }
        wait_for_refresh();
        if fires(now_pace, last_post.elapsed()) && !pending.swap(true, Ordering::AcqRel) {
            last_post = Instant::now();
            post(hwnd.load(Ordering::Acquire), msg);
        }
    }
}

fn wait_for_refresh() {
    #[cfg(windows)]
    {
        // SAFETY: `DwmFlush` takes no arguments; it blocks until the next composition pass.
        if unsafe { windows::Win32::Graphics::Dwm::DwmFlush() }.is_ok() {
            return;
        }
    }
    std::thread::sleep(Duration::from_millis(16));
}

fn post(hwnd: isize, msg: u32) {
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
        // SAFETY: posting a message to a window handle is safe even if the window is gone.
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                Some(HWND(hwnd as *mut core::ffi::c_void)),
                msg,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }
    #[cfg(not(windows))]
    let _ = (hwnd, msg);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transitions_take_every_refresh_and_ambient_effects_about_24_a_second() {
        let refresh = Duration::from_micros(16_667);
        assert!(fires(Pace::Transition, refresh));
        assert!(!fires(Pace::Off, Duration::from_secs(1)));
        // On a 60 Hz display, ambient frames come every third refresh (20 a second at most
        // 24); on 144 Hz every sixth.
        for (hz, every) in [(60.0, 3), (144.0, 6)] {
            let step = Duration::from_secs_f64(1.0 / hz);
            let (mut since, mut posted) = (Duration::ZERO, Vec::new());
            for n in 1..=60 {
                since += step;
                if fires(Pace::Ambient, since) {
                    posted.push(n);
                    since = Duration::ZERO;
                }
            }
            let gaps: Vec<i32> = posted.windows(2).map(|w| w[1] - w[0]).collect();
            assert!(gaps.iter().all(|&g| g == every), "{hz} Hz: {gaps:?}");
        }
    }

    #[test]
    fn a_clock_with_nothing_to_animate_posts_nothing_and_stops_cleanly() {
        let clock = FrameClock::start(0, 0);
        clock.set(Pace::Off);
        std::thread::sleep(Duration::from_millis(30));
        assert!(!clock.pending.load(Ordering::Acquire));
        drop(clock);
    }
}
