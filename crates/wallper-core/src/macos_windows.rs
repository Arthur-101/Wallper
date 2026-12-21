//! macOS visible window tracker using `CGWindowListCopyWindowInfo`.

use crate::macos_host::MonitorMetrics;
use crate::macos_objc::*;
use std::time::{Duration, Instant};

pub const MAX_TRACKED_WINDOWS: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrackedWindow {
    pub hwnd: isize,
    pub uv_rect: [f32; 4], // x, y, w, h in [0..1]
    pub px_rect: [i32; 4], // x, y, w, h in backing pixels relative to primary monitor
}

pub struct WindowTracker {
    last_refresh: Instant,
    dirty: bool,
    pub windows: Vec<TrackedWindow>,
    pub primary_occluded: bool,
    pub has_open_window: bool,
    pub generation: u64,
}

impl WindowTracker {
    pub fn new() -> Self {
        Self {
            last_refresh: Instant::now() - Duration::from_secs(10),
            dirty: true,
            windows: Vec::new(),
            primary_occluded: false,
            has_open_window: false,
            generation: 0,
        }
    }

    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    pub fn refresh_if_needed(&mut self, metrics: MonitorMetrics) -> bool {
        if !self.dirty && self.last_refresh.elapsed() < Duration::from_millis(350) {
            return false;
        }
        self.dirty = false;
        self.last_refresh = Instant::now();

        let my_pid = std::process::id() as i64;
        let mon_x = metrics.bounds.x as f64;
        let mon_y = metrics.bounds.y as f64;
        let mon_w = metrics.bounds.width.max(1) as f64;
        let mon_h = metrics.bounds.height.max(1) as f64;
        let scale = metrics.backing_scale();

        let wa_x = metrics.work_area.x as f64;
        let wa_y = metrics.work_area.y as f64;
        let wa_w = metrics.work_area.width.max(1) as f64;
        let wa_h = metrics.work_area.height.max(1) as f64;

        let mut next = Vec::with_capacity(MAX_TRACKED_WINDOWS);
        let mut primary_occluded = false;
        let mut has_open_window = false;

        unsafe {
            let list = CGWindowListCopyWindowInfo(
                K_CG_WINDOW_LIST_OPTION_ON_SCREEN_ONLY | K_CG_WINDOW_LIST_EXCLUDE_DESKTOP_ELEMENTS,
                0,
            );
            if !list.is_null() {
                let k_layer = OwnedCFString::new("kCGWindowLayer");
                let k_pid = OwnedCFString::new("kCGWindowOwnerPID");
                let k_bounds = OwnedCFString::new("kCGWindowBounds");
                let k_alpha = OwnedCFString::new("kCGWindowAlpha");
                let k_num = OwnedCFString::new("kCGWindowNumber");
                let k_owner = OwnedCFString::new("kCGWindowOwnerName");

                let count = CFArrayGetCount(list);
                for i in 0..count {
                    let dict = CFArrayGetValueAtIndex(list, i);
                    if dict.is_null() {
                        continue;
                    }
                    // Normal application windows live on layer 0.
                    let layer = cf_dict_get_i64(dict, k_layer.0).unwrap_or(1);
                    if layer != 0 {
                        continue;
                    }
                    let pid = cf_dict_get_i64(dict, k_pid.0).unwrap_or(0);
                    if pid == my_pid {
                        continue;
                    }
                    let alpha = cf_dict_get_f64(dict, k_alpha.0).unwrap_or(1.0);
                    if alpha <= 0.05 {
                        continue;
                    }
                    let owner = cf_dict_get_string(dict, k_owner.0).unwrap_or_default();
                    if matches!(
                        owner.as_str(),
                        "Dock" | "Window Server" | "Control Center" | "Notification Center" | "Wallpaper"
                    ) {
                        continue;
                    }
                    let Some(rect) = cf_dict_get_rect(dict, k_bounds.0) else {
                        continue;
                    };
                    if rect.size.width < 120.0 || rect.size.height < 80.0 {
                        continue;
                    }

                    // Intersect with primary monitor bounds.
                    let left = rect.origin.x.max(mon_x);
                    let top = rect.origin.y.max(mon_y);
                    let right = (rect.origin.x + rect.size.width).min(mon_x + mon_w);
                    let bottom = (rect.origin.y + rect.size.height).min(mon_y + mon_h);
                    let iw = right - left;
                    let ih = bottom - top;
                    if iw < 120.0 || ih < 80.0 {
                        continue;
                    }

                    has_open_window = true;

                    // Fullscreen or maximized coverage against work area.
                    let wa_l = rect.origin.x.max(wa_x);
                    let wa_t = rect.origin.y.max(wa_y);
                    let wa_r = (rect.origin.x + rect.size.width).min(wa_x + wa_w);
                    let wa_b = (rect.origin.y + rect.size.height).min(wa_y + wa_h);
                    let wa_cov = ((wa_r - wa_l).max(0.0) * (wa_b - wa_t).max(0.0)) / (wa_w * wa_h);
                    let mon_cov = (iw * ih) / (mon_w * mon_h);
                    if wa_cov >= 0.94 || mon_cov >= 0.95 {
                        primary_occluded = true;
                    }

                    if next.len() < MAX_TRACKED_WINDOWS {
                        let win_num = cf_dict_get_i64(dict, k_num.0).unwrap_or(0) as isize;
                        next.push(TrackedWindow {
                            hwnd: win_num,
                            uv_rect: [
                                ((left - mon_x) / mon_w) as f32,
                                ((top - mon_y) / mon_h) as f32,
                                (iw / mon_w) as f32,
                                (ih / mon_h) as f32,
                            ],
                            px_rect: [
                                ((left - mon_x) * scale).round() as i32,
                                ((top - mon_y) * scale).round() as i32,
                                (iw * scale).round() as i32,
                                (ih * scale).round() as i32,
                            ],
                        });
                    }
                }
                CFRelease(list);
            }
        }

        let changed = next != self.windows
            || primary_occluded != self.primary_occluded
            || has_open_window != self.has_open_window;
        if changed {
            self.windows = next;
            self.primary_occluded = primary_occluded;
            self.has_open_window = has_open_window;
            self.generation = self.generation.wrapping_add(1);
        }
        changed
    }
}
