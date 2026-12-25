//! Prototype of a new Liquid Light (LUMEN-70). Not part of the app.
//! `cargo run --release -p lumenlab-gpu --example liquid_light -- <folder> [clip|time]`
//! Saves stills and one sheet of them. `clip` adds ten seconds of video, which needs ffmpeg, and how bright
//! every frame is. `time` only measures speed. With `HEIGHT=2160` it draws in 4K.
use std::{
    future::Future,
    io::Write,
    pin::pin,
    process::{Command, Stdio},
    task::{Context, Poll, Waker},
    time::Instant,
};
use wgpu::TextureFormat::{R16Float, R32Float, Rgba8Unorm, Rgba32Float};
use wgpu::*;

const FINE: [u32; 2] = [1280, 768];
/// Length of the list. The same as in the shader.
const BUBBLES: u32 = 120;
const LEVELS: usize = 7;
const FRAMES: u32 = 600;
const STILLS: [u32; 18] = [
    30, 66, 72, 84, 105, 118, 126, 140, 170, 195, 235, 250, 300, 330, 370, 390, 430, 599,
];

fn wait<F: Future>(f: F) -> F::Output {
    let mut f = pin!(f);
    loop {
        if let Poll::Ready(v) = f.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
            return v;
        }
    }
}

/// A number to try out, from the environment.
fn setting(name: &str, default: f32) -> f32 {
    std::env::var(name).map_or(default, |v| v.parse().expect("a number"))
}

fn ease(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * x * (x * (x * 6.0 - 15.0) + 10.0)
}

/// Where the plates are pressed, the gap there, and how much wider it gets outward.
fn plates(t: f32) -> [f32; 4] {
    let (rest, down, up) = (0.75, setting("DOWN", 0.42), setting("UP", 1.0));
    let (press_time, lift_time) = (setting("PRESS", 0.3), setting("LIFT", 0.45));
    let presses = [(1.0, [0.47, 0.5]), (3.3, [0.56, 0.46]), (5.6, [0.48, 0.52])];
    let mut gap = rest;
    let mut middle = presses[0].1;
    for (start, at) in presses {
        // It moves over while the plates are apart.
        let part = ease((t - start + 0.8) / 0.8);
        for i in 0..2 {
            middle[i] += (at[i] - middle[i]) * part;
        }
        gap += (down - gap) * ease((t - start) / press_time);
        gap += (up - gap) * ease((t - start - 0.85) / lift_time);
    }
    gap += (rest - gap) * ease((t - 7.6) / 2.4);
    [middle[0], middle[1], gap, setting("BOWL", 0.35)]
}

/// How bright a picture is in 64 x 36 places, 0 to 1 as light and not as numbers in a file.
fn brightness(rgba: &[u8], [width, height]: [u32; 2]) -> Vec<f64> {
    let light: Vec<f64> = (0..256)
        .map(|v| {
            let v = f64::from(v) / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        })
        .collect();
    let mut sums = vec![(0.0, 0.0); 64 * 36];
    for y in (0..height).step_by(3) {
        for x in (0..width).step_by(3) {
            let i = ((y * width + x) * 4) as usize;
            let [r, g, b] = [0, 1, 2].map(|c| light[rgba[i + c] as usize]);
            let sum = &mut sums[(y * 36 / height * 64 + x * 64 / width) as usize];
            sum.0 += 0.2126 * r + 0.7152 * g + 0.0722 * b;
            sum.1 += 1.0;
        }
    }
    sums.iter().map(|(sum, count)| sum / count).collect()
}

fn average(places: &[f64]) -> f64 {
    places.iter().sum::<f64>() / places.len() as f64
}

/// Each press and lift: the whole picture before and after, and how much of it changes by a tenth of
/// full white or more, which is what counts as a flash in the web guidelines for safe flashing.
fn report_brightness(frames: &[Vec<f64>]) {
    for (name, from, to) in [
        ("press 1", 58, 80),
        ("lift 1", 108, 142),
        ("press 2", 196, 218),
        ("lift 2", 246, 280),
        ("press 3", 334, 356),
        ("lift 3", 384, 418),
        ("settle", 456, 599),
    ] {
        let (a, b) = (average(&frames[from]), average(&frames[to]));
        let changed = (frames[from].iter().zip(&frames[to]))
            .filter(|(a, b)| (*a - *b).abs() >= 0.1)
            .count();
        let quickest = (from..to)
            .map(|n| (average(&frames[n + 1]) - average(&frames[n])).abs())
            .fold(0.0, f64::max);
        println!(
            "{name}: {:.1}% to {:.1}% of full white, {:+.1} points, {:.0}% of the picture changes by 10 points or more, at most {:.1} points in one frame",
            a * 100.0,
            b * 100.0,
            (b - a) * 100.0,
            changed as f64 * 100.0 / frames[from].len() as f64,
            quickest * 100.0
        );
    }
}

fn main() {
    let folder = std::env::args().nth(1).expect("folder");
    let mode = std::env::args().nth(2).unwrap_or_default();
    let (clip, time) = (mode == "clip", mode == "time");
    let height = setting("HEIGHT", 1080.0) as u32;
    let out = [height * 16 / 9, height];
    let look = setting("LOOK", 1.0);
    let substeps = setting("SUB", 4.0) as u32;
    let cycles = setting("CYCLES", 1.0) as u32;
    let instance = Instance::new(InstanceDescriptor {
        backends: Backends::DX12,
        ..InstanceDescriptor::new_without_display_handle()
    });
    let adapter = wait(instance.request_adapter(&RequestAdapterOptions {
        power_preference: PowerPreference::HighPerformance,
        ..Default::default()
    }))
    .unwrap();
    let (device, queue) = wait(adapter.request_device(&DeviceDescriptor {
        required_features: Features::TIMESTAMP_QUERY | Features::TIMESTAMP_QUERY_INSIDE_ENCODERS,
        ..Default::default()
    }))
    .unwrap();
    println!("{}", adapter.get_info().name);
    let scope = device.push_error_scope(ErrorFilter::Validation);
    let shader = device.create_shader_module(ShaderModuleDescriptor {
        label: None,
        source: ShaderSource::Wgsl(include_str!("liquid.wgsl").into()),
    });
    drop(wait(scope.pop()));
    // Says where a mistake in the shader is.
    for message in wait(shader.get_compilation_info()).messages {
        println!("{:?} {}", message.location, message.message);
    }
    let mut entries = vec![BindGroupLayoutEntry {
        binding: 0,
        visibility: ShaderStages::VERTEX_FRAGMENT,
        ty: BindingType::Buffer {
            ty: BufferBindingType::Uniform,
            has_dynamic_offset: true,
            min_binding_size: None,
        },
        count: None,
    }];
    entries.extend([1, 2, 3, 4].map(|binding| BindGroupLayoutEntry {
        binding,
        visibility: ShaderStages::VERTEX_FRAGMENT,
        ty: BindingType::Texture {
            sample_type: TextureSampleType::Float { filterable: false },
            view_dimension: TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }));
    let bgl = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
        label: None,
        entries: &entries,
    });
    let layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &[Some(&bgl)],
        immediate_size: 0,
    });
    let pipe_from = |vertex: &str, entry: &str, format: TextureFormat, blend, topology| {
        device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some(entry),
            layout: Some(&layout),
            vertex: VertexState {
                module: &shader,
                entry_point: Some(vertex),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(FragmentState {
                module: &shader,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                targets: &[Some(ColorTargetState {
                    format,
                    blend,
                    write_mask: ColorWrites::ALL,
                })],
            }),
            primitive: PrimitiveState {
                topology,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        })
    };
    let pipe =
        |entry: &str, format| pipe_from("vs", entry, format, None, PrimitiveTopology::TriangleList);
    let texture = |[width, height]: [u32; 2], format| {
        device.create_texture(&TextureDescriptor {
            label: None,
            size: Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format,
            usage: TextureUsages::RENDER_ATTACHMENT
                | TextureUsages::TEXTURE_BINDING
                | TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        })
    };
    let view = |size, format| texture(size, format).create_view(&Default::default());
    let pair = |size, format| [view(size, format), view(size, format)];
    let level = |l: usize| FINE.map(|side| side >> (l + 1));

    let none = view([1, 1], R32Float);
    let oil_tex = texture(FINE, R32Float);
    let oil = [
        oil_tex.create_view(&Default::default()),
        view(FINE, R32Float),
    ];
    let half = view(level(0), R32Float);
    let blurred = pair(level(0), R32Float);
    let state = view(level(0), Rgba32Float);
    let flow = view(level(0), Rgba32Float);
    let need: Vec<_> = (0..LEVELS).map(|l| view(level(l), Rgba32Float)).collect();
    let push: Vec<_> = (0..LEVELS).map(|l| pair(level(l), R32Float)).collect();
    let list = pair([BUBBLES, 1], Rgba32Float);
    let air = view(FINE, R16Float);
    // The oil without the bubbles, and blurred twice.
    let wet = view(FINE, R32Float);
    let soft = [0, 1, 2].map(|_| view(level(0), R32Float));
    let wide = [0, 1, 2].map(|_| view(level(1), R32Float));
    let shown = texture(out, Rgba8Unorm);
    let shown_view = shown.create_view(&Default::default());
    let uniform = device.create_buffer(&BufferDescriptor {
        label: None,
        size: 256 * 16,
        usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let read = device.create_buffer(&BufferDescriptor {
        label: None,
        size: u64::from(out[0] * out[1] * 4),
        usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let bind_all = |[a, b, c, d]: [&TextureView; 4]| {
        device.create_bind_group(&BindGroupDescriptor {
            label: None,
            layout: &bgl,
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: BindingResource::Buffer(BufferBinding {
                        buffer: &uniform,
                        offset: 0,
                        size: BufferSize::new(64),
                    }),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: BindingResource::TextureView(a),
                },
                BindGroupEntry {
                    binding: 2,
                    resource: BindingResource::TextureView(b),
                },
                BindGroupEntry {
                    binding: 3,
                    resource: BindingResource::TextureView(c),
                },
                BindGroupEntry {
                    binding: 4,
                    resource: BindingResource::TextureView(d),
                },
            ],
        })
    };
    let bind = |a: &TextureView, b: &TextureView| bind_all([a, b, &none, &none]);
    let draw = |enc: &mut CommandEncoder,
                to: &TextureView,
                work: Option<(&RenderPipeline, &BindGroup, u32)>,
                corners: u32,
                count: u32| {
        let mut pass = enc.begin_render_pass(&RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(RenderPassColorAttachment {
                view: to,
                depth_slice: None,
                resolve_target: None,
                ops: Operations {
                    load: LoadOp::Clear(Color::TRANSPARENT),
                    store: StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        if let Some((pipe, group, slot)) = work {
            pass.set_pipeline(pipe);
            pass.set_bind_group(0, group, &[slot * 256]);
            pass.draw(0..corners, 0..count);
        }
    };
    // Without a pipeline it only clears.
    let pass =
        |enc: &mut CommandEncoder,
         to: &TextureView,
         work: Option<(&RenderPipeline, &BindGroup, u32)>| draw(enc, to, work, 3, 1);
    let p_start = pipe("fs_start", R32Float);
    let p_half = pipe("fs_half", R32Float);
    let p_across = pipe("fs_across", R32Float);
    let p_down = pipe("fs_down", R32Float);
    let p_state = pipe("fs_state", Rgba32Float);
    let p_need = pipe("fs_need", Rgba32Float);
    let p_smooth = pipe("fs_smooth", R32Float);
    let p_coarser = pipe("fs_coarser", Rgba32Float);
    let p_finer = pipe("fs_finer", R32Float);
    let p_flow = pipe("fs_flow", Rgba32Float);
    let p_carry = pipe("fs_carry", R32Float);
    let p_sharpen = pipe("fs_sharpen", R32Float);
    let p_show = pipe("fs_show", Rgba8Unorm);
    let p_bubbles = pipe("fs_bubbles", Rgba32Float);
    let p_wet = pipe("fs_wet", R32Float);
    // Where bubbles touch, the clearer one counts.
    let most = BlendComponent {
        src_factor: BlendFactor::One,
        dst_factor: BlendFactor::One,
        operation: BlendOperation::Max,
    };
    let most = BlendState {
        color: most,
        alpha: most,
    };
    let strip = PrimitiveTopology::TriangleStrip;
    let p_bubble = pipe_from("vs_bubble", "fs_bubble", R16Float, Some(most), strip);

    let g_none = bind(&none, &none);
    let g_half = [0, 1].map(|i: usize| bind(&oil[i], &none));
    let g_across = bind(&half, &none);
    let g_down = bind(&blurred[0], &none);
    let g_state = bind(&half, &blurred[1]);
    let g_need = bind(&state, &none);
    let g_level: Vec<_> = (0..LEVELS)
        .map(|l| [0, 1].map(|i: usize| bind(&need[l], &push[l][i])))
        .collect();
    let g_finer: Vec<_> = (0..LEVELS - 1)
        .map(|l| bind(&push[l][0], &push[l + 1][0]))
        .collect();
    let g_flow = bind(&state, &push[0][0]);
    let g_carry = bind(&oil[0], &flow);
    let g_oil = [0, 1].map(|i: usize| bind(&oil[i], &blurred[1]));
    let g_show = if look == 0.0 {
        bind(&oil[0], &blurred[1])
    } else {
        bind_all([&wet, &soft[2], &wide[2], &none])
    };
    let g_bubbles = [0, 1].map(|i: usize| bind_all([&list[i], &flow, &blurred[1], &none]));
    let g_bubble = bind(&list[0], &none);
    let g_wet = bind(&oil[0], &air);
    let g_soft = [&wet, &soft[0], &soft[1]].map(|from| bind(from, &none));
    let g_wide = [&soft[2], &wide[0], &wide[1]].map(|from| bind(from, &none));
    let queries = device.create_query_set(&QuerySetDescriptor {
        label: None,
        ty: QueryType::Timestamp,
        count: 3 * FRAMES,
    });

    // The pressure of a level always ends in the first of its pair, so smoothing goes in twos.
    let smooth = |enc: &mut CommandEncoder, l: usize, twos: u32, s: u32| {
        for _ in 0..twos {
            pass(enc, &push[l][1], Some((&p_smooth, &g_level[l][0], s)));
            pass(enc, &push[l][0], Some((&p_smooth, &g_level[l][1], s)));
        }
    };
    let blur = |enc: &mut CommandEncoder, which: usize, s: u32| {
        pass(enc, &half, Some((&p_half, &g_half[which], s)));
        pass(enc, &blurred[0], Some((&p_across, &g_across, s)));
        pass(enc, &blurred[1], Some((&p_down, &g_down, s)));
    };
    let frame = |n: u32| {
        let dt = 1.0 / (60.0 * substeps as f32);
        let mut bytes = vec![0u8; 256 * substeps as usize];
        for s in 0..substeps {
            let t = n as f32 / 60.0 + (s + 1) as f32 * dt;
            let (now, before) = (plates(t), plates(t - dt));
            // Tension is only strong while the liquid rushes. At rest it would undo the fingers.
            let speed = ((now[2] - before[2]) / dt).abs() / now[2];
            let tension =
                setting("CALM", 250.0) + setting("TENSION", 2000.0) * (speed / 2.0).min(1.0);
            let raw: [[f32; 4]; 4] = [
                now,
                before,
                [dt, tension, setting("THIN", 12.0), t],
                [look, out[0] as f32, 0.0, 0.0],
            ];
            let start = 256 * s as usize;
            bytes[start..start + 64].copy_from_slice(bytemuck::cast_slice(&raw));
        }
        queue.write_buffer(&uniform, 0, &bytes);
        let mut encoder = device.create_command_encoder(&Default::default());
        let enc = &mut encoder;
        enc.write_timestamp(&queries, 3 * n);
        for s in 0..substeps {
            pass(enc, &state, Some((&p_state, &g_state, s)));
            pass(enc, &need[0], Some((&p_need, &g_need, s)));
            // Large differences in pressure are found on coarse grids, small ones on fine grids.
            for _ in 0..cycles {
                for l in 0..LEVELS - 1 {
                    if l > 0 {
                        pass(enc, &push[l][0], None);
                    }
                    smooth(enc, l, 1, s);
                    pass(enc, &need[l + 1], Some((&p_coarser, &g_level[l][0], s)));
                }
                pass(enc, &push[LEVELS - 1][0], None);
                smooth(enc, LEVELS - 1, 6, s);
                for l in (0..LEVELS - 1).rev() {
                    pass(enc, &push[l][1], Some((&p_finer, &g_finer[l], s)));
                    pass(enc, &push[l][0], Some((&p_smooth, &g_level[l][1], s)));
                    smooth(enc, l, 1, s);
                }
            }
            pass(enc, &flow, Some((&p_flow, &g_flow, s)));
            pass(enc, &oil[1], Some((&p_carry, &g_carry, s)));
            blur(enc, 1, s);
            let (from, to) = (s as usize % 2, (s as usize + 1) % 2);
            pass(enc, &list[to], Some((&p_bubbles, &g_bubbles[from], s)));
            pass(enc, &oil[0], Some((&p_sharpen, &g_oil[1], s)));
            pass(enc, &oil[1], Some((&p_sharpen, &g_oil[0], s)));
            pass(enc, &oil[0], Some((&p_sharpen, &g_oil[1], s)));
        }
        enc.write_timestamp(&queries, 3 * n + 1);
        let s = substeps - 1;
        draw(enc, &air, Some((&p_bubble, &g_bubble, s)), 4, BUBBLES);
        pass(enc, &wet, Some((&p_wet, &g_wet, s)));
        for (to, group) in [(&soft, &g_soft), (&wide, &g_wide)] {
            for (i, pipe) in [&p_half, &p_across, &p_down].into_iter().enumerate() {
                pass(enc, &to[i], Some((pipe, &group[i], s)));
            }
        }
        pass(enc, &shown_view, Some((&p_show, &g_show, s)));
        enc.write_timestamp(&queries, 3 * n + 2);
        queue.submit([encoder.finish()]);
    };
    let done = || {
        device.poll(PollType::wait_indefinitely()).unwrap();
    };
    let shot = || {
        let mut enc = device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            shown.as_image_copy(),
            TexelCopyBufferInfo {
                buffer: &read,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(out[0] * 4),
                    rows_per_image: None,
                },
            },
            shown.size(),
        );
        queue.submit([enc.finish()]);
        read.slice(..).map_async(MapMode::Read, |r| r.unwrap());
        done();
        let data = read.slice(..).get_mapped_range().unwrap().to_vec();
        read.unmap();
        data
    };
    let stats = |name: &str, t: &Texture| {
        let floats = t.format().block_copy_size(None).unwrap() / 4;
        let row = t.width() * floats * 4;
        let buffer = device.create_buffer(&BufferDescriptor {
            label: None,
            size: u64::from(row * t.height()),
            usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = device.create_command_encoder(&Default::default());
        enc.copy_texture_to_buffer(
            t.as_image_copy(),
            TexelCopyBufferInfo {
                buffer: &buffer,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: None,
                },
            },
            t.size(),
        );
        queue.submit([enc.finish()]);
        buffer.slice(..).map_async(MapMode::Read, |r| r.unwrap());
        done();
        let bytes = buffer.slice(..).get_mapped_range().unwrap().to_vec();
        let v: Vec<f32> = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| f32::from_le_bytes(*c))
            .collect();
        let bad = v.iter().filter(|x| !x.is_finite()).count();
        let ok = v.iter().filter(|x| x.is_finite());
        let (lo, hi) = ok
            .clone()
            .fold((f32::MAX, f32::MIN), |(l, h), x| (l.min(*x), h.max(*x)));
        let mean = ok.map(|x| f64::from(*x)).sum::<f64>() / v.len() as f64;
        println!("{name}: {lo} to {hi}, mean {mean:.4}, broken {bad}");
    };
    let restart = || {
        let mut enc = device.create_command_encoder(&Default::default());
        pass(&mut enc, &oil[0], Some((&p_start, &g_none, 0)));
        pass(&mut enc, &push[0][0], None);
        pass(&mut enc, &list[0], None);
        blur(&mut enc, 0, 0);
        queue.submit([enc.finish()]);
    };

    let ticks = || -> Vec<[u64; 3]> {
        let size = u64::from(3 * FRAMES) * 8;
        let buffer = |usage| {
            device.create_buffer(&BufferDescriptor {
                label: None,
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let solved = buffer(BufferUsages::QUERY_RESOLVE | BufferUsages::COPY_SRC);
        let read = buffer(BufferUsages::COPY_DST | BufferUsages::MAP_READ);
        let mut enc = device.create_command_encoder(&Default::default());
        enc.resolve_query_set(&queries, 0..3 * FRAMES, &solved, 0);
        enc.copy_buffer_to_buffer(&solved, 0, &read, 0, size);
        queue.submit([enc.finish()]);
        read.slice(..).map_async(MapMode::Read, |r| r.unwrap());
        done();
        let bytes = read.slice(..).get_mapped_range().unwrap().to_vec();
        bytemuck::pod_collect_to_vec(&bytes)
    };

    // Speed, without reading pictures back. Every frame waits for the graphics card.
    if time {
        // Once as fast as it can, and once at 60 frames a second, as in the app.
        for paced in [false, true] {
            restart();
            let mut whole = Vec::new();
            let begin = Instant::now();
            for n in 0..FRAMES {
                if paced {
                    while begin.elapsed().as_secs_f64() * 60.0 < f64::from(n) {
                        std::thread::sleep(std::time::Duration::from_micros(300));
                    }
                }
                let start = Instant::now();
                frame(n);
                done();
                whole.push(start.elapsed().as_secs_f64() * 1000.0);
            }
            let ticks = ticks();
            let part = |from: usize, to: usize| -> Vec<f64> {
                let ms = f64::from(queue.get_timestamp_period()) / 1e6;
                ticks
                    .iter()
                    .map(|t| (t[to] - t[from]) as f64 * ms)
                    .collect()
            };
            println!(
                "{height}p, {}:",
                if paced { "60 a second" } else { "flat out" }
            );
            for (name, mut times) in [
                ("whole frame", whole),
                ("graphics card", part(0, 2)),
                ("  liquid", part(0, 1)),
                ("  light", part(1, 2)),
            ] {
                times.drain(..30);
                let late = times.iter().filter(|t| **t > 1000.0 / 60.0).count();
                times.sort_by(f64::total_cmp);
                let count = times.len();
                println!(
                    "  {name}: middle {:.2} ms, slowest 1% from {:.2} ms, slowest {:.2} ms, over 16.7 ms: {late} of {count}",
                    times[count / 2],
                    times[count * 99 / 100],
                    times[count - 1]
                );
            }
        }
        return;
    }

    restart();
    let mut film = clip.then(|| {
        let args = "-v error -y -f rawvideo -pix_fmt rgba -s 1920x1080 -r 60 -i - -c:v libx264 -crf 16 -pix_fmt yuv420p";
        Command::new("ffmpeg")
            .args(args.split(' '))
            .arg(format!("{folder}/clip.mp4"))
            .stdin(Stdio::piped())
            .spawn()
            .expect("ffmpeg")
    });
    let mut bright = Vec::new();
    let mut sheet = image::RgbaImage::new(480 * 3, 270 * 6);
    for n in 0..FRAMES {
        frame(n);
        let still = STILLS.iter().position(|still| *still == n);
        if film.is_none() && still.is_none() {
            continue;
        }
        let data = shot();
        if clip {
            bright.push(brightness(&data, out));
        }
        if let Some(film) = &mut film {
            film.stdin.as_mut().unwrap().write_all(&data).unwrap();
        }
        if let Some(i) = still {
            stats(&format!("oil in frame {n}"), &oil_tex);
            let picture = image::RgbaImage::from_raw(out[0], out[1], data).unwrap();
            picture.save(format!("{folder}/{n:03}.png")).unwrap();
            let small = image::imageops::thumbnail(&picture, 480, 270);
            let (x, y) = ((i % 3) as i64 * 480, (i / 3) as i64 * 270);
            image::imageops::replace(&mut sheet, &small, x, y);
        }
    }
    if clip {
        report_brightness(&bright);
        let lines: Vec<_> = (bright.iter().enumerate())
            .map(|(n, b)| format!("{n},{:.4}", average(b)))
            .collect();
        std::fs::write(format!("{folder}/brightness.csv"), lines.join("\n")).unwrap();
    }
    sheet.save(format!("{folder}/sheet.png")).unwrap();
    if let Some(mut film) = film {
        drop(film.stdin.take());
        film.wait().unwrap();
    }
}
