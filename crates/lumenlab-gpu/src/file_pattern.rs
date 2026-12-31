//! Patterns from files (`pattern_files.rs` in `lumenlab-core` reads them). The app does not know such
//! a shader before it runs, so three things are different from the patterns of the app:
//!
//! - It is prepared on a thread, as that can take a second. Until then the pattern is black.
//! - What is wrong with it comes back as text, and does not end the app.
//! - It only fills in the functions of `pattern_file.wgsl`. It can't read or write anything else.
//!
//! A shader that never ends can't be found that way. That is what `check_file.rs` is for, which has to
//! say yes before a file gets here.
//!
//! The picture is drawn here, so a look only has to show it. What happens to a memory when a look is
//! switched, frozen or exported is the same as for the other patterns, see `growth.rs`.

use std::collections::HashMap;
use std::error::Error;
use std::sync::{Arc, OnceLock};

use bytemuck::{Pod, Zeroable};
use wgpu::TextureFormat::{Rgba16Float, Rgba32Float};
use wgpu::naga;

use crate::context::block_on;
use crate::growth::{GrowthPace, MAIN_KEY, StepClock};
use crate::ink::{FULL, SMALL_HEIGHT, STRIDE, draw, texture, view};
use crate::pipeline::fullscreen_pipeline;
use crate::still::STILL_KEY;
use crate::types::{GpuPatternMemory, GpuVisualizerParams};

/// What a pattern file can use, put behind its shader so that the lines in a message are its own.
pub const PATTERN_FILE_WGSL: &str = concat!(
    "\n",
    include_str!("shaders/pattern_file.wgsl"),
    include_str!("shaders/random.wgsl"),
);
/// The same for a pattern with memory, behind the other one.
pub const PATTERN_FILE_MEMORY_WGSL: &str = include_str!("shaders/pattern_file_memory.wgsl");

/// Stored pictures to keep, also of looks that are not shown now.
const KEPT: usize = 6;
const BATCH: u32 = 32;
/// Steps for each frame while a new memory settles, live and behind the live picture.
const SETTLE_STEPS: [u32; 2] = [48, 24];
/// The same for a memory with more cells than this.
const LARGE: u32 = 540;
const LARGE_SETTLE_STEPS: [u32; 2] = [12, 6];
/// Reading a shader goes deeper with every bracket in it, and a thread that runs out of room ends
/// the whole app.
const COMPILE_STACK: usize = 64 * 1024 * 1024;

/// Matches `Uniforms` in `pattern_file.wgsl`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
struct FileUniformsRaw {
    params: [f32; 3],
    time: f32,
    music: [f32; 4],
    resolution: [f32; 2],
    step: f32,
    unused: f32,
    own: [f32; 16],
}

struct Pipelines {
    show: wgpu::RenderPipeline,
    /// Seed and grow.
    memory: Option<[wgpu::RenderPipeline; 2]>,
}

type Prepared = Arc<OnceLock<Result<Pipelines, String>>>;

struct FileShader {
    source: Arc<str>,
    memory: Option<GpuPatternMemory>,
    /// Prepared when it is first shown.
    pipelines: Option<Prepared>,
    was_drawn: bool,
}

struct StoredMemory {
    /// One is read and the other one written, and then they swap.
    textures: [wgpu::Texture; 2],
    views: [wgpu::TextureView; 2],
    now: usize,
}

struct StoredFile {
    clock: StepClock,
    memory: Option<StoredMemory>,
    /// For reading each of the two sides of the memory.
    groups: [wgpu::BindGroup; 2],
    uniforms: wgpu::Buffer,
    /// The finished picture, for outputs up to 1080p and for larger ones.
    pictures: [Option<wgpu::TextureView>; 2],
    /// Which of the two was drawn last, and with what.
    drawn: Option<(usize, FileUniformsRaw)>,
    /// The music at the last step.
    music: [f32; 4],
    last_frame: u64,
}

pub(crate) struct FileGrowth {
    layout: wgpu::BindGroupLayout,
    /// For the memory of a pattern that has none.
    empty: wgpu::TextureView,
    shaders: HashMap<u64, FileShader>,
    kept: HashMap<(String, u64), StoredFile>,
    frame: u64,
    /// How high the finished pictures are.
    pub heights: [u32; 2],
}

impl FileGrowth {
    pub fn new(device: &wgpu::Device) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bgl_file"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        Self {
            layout,
            empty: view(&texture(device, [1, 1], Rgba32Float)),
            shaders: HashMap::new(),
            kept: HashMap::new(),
            frame: 0,
            heights: [1080, 2160],
        }
    }

    /// Adds a pattern, or changes the one with this id. The same one again changes nothing.
    pub fn set(&mut self, id: u64, source: &str, memory: Option<GpuPatternMemory>) {
        let is_same = |old: &FileShader| old.source.as_ref() == source && old.memory == memory;
        if self.shaders.get(&id).is_some_and(is_same) {
            return;
        }
        self.remove(id);
        let shader = FileShader {
            source: source.into(),
            memory,
            pipelines: None,
            was_drawn: false,
        };
        self.shaders.insert(id, shader);
    }

    pub fn remove(&mut self, id: u64) {
        self.shaders.remove(&id);
        self.kept.retain(|(_, of), _| *of != id);
    }

    pub fn begin_frame(&mut self) {
        self.frame += 1;
        while self.kept.len() > KEPT {
            let oldest = (self.kept.iter())
                .filter(|(_, stored)| stored.last_frame + 1 < self.frame)
                .min_by_key(|(_, stored)| stored.last_frame)
                .map(|(key, _)| key.clone());
            match oldest {
                Some(key) => self.kept.remove(&key),
                None => break,
            };
        }
    }

    pub fn forget(&mut self) {
        self.kept.clear();
    }

    pub fn forget_source(&mut self, key: &str) {
        self.kept.retain(|(source, _), _| source != key);
    }

    /// Whether there is nothing more to wait for. Also if the pattern does not work or is not here.
    pub fn is_grown(&self, key: &str, id: u64) -> bool {
        let Some(shader) = self.shaders.get(&id) else {
            return true;
        };
        match shader.pipelines.as_ref().and_then(|p| p.get()) {
            None => false,
            Some(Err(_)) => true,
            Some(Ok(_)) => (self.kept.get(&(key.to_string(), id)))
                .is_some_and(|stored| stored.clock.settling == 0),
        }
    }

    pub fn picture(&self, key: &str, id: u64) -> Option<(&wgpu::TextureView, f32)> {
        let stored = self.kept.get(&(key.to_string(), id))?;
        let (which, drawn) = stored.drawn?;
        Some((stored.pictures[which].as_ref()?, drawn.time))
    }

    /// The patterns that were drawn in this frame, or are about to be drawn for the first time.
    pub fn on(&self) -> Vec<u64> {
        let is_shown = |id: u64| {
            (self.kept.iter())
                .any(|((_, of), stored)| *of == id && stored.last_frame + 1 >= self.frame)
        };
        let mut on: Vec<_> = (self.shaders.iter())
            .filter(|(id, shader)| {
                let prepared = shader.pipelines.as_ref();
                let is_wrong = |p: &Prepared| p.get().is_some_and(Result::is_err);
                prepared.is_some_and(|p| !is_wrong(p)) && (!shader.was_drawn || is_shown(**id))
            })
            .map(|(id, _)| *id)
            .collect();
        on.sort_unstable();
        on
    }

    /// Prepares the shader on a thread if nobody did yet.
    fn prepare(&mut self, device: &wgpu::Device, id: u64) -> Option<Prepared> {
        let layout = &self.layout;
        let shader = self.shaders.get_mut(&id)?;
        let prepared = shader.pipelines.get_or_insert_with(|| {
            let prepared = Prepared::default();
            let (device, layout) = (device.clone(), layout.clone());
            let (source, remembers) = (Arc::clone(&shader.source), shader.memory.is_some());
            let done = Arc::clone(&prepared);
            let started = std::thread::Builder::new()
                .name("pattern-file".into())
                .stack_size(COMPILE_STACK)
                .spawn(move || {
                    // Also when it panics, or whoever waits for it would wait forever.
                    let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        Pipelines::new(&device, &layout, &source, remembers)
                    }));
                    let made = made.unwrap_or_else(|_| Err("The shader can't be read".into()));
                    if let Err(problem) = &made {
                        log::warn!("Pattern file {id:016x}: {problem}");
                    }
                    let _ = done.set(made);
                });
            if let Err(err) = started {
                let _ = prepared.set(Err(err.to_string()));
            }
            prepared
        });
        Some(Arc::clone(prepared))
    }

    /// Waits until the shader is prepared, and says what is wrong with it.
    pub fn problem(&mut self, device: &wgpu::Device, id: u64) -> Option<String> {
        match self.prepare(device, id) {
            Some(prepared) => prepared.wait().as_ref().err().cloned(),
            None => Some("There is no such pattern".into()),
        }
    }

    /// Lets the memory of a source go on until its clock, and draws the pattern for an output
    /// `height` pixels high.
    pub fn advance(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        key: &str,
        params: &GpuVisualizerParams,
        height: u32,
        pace: GrowthPace,
    ) {
        let id = params.gen_file;
        let Some(prepared) = self.prepare(device, id) else {
            return;
        };
        if matches!(pace, GrowthPace::AtOnce | GrowthPace::Still) {
            prepared.wait();
        }
        let Some(Ok(pipes)) = prepared.get() else {
            return;
        };
        let Some(shader) = self.shaders.get_mut(&id) else {
            return;
        };
        shader.was_drawn = true;
        let memory = shader.memory;
        // A pattern without memory takes no steps, and shows the clock as it is.
        let rate = memory.map_or(60.0, |memory| f64::from(memory.steps));
        let now = f64::from(params.gen_time) * rate;
        let id = (key.to_string(), id);
        if !self.kept.contains_key(&id) {
            let new = self.create(device, queue, &id, memory, now);
            self.kept.insert(id.clone(), new);
        }
        let Some(stored) = self.kept.get_mut(&id) else {
            return;
        };

        let was_away = stored.last_frame + 1 < self.frame;
        if pace != GrowthPace::Still {
            stored.last_frame = self.frame;
        }
        let uniforms = |time: f64, size: [u32; 2], music: [f32; 4]| FileUniformsRaw {
            params: [params.gen_param1, params.gen_param2, params.gen_param3],
            time: time as f32,
            music,
            resolution: size.map(|side| side as f32),
            step: if memory.is_some() {
                (1.0 / rate) as f32
            } else {
                0.0
            },
            unused: 0.0,
            own: params.gen_faders,
        };

        let mut total = 0;
        if let (Some(memory), Some(cells), Some([seed, grow])) =
            (memory, &mut stored.memory, &pipes.memory)
        {
            let is_new = stored.clock.settling == memory.settle && stored.clock.taken == 0;
            let is_first = is_new && stored.drawn.is_none();
            let before = stored.clock;
            let settle_steps = if memory.cells > LARGE {
                LARGE_SETTLE_STEPS
            } else {
                SETTLE_STEPS
            };
            // As many as it needs at 15 frames a second.
            let most = memory.steps.div_ceil(15).max(1);
            total = (stored.clock).take(now, was_away, pace, settle_steps, most);
            let last_music = stored.music;
            // The steps of one frame go from the music of the last frame to that of this one.
            let music = |step: u32| -> [f32; 4] {
                let part = step as f32 / total as f32;
                std::array::from_fn(|i| last_music[i] + (params.music[i] - last_music[i]) * part)
            };
            let size = memory.size();
            let first = steps_so_far(&before);
            let mut done = 0;
            while done < total || (is_first && done == 0) {
                let count = (total - done).min(BATCH);
                let mut bytes = vec![0u8; (u64::from(count.max(1)) * STRIDE) as usize];
                for i in 0..count.max(1) {
                    let time = (first + i64::from(done + i)) as f64 / rate;
                    let music = if total == 0 {
                        params.music
                    } else {
                        music(done + i + 1)
                    };
                    let start = (u64::from(i) * STRIDE) as usize;
                    bytes[start..start + size_of::<FileUniformsRaw>()]
                        .copy_from_slice(bytemuck::bytes_of(&uniforms(time, size, music)));
                }
                queue.write_buffer(&stored.uniforms, 0, &bytes);
                let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("lumenlab_file_enc"),
                });
                let mut step = |from: &wgpu::BindGroup, to, slot, pipeline| {
                    draw(&mut encoder, &[to], from, slot, &[(pipeline, FULL)]);
                };
                if is_first && done == 0 {
                    let (from, to) = (&stored.groups[1 - cells.now], &cells.views[cells.now]);
                    step(from, to, 0, seed);
                }
                for i in 0..count {
                    let next = 1 - cells.now;
                    step(&stored.groups[cells.now], &cells.views[next], i, grow);
                    cells.now = next;
                }
                queue.submit([encoder.finish()]);
                done += count.max(1);
            }
            if total > 0 {
                stored.music = params.music;
            }
        }

        // The finished picture. When nothing has changed, the last one is right still.
        let which = usize::from(height > SMALL_HEIGHT);
        let size = [self.heights[which] * 16 / 9, self.heights[which]];
        let time = match memory {
            None => f64::from(params.gen_time),
            Some(_) if stored.clock.settling == 0 => {
                (steps_so_far(&stored.clock) as f64 + stored.clock.seen.fract()) / rate
            }
            // While it settles, its clock stands still.
            Some(_) => steps_so_far(&stored.clock) as f64 / rate,
        };
        let raw = uniforms(time, size, params.music);
        if total == 0 && stored.drawn == Some((which, raw)) {
            return;
        }
        if which == 0 && pace != GrowthPace::Still {
            stored.pictures[1] = None;
        }
        let target =
            stored.pictures[which].get_or_insert_with(|| view(&texture(device, size, Rgba16Float)));
        queue.write_buffer(&stored.uniforms, 0, bytemuck::bytes_of(&raw));
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("lumenlab_file_show_enc"),
        });
        let group = &stored.groups[stored.memory.as_ref().map_or(0, |cells| cells.now)];
        draw(&mut encoder, &[target], group, 0, &[(&pipes.show, FULL)]);
        queue.submit([encoder.finish()]);
        stored.drawn = Some((which, raw));
    }

    /// Starts as a copy of another picture of the pattern, if there is one.
    fn create(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        (key, id): &(String, u64),
        memory: Option<GpuPatternMemory>,
        now: f64,
    ) -> StoredFile {
        let mut cells = memory.map(|memory| {
            let textures = [0, 1].map(|_| texture(device, memory.size(), Rgba32Float));
            StoredMemory {
                views: textures.each_ref().map(view),
                textures,
                now: 0,
            }
        });
        let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("lumenlab_file_u"),
            size: u64::from(BATCH) * STRIDE,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let groups = [0, 1].map(|i: usize| {
            let read = cells.as_ref().map_or(&self.empty, |cells| &cells.views[i]);
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("bg_file"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                            buffer: &uniforms,
                            offset: 0,
                            size: wgpu::BufferSize::new(size_of::<FileUniformsRaw>() as u64),
                        }),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(read),
                    },
                ],
            })
        });
        let settling = memory.map_or(0, |memory| memory.settle);
        let mut clock = StepClock {
            taken: 0,
            settling,
            seen: now,
        };
        let mut music = [0.0; 4];
        // The main picture, or else the one shown last.
        let other = (self.kept.iter())
            .filter(|((other, of), _)| of == id && key != STILL_KEY && other != STILL_KEY)
            .max_by_key(|((other, _), stored)| (other == MAIN_KEY, stored.last_frame));
        if let Some((_, other)) = other
            && let (Some(from), Some(to)) = (&other.memory, &mut cells)
            && other.drawn.is_some()
        {
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("lumenlab_file_copy_enc"),
            });
            for (from, to) in from.textures.iter().zip(&to.textures) {
                encoder.copy_texture_to_texture(
                    from.as_image_copy(),
                    to.as_image_copy(),
                    to.size(),
                );
            }
            queue.submit([encoder.finish()]);
            to.now = from.now;
            music = other.music;
            clock = StepClock {
                seen: now,
                ..other.clock
            };
        }
        StoredFile {
            clock,
            memory: cells,
            groups,
            uniforms,
            pictures: [None, None],
            drawn: None,
            music,
            last_frame: self.frame,
        }
    }
}

/// Steps since it settled, below 0 until then.
fn steps_so_far(clock: &StepClock) -> i64 {
    clock.taken as i64 - i64::from(clock.settling)
}

/// An error with what caused it, in one line.
fn whole_message(err: &dyn Error) -> String {
    let mut text = err.to_string();
    let mut next = err.source();
    while let Some(err) = next {
        text += &format!(": {err}");
        next = err.source();
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Pipelines {
    fn new(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        source: &str,
        remembers: bool,
    ) -> Result<Self, String> {
        let mut whole = format!("{source}{PATTERN_FILE_WGSL}");
        if remembers {
            whole += PATTERN_FILE_MEMORY_WGSL;
        }
        let lines = source.lines().count() as u32;
        let told = |at: Option<naga::SourceLocation>, message: String| match at {
            Some(at) if at.line_number <= lines => format!("Line {}: {message}", at.line_number),
            _ => message,
        };
        // Read here first, as the message of wgpu is many lines long.
        let module = naga::front::wgsl::parse_str(&whole)
            .map_err(|err| told(err.location(&whole), whole_message(&err)))?;
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .map_err(|err| told(err.location(&whole), whole_message(err.as_inner())))?;

        let scopes = [wgpu::ErrorFilter::Validation, wgpu::ErrorFilter::Internal]
            .map(|filter| device.push_error_scope(filter));
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("lumenlab_file_wgsl"),
            source: wgpu::ShaderSource::Wgsl(whole.into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("pl_file"),
            bind_group_layouts: &[Some(layout)],
            immediate_size: 0,
        });
        let pipeline = |entry, format| {
            fullscreen_pipeline(device, entry, &layout, &shader, entry, &[], format, None)
        };
        let pipelines = Self {
            show: pipeline("fs_show", Rgba16Float),
            memory: remembers.then(|| ["fs_seed", "fs_grow"].map(|e| pipeline(e, Rgba32Float))),
        };
        let mut problem = None;
        // The last one has to go first.
        for scope in scopes.into_iter().rev() {
            problem = block_on(scope.pop()).or(problem);
        }
        match problem {
            Some(err) => Err(format!(
                "The graphics card can't use this shader: {}",
                whole_message(&err)
            )),
            None => Ok(pipelines),
        }
    }
}
