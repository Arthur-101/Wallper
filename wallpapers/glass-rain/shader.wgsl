struct WindowRect {
    rect: vec4<f32>,    // x, y, w, h normalized [0..1]
    px_rect: vec4<f32>, // x, y, w, h in physical pixels
};

struct Globals {
    resolution: vec2<f32>,
    time: f32,
    dt: f32,

    mouse: vec4<f32>,      // xy normalized [0..1], z = left down, w = desktop hovered
    prev_mouse: vec4<f32>, // xy normalized [0..1], z = cursor speed, w = unused
    last_click: vec4<f32>, // xy normalized [0..1], z = age seconds, w = click count

    // params[0]: x=precipitation, y=window_droplet_interact, z=window_top_pooling, w=window_pool_amount
    // params[1]: x=cursor_wipe, y=recondense_speed, z=frost_intensity
    params: array<vec4<f32>, 4>,

    window_count: u32,
    has_backdrop: u32,
    _pad0: u32,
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

// ── Noise & Geometry Helpers ──────────────────────────────────────────────────

fn hash21(p: vec2<f32>) -> f32 {
    var q = fract(p * vec2<f32>(123.34, 456.21));
    q += dot(q, q + 45.32);
    return fract(q.x * q.y);
}

fn hash22(p: vec2<f32>) -> vec2<f32> {
    let q = vec2<f32>(dot(p, vec2<f32>(127.1, 311.7)), dot(p, vec2<f32>(269.5, 183.3)));
    return fract(sin(q) * 43758.5453123);
}

fn value_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let s = f * f * (3.0 - 2.0 * f);
    let a = hash21(i);
    let b = hash21(i + vec2<f32>(1.0, 0.0));
    let c = hash21(i + vec2<f32>(0.0, 1.0));
    let d = hash21(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, s.x), mix(c, d, s.x), s.y);
}

fn fbm4(p_in: vec2<f32>) -> f32 {
    var p = p_in;
    var val = 0.0;
    var amp = 0.5;
    for (var i = 0; i < 4; i++) {
        val += amp * value_noise(p);
        p = p * 2.07 + vec2<f32>(13.1, 7.7);
        amp *= 0.5;
    }
    return val;
}

fn sd_segment(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let pa = p - a;
    let ba = b - a;
    let denom = max(dot(ba, ba), 1e-6);
    let h = clamp(dot(pa, ba) / denom, 0.0, 1.0);
    return length(pa - ba * h);
}

fn window_proximity(uv: vec2<f32>) -> vec2<f32> {
    let count = min(u.window_count, 16u);
    var min_edge_dist = 10.0;
    var inside_flag = 0.0;
    for (var i = 0u; i < count; i++) {
        let r = u.windows[i].rect;
        let center = r.xy + r.zw * 0.5;
        let half_size = r.zw * 0.5;
        let d = abs(uv - center) - half_size;
        let outside = length(max(d, vec2<f32>(0.0)));
        let inside = min(max(d.x, d.y), 0.0);
        let sd = outside + inside;
        if (sd < 0.0) {
            inside_flag = 1.0;
        }
        let top_dist = abs(uv.y - r.y);
        let within_x = step(r.x - 0.01, uv.x) * step(uv.x, r.x + r.z + 0.01);
        if (within_x > 0.5) {
            min_edge_dist = min(min_edge_dist, top_dist);
        }
        min_edge_dist = min(min_edge_dist, abs(sd));
    }
    return vec2<f32>(min_edge_dist, inside_flag);
}

// ── Pass 0: Panoramic Coastal Harbor & Elevated Night City Skyline ────────────

fn draw_bay_tower_band(
    uv: vec2<f32>,
    scale_x: f32,
    base_y: f32,
    min_h: f32,
    max_h: f32,
    seed: f32,
    aspect: f32,
) -> vec4<f32> {
    let sx = uv.x * scale_x + seed * 11.3;
    let id = floor(sx);
    let cell_x = fract(sx);
    let r1 = hash21(vec2<f32>(id, seed * 7.1));
    let r2 = hash21(vec2<f32>(id * 2.3, seed * 19.7));
    if (r1 < 0.18) {
        return vec4<f32>(0.0);
    }

    let margin = 0.05 + 0.08 * fract(r2 * 4.3);
    if (cell_x < margin || cell_x > 1.0 - margin) {
        return vec4<f32>(0.0);
    }
    let inner_x = (cell_x - margin) / (1.0 - 2.0 * margin);

    let h = min_h + r1 * max_h;
    var top_y = base_y - h;
    // Slight stepped setback on crown
    if (r2 > 0.62 && inner_x > 0.72) {
        top_y += h * 0.16;
    }
    if (uv.y < top_y || uv.y > base_y) {
        return vec4<f32>(0.0);
    }

    // 3D two-face shading for crisp harbor silhouette
    let face_split = 0.62 + 0.16 * r2;
    let is_side = step(face_split, inner_x);
    let face_shade = mix(1.05, 0.66, is_side);
    var col = vec3<f32>(0.028, 0.058, 0.105) * face_shade * (0.78 + 0.28 * r1);

    // Subtle rooftop accent rim
    let crown = smoothstep(0.004, 0.0, uv.y - top_y);
    col += mix(vec3<f32>(0.24, 0.56, 0.78), vec3<f32>(0.85, 0.58, 0.34), step(0.75, r2)) * crown * 0.42;

    // Aspect-corrected architectural windows
    let cell_phys_w = ((1.0 - 2.0 * margin) / scale_x) * aspect;
    let cols = clamp(floor(cell_phys_w * 240.0), 3.0, 12.0);
    let rows_scale = 340.0;
    let wx = floor(inner_x * cols);
    let wy = floor((uv.y - top_y) * rows_scale);
    let fx = fract(inner_x * cols);
    let fy = fract((uv.y - top_y) * rows_scale);

    let win = step(0.24, fx) * step(fx, 0.76) * step(0.26, fy) * step(fy, 0.72);
    let ws = hash21(vec2<f32>(id * 17.0 + wx, wy + seed * 31.0));
    let floor_band = hash21(vec2<f32>(id * 5.0, wy + seed * 9.0));
    let lit = step(0.56, ws * 0.72 + floor_band * 0.28);

    let wcol = mix(vec3<f32>(0.56, 0.84, 1.0), vec3<f32>(1.0, 0.78, 0.44), step(0.60, r1 + ws * 0.35));
    col += wcol * win * lit * (0.36 + 0.44 * fract(ws * 11.3)) * mix(1.0, 0.65, is_side);
    return vec4<f32>(col, 1.0);
}

fn draw_elevated_city_layer(
    uv: vec2<f32>,
    scale_x: f32,
    top_min: f32,
    top_max: f32,
    seed: f32,
    wall_base: vec3<f32>,
    warm_bias: f32,
    density: f32,
    win_scale_y: f32,
    aspect: f32,
) -> vec4<f32> {
    let sx = uv.x * scale_x + seed * 19.1;
    let id = floor(sx);
    let cell_x = fract(sx);
    let r1 = hash21(vec2<f32>(id, seed * 13.7));
    let r2 = hash21(vec2<f32>(id * 3.1, seed * 29.3));
    let r3 = hash21(vec2<f32>(id * 7.7, seed * 41.9));

    if (r1 > density) {
        return vec4<f32>(0.0);
    }

    let margin = 0.045 + 0.065 * r3;
    if (cell_x < margin || cell_x > 1.0 - margin) {
        return vec4<f32>(0.0);
    }
    let inner_x = (cell_x - margin) / (1.0 - 2.0 * margin);

    // Compute canyon height strictly from BUILDING CENTER X so roofs stay dead level
    let cell_center_x = (id + 0.5 - seed * 19.1) / scale_x;
    let canyon_dip = exp(-pow((cell_center_x - 0.45) * 2.8, 2.0)) * 0.095;
    var base_top = mix(top_min, top_max, fract(r1 * 3.7)) + canyon_dip;

    // 3D two-plane architectural wing + flat parapet / stepped penthouse setbacks
    let split = 0.58 + 0.18 * r2;
    let is_side = step(split, inner_x);
    let face_u = select(inner_x / split, (inner_x - split) / max(1.0 - split, 0.01), is_side > 0.5);

    var top_y = base_top;
    if (r2 > 0.55 && is_side > 0.5) {
        top_y += 0.022;
    } else if (r3 > 0.62 && (inner_x < 0.16 || inner_x > 0.84)) {
        top_y += 0.016;
    }

    // Slender architectural rooftop spire + tiny crimson beacon on select tall towers
    let spire_x = abs(inner_x - split * 0.5);
    if (r1 < 0.16 && spire_x < 0.0075 && uv.y >= top_y - 0.032 && uv.y < top_y) {
        let tip_d = length(vec2<f32>((inner_x - split * 0.5) * 3.5, (uv.y - (top_y - 0.030)) * 280.0));
        var spire_col = wall_base * 1.25 + vec3<f32>(0.10, 0.16, 0.24);
        spire_col += vec3<f32>(1.0, 0.22, 0.16) * exp(-tip_d * tip_d * 0.8) * 1.1;
        return vec4<f32>(spire_col, 1.0);
    }

    if (uv.y < top_y || uv.y > 1.05) {
        return vec4<f32>(0.0);
    }

    // Dual-plane 3D surface shading + subtle vertical glass curtain ambient sheen
    let corner_dist = abs(inner_x - split);
    let edge_highlight = exp(-corner_dist * 110.0) * 0.15;
    let side_shade = mix(1.04, 0.56, is_side);
    let height_ao = mix(1.0, 0.66, smoothstep(top_y, 1.0, uv.y));
    let sky_sheen = mix(vec3<f32>(0.032, 0.072, 0.120), vec3<f32>(0.008, 0.016, 0.026), smoothstep(top_y, 0.92, uv.y));
    var col = (wall_base * side_shade + sky_sheen * (1.0 - is_side * 0.55)) * height_ao * (0.85 + 0.22 * r2);
    col += vec3<f32>(0.08, 0.14, 0.22) * edge_highlight;

    // Subtle roofline cornice edge (muted so foreground doesn't look neon-outlined)
    let roof_edge = smoothstep(0.0042, 0.0, uv.y - top_y);
    let roof_tint = mix(vec3<f32>(0.14, 0.30, 0.45), vec3<f32>(0.36, 0.26, 0.18), warm_bias);
    col += roof_tint * roof_edge * 0.35;

    // Determine architectural archetype (0: Modern striped office, 1: Glass curtain corporate, 2: Warm residential bays, 3: Dark lit-spine tower)
    let arch = floor(fract(r2 * 13.3 + seed) * 4.0);

    // Physical pixel aspect-corrected window columns so panes never stretch horizontally
    let cell_phys_w = ((1.0 - 2.0 * margin) / scale_x) * aspect;
    let face_phys_w = cell_phys_w * select(split, 1.0 - split, is_side > 0.5);
    let cols = clamp(floor(face_phys_w * win_scale_y * 1.15), 3.0, 22.0);

    let wx = floor(face_u * cols);
    let wy = floor((uv.y - top_y) * win_scale_y);
    let fx = fract(face_u * cols);
    let fy = fract((uv.y - top_y) * win_scale_y);

    let mullion_x = step(0.18, fx) * step(fx, 0.82);
    let sill_y = step(0.24, fy) * step(fy, 0.74);
    let win_mask = mullion_x * sill_y;

    let w_seed = hash21(vec2<f32>(id * 23.0 + wx + is_side * 7.0, wy + seed * 47.0));
    let floor_band = hash21(vec2<f32>(id * 5.0 + is_side, wy));
    let cluster = hash21(vec2<f32>(id * 13.0 + floor(wx * 0.5), floor(wy * 0.5)));

    let warm_room = mix(vec3<f32>(1.0, 0.62, 0.24), vec3<f32>(1.0, 0.86, 0.60), fract(w_seed * 9.3));
    let office_cool = mix(vec3<f32>(0.58, 0.84, 1.0), vec3<f32>(0.88, 0.95, 1.0), fract(floor_band * 7.1));
    let room_tint = mix(office_cool, warm_room, smoothstep(0.18, 0.86, warm_bias + fract(w_seed * 5.7) * 0.35));

    if (arch < 0.5) {
        // Horizontal architectural floor light bands + dark vertical glass mullions
        let band_lit = step(0.40, fract(wy * 0.5 + r3));
        let office_lumen = (0.35 + 0.45 * floor_band) * smoothstep(0.15, 0.85, fx);
        let glass_band = sill_y * mullion_x * band_lit * step(0.28, w_seed + floor_band * 0.4);
        let c = mix(vec3<f32>(0.68, 0.84, 0.96), vec3<f32>(1.0, 0.86, 0.68), warm_bias * 0.48);
        col += c * glass_band * office_lumen * mix(0.80, 0.48, is_side);
        // Subtle crown corporate logo glow on a few front-facing office tops
        if (r3 > 0.66 && is_side < 0.5 && uv.y < top_y + 0.008 && face_u > 0.24 && face_u < 0.72) {
            let sign_col = mix(vec3<f32>(0.38, 0.76, 1.0), vec3<f32>(1.0, 0.82, 0.52), step(0.84, r3));
            col += sign_col * 0.38;
        }
    } else if (arch < 1.5) {
        // Glass curtain-wall office tower with open multi-pane floor clusters
        let floor_lit = step(0.52, floor_band * 0.65 + cluster * 0.45) * step(0.32, w_seed);
        let curtain_rib = exp(-abs(fx - 0.5) * 14.0) * 0.06;
        col += vec3<f32>(0.08, 0.16, 0.26) * curtain_rib * (1.0 - is_side * 0.5);
        col += mix(office_cool, warm_room, 0.30 * warm_bias) * win_mask * floor_lit * (0.45 + 0.45 * floor_band) * mix(1.0, 0.55, is_side);
    } else if (arch < 2.5) {
        // Dense residential apartment high-rise with varied lit apartments
        let apt_lit = step(0.62, w_seed * 0.70 + cluster * 0.36);
        let bri = 0.40 + 0.72 * fract(w_seed * 17.3);
        col += room_tint * win_mask * apt_lit * bri * mix(1.0, 0.64, is_side);
        // Soft warm spill onto window sill below bright rooms
        col += warm_room * apt_lit * 0.032;
    } else {
        // Dark sculpted landmark tower with vertical cyan/amber architectural fin light
        let apt_lit = step(0.68, w_seed * 0.75 + floor_band * 0.30);
        col += room_tint * win_mask * apt_lit * 0.78 * mix(1.0, 0.62, is_side);
        let fin_glow = exp(-abs(inner_x - split) * 120.0) + exp(-min(inner_x, 1.0 - inner_x) * 140.0) * 0.6;
        let fin_col = mix(vec3<f32>(0.24, 0.76, 1.0), vec3<f32>(1.0, 0.66, 0.28), step(0.55, r3));
        col += fin_col * fin_glow * 0.36 * (1.0 - smoothstep(top_y, 0.95, uv.y) * 0.45);
    }

    // Subtle deep street-level warm canyon bounce near bottom gaps
    let canyon_uplight = smoothstep(0.70, 1.02, uv.y);
    col += mix(vec3<f32>(0.10, 0.16, 0.24), vec3<f32>(0.28, 0.16, 0.08), warm_bias) * canyon_uplight * 0.16;

    return vec4<f32>(col, 1.0);
}

@fragment
fn fs_backdrop(in: VertexOut) -> @location(0) vec4<f32> {
    let uv = in.uv;
    let aspect = u.resolution.x / max(u.resolution.y, 1.0);

    // 1. Stormy deep twilight teal-midnight sky (y = 0.0 .. 0.50)
    let sky_top = vec3<f32>(0.008, 0.020, 0.038);
    let sky_mid = vec3<f32>(0.022, 0.072, 0.122);
    let sky_horizon = vec3<f32>(0.085, 0.20, 0.28);

    var col = mix(sky_top, sky_mid, smoothstep(0.0, 0.36, uv.y));
    col = mix(col, sky_horizon, smoothstep(0.24, 0.48, uv.y) * 0.75);

    // Dramatic sweeping stormy cloudbanks with atmospheric city-light underside bounce
    let cloud_warp = fbm4(vec2<f32>(uv.x * 2.3 + 1.4, uv.y * 4.5));
    let cloud_shape = fbm4(vec2<f32>(uv.x * 3.6 + cloud_warp * 0.65, uv.y * 6.8 - 0.3));
    let cloud_detail = value_noise(vec2<f32>(uv.x * 9.0 - cloud_warp, uv.y * 14.0));
    let cloud_density = clamp(cloud_shape * 0.78 + cloud_detail * 0.28, 0.0, 1.0);
    let sky_fade = 1.0 - smoothstep(0.18, 0.46, uv.y);
    let cloud_mask = smoothstep(0.36, 0.78, cloud_density) * sky_fade;
    let cloud_silver = vec3<f32>(0.18, 0.31, 0.40) * smoothstep(0.40, 0.88, cloud_density);
    col = mix(col * 0.62, col + cloud_silver * 0.74, cloud_mask);

    // Warm copper-rose atmospheric cloud bounce over bay left + cool cyan glow center-right
    let city_cloud = exp(-length((uv - vec2<f32>(0.18, 0.28)) * vec2<f32>(0.9, 2.2)) * 2.2);
    col += vec3<f32>(0.48, 0.24, 0.18) * city_cloud * (0.30 + 0.70 * cloud_density) * 0.60 * sky_fade;

    // 2. Layered misty mountain ranges across far bay (y = 0.34 .. 0.47)
    let mtn_far = 0.415 - 0.048 * value_noise(vec2<f32>(uv.x * 5.2 + 0.8, 1.3))
        - 0.020 * value_noise(vec2<f32>(uv.x * 14.0, 4.1));
    if (uv.y > mtn_far && uv.y < 0.50) {
        let haze = smoothstep(0.35, 0.47, uv.y);
        col = mix(col, vec3<f32>(0.022, 0.046, 0.078), 0.82 * (1.0 - haze * 0.35));
    }

    // 3. Distant harbor skyline across the bay (y = 0.38 .. 0.485)
    let coast_y = 0.485 + sin(uv.x * 6.2 + 0.5) * 0.011;
    let bay_mist = exp(-pow((uv.y - (coast_y - 0.02)) * 18.0, 2.0));
    col += vec3<f32>(0.12, 0.25, 0.38) * bay_mist * 0.52;

    let far_harbor = draw_bay_tower_band(uv, 82.0, coast_y - 0.012, 0.020, 0.052, 1.3, aspect);
    col = mix(col, far_harbor.rgb, far_harbor.a * 0.78);

    // Three refined architectural bay landmarks (balanced HDR glow, never solid whiteout)
    // Landmark A (x ~ 0.225): tall tapered steel tower
    if (abs(uv.x - 0.225) < 0.0058 && uv.y > 0.365 && uv.y < coast_y) {
        let lx = (uv.x - 0.225) / 0.0058;
        let is_side = step(0.42, lx);
        let rib = exp(-abs(fract(lx * 3.0) - 0.5) * 10.0);
        let floor_l = step(0.38, fract(uv.y * 280.0)) * hash21(vec2<f32>(floor(uv.y * 280.0), 4.0));
        var lc = vec3<f32>(0.05, 0.11, 0.19) * mix(1.0, 0.65, is_side);
        lc += vec3<f32>(0.36, 0.72, 0.96) * (0.28 * rib + 0.42 * floor_l);
        lc += vec3<f32>(0.55, 0.88, 1.0) * exp(-abs(uv.y - 0.368) * 140.0) * 0.45;
        col = lc;
    }
    // Landmark B (x ~ 0.428): Central curved-crown glass skyscraper + soft upper atrium glow
    let cw = 0.0085 * mix(1.0, 0.72, smoothstep(0.42, 0.382, uv.y));
    if (abs(uv.x - 0.428) < cw && uv.y > 0.380 && uv.y < coast_y + 0.006) {
        let lx = (uv.x - 0.428) / max(cw, 0.001);
        let is_side = step(0.45, lx);
        let mullion = step(0.22, fract(lx * 4.5));
        let floor_l = step(0.32, fract(uv.y * 270.0));
        let room_on = step(0.45, hash21(vec2<f32>(floor(lx * 5.0), floor(uv.y * 270.0))));
        let crown_glow = exp(-abs(uv.y - 0.388) * 95.0);
        var lc = vec3<f32>(0.04, 0.09, 0.16) * mix(1.0, 0.65, is_side);
        lc += vec3<f32>(0.68, 0.84, 0.98) * mullion * floor_l * room_on * 0.48;
        lc += vec3<f32>(0.76, 0.90, 1.0) * crown_glow * 0.55;
        col = lc;
    }
    // Landmark C (x ~ 0.642): X-braced geometric glass tower behind midground horizon
    if (abs(uv.x - 0.642) < 0.009 && uv.y > 0.415 && uv.y < coast_y + 0.04) {
        let lx = (uv.x - 0.642) / 0.009;
        let ly = fract((uv.y - 0.415) * 28.0) * 2.0 - 1.0;
        let diag1 = exp(-abs(lx - ly) * 16.0);
        let diag2 = exp(-abs(lx + ly) * 16.0);
        let edge_x = exp(-(1.0 - abs(lx)) * 18.0);
        let lc = vec3<f32>(0.035, 0.065, 0.11) + vec3<f32>(0.55, 0.84, 1.0) * max(edge_x, max(diag1, diag2)) * 0.62;
        col = lc;
    }

    let mid_harbor = draw_bay_tower_band(uv, 52.0, coast_y, 0.024, 0.072, 3.7, aspect);
    col = mix(col, mid_harbor.rgb, mid_harbor.a * 0.90);

    // Expressways & organic clustered harbor waterfront lights along curved opposite shore
    let coast_band = exp(-abs(uv.y - coast_y) * 195.0);
    let golden_bay = exp(-pow((uv.x - 0.15) * 4.2, 2.0)) + exp(-pow((uv.x - 0.84) * 5.0, 2.0)) * 0.55;
    let road_ribbon = smoothstep(0.0055, 0.0, abs(uv.y - (coast_y + 0.0035)));
    let prom_cluster = value_noise(vec2<f32>(uv.x * 85.0, 3.1)) * value_noise(vec2<f32>(uv.x * 210.0, 7.7));
    let prom_lights = 0.32 + 0.88 * smoothstep(0.18, 0.62, prom_cluster);
    col += mix(vec3<f32>(0.36, 0.72, 0.96), vec3<f32>(1.0, 0.62, 0.22), clamp(golden_bay, 0.0, 1.0)) * coast_band * prom_lights * 0.74;
    col += vec3<f32>(1.0, 0.56, 0.18) * road_ribbon * clamp(golden_bay, 0.12, 1.0) * 0.48;

    // 4. Calm mirror-like dark harbor bay extending seamlessly down behind foreground skyline
    if (uv.y > coast_y && uv.y < 1.0) {
        let dy = uv.y - coast_y;
        let water_mask = smoothstep(coast_y, coast_y + 0.012, uv.y);
        var water = vec3<f32>(0.011, 0.025, 0.048) * mix(1.0, 0.45, smoothstep(0.05, 0.38, dy));

        // Vertical silky reflection columns broken gently by fine micro-glitter ripples (no zebra waves)
        let glitter = 0.68 + 0.42 * value_noise(vec2<f32>(uv.x * 46.0, uv.y * 420.0))
            * (0.65 + 0.35 * value_noise(vec2<f32>(uv.x * 160.0, uv.y * 780.0)));
        let refl_clusters = pow(value_noise(vec2<f32>(uv.x * 38.0, 4.3)), 1.5);
        let lm_a_refl = exp(-pow((uv.x - 0.225) * 125.0, 2.0)) * exp(-dy * 10.5);
        let lm_b_refl = exp(-pow((uv.x - 0.428) * 95.0, 2.0)) * exp(-dy * 8.5);
        let falloff = exp(-dy * 14.5);

        water += vec3<f32>(0.22, 0.50, 0.76) * (refl_clusters * 0.52 + lm_a_refl * 0.85 + lm_b_refl) * falloff * glitter * 0.72;
        water += vec3<f32>(0.92, 0.50, 0.18) * clamp(golden_bay, 0.0, 1.0) * (0.55 + 0.45 * refl_clusters) * falloff * glitter * 0.62;
        // Subtle distant ferry wake across bay
        let wake = exp(-abs(uv.y - 0.562) * 320.0) * exp(-pow((uv.x - 0.61) * 32.0, 2.0));
        water += vec3<f32>(1.0, 0.78, 0.44) * wake * 0.48;

        col = mix(col, water, water_mask * 0.96);
    }

    // Distant aerial harbor fog blending harbor coast gently into midground towers
    let aerial_mist = exp(-pow((uv.y - 0.52) * 9.0, 2.0));
    col = mix(col, vec3<f32>(0.055, 0.115, 0.185), aerial_mist * 0.28);

    // 5. Three crisp 3D elevated foreground canyon skyscraper layers extending past bottom edge
    let mid_towers = draw_elevated_city_layer(
        uv, 30.0, 0.44, 0.60, 5.2,
        vec3<f32>(0.030, 0.054, 0.092), 0.26, 0.84, 210.0, aspect
    );
    col = mix(col, mid_towers.rgb, mid_towers.a);

    let fore_mid = draw_elevated_city_layer(
        uv, 19.0, 0.49, 0.68, 8.9,
        vec3<f32>(0.022, 0.030, 0.048), 0.62, 0.88, 155.0, aspect
    );
    col = mix(col, fore_mid.rgb, fore_mid.a);

    let near_towers = draw_elevated_city_layer(
        uv, 12.5, 0.54, 0.76, 14.3,
        vec3<f32>(0.014, 0.017, 0.026), 0.82, 0.85, 118.0, aspect
    );
    col = mix(col, near_towers.rgb, near_towers.a);

    // Deep canyon street glow peeking gently up through open avenues near bottom
    let canyon_glow = smoothstep(0.74, 1.0, uv.y) * exp(-pow((uv.x - 0.50) * 1.7, 2.0));
    col += vec3<f32>(0.18, 0.10, 0.06) * canyon_glow * 0.35;

    // 6. Dark forested mountain corners framing lower-left & lower-right edges subtly
    let hill_noise = value_noise(vec2<f32>(uv.x * 24.0, uv.y * 24.0)) * 0.028
        + value_noise(vec2<f32>(uv.x * 70.0, uv.y * 70.0)) * 0.012;
    let left_hill_y = 0.85 + uv.x * 0.82 + hill_noise;
    let right_hill_y = 0.84 + (1.0 - uv.x) * 0.78 + hill_noise;
    if (uv.y > left_hill_y || uv.y > right_hill_y) {
        let canopy = value_noise(vec2<f32>(uv.x * 65.0, uv.y * 65.0));
        col = vec3<f32>(0.009, 0.018, 0.018) + vec3<f32>(0.012, 0.022, 0.018) * canopy;
    }

    // Gentle optical micro-bokeh haze sparkles for frosted glass refraction
    for (var i = 0; i < 16; i++) {
        let fi = f32(i);
        let seed = hash22(vec2<f32>(fi * 1.7, 8.3));
        let center = vec2<f32>(seed.x, 0.45 + seed.y * 0.48);
        let d = length((uv - center) * vec2<f32>(aspect, 1.0));
        let rad = 0.006 + 0.010 * hash21(vec2<f32>(fi, 3.9));
        let orb = smoothstep(rad, rad * 0.25, d) * 0.14;
        let palette = hash21(vec2<f32>(fi, 11.7));
        let bcol = mix(vec3<f32>(0.42, 0.82, 1.0), vec3<f32>(1.0, 0.68, 0.30), step(0.45, palette));
        col += bcol * orb;
    }

    return vec4<f32>(col, 1.0);
}

// ── Raindrop Analytical Field ─────────────────────────────────────────────────

struct DropResult {
    normal: vec2<f32>,
    mask: f32,
    trail: f32,
};

fn rain_layer(uv: vec2<f32>, scale: vec2<f32>, speed: f32, time: f32, seed_offset: f32, aspect: f32) -> DropResult {
    var st = uv * scale;
    let col_id = floor(st.x);
    let col_rnd = hash21(vec2<f32>(col_id, seed_offset));

    let y_scroll = time * speed * (0.72 + 0.55 * col_rnd);
    st.y -= y_scroll + col_rnd * 13.7;

    let cell_id = floor(st);
    let gv = fract(st) - vec2<f32>(0.5, 0.5);

    let cell_rnd = hash22(cell_id + vec2<f32>(seed_offset * 19.0, 7.0));
    let wobble = sin(st.y * 1.45 + cell_rnd.x * 6.2831 + time * 0.45) * 0.14;
    let drop_x = (cell_rnd.x - 0.5) * 0.44 + wobble * 0.28;

    let cycle = fract(time * 0.30 + cell_rnd.y);
    let slip = smoothstep(0.0, 0.15, cycle) * (1.0 - smoothstep(0.35, 1.0, cycle));
    let drop_y = sin(time * speed * 0.8 + cell_rnd.y * 6.2831) * 0.22 + (slip - 0.5) * 0.08;

    let p = gv - vec2<f32>(drop_x, drop_y);
    let cell_aspect = scale.x / max(scale.y * aspect, 0.001);
    let teardrop = mix(0.84, 1.12, smoothstep(-0.15, 0.15, p.y));
    let q = vec2<f32>(p.x / teardrop, p.y * cell_aspect * 0.78);
    let dist = length(q);

    let drop_active = step(0.42, cell_rnd.x);
    let rad = (0.095 + 0.065 * cell_rnd.y) * drop_active;

    let drop_mask = smoothstep(rad, rad * 0.58, dist);
    let drop_normal = select(vec2<f32>(0.0), -q / max(rad, 1e-4), dist < rad);

    let trail_x = gv.x - drop_x;
    let trail_zone = step(gv.y, drop_y) * smoothstep(-0.48, drop_y, gv.y);
    let sub_y = fract(st.y * 5.2 + cell_rnd.x * 9.0) - 0.5;
    let sub_rnd = hash21(vec2<f32>(col_id, floor(st.y * 5.2)));
    let sub_d = length(vec2<f32>(trail_x, sub_y * cell_aspect * 0.19));
    let sub_rad = (0.032 + 0.025 * sub_rnd) * trail_zone * drop_active;
    let trail_mask = smoothstep(sub_rad, sub_rad * 0.35, sub_d) * smoothstep(0.46, 0.96, sub_rnd);
    let trail_norm = select(
        vec2<f32>(0.0),
        -vec2<f32>(trail_x, sub_y * cell_aspect * 0.19) / max(sub_rad, 1e-4),
        sub_d < sub_rad,
    );

    let streak = smoothstep(rad * 0.42, 0.0, abs(trail_x)) * trail_zone * drop_active;

    var res: DropResult;
    res.normal = drop_normal * drop_mask + trail_norm * trail_mask * 0.72;
    res.mask = max(drop_mask, trail_mask);
    res.trail = max(drop_mask, streak * 0.42);
    return res;
}

// ── Pass 1: Persistent Condensation & Smooth Multi-Point Cursor Wipe ──────────

@fragment
fn fs_condensation(in: VertexOut) -> @location(0) vec4<f32> {
    let uv = in.uv;
    let aspect = u.resolution.x / max(u.resolution.y, 1.0);
    let prev = textureSample(tex_condensation, samp_linear, uv);

    var fog = prev.r;
    var wetness = prev.g;
    var streak_mem = prev.b;

    if (prev.a < 0.5 || u.time < 0.08) {
        fog = 0.80 + 0.15 * value_noise(uv * 9.0);
        wetness = 0.0;
        streak_mem = 0.0;
    }

    let precipitation = u.params[0].x;
    let interact_windows = u.params[0].y;
    let wipe_strength = u.params[1].x;
    let recondense = u.params[1].y;

    // Gentle thermal mist diffusion from neighboring frosted pixels + even uniform condensation
    // (backed by Rgba16Float so fractional per-frame accumulation never stalls on integer rounding).
    let step_uv = vec2<f32>(0.0045, 0.0045 * aspect);
    let n_l = textureSample(tex_condensation, samp_linear, clamp(uv - vec2<f32>(step_uv.x, 0.0), vec2<f32>(0.0), vec2<f32>(1.0))).r;
    let n_r = textureSample(tex_condensation, samp_linear, clamp(uv + vec2<f32>(step_uv.x, 0.0), vec2<f32>(0.0), vec2<f32>(1.0))).r;
    let n_u = textureSample(tex_condensation, samp_linear, clamp(uv - vec2<f32>(0.0, step_uv.y), vec2<f32>(0.0), vec2<f32>(1.0))).r;
    let n_d = textureSample(tex_condensation, samp_linear, clamp(uv + vec2<f32>(0.0, step_uv.y), vec2<f32>(0.0), vec2<f32>(1.0))).r;
    let neighbor_avg = 0.25 * (n_l + n_r + n_u + n_d);
    let mist_diff = clamp(u.dt * (0.18 + recondense * 0.42), 0.0, 0.16);
    fog = mix(fog, neighbor_avg, mist_diff * step(fog, neighbor_avg));

    let fog_noise = 0.88 + 0.24 * value_noise(uv * 9.0 + vec2<f32>(u.time * 0.015, 0.0));
    fog = min(1.0, fog + u.dt * (0.014 + recondense * 0.10) * fog_noise);
    wetness = max(0.0, wetness - u.dt * (0.35 + recondense * 0.45));
    streak_mem = max(0.0, streak_mem - u.dt * 0.18);

    if (wipe_strength > 0.01) {
        let p = vec2<f32>(uv.x * aspect, uv.y);
        let t_count = min(u.trail_count, 8u);
        let radius_base = 0.026 + wipe_strength * 0.060;
        let edge_noise = (value_noise(uv * 34.0 + vec2<f32>(u.time * 0.3, 0.0)) - 0.5) * 0.015;
        let streak_bristle = (value_noise(uv * vec2<f32>(75.0, 22.0)) - 0.5) * 0.008;
        let r = radius_base + edge_noise + streak_bristle;

        var min_d = 10.0;
        if (t_count >= 2u) {
            for (var i = 0u; i + 1u < t_count; i++) {
                let pt_a = u.trail[i];
                let pt_b = u.trail[i + 1u];
                if (pt_a.z > 0.5 && pt_b.z > 0.5) {
                    let a = vec2<f32>(pt_a.x * aspect, pt_a.y);
                    let b = vec2<f32>(pt_b.x * aspect, pt_b.y);
                    min_d = min(min_d, sd_segment(p, a, b));
                }
            }
        } else if (u.mouse.w > 0.5) {
            let a = vec2<f32>(u.prev_mouse.x * aspect, u.prev_mouse.y);
            let b = vec2<f32>(u.mouse.x * aspect, u.mouse.y);
            if (length(b - a) > 0.0002 || u.mouse.z > 0.5) {
                min_d = sd_segment(p, a, b);
            }
        }

        if (min_d < r * 1.25) {
            let clear_factor = smoothstep(r, r * 0.18, min_d);
            fog = min(fog, 1.0 - clear_factor * 0.99);
            let rim = smoothstep(r * 1.15, r * 0.80, min_d) * (1.0 - smoothstep(r * 0.80, r * 0.40, min_d));
            wetness = max(wetness, rim * 0.42);
        }
    }

    if (wipe_strength > 0.01 && u.last_click.z < 0.12) {
        let p = vec2<f32>(uv.x * aspect, uv.y);
        let c = vec2<f32>(u.last_click.x * aspect, u.last_click.y);
        let d = length(p - c);
        let burst_r = 0.055 + wipe_strength * 0.050;
        let burst = smoothstep(burst_r, burst_r * 0.20, d);
        fog = min(fog, 1.0 - burst * 0.98);
        wetness = max(wetness, smoothstep(burst_r * 1.15, burst_r * 0.72, d) * 0.35);
    }

    if (precipitation > 0.05) {
        let d1 = rain_layer(uv, vec2<f32>(11.0 * aspect, 5.2), 0.42, u.time, 1.0, aspect);
        let d2 = rain_layer(uv, vec2<f32>(18.0 * aspect, 8.2), 0.28, u.time, 4.2, aspect);
        let drop_clear = max(d1.trail, d2.trail) * smoothstep(0.05, 0.70, precipitation);
        fog = min(fog, 1.0 - drop_clear * 0.28);
        streak_mem = max(streak_mem, drop_clear);
    }

    if (interact_windows > 0.5 && u.window_count > 0u) {
        let wp = window_proximity(uv);
        let edge_halo = smoothstep(0.022, 0.0, wp.x);
        wetness = max(wetness, edge_halo * 0.18);
    }

    return vec4<f32>(clamp(fog, 0.0, 1.0), clamp(wetness, 0.0, 1.0), clamp(streak_mem, 0.0, 1.0), 1.0);
}

// ── Pass 2: Final Glass Rain & Frosted Optics Composite ───────────────────────

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let uv = in.uv;
    let aspect = u.resolution.x / max(u.resolution.y, 1.0);

    let precipitation = u.params[0].x;
    let interact_windows = u.params[0].y;
    let frost_intensity = u.params[1].z;

    let cond = textureSample(tex_condensation, samp_linear, uv);
    let texel = vec2<f32>(2.0 / max(u.resolution.x, 1.0), 2.0 / max(u.resolution.y, 1.0));
    let cond_r = textureSample(tex_condensation, samp_linear, clamp(uv + vec2<f32>(texel.x, 0.0), vec2<f32>(0.0), vec2<f32>(1.0))).r;
    let cond_d = textureSample(tex_condensation, samp_linear, clamp(uv + vec2<f32>(0.0, texel.y), vec2<f32>(0.0), vec2<f32>(1.0))).r;
    let cond_grad = vec2<f32>(cond_r - cond.r, cond_d - cond.r);

    var drop_norm = vec2<f32>(0.0);
    var drop_mask = 0.0;

    if (precipitation > 0.01) {
        let l1 = rain_layer(uv, vec2<f32>(11.0 * aspect, 5.2), 0.42, u.time, 1.0, aspect);
        let l2 = rain_layer(uv, vec2<f32>(18.0 * aspect, 8.2), 0.28, u.time, 4.2, aspect);
        let l3 = rain_layer(uv, vec2<f32>(29.0 * aspect, 13.0), 0.16, u.time, 8.9, aspect);

        let w1 = smoothstep(0.0, 0.45, precipitation);
        let w2 = smoothstep(0.15, 0.75, precipitation);
        let w3 = smoothstep(0.35, 1.0, precipitation);

        drop_norm = l1.normal * w1 * 1.15 + l2.normal * w2 * 0.80 + l3.normal * w3 * 0.48;
        drop_mask = max(l1.mask * w1, max(l2.mask * w2, l3.mask * w3));
    }

    var edge_beads = 0.0;
    let inset_screen = step(0.012, uv.x) * step(uv.x, 0.988) * step(0.012, uv.y) * step(uv.y, 0.988);
    if (interact_windows > 0.5 && u.window_count > 0u && inset_screen > 0.5) {
        let wp = window_proximity(uv);
        let near_edge = smoothstep(0.014, 0.0, wp.x);
        let bead_cell = fract(uv * vec2<f32>(110.0 * aspect, 110.0)) - 0.5;
        let bead_r = hash21(floor(uv * vec2<f32>(110.0 * aspect, 110.0)));
        let bead = smoothstep(0.34, 0.12, length(bead_cell)) * step(0.50, bead_r) * near_edge;
        edge_beads = bead * precipitation;
        drop_norm += bead_cell * bead * 0.85;
        drop_mask = max(drop_mask, edge_beads * 0.80);
    }

    let frost_grain = value_noise(uv * vec2<f32>(90.0 * aspect, 90.0)) * 0.65
        + value_noise(uv * vec2<f32>(205.0 * aspect, 205.0)) * 0.35;

    let frost_scale = clamp(frost_intensity * 1.15, 0.0, 1.0);
    let fog_amount = clamp(pow(cond.r, 0.78) * frost_scale * (1.0 - drop_mask * 0.96), 0.0, 1.0);
    let wiped_edge_norm = cond_grad * 4.5 * cond.g;
    let total_normal = drop_norm + wiped_edge_norm;

    let refract_uv = clamp(uv - total_normal * 0.052, vec2<f32>(0.003), vec2<f32>(0.997));
    let sharp_col = textureSample(tex_sharp, samp_linear, refract_uv).rgb;
    let blur_col = textureSample(tex_blur, samp_linear, clamp(uv - total_normal * 0.018, vec2<f32>(0.003), vec2<f32>(0.997))).rgb;

    let mist_tint = vec3<f32>(0.18, 0.27, 0.36);
    let frosted_col = mix(blur_col * 1.38, mist_tint, 0.22 + frost_grain * 0.10 * frost_intensity);

    var final_col = mix(sharp_col * 1.06, frosted_col, fog_amount);

    let light_dir = normalize(vec2<f32>(-0.55, -0.78));
    let norm_len = length(total_normal);
    let norm_dir = total_normal / max(norm_len, 1e-4);
    let spec = pow(max(dot(norm_dir, light_dir), 0.0), 7.0) * smoothstep(0.03, 0.28, norm_len);
    let rim_fresnel = pow(clamp(norm_len, 0.0, 1.0), 1.65);

    final_col += vec3<f32>(0.82, 0.90, 1.0) * spec * (drop_mask * 0.65 + cond.g * 0.14 + edge_beads * 0.35);
    final_col += vec3<f32>(0.24, 0.34, 0.46) * rim_fresnel * drop_mask * 0.24;
    final_col += vec3<f32>(0.08, 0.12, 0.16) * cond.g * 0.14;

    let center_d = length(uv - vec2<f32>(0.5, 0.5));
    final_col *= 1.0 - smoothstep(0.52, 0.98, center_d) * 0.10;

    return vec4<f32>(final_col, 1.0);
}
