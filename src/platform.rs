// ---------- platforms / desktop geometry ----------
use std::ffi::c_void;
use std::mem::{size_of, zeroed};

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy)]
pub struct Platform {
    pub left: f32,
    pub right: f32,
    pub top: f32,
}

struct WinInfo {
    rect: RECT,
    platform_ok: bool,
}

struct EnumCtx {
    me: HWND,
    work: RECT,
    wins: Vec<WinInfo>,
}

/// Screen geometry plus every surface the cat can stand on: visible window
/// tops (clipped by the windows above them in z-order) and the desktop floor.
pub struct Desk {
    pub work: RECT,
    pub screen: RECT,
    pub platforms: Vec<Platform>,
}

impl Desk {
    pub unsafe fn new() -> Desk {
        let mut desk = Desk {
            work: zeroed(),
            screen: zeroed(),
            platforms: Vec::new(),
        };
        desk.refresh();
        desk
    }

    pub fn floor_y(&self) -> f32 {
        // Taskbar at the bottom shrinks the work area bottom; for any other
        // taskbar position the work area bottom is the screen bottom itself.
        self.work.bottom.min(self.screen.bottom) as f32
    }

    pub unsafe fn refresh(&mut self) {
        self.screen = RECT {
            left: 0,
            top: 0,
            right: GetSystemMetrics(SM_CXSCREEN),
            bottom: GetSystemMetrics(SM_CYSCREEN),
        };
        let mut work: RECT = zeroed();
        SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut work as *mut RECT as *mut c_void, 0);
        if work.right <= work.left || work.bottom <= work.top {
            work = self.screen;
        }
        self.work = work;
    }

    pub fn support_top(&self, ax: f32, feet: f32) -> Option<f32> {
        let mut best: Option<f32> = None;
        for p in &self.platforms {
            if ax >= p.left + 2.0 && ax <= p.right - 2.0 && (p.top - feet).abs() <= 3.5 {
                best = Some(match best {
                    Some(t) => t.min(p.top),
                    None => p.top,
                });
            }
        }
        best
    }

    pub unsafe fn enumerate(&mut self, me: HWND) {
        let mut ctx = EnumCtx {
            me,
            work: self.work,
            wins: Vec::new(),
        };
        EnumWindows(Some(enum_windows_proc), &mut ctx as *mut EnumCtx as isize);

        let mut platforms: Vec<Platform> = Vec::new();
        // desktop floor: taskbar top when it sits at the bottom, otherwise the bottom edge of the screen
        platforms.push(Platform {
            left: self.screen.left as f32,
            right: self.screen.right as f32,
            top: self.floor_y(),
        });

        // EnumWindows returns top-level windows in z-order (topmost first).
        // A window can be a platform only where its top edge is not covered by any
        // window above it in z-order; windows fully behind another window disappear.
        let mut occluders: Vec<RECT> = Vec::new();
        for win in &ctx.wins {
            let r = win.rect;
            if win.platform_ok {
                let top = r.top;
                let mut segs: Vec<(i32, i32)> = vec![(
                    r.left.max(self.work.left),
                    r.right.min(self.work.right),
                )];
                for occ in &occluders {
                    if occ.top <= top && occ.bottom > top {
                        segs = subtract_interval(segs, occ.left, occ.right);
                        if segs.is_empty() {
                            break;
                        }
                    }
                }
                for (l, rr) in segs {
                    if rr - l >= 50 {
                        platforms.push(Platform {
                            left: l as f32,
                            right: rr as f32,
                            top: top as f32,
                        });
                    }
                }
            }
            occluders.push(r);
        }
        self.platforms = platforms;
    }
}

fn subtract_interval(segs: Vec<(i32, i32)>, a: i32, b: i32) -> Vec<(i32, i32)> {
    let mut out = Vec::new();
    for (l, r) in segs {
        if b <= l || a >= r {
            out.push((l, r));
            continue;
        }
        if a > l {
            out.push((l, a.min(r)));
        }
        if b < r {
            out.push((b.max(l), r));
        }
    }
    out
}

unsafe extern "system" fn enum_windows_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = &mut *(lparam as *mut EnumCtx);
    if hwnd == ctx.me || IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
        return 1;
    }
    let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
    // Click-through layered overlays (GPU/recording HUDs, tooltips, titlebar strips)
    // sit above normal windows without visually covering them, so they neither
    // provide a platform nor hide the windows underneath from the cat.
    if ex & WS_EX_LAYERED != 0 && ex & WS_EX_TRANSPARENT != 0 {
        return 1;
    }
    // skip cloaked UWP / virtual desktop windows
    let mut cloaked: u32 = 0;
    let hr = DwmGetWindowAttribute(
        hwnd,
        DWMWA_CLOAKED as u32,
        &mut cloaked as *mut u32 as *mut c_void,
        size_of::<u32>() as u32,
    );
    if hr >= 0 && cloaked != 0 {
        return 1;
    }

    let mut rect: RECT = zeroed();
    let hr = DwmGetWindowAttribute(
        hwnd,
        DWMWA_EXTENDED_FRAME_BOUNDS as u32,
        &mut rect as *mut RECT as *mut c_void,
        size_of::<RECT>() as u32,
    );
    if hr < 0 && GetWindowRect(hwnd, &mut rect) == 0 {
        return 1;
    }
    let w = rect.right - rect.left;
    let h = rect.bottom - rect.top;
    if w <= 0 || h <= 0 {
        return 1;
    }

    let has_title = GetWindowTextLengthW(hwnd) > 0;
    let is_tool = ex & WS_EX_TOOLWINDOW != 0;
    let clipped_w = rect.right.min(ctx.work.right) - rect.left.max(ctx.work.left);
    // a window whose top is at/above the top of the screen (maximized, or mostly off-screen)
    // leaves no room above it for the cat to stand, so it is not a usable platform
    let platform_ok = has_title
        && !is_tool
        && w >= 80
        && h >= 50
        && rect.top >= ctx.work.top + 8
        && clipped_w >= 60;

    // every visible window is kept as a potential occluder for windows below it
    ctx.wins.push(WinInfo { rect, platform_ok });
    1
}
