//! Wakes the render loop in step with the screen that shows the picture.
//!
//! A timer cannot do this on Windows: it rounds to steps of about 15.6 ms, so a 16 ms wait took
//! two of them and the picture ran at 32 frames per second. A small thread waits for the refresh
//! of the screen instead, so the interface never blocks on it.

use std::sync::Arc;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use parking_lot::Mutex;

/// Wait when no screen can be followed, such as while it sleeps.
const FALLBACK_INTERVAL: Duration = Duration::from_micros(16_667);
/// A refresh this soon after the last one means that the wait did not wait.
const SHORTEST_INTERVAL: Duration = Duration::from_millis(1);
/// Fast screens are drawn on every second, third or fourth refresh, but never below this rate.
const LOWEST_RATE: u32 = 55;
/// A screen can change its rate while it is in use, such as a laptop that runs on battery.
#[cfg(target_os = "windows")]
const RATE_CHECK_INTERVAL: Duration = Duration::from_secs(1);

/// How many refreshes of a screen each frame stays up.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn refreshes_per_frame(refresh_hz: u32) -> u32 {
    (refresh_hz / LOWEST_RATE).max(1)
}

pub struct FramePacer {
    window: Arc<AtomicIsize>,
    latest: Arc<Mutex<Instant>>,
    ticks: async_channel::Receiver<()>,
}

impl FramePacer {
    /// Starts the thread. It ends when the pacer is dropped.
    pub fn start(window: Option<isize>) -> Self {
        let (tx, ticks) = async_channel::bounded(1);
        let pacer = Self {
            window: Arc::new(AtomicIsize::new(window.unwrap_or(0))),
            latest: Arc::new(Mutex::new(Instant::now())),
            ticks,
        };
        let window = Arc::clone(&pacer.window);
        let latest = Arc::clone(&pacer.latest);
        let spawned = thread::Builder::new()
            .name("lumenlab-frame-pacer".to_string())
            .spawn(move || {
                let mut screen = Screen::default();
                let mut last = Instant::now();
                loop {
                    let on_screen = screen.wait(window.load(Ordering::Relaxed));
                    if !on_screen || last.elapsed() < SHORTEST_INTERVAL {
                        screen.forget();
                        thread::sleep(FALLBACK_INTERVAL);
                    }
                    last = Instant::now();
                    *latest.lock() = last;
                    // A full channel means that the loop is late. It then draws once, not twice.
                    if let Err(async_channel::TrySendError::Closed(())) = tx.try_send(()) {
                        break;
                    }
                }
            });
        if let Err(err) = spawned {
            log::error!("Could not start the frame pacer: {err}");
        }
        pacer
    }

    /// Follows the screen that `window` is on, also when it moves to another one.
    pub fn follow(&self, window: Option<isize>) {
        self.window.store(window.unwrap_or(0), Ordering::Relaxed);
    }

    /// Waits for the next frame and returns the time of its refresh, or `None` if the thread ended.
    /// Motion follows this time, not the time at which the interface got round to drawing.
    pub async fn next(&self) -> Option<Instant> {
        self.ticks.recv().await.ok()?;
        Some(*self.latest.lock())
    }
}

#[cfg(target_os = "windows")]
#[derive(Default)]
struct Screen {
    monitor: isize,
    output: Option<windows::Win32::Graphics::Dxgi::IDXGIOutput>,
    /// Name of the screen for Windows, ending in a zero.
    name: [u16; 32],
    hz: u32,
    checked: Option<Instant>,
}

#[cfg(target_os = "windows")]
impl Screen {
    /// Blocks until the next frame is due. Returns `false` if the screen cannot be followed.
    fn wait(&mut self, window: isize) -> bool {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTOPRIMARY, MonitorFromWindow};

        let window = HWND(window as *mut std::ffi::c_void);
        let monitor = unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTOPRIMARY) }.0 as isize;
        if monitor != self.monitor || self.output.is_none() {
            // Keeps the rate, so that a sleeping screen is not logged again and again.
            *self = Self {
                hz: self.hz,
                ..Self::find(monitor)
            };
        }
        if self
            .checked
            .is_none_or(|at| at.elapsed() >= RATE_CHECK_INTERVAL)
        {
            self.checked = Some(Instant::now());
            self.check_rate();
        }
        let Some(output) = &self.output else {
            return false;
        };
        (0..refreshes_per_frame(self.hz)).all(|_| unsafe { output.WaitForVBlank() }.is_ok())
    }

    /// Makes the next wait look for the screen again.
    fn forget(&mut self) {
        self.output = None;
    }

    /// Looks on every graphics card, as a laptop screen often belongs to another one than the
    /// card that draws.
    fn find(monitor: isize) -> Self {
        use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};

        let mut screen = Self {
            monitor,
            ..Default::default()
        };
        let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else {
            return screen;
        };
        let adapters = (0..).map_while(|i| unsafe { factory.EnumAdapters1(i) }.ok());
        for adapter in adapters {
            let outputs = (0..).map_while(|i| unsafe { adapter.EnumOutputs(i) }.ok());
            for output in outputs {
                let Ok(desc) = (unsafe { output.GetDesc() }) else {
                    continue;
                };
                if desc.Monitor.0 as isize != monitor {
                    continue;
                }
                screen.name = desc.DeviceName;
                screen.output = Some(output);
                return screen;
            }
        }
        screen
    }

    fn check_rate(&mut self) {
        use windows::Win32::Graphics::Gdi::{
            DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW,
        };
        use windows::core::PCWSTR;

        let mut mode = DEVMODEW {
            dmSize: std::mem::size_of::<DEVMODEW>() as u16,
            ..Default::default()
        };
        let name = PCWSTR(self.name.as_ptr());
        let known = unsafe { EnumDisplaySettingsW(name, ENUM_CURRENT_SETTINGS, &mut mode) };
        if known.as_bool() && mode.dmDisplayFrequency != self.hz {
            self.hz = mode.dmDisplayFrequency;
            log::info!(
                "Drawing in step with a {} Hz screen, one frame every {} refreshes",
                self.hz,
                refreshes_per_frame(self.hz)
            );
        }
    }
}

#[cfg(not(target_os = "windows"))]
#[derive(Default)]
struct Screen;

#[cfg(not(target_os = "windows"))]
impl Screen {
    fn wait(&mut self, _window: isize) -> bool {
        false
    }

    fn forget(&mut self) {}
}

/// Logs how steady the frames are every few seconds, if `LUMEN_FRAME_LOG` is set.
pub struct FrameLog {
    enabled: bool,
    since: Instant,
    gaps_ms: Vec<f32>,
    work_ms: Vec<f32>,
}

impl FrameLog {
    const EVERY: Duration = Duration::from_secs(5);

    pub fn new() -> Self {
        Self {
            enabled: std::env::var_os("LUMEN_FRAME_LOG").is_some(),
            since: Instant::now(),
            gaps_ms: Vec::new(),
            work_ms: Vec::new(),
        }
    }

    /// Adds a frame that started `gap` after the one before it and took `work` to prepare.
    pub fn add(&mut self, gap: Duration, work: Duration) {
        if !self.enabled {
            return;
        }
        self.gaps_ms.push(gap.as_secs_f32() * 1000.0);
        self.work_ms.push(work.as_secs_f32() * 1000.0);
        let elapsed = self.since.elapsed();
        if elapsed < Self::EVERY {
            return;
        }
        self.gaps_ms.sort_by(f32::total_cmp);
        self.work_ms.sort_by(f32::total_cmp);
        let at = |sorted: &[f32], part: f32| sorted[((sorted.len() - 1) as f32 * part) as usize];
        log::info!(
            "frame timing: {:.1} fps, gap ms p5 {:.1} p50 {:.1} p95 {:.1} p99 {:.1} max {:.1}, work ms p50 {:.1} p95 {:.1} max {:.1}",
            self.gaps_ms.len() as f32 / elapsed.as_secs_f32(),
            at(&self.gaps_ms, 0.05),
            at(&self.gaps_ms, 0.5),
            at(&self.gaps_ms, 0.95),
            at(&self.gaps_ms, 0.99),
            at(&self.gaps_ms, 1.0),
            at(&self.work_ms, 0.5),
            at(&self.work_ms, 0.95),
            at(&self.work_ms, 1.0),
        );
        self.gaps_ms.clear();
        self.work_ms.clear();
        self.since = Instant::now();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fast_screens_are_drawn_at_a_whole_part_of_their_rate() {
        let frames = |hz| hz / refreshes_per_frame(hz);
        assert_eq!([30, 50, 60, 75, 100].map(frames), [30, 50, 60, 75, 100]);
        assert_eq!([120, 144, 165, 240].map(frames), [60, 72, 55, 60]);
        // Windows reports 59.94 and 119.88 Hz rounded down.
        assert_eq!([59, 119].map(frames), [59, 59]);
        // An unknown rate is 0.
        assert_eq!(refreshes_per_frame(0), 1);
    }
}
