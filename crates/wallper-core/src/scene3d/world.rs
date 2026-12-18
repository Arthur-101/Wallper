use super::math::{
    add3, cross3, fbm2, hash21, lerp, mat4_from_trs, mat4_mul_vec4, norm3, smoothstep, sub3,
    terrain_height, terrain_normal,
};
use std::f32::consts::TAU;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex3d {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    pub color: [f32; 3],
    pub tex_idx: f32,
    pub rough_emissive: [f32; 2],
    pub mat_kind: f32,
}

#[derive(Default)]
pub struct MeshData {
    pub vertices: Vec<Vertex3d>,
    pub indices: Vec<u32>,
}

pub struct SceneAssets {
    pub static_world: MeshData,
    pub boat: MeshData,
    pub water: MeshData,
    pub skipping_stone: MeshData,
    pub chimney_tip: [f32; 3],
    pub campfire_pos: [f32; 3],
    pub lantern_pos: [f32; 3],
    pub shore_lantern_pos: [f32; 3],
    pub dog_pos: [f32; 3],
    pub boat_origin: [f32; 3],
    pub cabin_aabb: ([f32; 3], [f32; 3]),
    pub lantern_aabb: ([f32; 3], [f32; 3]),
    pub shore_lantern_aabb: ([f32; 3], [f32; 3]),
    pub fire_aabb: ([f32; 3], [f32; 3]),
    pub boat_aabb: ([f32; 3], [f32; 3]),
    pub dog_aabb: ([f32; 3], [f32; 3]),
}

impl MeshData {
    fn push_vert(&mut self, v: Vertex3d) -> u32 {
        let idx = self.vertices.len() as u32;
        self.vertices.push(v);
        idx
    }

    fn push_tri(&mut self, a: u32, b: u32, c: u32) {
        self.indices.push(a);
        self.indices.push(b);
        self.indices.push(c);
    }

    #[allow(clippy::too_many_arguments)]
    fn push_quad_coords(
        &mut self,
        p0: [f32; 3],
        p1: [f32; 3],
        p2: [f32; 3],
        p3: [f32; 3],
        uv0: [f32; 2],
        uv1: [f32; 2],
        uv2: [f32; 2],
        uv3: [f32; 2],
        n: [f32; 3],
        color: [f32; 3],
        tex_idx: f32,
        rough: f32,
        emissive: f32,
        mat_kind: f32,
    ) {
        let re = [rough, emissive];
        let i0 = self.push_vert(Vertex3d { pos: p0, normal: n, uv: uv0, color, tex_idx, rough_emissive: re, mat_kind });
        let i1 = self.push_vert(Vertex3d { pos: p1, normal: n, uv: uv1, color, tex_idx, rough_emissive: re, mat_kind });
        let i2 = self.push_vert(Vertex3d { pos: p2, normal: n, uv: uv2, color, tex_idx, rough_emissive: re, mat_kind });
        let i3 = self.push_vert(Vertex3d { pos: p3, normal: n, uv: uv3, color, tex_idx, rough_emissive: re, mat_kind });
        self.push_tri(i0, i1, i2);
        self.push_tri(i0, i2, i3);
    }

    /// World-space transformed box with density-matched UVs per face (`never` stretched).
    #[allow(clippy::too_many_arguments)]
    fn add_box(
        &mut self,
        center: [f32; 3],
        rot_xyz: [f32; 3],
        size: [f32; 3],
        color: [f32; 3],
        tex_idx: f32,
        uv_density: f32,
        rough: f32,
        emissive: f32,
        mat_kind: f32,
    ) {
        let m = mat4_from_trs(center, rot_xyz, [1.0, 1.0, 1.0]);
        let hx = size[0] * 0.5;
        let hy = size[1] * 0.5;
        let hz = size[2] * 0.5;

        let xform_p = |p: [f32; 3]| -> [f32; 3] {
            let v = mat4_mul_vec4(&m, [p[0], p[1], p[2], 1.0]);
            [v[0], v[1], v[2]]
        };
        let xform_n = |n: [f32; 3]| -> [f32; 3] {
            let v = mat4_mul_vec4(&m, [n[0], n[1], n[2], 0.0]);
            norm3([v[0], v[1], v[2]])
        };

        let faces: [([f32; 3], [f32; 3], [f32; 3], [f32; 3], [f32; 3], f32, f32); 6] = [
            // +Z front
            ([-hx, -hy,  hz], [ hx, -hy,  hz], [ hx,  hy,  hz], [-hx,  hy,  hz], [0.0, 0.0,  1.0], size[0], size[1]),
            // -Z back
            ([ hx, -hy, -hz], [-hx, -hy, -hz], [-hx,  hy, -hz], [ hx,  hy, -hz], [0.0, 0.0, -1.0], size[0], size[1]),
            // +X right
            ([ hx, -hy,  hz], [ hx, -hy, -hz], [ hx,  hy, -hz], [ hx,  hy,  hz], [ 1.0, 0.0, 0.0], size[2], size[1]),
            // -X left
            ([-hx, -hy, -hz], [-hx, -hy,  hz], [-hx,  hy,  hz], [-hx,  hy, -hz], [-1.0, 0.0, 0.0], size[2], size[1]),
            // +Y top
            ([-hx,  hy,  hz], [ hx,  hy,  hz], [ hx,  hy, -hz], [-hx,  hy, -hz], [0.0,  1.0, 0.0], size[0], size[2]),
            // -Y bottom
            ([-hx, -hy, -hz], [ hx, -hy, -hz], [ hx, -hy,  hz], [-hx, -hy,  hz], [0.0, -1.0, 0.0], size[0], size[2]),
        ];

        for (c0, c1, c2, c3, n, uw, vh) in faces {
            let us = (uw * uv_density).max(0.25);
            let vs = (vh * uv_density).max(0.25);
            self.push_quad_coords(
                xform_p(c0), xform_p(c1), xform_p(c2), xform_p(c3),
                [0.0, 0.0], [us, 0.0], [us, vs], [0.0, vs],
                xform_n(n), color, tex_idx, rough, emissive, mat_kind,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn add_cyl(
        &mut self,
        a: [f32; 3],
        b: [f32; 3],
        r0: f32,
        r1: f32,
        segs: usize,
        color: [f32; 3],
        tex_idx: f32,
        rough: f32,
        emissive: f32,
        mat_kind: f32,
    ) {
        let axis = sub3(b, a);
        let len = (axis[0] * axis[0] + axis[1] * axis[1] + axis[2] * axis[2]).sqrt().max(1e-5);
        let dir = norm3(axis);
        let up_ref = if dir[1].abs() < 0.92 { [0.0, 1.0, 0.0] } else { [1.0, 0.0, 0.0] };
        let tang = norm3(cross3(up_ref, dir));
        let bitang = cross3(dir, tang);
        let v_scale = (len * 0.65).max(0.4);
        let re = [rough, emissive];

        let base_idx = self.vertices.len() as u32;
        for i in 0..=segs {
            let t = i as f32 / segs as f32;
            let ang = t * TAU;
            let (sa, ca) = ang.sin_cos();
            let rad_dir = [
                tang[0] * ca + bitang[0] * sa,
                tang[1] * ca + bitang[1] * sa,
                tang[2] * ca + bitang[2] * sa,
            ];
            let p_a = add3(a, [rad_dir[0] * r0, rad_dir[1] * r0, rad_dir[2] * r0]);
            let p_b = add3(b, [rad_dir[0] * r1, rad_dir[1] * r1, rad_dir[2] * r1]);
            self.push_vert(Vertex3d {
                pos: p_a, normal: rad_dir, uv: [t * 2.0, 0.0], color, tex_idx, rough_emissive: re, mat_kind,
            });
            self.push_vert(Vertex3d {
                pos: p_b, normal: rad_dir, uv: [t * 2.0, v_scale], color, tex_idx, rough_emissive: re, mat_kind,
            });
        }
        for i in 0..segs as u32 {
            let i0 = base_idx + i * 2;
            self.push_tri(i0, i0 + 2, i0 + 3);
            self.push_tri(i0, i0 + 3, i0 + 1);
        }

        // End caps
        for (end_p, cap_r, cap_n, flip) in [(a, r0, [-dir[0], -dir[1], -dir[2]], true), (b, r1, dir, false)] {
            if cap_r <= 0.002 {
                continue;
            }
            let c_idx = self.push_vert(Vertex3d {
                pos: end_p, normal: cap_n, uv: [0.5, 0.5], color, tex_idx, rough_emissive: re, mat_kind,
            });
            let ring_start = self.vertices.len() as u32;
            for i in 0..=segs {
                let ang = (i as f32 / segs as f32) * TAU;
                let (sa, ca) = ang.sin_cos();
                let rad_dir = [
                    tang[0] * ca + bitang[0] * sa,
                    tang[1] * ca + bitang[1] * sa,
                    tang[2] * ca + bitang[2] * sa,
                ];
                let p = add3(end_p, [rad_dir[0] * cap_r, rad_dir[1] * cap_r, rad_dir[2] * cap_r]);
                self.push_vert(Vertex3d {
                    pos: p, normal: cap_n, uv: [0.5 + ca * 0.4, 0.5 + sa * 0.4], color, tex_idx, rough_emissive: re, mat_kind,
                });
            }
            for i in 0..segs as u32 {
                if flip {
                    self.push_tri(c_idx, ring_start + i + 1, ring_start + i);
                } else {
                    self.push_tri(c_idx, ring_start + i, ring_start + i + 1);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn add_rock_or_blob(
        &mut self,
        center: [f32; 3],
        scale: [f32; 3],
        seed: f32,
        noise_amp: f32,
        color: [f32; 3],
        tex_idx: f32,
        rough: f32,
        mat_kind: f32,
    ) {
        let lats = 7usize;
        let lons = 11usize;
        let base = self.vertices.len() as u32;
        let re = [rough, 0.0];

        for lat in 0..=lats {
            let v = lat as f32 / lats as f32;
            let phi = v * std::f32::consts::PI;
            let sp = phi.sin();
            let cp = phi.cos();
            for lon in 0..=lons {
                let u = lon as f32 / lons as f32;
                let theta = u * TAU;
                let (st, ct) = theta.sin_cos();
                let dir = [sp * ct, cp, sp * st];
                let disp = if noise_amp > 0.001 {
                    1.0 + (fbm2(dir[0] * 2.5 + seed, dir[2] * 2.5 - seed, 3) - 0.5) * noise_amp
                } else {
                    1.0
                };
                let p = [
                    center[0] + dir[0] * scale[0] * disp,
                    center[1] + dir[1] * scale[1] * disp,
                    center[2] + dir[2] * scale[2] * disp,
                ];
                let ao = 0.65 + 0.35 * ((dir[1] + 1.0) * 0.5);
                self.push_vert(Vertex3d {
                    pos: p,
                    normal: norm3([dir[0] / scale[0].max(0.05), dir[1] / scale[1].max(0.05), dir[2] / scale[2].max(0.05)]),
                    uv: [u * 2.0, v * 1.5],
                    color: [color[0] * ao, color[1] * ao, color[2] * ao],
                    tex_idx,
                    rough_emissive: re,
                    mat_kind,
                });
            }
        }
        let stride = (lons + 1) as u32;
        for lat in 0..lats as u32 {
            for lon in 0..lons as u32 {
                let a = base + lat * stride + lon;
                let b = a + 1;
                let c = a + stride;
                let d = c + 1;
                self.push_tri(a, c, b);
                self.push_tri(b, c, d);
            }
        }
    }

    fn add_pine_tree(&mut self, x: f32, z: f32, height: f32, seed: f32, detailed: bool) {
        let base_y = terrain_height(x, z) - 0.14;
        let lean_x = (hash21(seed, 3.1) - 0.5) * 0.16;
        let lean_z = (hash21(seed, 8.7) - 0.5) * 0.16;
        let trunk_at = |frac: f32| -> [f32; 3] {
            [x + lean_x * frac, base_y + height * frac, z + lean_z * frac]
        };
        // Stop trunk inside dense upper foliage whorls so it never pokes through the crown
        let trunk_top_frac = 0.66;
        self.add_cyl(
            trunk_at(0.0),
            trunk_at(trunk_top_frac),
            height * 0.032,
            height * 0.005,
            if detailed { 7 } else { 5 },
            [0.36, 0.24, 0.16],
            0.0,
            0.90,
            0.0,
            0.0,
        );

        let tiers = if detailed { 9usize } else { 7usize };
        let sectors = if detailed { 8usize } else { 6usize };
        let tint_var = 0.88 + hash21(seed * 1.7, 5.2) * 0.28;
        let half_span = (std::f32::consts::TAU / sectors as f32) * 0.88;
        for tier in 0..tiers {
            let tf = tier as f32 / (tiers - 1) as f32; // 0 bottom .. 1 top spire
            let apex_f = lerp(0.37, 1.02, tf);
            let rim_f = lerp(0.18, 0.84, tf);
            let tier_w = height * lerp(0.33, 0.082, tf);
            let tier_ao = lerp(0.66, 1.08, tf);
            let col = [0.23 * tint_var * tier_ao, 0.41 * tint_var * tier_ao, 0.21 * tint_var * tier_ao];
            let tier_rot = seed * 3.1 + tier as f32 * 0.58;

            // 8 overlapping 3D radial sloped conifer boughs enclosing 360 deg around the trunk
            for k in 0..sectors {
                let ang = tier_rot + (k as f32) * (std::f32::consts::TAU / sectors as f32);
                let var = 0.92 + 0.16 * hash21(seed + tier as f32 * 5.0, k as f32 * 3.7);
                let droop = (hash21(seed + k as f32 * 2.1, tier as f32 * 4.3) - 0.5) * 0.018;

                let p_tip = trunk_at(apex_f);
                let rim_center = trunk_at(rim_f + droop);
                let (sl, cl) = (ang - half_span).sin_cos();
                let (sr, cr) = (ang + half_span).sin_cos();
                let r_eff = tier_w * var;
                let p_out_l = [rim_center[0] + cl * r_eff, rim_center[1], rim_center[2] + sl * r_eff];
                let p_out_r = [rim_center[0] + cr * r_eff, rim_center[1], rim_center[2] + sr * r_eff];

                let (sm, cm) = ang.sin_cos();
                let n = norm3([cm * 0.78, 0.62, sm * 0.78]);
                let re = [0.80, 0.0];

                let i0 = self.push_vert(Vertex3d {
                    pos: p_tip, normal: n, uv: [0.5, 0.0], color: col, tex_idx: 5.0, rough_emissive: re, mat_kind: 3.0,
                });
                let i1 = self.push_vert(Vertex3d {
                    pos: p_out_l, normal: n, uv: [0.0, 1.0], color: col, tex_idx: 5.0, rough_emissive: re, mat_kind: 3.0,
                });
                let i2 = self.push_vert(Vertex3d {
                    pos: p_out_r, normal: n, uv: [1.0, 1.0], color: col, tex_idx: 5.0, rough_emissive: re, mat_kind: 3.0,
                });
                self.push_tri(i0, i1, i2);
            }
        }
    }

    fn add_cattail_clump(&mut self, cx: f32, cz: f32, seed: f32) {
        let by = terrain_height(cx, cz) - 0.08;
        let stems = 5;
        for i in 0..stems {
            let fi = i as f32;
            let ox = (hash21(seed + fi, 1.3) - 0.5) * 0.36;
            let oz = (hash21(seed + fi, 7.9) - 0.5) * 0.36;
            let h = 0.65 + hash21(seed + fi, 4.1) * 0.42;
            let tilt_x = (hash21(seed + fi, 2.9) - 0.5) * 0.16;
            let tilt_z = (hash21(seed + fi, 5.4) - 0.5) * 0.16;
            let b = [cx + ox, by, cz + oz];
            let tip = [cx + ox + tilt_x, by + h, cz + oz + tilt_z];
            self.add_cyl(b, tip, 0.012, 0.005, 5, [0.24, 0.40, 0.16], 2.0, 0.72, 0.0, 4.0);
            if i % 2 == 0 {
                // Dark velour cattail flower spike
                let c0 = [lerp(b[0], tip[0], 0.66), lerp(b[1], tip[1], 0.66), lerp(b[2], tip[2], 0.66)];
                let c1 = [lerp(b[0], tip[0], 0.84), lerp(b[1], tip[1], 0.84), lerp(b[2], tip[2], 0.84)];
                self.add_cyl(c0, c1, 0.025, 0.024, 7, [0.36, 0.18, 0.08], 0.0, 0.92, 0.0, 4.0);
            }
        }
    }

    fn add_lily_pad(&mut self, cx: f32, cz: f32, rad: f32, angle: f32, with_lotus: bool) {
        let segs = 12usize;
        let y = 0.016;
        let n = [0.0, 1.0, 0.0];
        let pad_col = [0.22, 0.44, 0.18];
        let re = [0.42, 0.0];
        let center_idx = self.push_vert(Vertex3d {
            pos: [cx, y, cz], normal: n, uv: [0.5, 0.5], color: [0.16, 0.35, 0.14], tex_idx: 2.0, rough_emissive: re, mat_kind: 0.0,
        });
        let ring_start = self.vertices.len() as u32;
        // 330 degree sweep leaves authentic notched lily pad wedge
        for i in 0..=segs {
            let t = i as f32 / segs as f32;
            let a = angle + t * TAU * 0.90;
            let (sa, ca) = a.sin_cos();
            let px = cx + ca * rad;
            let pz = cz + sa * rad;
            self.push_vert(Vertex3d {
                pos: [px, y, pz], normal: n, uv: [0.5 + ca * 0.5, 0.5 + sa * 0.5], color: pad_col, tex_idx: 2.0, rough_emissive: re, mat_kind: 0.0,
            });
        }
        for i in 0..segs as u32 {
            self.push_tri(center_idx, ring_start + i + 1, ring_start + i);
        }

        if with_lotus {
            let petals = 7;
            for p in 0..petals {
                let pa = angle + (p as f32 / petals as f32) * TAU;
                let (sa, ca) = pa.sin_cos();
                let pr = rad * 0.34;
                let p_base = [cx + ca * pr * 0.25, y + 0.008, cz + sa * pr * 0.25];
                let p_tip = [cx + ca * pr, y + 0.055, cz + sa * pr];
                let side_w = pr * 0.42;
                let p_l = [p_base[0] - sa * side_w + ca * pr * 0.45, y + 0.042, p_base[2] + ca * side_w + sa * pr * 0.45];
                let p_r = [p_base[0] + sa * side_w + ca * pr * 0.45, y + 0.042, p_base[2] - ca * side_w + sa * pr * 0.45];
                let pn = norm3([-ca * 0.4, 0.85, -sa * 0.4]);
                let pcol = [0.96, 0.78, 0.84];
                let pre = [0.55, 0.08];
                let i0 = self.push_vert(Vertex3d { pos: p_base, normal: pn, uv: [0.5, 0.0], color: [0.98, 0.88, 0.75], tex_idx: 6.0, rough_emissive: pre, mat_kind: 0.0 });
                let i1 = self.push_vert(Vertex3d { pos: p_l, normal: pn, uv: [0.0, 0.6], color: pcol, tex_idx: 6.0, rough_emissive: pre, mat_kind: 0.0 });
                let i2 = self.push_vert(Vertex3d { pos: p_tip, normal: pn, uv: [0.5, 1.0], color: pcol, tex_idx: 6.0, rough_emissive: pre, mat_kind: 0.0 });
                let i3 = self.push_vert(Vertex3d { pos: p_r, normal: pn, uv: [1.0, 0.6], color: pcol, tex_idx: 6.0, rough_emissive: pre, mat_kind: 0.0 });
                self.push_tri(i0, i1, i2);
                self.push_tri(i0, i2, i3);
            }
        }
    }
}

pub fn build_world_assets() -> SceneAssets {
    let mut world = MeshData::default();

    // 1. Continuous Shore Terrain, Pebble Lakebed & Distant Opposite Hills
    let nx = 84usize;
    let nz = 70usize;
    let x_min = -25.0f32;
    let x_max = 32.0f32;
    let z_min = -48.0f32;
    let z_max = 11.5f32;

    let base_v = world.vertices.len() as u32;
    for iz in 0..=nz {
        let tz = iz as f32 / nz as f32;
        let z = lerp(z_min, z_max, tz);
        for ix in 0..=nx {
            let tx = ix as f32 / nx as f32;
            let x = lerp(x_min, x_max, tx);
            let y = terrain_height(x, z);
            let n = terrain_normal(x, z);
            let patch = fbm2(x * 0.45 + 9.2, z * 0.45 - 3.7, 3);

            // Organic vertex albedo transition: mossy forest -> grass -> footpath -> wet gravel shore -> lakebed
            let foot_d = (((x + 2.5).powi(2) * 0.55) + ((z - 1.1) * 0.4 + (x + 2.5) * 0.35).powi(2)).sqrt();
            let path_m = 1.0 - smoothstep(0.45, 1.25, foot_d);

            let wet_shore = smoothstep(0.24, -0.04, y);
            let underwater = smoothstep(-0.04, -0.55, y);

            let grass = [0.24 + patch * 0.14, 0.36 + patch * 0.16, 0.18 + patch * 0.08];
            let path_col = [0.40, 0.31, 0.22];
            let dry_col = [
                lerp(grass[0], path_col[0], path_m * 0.8),
                lerp(grass[1], path_col[1], path_m * 0.8),
                lerp(grass[2], path_col[2], path_m * 0.8),
            ];
            let wet_bank = [0.20, 0.17, 0.14];
            let deep_bed = [0.10, 0.13, 0.15];

            let col = [
                lerp(lerp(dry_col[0], wet_bank[0], wet_shore), deep_bed[0], underwater),
                lerp(lerp(dry_col[1], wet_bank[1], wet_shore), deep_bed[1], underwater),
                lerp(lerp(dry_col[2], wet_bank[2], wet_shore), deep_bed[2], underwater),
            ];
            let rough = lerp(0.92, 0.32, wet_shore * (1.0 - underwater));
            let tex_idx = 2.0;
            world.push_vert(Vertex3d {
                pos: [x, y, z],
                normal: n,
                uv: [x * 0.42, z * 0.42],
                color: col,
                tex_idx,
                rough_emissive: [rough, 0.0],
                mat_kind: 0.0,
            });
        }
    }
    let stride = (nx + 1) as u32;
    for iz in 0..nz as u32 {
        for ix in 0..nx as u32 {
            let a = base_v + iz * stride + ix;
            let b = a + 1;
            let c = a + stride;
            let d = c + 1;
            world.push_tri(a, c, b);
            world.push_tri(b, c, d);
        }
    }

    // 2. Three Distant Mountain Ridge Silhouettes (atmospheric parallax horizon)
    for (ring_idx, (mz, base_h, amp, col)) in [
        (-58.0f32, 0.6f32, 5.2f32, [0.22, 0.24, 0.32]),
        (-86.0f32, 1.4f32, 8.8f32, [0.30, 0.30, 0.42]),
        (-120.0f32, 2.4f32, 12.5f32, [0.38, 0.36, 0.50]),
    ]
    .iter()
    .enumerate()
    {
        let segs = 48usize;
        let mx0 = -55.0f32;
        let mx1 = 68.0f32;
        let r_start = world.vertices.len() as u32;
        for i in 0..=segs {
            let t = i as f32 / segs as f32;
            let x = lerp(mx0, mx1, t);
            // Dip gracefully along open bay center (`x = -2..+10`) so far valley & horizon glow shine cleanly
            let bay_gap = 1.0 - 0.62 * (-(x - 2.6).powi(2) / 85.0).exp();
            let ridge = fbm2(x * 0.045 + ring_idx as f32 * 4.3, ring_idx as f32 * 2.1, 4);
            let peak_y = base_h + amp * ridge * bay_gap;
            let mn = norm3([0.0, 0.55, 0.85]);
            world.push_vert(Vertex3d {
                pos: [x, -1.0, *mz],
                normal: mn,
                uv: [x * 0.05, 0.0],
                color: [col[0] * 0.8, col[1] * 0.8, col[2] * 0.8],
                tex_idx: 2.0,
                rough_emissive: [0.96, 0.0],
                mat_kind: 0.0,
            });
            world.push_vert(Vertex3d {
                pos: [x, peak_y, *mz],
                normal: mn,
                uv: [x * 0.05, 1.0],
                color: *col,
                tex_idx: 2.0,
                rough_emissive: [0.96, 0.0],
                mat_kind: 0.0,
            });
        }
        for i in 0..segs as u32 {
            let p = r_start + i * 2;
            world.push_tri(p, p + 1, p + 3);
            world.push_tri(p, p + 3, p + 2);
        }
    }

    // 3. Detailed 3D Log Cabin + Chimney + Porch + Logs + Windows
    let cab_cx = -4.25f32;
    let cab_cz = -0.85f32;
    let cab_rot_y = 0.30f32;
    let cab_base_y = terrain_height(cab_cx, cab_cz) + 0.04;
    let cab_m = mat4_from_trs([cab_cx, cab_base_y, cab_cz], [0.0, cab_rot_y, 0.0], [1.0, 1.0, 1.0]);
    let to_w = |lx: f32, ly: f32, lz: f32| -> [f32; 3] {
        let v = mat4_mul_vec4(&cab_m, [lx, ly, lz, 1.0]);
        [v[0], v[1], v[2]]
    };

    // Cobblestone foundation base sunk deeply into terrain (natural smaller river stones)
    world.add_box(to_w(0.0, 0.0, 0.0), [0.0, cab_rot_y, 0.0], [3.85, 0.95, 3.05], [0.56, 0.52, 0.48], 3.0, 1.55, 0.92, 0.0, 0.0);
    // Wooden cabin plank walls core (darkened behind log courses to prevent gaps)
    world.add_box(to_w(-0.35, 1.28, 0.0), [0.0, cab_rot_y, 0.0], [2.95, 1.72, 2.75], [0.42, 0.28, 0.19], 0.0, 0.7, 0.82, 0.0, 0.0);

    // 8 stacked interlocking cedar logs per cabin perimeter wall (+ corner overhangs!)
    let log_col = [0.68, 0.48, 0.34];
    for course in 0..8 {
        let ly = 0.50 + course as f32 * 0.205;
        let r = 0.115;
        // Front (+X = 1.12) & Back (-X = -1.82) logs running Z (-1.58..+1.58)
        world.add_cyl(to_w(1.12, ly, -1.56), to_w(1.12, ly, 1.56), r, r, 8, log_col, 0.0, 0.82, 0.0, 0.0);
        world.add_cyl(to_w(-1.82, ly, -1.56), to_w(-1.82, ly, 1.56), r, r, 8, log_col, 0.0, 0.82, 0.0, 0.0);
        // Side Z (-1.38 & +1.38) logs running X (-2.00..+1.30) offset by half course
        let sy = ly + 0.095;
        world.add_cyl(to_w(-2.00, sy, 1.38), to_w(1.30, sy, 1.38), r, r, 8, log_col, 0.0, 0.82, 0.0, 0.0);
        world.add_cyl(to_w(-2.00, sy, -1.38), to_w(1.30, sy, -1.38), r, r, 8, log_col, 0.0, 0.82, 0.0, 0.0);
    }

    // Covered Front Porch Deck (+X from cabin wall) + Steps + Posts + Railings
    world.add_box(to_w(1.70, 0.40, 0.0), [0.0, cab_rot_y, 0.0], [1.28, 0.14, 3.04], [0.64, 0.46, 0.30], 4.0, 0.85, 0.72, 0.0, 0.0);
    world.add_box(to_w(1.70, 0.12, 0.0), [0.0, cab_rot_y, 0.0], [1.20, 0.48, 2.94], [0.30, 0.20, 0.14], 0.0, 1.0, 0.90, 0.0, 0.0);
    // Porch steps leading to footpath
    world.add_box(to_w(2.44, 0.24, 0.18), [0.0, cab_rot_y, 0.0], [0.34, 0.12, 0.85], [0.60, 0.44, 0.28], 4.0, 0.9, 0.78, 0.0, 0.0);
    world.add_box(to_w(2.62, 0.12, 0.18), [0.0, cab_rot_y, 0.0], [0.34, 0.12, 0.85], [0.56, 0.40, 0.25], 4.0, 0.9, 0.78, 0.0, 0.0);
    // Vertical Porch Timber Posts
    for pz in [-1.42f32, -0.45, 0.78, 1.42] {
        world.add_cyl(to_w(2.26, 0.42, pz), to_w(2.26, 2.15, pz), 0.055, 0.05, 7, [0.55, 0.38, 0.24], 0.0, 0.80, 0.0, 0.0);
    }
    // Porch handrails & spindles (skip gap around stairs z in -0.22..0.60)
    for (za, zb) in [(-1.42f32, -0.45f32), (-0.45, -0.25), (0.62, 1.42)] {
        let len = (zb - za).abs();
        let zmid = (za + zb) * 0.5;
        world.add_box(to_w(2.26, 1.02, zmid), [0.0, cab_rot_y, 0.0], [0.07, 0.055, len], [0.60, 0.42, 0.28], 0.0, 0.8, 0.78, 0.0, 0.0);
        let steps_n = (len / 0.16).floor().max(1.0) as i32;
        for s in 0..steps_n {
            let sz = za + (s as f32 + 0.5) * (len / steps_n as f32);
            world.add_cyl(to_w(2.26, 0.46, sz), to_w(2.26, 1.00, sz), 0.018, 0.018, 5, [0.54, 0.36, 0.24], 0.0, 0.82, 0.0, 0.0);
        }
    }

    // Sloped Gable Roof (Main Cabin + Extended Porch Eave!) & Cedar Shingles
    let roof_col = [0.62, 0.50, 0.42];
    world.add_box(to_w(-0.35, 2.66, 0.88), [0.52, cab_rot_y, 0.0], [3.50, 0.14, 2.15], roof_col, 1.0, 0.68, 0.86, 0.0, 0.0);
    world.add_box(to_w(-0.35, 2.66, -0.88), [-0.52, cab_rot_y, 0.0], [3.50, 0.14, 2.15], roof_col, 1.0, 0.68, 0.86, 0.0, 0.0);
    // Porch slanted awning roof extending out over front deck
    world.add_box(to_w(1.75, 2.12, 0.0), [0.0, cab_rot_y, -0.26], [1.45, 0.12, 3.35], roof_col, 1.0, 0.68, 0.86, 0.0, 0.0);
    // Stacked gable triangle fill (+Z & -Z log gable peak, zero boxy overhang)
    for g in 0..4 {
        let gy = 2.18 + g as f32 * 0.18;
        let gw = 2.45 - g as f32 * 0.56;
        world.add_box(to_w(-0.35, gy, 0.0), [0.0, cab_rot_y, 0.0], [2.72, 0.18, gw], [0.54, 0.37, 0.24], 0.0, 0.85, 0.84, 0.0, 0.0);
    }

    // Tall River-Stone Fireplace Chimney rising on right slope
    world.add_box(to_w(0.42, 2.25, -1.18), [0.0, cab_rot_y, 0.0], [0.56, 3.25, 0.56], [0.62, 0.58, 0.54], 3.0, 1.55, 0.92, 0.0, 0.0);
    world.add_box(to_w(0.42, 3.88, -1.18), [0.0, cab_rot_y, 0.0], [0.66, 0.12, 0.66], [0.52, 0.49, 0.46], 3.0, 1.55, 0.90, 0.0, 0.0);
    let chimney_tip = to_w(0.42, 3.98, -1.18);

    // Glowing Cabin Multi-Pane Windows + Porch Wall Sconce (`mat_kind = 1.0`, offset cleanly outside logs!)
    let win_col = [1.0, 0.76, 0.36];
    let frame_col = [0.36, 0.22, 0.14];
    // Side (+Z) twin windows facing foreground campfire/shore (protruding past z=1.495 log crown)
    for wx in [-0.95f32, -0.05] {
        world.add_box(to_w(wx, 1.38, 1.52), [0.0, cab_rot_y, 0.0], [0.54, 0.60, 0.06], frame_col, 0.0, 1.0, 0.72, 0.0, 0.0);
        world.add_box(to_w(wx, 1.38, 1.545), [0.0, cab_rot_y, 0.0], [0.42, 0.48, 0.04], win_col, 6.0, 1.0, 0.15, 0.95, 1.0);
        // Cross window mullions cleanly in front of glass
        world.add_box(to_w(wx, 1.38, 1.568), [0.0, cab_rot_y, 0.0], [0.032, 0.48, 0.025], frame_col, 0.0, 1.0, 0.72, 0.0, 0.0);
        world.add_box(to_w(wx, 1.38, 1.568), [0.0, cab_rot_y, 0.0], [0.42, 0.032, 0.025], frame_col, 0.0, 1.0, 0.72, 0.0, 0.0);
    }
    // Attic loft gable window (+Z)
    world.add_box(to_w(-0.35, 2.38, 0.98), [0.0, cab_rot_y, 0.0], [0.38, 0.42, 0.06], frame_col, 0.0, 1.0, 0.72, 0.0, 0.0);
    world.add_box(to_w(-0.35, 2.38, 1.00), [0.0, cab_rot_y, 0.0], [0.28, 0.32, 0.04], win_col, 6.0, 1.0, 0.15, 0.92, 1.0);
    // Front Porch windows & wooden door + porch sconce (+X wall, cleanly ahead of x=1.235 log crown -> x=1.255!)
    for wz in [-0.72f32, 0.76] {
        world.add_box(to_w(1.245, 1.38, wz), [0.0, cab_rot_y, 0.0], [0.06, 0.58, 0.54], frame_col, 0.0, 1.0, 0.72, 0.0, 0.0);
        world.add_box(to_w(1.265, 1.38, wz), [0.0, cab_rot_y, 0.0], [0.04, 0.46, 0.42], win_col, 6.0, 1.0, 0.15, 0.95, 1.0);
        world.add_box(to_w(1.285, 1.38, wz), [0.0, cab_rot_y, 0.0], [0.025, 0.46, 0.032], frame_col, 0.0, 1.0, 0.72, 0.0, 0.0);
        world.add_box(to_w(1.285, 1.38, wz), [0.0, cab_rot_y, 0.0], [0.025, 0.032, 0.42], frame_col, 0.0, 1.0, 0.72, 0.0, 0.0);
    }
    // Cabin door & diamond glow pane
    world.add_box(to_w(1.245, 1.12, 0.05), [0.0, cab_rot_y, 0.0], [0.06, 1.32, 0.58], [0.46, 0.28, 0.16], 0.0, 1.0, 0.72, 0.0, 0.0);
    world.add_box(to_w(1.275, 1.42, 0.05), [0.785, cab_rot_y, 0.0], [0.04, 0.16, 0.16], win_col, 6.0, 1.0, 0.15, 0.92, 1.0);
    // Porch warm wall sconce
    world.add_rock_or_blob(to_w(1.34, 1.56, 0.42), [0.06, 0.08, 0.06], 1.1, 0.0, [1.0, 0.80, 0.42], 6.0, 0.15, 1.0);

    // Stacked cordwood firewood neatly tucked along left (+Z) log cabin base
    for row in 0..4 {
        let count = 6 - row;
        for c in 0..count {
            let lx = -1.35 + (c as f32 + row as f32 * 0.48) * 0.17;
            let ly = 0.52 + row as f32 * 0.13;
            let lz = 1.66 + (hash21(c as f32, row as f32) - 0.5) * 0.03;
            world.add_cyl(
                to_w(lx, ly, lz - 0.18),
                to_w(lx, ly, lz + 0.18),
                0.072,
                0.068,
                6,
                [0.54, 0.36, 0.22],
                0.0,
                0.86,
                0.0,
                0.0,
            );
        }
    }

    // Split-Rail Cedar Fence & Log Bench on Left Forest Clearing
    let fence_pts = [[-7.2f32, 0.8f32], [-6.1, 2.0], [-4.9, 3.2]];
    for i in 0..fence_pts.len() {
        let [fx, fz] = fence_pts[i];
        let fy = terrain_height(fx, fz);
        world.add_cyl([fx, fy - 0.15, fz], [fx, fy + 0.88, fz], 0.055, 0.048, 6, [0.46, 0.34, 0.24], 0.0, 0.88, 0.0, 0.0);
        if i + 1 < fence_pts.len() {
            let [nx, nz] = fence_pts[i + 1];
            let ny = terrain_height(nx, nz);
            for ry in [0.36f32, 0.68] {
                world.add_cyl([fx, fy + ry, fz], [nx, ny + ry, nz], 0.038, 0.038, 5, [0.50, 0.38, 0.26], 0.0, 0.86, 0.0, 0.0);
            }
        }
    }
    let bench_x = -4.85f32;
    let bench_z = 2.65f32;
    let bench_y = terrain_height(bench_x, bench_z);
    world.add_box([bench_x, bench_y + 0.34, bench_z], [0.0, 0.35, 0.0], [1.05, 0.07, 0.34], [0.56, 0.39, 0.25], 4.0, 1.0, 0.82, 0.0, 0.0);
    world.add_cyl([bench_x - 0.34, bench_y - 0.05, bench_z + 0.10], [bench_x - 0.34, bench_y + 0.32, bench_z + 0.10], 0.06, 0.06, 6, [0.42, 0.28, 0.18], 0.0, 0.88, 0.0, 0.0);
    world.add_cyl([bench_x + 0.34, bench_y - 0.05, bench_z - 0.10], [bench_x + 0.34, bench_y + 0.32, bench_z - 0.10], 0.06, 0.06, 6, [0.42, 0.28, 0.18], 0.0, 0.88, 0.0, 0.0);

    // 4. Campfire Stone Ring & Charred Ember Logs (`x = -2.75, z = 2.85`)
    let fx = -2.75f32;
    let fz = 2.85f32;
    let fy = terrain_height(fx, fz);
    let campfire_pos = [fx, fy + 0.26, fz];
    for s in 0..13 {
        let a = (s as f32 / 13.0) * TAU;
        let (sa, ca) = a.sin_cos();
        let rx = fx + ca * 0.66;
        let rz = fz + sa * 0.62;
        let ry = terrain_height(rx, rz);
        let rs = 0.12 + hash21(s as f32, 3.9) * 0.07;
        // Organic granite stone grain (`tex_idx = 2.0`), NOT tiled masonry grid
        world.add_rock_or_blob([rx, ry + rs * 0.35, rz], [rs * 1.25, rs * 0.72, rs * 1.15], s as f32 * 4.1, 0.38, [0.54, 0.51, 0.48], 2.0, 0.88, 0.0);
    }
    // Ash bed & 5 crossed glowing firewood logs (`mat_kind = 5.0`)
    world.add_cyl([fx, fy - 0.02, fz], [fx, fy + 0.04, fz], 0.50, 0.46, 12, [0.22, 0.16, 0.12], 2.0, 0.95, 0.45, 5.0);
    for l in 0..5 {
        let a = (l as f32 / 5.0) * TAU + 0.3;
        let (sa, ca) = a.sin_cos();
        world.add_cyl(
            [fx + ca * 0.42, fy + 0.06, fz + sa * 0.42],
            [fx - ca * 0.14, fy + 0.32, fz - sa * 0.14],
            0.055,
            0.042,
            6,
            [0.32, 0.16, 0.10],
            0.0,
            0.85,
            0.85,
            5.0,
        );
    }

    // 5. Diagonal Wooden Dock + Individual Planks + Lantern + Adirondack Chairs + Rods + Dog
    let dock_x0 = -1.30f32;
    let dock_z0 = 2.15f32;
    let dock_len = 4.30f32;
    let dock_w = 1.68f32;
    let dock_yaw = -0.22f32; // Angles slightly forward toward camera-right
    let dock_y = 0.40f32;
    let dock_m = mat4_from_trs([dock_x0, dock_y, dock_z0], [0.0, dock_yaw, 0.0], [1.0, 1.0, 1.0]);
    let to_dock = |dx: f32, dy: f32, dz: f32| -> [f32; 3] {
        let v = mat4_mul_vec4(&dock_m, [dx, dy, dz, 1.0]);
        [v[0], v[1], v[2]]
    };

    // Twin longitudinal stringers + 26 separated planks (real sunlight/shadow cracks between boards!)
    for sz in [-0.66f32, 0.66] {
        world.add_box(to_dock(dock_len * 0.5, -0.09, sz), [0.0, dock_yaw, 0.0], [dock_len - 0.1, 0.12, 0.12], [0.46, 0.32, 0.22], 0.0, 0.9, 0.82, 0.0, 0.0);
    }
    let plank_count = 24usize;
    let step_x = dock_len / plank_count as f32;
    for i in 0..plank_count {
        let px = (i as f32 + 0.5) * step_x;
        let tint = 0.88 + (hash21(i as f32, 6.2) - 0.5) * 0.18;
        world.add_box(
            to_dock(px, 0.0, 0.0),
            [0.0, dock_yaw, 0.0],
            [step_x - 0.022, 0.06, dock_w],
            [0.64 * tint, 0.48 * tint, 0.34 * tint],
            4.0,
            0.85,
            0.74,
            0.0,
            0.0,
        );
    }
    // 8 weathered cylindrical dock pilings driven into the lakebed
    for px in [0.15f32, 1.55, 2.95, 4.18] {
        for pz in [-0.80f32, 0.80] {
            let p_bot = to_dock(px, -1.75, pz);
            let p_top = to_dock(px, 0.24, pz);
            world.add_cyl(p_bot, p_top, 0.095, 0.088, 8, [0.44, 0.32, 0.23], 0.0, 0.84, 0.0, 0.0);
        }
    }

    // Hanging Dock Lantern Post at head of pier (`dx = 0.72, dz = -0.82`)
    let lan_post_base = to_dock(0.72, -0.15, -0.82);
    let lan_post_top = to_dock(0.72, 1.58, -0.82);
    world.add_cyl(lan_post_base, lan_post_top, 0.068, 0.062, 7, [0.48, 0.34, 0.22], 0.0, 0.82, 0.0, 0.0);
    let arm_tip = to_dock(0.72, 1.52, -0.44);
    world.add_cyl(to_dock(0.72, 1.52, -0.84), arm_tip, 0.042, 0.038, 6, [0.48, 0.34, 0.22], 0.0, 0.82, 0.0, 0.0);
    // Diagonal timber brace
    world.add_cyl(to_dock(0.72, 1.24, -0.82), to_dock(0.72, 1.52, -0.58), 0.025, 0.025, 5, [0.44, 0.30, 0.20], 0.0, 0.82, 0.0, 0.0);
    // Brass chain + Hanging Lantern cap/base/glowing glass (`mat_kind = 2.0`)
    let lan_center = to_dock(0.72, 1.26, -0.44);
    world.add_cyl(arm_tip, [lan_center[0], lan_center[1] + 0.14, lan_center[2]], 0.008, 0.008, 4, [0.22, 0.20, 0.18], 0.0, 0.4, 0.0, 0.0);
    world.add_cyl([lan_center[0], lan_center[1] + 0.10, lan_center[2]], [lan_center[0], lan_center[1] + 0.16, lan_center[2]], 0.11, 0.04, 8, [0.34, 0.28, 0.18], 0.0, 0.35, 0.0, 0.0);
    world.add_cyl([lan_center[0], lan_center[1] - 0.10, lan_center[2]], [lan_center[0], lan_center[1] + 0.10, lan_center[2]], 0.075, 0.088, 8, [1.0, 0.78, 0.34], 6.0, 0.12, 1.0, 2.0);
    world.add_cyl([lan_center[0], lan_center[1] - 0.14, lan_center[2]], [lan_center[0], lan_center[1] - 0.10, lan_center[2]], 0.085, 0.095, 8, [0.34, 0.28, 0.18], 0.0, 0.35, 0.0, 0.0);

    // Two Slanted 3D Adirondack Wooden Chairs on Dock (`dx = 1.65 & 2.38`, facing bay `-Z/+X`)
    for (ci, cx_loc) in [1.62f32, 2.36f32].iter().enumerate() {
        let chair_yaw = dock_yaw + 0.38;
        let cc = to_dock(*cx_loc, 0.03, -0.15);
        // Slanted seat slats + reclined backrest + wide armrests + legs
        let cm = mat4_from_trs(cc, [0.0, chair_yaw, 0.0], [1.0, 1.0, 1.0]);
        let tc = |lx: f32, ly: f32, lz: f32| -> [f32; 3] {
            let v = mat4_mul_vec4(&cm, [lx, ly, lz, 1.0]);
            [v[0], v[1], v[2]]
        };
        let cwood = [0.60, 0.40, 0.25];
        world.add_box(tc(0.0, 0.26, 0.0), [0.22, chair_yaw, 0.0], [0.56, 0.05, 0.52], cwood, 4.0, 1.4, 0.76, 0.0, 0.0);
        world.add_box(tc(0.0, 0.56, 0.25), [-0.36, chair_yaw, 0.0], [0.54, 0.62, 0.05], cwood, 4.0, 1.4, 0.76, 0.0, 0.0);
        for sx in [-0.28f32, 0.28] {
            world.add_box(tc(sx, 0.44, -0.02), [0.06, chair_yaw, 0.0], [0.11, 0.04, 0.64], cwood, 4.0, 1.4, 0.76, 0.0, 0.0);
            world.add_box(tc(sx, 0.21, -0.22), [0.0, chair_yaw, 0.0], [0.06, 0.42, 0.06], cwood, 0.0, 1.0, 0.80, 0.0, 0.0);
            world.add_box(tc(sx, 0.17, 0.22), [-0.30, chair_yaw, 0.0], [0.06, 0.34, 0.06], cwood, 0.0, 1.0, 0.80, 0.0, 0.0);
        }
        if ci == 1 {
            // Cozy folded rust-plaid throw blanket over chair #2 backrest
            world.add_box(tc(-0.08, 0.58, 0.24), [-0.36, chair_yaw, 0.0], [0.34, 0.48, 0.075], [0.64, 0.24, 0.18], 6.0, 1.6, 0.92, 0.0, 0.0);
        }
        // Angled Fishing Rod leaning out over the tranquil bay water
        let r0 = to_dock(*cx_loc + 0.26, 0.06, -0.45);
        let r1 = to_dock(*cx_loc + 0.78, 1.18, -1.65);
        world.add_cyl(r0, r1, 0.015, 0.004, 5, [0.38, 0.28, 0.20], 0.0, 0.45, 0.0, 0.0);
        // Thin fishing line dipping cleanly down onto lake surface (`y = 0.0`)
        world.add_cyl(r1, [r1[0] + 0.08, -0.02, r1[2] - 0.12], 0.0025, 0.0025, 3, [0.85, 0.88, 0.92], 0.0, 0.3, 0.0, 0.0);
        // Tiny red-white floating bobber on water
        world.add_rock_or_blob([r1[0] + 0.08, 0.012, r1[2] - 0.12], [0.032, 0.028, 0.032], 2.0, 0.0, [0.92, 0.26, 0.18], 6.0, 0.35, 0.0);
    }

    // Woven Dock Mat + Sculpted 3D Sleeping Golden Retriever near pier end (`dx = 3.55, dz = 0.08`)
    let dog_pos = to_dock(3.55, 0.055, 0.08);
    world.add_box(to_dock(3.55, 0.038, 0.08), [0.0, dock_yaw - 0.08, 0.0], [1.05, 0.022, 0.82], [0.76, 0.64, 0.48], 6.0, 1.5, 0.94, 0.0, 0.0);
    // Multi-segment smooth warm golden fur coat (`tex_idx = 2.0`, clear dog anatomy!)
    let dog_col = [0.98, 0.75, 0.38];
    let dog_dark = [0.76, 0.50, 0.22];
    world.add_rock_or_blob([dog_pos[0], dog_pos[1] + 0.11, dog_pos[2]], [0.27, 0.135, 0.20], 1.4, 0.03, dog_col, 2.0, 0.88, 6.0);
    world.add_rock_or_blob([dog_pos[0] + 0.19, dog_pos[1] + 0.095, dog_pos[2] - 0.07], [0.15, 0.11, 0.13], 2.2, 0.03, dog_col, 2.0, 0.88, 6.0);
    // Curled tail hugging hindquarter
    world.add_cyl([dog_pos[0] + 0.22, dog_pos[1] + 0.08, dog_pos[2] - 0.14], [dog_pos[0] + 0.32, dog_pos[1] + 0.07, dog_pos[2] + 0.08], 0.045, 0.025, 6, dog_dark, 2.0, 0.88, 0.0, 0.0);
    // Raised resting golden retriever head + snout + black nose tip + floppy ear + front paws
    world.add_rock_or_blob([dog_pos[0] - 0.24, dog_pos[1] + 0.13, dog_pos[2] + 0.05], [0.135, 0.125, 0.12], 3.1, 0.03, dog_col, 2.0, 0.85, 0.0);
    world.add_rock_or_blob([dog_pos[0] - 0.34, dog_pos[1] + 0.10, dog_pos[2] + 0.12], [0.095, 0.068, 0.072], 3.8, 0.02, [0.92, 0.68, 0.34], 2.0, 0.85, 0.0);
    world.add_rock_or_blob([dog_pos[0] - 0.42, dog_pos[1] + 0.105, dog_pos[2] + 0.16], [0.028, 0.024, 0.026], 1.0, 0.0, [0.12, 0.10, 0.10], 2.0, 0.35, 0.0);
    world.add_rock_or_blob([dog_pos[0] - 0.19, dog_pos[1] + 0.11, dog_pos[2] + 0.16], [0.068, 0.095, 0.038], 4.2, 0.03, dog_dark, 2.0, 0.90, 0.0);
    world.add_rock_or_blob([dog_pos[0] - 0.32, dog_pos[1] + 0.042, dog_pos[2] - 0.03], [0.11, 0.042, 0.055], 4.8, 0.02, dog_col, 2.0, 0.88, 0.0);
    world.add_rock_or_blob([dog_pos[0] + 0.22, dog_pos[1] + 0.048, dog_pos[2] + 0.11], [0.13, 0.045, 0.058], 5.1, 0.02, dog_col, 2.0, 0.88, 0.0);

    // 6. Submerged Shoreline Pebbles, Mossy Granite Boulders, Cattails & Water Lilies
    let pebble_colors = [
        [0.48, 0.46, 0.42],
        [0.58, 0.48, 0.38],
        [0.40, 0.44, 0.46],
        [0.52, 0.52, 0.49],
        [0.46, 0.40, 0.34],
    ];
    for i in 0..56 {
        let fi = i as f32;
        let px = -1.65 + hash21(fi * 2.1, 4.7) * 3.10;
        let pz = 3.25 + hash21(fi * 3.7, 9.3) * 3.65;
        let ty = terrain_height(px, pz);
        if ty < 0.08 && ty > -0.78 {
            let pr = 0.065 + hash21(fi, 5.5) * 0.105;
            let pcol = pebble_colors[i % pebble_colors.len()];
            world.add_rock_or_blob([px, ty + pr * 0.22, pz], [pr * 1.25, pr * 0.46, pr * 1.05], fi * 1.7, 0.22, pcol, 2.0, 0.40, 0.0);
        }
    }
    // Larger mossy granite shoreline boulders (`tex_idx = 2.0` -> organic stone/moss speckle, NO brick pattern!)
    for (bx, bz, s, tint) in [
        (-1.45f32, 3.35f32, 0.36f32, [0.46, 0.48, 0.42]),
        (-1.12, 4.95, 0.44, [0.44, 0.49, 0.40]),
        (-0.35, 5.85, 0.56, [0.42, 0.48, 0.39]),
        (-2.25, 5.20, 0.48, [0.46, 0.50, 0.42]),
        (-1.72, 1.35, 0.30, [0.50, 0.49, 0.44]),
        (-1.15, -1.55, 0.38, [0.48, 0.50, 0.46]),
    ] {
        let by = terrain_height(bx, bz);
        world.add_rock_or_blob([bx, by + s * 0.32, bz], [s * 1.35, s * 0.72, s * 1.15], bx * 3.1 + bz, 0.35, tint, 2.0, 0.85, 0.0);
    }

    // Cattails framing bottom-left shoreline reeds
    for (cx, cz, seed) in [
        (-1.95f32, 5.65f32, 1.0f32),
        (-1.45, 6.15, 2.0),
        (-0.82, 5.55, 3.0),
        (-2.45, 4.45, 4.0),
        (-1.60, 4.10, 5.0),
    ] {
        world.add_cattail_clump(cx, cz, seed);
    }

    // Two Floating Lily Pad & Lotus Clusters placed visibly by dock & foreground right bay
    for (lx, lz, r, a, flower) in [
        (-0.25f32, 0.55f32, 0.24f32, 0.4f32, true),
        (0.28, 0.72, 0.19, 1.8, false),
        (0.05, 0.18, 0.21, 2.9, false),
        (-0.55, 0.92, 0.17, 4.2, true),
        (2.75, 5.15, 0.26, 0.9, true),
        (3.25, 5.38, 0.22, 2.4, true),
        (2.38, 5.42, 0.19, 4.0, false),
        (3.05, 4.78, 0.20, 5.2, false),
    ] {
        world.add_lily_pad(lx, lz, r, a, flower);
    }

    // 7. Layered Evergreen Pine Forest (Deep Left Woods + Framing Pines + Far Bay Peninsulas)
    let hero_pines = [
        (-6.2f32, 4.4f32, 7.6f32, 1.2f32),
        (-7.4, 1.8, 8.2, 2.5),
        (-6.8, -2.5, 8.6, 3.8),
        (-5.2, -5.8, 7.8, 4.1),
        (-2.6, -4.6, 6.9, 5.4),
        (-8.6, -5.2, 8.4, 6.7),
        (-3.2, -9.2, 6.4, 7.2),
        (-9.8, 0.5, 7.8, 8.1),
        (-10.5, 3.8, 7.2, 9.4),
        (-11.8, -3.2, 8.0, 10.6),
        (-13.4, -7.8, 7.6, 11.2),
        (-9.4, -10.8, 6.8, 12.7),
    ];
    for &(tx, tz, th, ts) in &hero_pines {
        world.add_pine_tree(tx, tz, th, ts, true);
    }
    // Far opposite shore & right peninsula forest treeline respecting open center-right bay!
    for i in 0..120 {
        let fi = i as f32;
        let rx = lerp(-20.0, 29.0, fi / 119.0) + (hash21(fi, 2.1) - 0.5) * 0.9;
        let open_bay = (-(rx - 2.6).powi(2) / 38.0).exp();
        let right_peninsula = smoothstep(8.5, 16.5, rx) * 14.5;
        let bay_edge_z = -18.5 - 3.6 * (rx * 0.16 - 0.3).sin() - open_bay * 26.0 + right_peninsula;
        let rz = bay_edge_z - 1.2 - hash21(fi, 7.3) * 14.0;
        if terrain_height(rx, rz) > 0.22 {
            let h = 3.2 + hash21(fi, 9.7) * 3.4;
            world.add_pine_tree(rx, rz, h, fi * 1.9 + 11.0, false);
        }
    }

    // 8. Separate Dynamic Rowboat Mesh + Mooring Rope
    let boat_origin = [1.22f32, 0.088f32, 4.52f32];
    let boat = build_rowboat_mesh();
    // Static slack mooring rope from boat bow toward center-left dock piling
    let piling_rope = to_dock(1.55, 0.14, 0.80);
    let boat_init_m = mat4_from_trs(boat_origin, [0.0, -0.32, 0.0], [1.0, 1.0, 1.0]);
    let bow_v = mat4_mul_vec4(&boat_init_m, [-1.22, 0.33, 0.0, 1.0]);
    let boat_bow = [bow_v[0], bow_v[1], bow_v[2]];
    let rope_mid = [
        lerp(piling_rope[0], boat_bow[0], 0.5),
        lerp(piling_rope[1], boat_bow[1], 0.5) - 0.11,
        lerp(piling_rope[2], boat_bow[2], 0.5),
    ];
    world.add_cyl(piling_rope, rope_mid, 0.015, 0.015, 4, [0.58, 0.48, 0.34], 6.0, 0.9, 0.0, 0.0);
    world.add_cyl(rope_mid, boat_bow, 0.015, 0.015, 4, [0.58, 0.48, 0.34], 6.0, 0.9, 0.0, 0.0);

    // 8b. Distant Shoreline Lamp Post on far curved grass point overlooking bay
    let sp_x = 0.55f32;
    let sp_z = -17.2f32;
    let sp_y = terrain_height(sp_x, sp_z);
    // Stone plinth & dark wrought-iron tapered column + decorative bracket + glowing lantern housing
    world.add_box([sp_x, sp_y + 0.06, sp_z], [0.0, 0.3, 0.0], [0.34, 0.32, 0.34], [0.46, 0.44, 0.42], 3.0, 1.4, 0.90, 0.0, 0.0);
    world.add_cyl([sp_x, sp_y + 0.18, sp_z], [sp_x, sp_y + 2.28, sp_z], 0.065, 0.044, 8, [0.20, 0.21, 0.24], 0.0, 0.42, 0.0, 0.0);
    world.add_cyl([sp_x, sp_y + 2.24, sp_z], [sp_x + 0.38, sp_y + 2.24, sp_z + 0.16], 0.036, 0.030, 6, [0.20, 0.21, 0.24], 0.0, 0.42, 0.0, 0.0);
    world.add_cyl([sp_x, sp_y + 1.88, sp_z], [sp_x + 0.24, sp_y + 2.24, sp_z + 0.10], 0.024, 0.022, 5, [0.20, 0.21, 0.24], 0.0, 0.42, 0.0, 0.0);
    let shore_lantern_pos = [sp_x + 0.38, sp_y + 1.98, sp_z + 0.16];
    world.add_cyl([shore_lantern_pos[0], shore_lantern_pos[1] + 0.14, shore_lantern_pos[2]], [shore_lantern_pos[0], shore_lantern_pos[1] + 0.26, shore_lantern_pos[2]], 0.012, 0.012, 4, [0.22, 0.22, 0.24], 0.0, 0.4, 0.0, 0.0);
    world.add_cyl([shore_lantern_pos[0], shore_lantern_pos[1] + 0.12, shore_lantern_pos[2]], [shore_lantern_pos[0], shore_lantern_pos[1] + 0.20, shore_lantern_pos[2]], 0.15, 0.04, 8, [0.26, 0.25, 0.22], 0.0, 0.35, 0.0, 0.0);
    world.add_cyl([shore_lantern_pos[0], shore_lantern_pos[1] - 0.14, shore_lantern_pos[2]], [shore_lantern_pos[0], shore_lantern_pos[1] + 0.12, shore_lantern_pos[2]], 0.105, 0.122, 8, [1.0, 0.80, 0.36], 6.0, 0.12, 1.0, 2.0);
    world.add_cyl([shore_lantern_pos[0], shore_lantern_pos[1] - 0.19, shore_lantern_pos[2]], [shore_lantern_pos[0], shore_lantern_pos[1] - 0.14, shore_lantern_pos[2]], 0.11, 0.12, 8, [0.26, 0.25, 0.22], 0.0, 0.35, 0.0, 0.0);

    // 9. Subdivided Lake Water Grid + Flat Skipping Pebble
    let water = build_water_grid_mesh();
    let mut skipping_stone = MeshData::default();
    skipping_stone.add_rock_or_blob([0.0, 0.0, 0.0], [0.068, 0.022, 0.056], 9.3, 0.12, [0.46, 0.48, 0.52], 3.0, 0.35, 0.0);

    SceneAssets {
        static_world: world,
        boat,
        water,
        skipping_stone,
        chimney_tip,
        campfire_pos,
        lantern_pos: lan_center,
        shore_lantern_pos,
        dog_pos,
        boat_origin,
        cabin_aabb: ([cab_cx - 2.3, cab_base_y, cab_cz - 1.9], [cab_cx + 2.4, cab_base_y + 3.6, cab_cz + 2.1]),
        lantern_aabb: (
            [lan_center[0] - 0.26, lan_center[1] - 0.28, lan_center[2] - 0.26],
            [lan_center[0] + 0.26, lan_center[1] + 0.30, lan_center[2] + 0.26],
        ),
        shore_lantern_aabb: (
            [sp_x - 0.45, sp_y - 0.1, sp_z - 0.45],
            [sp_x + 0.70, sp_y + 2.55, sp_z + 0.55],
        ),
        fire_aabb: ([fx - 0.85, fy - 0.2, fz - 0.85], [fx + 0.85, fy + 1.0, fz + 0.85]),
        boat_aabb: (
            [boat_origin[0] - 1.35, -0.25, boat_origin[2] - 0.65],
            [boat_origin[0] + 1.35, 0.65, boat_origin[2] + 0.65],
        ),
        dog_aabb: (
            [dog_pos[0] - 0.45, dog_pos[1] - 0.15, dog_pos[2] - 0.42],
            [dog_pos[0] + 0.45, dog_pos[1] + 0.35, dog_pos[2] + 0.42],
        ),
    }
}

fn build_rowboat_mesh() -> MeshData {
    let mut m = MeshData::default();
    let stations = 16usize;
    let pts = 7usize;
    let hull_green = [0.22, 0.44, 0.28];
    let inner_wood = [0.56, 0.39, 0.24];
    let gunwale_wood = [0.64, 0.45, 0.28];

    // Pointed bow (`t=0`) tapering out to classic flat-transom stern (`t=1`)
    let beam_at = |t: f32| -> f32 {
        let s = (t * std::f32::consts::PI).sin().max(0.0);
        (0.56 * s.powf(0.58) * lerp(0.92, 1.0, t) + 0.11 * t.powi(3)).max(0.014)
    };
    let sheer_at = |t: f32| -> f32 { 0.265 + (t - 0.50).powi(2) * 0.26 };
    // Outer keel drafts cleanly ~5-6cm below water (`world y ~ -0.057`), while dry inner floor sits ~8.5cm above water
    let outer_keel_at = |t: f32| -> f32 { -0.145 + (t - 0.50).powi(4) * 0.24 };
    let inner_keel_at = |t: f32| -> f32 { -0.002 + (t - 0.50).powi(4) * 0.16 };
    let wall_thick_at = |beam: f32| -> f32 { (beam * 0.13).clamp(0.008, 0.042) };

    let mut outer_rings: Vec<[[f32; 3]; 7]> = Vec::with_capacity(stations + 1);
    let mut inner_rings: Vec<[[f32; 3]; 7]> = Vec::with_capacity(stations + 1);

    for wall_pass in 0..2 {
        let is_inner = wall_pass == 1;
        let col = if is_inner { inner_wood } else { hull_green };
        let tex = if is_inner { 4.0 } else { 0.0 };
        let v_base = m.vertices.len() as u32;

        for ix in 0..=stations {
            let t = ix as f32 / stations as f32;
            let x = lerp(-1.26, 1.24, t);
            let beam = beam_at(t);
            let wt = wall_thick_at(beam);
            let in_beam = (beam - wt).max(0.005);
            let half_b = if is_inner { in_beam } else { beam };
            let sheer_y = sheer_at(t);
            let keel_y = if is_inner { inner_keel_at(t) } else { outer_keel_at(t) };

            let profile: [(f32, f32, [f32; 3]); 7] = [
                (-half_b, sheer_y, [-0.92, 0.36, 0.0]),
                (-half_b * 0.80, lerp(keel_y, sheer_y, 0.36), [-0.62, -0.68, 0.0]),
                (-half_b * 0.38, keel_y + 0.008, [-0.22, -0.97, 0.0]),
                (0.0, keel_y - 0.010, [0.0, -1.0, 0.0]),
                (half_b * 0.38, keel_y + 0.008, [0.22, -0.97, 0.0]),
                (half_b * 0.80, lerp(keel_y, sheer_y, 0.36), [0.62, -0.68, 0.0]),
                (half_b, sheer_y, [0.92, 0.36, 0.0]),
            ];
            let mut ring = [[0.0f32; 3]; 7];
            for (ip, &(pz, py, mut pn)) in profile.iter().enumerate() {
                if is_inner {
                    pn = [-pn[0], -pn[1], -pn[2]];
                }
                let pos = [x, py, pz];
                ring[ip] = pos;
                m.push_vert(Vertex3d {
                    pos,
                    normal: norm3(pn),
                    uv: [t * 3.0, ip as f32 / (pts - 1) as f32],
                    color: col,
                    tex_idx: tex,
                    rough_emissive: [0.58, 0.0],
                    mat_kind: 0.0,
                });
            }
            if is_inner {
                inner_rings.push(ring);
            } else {
                outer_rings.push(ring);
            }
        }
        let stride = pts as u32;
        for ix in 0..stations as u32 {
            for ip in 0..(pts - 1) as u32 {
                let a = v_base + ix * stride + ip;
                let b = a + 1;
                let c = a + stride;
                let d = c + 1;
                if is_inner {
                    m.push_tri(a, b, c);
                    m.push_tri(b, d, c);
                } else {
                    m.push_tri(a, c, b);
                    m.push_tri(b, c, d);
                }
            }
        }
    }

    // Watertight top rim coping bridging outer shell <-> inner shell on port & starboard sides
    for ix in 0..stations {
        let t0 = ix as f32 / stations as f32;
        let t1 = (ix + 1) as f32 / stations as f32;
        for &rim_ip in &[0usize, 6usize] {
            let o0 = outer_rings[ix][rim_ip];
            let o1 = outer_rings[ix + 1][rim_ip];
            let i0 = inner_rings[ix][rim_ip];
            let i1 = inner_rings[ix + 1][rim_ip];
            let n = [0.0, 1.0, 0.0];
            let re = [0.64, 0.0];
            let v0 = m.push_vert(Vertex3d { pos: o0, normal: n, uv: [t0 * 3.0, 0.0], color: gunwale_wood, tex_idx: 4.0, rough_emissive: re, mat_kind: 0.0 });
            let v1 = m.push_vert(Vertex3d { pos: o1, normal: n, uv: [t1 * 3.0, 0.0], color: gunwale_wood, tex_idx: 4.0, rough_emissive: re, mat_kind: 0.0 });
            let v2 = m.push_vert(Vertex3d { pos: i0, normal: n, uv: [t0 * 3.0, 1.0], color: gunwale_wood, tex_idx: 4.0, rough_emissive: re, mat_kind: 0.0 });
            let v3 = m.push_vert(Vertex3d { pos: i1, normal: n, uv: [t1 * 3.0, 1.0], color: gunwale_wood, tex_idx: 4.0, rough_emissive: re, mat_kind: 0.0 });
            if rim_ip == 0 {
                m.push_tri(v0, v1, v2);
                m.push_tri(v1, v3, v2);
            } else {
                m.push_tri(v0, v2, v1);
                m.push_tri(v1, v2, v3);
            }
        }
    }

    // Solid watertight bow stem & stern transom bulkhead closing both ends cleanly
    for (end_idx, nx, col, tex, flip) in [
        (0usize, -1.0f32, hull_green, 0.0f32, false),
        (stations, 1.0f32, hull_green, 0.0f32, true),
        (stations, -1.0f32, inner_wood, 4.0f32, false),
    ] {
        let ring = if nx < 0.0 && end_idx == stations {
            &inner_rings[end_idx]
        } else {
            &outer_rings[end_idx]
        };
        let end_n = norm3([nx, 0.15, 0.0]);
        let re = [0.64, 0.0];
        let p_mid = [
            ring[3][0] - nx.signum() * if end_idx == stations && nx < 0.0 { 0.018 } else { 0.0 },
            lerp(ring[3][1], ring[0][1], 0.55),
            0.0,
        ];
        let vc = m.push_vert(Vertex3d { pos: p_mid, normal: end_n, uv: [0.5, 0.5], color: col, tex_idx: tex, rough_emissive: re, mat_kind: 0.0 });
        for ip in 0..(pts - 1) {
            let p0 = ring[ip];
            let p1 = ring[ip + 1];
            let v0 = m.push_vert(Vertex3d { pos: [p_mid[0], p0[1], p0[2]], normal: end_n, uv: [0.0, ip as f32 / 6.0], color: col, tex_idx: tex, rough_emissive: re, mat_kind: 0.0 });
            let v1 = m.push_vert(Vertex3d { pos: [p_mid[0], p1[1], p1[2]], normal: end_n, uv: [1.0, (ip + 1) as f32 / 6.0], color: col, tex_idx: tex, rough_emissive: re, mat_kind: 0.0 });
            if flip {
                m.push_tri(vc, v1, v0);
            } else {
                m.push_tri(vc, v0, v1);
            }
        }
        // Top transom wall cap bridging outer sheer to inner sheer at stern
        if end_idx == stations && nx > 0.0 {
            let ol = outer_rings[stations][0];
            let or = outer_rings[stations][6];
            let il = inner_rings[stations][0];
            let ir = inner_rings[stations][6];
            let up = [0.0, 1.0, 0.0];
            let a = m.push_vert(Vertex3d { pos: ol, normal: up, uv: [0.0, 0.0], color: gunwale_wood, tex_idx: 4.0, rough_emissive: re, mat_kind: 0.0 });
            let b = m.push_vert(Vertex3d { pos: or, normal: up, uv: [1.0, 0.0], color: gunwale_wood, tex_idx: 4.0, rough_emissive: re, mat_kind: 0.0 });
            let c = m.push_vert(Vertex3d { pos: il, normal: up, uv: [0.0, 1.0], color: gunwale_wood, tex_idx: 4.0, rough_emissive: re, mat_kind: 0.0 });
            let d = m.push_vert(Vertex3d { pos: ir, normal: up, uv: [1.0, 1.0], color: gunwale_wood, tex_idx: 4.0, rough_emissive: re, mat_kind: 0.0 });
            m.push_tri(a, c, b);
            m.push_tri(b, c, d);
        }
    }

    // Wooden bow foredeck breasthook & rounded cedar gunwale rub-rails
    m.add_box([-1.08, 0.28, 0.0], [0.0, 0.0, 0.0], [0.24, 0.036, 0.24], gunwale_wood, 4.0, 1.2, 0.72, 0.0, 0.0);
    for ix in 0..stations {
        let t0 = ix as f32 / stations as f32;
        let t1 = (ix + 1) as f32 / stations as f32;
        let x0 = lerp(-1.26, 1.24, t0);
        let x1 = lerp(-1.26, 1.24, t1);
        let b0 = beam_at(t0);
        let b1 = beam_at(t1);
        for s in [-1.0f32, 1.0] {
            let p0 = [x0, sheer_at(t0) + 0.014, (b0 - wall_thick_at(b0) * 0.45) * s];
            let p1 = [x1, sheer_at(t1) + 0.014, (b1 - wall_thick_at(b1) * 0.45) * s];
            m.add_cyl(p0, p1, 0.026, 0.026, 6, gunwale_wood, 0.0, 0.66, 0.0, 0.0);
        }
    }

    // Solid interior oak bottom floorboards (duckboards) & ribs above waterline (`y > 0.0`)
    for rx in [-0.62f32, -0.18, 0.26, 0.68] {
        let rb = (beam_at((rx + 1.26) / 2.50) * 0.58).max(0.14);
        m.add_box([rx, 0.012, 0.0], [0.0, 0.0, 0.0], [0.045, 0.024, rb * 1.45], inner_wood, 4.0, 1.0, 0.78, 0.0, 0.0);
    }
    for slat in -2i32..=2 {
        let sz = slat as f32 * 0.078;
        let len = 1.62 - (slat.abs() as f32) * 0.14;
        m.add_box([-0.02, 0.032, sz], [0.0, 0.0, 0.0], [len, 0.020, 0.062], [0.60, 0.43, 0.27], 4.0, 1.4, 0.76, 0.0, 0.0);
    }

    // 3 interior wooden thwart seats recessed cleanly inside inner hull + resting wooden oar
    for t in [0.24f32, 0.50, 0.76] {
        let x = lerp(-1.26, 1.24, t);
        let in_b = (beam_at(t) - wall_thick_at(beam_at(t))).max(0.08);
        m.add_box([x, 0.205, 0.0], [0.0, 0.0, 0.0], [0.22, 0.040, in_b * 1.74], gunwale_wood, 4.0, 1.4, 0.72, 0.0, 0.0);
    }
    m.add_cyl([-0.82, 0.255, -0.16], [0.65, 0.235, 0.20], 0.020, 0.020, 5, [0.68, 0.50, 0.32], 0.0, 0.72, 0.0, 0.0);
    m.add_box([0.78, 0.235, 0.23], [0.15, 0.26, 0.0], [0.34, 0.015, 0.11], [0.66, 0.48, 0.30], 4.0, 1.5, 0.72, 0.0, 0.0);
    m
}

fn build_water_grid_mesh() -> MeshData {
    let mut m = MeshData::default();
    let nx = 12usize;
    let nz = 10usize;
    let x0 = -3.8f32;
    let x1 = 32.0f32;
    let z0 = -42.0f32;
    let z1 = 10.5f32;

    for iz in 0..=nz {
        let tz = iz as f32 / nz as f32;
        // Pack higher grid density in the near/midground lake (front z = -6..10)
        let z = lerp(z1, z0, tz.powf(1.35));
        for ix in 0..=nx {
            let tx = ix as f32 / nx as f32;
            let x = lerp(x0, x1, tx.powf(1.25));
            m.push_vert(Vertex3d {
                pos: [x, 0.0, z],
                normal: [0.0, 1.0, 0.0],
                uv: [x * 0.1, z * 0.1],
                color: [0.14, 0.24, 0.32],
                tex_idx: 2.0,
                rough_emissive: [0.06, 0.0],
                mat_kind: 0.0,
            });
        }
    }
    let stride = (nx + 1) as u32;
    for iz in 0..nz as u32 {
        for ix in 0..nx as u32 {
            let a = iz * stride + ix;
            let b = a + 1;
            let c = a + stride;
            let d = c + 1;
            m.push_tri(a, b, c);
            m.push_tri(b, d, c);
        }
    }
    m
}
