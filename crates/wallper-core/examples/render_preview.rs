#[path = "../src/scene3d/mod.rs"]
mod scene3d;

use scene3d::{Scene3dRenderer, ScenePointer};
use std::path::PathBuf;
use wallper_shared::manifest::{ControlKind, ParamValue, WallpaperType, load_manifest};

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct WindowRectUniform {
    rect: [f32; 4],
    px_rect: [f32; 4],
}

fn local_time_hours() -> f32 {
    #[cfg(windows)]
    {
        let mut st = windows_sys::Win32::Foundation::SYSTEMTIME {
            wYear: 0,
            wMonth: 0,
            wDayOfWeek: 0,
            wDay: 0,
            wHour: 0,
            wMinute: 0,
            wSecond: 0,
            wMilliseconds: 0,
        };
        unsafe {
            windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut st);
        }
        st.wHour as f32 + st.wMinute as f32 / 60.0 + st.wSecond as f32 / 3600.0
    }
    #[cfg(not(windows))]
    {
        12.0
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct GlobalsUniform {
    resolution: [f32; 2],
    time: f32,
    dt: f32,
    mouse: [f32; 4],
    prev_mouse: [f32; 4],
    last_click: [f32; 4],
    params: [[f32; 4]; 4],
    window_count: u32,
    has_backdrop: u32,
    _pad0: u32,
    _pad1: u32,
    trail: [[f32; 4]; 8],
    trail_count: u32,
    _pad2: u32,
    _pad3: u32,
    _pad4: u32,
    windows: [WindowRectUniform; 16],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct BlurUniform {
    dir: [f32; 2],
    _pad: [f32; 2],
}

fn main() {
    let mut wallpaper_id = "glass-rain".to_string();
    let mut custom_out: Option<PathBuf> = None;
    let mut width: u32 = 640;
    let mut height: u32 = 360;
    let mut sim_frames: u32 = 32;
    let mut sim_dt: f32 = 0.025;
    let mut click_uv: Option<[f32; 2]> = None;
    let mut click_at_frame: u32 = 8;
    let mut mouse_uv: [f32; 2] = [0.5, 0.5];
    let mut preview_hour: Option<f32> = None;
    let mut overrides: std::collections::BTreeMap<String, String> = Default::default();

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--wallpaper" => {
                if let Some(v) = args.next() {
                    wallpaper_id = v;
                }
            }
            "--out" => {
                if let Some(v) = args.next() {
                    custom_out = Some(PathBuf::from(v));
                }
            }
            "--width" => {
                if let Some(v) = args.next() {
                    width = v.parse().unwrap_or(640).max(64);
                }
            }
            "--height" => {
                if let Some(v) = args.next() {
                    height = v.parse().unwrap_or(360).max(64);
                }
            }
            "--frames" => {
                if let Some(v) = args.next() {
                    sim_frames = v.parse().unwrap_or(32).max(2);
                }
            }
            "--dt" => {
                if let Some(v) = args.next() {
                    sim_dt = v.parse::<f32>().unwrap_or(0.025).clamp(0.004, 0.35);
                }
            }
            "--click" => {
                if let Some(v) = args.next() {
                    let parts: Vec<&str> = v.split(',').collect();
                    if parts.len() == 2 {
                        if let (Ok(cx), Ok(cy)) = (parts[0].parse::<f32>(), parts[1].parse::<f32>()) {
                            click_uv = Some([cx, cy]);
                        }
                    }
                }
            }
            "--click-frame" => {
                if let Some(v) = args.next() {
                    click_at_frame = v.parse().unwrap_or(8);
                }
            }
            "--mouse" => {
                if let Some(v) = args.next() {
                    let parts: Vec<&str> = v.split(',').collect();
                    if parts.len() == 2 {
                        if let (Ok(mx), Ok(my)) = (parts[0].parse::<f32>(), parts[1].parse::<f32>()) {
                            mouse_uv = [mx, my];
                        }
                    }
                }
            }
            "--param" => {
                if let Some(kv) = args.next() {
                    if let Some((k, v)) = kv.split_once('=') {
                        overrides.insert(k.to_string(), v.to_string());
                    }
                }
            }
            "--hour" => {
                if let Some(v) = args.next() {
                    if let Ok(h) = v.parse::<f32>() {
                        preview_hour = Some(h.rem_euclid(24.0));
                    }
                }
            }
            _ => {}
        }
    }

    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("wallpapers")
        .join(&wallpaper_id);
    let manifest = load_manifest(&root.join("wallpaper.json")).expect("load manifest");
    let wgsl = std::fs::read_to_string(root.join(&manifest.entry)).expect("read entry shader");

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::DX12 | wgpu::Backends::VULKAN,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::LowPower,
        compatible_surface: None,
        force_fallback_adapter: false,
        ..Default::default()
    }))
    .expect("GPU adapter");
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("preview-device"),
        required_features: wgpu::Features::empty(),
        required_limits: wgpu::Limits::downlevel_defaults(),
        experimental_features: wgpu::ExperimentalFeatures::disabled(),
        memory_hints: wgpu::MemoryHints::MemoryUsage,
        trace: wgpu::Trace::Off,
        default_queue: wgpu::QueueDescriptor::default(),
    }))
    .expect("GPU device");

    let out_path = custom_out.unwrap_or_else(|| root.join("preview.jpg"));
    if manifest.wallpaper_type == WallpaperType::NativeScene {
        let mut effective = wallper_shared::manifest::default_params(&manifest);
        for ctrl in &manifest.controls {
            if let Some(raw) = overrides.get(&ctrl.id) {
                let pv = match ctrl.kind {
                    ControlKind::Slider => ParamValue::Float(raw.parse::<f32>().unwrap_or(0.5)),
                    ControlKind::Toggle => ParamValue::Bool(raw == "true" || raw == "1"),
                    ControlKind::Select | ControlKind::Color => ParamValue::Text(raw.clone()),
                };
                effective.insert(ctrl.id.clone(), pv);
            }
        }
        let mut scene = Scene3dRenderer::new(
            &device,
            &queue,
            width,
            height,
            wgpu::TextureFormat::Rgba8Unorm,
            &root.join(&manifest.entry),
            &manifest,
            &effective,
        )
        .expect("init 3D native scene");
        let out_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("preview-scene3d-out"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            texture_binding_view_dimension: None,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let out_v = out_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let mut clicks = 0u32;
        let mut last_c = [0.5f32, 0.5f32];
        for step in 0..sim_frames {
            if let Some(c) = click_uv {
                if step == click_at_frame {
                    clicks += 1;
                    last_c = c;
                }
            }
            let ptr = ScenePointer {
                mouse_uv,
                prev_mouse_uv: mouse_uv,
                hovering_desktop: true,
                last_click_uv: last_c,
                click_count: clicks,
            };
            let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            scene.render(&queue, &mut enc, &out_v, sim_dt, ptr);
            queue.submit(Some(enc.finish()));
        }
        save_rgba_texture(&device, &queue, &out_tex, width, height, &out_path);
        return;
    }

    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("glass-rain-preview"),
        source: wgpu::ShaderSource::Wgsl(wgsl.as_str().into()),
    });

    let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: None,
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 3,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 4,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &[Some(&bgl)],
        immediate_size: 0,
    });

    let mk_pipe_fmt = |entry: &str, format: wgpu::TextureFormat| {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(entry),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some(entry),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        })
    };

    let backdrop_pipe = if wgsl.contains("fn fs_backdrop") {
        Some(mk_pipe_fmt("fs_backdrop", wgpu::TextureFormat::Rgba8Unorm))
    } else {
        None
    };
    let cond_pipe = if wgsl.contains("fn fs_condensation") {
        Some(mk_pipe_fmt("fs_condensation", wgpu::TextureFormat::Rgba16Float))
    } else {
        None
    };
    let main_pipe = mk_pipe_fmt("fs_main", wgpu::TextureFormat::Rgba8Unorm);

    if let Some(err) = pollster::block_on(scope.pop()) {
        let info = pollster::block_on(module.get_compilation_info());
        for msg in info.messages {
            eprintln!("WGSL {:?}: {}", msg.message_type, msg.message);
        }
        panic!("Shader validation failed: {err}");
    }

    let mk_tex_fmt = |usage: wgpu::TextureUsages, format: wgpu::TextureFormat| {
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            texture_binding_view_dimension: None,
            format,
            usage,
            view_formats: &[],
        });
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        (tex, view)
    };
    let mk_tex = |usage: wgpu::TextureUsages| mk_tex_fmt(usage, wgpu::TextureFormat::Rgba8Unorm);

    let (sharp, sharp_v) = mk_tex(
        wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST,
    );
    let (blur_tmp, blur_tmp_v) = {
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: 200, height: 112, depth_or_array_layers: 1 },
            mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2,
            texture_binding_view_dimension: None, format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING, view_formats: &[],
        });
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        (tex, view)
    };
    let (blur, blur_v) = {
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: 200, height: 112, depth_or_array_layers: 1 },
            mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2,
            texture_binding_view_dimension: None, format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING, view_formats: &[],
        });
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        (tex, view)
    };
    let (_ca, ca_v) = mk_tex_fmt(wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING, wgpu::TextureFormat::Rgba16Float);
    let (_cb, cb_v) = mk_tex_fmt(wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING, wgpu::TextureFormat::Rgba16Float);
    let (dummy_tex, dummy_v) = {
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            texture_binding_view_dimension: None,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
        (tex, view)
    };
    let (out_tex, out_v) = mk_tex(wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
    let _ = (&sharp, blur_tmp, blur, dummy_tex);

    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    });

    let defaults = wallper_shared::manifest::default_params(&manifest);
    let mut packed = [0.0f32; 16];
    for (idx, ctrl) in manifest.controls.iter().take(16).enumerate() {
        let ov = overrides.get(&ctrl.id);
        let v = defaults.get(&ctrl.id);
        packed[idx] = match ctrl.kind {
            ControlKind::Slider => ov
                .and_then(|s| s.parse::<f32>().ok())
                .or_else(|| v.and_then(|x| x.as_f32()))
                .unwrap_or(0.5),
            ControlKind::Toggle => ov
                .map(|s| s == "true" || s == "1")
                .or_else(|| v.and_then(|x| x.as_bool()))
                .map(|b| if b { 1.0 } else { 0.0 })
                .unwrap_or(0.0),
            ControlKind::Select => {
                let chosen = ov
                    .map(|s| s.as_str())
                    .or_else(|| v.and_then(|x| x.as_str()))
                    .unwrap_or("");
                ctrl.options
                    .iter()
                    .position(|o| o.value == chosen)
                    .unwrap_or(0) as f32
            }
            ControlKind::Color => 1.0,
        };
    }

    let mut has_backdrop = 0u32;
    if let Some(rel) = manifest.backdrop.as_ref() {
        let bpath = root.join(rel);
        if let Ok(img) = image::open(&bpath) {
            let resized = img.resize_to_fill(width, height, image::imageops::FilterType::Lanczos3);
            let rgba = resized.to_rgba8();
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &sharp,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &rgba,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * width),
                    rows_per_image: Some(height),
                },
                wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            );
            has_backdrop = 1;
        }
    }

    let mut globals = GlobalsUniform {
        resolution: [width as f32, height as f32],
        time: 0.0,
        dt: sim_dt,
        mouse: [0.35, 0.55, 0.0, 1.0],
        prev_mouse: [0.35, 0.55, 0.0, 0.0],
        last_click: [0.5, 0.5, 99.0, 0.0],
        params: [
            [packed[0], packed[1], packed[2], packed[3]],
            [packed[4], packed[5], packed[6], packed[7]],
            [packed[8], packed[9], packed[10], packed[11]],
            [packed[12], packed[13], packed[14], packed[15]],
        ],
        window_count: 0,
        has_backdrop,
        _pad0: 0,
        _pad1: 0,
        trail: [[0.0; 4]; 8],
        trail_count: 0,
        _pad2: 0,
        _pad3: 0,
        _pad4: 0,
        windows: [WindowRectUniform {
            rect: [0.0; 4],
            px_rect: [0.0; 4],
        }; 16],
    };

    let ubo = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: core::mem::size_of::<GlobalsUniform>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    queue.write_buffer(&ubo, 0, bytemuck::bytes_of(&globals));

    let mk_bg = |cond_v: &wgpu::TextureView| {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: ubo.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&sharp_v) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&blur_v) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(cond_v) },
                wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::Sampler(&sampler) },
            ],
        })
    };

    // Bake backdrop (when not loaded from disk) + blur
    let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    if has_backdrop == 0 {
        if let Some(ref bpipe) = backdrop_pipe {
            let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: ubo.as_entire_binding() },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&dummy_v) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&dummy_v) },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&dummy_v) },
                    wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::Sampler(&sampler) },
                ],
            });
            let mut p = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &sharp_v,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            p.set_pipeline(bpipe);
            p.set_bind_group(0, &bg, &[]);
            p.draw(0..3, 0..1);
        }
    }

    // Simple blur pipeline for preview
    let blur_wgsl = r#"
struct BlurParams { dir: vec2<f32>, _pad: vec2<f32> };
@group(0) @binding(0) var<uniform> blur: BlurParams;
@group(0) @binding(1) var src_tex: texture_2d<f32>;
@group(0) @binding(2) var src_samp: sampler;
struct VOut { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> };
@vertex fn vs_b(@builtin(vertex_index) vid: u32) -> VOut {
    let x = f32(i32(vid & 1u) * 4 - 1);
    let y = f32(i32((vid >> 1u) & 1u) * 4 - 1);
    var out: VOut;
    out.pos = vec4<f32>(x, y, 0.0, 1.0);
    out.uv = vec2<f32>((x + 1.0) * 0.5, (1.0 - y) * 0.5);
    return out;
}
@fragment fn fs_b(in: VOut) -> @location(0) vec4<f32> {
    let w = array<f32, 5>(0.227027, 0.1945946, 0.1216216, 0.054054, 0.016216);
    var acc = textureSample(src_tex, src_samp, in.uv).rgb * w[0];
    for (var i = 1; i < 5; i++) {
        let off = blur.dir * f32(i) * 2.2;
        acc += textureSample(src_tex, src_samp, clamp(in.uv + off, vec2<f32>(0.002), vec2<f32>(0.998))).rgb * w[i];
        acc += textureSample(src_tex, src_samp, clamp(in.uv - off, vec2<f32>(0.002), vec2<f32>(0.998))).rgb * w[i];
    }
    return vec4<f32>(acc, 1.0);
}
"#;
    let blur_mod = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(blur_wgsl.into()),
    });
    let blur_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: None,
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    });
    let blur_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(&blur_bgl)], immediate_size: 0 });
    let blur_pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: Some(&blur_layout),
        vertex: wgpu::VertexState { module: &blur_mod, entry_point: Some("vs_b"), buffers: &[], compilation_options: Default::default() },
        fragment: Some(wgpu::FragmentState { module: &blur_mod, entry_point: Some("fs_b"), targets: &[Some(wgpu::ColorTargetState { format: wgpu::TextureFormat::Rgba8Unorm, blend: None, write_mask: wgpu::ColorWrites::ALL })], compilation_options: Default::default() }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    });
    let mk_blur = |dir: [f32; 2], src: &wgpu::TextureView| {
        let b = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: 16, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        queue.write_buffer(&b, 0, bytemuck::bytes_of(&BlurUniform { dir, _pad: [0.0; 2] }));
        (b.clone(), device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &blur_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: b.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(src) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&sampler) },
            ],
        }))
    };
    for (idx, step) in [1.2f32, 2.2f32, 3.6f32, 5.4f32].iter().enumerate() {
        let src_v = if idx == 0 { &sharp_v } else { &blur_v };
        let (_bh, bg_bh) = mk_blur([step / 200.0, 0.0], src_v);
        {
            let mut p = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &blur_tmp_v, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store } })],
                depth_stencil_attachment: None, timestamp_writes: None, occlusion_query_set: None, multiview_mask: None,
            });
            p.set_pipeline(&blur_pipe);
            p.set_bind_group(0, &bg_bh, &[]);
            p.draw(0..3, 0..1);
        }
        let (_bv, bg_bv) = mk_blur([0.0, step / 112.0], &blur_tmp_v);
        {
            let mut p = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &blur_v, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store } })],
                depth_stencil_attachment: None, timestamp_writes: None, occlusion_query_set: None, multiview_mask: None,
            });
            p.set_pipeline(&blur_pipe);
            p.set_bind_group(0, &bg_bv, &[]);
            p.draw(0..3, 0..1);
        }
    }
    queue.submit(Some(enc.finish()));

    // Simulate frames (supporting optional simulated click & hover trail)
    let cond_views = [&ca_v, &cb_v];
    let mut ping = 0usize;
    let mut prev = [0.35f32, 0.72f32];
    let mut click_count = 0.0f32;
    let mut click_age = 99.0f32;
    let mut last_c = [0.5f32, 0.5f32];
    for step in 0..sim_frames {
        let t = step as f32 / (sim_frames - 1).max(1) as f32;
        globals.time = step as f32 * sim_dt;
        globals.dt = sim_dt;
        let cur = if step < 4 {
            prev
        } else if wallpaper_id == "glass-rain" || wallpaper_id == "cloud-smoke" {
            let s = (t - 0.12) / 0.88;
            [0.36 + s * 0.28, 0.74 - (s * 2.2).sin() * 0.34]
        } else {
            click_uv.unwrap_or([0.70, 0.58])
        };
        if step >= 4 && wallpaper_id == "cloud-smoke" {
            for ti in 0..5 {
                let f = ti as f32 / 4.0;
                globals.trail[ti] = [
                    prev[0] + (cur[0] - prev[0]) * f,
                    prev[1] + (cur[1] - prev[1]) * f,
                    1.0,
                    0.0,
                ];
            }
            globals.trail_count = 5;
        } else {
            globals.trail_count = 0;
        }
        if let Some(c) = click_uv {
            if step == click_at_frame {
                click_count += 1.0;
                click_age = 0.0;
                last_c = c;
            } else if click_count > 0.0 {
                click_age += sim_dt;
            }
        }
        globals.last_click = [last_c[0], last_c[1], click_age, click_count];
        globals.prev_mouse = [prev[0], prev[1], 1.0, preview_hour.unwrap_or_else(local_time_hours)];
        globals._pad0 = 1;
        globals.mouse = [cur[0], cur[1], 0.0, if step >= 4 { 1.0 } else { 0.0 }];
        prev = cur;
        queue.write_buffer(&ubo, 0, bytemuck::bytes_of(&globals));

        let mut frame_enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        if let Some(ref cpipe) = cond_pipe {
            let dst = 1 - ping;
            let bg = mk_bg(cond_views[ping]);
            {
                let mut p = frame_enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: None,
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: cond_views[dst],
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                    })],
                    depth_stencil_attachment: None, timestamp_writes: None, occlusion_query_set: None, multiview_mask: None,
                });
                p.set_pipeline(cpipe);
                p.set_bind_group(0, &bg, &[]);
                p.draw(0..3, 0..1);
            }
            ping = dst;
        }

        if step == sim_frames - 1 {
            let final_bg = mk_bg(cond_views[ping]);
            let mut p = frame_enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &out_v,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None, timestamp_writes: None, occlusion_query_set: None, multiview_mask: None,
            });
            p.set_pipeline(&main_pipe);
            p.set_bind_group(0, &final_bg, &[]);
            p.draw(0..3, 0..1);
        }
        queue.submit(Some(frame_enc.finish()));
    }

    save_rgba_texture(&device, &queue, &out_tex, width, height, &out_path);
}

fn save_rgba_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    out_tex: &wgpu::Texture,
    width: u32,
    height: u32,
    out_path: &std::path::Path,
) {
    let padded_bpr = ((width * 4 + 255) / 256) * 256;
    let read_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: (padded_bpr * height) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut copy_enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    copy_enc.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: out_tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &read_buf,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded_bpr),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
    );
    queue.submit(Some(copy_enc.finish()));

    let slice = read_buf.slice(..);
    slice.map_async(wgpu::MapMode::Read, |_| {});
    let _ = device.poll(wgpu::PollType::Wait { submission_index: None, timeout: None });

    let data = slice.get_mapped_range().expect("mapped preview range");
    let mut img = image::RgbaImage::new(width, height);
    for y in 0..height {
        let row_start = (y * padded_bpr) as usize;
        let row = &data[row_start..row_start + (width * 4) as usize];
        for x in 0..width {
            let p = &row[(x * 4) as usize..(x * 4 + 4) as usize];
            img.put_pixel(x, y, image::Rgba([p[0], p[1], p[2], 255]));
        }
    }
    drop(data);
    read_buf.unmap();

    image::DynamicImage::ImageRgba8(img)
        .to_rgb8()
        .save_with_format(out_path, image::ImageFormat::Jpeg)
        .expect("save preview image");
    println!("Saved GPU-rendered preview to {}", out_path.display());
}
