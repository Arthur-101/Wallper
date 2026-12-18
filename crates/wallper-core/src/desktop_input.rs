use crate::win32_host::{DesktopLayerHandles, PixelRect, class_name_of};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{HWND, POINT};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetCursorPos, GetParent, WindowFromPoint};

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
    last_pt: POINT,
    last_hovering: bool,
    last_hover_check: Instant,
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
            last_pt: POINT { x: i32::MIN, y: i32::MIN },
            last_hovering: false,
            last_hover_check: Instant::now() - Duration::from_secs(1),
        }
    }

    fn read_pointer(
        &mut self,
        monitor: PixelRect,
        host_hwnd: HWND,
        layer: DesktopLayerHandles,
    ) -> ([f32; 2], bool, bool) {
        let mut pt = POINT { x: 0, y: 0 };
        let has_cursor = unsafe { GetCursorPos(&mut pt) != 0 };

        let mut uv = self.prev_uv;
        let mut hovering_desktop = false;

        if has_cursor {
            let rx = (pt.x - monitor.x) as f32 / monitor.width.max(1) as f32;
            let ry = (pt.y - monitor.y) as f32 / monitor.height.max(1) as f32;
            if (0.0..=1.0).contains(&rx) && (0.0..=1.0).contains(&ry) {
                uv = [rx.clamp(0.0, 1.0), ry.clamp(0.0, 1.0)];
                let moved = pt.x != self.last_pt.x || pt.y != self.last_pt.y;
                if moved || self.last_hover_check.elapsed() >= Duration::from_millis(140) {
                    self.last_pt = pt;
                    self.last_hover_check = Instant::now();
                    self.last_hovering = is_point_on_exposed_desktop(pt, host_hwnd, layer);
                }
                hovering_desktop = self.last_hovering;
            }
        }

        let down_now = unsafe { ((GetAsyncKeyState(VK_LBUTTON as i32) as u16) & 0x8000) != 0 };
        (uv, hovering_desktop, down_now)
    }

    /// Samples pointer position at ~50Hz between rendered frames so low-FPS wiping trails stay silky smooth.
    pub fn record_substep(
        &mut self,
        monitor: PixelRect,
        host_hwnd: HWND,
        layer: DesktopLayerHandles,
    ) {
        let (uv, hovering, down_now) = self.read_pointer(monitor, host_hwnd, layer);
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
                    (dx * dx + dy * dy) > 0.000_009 || self.sub_trail.len() < 2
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
        host_hwnd: HWND,
        layer: DesktopLayerHandles,
    ) -> DesktopPointerState {
        let (uv, hovering_desktop, down_now) = self.read_pointer(monitor, host_hwnd, layer);
        let clicked_desktop = down_now && !self.was_down && hovering_desktop;
        self.was_down = down_now;

        if clicked_desktop {
            self.last_click_uv = uv;
            self.last_click_at = Some(Instant::now());
            self.click_count = self.click_count.wrapping_add(1);
        }

        let prev_uv = self.prev_uv;
        self.prev_uv = uv;

        let mut trail = [[0.0f32; 4]; MAX_TRAIL_POINTS];
        let mut count = 0usize;
        if hovering_desktop {
            for &pt in self.sub_trail.iter().take(MAX_TRAIL_POINTS - 1) {
                trail[count] = pt;
                count += 1;
            }
            if count == 0 {
                trail[0] = [prev_uv[0], prev_uv[1], 1.0, if down_now { 1.0 } else { 0.0 }];
                count = 1;
            }
            trail[count] = [uv[0], uv[1], 1.0, if down_now { 1.0 } else { 0.0 }];
            count += 1;
        }
        self.sub_trail.clear();
        if hovering_desktop {
            self.sub_trail
                .push([uv[0], uv[1], 1.0, if down_now { 1.0 } else { 0.0 }]);
        }

        let click_age = self
            .last_click_at
            .map(|t| t.elapsed().as_secs_f32())
            .unwrap_or(999.0);

        DesktopPointerState {
            mouse_uv: uv,
            prev_mouse_uv: prev_uv,
            left_down: down_now && hovering_desktop,
            hovering_desktop,
            last_click_uv: self.last_click_uv,
            last_click_age_secs: click_age,
            click_count: self.click_count,
            trail,
            trail_count: count as u32,
        }
    }
}

fn is_point_on_exposed_desktop(
    pt: POINT,
    host_hwnd: HWND,
    layer: DesktopLayerHandles,
) -> bool {
    unsafe {
        let mut hwnd = WindowFromPoint(pt);
        if hwnd.is_null() {
            return false;
        }
        for _ in 0..4 {
            if hwnd == host_hwnd
                || hwnd == layer.worker_parent
                || hwnd == layer.progman
                || (!layer.defview.is_null() && hwnd == layer.defview)
            {
                return true;
            }
            let cls = class_name_of(hwnd);
            match cls.as_str() {
                "SHELLDLL_DefView" | "Progman" | "WorkerW" | "WallperWebHostWnd" => return true,
                "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" => return false,
                "SysListView32" => {
                    let parent = GetParent(hwnd);
                    if !parent.is_null() && class_name_of(parent) == "SHELLDLL_DefView" {
                        return true;
                    }
                }
                _ => {}
            }
            let parent = GetParent(hwnd);
            if parent.is_null() || parent == hwnd {
                break;
            }
            hwnd = parent;
        }
        false
    }
}
