use crate::win32_host::{PixelRect, to_wide};
use crate::window_tracker::TrackedWindow;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, HBITMAP,
    HDC, ReleaseDC, SelectObject,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, HWND_TOPMOST, RegisterClassExW, SW_HIDE,
    SW_SHOWNA, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos, ShowWindow, ULW_ALPHA,
    UpdateLayeredWindow, WNDCLASSEXW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

const MAX_POOLED: usize = 380;

#[derive(Clone, Copy)]
struct EdgeBead {
    win_hwnd: isize,
    released_from: isize,
    offset_x: f32,
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    radius_x: f32,
    radius_y: f32,
    life: f32,
    max_life: f32,
    falling: bool,
}

struct LayeredBuffer {
    hdc: HDC,
    hbmp: HBITMAP,
    old_obj: *mut core::ffi::c_void,
    pixels: *mut u32,
    width: u32,
    height: u32,
}

impl LayeredBuffer {
    fn create(width: u32, height: u32) -> Result<Self, String> {
        let w = width.max(1);
        let h = height.max(1);
        unsafe {
            let screen_dc = GetDC(null_mut());
            let mem_dc = CreateCompatibleDC(screen_dc);
            let _ = ReleaseDC(null_mut(), screen_dc);
            if mem_dc.is_null() {
                return Err("CreateCompatibleDC failed for edge overlay".to_string());
            }

            let mut bmi: BITMAPINFO = core::mem::zeroed();
            bmi.bmiHeader.biSize = core::mem::size_of::<BITMAPINFOHEADER>() as u32;
            bmi.bmiHeader.biWidth = w as i32;
            bmi.bmiHeader.biHeight = -(h as i32); // top-down DIB
            bmi.bmiHeader.biPlanes = 1;
            bmi.bmiHeader.biBitCount = 32;
            bmi.bmiHeader.biCompression = BI_RGB;

            let mut bits: *mut core::ffi::c_void = null_mut();
            let hbmp = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if hbmp.is_null() || bits.is_null() {
                let _ = DeleteDC(mem_dc);
                return Err("CreateDIBSection failed for edge overlay".to_string());
            }
            let old_obj = SelectObject(mem_dc, hbmp.cast());
            let total = (w as usize) * (h as usize);
            core::slice::from_raw_parts_mut(bits.cast::<u32>(), total).fill(0);

            Ok(Self {
                hdc: mem_dc,
                hbmp,
                old_obj,
                pixels: bits.cast::<u32>(),
                width: w,
                height: h,
            })
        }
    }

    fn slice_mut(&mut self) -> &mut [u32] {
        let total = (self.width as usize) * (self.height as usize);
        unsafe { core::slice::from_raw_parts_mut(self.pixels, total) }
    }
}

impl Drop for LayeredBuffer {
    fn drop(&mut self) {
        unsafe {
            if !self.hdc.is_null() {
                let _ = SelectObject(self.hdc, self.old_obj);
                if !self.hbmp.is_null() {
                    let _ = DeleteObject(self.hbmp.cast());
                }
                let _ = DeleteDC(self.hdc);
            }
        }
    }
}

pub struct EdgeSplashOverlay {
    hwnd: HWND,
    bounds: PixelRect,
    buffer: Option<LayeredBuffer>,
    visible: bool,
    rng_state: u64,
    beads: Vec<EdgeBead>,
    prev_rects: Vec<(isize, [i32; 4])>,
    prev_dirty_rows: Vec<(i32, i32)>,
}

impl EdgeSplashOverlay {
    pub fn create(bounds: PixelRect) -> Result<Self, String> {
        unsafe {
            let hinstance = GetModuleHandleW(null());
            let class_name = to_wide("WallperEdgeSplashWnd");
            let wc = WNDCLASSEXW {
                cbSize: core::mem::size_of::<WNDCLASSEXW>() as u32,
                style: 0,
                lpfnWndProc: Some(overlay_wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinstance,
                hIcon: null_mut(),
                hCursor: null_mut(),
                hbrBackground: null_mut(),
                lpszMenuName: null(),
                lpszClassName: class_name.as_ptr(),
                hIconSm: null_mut(),
            };
            RegisterClassExW(&wc);

            let title = to_wide("Wallper Edge Splash");
            let hwnd = CreateWindowExW(
                WS_EX_LAYERED
                    | WS_EX_TRANSPARENT
                    | WS_EX_TOOLWINDOW
                    | WS_EX_NOACTIVATE
                    | WS_EX_TOPMOST,
                class_name.as_ptr(),
                title.as_ptr(),
                WS_POPUP,
                bounds.x,
                bounds.y,
                bounds.width as i32,
                bounds.height as i32,
                null_mut(),
                null_mut(),
                hinstance,
                null(),
            );
            if hwnd.is_null() {
                return Err("Failed creating edge splash overlay window".to_string());
            }

            Ok(Self {
                hwnd,
                bounds,
                buffer: None,
                visible: false,
                rng_state: 0x9E37_79B9_7F4A_7C15,
                beads: Vec::with_capacity(MAX_POOLED),
                prev_rects: Vec::with_capacity(8),
                prev_dirty_rows: Vec::new(),
            })
        }
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }

    pub fn has_falling_drops(&self) -> bool {
        self.beads.iter().any(|b| b.falling)
    }

    pub fn resize(&mut self, bounds: PixelRect) {
        self.bounds = bounds;
        self.buffer = None;
        self.prev_dirty_rows.clear();
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                null_mut(),
                bounds.x,
                bounds.y,
                bounds.width as i32,
                bounds.height as i32,
                SWP_NOACTIVATE | windows_sys::Win32::UI::WindowsAndMessaging::SWP_NOZORDER,
            );
        }
    }

    /// Updates calm water droplets stored along exposed top window borders.
    /// When windows are dragged, minimized, or closed, stored water physically detaches
    /// and falls under gravity until exiting the screen or landing on lower ledges.
    #[allow(clippy::too_many_arguments)]
    pub fn update(
        &mut self,
        top_pooling: bool,
        droplet_interact: bool,
        pool_amount: f32,
        paused: bool,
        precipitation: f32,
        dt: f32,
        windows: &[TrackedWindow],
    ) {
        let has_exposed_edge = windows
            .iter()
            .take(5)
            .any(|w| w.px_rect[1] > 16 && w.px_rect[2] > 100);
        let amount = pool_amount.clamp(0.0, 1.0);
        let max_beads = if amount <= 0.01 {
            0
        } else {
            ((amount.powf(1.35) * MAX_POOLED as f32).round() as usize).clamp(8, MAX_POOLED)
        };

        let should_keep_alive =
            top_pooling && !paused && ((max_beads > 0 && has_exposed_edge) || self.has_falling_drops());
        if !should_keep_alive {
            self.hide_and_release();
            return;
        }

        if self.buffer.is_none() {
            match LayeredBuffer::create(self.bounds.width, self.bounds.height) {
                Ok(buf) => self.buffer = Some(buf),
                Err(_) => return,
            }
        }

        let total_dt = dt.clamp(0.001, 0.25);
        self.apply_window_motion_inertia(windows, total_dt);

        let sub_steps = ((total_dt / 0.033).ceil() as usize).clamp(1, 8);
        let sub_dt = total_dt / sub_steps as f32;
        for _ in 0..sub_steps {
            self.step_simulation(
                precipitation,
                droplet_interact,
                amount,
                max_beads,
                sub_dt,
                windows,
            );
        }
        self.record_window_rects(windows);
        self.paint_and_present(windows);
    }

    /// Lightweight sub-frame step used while detached droplets are actively falling after drag/minimize/close.
    pub fn step_falling_only(&mut self, dt: f32, windows: &[TrackedWindow]) {
        if !self.visible || self.beads.is_empty() {
            return;
        }
        if self.buffer.is_none() {
            return;
        }
        let step_dt = dt.clamp(0.004, 0.05);
        self.apply_window_motion_inertia(windows, step_dt);
        self.step_simulation(0.0, true, 0.0, self.beads.len(), step_dt, windows);
        self.record_window_rects(windows);

        let has_exposed = windows
            .iter()
            .take(5)
            .any(|w| w.px_rect[1] > 16 && w.px_rect[2] > 100);
        if self.beads.is_empty() && !has_exposed {
            self.hide_and_release();
        } else {
            self.paint_and_present(windows);
        }
    }

    pub fn hide_and_release(&mut self) {
        if self.visible {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.visible = false;
        }
        self.buffer = None;
        self.beads.clear();
        self.prev_rects.clear();
        self.prev_dirty_rows.clear();
    }

    fn next_rand(&mut self) -> f32 {
        let mut x = self.rng_state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng_state = x;
        ((x >> 40) as f32) / ((1u32 << 24) as f32)
    }

    fn record_window_rects(&mut self, windows: &[TrackedWindow]) {
        self.prev_rects.clear();
        for w in windows.iter().take(6) {
            self.prev_rects.push((w.hwnd, w.px_rect));
        }
    }

    /// Converts resting beads into falling or sloshing droplets when a host window is dragged,
    /// minimized, or closed instead of teleporting or deleting the stored water.
    fn apply_window_motion_inertia(&mut self, windows: &[TrackedWindow], dt: f32) {
        let mut rng_seed = self.rng_state;
        let mut next_r = || -> f32 {
            rng_seed ^= rng_seed << 13;
            rng_seed ^= rng_seed >> 7;
            rng_seed ^= rng_seed << 17;
            ((rng_seed >> 40) as f32) / ((1u32 << 24) as f32)
        };

        let inv_dt = 1.0 / dt.max(0.008);
        for b in &mut self.beads {
            if b.falling {
                continue;
            }

            let cur = windows.iter().take(5).find(|w| w.hwnd == b.win_hwnd);
            let prev = self.prev_rects.iter().find(|(h, _)| *h == b.win_hwnd);

            match (prev, cur) {
                // Host window was minimized or closed! Release every stored drop right in place to fall down!
                (Some(_), None) | (None, None) => {
                    release_into_freefall(b, 0.0, 28.0 + next_r() * 55.0, (next_r() - 0.5) * 26.0);
                }
                (Some((_, pr)), Some(cw)) => {
                    let nr = cw.px_rect;
                    // Maximized/snapped to top screen edge: release along top edge gap cleanly
                    if nr[1] <= 16 || nr[2] < 80 {
                        release_into_freefall(
                            b,
                            0.0,
                            30.0 + next_r() * 50.0,
                            (next_r() - 0.5) * 24.0,
                        );
                        continue;
                    }

                    let dx = (nr[0] - pr[0]) as f32;
                    let dy = (nr[1] - pr[1]) as f32;

                    if dy > 2.5 {
                        // Window dropped down underneath the water: beads detach cleanly where they rested!
                        let drop_prob = ((dy - 2.0) / 7.0).clamp(0.35, 1.0);
                        if next_r() <= drop_prob {
                            let release_vx = dx * 0.25 * inv_dt.clamp(0.0, 2.0) + (next_r() - 0.5) * 24.0;
                            let release_vy = 22.0 + next_r() * 48.0;
                            release_into_freefall(b, release_vx, release_vy, 0.0);
                            continue;
                        }
                    }

                    if dx.abs() > 2.0 || dy < -2.5 {
                        // Sideways/diagonal drag inertia: water sloshes backward across the ledge and spills off corners!
                        b.offset_x -= dx * 0.72;
                        let shake_impulse = (dx.abs() + (-dy).max(0.0)) * inv_dt;
                        if shake_impulse > 380.0 && next_r() < 0.35 {
                            let push_x = -dx.signum() * (18.0 + next_r() * 35.0);
                            release_into_freefall(b, push_x, 18.0 + next_r() * 35.0, 0.0);
                            continue;
                        }
                        if b.offset_x < 4.0 || b.offset_x > (nr[2] as f32 - 4.0) {
                            let on_left = b.offset_x < (nr[2] as f32 * 0.5);
                            let spill_vx = if on_left {
                                -(14.0 + next_r() * 22.0)
                            } else {
                                14.0 + next_r() * 22.0
                            };
                            b.x = if on_left {
                                nr[0] as f32 - 3.0
                            } else {
                                (nr[0] + nr[2]) as f32 + 3.0
                            };
                            b.y = nr[1] as f32 + 2.0;
                            release_into_freefall(b, spill_vx, 32.0 + next_r() * 30.0, 0.0);
                            continue;
                        }
                        b.vx = (b.vx - dx * 2.2).clamp(-65.0, 65.0);
                    }
                }
                (None, Some(_)) => {}
            }
        }
        self.rng_state = rng_seed;
    }

    fn step_simulation(
        &mut self,
        precipitation: f32,
        droplet_interact: bool,
        pool_amount: f32,
        max_beads: usize,
        dt: f32,
        windows: &[TrackedWindow],
    ) {
        let dt = dt.clamp(0.001, 0.05);

        let candidate_indices: Vec<usize> = windows
            .iter()
            .enumerate()
            .take(5)
            .filter(|(_, w)| w.px_rect[1] > 16 && w.px_rect[2] > 100)
            .map(|(idx, _)| idx)
            .collect();

        let pooled_count = self.beads.iter().filter(|b| !b.falling).count();
        if !candidate_indices.is_empty() && pooled_count < max_beads && precipitation > 0.02 {
            let rate = 0.20 + 0.80 * precipitation.clamp(0.0, 1.0);
            let deficit = max_beads.saturating_sub(pooled_count);
            let spawn_budget = (((deficit as f32 * 0.08 * rate).ceil()) as usize).clamp(1, 8);
            let size_scale = 0.56 + 0.54 * pool_amount.clamp(0.0, 1.0);

            for _ in 0..spawn_budget {
                if self.beads.iter().filter(|b| !b.falling).count() >= max_beads {
                    break;
                }
                let pick = (self.next_rand() * candidate_indices.len() as f32) as usize;
                let win_idx = candidate_indices[pick.min(candidate_indices.len() - 1)];
                let win = &windows[win_idx];
                let r = win.px_rect;
                let off_x = 6.0 + self.next_rand() * ((r[2] as f32 - 12.0).max(4.0));
                let x = r[0] as f32 + off_x;
                let top_y = r[1] as f32;

                if !is_point_occluded_by_front_windows(x, top_y - 2.0, win_idx, windows) {
                    let wide_threshold = 0.82 - 0.34 * pool_amount.clamp(0.0, 1.0);
                    let wide_pool = self.next_rand() > wide_threshold;
                    let radius_x = if wide_pool {
                        (5.2 + self.next_rand() * 11.5) * size_scale
                    } else {
                        (2.4 + self.next_rand() * 3.8) * size_scale
                    };
                    let radius_y = if wide_pool {
                        (2.8 + self.next_rand() * 3.4) * size_scale
                    } else {
                        (2.0 + self.next_rand() * 2.4) * size_scale
                    };
                    // Calm resting beads sit steadily on top of the window without noisy buzzing
                    let drift = (self.next_rand() - 0.5) * 1.4;
                    let max_life = 14.0 + self.next_rand() * 16.0;
                    self.beads.push(EdgeBead {
                        win_hwnd: win.hwnd,
                        released_from: 0,
                        offset_x: off_x,
                        x,
                        y: top_y,
                        vx: drift,
                        vy: 0.0,
                        radius_x,
                        radius_y,
                        life: 0.0,
                        max_life,
                        falling: false,
                    });
                }
            }
        }

        let mut rng_seed = self.rng_state;
        let mut next_r = || -> f32 {
            rng_seed ^= rng_seed << 13;
            rng_seed ^= rng_seed >> 7;
            rng_seed ^= rng_seed << 17;
            ((rng_seed >> 40) as f32) / ((1u32 << 24) as f32)
        };

        let bounds_h = self.bounds.height as f32;
        self.beads.retain_mut(|b| {
            b.life += dt;
            if b.life >= b.max_life {
                return false;
            }

            if b.falling {
                b.x += b.vx * dt;
                b.y += b.vy * dt;
                b.vx *= 1.0 - (1.8 * dt).min(0.4);
                b.vy = (b.vy + 1020.0 * dt).min(980.0);

                if b.y >= bounds_h + 12.0 {
                    return false;
                }

                // Check if falling bead hits the top edge of any currently open exposed window below
                for (win_idx, w) in windows.iter().enumerate().take(5) {
                    let r = w.px_rect;
                    let wy = r[1] as f32;
                    let wx0 = r[0] as f32;
                    let wx1 = (r[0] + r[2]) as f32;
                    if wy > 16.0
                        && r[2] > 100
                        && b.x >= wx0 + 4.0
                        && b.x <= wx1 - 4.0
                        && b.y >= wy - 2.0
                        && b.y <= wy + 18.0
                        && !is_point_occluded_by_front_windows(b.x, wy - 2.0, win_idx, windows)
                    {
                        if b.vy > 220.0 || w.hwnd == b.released_from {
                            // Splash/deflect sideways around window edge so dragged water pours off cleanly
                            let to_left = (b.x - wx0) < (wx1 - b.x);
                            b.vx = if to_left { -(55.0 + next_r() * 55.0) } else { 55.0 + next_r() * 55.0 };
                            b.vy = (b.vy * 0.45).max(40.0);
                            b.x = if to_left { wx0 - 4.0 } else { wx1 + 4.0 };
                            return true;
                        } else {
                            // Gentle drop settles onto another lower window's top bezel
                            b.falling = false;
                            b.win_hwnd = w.hwnd;
                            b.released_from = 0;
                            b.offset_x = (b.x - wx0).clamp(4.0, (r[2] as f32 - 4.0).max(4.0));
                            b.y = wy;
                            b.vx = (next_r() - 0.5) * 1.4;
                            b.vy = 0.0;
                            b.radius_x = (b.radius_x * 1.55).clamp(2.8, 9.0);
                            b.radius_y = (b.radius_y * 0.52).clamp(2.0, 4.5);
                            b.max_life = b.life + 14.0 + next_r() * 14.0;
                            return true;
                        }
                    }
                }
                return true;
            }

            let Some((win_idx, host)) = windows
                .iter()
                .enumerate()
                .take(5)
                .find(|(_, w)| w.hwnd == b.win_hwnd)
            else {
                // Fallback safety: if missed before inertia pass, still fall naturally instead of vanishing
                release_into_freefall(b, 0.0, 28.0 + next_r() * 45.0, (next_r() - 0.5) * 20.0);
                return true;
            };

            let wx = host.px_rect[0] as f32;
            let wy = host.px_rect[1] as f32;
            let ww = host.px_rect[2] as f32;
            if wy <= 16.0 || ww < 80.0 {
                release_into_freefall(b, 0.0, 30.0 + next_r() * 45.0, 0.0);
                return true;
            }

            // Gently damp slosh velocity back toward calm rest
            b.offset_x += b.vx * dt;
            b.vx *= (1.0 - 4.2 * dt).clamp(0.2, 0.99);

            if droplet_interact && (b.offset_x < 10.0 || b.offset_x > ww - 10.0) && b.life > 1.2 {
                let on_left = b.offset_x < ww * 0.5;
                b.x = if on_left {
                    wx - 2.5
                } else {
                    wx + ww + 2.5
                };
                b.y = wy + 1.0;
                let side_vx = if on_left {
                    -(6.0 + next_r() * 10.0)
                } else {
                    6.0 + next_r() * 10.0
                };
                release_into_freefall(b, side_vx, 28.0 + next_r() * 24.0, 0.0);
                return !is_point_inside_host_or_front(b.x, b.y, win_idx, windows);
            }

            b.offset_x = b.offset_x.clamp(2.0, (ww - 2.0).max(2.0));
            b.x = wx + b.offset_x;
            b.y = wy;

            !is_point_occluded_by_front_windows(b.x, wy - 1.0, win_idx, windows)
        });
        self.rng_state = rng_seed;

        if max_beads > 0 {
            let cur_pooled = self.beads.iter().filter(|b| !b.falling).count();
            if cur_pooled > max_beads {
                let mut drop_n = cur_pooled - max_beads;
                self.beads.retain(|b| {
                    if !b.falling && drop_n > 0 {
                        drop_n -= 1;
                        false
                    } else {
                        true
                    }
                });
            }
        }
    }

    fn paint_and_present(&mut self, windows: &[TrackedWindow]) {
        let Some(buf) = self.buffer.as_mut() else {
            return;
        };
        let w = buf.width as i32;
        let h = buf.height as i32;
        let pixels = buf.slice_mut();

        for &(y0, y1) in &self.prev_dirty_rows {
            let start = (y0.max(0) as usize) * (w as usize);
            let end = ((y1.min(h - 1) + 1) as usize) * (w as usize);
            if start < end && end <= pixels.len() {
                pixels[start..end].fill(0);
            }
        }
        self.prev_dirty_rows.clear();

        let mut bands: Vec<(i32, i32)> = Vec::with_capacity(self.beads.len());
        for b in &self.beads {
            let grow = (b.life / 0.55).clamp(0.28, 1.0);
            let remaining = (b.max_life - b.life).max(0.0);
            let fade = if b.falling {
                (remaining / 0.45).clamp(0.25, 1.0)
            } else {
                (remaining / 1.8).clamp(0.0, 1.0)
            };
            let alpha = 0.86 * fade * grow;
            let host_idx = if b.falling {
                usize::MAX
            } else {
                windows
                    .iter()
                    .position(|win| win.hwnd == b.win_hwnd)
                    .unwrap_or(0)
            };
            stamp_bezel_dome(
                pixels,
                w,
                h,
                b.x,
                b.y,
                b.radius_x * grow,
                b.radius_y * grow,
                alpha,
                b.falling,
                host_idx,
                windows,
                &mut bands,
            );
        }

        bands.sort_by_key(|b| b.0);
        for (y0, y1) in bands {
            if let Some(last) = self.prev_dirty_rows.last_mut() {
                if y0 <= last.1 + 1 {
                    last.1 = last.1.max(y1);
                    continue;
                }
            }
            self.prev_dirty_rows.push((y0, y1));
        }

        unsafe {
            let pt_dst = POINT {
                x: self.bounds.x,
                y: self.bounds.y,
            };
            let pt_src = POINT { x: 0, y: 0 };
            let sz = SIZE {
                cx: self.bounds.width as i32,
                cy: self.bounds.height as i32,
            };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };

            if !self.visible {
                let _ = ShowWindow(self.hwnd, SW_SHOWNA);
                let _ = SetWindowPos(
                    self.hwnd,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
                self.visible = true;
            }
            let _ = UpdateLayeredWindow(
                self.hwnd,
                null_mut(),
                &pt_dst,
                &sz,
                buf.hdc,
                &pt_src,
                0,
                &blend,
                ULW_ALPHA,
            );
        }
    }
}

impl Drop for EdgeSplashOverlay {
    fn drop(&mut self) {
        self.hide_and_release();
        unsafe {
            if !self.hwnd.is_null() {
                let _ = DestroyWindow(self.hwnd);
                self.hwnd = null_mut();
            }
        }
    }
}

fn release_into_freefall(b: &mut EdgeBead, vx: f32, vy: f32, extra_vx: f32) {
    b.falling = true;
    b.released_from = b.win_hwnd;
    b.win_hwnd = 0;
    b.vx = vx + extra_vx;
    b.vy = vy;
    b.radius_x = (b.radius_x * 0.44).clamp(2.1, 4.2);
    b.radius_y = (b.radius_y * 1.48).clamp(3.6, 7.6);
    b.max_life = b.life + 2.2;
}

fn is_point_occluded_by_front_windows(
    x: f32,
    y: f32,
    target_idx: usize,
    windows: &[TrackedWindow],
) -> bool {
    for front in windows.iter().take(target_idx) {
        let r = front.px_rect;
        if x >= r[0] as f32
            && x <= (r[0] + r[2]) as f32
            && y >= r[1] as f32
            && y <= (r[1] + r[3]) as f32
        {
            return true;
        }
    }
    false
}

fn is_point_inside_host_or_front(
    x: f32,
    y: f32,
    host_idx: usize,
    windows: &[TrackedWindow],
) -> bool {
    let limit = (host_idx + 1).min(windows.len());
    windows.iter().take(limit).enumerate().any(|(idx, w)| {
        let r = w.px_rect;
        let top_pad = if idx == host_idx { 1.0 } else { 0.0 };
        x >= r[0] as f32
            && x < (r[0] + r[2]) as f32
            && y >= (r[1] as f32 + top_pad)
            && y < (r[1] + r[3]) as f32
    })
}

fn is_pixel_blocked_for_host(
    px: i32,
    py: i32,
    host_idx: usize,
    windows: &[TrackedWindow],
) -> bool {
    if host_idx == usize::MAX {
        // Free-falling detached drops never render inside any visible open window box!
        return windows.iter().take(6).any(|w| {
            let r = w.px_rect;
            px >= r[0] && px < (r[0] + r[2]) && py >= r[1] && py < (r[1] + r[3])
        });
    }
    let limit = (host_idx + 1).min(windows.len());
    windows.iter().take(limit).enumerate().any(|(idx, w)| {
        let r = w.px_rect;
        let top_guard = if idx == host_idx { 1 } else { 0 };
        px >= r[0] && px < (r[0] + r[2]) && py >= (r[1] + top_guard) && py < (r[1] + r[3])
    })
}

#[allow(clippy::too_many_arguments)]
fn stamp_bezel_dome(
    pixels: &mut [u32],
    w: i32,
    h: i32,
    cx: f32,
    top_y: f32,
    rx: f32,
    ry: f32,
    alpha: f32,
    is_falling: bool,
    host_idx: usize,
    windows: &[TrackedWindow],
    bands: &mut Vec<(i32, i32)>,
) {
    let rx = rx.max(2.0);
    let ry = ry.max(1.8);
    let cy = if is_falling { top_y } else { top_y - ry * 0.62 };
    let x0 = ((cx - rx - 1.0).floor() as i32).max(0);
    let x1 = ((cx + rx + 1.0).ceil() as i32).min(w - 1);
    let y0 = ((cy - ry - 1.0).floor() as i32).max(0);
    let y1 = if is_falling {
        ((cy + ry + 1.0).ceil() as i32).min(h - 1)
    } else {
        (top_y.floor() as i32).min(h - 1)
    };
    if x0 > x1 || y0 > y1 {
        return;
    }

    bands.push((y0, y1));

    for py in y0..=y1 {
        let dy = (py as f32 - cy) / ry;
        let row_off = (py * w) as usize;
        for px in x0..=x1 {
            if is_pixel_blocked_for_host(px, py, host_idx, windows) {
                continue;
            }
            let dx = (px as f32 - cx) / rx;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist >= 1.0 {
                continue;
            }

            let edge = ((1.0 - dist) * 2.8).clamp(0.0, 1.0);
            let spec_dist = ((-dx - 0.30) * (-dx - 0.30) + (-dy - 0.30) * (-dy - 0.30)).sqrt();
            let spec = (1.0 - (spec_dist / 0.44)).clamp(0.0, 1.0);
            let caustic_d = ((dx - 0.20) * (dx - 0.20) + (dy - 0.24) * (dy - 0.24)).sqrt();
            let caustic = (1.0 - (caustic_d / 0.48)).clamp(0.0, 1.0) * 0.48;
            let rim = (dist * dist * 0.52 + 0.48).clamp(0.0, 1.0);
            let a =
                (edge * (rim * 0.85 + 0.15) * alpha + (spec + caustic) * alpha * 0.78).clamp(0.0, 0.96);

            let hi = (spec * 1.1 + caustic * 0.7).clamp(0.0, 1.0);
            let r_c = (155.0 + hi * 100.0) * a;
            let g_c = (205.0 + hi * 50.0) * a;
            let b_c = (242.0 + hi * 13.0) * a;
            let a_u8 = (a * 255.0) as u32;
            let bgra = (a_u8 << 24)
                | (((r_c as u32).min(255)) << 16)
                | (((g_c as u32).min(255)) << 8)
                | ((b_c as u32).min(255));

            let idx = row_off + px as usize;
            if a_u8 > (pixels[idx] >> 24) {
                pixels[idx] = bgra;
            }
        }
    }
}

unsafe extern "system" fn overlay_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}
