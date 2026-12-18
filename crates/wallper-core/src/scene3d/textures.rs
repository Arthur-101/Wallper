use super::math::{fbm2, hash21, lerp, smoothstep};

pub const TEX_SIZE: u32 = 256;
pub const TEX_LAYERS: u32 = 8;

/// Tileable periodic value noise across integer `period` (`[0..period)`).
fn periodic_noise(u: f32, v: f32, period: f32) -> f32 {
    let x = u * period;
    let y = v * period;
    let ix0 = x.floor();
    let iy0 = y.floor();
    let fx = x - ix0;
    let fy = y - iy0;
    let ux = fx * fx * (3.0 - 2.0 * fx);
    let uy = fy * fy * (3.0 - 2.0 * fy);

    let p_i = period.max(1.0) as i32;
    let wrap = |n: i32| -> f32 { (((n % p_i) + p_i) % p_i) as f32 };
    let i0 = wrap(ix0 as i32);
    let i1 = wrap(ix0 as i32 + 1);
    let j0 = wrap(iy0 as i32);
    let j1 = wrap(iy0 as i32 + 1);

    let a = hash21(i0, j0);
    let b = hash21(i1, j0);
    let c = hash21(i0, j1);
    let d = hash21(i1, j1);
    lerp(lerp(a, b, ux), lerp(c, d, ux), uy)
}

fn periodic_fbm(u: f32, v: f32, base_p: f32, octaves: usize) -> f32 {
    let mut sum = 0.0;
    let mut amp = 0.5;
    let mut norm = 0.0;
    let mut p = base_p;
    for _ in 0..octaves {
        sum += amp * periodic_noise(u, v, p);
        norm += amp;
        p *= 2.0;
        amp *= 0.5;
    }
    sum / norm.max(1e-5)
}

#[inline]
fn to_u8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// Generates 8 seamless `256x256` RGBA8 textures in a single compact layer array (`2 MB` GPU total):
/// 0: Weathered cedar log/bark fibers
/// 1: Overlapping split cedar roof shingles with moss flecks
/// 2: Forest turf, pine litter & soil micro-texture
/// 3: Granite cobble masonry / boulders with mortar joints
/// 4: Weathered dock planks with plank gaps & wood grain
/// 5: Feathered conifer pine needle branch silhouette (alpha cutout!)
/// 6: Woven wool dock rug & ribbed boat finish
/// 7: Smooth radial Gaussian particle puff / glow sprite
pub fn generate_texture_array() -> Vec<Vec<u8>> {
    let n = TEX_SIZE as usize;
    let mut layers = Vec::with_capacity(TEX_LAYERS as usize);

    for layer in 0..TEX_LAYERS {
        let mut buf = vec![0u8; n * n * 4];
        for py in 0..n {
            let v = py as f32 / n as f32;
            for px in 0..n {
                let u = px as f32 / n as f32;
                let idx = (py * n + px) * 4;

                let (r, g, b, a) = match layer {
                    0 => {
                        // Layer 0: Warm weathered cedar log & bark grain
                        let stretch = periodic_fbm(u, (v * 0.25).fract(), 8.0, 4);
                        let fine = periodic_fbm((u * 4.0).fract(), v, 16.0, 3);
                        let ring = (v * 38.0 + stretch * 9.0).sin() * 0.5 + 0.5;
                        let h = ring * 0.55 + fine * 0.45;
                        let tone = 0.58 + h * 0.42;
                        (tone * 0.96, tone * 0.72, tone * 0.52, 0.35 + h * 0.65)
                    }
                    1 => {
                        // Layer 1: Staggered split cedar roof shingles
                        let rows = 10.0;
                        let row_f = v * rows;
                        let row_i = row_f.floor();
                        let row_t = row_f - row_i;
                        let cols = 7.0;
                        let stagger = if (row_i as i32) % 2 == 0 { 0.0 } else { 0.5 };
                        let col_f = u * cols + stagger;
                        let col_i = col_f.floor().rem_euclid(cols);
                        let col_t = col_f.fract();

                        let id_tint = hash21(col_i, row_i) * 0.24 - 0.12;
                        let grain = periodic_fbm((u * 3.0).fract(), (v * 0.5).fract(), 16.0, 3);
                        let lap_shadow = smoothstep(0.0, 0.14, row_t);
                        let gap_x = smoothstep(0.0, 0.04, col_t) * smoothstep(1.0, 0.96, col_t);
                        let moss = smoothstep(0.68, 0.88, periodic_fbm(u, v, 8.0, 3)) * 0.35;

                        let base = (0.48 + id_tint + grain * 0.22) * (0.55 + 0.45 * lap_shadow) * (0.55 + 0.45 * gap_x);
                        let r_c = lerp(base * 0.92, 0.24, moss);
                        let g_c = lerp(base * 0.74, 0.34, moss);
                        let b_c = lerp(base * 0.58, 0.20, moss);
                        (r_c, g_c, b_c, (row_t * 0.6 + grain * 0.4).clamp(0.1, 1.0))
                    }
                    2 => {
                        // Layer 2: Organic moss, forest turf, damp earth & fine grass speckle
                        let macro_n = periodic_fbm(u, v, 6.0, 4);
                        let micro_n = periodic_fbm(u, v, 24.0, 3);
                        let blade = periodic_noise(u, v, 48.0);
                        let v_mix = (macro_n * 0.5 + micro_n * 0.35 + blade * 0.15).clamp(0.0, 1.0);
                        let r_c = 0.46 + v_mix * 0.38;
                        let g_c = 0.54 + v_mix * 0.40;
                        let b_c = 0.36 + v_mix * 0.30;
                        (r_c, g_c, b_c, v_mix)
                    }
                    3 => {
                        // Layer 3: Natural rounded river cobble masonry & granite grain
                        let cells = 5.0;
                        let gx = u * cells;
                        let gy = v * cells;
                        let cx = gx.floor();
                        let cy = gy.floor();
                        let mut best_d = 10.0f32;
                        let mut second_d = 10.0f32;
                        let mut cell_seed = 0.5f32;
                        for oy in -1..=1 {
                            for ox in -1..=1 {
                                let nx = (cx + ox as f32).rem_euclid(cells);
                                let ny = (cy + oy as f32).rem_euclid(cells);
                                let jx = 0.2 + 0.6 * hash21(nx, ny);
                                let jy = 0.2 + 0.6 * hash21(ny + 7.1, nx + 3.7);
                                let px_c = cx + ox as f32 + jx;
                                let py_c = cy + oy as f32 + jy;
                                let d = ((gx - px_c).powi(2) + (gy - py_c).powi(2)).sqrt();
                                if d < best_d {
                                    second_d = best_d;
                                    best_d = d;
                                    cell_seed = hash21(nx * 2.3, ny * 5.7);
                                } else if d < second_d {
                                    second_d = d;
                                }
                            }
                        }
                        let edge = smoothstep(0.03, 0.16, second_d - best_d);
                        let speckle = periodic_fbm(u, v, 24.0, 3);
                        let tone = lerp(0.32, 0.58 + cell_seed * 0.22 + speckle * 0.16, edge);
                        (tone * 0.96, tone * 0.92, tone * 0.86, edge)
                    }
                    4 => {
                        // Layer 4: Weathered dock boards with horizontal/vertical joints
                        let plank_count = 6.0;
                        let py_f = v * plank_count;
                        let p_idx = py_f.floor();
                        let p_frac = py_f - p_idx;
                        let plank_gap = smoothstep(0.0, 0.045, p_frac) * smoothstep(1.0, 0.955, p_frac);
                        let grain = periodic_fbm((u * 0.35).fract(), (v * 3.0).fract(), 16.0, 3);
                        let p_shade = 0.85 + hash21(p_idx, 9.1) * 0.24;
                        let wood = (0.58 + grain * 0.36) * p_shade * (0.22 + 0.78 * plank_gap);
                        (wood * 0.96, wood * 0.78, wood * 0.60, plank_gap * (0.5 + 0.5 * grain))
                    }
                    5 => {
                        // Layer 5: Layered evergreen pine needle branchlets (solid inner core + serrated outer needles)
                        let dx = (u - 0.5) * 2.0;
                        let dy = v; // 0 at twig top tip, 1 at wide branch base
                        let taper = 0.06 + dy * 0.96;
                        let nx = dx.abs() / taper;
                        // Angled side sub-branches + serrated conifer needle fringes
                        let needle_wave = ((dy * 18.0 - dx.abs() * 14.0).sin() * 0.5 + 0.5) * 0.20;
                        let needle_fine = periodic_fbm(u, v, 32.0, 3);
                        let side_alpha = 1.0 - smoothstep(0.76 + needle_wave * 0.5, 1.06 + needle_wave, nx + (1.0 - needle_fine) * 0.16);
                        let bottom_alpha = 1.0 - smoothstep(0.78, 0.99, dy + (dx * 11.0).sin().abs() * 0.09);
                        let core_solid = 1.0 - smoothstep(0.45, 0.65, dy);
                        let alpha = (side_alpha * bottom_alpha).max(core_solid).clamp(0.0, 1.0);
                        let sun_tip = smoothstep(0.25, 0.9, nx) * 0.22 + needle_fine * 0.30;
                        let r_c = 0.16 + sun_tip * 0.24;
                        let g_c = 0.32 + sun_tip * 0.32;
                        let b_c = 0.17 + sun_tip * 0.14;
                        (r_c, g_c, b_c, alpha)
                    }
                    6 => {
                        // Layer 6: Woven rug & timber texture
                        let warp = (u * 42.0).sin() * 0.5 + 0.5;
                        let weft = (v * 42.0).sin() * 0.5 + 0.5;
                        let weave = warp * 0.5 + weft * 0.5;
                        let border = if u < 0.08 || u > 0.92 || v < 0.08 || v > 0.92 {
                            0.72
                        } else {
                            1.0
                        };
                        let c = (0.58 + weave * 0.30) * border;
                        (c * 0.98, c * 0.86, c * 0.72, 0.4 + weave * 0.6)
                    }
                    _ => {
                        // Layer 7: Soft radial Gaussian sprite for flames, smoke & fireflies
                        let dx = (u - 0.5) * 2.0;
                        let dy = (v - 0.5) * 2.0;
                        let d2 = dx * dx + dy * dy;
                        let soft = (-d2 * 3.8).exp() * smoothstep(1.0, 0.45, d2.sqrt());
                        let wisp = 0.72 + 0.28 * fbm2(u * 4.5, v * 4.5, 3);
                        let a_c = (soft * lerp(0.85, 1.15, wisp)).clamp(0.0, 1.0);
                        (1.0, 1.0, 1.0, a_c)
                    }
                };

                buf[idx] = to_u8(r);
                buf[idx + 1] = to_u8(g);
                buf[idx + 2] = to_u8(b);
                buf[idx + 3] = to_u8(a);
            }
        }
        layers.push(buf);
    }

    layers
}
