use crate::desktop_input::{DesktopPointerState, MAX_TRAIL_POINTS};
use crate::scene3d::{Scene3dRenderer, ScenePointer};
#[cfg(windows)]
use crate::win32_host::DesktopHostWindow;
#[cfg(target_os = "macos")]
use crate::macos_host::DesktopHostWindow;
use crate::window_tracker::{MAX_TRACKED_WINDOWS, TrackedWindow};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use wallper_shared::manifest::{ControlKind, ParamValue, WallpaperManifest, WallpaperType};

const CONDENSATION_W: u32 = 640;
const CONDENSATION_H: u32 = 360;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct WindowRectUniform {
    pub rect: [f32; 4],
    pub px_rect: [f32; 4],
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
        // SAFETY: `SYSTEMTIME` is plain-old-data populated synchronously by Win32 `GetLocalTime`.
        unsafe {
            windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut st);
        }
        st.wHour as f32 + st.wMinute as f32 / 60.0 + st.wSecond as f32 / 3600.0
    }
    #[cfg(target_os = "macos")]
    {
        crate::macos_objc::local_time_hours()
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        12.0
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct GlobalsUniform {
    pub resolution: [f32; 2],
    pub time: f32,
    pub dt: f32,
    pub mouse: [f32; 4],
    pub prev_mouse: [f32; 4],
    pub last_click: [f32; 4],
    pub params: [[f32; 4]; 4],
    pub window_count: u32,
    pub has_backdrop: u32,
    pub _pad0: u32,
    pub _pad1: u32,
    pub trail: [[f32; 4]; MAX_TRAIL_POINTS],
    pub trail_count: u32,
    pub _pad2: u32,
    pub _pad3: u32,
    pub _pad4: u32,
    pub windows: [WindowRectUniform; MAX_TRACKED_WINDOWS],
}

impl Default for GlobalsUniform {
    fn default() -> Self {
        Self {
            resolution: [1920.0, 1080.0],
            time: 0.0,
            dt: 0.016,
            mouse: [0.5, 0.5, 0.0, 0.0],
            prev_mouse: [0.5, 0.5, 0.0, 0.0],
            last_click: [0.5, 0.5, 999.0, 0.0],
            params: [[0.0; 4]; 4],
            window_count: 0,
            has_backdrop: 0,
            _pad0: 0,
            _pad1: 0,
            trail: [[0.0; 4]; MAX_TRAIL_POINTS],
            trail_count: 0,
            _pad2: 0,
            _pad3: 0,
            _pad4: 0,
            windows: [WindowRectUniform {
                rect: [0.0; 4],
                px_rect: [0.0; 4],
            }; MAX_TRACKED_WINDOWS],
        }
    }
}

const BLUR_WGSL: &str = r#"
struct BlurParams {
    dir: vec2<f32>,
    _pad: vec2<f32>,
};

@group(0) @binding(0) var<uniform> blur: BlurParams;
@group(0) @binding(1) var src_tex: texture_2d<f32>;
@group(0) @binding(2) var src_samp: sampler;

struct VOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_blur(@builtin(vertex_index) vid: u32) -> VOut {
    let x = f32(i32(vid & 1u) * 4 - 1);
    let y = f32(i32((vid >> 1u) & 1u) * 4 - 1);
    var out: VOut;
    out.pos = vec4<f32>(x, y, 0.0, 1.0);
    out.uv = vec2<f32>((x + 1.0) * 0.5, (1.0 - y) * 0.5);
    return out;
}

@fragment
fn fs_blur(in: VOut) -> @location(0) vec4<f32> {
    let weights = array<f32, 5>(0.227027, 0.1945946, 0.1216216, 0.054054, 0.016216);
    var acc = textureSample(src_tex, src_samp, in.uv).rgb * weights[0];
    for (var i = 1; i < 5; i++) {
        let offset = blur.dir * f32(i) * 2.2;
        acc += textureSample(src_tex, src_samp, clamp(in.uv + offset, vec2<f32>(0.002), vec2<f32>(0.998))).rgb * weights[i];
        acc += textureSample(src_tex, src_samp, clamp(in.uv - offset, vec2<f32>(0.002), vec2<f32>(0.998))).rgb * weights[i];
    }
    return vec4<f32>(acc, 1.0);
}
"#;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct BlurUniform {
    dir: [f32; 2],
    _pad: [f32; 2],
}

struct ActiveShaderPipelines {
    main_pipeline: wgpu::RenderPipeline,
    condensation_pipeline: Option<wgpu::RenderPipeline>,
    backdrop_pipeline: Option<wgpu::RenderPipeline>,
}

pub struct NativeRenderer {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,

    bind_group_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    uniform_buffer: wgpu::Buffer,
    globals: GlobalsUniform,

    tex_sharp: wgpu::Texture,
    tex_sharp_view: wgpu::TextureView,
    tex_blur: wgpu::Texture,
    tex_blur_view: wgpu::TextureView,
    tex_blur_tmp: wgpu::Texture,
    tex_blur_tmp_view: wgpu::TextureView,
    _dummy_tex: wgpu::Texture,
    dummy_view: wgpu::TextureView,

    _condensation_textures: [wgpu::Texture; 2],
    condensation_views: [wgpu::TextureView; 2],
    condensation_bind_groups: [wgpu::BindGroup; 2],
    condensation_ping: usize,

    blur_pipeline: wgpu::RenderPipeline,
    blur_bgl: wgpu::BindGroupLayout,

    active_pipelines: Option<ActiveShaderPipelines>,
    scene3d: Option<Scene3dRenderer>,
    static_camera: bool,
    backdrop_path: Option<PathBuf>,
    elapsed_time: f32,
    last_click_count: u32,
}

impl NativeRenderer {
    pub fn new(host: &DesktopHostWindow, prefer_vulkan: bool) -> Result<Self, String> {
        #[cfg(target_os = "macos")]
        let (width, height) = host.drawable_size();
        #[cfg(not(target_os = "macos"))]
        let (width, height) = (host.metrics.bounds.width.max(1), host.metrics.bounds.height.max(1));

        #[cfg(target_os = "macos")]
        let (surface, adapter) = {
            let _ = prefer_vulkan;
            crate::log_diag("renderer: creating wgpu Instance (METAL)");
            Self::create_surface_and_adapter(host, wgpu::Backends::METAL)?
        };
        #[cfg(not(target_os = "macos"))]
        let (surface, adapter) = {
            let (primary, fallback) = if prefer_vulkan {
                (wgpu::Backends::VULKAN, wgpu::Backends::DX12)
            } else {
                (wgpu::Backends::DX12, wgpu::Backends::VULKAN)
            };
            crate::log_diag(&format!("renderer: creating wgpu Instance ({primary:?} preferred)"));
            Self::create_surface_and_adapter(host, primary)
                .or_else(|_| {
                    crate::log_diag(&format!(
                        "renderer: {primary:?} unavailable, falling back to {fallback:?}"
                    ));
                    Self::create_surface_and_adapter(host, fallback)
                })?
        };

        let info = adapter.get_info();
        crate::log_diag(&format!(
            "renderer: got Adapter {:?} ({}, {:?}), requesting Device",
            info.backend, info.name, info.device_type
        ));
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("wallper-device"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            experimental_features: wgpu::ExperimentalFeatures::disabled(),
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            trace: wgpu::Trace::Off,
            default_queue: wgpu::QueueDescriptor::default(),
        }))
        .map_err(|err| format!("Failed opening GPU device: {err}"))?;

        let max_dim = device.limits().max_texture_dimension_2d.max(1);
        let width = width.min(max_dim);
        let height = height.min(max_dim);

        crate::log_diag("renderer: configuring Surface");
        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| matches!(f, wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm))
            .or_else(|| caps.formats.first().copied())
            .unwrap_or(wgpu::TextureFormat::Bgra8Unorm);

        let present_mode = if caps.present_modes.contains(&wgpu::PresentMode::Fifo) {
            wgpu::PresentMode::Fifo
        } else {
            caps.present_modes
                .first()
                .copied()
                .unwrap_or(wgpu::PresentMode::Fifo)
        };

        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            color_space: wgpu::SurfaceColorSpace::Auto,
            width,
            height,
            present_mode,
            alpha_mode: caps
                .alpha_modes
                .first()
                .copied()
                .unwrap_or(wgpu::CompositeAlphaMode::Opaque),
            view_formats: vec![],
            desired_maximum_frame_latency: 1,
        };
        surface.configure(&device, &config);
        crate::log_diag("renderer: surface configured");

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("wallper-linear-sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("wallper-globals-bgl"),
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

        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("wallper-globals-ubo"),
            size: core::mem::size_of::<GlobalsUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let blur_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("wallper-blur-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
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
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let blur_module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("wallper-blur-wgsl"),
            source: wgpu::ShaderSource::Wgsl(BLUR_WGSL.into()),
        });
        let blur_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("wallper-blur-layout"),
            bind_group_layouts: &[Some(&blur_bgl)],
            immediate_size: 0,
        });
        let blur_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("wallper-blur-pipeline"),
            layout: Some(&blur_layout),
            vertex: wgpu::VertexState {
                module: &blur_module,
                entry_point: Some("vs_blur"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &blur_module,
                entry_point: Some("fs_blur"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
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
        });

        let (tex_sharp, tex_sharp_view, tex_blur, tex_blur_view, tex_blur_tmp, tex_blur_tmp_view) =
            create_backdrop_textures(&device, width, height);
        let (dummy_tex, dummy_view) = create_rt_texture(&device, 1, 1, "wallper-dummy");
        let (cond_a, cond_a_view) = create_rt_texture_fmt(
            &device,
            CONDENSATION_W,
            CONDENSATION_H,
            wgpu::TextureFormat::Rgba16Float,
            "cond-a",
        );
        let (cond_b, cond_b_view) = create_rt_texture_fmt(
            &device,
            CONDENSATION_W,
            CONDENSATION_H,
            wgpu::TextureFormat::Rgba16Float,
            "cond-b",
        );

        let mut globals = GlobalsUniform::default();
        globals.resolution = [width as f32, height as f32];

        let cond_bg_0 = build_globals_bind_group(
            &device,
            &bind_group_layout,
            &uniform_buffer,
            &tex_sharp_view,
            &tex_blur_view,
            &cond_a_view,
            &sampler,
        );
        let cond_bg_1 = build_globals_bind_group(
            &device,
            &bind_group_layout,
            &uniform_buffer,
            &tex_sharp_view,
            &tex_blur_view,
            &cond_b_view,
            &sampler,
        );

        Ok(Self {
            surface,
            device,
            queue,
            config,
            bind_group_layout,
            sampler,
            uniform_buffer,
            globals,
            tex_sharp,
            tex_sharp_view,
            tex_blur,
            tex_blur_view,
            tex_blur_tmp,
            tex_blur_tmp_view,
            _dummy_tex: dummy_tex,
            dummy_view,
            _condensation_textures: [cond_a, cond_b],
            condensation_views: [cond_a_view, cond_b_view],
            condensation_bind_groups: [cond_bg_0, cond_bg_1],
            condensation_ping: 0,
            blur_pipeline,
            blur_bgl,
            active_pipelines: None,
            scene3d: None,
            static_camera: false,
            backdrop_path: None,
            elapsed_time: 0.0,
            last_click_count: 0,
        })
    }

    fn create_surface_and_adapter(
        host: &DesktopHostWindow,
        backends: wgpu::Backends,
    ) -> Result<(wgpu::Surface<'static>, wgpu::Adapter), String> {
        let flags = if cfg!(debug_assertions) {
            wgpu::InstanceFlags::debugging()
        } else {
            wgpu::InstanceFlags::empty()
        };
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends,
            flags,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        // SAFETY: DesktopHostWindow outlives NativeRenderer.
        let target = unsafe { wgpu::SurfaceTargetUnsafe::from_display_and_window(host, host) }
            .map_err(|err| format!("Failed creating window handle target: {err}"))?;
        let surface: wgpu::Surface<'static> = unsafe { instance.create_surface_unsafe(target) }
            .map_err(|err| format!("Failed creating wgpu surface: {err}"))?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
            ..Default::default()
        }))
        .map_err(|err| format!("No compatible GPU adapter found: {err}"))?;
        Ok((surface, adapter))
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        let max_dim = self.device.limits().max_texture_dimension_2d.max(1);
        let w = width.clamp(1, max_dim);
        let h = height.clamp(1, max_dim);
        if self.config.width == w && self.config.height == h {
            return;
        }
        self.config.width = w;
        self.config.height = h;
        self.surface.configure(&self.device, &self.config);
        self.globals.resolution = [w as f32, h as f32];

        let (s, sv, b, bv, bt, btv) = create_backdrop_textures(&self.device, w, h);
        self.tex_sharp = s;
        self.tex_sharp_view = sv;
        self.tex_blur = b;
        self.tex_blur_view = bv;
        self.tex_blur_tmp = bt;
        self.tex_blur_tmp_view = btv;
        self.rebuild_condensation_bind_groups();

        if let Some(scene) = self.scene3d.as_mut() {
            scene.resize(&self.device, w, h);
        }

        let backdrop = self.backdrop_path.clone();
        self.bake_backdrop_and_blur(backdrop.as_deref(), None);
    }

    pub fn set_static_camera(&mut self, locked: bool) {
        self.static_camera = locked;
        if let Some(scene) = self.scene3d.as_mut() {
            scene.set_static_camera(locked);
        }
    }

    fn rebuild_condensation_bind_groups(&mut self) {
        let bg0 = build_globals_bind_group(
            &self.device,
            &self.bind_group_layout,
            &self.uniform_buffer,
            &self.tex_sharp_view,
            &self.tex_blur_view,
            &self.condensation_views[0],
            &self.sampler,
        );
        let bg1 = build_globals_bind_group(
            &self.device,
            &self.bind_group_layout,
            &self.uniform_buffer,
            &self.tex_sharp_view,
            &self.tex_blur_view,
            &self.condensation_views[1],
            &self.sampler,
        );
        self.condensation_bind_groups = [bg0, bg1];
    }

    pub fn load_wallpaper(
        &mut self,
        manifest: &WallpaperManifest,
        dir: &Path,
        entry_path: &Path,
        params: &BTreeMap<String, ParamValue>,
    ) -> Result<(), String> {
        if manifest.wallpaper_type == WallpaperType::NativeScene {
            self.active_pipelines = None;
            self.backdrop_path = None;
            let mut scene = Scene3dRenderer::new(
                &self.device,
                &self.queue,
                self.config.width,
                self.config.height,
                self.config.format,
                entry_path,
                manifest,
                params,
            )?;
            scene.set_static_camera(self.static_camera);
            self.scene3d = Some(scene);
            return Ok(());
        }
        self.scene3d = None;

        let wgsl_src = std::fs::read_to_string(entry_path)
            .map_err(|err| format!("Could not read shader {}: {err}", entry_path.display()))?;

        let scope = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let module = self.device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(&manifest.id),
            source: wgpu::ShaderSource::Wgsl(wgsl_src.as_str().into()),
        });

        let pipeline_layout = self.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("wallper-shader-layout"),
            bind_group_layouts: &[Some(&self.bind_group_layout)],
            immediate_size: 0,
        });

        let main_pipeline = self.create_pass_pipeline(
            &module,
            &pipeline_layout,
            "fs_main",
            self.config.format,
            "main",
        );

        let condensation_pipeline = if wgsl_src.contains("fn fs_condensation") {
            Some(self.create_pass_pipeline(
                &module,
                &pipeline_layout,
                "fs_condensation",
                wgpu::TextureFormat::Rgba16Float,
                "condensation",
            ))
        } else {
            None
        };

        let backdrop_pipeline = if wgsl_src.contains("fn fs_backdrop") {
            Some(self.create_pass_pipeline(
                &module,
                &pipeline_layout,
                "fs_backdrop",
                wgpu::TextureFormat::Rgba8Unorm,
                "backdrop",
            ))
        } else {
            None
        };

        if let Some(err) = pollster::block_on(scope.pop()) {
            let info = pollster::block_on(module.get_compilation_info());
            let details: Vec<String> = info
                .messages
                .into_iter()
                .map(|m| m.message)
                .collect();
            if details.is_empty() {
                return Err(format!("WGSL shader validation error: {err}"));
            }
            return Err(format!("WGSL error: {}", details.join(" | ")));
        }

        self.active_pipelines = Some(ActiveShaderPipelines {
            main_pipeline,
            condensation_pipeline,
            backdrop_pipeline,
        });

        self.elapsed_time = 0.0;
        self.last_click_count = 0;
        self.clear_condensation_targets();
        self.apply_params(manifest, params);

        let backdrop_path = manifest
            .backdrop
            .as_ref()
            .map(|rel| dir.join(rel))
            .filter(|p| p.is_file());
        self.backdrop_path = backdrop_path.clone();
        self.bake_backdrop_and_blur(backdrop_path.as_deref(), Some(manifest));
        Ok(())
    }

    pub fn apply_params(
        &mut self,
        manifest: &WallpaperManifest,
        params: &BTreeMap<String, ParamValue>,
    ) {
        if let Some(scene) = self.scene3d.as_mut() {
            scene.apply_params(manifest, params);
            return;
        }
        let mut packed = [0.0f32; 16];
        for (idx, ctrl) in manifest.controls.iter().take(16).enumerate() {
            let val = params.get(&ctrl.id);
            packed[idx] = match ctrl.kind {
                ControlKind::Slider => val.and_then(|v| v.as_f32()).unwrap_or(0.0),
                ControlKind::Toggle => {
                    if val.and_then(|v| v.as_bool()).unwrap_or(false) {
                        1.0
                    } else {
                        0.0
                    }
                }
                ControlKind::Select => {
                    let chosen = val.and_then(|v| v.as_str()).unwrap_or("");
                    ctrl.options
                        .iter()
                        .position(|opt| opt.value == chosen)
                        .unwrap_or(0) as f32
                }
                ControlKind::Color => parse_hex_color_luma(val.and_then(|v| v.as_str()).unwrap_or("#ffffff")),
            };
        }

        for chunk in 0..4 {
            self.globals.params[chunk] = [
                packed[chunk * 4],
                packed[chunk * 4 + 1],
                packed[chunk * 4 + 2],
                packed[chunk * 4 + 3],
            ];
        }
    }

    pub fn render_frame(
        &mut self,
        dt: f32,
        pointer: DesktopPointerState,
        windows: &[TrackedWindow],
    ) -> Result<(), String> {
        let clamped_dt = dt.clamp(0.0001, 0.45);
        if self.scene3d.is_some() {
            let surface_frame = match self.surface.get_current_texture() {
                wgpu::CurrentSurfaceTexture::Success(tex)
                | wgpu::CurrentSurfaceTexture::Suboptimal(tex) => tex,
                wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                    self.surface.configure(&self.device, &self.config);
                    return Ok(());
                }
                wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                    return Ok(());
                }
                wgpu::CurrentSurfaceTexture::Validation => {
                    return Err("Surface validation failure".to_string());
                }
            };
            let frame_view = surface_frame
                .texture
                .create_view(&wgpu::TextureViewDescriptor::default());
            let mut encoder = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("scene3d-encoder"),
                });
            if let Some(scene) = self.scene3d.as_mut() {
                let s_ptr = ScenePointer {
                    mouse_uv: pointer.mouse_uv,
                    prev_mouse_uv: pointer.prev_mouse_uv,
                    hovering_desktop: pointer.hovering_desktop,
                    last_click_uv: pointer.last_click_uv,
                    click_count: pointer.click_count,
                };
                scene.render(&self.queue, &mut encoder, &frame_view, clamped_dt, s_ptr);
            }
            self.queue.submit(Some(encoder.finish()));
            self.queue.present(surface_frame);
            return Ok(());
        }

        let Some(pipelines) = self.active_pipelines.as_ref() else {
            return Ok(());
        };
        self.elapsed_time += clamped_dt;

        let dx = pointer.mouse_uv[0] - pointer.prev_mouse_uv[0];
        let dy = pointer.mouse_uv[1] - pointer.prev_mouse_uv[1];
        let speed = (dx * dx + dy * dy).sqrt() / clamped_dt;

        let effective_click_age = if pointer.click_count != self.last_click_count {
            self.last_click_count = pointer.click_count;
            0.0
        } else {
            pointer.last_click_age_secs
        };

        self.globals.time = self.elapsed_time;
        self.globals.dt = clamped_dt;
        self.globals.mouse = [
            pointer.mouse_uv[0],
            pointer.mouse_uv[1],
            if pointer.left_down { 1.0 } else { 0.0 },
            if pointer.hovering_desktop { 1.0 } else { 0.0 },
        ];
        self.globals.prev_mouse = [
            pointer.prev_mouse_uv[0],
            pointer.prev_mouse_uv[1],
            speed,
            local_time_hours(),
        ];
        self.globals._pad0 = 1;
        self.globals.last_click = [
            pointer.last_click_uv[0],
            pointer.last_click_uv[1],
            effective_click_age,
            pointer.click_count as f32,
        ];
        self.globals.trail = pointer.trail;
        self.globals.trail_count = pointer.trail_count.min(MAX_TRAIL_POINTS as u32);

        let count = windows.len().min(MAX_TRACKED_WINDOWS);
        self.globals.window_count = count as u32;
        for (i, w) in windows.iter().take(count).enumerate() {
            self.globals.windows[i] = WindowRectUniform {
                rect: w.uv_rect,
                px_rect: [
                    w.px_rect[0] as f32,
                    w.px_rect[1] as f32,
                    w.px_rect[2] as f32,
                    w.px_rect[3] as f32,
                ],
            };
        }

        self.queue
            .write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&self.globals));

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("wallper-frame-encoder"),
            });

        // Pass 1: Update persistent condensation map (ping-pong) using cached bind groups
        if let Some(cond_pipe) = &pipelines.condensation_pipeline {
            let src_idx = self.condensation_ping;
            let dst_idx = 1 - src_idx;
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("wallper-condensation-pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &self.condensation_views[dst_idx],
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_pipeline(cond_pipe);
                pass.set_bind_group(0, &self.condensation_bind_groups[src_idx], &[]);
                pass.draw(0..3, 0..1);
            }
            self.condensation_ping = dst_idx;
        }

        let surface_frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(tex)
            | wgpu::CurrentSurfaceTexture::Suboptimal(tex) => tex,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(&self.device, &self.config);
                return Ok(());
            }
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                return Ok(());
            }
            wgpu::CurrentSurfaceTexture::Validation => {
                return Err("Surface validation failure".to_string());
            }
        };

        let frame_view = surface_frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("wallper-main-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &frame_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&pipelines.main_pipeline);
            pass.set_bind_group(0, &self.condensation_bind_groups[self.condensation_ping], &[]);
            pass.draw(0..3, 0..1);
        }

        self.queue.submit(Some(encoder.finish()));
        self.queue.present(surface_frame);
        Ok(())
    }

    fn create_pass_pipeline(
        &self,
        module: &wgpu::ShaderModule,
        layout: &wgpu::PipelineLayout,
        fragment_entry: &str,
        format: wgpu::TextureFormat,
        label: &str,
    ) -> wgpu::RenderPipeline {
        self.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module,
                entry_point: Some(fragment_entry),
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
    }

    fn create_backdrop_bind_group(&self) -> wgpu::BindGroup {
        build_globals_bind_group(
            &self.device,
            &self.bind_group_layout,
            &self.uniform_buffer,
            &self.dummy_view,
            &self.dummy_view,
            &self.dummy_view,
            &self.sampler,
        )
    }

    fn clear_condensation_targets(&mut self) {
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("wallper-clear-condensation"),
            });
        for view in &self.condensation_views {
            let _ = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        }
        self.queue.submit(Some(encoder.finish()));
        self.condensation_ping = 0;
    }

    fn bake_backdrop_and_blur(
        &mut self,
        backdrop_path: Option<&Path>,
        _manifest: Option<&WallpaperManifest>,
    ) {
        let sharp_size = self.tex_sharp.size();
        let mut uploaded = false;
        if let Some(path) = backdrop_path {
            if let Ok(img) = image::open(path) {
                let resized = img.resize_to_fill(
                    sharp_size.width,
                    sharp_size.height,
                    image::imageops::FilterType::Lanczos3,
                );
                let rgba = resized.to_rgba8();
                self.queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &self.tex_sharp,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    &rgba,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(4 * sharp_size.width),
                        rows_per_image: Some(sharp_size.height),
                    },
                    sharp_size,
                );
                uploaded = true;
            }
        }

        self.globals.has_backdrop = if uploaded { 1 } else { 0 };
        self.queue
            .write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&self.globals));

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("wallper-backdrop-blur"),
            });

        if !uploaded {
            if let Some(backdrop_pipe) = self
                .active_pipelines
                .as_ref()
                .and_then(|p| p.backdrop_pipeline.as_ref())
            {
                let bg = self.create_backdrop_bind_group();
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("wallper-bake-backdrop"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &self.tex_sharp_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_pipeline(backdrop_pipe);
                pass.set_bind_group(0, &bg, &[]);
                pass.draw(0..3, 0..1);
            }
        }

        // 3-stage separable Gaussian blur at 1/6 res -> creamy bokeh frosted glass baked once
        let blur_size = self.tex_blur.size();
        let inv_w = 1.0 / blur_size.width.max(1) as f32;
        let inv_h = 1.0 / blur_size.height.max(1) as f32;
        let steps = [1.2f32, 2.2f32, 3.6f32, 5.4f32];
        for (pass_idx, step) in steps.iter().enumerate() {
            let src_view = if pass_idx == 0 {
                &self.tex_sharp_view
            } else {
                &self.tex_blur_view
            };
            let u_h = self.create_blur_ubo([inv_w * step, 0.0]);
            let u_v = self.create_blur_ubo([0.0, inv_h * step]);

            let bg_h = self.create_blur_bg(&u_h, src_view);
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("wallper-blur-h"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &self.tex_blur_tmp_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_pipeline(&self.blur_pipeline);
                pass.set_bind_group(0, &bg_h, &[]);
                pass.draw(0..3, 0..1);
            }

            let bg_v = self.create_blur_bg(&u_v, &self.tex_blur_tmp_view);
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("wallper-blur-v"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &self.tex_blur_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_pipeline(&self.blur_pipeline);
                pass.set_bind_group(0, &bg_v, &[]);
                pass.draw(0..3, 0..1);
            }
        }

        self.queue.submit(Some(encoder.finish()));
    }

    fn create_blur_ubo(&self, dir: [f32; 2]) -> wgpu::Buffer {
        let ubo = BlurUniform { dir, _pad: [0.0; 2] };
        let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: core::mem::size_of::<BlurUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.queue.write_buffer(&buf, 0, bytemuck::bytes_of(&ubo));
        buf
    }

    fn create_blur_bg(&self, ubo: &wgpu::Buffer, src_view: &wgpu::TextureView) -> wgpu::BindGroup {
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.blur_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: ubo.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(src_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        })
    }
}

fn build_globals_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    uniform_buffer: &wgpu::Buffer,
    sharp_view: &wgpu::TextureView,
    blur_view: &wgpu::TextureView,
    cond_view: &wgpu::TextureView,
    sampler: &wgpu::Sampler,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("wallper-globals-bg"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(sharp_view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(blur_view),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(cond_view),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    })
}

fn create_backdrop_textures(
    device: &wgpu::Device,
    width: u32,
    height: u32,
) -> (
    wgpu::Texture,
    wgpu::TextureView,
    wgpu::Texture,
    wgpu::TextureView,
    wgpu::Texture,
    wgpu::TextureView,
) {
    let sharp_w = width.clamp(320, 1920);
    let sharp_h = height.clamp(180, 1080);
    let blur_w = (sharp_w / 5).max(200);
    let blur_h = (sharp_h / 5).max(112);

    let (s, sv) = create_rt_texture(device, sharp_w, sharp_h, "wallper-sharp");
    let (b, bv) = create_rt_texture(device, blur_w, blur_h, "wallper-blur");
    let (bt, btv) = create_rt_texture(device, blur_w, blur_h, "wallper-blur-tmp");
    (s, sv, b, bv, bt, btv)
}

fn create_rt_texture(
    device: &wgpu::Device,
    width: u32,
    height: u32,
    label: &str,
) -> (wgpu::Texture, wgpu::TextureView) {
    create_rt_texture_fmt(device, width, height, wgpu::TextureFormat::Rgba8Unorm, label)
}

fn create_rt_texture_fmt(
    device: &wgpu::Device,
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
    label: &str,
) -> (wgpu::Texture, wgpu::TextureView) {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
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
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    (tex, view)
}

fn parse_hex_color_luma(hex: &str) -> f32 {
    let cleaned = hex.trim_start_matches('#');
    if cleaned.len() >= 6 {
        if let Ok(rgb) = u32::from_str_radix(&cleaned[..6], 16) {
            let r = ((rgb >> 16) & 0xFF) as f32 / 255.0;
            let g = ((rgb >> 8) & 0xFF) as f32 / 255.0;
            let b = (rgb & 0xFF) as f32 / 255.0;
            return 0.2126 * r + 0.7152 * g + 0.0722 * b;
        }
    }
    1.0
}
