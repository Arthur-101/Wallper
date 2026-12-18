struct SceneUniform {
    view_proj: mat4x4<f32>,
    refl_vp: mat4x4<f32>,
    light_vp: mat4x4<f32>,
    cam_pos: vec4<f32>,          // xyz = eye, w = time
    sun_dir: vec4<f32>,          // xyz toward key light, w = shadow bias
    sun_color: vec4<f32>,        // rgb intensity, w = fog density
    sky_top: vec4<f32>,          // rgb, w = atmosphere index (0..3)
    sky_horizon: vec4<f32>,      // rgb, w = water ripple strength
    moon_dir: vec4<f32>,         // xyz moon sky direction, w = moon intensity
    fire_pos: vec4<f32>,         // xyz campfire pos, w = campfire light strength
    lantern_pos: vec4<f32>,      // xyz lantern pos, w = lantern intensity
    porch_pos: vec4<f32>,        // xyz porch sconce pos, w = cabin lights on (0..1)
    shore_lantern_pos: vec4<f32>, // xyz far shoreline lamp post pos, w = lantern intensity
    sky_extra: vec4<f32>,         // x = celestial shape (1=Crescent, 2=Half, 3=Gibbous, 4=Full Moon, 5=Golden Sun, 6=Morning Sun)
    ripples: array<vec4<f32>, 12>, // xz = world pos, y = age_secs, w = amplitude
};

struct DrawUniform {
    model: mat4x4<f32>, // Holds model matrix for meshes, or inv_vp for sky pass
    tint: vec4<f32>,
};

@group(0) @binding(0) var<uniform> scene: SceneUniform;
@group(0) @binding(1) var tex_arr: texture_2d_array<f32>;
@group(0) @binding(2) var samp_tile: sampler;
@group(0) @binding(3) var tex_shadow: texture_depth_2d;
@group(0) @binding(4) var samp_shadow: sampler_comparison;
@group(0) @binding(5) var tex_refl: texture_2d<f32>;
@group(0) @binding(6) var samp_clamp: sampler;

@group(1) @binding(0) var<uniform> draw: DrawUniform;

struct VertexIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) color: vec3<f32>,
    @location(4) tex_idx: f32,
    @location(5) rough_emissive: vec2<f32>,
    @location(6) mat_kind: f32,
};

struct WorldVOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) color: vec3<f32>,
    @location(4) tex_idx: f32,
    @location(5) rough_emissive: vec2<f32>,
    @location(6) mat_kind: f32,
};

struct SkyVOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

struct ParticleIn {
    @builtin(vertex_index) vid: u32,
    @location(0) p_pos: vec3<f32>,
    @location(1) p_size: f32,
    @location(2) p_color: vec4<f32>,
    @location(3) p_mode: f32,
    @location(4) p_seed: f32,
};

struct ParticleVOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) mode: f32,
    @location(3) seed: f32,
};

// ── Shared Fast Math & Vertex Animation ──────────────────────────────────────

fn apply_vertex_anim(in: VertexIn) -> vec3<f32> {
    var p = in.pos;
    let t = scene.cam_pos.w;
    if (in.mat_kind > 2.5 && in.mat_kind < 3.5) {
        // Gentle conifer branch sway in breeze
        let sw = sin(t * 1.15 + p.x * 0.7 + p.z * 0.6) * 0.032 * max(p.y - 0.8, 0.0);
        p.x += sw;
        p.z += sw * 0.45;
    } else if (in.mat_kind > 3.5 && in.mat_kind < 4.5) {
        // Reeds & cattail sway weighted near top tip
        let sw = sin(t * 1.85 + p.x * 2.1 + p.z * 1.7) * 0.045 * clamp(p.y - 0.15, 0.0, 1.0);
        p.x += sw;
    } else if (in.mat_kind > 5.5) {
        // Sleeping dog gentle peaceful ribcage breathing
        p.y += sin(t * 1.45) * 0.008;
    }
    return p;
}

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    return pow(max(c, vec3<f32>(0.0)), vec3<f32>(2.2));
}

fn aces_filmic(x: vec3<f32>) -> vec3<f32> {
    let a = 2.51;
    let b = 0.03;
    let c = 2.43;
    let d = 0.59;
    let e = 0.14;
    return clamp((x * (a * x + b)) / (x * (c * x + d) + e), vec3<f32>(0.0), vec3<f32>(1.0));
}

fn finish_tonemap(lin: vec3<f32>) -> vec3<f32> {
    let mapped = aces_filmic(lin);
    return pow(max(mapped, vec3<f32>(0.0)), vec3<f32>(1.0 / 2.2));
}

fn fog_factor(world_pos: vec3<f32>) -> f32 {
    let dist = length(world_pos - scene.cam_pos.xyz);
    let dens = scene.sun_color.w;
    let height_fade = exp(-max(world_pos.y, 0.0) * 0.075);
    return clamp(1.0 - exp(-dist * dens * height_fade), 0.0, 0.88);
}

// ── Pass 1: Shadow Depth Vertex + Alpha Cutout Fragment ──────────────────────

@vertex
fn vs_shadow(in: VertexIn) -> WorldVOut {
    let p_local = apply_vertex_anim(in);
    let w = draw.model * vec4<f32>(p_local, 1.0);
    var out: WorldVOut;
    out.clip_pos = scene.light_vp * w;
    out.world_pos = w.xyz;
    out.normal = in.normal;
    out.uv = in.uv;
    out.color = in.color;
    out.tex_idx = in.tex_idx;
    out.rough_emissive = in.rough_emissive;
    out.mat_kind = in.mat_kind;
    return out;
}

@fragment
fn fs_shadow_alpha(in: WorldVOut) {
    if (in.mat_kind > 2.5 && in.mat_kind < 3.5) {
        let a = textureSample(tex_arr, samp_clamp, clamp(in.uv, vec2<f32>(0.02), vec2<f32>(0.98)), 5).a;
        if (a < 0.34) {
            discard;
        }
    }
}

// ── Pass 2 & 3 Sky: Procedural Sky Dome + Crescent Moon + Stars + Clouds ─────

@vertex
fn vs_sky(@builtin(vertex_index) vid: u32) -> SkyVOut {
    let x = f32(i32(vid & 1u) * 4 - 1);
    let y = f32(i32((vid >> 1u) & 1u) * 4 - 1);
    var out: SkyVOut;
    out.clip_pos = vec4<f32>(x, y, 0.9999, 1.0);
    out.ndc = vec2<f32>(x, y);
    return out;
}

fn hash2(p: vec2<f32>) -> f32 {
    var q = fract(p * vec2<f32>(123.34, 456.21));
    q += dot(q, q + 45.32);
    return fract(q.x * q.y);
}

fn noise2(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let s = f * f * (3.0 - 2.0 * f);
    return mix(
        mix(hash2(i), hash2(i + vec2<f32>(1.0, 0.0)), s.x),
        mix(hash2(i + vec2<f32>(0.0, 1.0)), hash2(i + vec2<f32>(1.0, 1.0)), s.x),
        s.y,
    );
}

@fragment
fn fs_sky(in: SkyVOut) -> @location(0) vec4<f32> {
    let near_p = draw.model * vec4<f32>(in.ndc, 0.0, 1.0);
    let far_p = draw.model * vec4<f32>(in.ndc, 1.0, 1.0);
    let rd = normalize(far_p.xyz / far_p.w - near_p.xyz / near_p.w);

    let elev = clamp(rd.y, -0.1, 1.0);
    let atm = i32(round(scene.sky_top.w));
    let sun_glow = max(dot(rd, normalize(scene.sun_dir.xyz)), 0.0);

    var sky = mix(scene.sky_horizon.rgb, scene.sky_top.rgb, pow(max(elev, 0.0), 0.58));
    // Warm sunlit horizon scattering arc
    sky += scene.sun_color.rgb * pow(sun_glow, 4.0) * 0.24 * smoothstep(0.55, 0.0, elev);

    // Subtle soft atmospheric cloud bands in upper sky dome
    if (rd.y > 0.015) {
        let cu = rd.xz / (rd.y + 0.14) * 1.15 + vec2<f32>(scene.cam_pos.w * 0.008, 0.0);
        let c0 = noise2(cu * 1.2) * 0.65 + noise2(cu * 2.7 + 3.1) * 0.35;
        let cloud_mask = smoothstep(0.50, 0.84, c0) * smoothstep(0.02, 0.16, rd.y);
        let cloud_lit = mix(scene.sky_top.rgb * 1.25, scene.sky_horizon.rgb * 1.35 + scene.sun_color.rgb * 0.15, smoothstep(0.45, 0.08, rd.y));
        sky = mix(sky, cloud_lit, cloud_mask * 0.55);
    }

    // Crisp Cycled Sun & Moon Body in upper sky (`1..4 = Lunar phases, 5..6 = Golden/Morning Sun`)
    let sky_shape = clamp(i32(round(scene.sky_extra.x)), 1, 6);
    let m_dir = normalize(scene.moon_dir.xyz);
    let m_right = normalize(cross(vec3<f32>(0.0, 1.0, 0.0), m_dir));
    let m_up = cross(m_dir, m_right);
    let mx = dot(rd, m_right);
    let my = dot(rd, m_up);
    let md_front = dot(rd, m_dir);
    if (md_front > 0.85) {
        let d_disc = length(vec2<f32>(mx, my));
        let m_col = select(vec3<f32>(1.0, 0.94, 0.82), vec3<f32>(0.88, 0.93, 1.0), atm == 1);
        if (sky_shape == 1) {
            // Crescent Moon
            let d_cut = length(vec2<f32>(mx - 0.0155, my - 0.007));
            let cres = smoothstep(0.0295, 0.0255, d_disc) * (1.0 - smoothstep(0.026, 0.022, d_cut));
            let earthshine = smoothstep(0.028, 0.024, d_disc) * 0.04;
            sky += m_col * (cres * (1.6 + scene.moon_dir.w * 1.1) + earthshine + exp(-d_disc * 42.0) * 0.14 * scene.moon_dir.w);
        } else if (sky_shape <= 4) {
            // Half Moon (2), Waxing Gibbous (3), or Full Moon (4) via illuminated 3D lunar sphere
            let r_m = 0.0295;
            let np = vec2<f32>(mx, my) / r_m;
            let p2 = dot(np, np);
            let mask = smoothstep(1.03, 0.90, sqrt(p2));
            let pz = sqrt(max(1.0 - p2, 0.0));
            let sph_n = normalize(vec3<f32>(np.x, np.y, pz));
            var L_m = vec3<f32>(0.0, 0.0, 1.0);
            if (sky_shape == 2) {
                L_m = normalize(vec3<f32>(-0.94, -0.34, 0.0));
            } else if (sky_shape == 3) {
                L_m = normalize(vec3<f32>(-0.60, -0.22, 0.77));
            }
            let phase = select(smoothstep(-0.02, 0.09, dot(sph_n, L_m)), 1.0, sky_shape == 4);
            let maria = 0.84 + 0.16 * noise2(np * 4.4 + 2.1);
            let halo_w = select(0.16, 0.24, sky_shape == 4);
            sky += m_col * maria * (mask * (0.04 + phase * (1.45 + scene.moon_dir.w * 0.9)) + exp(-d_disc * 34.0) * halo_w * scene.moon_dir.w);
        } else {
            // Golden Sun (5) or Bright Morning Sun (6)
            let is_morning = sky_shape == 6;
            let r_s = select(0.036, 0.032, is_morning);
            let sd = d_disc / r_s;
            let sun_disc = smoothstep(1.05, 0.84, sd);
            let sun_core = smoothstep(0.95, 0.08, sd);
            let corona = exp(-d_disc * select(16.0, 22.0, is_morning)) * 0.48 + exp(-d_disc * 6.0) * 0.16;
            let disc_col = select(vec3<f32>(2.15, 1.12, 0.34), vec3<f32>(2.25, 1.92, 1.38), is_morning);
            let halo_col = select(vec3<f32>(1.15, 0.50, 0.16), vec3<f32>(1.05, 0.88, 0.68), is_morning);
            sky += disc_col * (sun_disc * 1.4 + sun_core * 0.6) + halo_col * corona;
        }
    }

    // Delicate twilight / night stars (stronger in Midnight Moon!)
    let star_vis = select(0.28, 1.35, atm == 1);
    if (rd.y > 0.08 && star_vis > 0.1) {
        let sg = rd.xz / (rd.y + 0.35) * 95.0;
        let sc = floor(sg);
        let sf = fract(sg) - 0.5;
        let sr = hash2(sc);
        if (sr > 0.962) {
            let sd = length(sf);
            let tw = 0.55 + 0.45 * sin(scene.cam_pos.w * (1.5 + sr * 4.0) + sr * 31.0);
            let star = smoothstep(0.18, 0.02, sd) * tw * smoothstep(0.08, 0.25, rd.y) * star_vis;
            sky += vec3<f32>(0.85, 0.90, 1.0) * star * 0.85;
        }
    }

    return vec4<f32>(finish_tonemap(sky), 1.0);
}

// ── World Geometry Vertex + PBR Fragment (Main & Planar Reflection) ──────────

@vertex
fn vs_world(in: VertexIn) -> WorldVOut {
    let p_local = apply_vertex_anim(in);
    let w = draw.model * vec4<f32>(p_local, 1.0);
    let wn = normalize((draw.model * vec4<f32>(in.normal, 0.0)).xyz);
    var out: WorldVOut;
    out.clip_pos = scene.view_proj * w;
    out.world_pos = w.xyz;
    out.normal = wn;
    out.uv = in.uv;
    out.color = in.color * draw.tint.rgb;
    out.tex_idx = in.tex_idx;
    out.rough_emissive = in.rough_emissive;
    out.mat_kind = in.mat_kind;
    return out;
}

@vertex
fn vs_world_refl(in: VertexIn) -> WorldVOut {
    let p_local = apply_vertex_anim(in);
    let w = draw.model * vec4<f32>(p_local, 1.0);
    let wn = normalize((draw.model * vec4<f32>(in.normal, 0.0)).xyz);
    var out: WorldVOut;
    out.clip_pos = scene.refl_vp * w;
    out.world_pos = w.xyz;
    out.normal = wn;
    out.uv = in.uv;
    out.color = in.color * draw.tint.rgb;
    out.tex_idx = in.tex_idx;
    out.rough_emissive = in.rough_emissive;
    out.mat_kind = in.mat_kind;
    return out;
}

fn eval_shadow_pcf(world_pos: vec3<f32>) -> f32 {
    let lclip = scene.light_vp * vec4<f32>(world_pos, 1.0);
    let ndc = lclip.xyz / max(lclip.w, 1e-4);
    let suv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    if (suv.x <= 0.005 || suv.x >= 0.995 || suv.y <= 0.005 || suv.y >= 0.995 || ndc.z >= 1.0) {
        return 1.0;
    }
    let bias = scene.sun_dir.w;
    let d_ref = ndc.z - bias;
    let texel = 1.0 / 1024.0;
    var sum = 0.0;
    sum += textureSampleCompare(tex_shadow, samp_shadow, suv + vec2<f32>(-texel, -texel), d_ref);
    sum += textureSampleCompare(tex_shadow, samp_shadow, suv + vec2<f32>( texel, -texel), d_ref);
    sum += textureSampleCompare(tex_shadow, samp_shadow, suv + vec2<f32>(-texel,  texel), d_ref);
    sum += textureSampleCompare(tex_shadow, samp_shadow, suv + vec2<f32>( texel,  texel), d_ref);
    return sum * 0.25;
}

fn eval_world_pbr(in: WorldVOut, front: bool, use_shadow: bool) -> vec3<f32> {
    let layer = clamp(i32(round(in.tex_idx)), 0, 7);
    let samp_uv = select(in.uv, clamp(in.uv, vec2<f32>(0.02), vec2<f32>(0.98)), layer == 5);
    let tex = textureSample(tex_arr, samp_tile, samp_uv, layer);

    if (in.mat_kind > 2.5 && in.mat_kind < 3.5 && tex.a < 0.34) {
        discard;
    }

    var N = normalize(select(-in.normal, in.normal, front));
    // Screen-space procedural micro-bump from texture grain height (main pass only)
    let h = tex.a;
    if (use_shadow && in.mat_kind < 2.5) {
        let pos_dx = dpdx(in.world_pos);
        let pos_dy = dpdy(in.world_pos);
        let dhdx = dpdx(h);
        let dhdy = dpdy(h);
        let surf_grad = (dhdx * cross(N, pos_dy) + dhdy * cross(pos_dx, N)) * 0.38;
        if (dot(surf_grad, surf_grad) < 0.35) {
            N = normalize(N - surf_grad);
        }
    }

    let albedo = srgb_to_linear(in.color * tex.rgb);
    let V = normalize(scene.cam_pos.xyz - in.world_pos);
    let L_key = normalize(scene.sun_dir.xyz);
    let rough = clamp(in.rough_emissive.x, 0.08, 0.98);

    // Directional Sun/Moon Key Light + Soft Cast Shadow
    let shadow = select(1.0, eval_shadow_pcf(in.world_pos), use_shadow);
    let ndl = max(dot(N, L_key), 0.0);
    let H = normalize(L_key + V);
    let spec_pow = mix(72.0, 6.0, rough);
    let spec = pow(max(dot(N, H), 0.0), spec_pow) * mix(0.28, 0.02, rough);
    var lit = (albedo * ndl * 1.15 + scene.sun_color.rgb * spec * ndl) * scene.sun_color.rgb * shadow;

    // Hemispheric Sky + Ground Bounce Ambient (darker & moodier in Midnight Moon)
    let is_night = i32(round(scene.sky_top.w)) == 1;
    let hemi = N.y * 0.5 + 0.5;
    let ground_bounce = select(vec3<f32>(0.10, 0.11, 0.14), vec3<f32>(0.025, 0.032, 0.055), is_night);
    let amb_scale = select(0.85, 0.44, is_night);
    let amb_col = mix(ground_bounce, scene.sky_horizon.rgb * 0.55 + scene.sky_top.rgb * 0.45, hemi);
    lit += albedo * amb_col * amb_scale;

    // Live Warm Campfire Point Light (flickering natural bounce on rocks, cabin, shoreline)
    if (scene.fire_pos.w > 0.01) {
        let d_v = scene.fire_pos.xyz - in.world_pos;
        let d2 = dot(d_v, d_v);
        if (d2 < 64.0) {
            let d = sqrt(max(d2, 0.04));
            let atten = 1.0 / (1.0 + d2 * 0.38);
            let f_ndl = max(dot(N, d_v / d), 0.18);
            let f_col = vec3<f32>(1.0, 0.44, 0.12) * scene.fire_pos.w;
            lit += albedo * f_col * f_ndl * atten * 2.1;
        }
    }

    // Live Hanging Dock Lantern Point Light
    if (scene.lantern_pos.w > 0.01) {
        let d_v = scene.lantern_pos.xyz - in.world_pos;
        let d2 = dot(d_v, d_v);
        if (d2 < 48.0) {
            let d = sqrt(max(d2, 0.04));
            let atten = 1.0 / (1.0 + d2 * 0.55);
            let l_ndl = max(dot(N, d_v / d), 0.22);
            let l_col = vec3<f32>(1.0, 0.70, 0.26) * scene.lantern_pos.w;
            lit += albedo * l_col * l_ndl * atten * 1.65;
        }
    }

    // Live Cabin Porch Sconce Light
    if (scene.porch_pos.w > 0.01) {
        let d_v = scene.porch_pos.xyz - in.world_pos;
        let d2 = dot(d_v, d_v);
        if (d2 < 36.0) {
            let d = sqrt(max(d2, 0.04));
            let atten = 1.0 / (1.0 + d2 * 0.60);
            let p_ndl = max(dot(N, d_v / d), 0.20);
            lit += albedo * vec3<f32>(1.0, 0.68, 0.30) * scene.porch_pos.w * p_ndl * atten * 1.15;
        }
    }

    // Live Far Shoreline Lamp Post Point Light
    if (scene.shore_lantern_pos.w > 0.01) {
        let d_v = scene.shore_lantern_pos.xyz - in.world_pos;
        let d2 = dot(d_v, d_v);
        if (d2 < 54.0) {
            let d = sqrt(max(d2, 0.04));
            let atten = 1.0 / (1.0 + d2 * 0.32);
            let s_ndl = max(dot(N, d_v / d), 0.20);
            lit += albedo * vec3<f32>(1.0, 0.72, 0.28) * scene.shore_lantern_pos.w * s_ndl * atten * 2.15;
        }
    }

    // Selective Material Emissives + Subsurface Conifer Foliage Backlight
    let em_base = in.rough_emissive.y;
    if (in.mat_kind > 0.5 && in.mat_kind < 1.5) {
        let on_f = scene.porch_pos.w;
        lit = mix(albedo * 0.18 + scene.sky_top.rgb * 0.10, vec3<f32>(1.85, 0.98, 0.34) * em_base, on_f);
    } else if (in.mat_kind > 1.5 && in.mat_kind < 2.5) {
        let on_f = scene.lantern_pos.w;
        lit = mix(albedo * 0.22, vec3<f32>(2.4, 1.35, 0.42) * em_base, on_f);
    } else if (in.mat_kind > 2.5 && in.mat_kind < 3.5) {
        let back_rim = pow(clamp(dot(-V, L_key), 0.0, 1.0), 2.5);
        lit += albedo * (scene.sky_horizon.rgb * 0.28 + scene.sun_color.rgb * back_rim * 0.45);
    } else if (in.mat_kind > 4.5 && in.mat_kind < 5.5) {
        let fire_on = clamp(scene.fire_pos.w, 0.0, 1.4);
        lit += vec3<f32>(1.65, 0.45, 0.08) * em_base * fire_on;
    }

    // Atmospheric Aerial Depth Haze
    let f_amt = fog_factor(in.world_pos);
    let haze_col = mix(scene.sky_horizon.rgb, scene.sky_top.rgb, select(0.25, 0.55, is_night)) * select(0.85, 0.72, is_night);
    return mix(lit, haze_col, f_amt);
}

@fragment
fn fs_main(in: WorldVOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let col = eval_world_pbr(in, front, true);
    return vec4<f32>(finish_tonemap(col), 1.0);
}

@fragment
fn fs_refl(in: WorldVOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    if (in.world_pos.y < -0.025) {
        discard;
    }
    let col = eval_world_pbr(in, front, false);
    return vec4<f32>(finish_tonemap(col), 1.0);
}

// ── Pass 4: Planar-Reflected 3D Lake Water + Skipping Stone Ripples ──────────

struct WaterVOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) refl_clip: vec4<f32>,
};

@vertex
fn vs_water(in: VertexIn) -> WaterVOut {
    let p = vec4<f32>(in.pos, 1.0);
    var out: WaterVOut;
    out.clip_pos = scene.view_proj * p;
    out.world_pos = in.pos;
    out.refl_clip = scene.refl_vp * p;
    return out;
}

@fragment
fn fs_water(in: WaterVOut) -> @location(0) vec4<f32> {
    let wp = in.world_pos.xz;
    let t = scene.cam_pos.w;
    let rip_s = scene.sky_horizon.w;

    // Fast multi-directional capillary wind wavelets
    var grad = vec2<f32>(0.0);
    let w_base = (0.28 + 0.72 * rip_s) * 0.018;
    grad += vec2<f32>(0.8, 0.6) * cos(dot(wp, vec2<f32>(3.2, 4.1)) - t * 1.9) * w_base;
    grad += vec2<f32>(-0.6, 0.9) * cos(dot(wp, vec2<f32>(-4.8, 5.6)) - t * 2.4) * (w_base * 0.78);
    grad += vec2<f32>(0.3, -1.0) * cos(dot(wp, vec2<f32>(2.1, -8.5)) + t * 2.9) * (w_base * 0.55);

    // 12 3D World-Space Active Concentric Skipping-Stone & Wake Ripples
    var ring_crest = 0.0;
    for (var i = 0; i < 12; i++) {
        let r = scene.ripples[i];
        let age = r.y;
        let amp = r.w;
        if (amp <= 0.005 || age > 7.0) {
            continue;
        }
        let dv = wp - r.xz;
        let d2 = dot(dv, dv);
        if (d2 < 0.0001 || d2 > 64.0) {
            continue;
        }
        let dist = sqrt(d2);
        let radius = age * 2.15 + 0.14;
        let dr = dist - radius;
        let band = 0.42 + age * 0.18;
        let env = exp(-(dr * dr) / (band * band)) * exp(-age * 0.68) * exp(-dist * 0.28);
        if (env > 0.004) {
            let phase = dr * 11.5 - age * 2.2;
            let slope = (cos(phase) + 0.30 * cos(phase * 2.0)) * env * amp * (0.45 + 0.75 * rip_s);
            grad += (dv / dist) * slope * 0.14;
            ring_crest += max(sin(phase), 0.0) * env * amp;
        }
    }

    let N = normalize(vec3<f32>(-grad.x, 1.0, -grad.y));
    let V = normalize(scene.cam_pos.xyz - in.world_pos);
    let ndotv = clamp(dot(N, V), 0.0, 1.0);
    let fresnel = 0.05 + 0.95 * pow(1.0 - ndotv, 4.4);

    // Sample live planar reflection texture cleanly projected from refl_vp
    let ndc = in.refl_clip.xy / max(in.refl_clip.w, 1e-4);
    let base_ruv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    let distort = vec2<f32>(grad.x * 0.35, grad.y * 0.62);
    let ruv = clamp(base_ruv + distort, vec2<f32>(0.003), vec2<f32>(0.997));
    let refl_srgb = textureSample(tex_refl, samp_clamp, ruv).rgb;
    var refl_lin = srgb_to_linear(refl_srgb);

    // Specular Sun / Crescent Moon Glints on tilted ripple facets
    let L_key = normalize(scene.sun_dir.xyz);
    let H = normalize(L_key + V);
    let key_spec = pow(max(dot(N, H), 0.0), 160.0) * 1.45;
    refl_lin += scene.sun_color.rgb * key_spec;

    let sky_shape = clamp(i32(round(scene.sky_extra.x)), 1, 6);
    let H_moon = normalize(normalize(scene.moon_dir.xyz) + V);
    let celestial_pow = select(220.0, 110.0, sky_shape >= 5);
    let celestial_gain = select(0.95 + f32(sky_shape) * 0.12 + scene.moon_dir.w * 1.75, 2.65, sky_shape >= 5);
    let celestial_col = select(
        vec3<f32>(0.92, 0.96, 1.0),
        select(vec3<f32>(1.0, 0.72, 0.34), vec3<f32>(1.0, 0.92, 0.74), sky_shape == 6),
        sky_shape >= 5,
    );
    let moon_spec = pow(max(dot(N, H_moon), 0.0), celestial_pow) * celestial_gain;
    refl_lin += celestial_col * moon_spec;

    // Lantern & Campfire warm water glints
    if (scene.lantern_pos.w > 0.01) {
        let dl = scene.lantern_pos.xyz - in.world_pos;
        let d2 = dot(dl, dl);
        if (d2 < 36.0) {
            let H_l = normalize(normalize(dl) + V);
            let l_spec = pow(max(dot(N, H_l), 0.0), 48.0) / (1.0 + d2 * 0.25);
            refl_lin += vec3<f32>(1.0, 0.72, 0.28) * scene.lantern_pos.w * l_spec * 1.8;
        }
    }
    if (scene.shore_lantern_pos.w > 0.01) {
        let ds = scene.shore_lantern_pos.xyz - in.world_pos;
        let d2 = dot(ds, ds);
        if (d2 < 120.0) {
            let H_s = normalize(normalize(ds) + V);
            let s_spec = pow(max(dot(N, H_s), 0.0), 36.0) / (1.0 + d2 * 0.06);
            refl_lin += vec3<f32>(1.0, 0.74, 0.30) * scene.shore_lantern_pos.w * s_spec * 2.2;
        }
    }
    if (scene.fire_pos.w > 0.01) {
        let df = scene.fire_pos.xyz - in.world_pos;
        let d2 = dot(df, df);
        if (d2 < 42.0) {
            let H_f = normalize(normalize(df) + V);
            let f_spec = pow(max(dot(N, H_f), 0.0), 36.0) / (1.0 + d2 * 0.28);
            refl_lin += vec3<f32>(1.0, 0.45, 0.14) * scene.fire_pos.w * f_spec * 1.4;
        }
    }

    // Subtle crest gleam on active stone-skip ripples
    refl_lin += (scene.sky_horizon.rgb + vec3<f32>(0.25)) * ring_crest * 0.16;

    // Deep water tint vs transparent shallow foreground pebble shoreline
    let deep_col = mix(vec3<f32>(0.02, 0.05, 0.08), scene.sky_top.rgb * 0.25, 0.35);
    let water_lin = mix(deep_col, refl_lin, clamp(fresnel * 1.05, 0.20, 0.96));

    // Shoreline transparency: shallow pebbles near bottom-left bank (`x < 0.8`) reveal clearly beneath refracted surface!
    let dist_cam = length(in.world_pos - scene.cam_pos.xyz);
    let shallow_clear = smoothstep(2.6, -1.6, wp.x) * smoothstep(2.2, 6.4, wp.y);
    let base_alpha = mix(0.84, 0.36, shallow_clear);
    let alpha = clamp(mix(base_alpha, 0.96, fresnel * 0.7 + smoothstep(8.0, 26.0, dist_cam) * 0.5), 0.26, 0.98);

    let hazed = mix(water_lin, mix(scene.sky_horizon.rgb, scene.sky_top.rgb, 0.25) * 0.85, fog_factor(in.world_pos));
    return vec4<f32>(finish_tonemap(hazed), alpha);
}

// ── Pass 5: Instanced 3D Flame / Ember / Smoke / Firefly Billboards ──────────

@vertex
fn vs_particle(in: ParticleIn) -> ParticleVOut {
    let corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0,  1.0),
    );
    let uvs = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 0.0),
    );
    let c = corners[in.vid];
    let v_fwd = normalize(scene.cam_pos.xyz - in.p_pos);
    let right = normalize(cross(vec3<f32>(0.0, 1.0, 0.0), v_fwd));
    let up = cross(v_fwd, right);

    let world = in.p_pos + (right * c.x + up * c.y) * in.p_size;
    var out: ParticleVOut;
    out.clip_pos = scene.view_proj * vec4<f32>(world, 1.0);
    out.uv = uvs[in.vid];
    out.color = in.p_color;
    out.mode = in.p_mode;
    out.seed = in.p_seed;
    return out;
}

@fragment
fn fs_particle(in: ParticleVOut) -> @location(0) vec4<f32> {
    let sprite = textureSample(tex_arr, samp_clamp, in.uv, 7);
    var a = sprite.a * in.color.a;
    if (in.mode > 1.5) {
        // Turbulent curling campfire flame wisps (orange outer tongues -> luminous yellow core)
        let dy = 1.0 - in.uv.y; // 0 bottom .. 1 tip
        let flick = noise2(vec2<f32>(in.uv.x * 4.5 + in.seed * 3.1, dy * 5.0 - scene.cam_pos.w * 4.8));
        let sway = sin(scene.cam_pos.w * 7.2 + in.seed * 5.4 + dy * 5.0) * 0.16 * dy;
        let w = mix(0.76, 0.06, dy) * (0.68 + 0.55 * flick);
        let core = smoothstep(w, w * 0.18, abs(in.uv.x - 0.5 - sway) * 2.0)
                 * smoothstep(0.0, 0.16, dy) * smoothstep(1.0, 0.42, dy);
        let flame_rgb = mix(vec3<f32>(1.6, 0.45, 0.08), vec3<f32>(2.6, 1.75, 0.55), smoothstep(0.3, 0.95, core));
        a = core * in.color.a;
        if (a < 0.004) {
            discard;
        }
        return vec4<f32>(flame_rgb * a, a);
    }
    if (a < 0.004) {
        discard;
    }
    return vec4<f32>(in.color.rgb * a, a);
}
