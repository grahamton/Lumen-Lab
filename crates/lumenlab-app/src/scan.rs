//! Camera scan of the scene: a worker thread films while the render loop projects stripes.
//!
//! The worker asks for an image with [`ScanEvent::Show`] and waits until the render loop
//! confirms it was presented. It measures how long a change takes to reach the camera, then
//! waits that long after each image, so it never reads a picture of the previous one.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use lumenlab_core::{ProjectorView, ScanDecoder, ScanPlan, ScanStep, depth_picture};
use lumenlab_io::{Camera, CameraControl, CameraFrame, ControlRange};

const COUNTDOWN_SECS: u32 = 3;
/// Wait after a change before the camera's delay is known.
const FIRST_SETTLE: Duration = Duration::from_millis(1200);
/// Wait after an exposure change.
const EXPOSURE_SETTLE: Duration = Duration::from_millis(600);
/// How long to watch for black turning white.
const DELAY_WINDOW: Duration = Duration::from_millis(1200);
/// Added to the measured camera delay.
const DELAY_MARGIN: Duration = Duration::from_millis(80);
const PRESENT_TIMEOUT: Duration = Duration::from_secs(3);
/// Exposure is in powers of two of a second. Longer than 1/8 s makes the scan crawl.
const LONGEST_EXPOSURE: i32 = -3;
/// Shorter than 1/128 s films single flashes of the projector instead of a whole picture.
const SHORTEST_EXPOSURE: i32 = -7;
/// Wanted brightness of the brightest lit parts.
const BRIGHT_RANGE: std::ops::RangeInclusive<u8> = 140..=235;
/// How much longer the second pass exposes, in powers of two, to read dark surfaces.
const DARK_PASS_STOPS: i32 = 2;
/// Longest exposure of the second pass, 1/4 s.
const LONGEST_DARK_EXPOSURE: i32 = -2;
/// Added to the camera delay in the second pass, for its longer exposure.
const DARK_PASS_DELAY: Duration = Duration::from_millis(150);
/// Images averaged for the final picture, so fine texture stands out from the noise.
const PICTURE_FRAMES: usize = 8;
const MIN_LIT_SHARE: f32 = 0.01;
const MIN_LIT_CONTRAST: u8 = 12;
/// Mean difference between two images of the same pattern above which something moved.
const MAX_MOTION: f32 = 6.0;
const MOTION_RETRIES: usize = 5;

const NOT_SEEN: &str =
    "The camera can't see the projection. Aim it at the lit area and dim the room";

/// What the worker needs from a camera. Tests replace it with a simulated scene.
trait ScanCamera {
    fn skip(&mut self) -> Result<(), String>;
    fn grab(&mut self) -> Result<CameraFrame, String>;
    fn range(&self, control: CameraControl) -> Option<ControlRange>;
    fn set(&mut self, control: CameraControl, value: i32) -> bool;
}

impl ScanCamera for Camera {
    fn skip(&mut self) -> Result<(), String> {
        self.skip_frame().map_err(|e| e.to_string())
    }
    fn grab(&mut self) -> Result<CameraFrame, String> {
        Camera::grab(self).map_err(|e| e.to_string())
    }
    fn range(&self, control: CameraControl) -> Option<ControlRange> {
        self.control_range(control)
    }
    fn set(&mut self, control: CameraControl, value: i32) -> bool {
        self.set_manual(control, value)
    }
}

/// What a scan found, seen from the projector.
pub struct SceneScan {
    pub picture: ProjectorView,
    /// The same with a longer exposure: bright surfaces are blown out, dark ones show texture.
    pub dark_detail: Option<ProjectorView>,
    /// `None` if the camera sits too close to the projector, or the scene is flat.
    pub depth: Option<ProjectorView>,
}

pub enum ScanEvent {
    Status(String),
    Show(ScanStep),
    /// `None` when the scan was cancelled.
    Finished(Option<Result<SceneScan, String>>),
}

/// A running scan, owned by the UI thread. Dropping it cancels the worker.
pub struct ScanSession {
    pub plan: ScanPlan,
    events: Receiver<ScanEvent>,
    presented: Sender<()>,
    cancelled: Arc<AtomicBool>,
    /// What the projector should show now.
    pub step: ScanStep,
    awaiting_present: bool,
}

impl ScanSession {
    pub fn start(output_size: [u32; 2]) -> Self {
        let plan = ScanPlan::new(output_size);
        let (events_tx, events) = channel();
        let (presented, presented_rx) = channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let worker = Worker {
            events: events_tx,
            presented: presented_rx,
            cancelled: Arc::clone(&cancelled),
        };
        thread::spawn(move || {
            worker.status("Starting the camera");
            let result = Camera::open()
                .map_err(|e| Stop::Failed(e.to_string()))
                .and_then(|mut camera| {
                    let [w, h] = camera.size();
                    log::info!("Scanning with {} at {w}x{h}", camera.name());
                    worker.run(&mut camera, plan)
                });
            let _ = worker.events.send(ScanEvent::Finished(match result {
                Ok(view) => Some(Ok(view)),
                Err(Stop::Failed(message)) => Some(Err(message)),
                Err(Stop::Cancelled) => None,
            }));
        });
        Self {
            plan,
            events,
            presented,
            cancelled,
            step: ScanStep::White,
            awaiting_present: false,
        }
    }

    /// Next message from the worker. `Show` is applied to `step` before it is returned.
    pub fn poll(&mut self) -> Option<ScanEvent> {
        let event = self.events.try_recv().ok()?;
        if let ScanEvent::Show(step) = event {
            self.step = step;
            self.awaiting_present = true;
        }
        Some(event)
    }

    /// Tells the worker that `step` is now on the projector.
    pub fn mark_presented(&mut self) {
        if std::mem::take(&mut self.awaiting_present) {
            let _ = self.presented.send(());
        }
    }
}

impl Drop for ScanSession {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

enum Stop {
    Cancelled,
    Failed(String),
}

impl From<String> for Stop {
    fn from(message: String) -> Self {
        Self::Failed(message)
    }
}

struct Worker {
    events: Sender<ScanEvent>,
    presented: Receiver<()>,
    cancelled: Arc<AtomicBool>,
}

impl Worker {
    fn status(&self, text: impl Into<String>) {
        let _ = self.events.send(ScanEvent::Status(text.into()));
    }

    fn show(&self, step: ScanStep) -> Result<(), Stop> {
        self.events
            .send(ScanEvent::Show(step))
            .map_err(|_| Stop::Cancelled)?;
        self.presented
            .recv_timeout(PRESENT_TIMEOUT)
            .map_err(|err| match err {
                RecvTimeoutError::Disconnected => Stop::Cancelled,
                RecvTimeoutError::Timeout => {
                    Stop::Failed("The output window is not showing the scan".into())
                }
            })
    }

    /// Lets camera images pass for `time`, which also empties the camera's queue.
    fn wait(&self, camera: &mut dyn ScanCamera, time: Duration) -> Result<(), Stop> {
        let end = Instant::now() + time;
        while Instant::now() < end {
            if self.cancelled.load(Ordering::Relaxed) {
                return Err(Stop::Cancelled);
            }
            camera.skip()?;
        }
        Ok(())
    }

    fn run(&self, camera: &mut dyn ScanCamera, plan: ScanPlan) -> Result<SceneScan, Stop> {
        // White light gives the camera something to focus on while people step away.
        self.show(ScanStep::White)?;
        for left in (1..=COUNTDOWN_SECS).rev() {
            self.status(format!("Step out of the picture: {left}"));
            self.wait(camera, Duration::from_secs(1))?;
        }

        self.status("Setting up the camera");
        for control in [CameraControl::Focus, CameraControl::WhiteBalance] {
            if let Some(range) = camera.range(control) {
                let locked = camera.set(control, range.current);
                log::info!("Scan {control:?} {} locked={locked}", range.current);
            }
        }
        let exposure = self.tune_exposure(camera)?;
        let delay = self.measure_delay(camera)? + DELAY_MARGIN;

        let stops = exposure.map_or(0, |e| DARK_PASS_STOPS.min(LONGEST_DARK_EXPOSURE - e));
        let dark_exposure = exposure.map(|e| e + stops).filter(|_| stops > 0);
        let passes = 1 + usize::from(dark_exposure.is_some());
        let (decoder, white) = self.film(camera, plan, delay, [0, passes])?;
        let dark_pass = match dark_exposure {
            Some(exposure) if camera.set(CameraControl::Exposure, exposure) => {
                self.wait(camera, EXPOSURE_SETTLE)?;
                Some(self.film(camera, plan, delay + DARK_PASS_DELAY, [1, passes])?)
            }
            _ => None,
        };

        self.status("Building the picture");
        let started = Instant::now();
        let mut picture = decoder.projector_view(&white.rgb8);
        let mut points = decoder.camera_points(white.width);
        let dark_detail = dark_pass.map(|(decoder, white)| {
            for (point, dark) in points.iter_mut().zip(decoder.camera_points(white.width)) {
                *point = point.or(dark);
            }
            decoder.projector_view(&white.rgb8)
        });
        if let Some(detail) = &dark_detail {
            picture.fill_dark_from(detail, stops);
        }
        let scene = SceneScan {
            picture,
            dark_detail,
            depth: depth_picture(&points, plan.cells, [white.width, white.height]),
        };
        log::info!(
            "Scan built in {:?}, dark pass {stops} stops longer, depth found: {}",
            started.elapsed(),
            scene.depth.is_some()
        );
        Ok(scene)
    }

    /// Projects and films every step once. `pass` is this pass and how many there are.
    fn film(
        &self,
        camera: &mut dyn ScanCamera,
        plan: ScanPlan,
        delay: Duration,
        [pass, passes]: [usize; 2],
    ) -> Result<(ScanDecoder, CameraFrame), Stop> {
        let steps = plan.steps();
        let mut decoder = ScanDecoder::new(plan);
        let mut white: Option<CameraFrame> = None;
        for (index, &step) in steps.iter().enumerate() {
            let done = (pass * steps.len() + index) * 100 / (passes * steps.len());
            self.status(format!("Scanning {done}%"));
            self.show(step)?;
            self.wait(camera, delay)?;
            let frame = self.steady_frame(camera)?;
            decoder.add(step, &frame.luma);
            match step {
                ScanStep::White => white = Some(self.average(camera, frame.frame)?),
                ScanStep::Black if decoder.lit_share() < MIN_LIT_SHARE => {
                    return Err(Stop::Failed(NOT_SEEN.into()));
                }
                _ => {}
            }
        }
        white
            .map(|white| (decoder, white))
            .ok_or_else(|| Stop::Failed("The scan is incomplete".into()))
    }

    /// Averages `first` with more images of the same step.
    fn average(
        &self,
        camera: &mut dyn ScanCamera,
        mut first: CameraFrame,
    ) -> Result<CameraFrame, Stop> {
        let mut sums: Vec<u16> = first.rgb8.iter().map(|&v| u16::from(v)).collect();
        for _ in 1..PICTURE_FRAMES {
            for (sum, &v) in sums.iter_mut().zip(&camera.grab()?.rgb8) {
                *sum += u16::from(v);
            }
        }
        for (v, sum) in first.rgb8.iter_mut().zip(sums) {
            *v = (sum / PICTURE_FRAMES as u16) as u8;
        }
        Ok(first)
    }

    /// Averages two images that agree, which halves the noise and proves nothing moved.
    fn steady_frame(&self, camera: &mut dyn ScanCamera) -> Result<SteadyFrame, Stop> {
        let mut previous = camera.grab()?;
        for _ in 0..MOTION_RETRIES {
            if self.cancelled.load(Ordering::Relaxed) {
                return Err(Stop::Cancelled);
            }
            let next = camera.grab()?;
            if mean_difference(&previous.rgb8, &next.rgb8) <= MAX_MOTION {
                let rgb8: Vec<u8> = previous
                    .rgb8
                    .iter()
                    .zip(&next.rgb8)
                    .map(|(&a, &b)| ((u16::from(a) + u16::from(b)) / 2) as u8)
                    .collect();
                return Ok(SteadyFrame {
                    luma: luma(&rgb8),
                    frame: CameraFrame { rgb8, ..next },
                });
            }
            previous = next;
        }
        Err(Stop::Failed(
            "Something moved in the picture. Try the scan again".into(),
        ))
    }

    /// Steps the exposure until the lit area is bright without being blown out. Returns the
    /// exposure, or `None` if the camera does not let us set it.
    fn tune_exposure(&self, camera: &mut dyn ScanCamera) -> Result<Option<i32>, Stop> {
        let Some(range) = camera.range(CameraControl::Exposure) else {
            log::warn!("Camera exposure cannot be locked; scan quality may suffer");
            return Ok(None);
        };
        let (min, max) = (
            range.min.max(SHORTEST_EXPOSURE),
            range.max.min(LONGEST_EXPOSURE),
        );
        if min > max {
            return Ok(None);
        }
        let mut exposure = range.current.clamp(min, max);
        if !camera.set(CameraControl::Exposure, exposure) {
            log::warn!("Camera refused a fixed exposure; scan quality may suffer");
            return Ok(None);
        }

        let mut last_change = 0;
        loop {
            self.show(ScanStep::Black)?;
            self.wait(camera, FIRST_SETTLE)?;
            let black = luma(&camera.grab()?.rgb8);
            self.show(ScanStep::White)?;
            self.wait(camera, FIRST_SETTLE)?;
            let white = luma(&camera.grab()?.rgb8);

            let bright = bright_level(&white, &black);
            log::info!("Scan exposure {exposure}: lit level {bright:?}");
            let change = match bright {
                Some(level) if level > *BRIGHT_RANGE.end() => -1,
                Some(level) if BRIGHT_RANGE.contains(&level) => 0,
                // Nothing readable: either all white or too dark.
                None if mean(&white) > 200.0 => -1,
                _ => 1,
            };
            let next = (exposure + change).clamp(min, max);
            // Stop at the limits, or when one step is too dark and the next too bright.
            if next == exposure || change == -last_change {
                return Ok(Some(exposure));
            }
            exposure = next;
            last_change = change;
            camera.set(CameraControl::Exposure, exposure);
            self.wait(camera, EXPOSURE_SETTLE)?;
        }
    }

    /// Time from presenting an image to the camera delivering it.
    fn measure_delay(&self, camera: &mut dyn ScanCamera) -> Result<Duration, Stop> {
        self.show(ScanStep::Black)?;
        self.wait(camera, FIRST_SETTLE)?;
        let dark = mean(&camera.grab()?.rgb8);
        self.show(ScanStep::White)?;
        let start = Instant::now();
        let mut levels = Vec::new();
        while start.elapsed() < DELAY_WINDOW {
            if self.cancelled.load(Ordering::Relaxed) {
                return Err(Stop::Cancelled);
            }
            let level = mean(&camera.grab()?.rgb8);
            levels.push((start.elapsed(), level));
        }
        let lit = levels.last().map_or(dark, |l| l.1);
        if lit - dark < 0.5 {
            return Err(Stop::Failed(NOT_SEEN.into()));
        }
        let settled = dark + (lit - dark) * 0.9;
        let delay = levels
            .iter()
            .find(|l| l.1 >= settled)
            .map_or(DELAY_WINDOW, |l| l.0);
        log::info!("Scan camera delay {delay:?}, mean level {dark:.1} to {lit:.1}");
        Ok(delay)
    }
}

struct SteadyFrame {
    frame: CameraFrame,
    luma: Vec<u8>,
}

fn luma(rgb8: &[u8]) -> Vec<u8> {
    rgb8.as_chunks::<3>()
        .0
        .iter()
        .map(|&[r, g, b]| ((u32::from(r) * 77 + u32::from(g) * 150 + u32::from(b) * 29) >> 8) as u8)
        .collect()
}

fn mean(values: &[u8]) -> f32 {
    values.iter().map(|&v| u64::from(v)).sum::<u64>() as f32 / values.len().max(1) as f32
}

fn mean_difference(a: &[u8], b: &[u8]) -> f32 {
    if a.len() != b.len() {
        return f32::MAX;
    }
    let sum: u64 = a
        .iter()
        .zip(b)
        .map(|(&a, &b)| u64::from(a.abs_diff(b)))
        .sum();
    sum as f32 / a.len().max(1) as f32
}

/// 95th percentile brightness of the area the projector lights, or `None` if it lights too little.
fn bright_level(white: &[u8], black: &[u8]) -> Option<u8> {
    let mut histogram = [0usize; 256];
    let mut lit = 0;
    for (&w, &b) in white.iter().zip(black) {
        if w.saturating_sub(b) >= MIN_LIT_CONTRAST {
            histogram[usize::from(w)] += 1;
            lit += 1;
        }
    }
    if (lit as f32) < white.len() as f32 * MIN_LIT_SHARE {
        return None;
    }
    let mut above = 0;
    (0..=255u8).rev().find(|&level| {
        above += histogram[usize::from(level)];
        above * 20 >= lit
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    const CAM: [u32; 2] = [160, 120];
    /// Images the simulated camera lags behind the projector.
    const LAG: usize = 3;

    /// A flat wall filmed straight on, with a red left half, a green right half and a camera lag.
    struct FakeCamera {
        plan: ScanPlan,
        shown: Arc<Mutex<ScanStep>>,
        queue: Vec<ScanStep>,
        exposure: i32,
        shortest: i32,
        sees_projection: bool,
    }

    impl FakeCamera {
        fn next(&mut self) -> ScanStep {
            thread::sleep(Duration::from_millis(5));
            self.queue.push(*self.shown.lock().unwrap());
            if self.queue.len() > LAG {
                self.queue.remove(0)
            } else {
                self.queue[0]
            }
        }
    }

    impl ScanCamera for FakeCamera {
        fn skip(&mut self) -> Result<(), String> {
            self.next();
            Ok(())
        }
        fn grab(&mut self) -> Result<CameraFrame, String> {
            let step = self.next();
            let gain = 2f32.powi(self.exposure + 5);
            let mut rgb8 = Vec::new();
            for y in 0..CAM[1] {
                for x in 0..CAM[0] {
                    let inside = (16..144).contains(&x) && (12..108).contains(&y);
                    let lit =
                        self.sees_projection && inside && self.plan.is_lit(step, x - 16, y - 12);
                    let paint = if x < 80 { [180, 60, 60] } else { [60, 180, 60] };
                    for c in paint {
                        let light = if lit { c as f32 } else { 6.0 };
                        rgb8.push((light * gain).min(255.0) as u8);
                    }
                }
            }
            Ok(CameraFrame {
                width: CAM[0],
                height: CAM[1],
                rgb8,
            })
        }
        fn range(&self, control: CameraControl) -> Option<ControlRange> {
            (control == CameraControl::Exposure).then_some(ControlRange {
                min: -11,
                max: -2,
                current: self.exposure,
            })
        }
        fn set(&mut self, _: CameraControl, value: i32) -> bool {
            self.exposure = value;
            self.shortest = self.shortest.min(value);
            true
        }
    }

    fn scan(sees_projection: bool) -> Result<SceneScan, String> {
        let plan = ScanPlan::new([128, 96]);
        let shown = Arc::new(Mutex::new(ScanStep::White));
        let (events_tx, events) = channel();
        let (presented_tx, presented) = channel();
        let projector = Arc::clone(&shown);
        thread::spawn(move || {
            for event in events {
                if let ScanEvent::Show(step) = event {
                    *projector.lock().unwrap() = step;
                    let _ = presented_tx.send(());
                }
            }
        });
        let worker = Worker {
            events: events_tx,
            presented,
            cancelled: Arc::new(AtomicBool::new(false)),
        };
        let mut camera = FakeCamera {
            plan,
            shown,
            queue: Vec::new(),
            exposure: -3,
            shortest: -3,
            sees_projection,
        };
        match worker.run(&mut camera, plan) {
            Ok(view) => {
                assert!(camera.shortest < -3, "a blown-out picture was not darkened");
                Ok(view)
            }
            Err(Stop::Failed(message)) => Err(message),
            Err(Stop::Cancelled) => Err("cancelled".into()),
        }
    }

    #[test]
    fn full_scan_survives_camera_lag() {
        let scene = scan(true);
        let Ok(SceneScan {
            picture: view,
            dark_detail,
            depth,
        }) = scene
        else {
            panic!("scan failed");
        };
        assert!(dark_detail.is_some(), "no second pass for dark surfaces");
        assert!(depth.is_none(), "a flat wall has no depth");
        assert_eq!((view.width, view.height), (128, 96));
        for (i, px) in view.rgba8.as_chunks::<4>().0.iter().enumerate() {
            let x = i % 128;
            assert_eq!(px[3], 255);
            assert_eq!(px[0] > px[1], x < 64, "wrong colour at column {x}");
        }
    }

    #[test]
    fn gpu_stripes_match_the_decoder() {
        use lumenlab_gpu::{GpuBackendPreference, GpuEngine, GpuStageConfig};

        let size = [100, 60];
        // A 2-pixel cell, as on a 4K projector.
        let plan = ScanPlan {
            cell_shift: 1,
            cells: [50, 30],
        };
        let mut gpu = GpuEngine::new(GpuBackendPreference::Auto).unwrap();
        for step in plan.steps() {
            let stage = GpuStageConfig {
                // The user's line-up and blackout must not touch the stripes.
                stage_inv_homography: [[1.4, 0.1, -0.2], [0.0, 1.3, -0.1], [0.1, 0.0, 1.0]],
                blackout: true,
                scan: Some(crate::bridge::scan_pattern(plan, step)),
                ..GpuStageConfig::full_viewport(size[0], size[1])
            };
            let rgba = gpu.render_headless_rgba8(&[], [8, 8], &[], &stage).unwrap();
            for (i, px) in rgba.as_chunks::<4>().0.iter().enumerate() {
                let (x, y) = (i as u32 % size[0], i as u32 / size[0]);
                let expected = if plan.is_lit(step, x, y) { 255 } else { 0 };
                assert_eq!(px[0], expected, "{step:?} at {x},{y}");
            }
        }
    }

    #[test]
    fn says_so_when_the_projection_is_out_of_view() {
        assert_eq!(scan(false).err().as_deref(), Some(NOT_SEEN));
    }
}
