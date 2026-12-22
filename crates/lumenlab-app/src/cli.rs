//! Command-line flag parsing (`--force-dx12`, `--force-vulkan`, `--force-gl`, `--force-webgl`,
//! `LUMEN_RENDERER`) and single-instance application lock (matching `electron/main.js`).

use std::env;

use lumenlab_gpu::GpuBackendPreference;

/// Parsed startup options from CLI arguments and environment variables.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CliOptions {
    pub backend: GpuBackendPreference,
}

impl CliOptions {
    /// Parses `std::env::args()` and the `LUMEN_RENDERER` environment variable.
    pub fn parse() -> Self {
        let env_renderer = env::var("LUMEN_RENDERER").ok();
        Self::parse_from(env::args().skip(1), env_renderer.as_deref())
    }

    /// Parses explicit arguments and optional `LUMEN_RENDERER` value (testable).
    pub fn parse_from<I, S>(args: I, env_renderer: Option<&str>) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut backend = env_renderer
            .and_then(parse_backend_name)
            .unwrap_or(GpuBackendPreference::Auto);

        for arg in args {
            match arg.as_ref() {
                "--force-dx12" => backend = GpuBackendPreference::Dx12,
                "--force-vulkan" => backend = GpuBackendPreference::Vulkan,
                "--force-gl" | "--force-webgl" => backend = GpuBackendPreference::Gl,
                "--force-metal" => backend = GpuBackendPreference::Metal,
                _ => {}
            }
        }

        Self { backend }
    }
    /// Resolves the active GPU backend preference for the current OS.
    ///
    /// On Windows, `Auto` selects DX12 because `wgpu::SurfaceTargetUnsafe::CompositionVisual`
    /// (zero-copy `gpui-fast` DirectComposition embedding) requires DXGI/DX12 rather than Vulkan.
    pub fn effective_backend(self) -> GpuBackendPreference {
        #[cfg(target_os = "windows")]
        if self.backend == GpuBackendPreference::Auto {
            return GpuBackendPreference::Dx12;
        }
        self.backend
    }
}

fn parse_backend_name(raw: &str) -> Option<GpuBackendPreference> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "dx12" | "d3d12" => Some(GpuBackendPreference::Dx12),
        "vulkan" | "vk" => Some(GpuBackendPreference::Vulkan),
        "gl" | "opengl" | "webgl" => Some(GpuBackendPreference::Gl),
        "metal" => Some(GpuBackendPreference::Metal),
        "auto" => Some(GpuBackendPreference::Auto),
        _ => None,
    }
}

/// Process-wide single-instance guard mirroring Electron's `app.requestSingleInstanceLock()`.
///
/// On Windows, acquires a named Win32 mutex (`Local\LumenLabSingleInstanceMutex`).
/// On other platforms, uses an atomic lockfile in the OS temp directory.
pub struct SingleInstanceGuard {
    #[cfg(windows)]
    handle: *mut std::ffi::c_void,
    #[cfg(not(windows))]
    lock_path: std::path::PathBuf,
}

#[cfg(windows)]
unsafe extern "system" {
    fn CreateMutexW(
        lp_mutex_attributes: *const std::ffi::c_void,
        b_initial_owner: i32,
        lp_name: *const u16,
    ) -> *mut std::ffi::c_void;
    fn GetLastError() -> u32;
    fn CloseHandle(h_object: *mut std::ffi::c_void) -> i32;
}

impl SingleInstanceGuard {
    /// Attempts to acquire the single-instance lock.
    /// Returns `None` if another Lumen Lab instance is already running.
    pub fn acquire() -> Option<Self> {
        #[cfg(windows)]
        {
            const ERROR_ALREADY_EXISTS: u32 = 183;
            let name: Vec<u16> = "Local\\LumenLabSingleInstanceMutex\0"
                .encode_utf16()
                .collect();
            let handle = unsafe { CreateMutexW(std::ptr::null(), 1, name.as_ptr()) };
            if handle.is_null() {
                // If mutex creation unexpectedly fails, allow startup rather than blocking the user.
                return Some(Self { handle });
            }
            let last_err = unsafe { GetLastError() };
            if last_err == ERROR_ALREADY_EXISTS {
                unsafe {
                    CloseHandle(handle);
                }
                return None;
            }
            Some(Self { handle })
        }

        #[cfg(not(windows))]
        {
            let lock_path = std::env::temp_dir().join("lumenlab.lock");
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&lock_path)
            {
                Ok(_) => Some(Self { lock_path }),
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => None,
                Err(_) => Some(Self { lock_path }),
            }
        }
    }
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        #[cfg(windows)]
        {
            if !self.handle.is_null() {
                unsafe {
                    CloseHandle(self.handle);
                }
            }
        }

        #[cfg(not(windows))]
        {
            let _ = std::fs::remove_file(&self.lock_path);
        }
    }
}
