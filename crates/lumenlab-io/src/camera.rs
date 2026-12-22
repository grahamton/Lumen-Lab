//! Webcam capture with lockable exposure, focus and white balance (Windows Media Foundation).
//!
//! Frames are only ever held in memory. Nothing here writes a camera image to disk.

use std::fmt;

/// Decoded camera image, tightly packed RGB.
#[derive(Clone)]
pub struct CameraFrame {
    pub width: u32,
    pub height: u32,
    pub rgb8: Vec<u8>,
}

#[derive(Debug, Clone, thiserror::Error)]
pub enum CameraError {
    #[error("No camera found")]
    NotFound,
    #[error("Camera scanning only works on Windows for now")]
    Unsupported,
    #[error("The camera does not offer MJPEG video")]
    NoFormat,
    #[error("Camera error: {0}")]
    Device(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CameraControl {
    Exposure,
    Focus,
    WhiteBalance,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ControlRange {
    pub min: i32,
    pub max: i32,
    pub current: i32,
}

/// Picks the camera to scan with: an external one if there is one, never a virtual one.
pub fn preferred_camera(names: &[String]) -> Option<usize> {
    let real = |name: &str| !name.to_lowercase().contains("virtual");
    let external = |name: &str| !name.to_lowercase().contains("integrated");
    names
        .iter()
        .position(|n| real(n) && external(n))
        .or_else(|| names.iter().position(|n| real(n)))
}

impl fmt::Debug for CameraFrame {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "CameraFrame({}x{})", self.width, self.height)
    }
}

#[cfg(windows)]
pub use win::Camera;

#[cfg(windows)]
mod win {
    use windows::Win32::Media::DirectShow::{
        CameraControl_Exposure, CameraControl_Flags_Auto, CameraControl_Flags_Manual,
        CameraControl_Focus, IAMCameraControl, IAMVideoProcAmp, VideoProcAmp_WhiteBalance,
    };
    use windows::Win32::Media::MediaFoundation::{
        IMFActivate, IMFAttributes, IMFMediaSource, IMFMediaType, IMFSourceReader,
        MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME, MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
        MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE,
        MF_MT_SUBTYPE, MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_VERSION, MFCreateAttributes,
        MFCreateSourceReaderFromMediaSource, MFEnumDeviceSources, MFSTARTUP_FULL, MFShutdown,
        MFStartup, MFVideoFormat_MJPG,
    };
    use windows::Win32::System::Com::{
        COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree, CoUninitialize,
    };
    use windows::core::{Interface as _, PWSTR};

    use super::{CameraControl, CameraError, CameraFrame, ControlRange, preferred_camera};

    const STREAM: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
    const MAX_WIDTH: u32 = 3840;
    const MIN_FPS: f64 = 15.0;
    const MAX_FPS: f64 = 30.5;
    /// Empty reads in a row before giving up on the camera.
    const MAX_EMPTY_READS: usize = 200;

    impl From<windows::core::Error> for CameraError {
        fn from(err: windows::core::Error) -> Self {
            Self::Device(err.message())
        }
    }

    /// Keeps COM and Media Foundation alive on the capture thread.
    struct MfSession;

    impl MfSession {
        fn start() -> Result<Self, CameraError> {
            unsafe {
                CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
                if let Err(err) = MFStartup(MF_VERSION, MFSTARTUP_FULL) {
                    CoUninitialize();
                    return Err(err.into());
                }
            }
            Ok(Self)
        }
    }

    impl Drop for MfSession {
        fn drop(&mut self) {
            unsafe {
                let _ = MFShutdown();
                CoUninitialize();
            }
        }
    }

    /// An open camera. Must stay on the thread that opened it. Dropping it hands exposure,
    /// focus and white balance back to the camera's automatic modes if they were automatic.
    pub struct Camera {
        name: String,
        size: [u32; 2],
        reader: IMFSourceReader,
        source: IMFMediaSource,
        /// Controls to hand back to automatic mode.
        were_auto: Vec<CameraControl>,
        // Last, so it drops after the COM objects above.
        _session: MfSession,
    }

    impl Camera {
        /// Opens the preferred camera at its sharpest MJPEG mode up to 4K.
        pub fn open() -> Result<Self, CameraError> {
            let session = MfSession::start()?;
            let mut devices = devices()?;
            let names: Vec<String> = devices.iter().map(|(name, _)| name.clone()).collect();
            let index = preferred_camera(&names).ok_or(CameraError::NotFound)?;
            let (name, activate) = devices.swap_remove(index);
            unsafe {
                let source: IMFMediaSource = activate.ActivateObject()?;
                let reader = MFCreateSourceReaderFromMediaSource(&source, None::<&IMFAttributes>)
                    .inspect_err(|_| {
                    let _ = source.Shutdown();
                })?;
                let mut camera = Self {
                    name,
                    size: [0, 0],
                    reader,
                    source,
                    were_auto: Vec::new(),
                    _session: session,
                };
                let (format, size) = best_format(&camera.reader).ok_or(CameraError::NoFormat)?;
                camera.reader.SetCurrentMediaType(STREAM, None, &format)?;
                camera.size = size;
                Ok(camera)
            }
        }

        pub fn name(&self) -> &str {
            &self.name
        }

        pub fn size(&self) -> [u32; 2] {
            self.size
        }

        /// Waits for the next image and throws it away without decoding it.
        pub fn skip_frame(&mut self) -> Result<(), CameraError> {
            self.read_jpeg().map(drop)
        }

        /// Waits for the next image and decodes it.
        pub fn grab(&mut self) -> Result<CameraFrame, CameraError> {
            let jpeg = self.read_jpeg()?;
            let image = image::load_from_memory_with_format(&jpeg, image::ImageFormat::Jpeg)
                .map_err(|err| CameraError::Device(err.to_string()))?
                .into_rgb8();
            Ok(CameraFrame {
                width: image.width(),
                height: image.height(),
                rgb8: image.into_raw(),
            })
        }

        fn read_jpeg(&mut self) -> Result<Vec<u8>, CameraError> {
            for _ in 0..MAX_EMPTY_READS {
                // Windows rejects a blocking read that does not ask for the index and flags.
                let (mut index, mut flags, mut sample) = (0, 0, None);
                unsafe {
                    self.reader.ReadSample(
                        STREAM,
                        0,
                        Some(&mut index),
                        Some(&mut flags),
                        None,
                        Some(&mut sample),
                    )?;
                    // The reader sends an empty sample when the stream starts or hiccups.
                    let Some(sample) = sample else {
                        continue;
                    };
                    let buffer = sample.ConvertToContiguousBuffer()?;
                    let mut data = std::ptr::null_mut();
                    let mut length = 0;
                    buffer.Lock(&mut data, None, Some(&mut length))?;
                    let bytes = std::slice::from_raw_parts(data, length as usize).to_vec();
                    buffer.Unlock()?;
                    return Ok(bytes);
                }
            }
            Err(CameraError::Device("no images arrive".into()))
        }

        /// The control's range and present value, or `None` if it cannot be set by hand.
        pub fn control_range(&self, control: CameraControl) -> Option<ControlRange> {
            let (mut min, mut max, mut step, mut default, mut caps) = (0, 0, 0, 0, 0);
            unsafe {
                match self.interface(control)? {
                    Interface::Camera(c, id) => {
                        c.GetRange(id, &mut min, &mut max, &mut step, &mut default, &mut caps)
                    }
                    Interface::Picture(p, id) => {
                        p.GetRange(id, &mut min, &mut max, &mut step, &mut default, &mut caps)
                    }
                }
                .ok()?;
            }
            let (current, _) = self.get(control)?;
            (caps & CameraControl_Flags_Manual.0 != 0).then_some(ControlRange { min, max, current })
        }

        /// Sets the control by hand, which turns its automatic mode off.
        pub fn set_manual(&mut self, control: CameraControl, value: i32) -> bool {
            if let Some((_, flags)) = self.get(control)
                && flags & CameraControl_Flags_Auto.0 != 0
                && !self.were_auto.contains(&control)
            {
                self.were_auto.push(control);
            }
            self.set(control, value, CameraControl_Flags_Manual.0)
                && self
                    .get(control)
                    .is_some_and(|(_, flags)| flags & CameraControl_Flags_Manual.0 != 0)
        }

        fn get(&self, control: CameraControl) -> Option<(i32, i32)> {
            let (mut value, mut flags) = (0, 0);
            unsafe {
                match self.interface(control)? {
                    Interface::Camera(c, id) => c.Get(id, &mut value, &mut flags),
                    Interface::Picture(p, id) => p.Get(id, &mut value, &mut flags),
                }
                .ok()?;
            }
            Some((value, flags))
        }

        fn set(&self, control: CameraControl, value: i32, flags: i32) -> bool {
            unsafe {
                match self.interface(control) {
                    Some(Interface::Camera(c, id)) => c.Set(id, value, flags).is_ok(),
                    Some(Interface::Picture(p, id)) => p.Set(id, value, flags).is_ok(),
                    None => false,
                }
            }
        }

        fn interface(&self, control: CameraControl) -> Option<Interface> {
            match control {
                CameraControl::Exposure => Some(Interface::Camera(
                    self.source.cast().ok()?,
                    CameraControl_Exposure.0,
                )),
                CameraControl::Focus => Some(Interface::Camera(
                    self.source.cast().ok()?,
                    CameraControl_Focus.0,
                )),
                CameraControl::WhiteBalance => Some(Interface::Picture(
                    self.source.cast().ok()?,
                    VideoProcAmp_WhiteBalance.0,
                )),
            }
        }
    }

    impl Drop for Camera {
        fn drop(&mut self) {
            for control in std::mem::take(&mut self.were_auto) {
                if let Some((value, _)) = self.get(control) {
                    self.set(control, value, CameraControl_Flags_Auto.0);
                }
            }
            unsafe {
                let _ = self.source.Shutdown();
            }
        }
    }

    enum Interface {
        Camera(IAMCameraControl, i32),
        Picture(IAMVideoProcAmp, i32),
    }

    fn devices() -> Result<Vec<(String, IMFActivate)>, CameraError> {
        unsafe {
            let mut attributes = None;
            MFCreateAttributes(&mut attributes, 1)?;
            let attributes = attributes.ok_or(CameraError::NotFound)?;
            attributes.SetGUID(
                &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE,
                &MF_DEVSOURCE_ATTRIBUTE_SOURCE_TYPE_VIDCAP_GUID,
            )?;
            let mut list: *mut Option<IMFActivate> = std::ptr::null_mut();
            let mut count = 0;
            MFEnumDeviceSources(&attributes, &mut list, &mut count)?;
            let mut found = Vec::new();
            for i in 0..count as usize {
                // Takes ownership of each entry, so it is released exactly once.
                let Some(activate) = list.add(i).read() else {
                    continue;
                };
                let mut name = PWSTR::null();
                let mut length = 0;
                if activate
                    .GetAllocatedString(
                        &MF_DEVSOURCE_ATTRIBUTE_FRIENDLY_NAME,
                        &mut name,
                        &mut length,
                    )
                    .is_ok()
                {
                    found.push((name.to_string().unwrap_or_default(), activate));
                    CoTaskMemFree(Some(name.0.cast()));
                }
            }
            CoTaskMemFree(Some(list.cast()));
            Ok(found)
        }
    }

    /// The largest MJPEG mode up to 4K that runs at a usable rate.
    fn best_format(reader: &IMFSourceReader) -> Option<(IMFMediaType, [u32; 2])> {
        let mut best: Option<(IMFMediaType, [u32; 2], f64)> = None;
        for index in 0.. {
            let Ok(format) = (unsafe { reader.GetNativeMediaType(STREAM, index) }) else {
                break;
            };
            let (subtype, size, rate) = unsafe {
                (
                    format.GetGUID(&MF_MT_SUBTYPE).ok(),
                    format.GetUINT64(&MF_MT_FRAME_SIZE).unwrap_or(0),
                    format.GetUINT64(&MF_MT_FRAME_RATE).unwrap_or(0),
                )
            };
            let size = [(size >> 32) as u32, size as u32];
            let fps = (rate >> 32) as f64 / f64::from((rate as u32).max(1));
            if subtype != Some(MFVideoFormat_MJPG)
                || size[0] > MAX_WIDTH
                || !(MIN_FPS..=MAX_FPS).contains(&fps)
            {
                continue;
            }
            let key = |size: [u32; 2], fps: f64| (u64::from(size[0]) * u64::from(size[1]), fps);
            if best
                .as_ref()
                .is_none_or(|(_, s, f)| key(size, fps) > key(*s, *f))
            {
                best = Some((format, size, fps));
            }
        }
        best.map(|(format, size, _)| (format, size))
    }
}

/// Stand-in so the app builds on other systems.
#[cfg(not(windows))]
pub struct Camera;

#[cfg(not(windows))]
impl Camera {
    pub fn open() -> Result<Self, CameraError> {
        Err(CameraError::Unsupported)
    }
    pub fn name(&self) -> &str {
        ""
    }
    pub fn size(&self) -> [u32; 2] {
        [0, 0]
    }
    pub fn skip_frame(&mut self) -> Result<(), CameraError> {
        Err(CameraError::Unsupported)
    }
    pub fn grab(&mut self) -> Result<CameraFrame, CameraError> {
        Err(CameraError::Unsupported)
    }
    pub fn control_range(&self, _control: CameraControl) -> Option<ControlRange> {
        None
    }
    pub fn set_manual(&mut self, _control: CameraControl, _value: i32) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::preferred_camera;

    #[test]
    fn prefers_the_external_camera() {
        let names = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let rig = names(&[
            "Integrated Camera",
            "Pixel 10 Pro (Windows Virtual Camera)",
            "Logitech BRIO",
        ]);
        assert_eq!(preferred_camera(&rig), Some(2));
        assert_eq!(preferred_camera(&rig[..2]), Some(0));
        assert_eq!(preferred_camera(&rig[1..2]), None);
    }
}
