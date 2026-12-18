struct WindowRect {
    rect: vec4<f32>,
    px_rect: vec4<f32>,
};

struct Globals {
    resolution: vec2<f32>,
    time: f32,
    dt: f32,

    mouse: vec4<f32>,      // xy normalized [0..1], z = left down, w = desktop hovered
    prev_mouse: vec4<f32>, // xy normalized [0..1], z = cursor speed, w = local hour [0..24)
    last_click: vec4<f32>, // xy normalized [0..1], z = age seconds, w = click count

    // params[0]: x=atmosphere (0=day,1=sunset,2=twilight,3=midnight,4=rose,5=auto), y=cloud_density, z=wind_speed, w=collision_size
    // params[1]: x=split_force, y=merge_cohesion, z=recovery_rate, w=sunbeams
    params: array<vec4<f32>, 4>,

    window_count: u32,
    has_backdrop: u32,
    _pad0: u32,            // 1 = prev_mouse.w carries valid local hour [0..24)
    _pad1: u32,

    trail: array<vec4<f32>, 8>,
    trail_count: u32,
    _pad2: u32,
    _pad3: u32,
    _pad4: u32,

    windows: array<WindowRect, 16>,
};

@group(0) @binding(0) var<uniform> u: Globals;
@group(0) @binding(1) var tex_sharp: texture_2d<f32>;
@group(0) @binding(2) var tex_blur: texture_2d<f32>;
@group(0) @binding(3) var tex_condensation: texture_2d<f32>;
@group(0) @binding(4) var samp_linear: sampler;

struct VertexOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) vid: u32) -> VertexOut {
    let x = f32(i32(vid & 1u) * 4 - 1);
    let y = f32(i32((vid >> 1u) & 1u) * 4 - 1);
    var out: VertexOut;
    out.pos = vec4<f32>(x, y, 0.0, 1.0);
    out.uv = vec2<f32>((x + 1.0) * 0.5, (1.0 - y) * 0.5);
    return out;
}

// ── Bake-Only Seamless Tileable Atlas Helpers (Run ONCE at load time!) ───────

fn hash21(p: vec2<f32>) -> f32 {
    var q = fract(p * vec2<f32>(123.34, 456.21));
    q += dot(q, q + 45.32);
    return fract(q.x * q.y);
}

fn pnoise(p_in: vec2<f32>, period: vec2<f32>) -> f32 {
    let p = p_in + period * 12.0;
    let fi = floor(p);
    let f = fract(p);
    let s = f * f * (3.0 - 2.0 * f);
    let i0 = fi - period * floor(fi / period);
    let i1_raw = i0 + vec2<f32>(1.0, 1.0);
    let i1 = i1_raw - period * floor(i1_raw / period);
    let a = hash21(i0);
    let b = hash21(vec2<f32>(i1.x, i0.y));
    let c = hash21(vec2<f32>(i0.x, i1.y));
    let d = hash21(i1);
    return mix(mix(a, b, s.x), mix(c, d, s.x), s.y);
}

fn pfbm5(uv: vec2<f32>, base_per: vec2<f32>) -> f32 {
    var val = 0.0;
    var amp = 0.50;
    var per = base_per;
    for (var i = 0; i < 5; i++) {
        val += amp * pnoise(uv * per, per);
        per *= 2.0;
        amp *= 0.50;
    }
    return val;
}

fn closest_seg(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> vec3<f32> {
    let ab = b - a;
    let len2 = max(dot(ab, ab), 1e-6);
    let h = clamp(dot(p - a, ab) / len2, 0.0, 1.0);
    let proj = a + ab * h;
    let diff = p - proj;
    return vec3<f32>(diff.x, diff.y, length(diff));
}

fn sample_atlas(uv: vec2<f32>) -> vec4<f32> {
    return textureSample(tex_sharp, samp_linear, clamp(fract(uv), vec2<f32>(0.001), vec2<f32>(0.999)));
}

// ── Static Bake Pass (Run ONCE on load -> ZERO per-frame FBM noise!) ─────────
// Channels:
//   r = broad natural cumulus smoke seed (`0..1`)
//   g = fine wispy smoke detail (`0..1`)
//   b = curl flow field X perturbation (`0..1`)
//   a = curl flow field Y perturbation (`0..1`)
@fragment
fn fs_backdrop(in: VertexOut) -> @location(0) vec4<f32> {
    let uv = in.uv;
    let w1 = pfbm5(uv + vec2<f32>(0.13, 0.29), vec2<f32>(3.0, 2.0)) - 0.5;
    let w2 = pfbm5(uv + vec2<f32>(0.57, 0.11), vec2<f32>(3.0, 2.0)) - 0.5;
    let q = fract(uv + vec2<f32>(w1, w2) * 0.18);

    let macro_c = pfbm5(q, vec2<f32>(4.0, 3.0));
    let puffs = 1.0 - abs(pfbm5(fract(q + vec2<f32>(0.21, 0.37)), vec2<f32>(8.0, 5.0)) * 2.0 - 1.0);
    let fine = pfbm5(fract(q * 2.0 + vec2<f32>(0.08, 0.43)), vec2<f32>(16.0, 9.0));
    let seed = clamp(macro_c * 0.66 + puffs * 0.18 + fine * 0.16, 0.0, 1.0);

    // Pre-computed divergence-free curl of multi-octave potential psi
    let eps = 0.008;
    let p0 = pfbm5(fract(uv + vec2<f32>(0.41, 0.19)), vec2<f32>(6.0, 4.0));
    let px = pfbm5(fract(uv + vec2<f32>(0.41 + eps, 0.19)), vec2<f32>(6.0, 4.0));
    let py = pfbm5(fract(uv + vec2<f32>(0.41, 0.19 + eps)), vec2<f32>(6.0, 4.0));
    let curl_x = clamp(((py - p0) / eps) * 0.18 + 0.5, 0.0, 1.0);
    let curl_y = clamp((-(px - p0) / eps) * 0.18 + 0.5, 0.0, 1.0);

    return vec4<f32>(seed, fine, curl_x, curl_y);
}

// ── Pass 1: Real Navier-Stokes Smoke Advection + Potential Flow Collision ────
// Zero UV warping, zero -grad_rho waves, zero void cutouts!
// Channels:
//   r = vx (divergence-free air/smoke velocity X)
//   g = vy (divergence-free air/smoke velocity Y)
//   b = rho (real advected cloud smoke density [0.0 .. 1.4])
//   a = 1.0 + smoke_age_wisp (freshly swirled vapor trail energy [0.0 .. 1.0])
@fragment
fn fs_condensation(in: VertexOut) -> @location(0) vec4<f32> {
    let aspect = u.resolution.x / max(u.resolution.y, 1.0);
    let uv = in.uv;
    let asp_uv = vec2<f32>(uv.x * aspect, uv.y);

    let coverage_p = u.params[0].y;
    let wind_p = u.params[0].z;
    let col_size = clamp(u.params[0].w, 0.15, 1.0);
    let split_p = u.params[1].x;
    let merge_p = u.params[1].y;
    let recovery_p = u.params[1].z;

    let prev = textureSample(tex_condensation, samp_linear, uv);

    // Cold-start initialization (`a < 0.5` means freshly cleared buffer)
    if (prev.a < 0.5) {
        let atl = sample_atlas(uv);
        let thresh = mix(0.68, 0.30, clamp(coverage_p, 0.0, 1.0));
        let rho0 = smoothstep(thresh - 0.16, thresh + 0.24, atl.r) * 1.15;
        let c0 = (vec2<f32>(atl.b, atl.a) - 0.5) * 0.04;
        return vec4<f32>(c0.x, c0.y, rho0, 1.0);
    }

    let dt = clamp(u.dt, 0.004, 0.08);
    let texel = vec2<f32>(1.0 / 640.0, 1.0 / 360.0);

    // 1. Measure local velocity vorticity (curl) for billowing smoke swirls
    let vL = textureSample(tex_condensation, samp_linear, clamp(uv - vec2<f32>(texel.x * 1.5, 0.0), vec2<f32>(0.001), vec2<f32>(0.999)));
    let vR = textureSample(tex_condensation, samp_linear, clamp(uv + vec2<f32>(texel.x * 1.5, 0.0), vec2<f32>(0.001), vec2<f32>(0.999)));
    let vD = textureSample(tex_condensation, samp_linear, clamp(uv - vec2<f32>(0.0, texel.y * 1.5), vec2<f32>(0.001), vec2<f32>(0.999)));
    let vU = textureSample(tex_condensation, samp_linear, clamp(uv + vec2<f32>(0.0, texel.y * 1.5), vec2<f32>(0.001), vec2<f32>(0.999)));

    let avg_vel = (vL.rg + vR.rg + vD.rg + vU.rg) * 0.25;
    let curl = (vR.g - vL.g) - (vU.r - vD.r);
    let c_grad = normalize(vec2<f32>(abs(vU.g - vD.g) + 1e-4, -(abs(vR.r - vL.r) + 1e-4)));

    // Smooth organic curls (`eddy1` primary scale avoids sub-texel Nyquist folding!)
    let wind_base = vec2<f32>(0.026, -0.008) * (0.08 + wind_p * 1.15);
    let eddy_atl1 = sample_atlas(uv + vec2<f32>(u.time * 0.008, -u.time * 0.004));
    let eddy_atl2 = sample_atlas(uv * 1.8 + vec2<f32>(-u.time * 0.012, u.time * 0.007));
    let eddy1 = vec2<f32>(eddy_atl1.b, eddy_atl1.a) - 0.5;
    let eddy2 = vec2<f32>(eddy_atl2.b, eddy_atl2.a) - 0.5;
    let eddy = eddy1 * (0.045 + 0.11 * merge_p) + eddy2 * (0.02 + 0.04 * merge_p);

    // Self-advect velocity smoothly + balanced vorticity confinement
    var vel = mix(prev.rg, avg_vel, clamp(dt * (3.0 + merge_p * 2.2), 0.0, 0.48));
    vel += c_grad * curl * (0.28 * (0.35 + merge_p) * dt);

    // 2. Smooth 2nd-Order RK2 Midpoint Semi-Lagrangian Advection (silky smoke swirls, zero MacCormack grain!)
    let total_v = vel + wind_base + eddy;
    let half_step = vec2<f32>(total_v.x / aspect, total_v.y) * dt * 0.42;
    let mid_uv = clamp(uv - half_step, vec2<f32>(0.002), vec2<f32>(0.998));
    let mid_v = textureSample(tex_condensation, samp_linear, mid_uv).rg + wind_base + eddy;
    let full_step = vec2<f32>(mid_v.x / aspect, mid_v.y) * dt * 0.85;
    let src_uv = clamp(uv - full_step, vec2<f32>(0.002), vec2<f32>(0.998));

    let adv = textureSample(tex_condensation, samp_linear, src_uv);
    let dL = textureSample(tex_condensation, samp_linear, clamp(src_uv - vec2<f32>(texel.x, 0.0), vec2<f32>(0.001), vec2<f32>(0.999))).b;
    let dR = textureSample(tex_condensation, samp_linear, clamp(src_uv + vec2<f32>(texel.x, 0.0), vec2<f32>(0.001), vec2<f32>(0.999))).b;
    let dD = textureSample(tex_condensation, samp_linear, clamp(src_uv - vec2<f32>(0.0, texel.y), vec2<f32>(0.001), vec2<f32>(0.999))).b;
    let dU = textureSample(tex_condensation, samp_linear, clamp(src_uv + vec2<f32>(0.0, texel.y), vec2<f32>(0.001), vec2<f32>(0.999))).b;
    let d_avg = (dL + dR + dD + dU) * 0.25;

    var rho = mix(adv.b, d_avg, clamp((0.02 + 0.08 * merge_p) * dt * 2.5, 0.0, 0.08));
    var wisp_energy = clamp(adv.a - 1.0, 0.0, 1.0) * exp(-dt * 0.35);

    // Mild velocity viscous decay
    vel = vel * exp(-dt * mix(0.95, 0.38, merge_p));

    // 3. True Aerodynamic Smoke Collision, Splitting & Drag-Merging
    let r_col = mix(0.042, 0.125, col_size);
    let r_wake = r_col * 2.15;
    let mouse_asp = vec2<f32>(u.mouse.x * aspect, u.mouse.y);
    let prev_asp = vec2<f32>(u.prev_mouse.x * aspect, u.prev_mouse.y);
    let mouse_vel = clamp((mouse_asp - prev_asp) / dt, vec2<f32>(-2.4), vec2<f32>(2.4));
    let mouse_speed = length(mouse_vel);
    let is_dragging = u.mouse.z > 0.5;

    // Smooth macro curl breaks collider cleanly without sub-texel folding speckles
    let p_col = asp_uv + eddy1 * (r_col * 0.95);

    if (u.mouse.w > 0.5) {
        var best = closest_seg(p_col, prev_asp, mouse_asp);
        if (u.trail_count >= 2u) {
            let n_seg = min(u.trail_count, 8u) - 1u;
            best = vec3<f32>(0.0, 0.0, 99.0);
            for (var i = 0u; i < n_seg; i++) {
                let p0 = vec2<f32>(u.trail[i].x * aspect, u.trail[i].y);
                let p1 = vec2<f32>(u.trail[i + 1u].x * aspect, u.trail[i + 1u].y);
                let cand = closest_seg(p_col, p0, p1);
                if (cand.z < best.z) {
                    best = cand;
                }
            }
        }

        let dist_seg = best.z;
        let away_seg = select(vec2<f32>(1.0, 0.0), best.xy / dist_seg, dist_seg > 1e-4);
        let d_cur = p_col - mouse_asp;
        let dist_cur = length(d_cur);
        let away_cur = select(away_seg, d_cur / dist_cur, dist_cur > 1e-4);

        if (is_dragging) {
            // Hold Left-Click + Drag: Gather & pull surrounding clouds smoothly together so they merge
            if (dist_seg < r_wake * 1.40) {
                let fall = 1.0 - smoothstep(0.0, r_wake * 1.40, dist_seg);
                let m_dir = mouse_vel / max(mouse_speed, 1e-4);
                let tang = vec2<f32>(-away_seg.y, away_seg.x);
                let swirl_pull = (-away_seg * 0.58 + tang * 0.45 + eddy2 * 0.4) * (0.45 + 0.80 * merge_p) + m_dir * min(mouse_speed, 1.5) * 0.75;
                vel += swirl_pull * fall * dt * 5.2;
                rho = min(rho + max(d_avg - rho * 0.4, 0.0) * fall * dt * 1.25, 1.35);
                wisp_energy = min(wisp_energy + fall * 0.50, 1.0);
            }
        } else {
            // (a) Potential Flow Cylinder Deflection around stationary/slow cursor with turbulent vortex shedding
            if (dist_cur < r_col * 1.55) {
                let fall_c = 1.0 - smoothstep(r_col * 0.15, r_col * 1.55, dist_cur);
                let rel_w = wind_base + vel - mouse_vel;
                let w_dot_r = dot(rel_w, away_cur);
                let dipole = (2.0 * w_dot_r * away_cur - rel_w) * (-0.80) + away_cur * (0.30 + 0.80 * split_p);
                let asym_curl = vec2<f32>(-away_cur.y, away_cur.x) * (sign(dot(away_cur, vec2<f32>(-rel_w.y, rel_w.x)) + 1e-4) * 0.55);
                vel += (dipole + asym_curl + eddy1 * 0.85) * fall_c * dt * 6.8;
                wisp_energy = min(wisp_energy + fall_c * 0.42, 1.0);
            }

            // (b) Moving Cursor Smoke Wake: smooth coherent eddies peel smoke off both sides cleanly
            if (dist_seg < r_wake && mouse_speed > 0.03) {
                let fall_w = 1.0 - smoothstep(0.0, r_wake, dist_seg);
                let sp = min(mouse_speed, 2.2);
                let m_dir = mouse_vel / max(mouse_speed, 1e-4);
                let tang_w = vec2<f32>(-m_dir.y, m_dir.x);
                let side_w = sign(dot(away_seg, tang_w) + 1e-4);

                let side_split = tang_w * (side_w * (0.85 + 1.25 * split_p) * sp * 0.55);
                let wake_drag = m_dir * (sp * 0.42) * (1.0 - smoothstep(0.0, r_col * 0.95, dist_seg));
                let curl_shed = eddy1 * (1.15 * sp) + eddy2 * (0.45 * sp);
                vel += (side_split + wake_drag + curl_shed) * fall_w * dt * 6.0;
                wisp_energy = min(wisp_energy + fall_w * min(sp * 0.60, 0.95), 1.0);
            }
        }
    }

    // Gentle click eddy splits a puff cleanly overhead
    if (u.last_click.z < 0.22 && u.last_click.w > 0.5) {
        let clk_asp = vec2<f32>(u.last_click.x * aspect, u.last_click.y);
        let dc = length(p_col - clk_asp);
        if (dc < r_wake * 1.45) {
            let away_k = select(vec2<f32>(1.0, 0.0), (p_col - clk_asp) / dc, dc > 1e-4);
            let tang_k = vec2<f32>(-away_k.y, away_k.x);
            let f_k = smoothstep(0.0, r_col * 0.3, dc) * (1.0 - smoothstep(r_col * 0.3, r_wake * 1.45, dc));
            vel += (away_k * (0.80 + split_p * 1.1) + tang_k * 0.55 + eddy1 * 0.9) * f_k * dt * 6.2;
            wisp_energy = min(wisp_energy + f_k * 0.55, 1.0);
        }
    }

    // 4. Slow Natural Sky Boundary Wind Inflow & Gentle Moisture Recovery
    let atl_seed = sample_atlas(uv - vec2<f32>(u.time * (0.012 + wind_p * 0.025), -u.time * 0.004));
    let thresh_tgt = mix(0.68, 0.30, clamp(coverage_p, 0.0, 1.0));
    let target_rho = smoothstep(thresh_tgt - 0.16, thresh_tgt + 0.24, atl_seed.r) * 1.15;

    let edge_in = (1.0 - smoothstep(0.0, 0.045, uv.x)) + (1.0 - smoothstep(0.955, 1.0, uv.y));
    let inflow = clamp(edge_in * (0.20 + wind_p * 0.50) * dt * 3.0, 0.0, 0.48);
    let rec = clamp(recovery_p * recovery_p * 0.09 * dt, 0.0, 0.05);
    rho = mix(rho, target_rho, max(inflow, rec));

    vel = clamp(vel, vec2<f32>(-2.0), vec2<f32>(2.0));
    rho = clamp(rho, 0.0, 1.40);
    return vec4<f32>(vel.x, vel.y, rho, 1.0 + clamp(wisp_energy, 0.0, 1.0));
}

// ── Pass 2: Volumetric Overhead Sky Smoke Shading (Zero Texture Warping!) ────

struct SkyPalette {
    sky_zenith: vec3<f32>,
    sky_outer: vec3<f32>,
    sun_col: vec3<f32>,
    cloud_bright: vec3<f32>,
    cloud_shadow: vec3<f32>,
    star_vis: f32,
};

fn palette_by_id(id: i32) -> SkyPalette {
    if (id == 1) {
        // Golden Hour Sky
        return SkyPalette(
            vec3<f32>(0.20, 0.36, 0.72),
            vec3<f32>(0.54, 0.32, 0.44),
            vec3<f32>(1.00, 0.84, 0.52),
            vec3<f32>(1.00, 0.96, 0.88),
            vec3<f32>(0.48, 0.46, 0.64),
            0.0,
        );
    }
    if (id == 2) {
        // Twilight & Stars
        return SkyPalette(
            vec3<f32>(0.08, 0.09, 0.25),
            vec3<f32>(0.025, 0.032, 0.11),
            vec3<f32>(0.72, 0.54, 0.88),
            vec3<f32>(0.42, 0.35, 0.54),
            vec3<f32>(0.09, 0.08, 0.16),
            1.15,
        );
    }
    if (id == 3) {
        // Midnight Smoke
        return SkyPalette(
            vec3<f32>(0.035, 0.062, 0.14),
            vec3<f32>(0.012, 0.020, 0.055),
            vec3<f32>(0.62, 0.74, 0.92),
            vec3<f32>(0.30, 0.36, 0.48),
            vec3<f32>(0.045, 0.060, 0.115),
            1.25,
        );
    }
    if (id == 4) {
        // Rose & Lavender Sky (soft pastel lavender zenith + dusty rose edges)
        return SkyPalette(
            vec3<f32>(0.45, 0.42, 0.75),
            vec3<f32>(0.76, 0.46, 0.62),
            vec3<f32>(1.00, 0.80, 0.87),
            vec3<f32>(1.00, 0.84, 0.90),
            vec3<f32>(0.56, 0.46, 0.68),
            0.0,
        );
    }
    // Sapphire Day Sky (id == 0 or fallback)
    return SkyPalette(
        vec3<f32>(0.20, 0.50, 0.90),
        vec3<f32>(0.08, 0.25, 0.62),
        vec3<f32>(1.00, 0.96, 0.88),
        vec3<f32>(1.00, 1.00, 1.00),
        vec3<f32>(0.56, 0.66, 0.82),
        0.0,
    );
}

fn mix_palette(a: SkyPalette, b: SkyPalette, t: f32) -> SkyPalette {
    let k = clamp(t, 0.0, 1.0);
    return SkyPalette(
        mix(a.sky_zenith, b.sky_zenith, k),
        mix(a.sky_outer, b.sky_outer, k),
        mix(a.sun_col, b.sun_col, k),
        mix(a.cloud_bright, b.cloud_bright, k),
        mix(a.cloud_shadow, b.cloud_shadow, k),
        mix(a.star_vis, b.star_vis, k),
    );
}

fn resolve_auto_palette(hour: f32) -> SkyPalette {
    let day = palette_by_id(0);
    let golden = palette_by_id(1);
    let twilight = palette_by_id(2);
    let midnight = palette_by_id(3);

    if (hour < 5.0) {
        return midnight;
    }
    if (hour < 6.0) {
        return mix_palette(midnight, twilight, smoothstep(5.0, 6.0, hour));
    }
    if (hour < 7.0) {
        return mix_palette(twilight, golden, smoothstep(6.0, 7.0, hour));
    }
    if (hour < 8.0) {
        return mix_palette(golden, day, smoothstep(7.0, 8.0, hour));
    }
    if (hour < 16.5) {
        return day;
    }
    if (hour < 18.0) {
        return mix_palette(day, golden, smoothstep(16.5, 18.0, hour));
    }
    if (hour < 19.5) {
        return mix_palette(golden, twilight, smoothstep(18.0, 19.5, hour));
    }
    if (hour < 21.0) {
        return mix_palette(twilight, midnight, smoothstep(19.5, 21.0, hour));
    }
    return midnight;
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let aspect = u.resolution.x / max(u.resolution.y, 1.0);
    let uv = in.uv;
    let asp_uv = vec2<f32>(uv.x * aspect, uv.y);

    let atm = i32(round(u.params[0].x));
    let wind_p = u.params[0].z;
    let beam_p = u.params[1].w;

    let zenith_pos = vec2<f32>(0.53 * aspect, 0.42);
    let dz = asp_uv - zenith_pos;
    let dist_z = length(dz);

    // 1. Overhead Zenith Sky Palettes (Auto smoothly blends Midnight -> Dawn -> Day -> Sunset -> Twilight -> Night)
    let local_hour = select(13.0, clamp(u.prev_mouse.w, 0.0, 23.9999), u._pad0 != 0u);
    var pal = palette_by_id(atm);
    if (atm == 5) {
        pal = resolve_auto_palette(local_hour);
    }
    let sky_zenith = pal.sky_zenith;
    let sky_outer = pal.sky_outer;
    let sun_col = pal.sun_col;
    let cloud_bright = pal.cloud_bright;
    let cloud_shadow = pal.cloud_shadow;
    let star_vis = pal.star_vis;

    let night_fade = smoothstep(0.0, 1.0, star_vis);
    let night_dim = mix(1.0, 0.42, night_fade);
    var sky = mix(sky_zenith, sky_outer, smoothstep(0.05, 0.98, dist_z));
    let sun_glow = exp(-dist_z * 2.1) * 0.24 + exp(-dist_z * 7.0) * (0.20 * beam_p);
    sky += sun_col * sun_glow * (0.35 + 0.65 * beam_p) * mix(1.0, 0.55, night_fade);

    if (star_vis > 0.05) {
        let sg = asp_uv * 72.0;
        let sc = floor(sg);
        let sf = fract(sg) - 0.5;
        let sr = hash21(sc);
        if (sr > 0.958) {
            let tw = 0.55 + 0.45 * sin(u.time * (1.3 + sr * 3.4) + sr * 29.0);
            let st = smoothstep(0.15, 0.02, length(sf)) * tw * star_vis;
            sky += vec3<f32>(0.90, 0.94, 1.0) * st * 0.85;
        }
    }

    // 2. Read True Advected Cloud Smoke Field `rho` (NO UV warping!)
    let state = textureSample(tex_condensation, samp_linear, uv);
    let base_rho = state.b;
    let wisp_e = clamp(state.a - 1.0, 0.0, 1.0);

    // Subtle crisp wispy cotton micro-texture ONLY on cloud opacity (never bends sky or smears!)
    let fine_uv = uv * 1.45 - vec2<f32>(0.015, -0.005) * (0.1 + wind_p) * u.time;
    let fine_mist = sample_atlas(fine_uv).g;
    let edge_fuzz = (fine_mist - 0.5) * (0.16 + 0.14 * wisp_e) * smoothstep(0.02, 0.35, base_rho);
    let rho = max(base_rho + edge_fuzz, 0.0);

    // Soft Beer-Lambert directional light stepped toward overhead zenith center
    let l_uv = select(vec2<f32>(0.0, 1.0), -dz / dist_z, dist_z > 1e-4);
    let r_sun1 = textureSample(tex_condensation, samp_linear, clamp(uv + l_uv * 0.018, vec2<f32>(0.0), vec2<f32>(1.0))).b;
    let r_sun2 = textureSample(tex_condensation, samp_linear, clamp(uv + l_uv * 0.044, vec2<f32>(0.0), vec2<f32>(1.0))).b;
    let sun_trans = exp(-(r_sun1 * 0.55 + r_sun2 * 0.45) * 1.25);

    // Overhead volumetric sky scatter & diffuse smoky edges
    let opacity = smoothstep(0.04, 0.85, rho);
    let core_thick = smoothstep(0.20, 1.15, rho);
    let diffuse_lit = clamp(mix(1.0 - core_thick * 0.72, sun_trans, 0.55), 0.16, 1.0);

    var cloud_col = mix(cloud_shadow, cloud_bright, diffuse_lit);
    let edge_scatter = (1.0 - smoothstep(0.22, 0.78, rho)) * smoothstep(0.04, 0.25, rho);
    cloud_col += sun_col * edge_scatter * (0.16 + 0.18 * beam_p) * night_dim * exp(-dist_z * 1.0);

    // Subtle crepuscular sunbeams through thin parted smoke
    let beam_fade = (1.0 - smoothstep(0.10, 0.75, r_sun1)) * exp(-dist_z * 1.80);
    sky += sun_col * beam_fade * (0.12 * beam_p * night_dim);

    var final_rgb = mix(sky, cloud_col, opacity);

    let vig = 1.0 - smoothstep(0.60, 1.35, length(uv - vec2<f32>(0.5, 0.5)) * 1.35) * 0.09;
    final_rgb *= vig;

    return vec4<f32>(clamp(final_rgb, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
