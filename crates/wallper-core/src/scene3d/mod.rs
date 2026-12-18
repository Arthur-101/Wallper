pub mod math;
pub mod textures;
pub mod world;

use math::{
    Mat4, hash21, lerp, look_at_rh, mat4_from_trs, mat4_identity, mat4_invert, mat4_mul,
    norm3, ortho_rh_zo, perspective_rh_zo, ray_from_uv, ray_intersects_aabb, smoothstep,
    terrain_height,
};
use std::collections::BTreeMap;
use std::path::Path;
use textures::{TEX_LAYERS, TEX_SIZE, generate_texture_array};
use wallper_shared::manifest::{ControlKind, ParamValue, WallpaperManifest};
use wgpu::util::DeviceExt;
use world::{MeshData, SceneAssets, Vertex3d, build_world_assets};

#[derive(Debug, Clone, Copy)]
pub struct ScenePointer {
    pub mouse_uv: [f32; 2],
    pub prev_mouse_uv: [f32; 2],
    pub hovering_desktop: bool,
    pub last_click_uv: [f32; 2],
    pub click_count: u32,
}

const SHADOW_SIZE: u32 = 1024;
const MAX_PARTICLES: usize = 128;
const MAX_RIPPLES: usize = 12;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct SceneUniform {
    view_proj: Mat4,
    refl_vp: Mat4,
    light_vp: Mat4,
    cam_pos: [f32; 4],
    sun_dir: [f32; 4],
    sun_color: [f32; 4],
    sky_top: [f32; 4],
    sky_horizon: [f32; 4],
    moon_dir: [f32; 4],
    fire_pos: [f32; 4],
    lantern_pos: [f32; 4],
    porch_pos: [f32; 4],
    shore_lantern_pos: [f32; 4],
    sky_extra: [f32; 4],
    ripples: [[f32; 4]; MAX_RIPPLES],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct DrawUniform {
    model: Mat4,
    tint: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct ParticleInstance {
    pos: [f32; 3],
    size: f32,
    color: [f32; 4],
    mode: f32,
    seed: f32,
    _pad: [f32; 2],
}

struct GpuMesh {
    vbo: wgpu::Buffer,
    ibo: wgpu::Buffer,
    index_count: u32,
}

impl GpuMesh {
    fn from_data(device: &wgpu::Device, data: &MeshData, label: &str) -> Self {
        let vbo = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(label),
            contents: bytemuck::cast_slice(&data.vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let ibo = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(label),
            contents: bytemuck::cast_slice(&data.indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        Self {
            vbo,
            ibo,
            index_count: data.indices.len() as u32,
        }
    }
}

#[allow(dead_code)]
pub struct Scene3dRenderer {
    surface_format: wgpu::TextureFormat,
    width: u32,
    height: u32,

    scene_bgl: wgpu::BindGroupLayout,
    draw_bgl: wgpu::BindGroupLayout,
    sampler_tile: wgpu::Sampler,
    sampler_clamp: wgpu::Sampler,
    sampler_shadow: wgpu::Sampler,

    _tex_array: wgpu::Texture,
    tex_array_view: wgpu::TextureView,
    _shadow_tex: wgpu::Texture,
    shadow_view: wgpu::TextureView,
    _dummy_shadow_tex: wgpu::Texture,
    _refl_tex: wgpu::Texture,
    refl_view: wgpu::TextureView,
    _refl_depth: wgpu::Texture,
    refl_depth_view: wgpu::TextureView,
    _main_depth: wgpu::Texture,
    main_depth_view: wgpu::TextureView,
    _dummy_refl_tex: wgpu::Texture,
    dummy_refl_view: wgpu::TextureView,

    scene_ubo: wgpu::Buffer,
    scene_bg_refl: wgpu::BindGroup,
    scene_bg_main: wgpu::BindGroup,

    static_draw_ubo: wgpu::Buffer,
    static_draw_bg: wgpu::BindGroup,
    boat_draw_ubo: wgpu::Buffer,
    boat_draw_bg: wgpu::BindGroup,
    stone_draw_ubo: wgpu::Buffer,
    stone_draw_bg: wgpu::BindGroup,
    sky_main_ubo: wgpu::Buffer,
    sky_main_bg: wgpu::BindGroup,
    sky_refl_ubo: wgpu::Buffer,
    sky_refl_bg: wgpu::BindGroup,

    shadow_pipe: wgpu::RenderPipeline,
    sky_refl_pipe: wgpu::RenderPipeline,
    sky_main_pipe: wgpu::RenderPipeline,
    refl_pipe: wgpu::RenderPipeline,
    main_pipe: wgpu::RenderPipeline,
    water_pipe: wgpu::RenderPipeline,
    particle_pipe: wgpu::RenderPipeline,

    world_mesh: GpuMesh,
    boat_mesh: GpuMesh,
    water_mesh: GpuMesh,
    stone_mesh: GpuMesh,
    particle_vbo: wgpu::Buffer,

    assets: SceneAssets,
    params: [f32; 16],
    global_static_camera: bool,

    time: f32,
    smooth_mouse: [f32; 2],
    last_inv_vp: Mat4,
    prev_click_count: u32,
    click_init: bool,
    trail_cd: f32,

    // Interactive scene toggles / timers
    cabin_flip: f32,
    lantern_flip: f32,
    fire_lit_toggle: bool,
    fire_lit_anim: f32,
    last_fire_click_age: f32,
    fire_stoke_age: f32,
    dog_happy_age: f32,
    boat_rock_age: f32,
    celestial_cycle_step: u32,
    prev_atm_param: f32,
    prev_sky_shape_param: f32,
    shadow_dirty: bool,
    shadow_age: f32,
    shadow_atm: i32,

    // Physical 3D skipping stone state
    stone_active: bool,
    stone_pos: [f32; 3],
    stone_vel: [f32; 3],
    stone_spin: f32,
    stone_bounces: u32,

    // Ring buffer of 3D radial wave emitters: [world_x, age, world_z, amp]
    ripples: [[f32; 4]; MAX_RIPPLES],
    ripple_head: usize,
}

#[allow(dead_code)]
impl Scene3dRenderer {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        width: u32,
        height: u32,
        surface_format: wgpu::TextureFormat,
        wgsl_path: &Path,
        manifest: &WallpaperManifest,
        params: &BTreeMap<String, ParamValue>,
    ) -> Result<Self, String> {
        let assets = build_world_assets();
        let wgsl_src = std::fs::read_to_string(wgsl_path)
            .map_err(|e| format!("Failed reading 3D scene shader {}: {e}", wgsl_path.display()))?;

        let sampler_tile = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("scene3d-tile-samp"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let sampler_clamp = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("scene3d-clamp-samp"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let sampler_shadow = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("scene3d-shadow-samp"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });

        let (tex_array, tex_array_view) = create_and_upload_texture_array(device, queue);
        let (shadow_tex, shadow_view) = create_depth_tex(device, SHADOW_SIZE, SHADOW_SIZE, wgpu::TextureFormat::Depth32Float, "scene3d-shadow");
        let (dummy_shadow_tex, dummy_shadow_view) = create_depth_tex(device, 2, 2, wgpu::TextureFormat::Depth32Float, "scene3d-dummy-shadow");
        let (refl_w, refl_h) = ((width / 3).max(160), (height / 3).max(90));
        let (refl_tex, refl_view) = create_color_tex(device, refl_w, refl_h, surface_format, "scene3d-refl");
        let (refl_depth, refl_depth_view) = create_depth_tex(device, refl_w, refl_h, wgpu::TextureFormat::Depth24Plus, "scene3d-refl-depth");
        let (main_depth, main_depth_view) = create_depth_tex(device, width.max(1), height.max(1), wgpu::TextureFormat::Depth24Plus, "scene3d-main-depth");
        let (dummy_refl_tex, dummy_refl_view) = create_color_tex(device, 2, 2, surface_format, "scene3d-dummy-refl");

        let scene_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("scene3d-bgl"),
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
                        view_dimension: wgpu::TextureViewDimension::D2Array,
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
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let draw_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("scene3d-draw-bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let scene_ubo = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("scene3d-ubo"),
            size: core::mem::size_of::<SceneUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let scene_bg_refl = build_scene_bg(device, &scene_bgl, &scene_ubo, &tex_array_view, &sampler_tile, &dummy_shadow_view, &sampler_shadow, &dummy_refl_view, &sampler_clamp);
        let scene_bg_main = build_scene_bg(device, &scene_bgl, &scene_ubo, &tex_array_view, &sampler_tile, &shadow_view, &sampler_shadow, &refl_view, &sampler_clamp);

        let (static_draw_ubo, static_draw_bg) = make_draw_ubo(device, &draw_bgl, mat4_identity());
        let (boat_draw_ubo, boat_draw_bg) = make_draw_ubo(device, &draw_bgl, mat4_identity());
        let (stone_draw_ubo, stone_draw_bg) = make_draw_ubo(device, &draw_bgl, mat4_identity());
        let (sky_main_ubo, sky_main_bg) = make_draw_ubo(device, &draw_bgl, mat4_identity());
        let (sky_refl_ubo, sky_refl_bg) = make_draw_ubo(device, &draw_bgl, mat4_identity());

        let (shadow_pipe, sky_refl_pipe, sky_main_pipe, refl_pipe, main_pipe, water_pipe, particle_pipe) =
            compile_pipelines(device, &wgsl_src, &scene_bgl, &draw_bgl, surface_format)?;

        let world_mesh = GpuMesh::from_data(device, &assets.static_world, "scene3d-world");
        let boat_mesh = GpuMesh::from_data(device, &assets.boat, "scene3d-boat");
        let water_mesh = GpuMesh::from_data(device, &assets.water, "scene3d-water");
        let stone_mesh = GpuMesh::from_data(device, &assets.skipping_stone, "scene3d-stone");
        let particle_vbo = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("scene3d-particles"),
            size: (MAX_PARTICLES * core::mem::size_of::<ParticleInstance>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let mut s = Self {
            surface_format,
            width: width.max(1),
            height: height.max(1),
            scene_bgl,
            draw_bgl,
            sampler_tile,
            sampler_clamp,
            sampler_shadow,
            _tex_array: tex_array,
            tex_array_view,
            _shadow_tex: shadow_tex,
            shadow_view,
            _dummy_shadow_tex: dummy_shadow_tex,
            _refl_tex: refl_tex,
            refl_view,
            _refl_depth: refl_depth,
            refl_depth_view,
            _main_depth: main_depth,
            main_depth_view,
            _dummy_refl_tex: dummy_refl_tex,
            dummy_refl_view,
            scene_ubo,
            scene_bg_refl,
            scene_bg_main,
            static_draw_ubo,
            static_draw_bg,
            boat_draw_ubo,
            boat_draw_bg,
            stone_draw_ubo,
            stone_draw_bg,
            sky_main_ubo,
            sky_main_bg,
            sky_refl_ubo,
            sky_refl_bg,
            shadow_pipe,
            sky_refl_pipe,
            sky_main_pipe,
            refl_pipe,
            main_pipe,
            water_pipe,
            particle_pipe,
            world_mesh,
            boat_mesh,
            water_mesh,
            stone_mesh,
            particle_vbo,
            assets,
            params: [0.0; 16],
            global_static_camera: false,
            time: 0.0,
            smooth_mouse: [0.5, 0.5],
            last_inv_vp: mat4_identity(),
            prev_click_count: 0,
            click_init: false,
            trail_cd: 1.0,
            cabin_flip: 0.0,
            lantern_flip: 0.0,
            fire_lit_toggle: true,
            fire_lit_anim: 1.0,
            last_fire_click_age: 99.0,
            fire_stoke_age: 99.0,
            dog_happy_age: 99.0,
            boat_rock_age: 99.0,
            celestial_cycle_step: 0,
            prev_atm_param: -1.0,
            prev_sky_shape_param: -1.0,
            shadow_dirty: true,
            shadow_age: 99.0,
            shadow_atm: -1,
            stone_active: false,
            stone_pos: [0.0; 3],
            stone_vel: [0.0; 3],
            stone_spin: 0.0,
            stone_bounces: 0,
            ripples: [[0.0, 99.0, 0.0, 0.0]; MAX_RIPPLES],
            ripple_head: 0,
        };
        s.apply_params(manifest, params);
        // Seed one gentle natural wake near shore on initial boot so water looks alive immediately
        s.spawn_ripple(2.6, 1.4, 0.45);
        Ok(s)
    }

    pub fn reload_shader(&mut self, device: &wgpu::Device, wgsl_path: &Path) -> Result<(), String> {
        let src = std::fs::read_to_string(wgsl_path)
            .map_err(|e| format!("Failed reading 3D scene shader {}: {e}", wgsl_path.display()))?;
        let pipes = compile_pipelines(device, &src, &self.scene_bgl, &self.draw_bgl, self.surface_format)?;
        self.shadow_pipe = pipes.0;
        self.sky_refl_pipe = pipes.1;
        self.sky_main_pipe = pipes.2;
        self.refl_pipe = pipes.3;
        self.main_pipe = pipes.4;
        self.water_pipe = pipes.5;
        self.particle_pipe = pipes.6;
        self.shadow_dirty = true;
        Ok(())
    }

    pub fn resize(&mut self, device: &wgpu::Device, width: u32, height: u32) {
        let w = width.max(1);
        let h = height.max(1);
        if self.width == w && self.height == h {
            return;
        }
        self.width = w;
        self.height = h;
        let (rw, rh) = ((w / 3).max(160), (h / 3).max(90));
        let (rt, rtv) = create_color_tex(device, rw, rh, self.surface_format, "scene3d-refl");
        let (rd, rdv) = create_depth_tex(device, rw, rh, wgpu::TextureFormat::Depth24Plus, "scene3d-refl-depth");
        let (md, mdv) = create_depth_tex(device, w, h, wgpu::TextureFormat::Depth24Plus, "scene3d-main-depth");
        self._refl_tex = rt;
        self.refl_view = rtv;
        self._refl_depth = rd;
        self.refl_depth_view = rdv;
        self._main_depth = md;
        self.main_depth_view = mdv;
        self.scene_bg_main = build_scene_bg(
            device,
            &self.scene_bgl,
            &self.scene_ubo,
            &self.tex_array_view,
            &self.sampler_tile,
            &self.shadow_view,
            &self.sampler_shadow,
            &self.refl_view,
            &self.sampler_clamp,
        );
    }

    pub fn set_static_camera(&mut self, locked: bool) {
        self.global_static_camera = locked;
    }

    pub fn apply_params(&mut self, manifest: &WallpaperManifest, params: &BTreeMap<String, ParamValue>) {
        for (idx, ctrl) in manifest.controls.iter().take(16).enumerate() {
            let val = params.get(&ctrl.id);
            self.params[idx] = match ctrl.kind {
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
                    ctrl.options.iter().position(|o| o.value == chosen).unwrap_or(0) as f32
                }
                ControlKind::Color => 1.0,
            };
        }
        if (self.params[0] - self.prev_atm_param).abs() > 0.25
            || (self.params[12] - self.prev_sky_shape_param).abs() > 0.25
        {
            self.celestial_cycle_step = 0;
            self.prev_atm_param = self.params[0];
            self.prev_sky_shape_param = self.params[12];
        }
    }

    fn spawn_ripple(&mut self, wx: f32, wz: f32, amp: f32) {
        self.ripples[self.ripple_head] = [wx, 0.0, wz, amp];
        self.ripple_head = (self.ripple_head + 1) % MAX_RIPPLES;
    }

    fn handle_interactions(&mut self, dt: f32, pointer: ScenePointer) {
        // Age active timers & wave rings cleanly
        self.last_fire_click_age = (self.last_fire_click_age + dt).min(99.0);
        self.fire_stoke_age = (self.fire_stoke_age + dt).min(99.0);
        self.dog_happy_age = (self.dog_happy_age + dt).min(99.0);
        self.boat_rock_age = (self.boat_rock_age + dt).min(99.0);
        self.trail_cd = (self.trail_cd + dt).min(10.0);
        let fire_goal = if self.fire_lit_toggle { 1.0 } else { 0.0 };
        self.fire_lit_anim = lerp(self.fire_lit_anim, fire_goal, (dt * 6.0).min(1.0));
        for r in &mut self.ripples {
            if r[1] < 20.0 {
                r[1] += dt;
            }
        }

        // Advance flying 3D skipping stone physics (parabolic gravity + water bounces)
        if self.stone_active {
            self.stone_vel[1] -= 6.4 * dt; // Gravity
            self.stone_pos[0] += self.stone_vel[0] * dt;
            self.stone_pos[1] += self.stone_vel[1] * dt;
            self.stone_pos[2] += self.stone_vel[2] * dt;
            self.stone_spin += 14.0 * dt;

            if self.stone_pos[1] <= 0.0 && self.stone_vel[1] < 0.0 {
                let hit_x = self.stone_pos[0];
                let hit_z = self.stone_pos[2];
                if terrain_height(hit_x, hit_z) < -0.04 && self.stone_bounces < 5 {
                    self.stone_bounces += 1;
                    let amp = match self.stone_bounces {
                        1 => 0.95,
                        2 => 0.72,
                        3 => 0.50,
                        _ => 0.34,
                    };
                    self.spawn_ripple(hit_x, hit_z, amp);
                    self.stone_pos[1] = 0.015;
                    self.stone_vel[1] = 1.45 * 0.78f32.powi(self.stone_bounces as i32);
                    self.stone_vel[0] *= 0.84;
                    self.stone_vel[2] *= 0.84;
                } else {
                    self.spawn_ripple(hit_x, hit_z, 0.28);
                    self.stone_active = false;
                }
            }
            if self.stone_bounces >= 5 || self.stone_pos[2] < -26.0 || self.stone_pos[0].abs() > 26.0 {
                self.stone_active = false;
            }
        }

        if !self.click_init {
            self.prev_click_count = pointer.click_count;
            self.click_init = true;
            return;
        }

        if pointer.click_count != self.prev_click_count {
            let click_delta = pointer.click_count.wrapping_sub(self.prev_click_count);
            self.prev_click_count = pointer.click_count;
            let (ro, rd) = ray_from_uv(pointer.last_click_uv, &self.last_inv_vp);

            // Check 3D hotspot AABBs first, nearest hit wins cleanly
            let mut hit_kind: Option<(&str, f32)> = None;
            let targets = [
                ("lantern", self.assets.lantern_aabb),
                ("shore_lantern", self.assets.shore_lantern_aabb),
                ("fire", self.assets.fire_aabb),
                ("dog", self.assets.dog_aabb),
                ("boat", self.assets.boat_aabb),
                ("cabin", self.assets.cabin_aabb),
            ];
            for (name, (bmin, bmax)) in targets {
                if let Some(t) = ray_intersects_aabb(ro, rd, bmin, bmax) {
                    if hit_kind.map(|(_, bt)| t < bt).unwrap_or(true) {
                        hit_kind = Some((name, t));
                    }
                }
            }

            let t_water = if rd[1] < -0.01 {
                let tw = -ro[1] / rd[1];
                if tw > 0.0 { Some(tw) } else { None }
            } else {
                None
            };

            let picked = match (hit_kind, t_water) {
                (Some((name, bt)), Some(tw)) if bt < tw + 0.4 => name,
                (Some((name, _)), None) => name,
                (_, Some(tw)) => {
                    let hx = ro[0] + rd[0] * tw;
                    let hz = ro[2] + rd[2] * tw;
                    if terrain_height(hx, hz) < 0.04 && hx > -2.5 && hx < 26.0 && hz > -34.0 && hz < 9.5 {
                        let skip_enabled = self.params[2] > 0.5;
                        self.spawn_ripple(hx, hz, 1.15);
                        if skip_enabled && terrain_height(hx, hz) < -0.10 {
                            // Launch 3D flat stone gliding away across open bay water
                            let dir_x = if hx > 7.5 { -2.2 } else { 2.8 };
                            let dir_z = -3.4;
                            self.stone_active = true;
                            self.stone_pos = [hx, 0.02, hz];
                            self.stone_vel = [dir_x, 1.55, dir_z];
                            self.stone_bounces = 0;
                        }
                    }
                    "water"
                }
                _ => {
                    let c_dir = norm3([-0.15, 0.155, -0.977]);
                    let dot_c = rd[0] * c_dir[0] + rd[1] * c_dir[1] + rd[2] * c_dir[2];
                    if dot_c > 0.9945 { "sky_body" } else { "none" }
                }
            };

            match picked {
                "lantern" | "shore_lantern" => self.lantern_flip = 1.0 - self.lantern_flip,
                "cabin" => self.cabin_flip = 1.0 - self.cabin_flip,
                "sky_body" => self.celestial_cycle_step = (self.celestial_cycle_step + 1) % 6,
                "fire" => {
                    let double_click_enabled = self.params[11] > 0.5;
                    let is_double = double_click_enabled && (click_delta >= 2 || self.last_fire_click_age <= 0.45);
                    if is_double {
                        self.fire_lit_toggle = !self.fire_lit_toggle;
                        self.last_fire_click_age = 99.0;
                        if self.fire_lit_toggle {
                            self.fire_stoke_age = 0.0;
                        }
                    } else {
                        self.last_fire_click_age = 0.0;
                        if self.fire_lit_toggle {
                            self.fire_stoke_age = 0.0;
                        }
                    }
                }
                "dog" => self.dog_happy_age = 0.0,
                "boat" => {
                    self.boat_rock_age = 0.0;
                    let [bx, _, bz] = self.assets.boat_origin;
                    self.spawn_ripple(bx - 0.55, bz + 0.42, 0.72);
                    self.spawn_ripple(bx + 0.58, bz + 0.35, 0.65);
                }
                _ => {}
            }
        }

        // Cursor hover water wake
        let wake_strength = self.params[8];
        let dx = pointer.mouse_uv[0] - pointer.prev_mouse_uv[0];
        let dy = pointer.mouse_uv[1] - pointer.prev_mouse_uv[1];
        let speed = (dx * dx + dy * dy).sqrt() / dt.max(0.001);
        if wake_strength > 0.02 && pointer.hovering_desktop && speed > 0.08 && self.trail_cd >= 0.14 {
            let (ro, rd) = ray_from_uv(pointer.mouse_uv, &self.last_inv_vp);
            if rd[1] < -0.02 {
                let tw = -ro[1] / rd[1];
                if tw > 0.5 && tw < 26.0 {
                    let hx = ro[0] + rd[0] * tw;
                    let hz = ro[2] + rd[2] * tw;
                    if terrain_height(hx, hz) < -0.05 && hx > -2.0 && hx < 20.0 && hz > -24.0 && hz < 9.0 {
                        self.spawn_ripple(hx, hz, 0.28 * wake_strength);
                        self.trail_cd = 0.0;
                    }
                }
            }
        }
    }

    pub fn render(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target_view: &wgpu::TextureView,
        dt: f32,
        pointer: ScenePointer,
    ) {
        self.time += dt;
        self.handle_interactions(dt, pointer);

        // Smooth mouse parallax camera motion
        let static_cam = self.global_static_camera || self.params[10] > 0.5 || self.params[9] <= 0.01;
        let goal = if static_cam { [0.5, 0.5] } else { pointer.mouse_uv };
        let k = (dt * 4.5).min(1.0);
        self.smooth_mouse[0] = lerp(self.smooth_mouse[0], goal[0], k);
        self.smooth_mouse[1] = lerp(self.smooth_mouse[1], goal[1], k);

        let par_strength = if static_cam { 0.0 } else { self.params[9] };
        let px = (self.smooth_mouse[0] - 0.5) * 1.55 * par_strength;
        let py = (self.smooth_mouse[1] - 0.5) * 0.62 * par_strength;

        let eye = [4.45 + px, 2.38 - py * 0.7, 8.65];
        let target = [-0.85 + px * 0.35, 0.96 - py * 0.28, -3.20];
        let aspect = self.width as f32 / self.height.max(1) as f32;
        let proj = perspective_rh_zo(44.0f32.to_radians(), aspect, 0.15, 180.0);
        let view = look_at_rh(eye, target, [0.0, 1.0, 0.0]);
        let view_proj = mat4_mul(&proj, &view);
        self.last_inv_vp = mat4_invert(&view_proj).unwrap_or_else(mat4_identity);

        // Mirrored reflection camera across water plane `y = 0.0`
        let refl_eye = [eye[0], -eye[1], eye[2]];
        let refl_target = [target[0], -target[1], target[2]];
        let refl_view = look_at_rh(refl_eye, refl_target, [0.0, 1.0, 0.0]);
        let refl_vp = mat4_mul(&proj, &refl_view);
        let inv_refl_vp = mat4_invert(&refl_vp).unwrap_or_else(mat4_identity);

        // Atmosphere lighting presets (0=Sunset Dusk, 1=Midnight Moon, 2=Golden Firelight, 3=Morning Mist)
        let atm = self.params[0].round() as i32;
        let ripple_amt = self.params[1];
        let campfire_param = self.params[3];
        let smoke_param = self.params[4];
        let firefly_param = self.params[5];
        let cabin_lights_on = (self.params[6] - self.cabin_flip).abs();
        let lantern_on = (self.params[7] - self.lantern_flip).abs();

        // Moon / Sun dir sits cleanly in open upper-right bay sky (`u ~ 0.70, v ~ 0.14`, clear above treetops)
        let m_dir = norm3([-0.15, 0.155, -0.977]);
        let (sun_dir, sun_col, fog_dens, sky_top, sky_hor, moon_dir, moon_str) = match atm {
            1 => (
                // Midnight Moon: deeper velvety dark indigo night sky & moody silhouettes
                norm3([0.38, 0.44, -0.81]),
                [0.09, 0.14, 0.30],
                0.012,
                [0.006, 0.012, 0.042],
                [0.022, 0.036, 0.088],
                m_dir,
                1.60,
            ),
            2 => (
                // Golden Firelight: warm apricot low sunset sun
                norm3([0.42, 0.22, -0.88]),
                [1.18, 0.64, 0.32],
                0.013,
                [0.14, 0.12, 0.26],
                [0.88, 0.44, 0.24],
                m_dir,
                0.55,
            ),
            3 => (
                // Morning Mist: pastel sunrise gold & hazy silver-blue lake fog
                norm3([0.48, 0.30, -0.82]),
                [0.98, 0.86, 0.72],
                0.018,
                [0.22, 0.30, 0.48],
                [0.74, 0.68, 0.70],
                m_dir,
                0.35,
            ),
            _ => (
                // Sunset Dusk (default): warm salmon-apricot clouds & cool twilight indigo overhead
                norm3([0.38, 0.24, -0.89]),
                [1.06, 0.66, 0.44],
                0.011,
                [0.14, 0.16, 0.34],
                [0.82, 0.46, 0.36],
                m_dir,
                0.88,
            ),
        };

        let light_pos = [sun_dir[0] * 26.0 - 1.0, sun_dir[1].max(0.28) * 26.0, sun_dir[2] * 26.0 - 4.0];
        let light_view = look_at_rh(light_pos, [-1.0, 0.8, 0.0], [0.0, 1.0, 0.0]);
        let light_proj = ortho_rh_zo(-14.0, 14.0, -11.0, 11.0, 2.0, 62.0);
        let light_vp = mat4_mul(&light_proj, &light_view);

        let stoke_boost = if self.fire_lit_toggle && self.fire_stoke_age < 7.0 {
            (-self.fire_stoke_age * 0.55).exp()
        } else {
            0.0
        };
        let fire_flicker = 0.88 + 0.12 * (self.time * 8.4).sin() + 0.06 * (self.time * 15.1).sin();
        let fire_power = (campfire_param + stoke_boost * 0.65).clamp(0.0, 1.7) * self.fire_lit_anim * fire_flicker;
        let lan_flicker = 0.94 + 0.06 * (self.time * 4.7).sin();

        // Moon / Sun shape selection (`1=Crescent, 2=Half, 3=Gibbous, 4=Full Moon, 5=Golden Sun, 6=Morning Sun`)
        let shape_param = self.params[12].round() as i32;
        let auto_shape = match atm {
            0 => 2, // Sunset Dusk -> Half Moon
            1 => 1, // Midnight Moon -> Crescent Moon
            2 => 5, // Golden Firelight -> Golden Sun
            _ => 6, // Morning Mist -> Morning Sun
        };
        let base_shape = if shape_param <= 0 { auto_shape } else { shape_param.clamp(1, 6) };
        let active_sky_shape = ((base_shape - 1 + self.celestial_cycle_step as i32) % 6) + 1;

        let scene_uniform = SceneUniform {
            view_proj,
            refl_vp,
            light_vp,
            cam_pos: [eye[0], eye[1], eye[2], self.time],
            sun_dir: [sun_dir[0], sun_dir[1], sun_dir[2], 0.0022],
            sun_color: [sun_col[0], sun_col[1], sun_col[2], fog_dens],
            sky_top: [sky_top[0], sky_top[1], sky_top[2], atm as f32],
            sky_horizon: [sky_hor[0], sky_hor[1], sky_hor[2], ripple_amt],
            moon_dir: [moon_dir[0], moon_dir[1], moon_dir[2], moon_str],
            fire_pos: [self.assets.campfire_pos[0], self.assets.campfire_pos[1] + 0.15, self.assets.campfire_pos[2], fire_power],
            lantern_pos: [self.assets.lantern_pos[0], self.assets.lantern_pos[1], self.assets.lantern_pos[2], lantern_on * lan_flicker],
            porch_pos: [-2.4, 2.0, -0.2, cabin_lights_on],
            shore_lantern_pos: [
                self.assets.shore_lantern_pos[0],
                self.assets.shore_lantern_pos[1],
                self.assets.shore_lantern_pos[2],
                lantern_on * lan_flicker,
            ],
            sky_extra: [active_sky_shape as f32, 0.0, 0.0, 0.0],
            ripples: self.ripples,
        };
        queue.write_buffer(&self.scene_ubo, 0, bytemuck::bytes_of(&scene_uniform));

        // Update dynamic rowboat gentle bob & skipping stone transforms
        let boat_boost = if self.boat_rock_age < 6.0 {
            (-self.boat_rock_age * 0.65).exp() * (self.time * 5.8).sin() * 0.09
        } else {
            0.0
        };
        let boat_pitch = (self.time * 1.15).sin() * 0.024 + boat_boost;
        let boat_roll = (self.time * 1.48).cos() * 0.032 + boat_boost * 0.7;
        let boat_y_bob = (self.time * 1.25).sin() * 0.018;
        let boat_model = mat4_from_trs(
            [self.assets.boat_origin[0], self.assets.boat_origin[1] + boat_y_bob, self.assets.boat_origin[2]],
            [boat_roll, -0.32, boat_pitch],
            [1.0, 1.0, 1.0],
        );
        queue.write_buffer(
            &self.boat_draw_ubo,
            0,
            bytemuck::bytes_of(&DrawUniform { model: boat_model, tint: [1.0; 4] }),
        );

        let stone_model = if self.stone_active {
            mat4_from_trs(self.stone_pos, [0.0, self.stone_spin, 0.08], [1.0, 1.0, 1.0])
        } else {
            mat4_from_trs([0.0, -10.0, 0.0], [0.0; 3], [0.01; 3])
        };
        queue.write_buffer(
            &self.stone_draw_ubo,
            0,
            bytemuck::bytes_of(&DrawUniform { model: stone_model, tint: [1.0; 4] }),
        );
        queue.write_buffer(
            &self.sky_main_ubo,
            0,
            bytemuck::bytes_of(&DrawUniform { model: self.last_inv_vp, tint: [1.0; 4] }),
        );
        queue.write_buffer(
            &self.sky_refl_ubo,
            0,
            bytemuck::bytes_of(&DrawUniform { model: inv_refl_vp, tint: [1.0; 4] }),
        );

        // Build instanced CPU particle buffer (flames, sparks, smoke, fireflies, dog swirl, morning mist)
        let particle_count = self.build_particles(
            queue,
            campfire_param * self.fire_lit_anim,
            smoke_param,
            firefly_param,
            stoke_boost * self.fire_lit_anim,
            atm,
        );

        // ── Pass 1: Shadow Depth Pass (1024x1024, throttled when static light/scene) ──
        self.shadow_age = (self.shadow_age + dt).min(99.0);
        let shadow_interval = if self.boat_rock_age < 6.0 { 0.14 } else { 0.45 };
        if self.shadow_dirty || self.shadow_atm != atm || self.shadow_age >= shadow_interval {
            self.shadow_dirty = false;
            self.shadow_atm = atm;
            self.shadow_age = 0.0;
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("scene3d-shadow"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.shadow_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.shadow_pipe);
            pass.set_bind_group(0, &self.scene_bg_refl, &[]);
            self.draw_mesh(&mut pass, &self.world_mesh, &self.static_draw_bg);
            self.draw_mesh(&mut pass, &self.boat_mesh, &self.boat_draw_bg);
        }

        // ── Pass 2: Planar Lake Reflection Pass (1/3-Res Mirrored Camera, World before Sky for Early-Z) ──
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("scene3d-reflection"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.refl_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.refl_depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.refl_pipe);
            pass.set_bind_group(0, &self.scene_bg_refl, &[]);
            self.draw_mesh(&mut pass, &self.world_mesh, &self.static_draw_bg);
            self.draw_mesh(&mut pass, &self.boat_mesh, &self.boat_draw_bg);

            pass.set_pipeline(&self.sky_refl_pipe);
            pass.set_bind_group(0, &self.scene_bg_refl, &[]);
            pass.set_bind_group(1, &self.sky_refl_bg, &[]);
            pass.draw(0..3, 0..1);
        }

        // ── Pass 3, 4, 5: Main Scene (World before Sky for Early-Z) + Planar Water + Particles ──
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("scene3d-main"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.main_depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            // Opaque + alpha-cutout 3D world geometry + rowboat + skipping pebble first so Early-Z culls hidden sky pixels
            pass.set_pipeline(&self.main_pipe);
            pass.set_bind_group(0, &self.scene_bg_main, &[]);
            self.draw_mesh(&mut pass, &self.world_mesh, &self.static_draw_bg);
            self.draw_mesh(&mut pass, &self.boat_mesh, &self.boat_draw_bg);
            if self.stone_active {
                self.draw_mesh(&mut pass, &self.stone_mesh, &self.stone_draw_bg);
            }

            // Sky dome fills only open horizon/sky pixels (`z = 0.9999`)
            pass.set_pipeline(&self.sky_main_pipe);
            pass.set_bind_group(0, &self.scene_bg_main, &[]);
            pass.set_bind_group(1, &self.sky_main_bg, &[]);
            pass.draw(0..3, 0..1);

            // Reflective 3D water surface with live wave ripples
            pass.set_pipeline(&self.water_pipe);
            pass.set_bind_group(0, &self.scene_bg_main, &[]);
            self.draw_mesh(&mut pass, &self.water_mesh, &self.static_draw_bg);

            // Instanced particles (flames, sparks, chimney smoke, fireflies, morning mist)
            if particle_count > 0 {
                pass.set_pipeline(&self.particle_pipe);
                pass.set_bind_group(0, &self.scene_bg_main, &[]);
                pass.set_bind_group(1, &self.static_draw_bg, &[]);
                pass.set_vertex_buffer(0, self.particle_vbo.slice(..));
                pass.draw(0..6, 0..particle_count);
            }
        }
    }

    fn draw_mesh<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'a>,
        mesh: &'a GpuMesh,
        draw_bg: &'a wgpu::BindGroup,
    ) {
        pass.set_bind_group(1, draw_bg, &[]);
        pass.set_vertex_buffer(0, mesh.vbo.slice(..));
        pass.set_index_buffer(mesh.ibo.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..mesh.index_count, 0, 0..1);
    }

    fn build_particles(
        &self,
        queue: &wgpu::Queue,
        campfire_amt: f32,
        smoke_amt: f32,
        firefly_amt: f32,
        stoke_boost: f32,
        atm: i32,
    ) -> u32 {
        let mut list = Vec::with_capacity(MAX_PARTICLES);
        let t = self.time;
        let [fx, fy, fz] = self.assets.campfire_pos;

        // 1. Crackling campfire flames + glowing embers
        let fire_scale = (campfire_amt + stoke_boost * 0.65).clamp(0.0, 1.5);
        if fire_scale > 0.04 {
            for i in 0..8 {
                let fi = i as f32;
                let ang = fi * 0.8 + t * 0.4;
                let rad = 0.08 * (i % 3) as f32;
                let h = 0.28 + 0.14 * fire_scale + 0.05 * (t * 7.0 + fi).sin();
                list.push(ParticleInstance {
                    pos: [fx + ang.cos() * rad, fy + h * 0.38, fz + ang.sin() * rad],
                    size: h * 0.85,
                    color: [3.2 * fire_scale, 1.35 * fire_scale, 0.25 * fire_scale, 0.22],
                    mode: 2.0,
                    seed: fi,
                    _pad: [0.0; 2],
                });
            }
            let spark_n = if stoke_boost > 0.05 { 24 } else { 14 };
            for i in 0..spark_n {
                let fi = i as f32;
                let h = hash21(fi * 3.1, 9.7);
                let life = (t * (0.35 + h * 0.35 + stoke_boost * 0.25) + h).fract();
                let fade = smoothstep(0.0, 0.12, life) * (1.0 - smoothstep(0.65, 1.0, life));
                let drift = 0.32 * (0.2 + life) + stoke_boost * 0.22;
                let sx = fx + (t * 2.2 + fi * 1.9).sin() * drift;
                let sz = fz + (t * 1.9 + fi * 2.7).cos() * drift;
                let sy = fy + life * (1.35 + stoke_boost * 1.2);
                list.push(ParticleInstance {
                    pos: [sx, sy, sz],
                    size: 0.032 + h * 0.020,
                    color: [4.2 * fire_scale * fade, 1.9 * fire_scale * fade, 0.35 * fade, 0.08 * fade],
                    mode: 1.0,
                    seed: fi,
                    _pad: [0.0; 2],
                });
            }
        }

        // 2. Richer rising billowing chimney curl smoke
        if smoke_amt > 0.02 {
            let [cx, cy, cz] = self.assets.chimney_tip;
            let smoke_rgb = if atm == 1 { [0.36, 0.42, 0.56] } else { [0.74, 0.72, 0.78] };
            let puffs = 26usize;
            for i in 0..puffs {
                let fi = i as f32;
                let life = (t * 0.18 + fi / puffs as f32).fract();
                let fade = smoothstep(0.0, 0.08, life) * (1.0 - smoothstep(0.58, 1.0, life));
                let wind_x = life * 1.15 + (t * 1.15 - life * 5.0).sin() * (0.06 + life * 0.28);
                let wind_z = -life * 0.55 + (t * 0.85 - life * 3.8).cos() * (0.05 + life * 0.18);
                list.push(ParticleInstance {
                    pos: [cx + wind_x, cy + life * 3.3, cz + wind_z],
                    size: 0.22 + life * 0.72,
                    color: [smoke_rgb[0], smoke_rgb[1], smoke_rgb[2], (0.50 * fade * smoke_amt).clamp(0.0, 0.72)],
                    mode: 0.0,
                    seed: fi,
                    _pad: [0.0; 2],
                });
            }
        }

        // 3. Evening drifting golden fireflies over cattails, shore, dock & lilies
        if firefly_amt > 0.03 {
            let ff_n = 22usize;
            for i in 0..ff_n {
                let fi = i as f32;
                let r1 = hash21(fi * 2.7, 5.1);
                let r2 = hash21(fi * 6.3, 1.9);
                let (ax, ay, az) = if i < 9 {
                    (lerp(-3.5, 0.4, r1), 0.38 + r2 * 0.9, lerp(2.2, 6.2, hash21(fi, 8.1)))
                } else {
                    (lerp(0.2, 6.5, r1), 0.28 + r2 * 0.85, lerp(-1.5, 5.8, hash21(fi, 4.3)))
                };
                let blink = (t * (1.2 + r1 * 1.4) + fi * 3.7).sin().max(0.0).powi(3);
                let boost = if atm == 1 || atm == 2 { 1.35 } else { 1.0 };
                let glow = blink * firefly_amt * boost;
                if glow > 0.02 {
                    list.push(ParticleInstance {
                        pos: [
                            ax + (t * 0.6 + fi).sin() * 0.42,
                            ay + (t * 0.85 + fi * 1.4).cos() * 0.24,
                            az + (t * 0.55 + fi * 2.1).cos() * 0.38,
                        ],
                        size: 0.042,
                        color: [2.8 * glow, 3.2 * glow, 0.75 * glow, 0.08 * glow],
                        mode: 1.0,
                        seed: fi,
                        _pad: [0.0; 2],
                    });
                }
            }
        }

        // 4. Dog click cozy warm swirl
        if self.dog_happy_age < 5.0 {
            let db = (-self.dog_happy_age * 0.55).exp();
            let [dx, dy, dz] = self.assets.dog_pos;
            for i in 0..6 {
                let fi = i as f32;
                let a = t * 2.2 + fi * 1.047;
                list.push(ParticleInstance {
                    pos: [dx + a.cos() * 0.42, dy + 0.18 + self.dog_happy_age * 0.16, dz + a.sin() * 0.42],
                    size: 0.048,
                    color: [3.4 * db, 2.5 * db, 0.65 * db, 0.08 * db],
                    mode: 1.0,
                    seed: fi,
                    _pad: [0.0; 2],
                });
            }
        }

        // 5. Morning Mist low soft lake fog ribbons across distant bay (Atmosphere 3)
        if atm == 3 {
            for i in 0..10 {
                let fi = i as f32;
                let mx = lerp(-4.0, 14.0, fi / 9.0) + ((t * 0.18 + fi).sin()) * 0.9;
                let mz = -10.0 - hash21(fi, 2.2) * 14.0;
                list.push(ParticleInstance {
                    pos: [mx, 0.55 + hash21(fi, 6.6) * 0.45, mz],
                    size: 3.4,
                    color: [0.80, 0.86, 0.92, 0.18],
                    mode: 0.0,
                    seed: fi,
                    _pad: [0.0; 2],
                });
            }
        }

        let count = list.len().min(MAX_PARTICLES);
        if count > 0 {
            queue.write_buffer(&self.particle_vbo, 0, bytemuck::cast_slice(&list[..count]));
        }
        count as u32
    }
}

fn create_and_upload_texture_array(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
) -> (wgpu::Texture, wgpu::TextureView) {
    let layers = generate_texture_array();
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("scene3d-tex-array"),
        size: wgpu::Extent3d {
            width: TEX_SIZE,
            height: TEX_SIZE,
            depth_or_array_layers: TEX_LAYERS,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        texture_binding_view_dimension: None,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });

    for (layer_idx, data) in layers.iter().enumerate() {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &tex,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: 0,
                    y: 0,
                    z: layer_idx as u32,
                },
                aspect: wgpu::TextureAspect::All,
            },
            data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * TEX_SIZE),
                rows_per_image: Some(TEX_SIZE),
            },
            wgpu::Extent3d {
                width: TEX_SIZE,
                height: TEX_SIZE,
                depth_or_array_layers: 1,
            },
        );
    }

    let view = tex.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    });
    (tex, view)
}

fn create_depth_tex(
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
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    (tex, view)
}

fn create_color_tex(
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
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    (tex, view)
}

#[allow(clippy::too_many_arguments)]
fn build_scene_bg(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    scene_ubo: &wgpu::Buffer,
    tex_arr_view: &wgpu::TextureView,
    samp_tile: &wgpu::Sampler,
    shadow_view: &wgpu::TextureView,
    samp_shadow: &wgpu::Sampler,
    refl_view: &wgpu::TextureView,
    samp_clamp: &wgpu::Sampler,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("scene3d-bg"),
        layout,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: scene_ubo.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(tex_arr_view) },
            wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(samp_tile) },
            wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(shadow_view) },
            wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::Sampler(samp_shadow) },
            wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(refl_view) },
            wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::Sampler(samp_clamp) },
        ],
    })
}

fn make_draw_ubo(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    model: Mat4,
) -> (wgpu::Buffer, wgpu::BindGroup) {
    let data = DrawUniform { model, tint: [1.0; 4] };
    let ubo = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("scene3d-draw-ubo"),
        contents: bytemuck::bytes_of(&data),
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
    });
    let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("scene3d-draw-bg"),
        layout,
        entries: &[wgpu::BindGroupEntry { binding: 0, resource: ubo.as_entire_binding() }],
    });
    (ubo, bg)
}

fn vertex_3d_layout() -> wgpu::VertexBufferLayout<'static> {
    const ATTRS: &[wgpu::VertexAttribute] = &wgpu::vertex_attr_array![
        0 => Float32x3, // pos
        1 => Float32x3, // normal
        2 => Float32x2, // uv
        3 => Float32x3, // color
        4 => Float32,   // tex_idx
        5 => Float32x2, // rough_emissive
        6 => Float32    // mat_kind
    ];
    wgpu::VertexBufferLayout {
        array_stride: core::mem::size_of::<Vertex3d>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: ATTRS,
    }
}

fn particle_instance_layout() -> wgpu::VertexBufferLayout<'static> {
    const ATTRS: &[wgpu::VertexAttribute] = &wgpu::vertex_attr_array![
        0 => Float32x3, // p_pos
        1 => Float32,   // p_size
        2 => Float32x4, // p_color
        3 => Float32,   // p_mode
        4 => Float32    // p_seed
    ];
    wgpu::VertexBufferLayout {
        array_stride: core::mem::size_of::<ParticleInstance>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: ATTRS,
    }
}

fn compile_pipelines(
    device: &wgpu::Device,
    wgsl_src: &str,
    scene_bgl: &wgpu::BindGroupLayout,
    draw_bgl: &wgpu::BindGroupLayout,
    surface_format: wgpu::TextureFormat,
) -> Result<
    (
        wgpu::RenderPipeline,
        wgpu::RenderPipeline,
        wgpu::RenderPipeline,
        wgpu::RenderPipeline,
        wgpu::RenderPipeline,
        wgpu::RenderPipeline,
        wgpu::RenderPipeline,
    ),
    String,
> {
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("scene3d-wgsl"),
        source: wgpu::ShaderSource::Wgsl(wgsl_src.into()),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("scene3d-layout"),
        bind_group_layouts: &[Some(scene_bgl), Some(draw_bgl)],
        immediate_size: 0,
    });

    let shadow_pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("scene3d-shadow-pipe"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs_shadow"),
            buffers: &[Some(vertex_3d_layout())],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs_shadow_alpha"),
            targets: &[],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            cull_mode: None,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: Default::default(),
            bias: wgpu::DepthBiasState {
                constant: 2,
                slope_scale: 2.0,
                clamp: 0.0,
            },
        }),
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    });

    let mk_sky = |format: wgpu::TextureFormat, label: &str| {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_sky"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_sky"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth24Plus,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        })
    };

    let mk_world = |vs: &str, fs: &str, format: wgpu::TextureFormat, label: &str| {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some(vs),
                buffers: &[Some(vertex_3d_layout())],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some(fs),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState {
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth24Plus,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        })
    };

    let sky_refl_pipe = mk_sky(surface_format, "scene3d-sky-refl");
    let sky_main_pipe = mk_sky(surface_format, "scene3d-sky-main");
    let refl_pipe = mk_world("vs_world_refl", "fs_refl", surface_format, "scene3d-refl");
    let main_pipe = mk_world("vs_world", "fs_main", surface_format, "scene3d-main");

    let water_pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("scene3d-water"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs_water"),
            buffers: &[Some(vertex_3d_layout())],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs_water"),
            targets: &[Some(wgpu::ColorTargetState {
                format: surface_format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            cull_mode: None,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth24Plus,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    });

    let particle_pipe = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("scene3d-particle"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs_particle"),
            buffers: &[Some(particle_instance_layout())],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs_particle"),
            targets: &[Some(wgpu::ColorTargetState {
                format: surface_format,
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            cull_mode: None,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth24Plus,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    });

    if let Some(err) = pollster::block_on(scope.pop()) {
        let info = pollster::block_on(module.get_compilation_info());
        let details: Vec<String> = info.messages.into_iter().map(|m| m.message).collect();
        if details.is_empty() {
            return Err(format!("3D scene WGSL error: {err}"));
        }
        return Err(format!("3D scene WGSL error: {}", details.join(" | ")));
    }

    Ok((shadow_pipe, sky_refl_pipe, sky_main_pipe, refl_pipe, main_pipe, water_pipe, particle_pipe))
}
