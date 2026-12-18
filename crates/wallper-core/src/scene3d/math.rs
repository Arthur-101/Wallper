#![allow(dead_code)]

#[inline]
pub fn add3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

#[inline]
pub fn sub3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[inline]
pub fn mul3(a: [f32; 3], s: f32) -> [f32; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

#[inline]
pub fn dot3(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline]
pub fn cross3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[inline]
pub fn len3(a: [f32; 3]) -> f32 {
    dot3(a, a).sqrt()
}

#[inline]
pub fn norm3(a: [f32; 3]) -> [f32; 3] {
    let l = len3(a);
    if l > 1e-6 {
        [a[0] / l, a[1] / l, a[2] / l]
    } else {
        [0.0, 1.0, 0.0]
    }
}

#[inline]
pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[inline]
pub fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let denom = e1 - e0;
    if denom.abs() < 1e-6 {
        return if x >= e1 { 1.0 } else { 0.0 };
    }
    let t = ((x - e0) / denom).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
pub fn hash21(x: f32, y: f32) -> f32 {
    let mut p0 = (x * 127.1 + y * 311.7).sin() * 43758.5453;
    p0 = p0.fract();
    if p0 < 0.0 {
        p0 += 1.0;
    }
    p0
}

#[inline]
pub fn value_noise2(x: f32, y: f32) -> f32 {
    let ix = x.floor();
    let iy = y.floor();
    let fx = x - ix;
    let fy = y - iy;
    let ux = fx * fx * (3.0 - 2.0 * fx);
    let uy = fy * fy * (3.0 - 2.0 * fy);

    let h = |gx: f32, gy: f32| -> f32 {
        let s = (gx * 0.1031).fract();
        let mut p = [gx * 0.1031 + s, gy * 0.1030, gx * 0.0973];
        let d = p[0] * (p[1] + 33.33) + p[1] * (p[2] + 33.33) + p[2] * (p[0] + 33.33);
        p[0] += d;
        p[1] += d;
        p[2] += d;
        let v = ((p[0] + p[1]) * p[2]).fract();
        if v < 0.0 { v + 1.0 } else { v }
    };

    let a = h(ix, iy);
    let b = h(ix + 1.0, iy);
    let c = h(ix, iy + 1.0);
    let d = h(ix + 1.0, iy + 1.0);
    lerp(lerp(a, b, ux), lerp(c, d, ux), uy)
}

pub fn fbm2(mut x: f32, mut y: f32, octaves: usize) -> f32 {
    let mut sum = 0.0;
    let mut amp = 0.5;
    let mut norm = 0.0;
    for _ in 0..octaves {
        sum += amp * value_noise2(x, y);
        norm += amp;
        x = x * 2.03 + 17.1;
        y = y * 2.03 + 11.7;
        amp *= 0.5;
    }
    sum / norm.max(1e-5)
}

/// Shared bathymetry & shoreline heightfield (`water_y == 0.0`):
/// - Left forest shore bank around `x < -1.1` (`y = 0.55..1.6`)
/// - Gentle submerged sandy/pebble beach (`x = -1.2..2.0` -> `y = 0.0..-0.9`)
/// - Opposite distant shoreline hills (`z < -16.5`) & right pine peninsula (`x > 12.0, z < -8.0`)
pub fn terrain_height(x: f32, z: f32) -> f32 {
    // Organic shoreline contour curving past cabin, campfire and dock head
    let shore_line = -1.35 + 0.55 * (z * 0.24).sin() - 0.12 * z + 0.25 * (z * 0.65).cos();
    let left_land = smoothstep(shore_line + 1.85, shore_line - 1.65, x);

    // Subtle cabin plateau around (-4.2, -0.8) so foundation sits clean & level
    let d_cabin = ((x + 4.2) * (x + 4.2) * 0.07 + (z + 0.9) * (z + 0.9) * 0.09).sqrt();
    let cabin_flat = 1.0 - smoothstep(0.65, 1.45, d_cabin);

    // Opposite bay bank & hills: opens wide bay vista right in camera center-right (`x = 0.5..9.5`) so moon & far mountains shine cleanly!
    let open_bay = (-(x - 2.6).powi(2) / 38.0).exp();
    let right_peninsula = smoothstep(8.5, 16.5, x) * 14.5;
    let bay_edge_z = -18.5 - 3.6 * (x * 0.16 - 0.3).sin() - open_bay * 26.0 + right_peninsula;
    let far_shore = smoothstep(bay_edge_z + 2.8, bay_edge_z - 6.0, z);

    let undulation = (fbm2(x * 0.16 + 4.2, z * 0.16 - 2.1, 4) - 0.5) * 0.85;
    let ridge_boost = smoothstep(bay_edge_z - 4.0, bay_edge_z - 22.0, z) * 3.8 * fbm2(x * 0.08 + 1.1, z * 0.08, 3);

    // Deep open bay bathymetry sloping smoothly below y = 0.0
    let water_depth = -1.55 * smoothstep(shore_line - 0.4, shore_line + 4.8, x)
        * smoothstep(bay_edge_z - 1.5, bay_edge_z + 5.5, z);

    let base_land = 0.62 * left_land + far_shore * (1.20 + ridge_boost);
    let mut h = water_depth + base_land + undulation * (0.28 + 0.72 * (left_land.max(far_shore)));

    // Keep cabin plinth & campfire clearing nicely leveled around +0.58 and +0.44
    h = lerp(h, 0.58, cabin_flat * 0.88);
    let d_fire = ((x + 2.75).powi(2) + (z - 2.85).powi(2)).sqrt();
    h = lerp(h, 0.42, (1.0 - smoothstep(0.6, 1.7, d_fire)) * 0.72);
    h
}

pub fn terrain_normal(x: f32, z: f32) -> [f32; 3] {
    let eps = 0.18;
    let hx0 = terrain_height(x - eps, z);
    let hx1 = terrain_height(x + eps, z);
    let hz0 = terrain_height(x, z - eps);
    let hz1 = terrain_height(x, z + eps);
    norm3([hx0 - hx1, 2.0 * eps, hz0 - hz1])
}

/// Column-major 4x4 matrix (`[col][row]`) matching WGSL `mat4x4<f32>`.
pub type Mat4 = [[f32; 4]; 4];

pub fn mat4_identity() -> Mat4 {
    [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
        [0.0, 0.0, 0.0, 1.0],
    ]
}

pub fn mat4_mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut out = [[0.0f32; 4]; 4];
    for c in 0..4 {
        for r in 0..4 {
            out[c][r] = a[0][r] * b[c][0]
                + a[1][r] * b[c][1]
                + a[2][r] * b[c][2]
                + a[3][r] * b[c][3];
        }
    }
    out
}

pub fn mat4_mul_vec4(m: &Mat4, v: [f32; 4]) -> [f32; 4] {
    [
        m[0][0] * v[0] + m[1][0] * v[1] + m[2][0] * v[2] + m[3][0] * v[3],
        m[0][1] * v[0] + m[1][1] * v[1] + m[2][1] * v[2] + m[3][1] * v[3],
        m[0][2] * v[0] + m[1][2] * v[1] + m[2][2] * v[2] + m[3][2] * v[3],
        m[0][3] * v[0] + m[1][3] * v[1] + m[2][3] * v[2] + m[3][3] * v[3],
    ]
}

/// Right-handed perspective projection for WebGPU / DX12 / Vulkan (`depth in 0..1`).
pub fn perspective_rh_zo(fovy_rad: f32, aspect: f32, near: f32, far: f32) -> Mat4 {
    let f = 1.0 / (fovy_rad * 0.5).tan();
    let nf = 1.0 / (near - far);
    [
        [f / aspect.max(0.1), 0.0, 0.0, 0.0],
        [0.0, f, 0.0, 0.0],
        [0.0, 0.0, far * nf, -1.0],
        [0.0, 0.0, far * near * nf, 0.0],
    ]
}

/// Right-handed orthographic projection for shadow map (`depth in 0..1`).
pub fn ortho_rh_zo(left: f32, right: f32, bottom: f32, top: f32, near: f32, far: f32) -> Mat4 {
    let w = 1.0 / (right - left);
    let h = 1.0 / (top - bottom);
    let d = 1.0 / (near - far);
    [
        [2.0 * w, 0.0, 0.0, 0.0],
        [0.0, 2.0 * h, 0.0, 0.0],
        [0.0, 0.0, d, 0.0],
        [
            -(right + left) * w,
            -(top + bottom) * h,
            near * d,
            1.0,
        ],
    ]
}

pub fn look_at_rh(eye: [f32; 3], center: [f32; 3], up: [f32; 3]) -> Mat4 {
    let f = norm3(sub3(center, eye));
    let s = norm3(cross3(f, up));
    let u = cross3(s, f);
    [
        [s[0], u[0], -f[0], 0.0],
        [s[1], u[1], -f[1], 0.0],
        [s[2], u[2], -f[2], 0.0],
        [-dot3(s, eye), -dot3(u, eye), dot3(f, eye), 1.0],
    ]
}

pub fn mat4_from_trs(t: [f32; 3], rot_xyz: [f32; 3], s: [f32; 3]) -> Mat4 {
    let (sx, cx) = rot_xyz[0].sin_cos();
    let (sy, cy) = rot_xyz[1].sin_cos();
    let (sz, cz) = rot_xyz[2].sin_cos();

    let r00 = (cy * cz + sy * sx * sz) * s[0];
    let r01 = (cx * sz) * s[0];
    let r02 = (-sy * cz + cy * sx * sz) * s[0];

    let r10 = (-cy * sz + sy * sx * cz) * s[1];
    let r11 = (cx * cz) * s[1];
    let r12 = (sy * sz + cy * sx * cz) * s[1];

    let r20 = (sy * cx) * s[2];
    let r21 = (-sx) * s[2];
    let r22 = (cy * cx) * s[2];

    [
        [r00, r01, r02, 0.0],
        [r10, r11, r12, 0.0],
        [r20, r21, r22, 0.0],
        [t[0], t[1], t[2], 1.0],
    ]
}

pub fn mat4_invert(m: &Mat4) -> Option<Mat4> {
    let a = [
        m[0][0], m[0][1], m[0][2], m[0][3],
        m[1][0], m[1][1], m[1][2], m[1][3],
        m[2][0], m[2][1], m[2][2], m[2][3],
        m[3][0], m[3][1], m[3][2], m[3][3],
    ];

    let mut inv = [0.0f32; 16];
    inv[0] = a[5]*a[10]*a[15] - a[5]*a[11]*a[14] - a[9]*a[6]*a[15]
        + a[9]*a[7]*a[14] + a[13]*a[6]*a[11] - a[13]*a[7]*a[10];
    inv[4] = -a[4]*a[10]*a[15] + a[4]*a[11]*a[14] + a[8]*a[6]*a[15]
        - a[8]*a[7]*a[14] - a[12]*a[6]*a[11] + a[12]*a[7]*a[10];
    inv[8] = a[4]*a[9]*a[15] - a[4]*a[11]*a[13] - a[8]*a[5]*a[15]
        + a[8]*a[7]*a[13] + a[12]*a[5]*a[11] - a[12]*a[7]*a[9];
    inv[12] = -a[4]*a[9]*a[14] + a[4]*a[10]*a[13] + a[8]*a[5]*a[14]
        - a[8]*a[6]*a[13] - a[12]*a[5]*a[10] + a[12]*a[6]*a[9];

    inv[1] = -a[1]*a[10]*a[15] + a[1]*a[11]*a[14] + a[9]*a[2]*a[15]
        - a[9]*a[3]*a[14] - a[13]*a[2]*a[11] + a[13]*a[3]*a[10];
    inv[5] = a[0]*a[10]*a[15] - a[0]*a[11]*a[14] - a[8]*a[2]*a[15]
        + a[8]*a[3]*a[14] + a[12]*a[2]*a[11] - a[12]*a[3]*a[10];
    inv[9] = -a[0]*a[9]*a[15] + a[0]*a[11]*a[13] + a[8]*a[1]*a[15]
        - a[8]*a[3]*a[13] - a[12]*a[1]*a[11] + a[12]*a[3]*a[9];
    inv[13] = a[0]*a[9]*a[14] - a[0]*a[10]*a[13] - a[8]*a[1]*a[14]
        + a[8]*a[2]*a[13] + a[12]*a[1]*a[10] - a[12]*a[2]*a[9];

    inv[2] = a[1]*a[6]*a[15] - a[1]*a[7]*a[14] - a[5]*a[2]*a[15]
        + a[5]*a[3]*a[14] + a[13]*a[2]*a[7] - a[13]*a[3]*a[6];
    inv[6] = -a[0]*a[6]*a[15] + a[0]*a[7]*a[14] + a[4]*a[2]*a[15]
        - a[4]*a[3]*a[14] - a[12]*a[2]*a[7] + a[12]*a[3]*a[6];
    inv[10] = a[0]*a[5]*a[15] - a[0]*a[7]*a[13] - a[4]*a[1]*a[15]
        + a[4]*a[3]*a[13] + a[12]*a[1]*a[7] - a[12]*a[3]*a[5];
    inv[14] = -a[0]*a[5]*a[14] + a[0]*a[6]*a[13] + a[4]*a[1]*a[14]
        - a[4]*a[2]*a[13] - a[12]*a[1]*a[6] + a[12]*a[2]*a[5];

    inv[3] = -a[1]*a[6]*a[11] + a[1]*a[7]*a[10] + a[5]*a[2]*a[11]
        - a[5]*a[3]*a[10] - a[9]*a[2]*a[7] + a[9]*a[3]*a[6];
    inv[7] = a[0]*a[6]*a[11] - a[0]*a[7]*a[10] - a[4]*a[2]*a[11]
        + a[4]*a[3]*a[10] + a[8]*a[2]*a[7] - a[8]*a[3]*a[6];
    inv[11] = -a[0]*a[5]*a[11] + a[0]*a[7]*a[9] + a[4]*a[1]*a[11]
        - a[4]*a[3]*a[9] - a[8]*a[1]*a[7] + a[8]*a[3]*a[5];
    inv[15] = a[0]*a[5]*a[10] - a[0]*a[6]*a[9] - a[4]*a[1]*a[10]
        + a[4]*a[2]*a[9] + a[8]*a[1]*a[6] - a[8]*a[2]*a[5];

    let det = a[0]*inv[0] + a[1]*inv[4] + a[2]*inv[8] + a[3]*inv[12];
    if det.abs() < 1e-8 {
        return None;
    }
    let id = 1.0 / det;
    Some([
        [inv[0]*id, inv[1]*id, inv[2]*id, inv[3]*id],
        [inv[4]*id, inv[5]*id, inv[6]*id, inv[7]*id],
        [inv[8]*id, inv[9]*id, inv[10]*id, inv[11]*id],
        [inv[12]*id, inv[13]*id, inv[14]*id, inv[15]*id],
    ])
}

pub fn ray_from_uv(uv: [f32; 2], inv_vp: &Mat4) -> ([f32; 3], [f32; 3]) {
    let ndc_x = uv[0] * 2.0 - 1.0;
    let ndc_y = 1.0 - uv[1] * 2.0;
    let near = mat4_mul_vec4(inv_vp, [ndc_x, ndc_y, 0.0, 1.0]);
    let far = mat4_mul_vec4(inv_vp, [ndc_x, ndc_y, 1.0, 1.0]);
    let p_near = mul3([near[0], near[1], near[2]], 1.0 / near[3].max(1e-6));
    let p_far = mul3([far[0], far[1], far[2]], 1.0 / far[3].max(1e-6));
    (p_near, norm3(sub3(p_far, p_near)))
}

pub fn ray_intersects_aabb(ro: [f32; 3], rd: [f32; 3], min: [f32; 3], max: [f32; 3]) -> Option<f32> {
    let mut tmin = 0.0f32;
    let mut tmax = 1e6f32;
    for i in 0..3 {
        let inv_d = if rd[i].abs() > 1e-6 { 1.0 / rd[i] } else { 1e9 };
        let mut t0 = (min[i] - ro[i]) * inv_d;
        let mut t1 = (max[i] - ro[i]) * inv_d;
        if t0 > t1 {
            core::mem::swap(&mut t0, &mut t1);
        }
        tmin = tmin.max(t0);
        tmax = tmax.min(t1);
        if tmax < tmin {
            return None;
        }
    }
    Some(tmin)
}
