//! macOS global pointer tracker using `NSEvent.mouseLocation` + `CGEventSourceButtonState`
//! (works cleanly without Accessibility permissions!).

use crate::macos_host::PixelRect;
use crate::macos_objc::*;
use crate::window_tracker::TrackedWindow;
use std::time::Instant;

pub const MAX_TRAIL_POINTS: usize = 8;

#[derive(Debug, Clone, Copy)]
pub struct DesktopPointerState {
    pub mouse_uv: [f32; 2],
    pub prev_mouse_uv: [f32; 2],
    pub left_down: bool,
    pub hovering_desktop: bool,
    pub last_click_uv: [f32; 2],
    pub last_click_age_secs: f32,
    pub click_count: u32,
    pub trail: [[f32; 4]; MAX_TRAIL_POINTS],
    pub trail_count: u32,
}

pub struct DesktopInputTracker {
    prev_uv: [f32; 2],
    was_down: bool,
    last_click_uv: [f32; 2],
    last_click_at: Option<Instant>,
    click_count: u32,
    sub_trail: Vec<[f32; 4]>,
}

impl DesktopInputTracker {
    pub fn new() -> Self {
        Self {
            prev_uv: [0.5, 0.5],
            was_down: false,
            last_click_uv: [0.5, 0.5],
            last_click_at: None,
            click_count: 0,
            sub_trail: Vec::with_capacity(MAX_TRAIL_POINTS),
        }
    }

    fn read_pointer(
        &self,
        monitor: PixelRect,
        windows: &[TrackedWindow],
    ) -> ([f32; 2], bool, bool) {
        let loc = autoreleasepool(|| unsafe { msg_send_point0(class("NSEvent"), sel("mouseLocation")) });
        // Convert AppKit bottom-left coordinates into top-left display coordinates.
        let top_y = (monitor.height as f64) - loc.y;
        let rx = (loc.x - monitor.x as f64) / monitor.width.max(1) as f64;
        let ry = (top_y - monitor.y as f64) / monitor.height.max(1) as f64;

        let mut uv = self.prev_uv;
        let mut hovering_desktop = false;
        if (0.0..=1.0).contains(&rx) && (0.0..=1.0).contains(&ry) {
            uv = [rx as f32, ry as f32];
            hovering_desktop = !windows.iter().any(|w| {
                uv[0] >= w.uv_rect[0]
                    && uv[0] <= w.uv_rect[0] + w.uv_rect[2]
                    && uv[1] >= w.uv_rect[1]
                    && uv[1] <= w.uv_rect[1] + w.uv_rect[3]
            });
        }

        let down_now = unsafe {
            CGEventSourceButtonState(K_CG_EVENT_SOURCE_STATE_HID_SYSTEM_STATE, K_CG_MOUSE_BUTTON_LEFT)
                != 0
        };
        (uv, hovering_desktop, down_now)
    }

    pub fn record_substep(&mut self, monitor: PixelRect, windows: &[TrackedWindow]) {
        let (uv, hovering, down_now) = self.read_pointer(monitor, windows);
        if down_now && !self.was_down && hovering {
            self.last_click_uv = uv;
            self.last_click_at = Some(Instant::now());
            self.click_count = self.click_count.wrapping_add(1);
        }
        self.was_down = down_now;

        if hovering {
            let point = [uv[0], uv[1], 1.0, if down_now { 1.0 } else { 0.0 }];
            let should_push = match self.sub_trail.last() {
                Some(last) => {
                    let dx = point[0] - last[0];
                    let dy = point[1] - last[1];
                    (dx * dx + dy * dy) > 0.000_04 || (point[3] - last[3]).abs() > 0.5
                }
                None => true,
            };
            if should_push {
                if self.sub_trail.len() >= MAX_TRAIL_POINTS {
                    self.sub_trail.remove(0);
                }
                self.sub_trail.push(point);
            }
        }
    }

    pub fn sample(
        &mut self,
        monitor: PixelRect,
        windows: &[TrackedWindow],
    ) -> DesktopPointerState {
        let (uv, hovering, down_now) = self.read_pointer(monitor, windows);
        if down_now && !self.was_down && hovering {
            self.last_click_uv = uv;
            self.last_click_at = Some(Instant::now());
            self.click_count = self.click_count.wrapping_add(1);
        }
        self.was_down = down_now;

        let mut trail = [[0.0f32; 4]; MAX_TRAIL_POINTS];
        let mut count = self.sub_trail.len().min(MAX_TRAIL_POINTS);
        for (i, pt) in self.sub_trail.iter().take(count).enumerate() {
            trail[i] = *pt;
        }
        if hovering {
            let cur = [uv[0], uv[1], 1.0, if down_now { 1.0 } else { 0.0 }];
            if count < MAX_TRAIL_POINTS {
                trail[count] = cur;
                count += 1;
            } else {
                trail.rotate_left(1);
                trail[MAX_TRAIL_POINTS - 1] = cur;
            }
        }
        self.sub_trail.clear();

        let last_click_age_secs = self
            .last_click_at
            .map(|t| t.elapsed().as_secs_f32())
            .unwrap_or(999.0);

        let state = DesktopPointerState {
            mouse_uv: uv,
            prev_mouse_uv: self.prev_uv,
            left_down: down_now,
            hovering_desktop: hovering,
            last_click_uv: self.last_click_uv,
            last_click_age_secs,
            click_count: self.click_count,
            trail,
            trail_count: count as u32,
        };
        self.prev_uv = uv;
        state
    }
}
