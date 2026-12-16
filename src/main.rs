#![windows_subsystem = "windows"]

mod cat;

use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::time::{Duration, Instant};

use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus,
};

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::Media::Audio::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::{
    CreateWaitableTimerExW, SetWaitableTimer, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, INFINITE,
    TIMER_ALL_ACCESS,
};
use windows_sys::Win32::UI::HiDpi::SetProcessDpiAwarenessContext;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

#[link(name = "winmm")]
extern "system" {
    fn timeBeginPeriod(uperiod: u32) -> u32;
    fn timeEndPeriod(uperiod: u32) -> u32;
}

#[link(
    name = "api-ms-win-core-winrt-l1-1-0.dll",
    kind = "raw-dylib",
    modifiers = "+verbatim"
)]
extern "system" {
    fn RoInitialize(init_type: i32) -> i32;
}

// ---------- media playback detection ----------
// Shared with a background thread that polls Windows media sessions (SMTC).
static MEDIA_PLAYING: AtomicBool = AtomicBool::new(false);
const MEDIA_POLL: Duration = Duration::from_millis(150);
const RO_INIT_MULTITHREADED: i32 = 1;

fn media_sessions_playing(manager: &GlobalSystemMediaTransportControlsSessionManager) -> bool {
    let Ok(sessions) = manager.GetSessions() else {
        return false;
    };
    for session in &sessions {
        if let Ok(info) = session.GetPlaybackInfo() {
            if let Ok(status) = info.PlaybackStatus() {
                if status == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing {
                    return true;
                }
            }
        }
    }
    false
}

fn spawn_media_watcher() {
    let _ = std::thread::Builder::new()
        .name("media-watch".into())
        .spawn(|| unsafe {
            RoInitialize(RO_INIT_MULTITHREADED);
            let mut manager: Option<GlobalSystemMediaTransportControlsSessionManager> = None;
            loop {
                if manager.is_none() {
                    manager =
                        GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
                            .ok()
                            .and_then(|op| op.get().ok());
                    if manager.is_none() {
                        MEDIA_PLAYING.store(false, Ordering::Relaxed);
                        std::thread::sleep(Duration::from_millis(800));
                        continue;
                    }
                }
                let playing = manager
                    .as_ref()
                    .map(media_sessions_playing)
                    .unwrap_or(false);
                MEDIA_PLAYING.store(playing, Ordering::Relaxed);
                std::thread::sleep(MEDIA_POLL);
            }
        });
}

// ---------- assets ----------
const BUBBLE_PNG: &[u8] = include_bytes!("../assets/bubble.png");
const OP_WAV: &[u8] = include_bytes!("../assets/op.wav");

// ---------- layout ----------
const CELL_W: i32 = cat::CELL_W as i32;
const CELL_H: i32 = cat::CELL_H as i32;
const BUBBLE_H: i32 = 56;
const WIN_W: i32 = CELL_W;
const WIN_H: i32 = BUBBLE_H + CELL_H; // bubble headroom on top, cat cell at the bottom
const SPRITE_X: i32 = (WIN_W - CELL_W) / 2;
const SPRITE_Y: i32 = BUBBLE_H;

const REACT_TIME: f32 = 0.57;
const BUBBLE_TIME: f32 = 0.72;
const HEADSET_TIME: f32 = 0.5; // put on / take off transition
const MEDIA_OFF_DELAY: f32 = 0.25; // ignore short gaps between tracks or while seeking

const GRAVITY: f32 = 2300.0;
const MAX_FALL: f32 = 1800.0;
const WALK_SPEED: f32 = 64.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Behavior {
    Idle,
    Walk,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum AnimKind {
    Idle,
    Walk,
    Drag,
    Fall,
    Reaction,
    Headphones,
    Dance,
    DragHp,
    FallHp,
    ReactionHp,
}

#[derive(Clone, Copy)]
struct Platform {
    left: f32,
    right: f32,
    top: f32,
}

struct Press {
    cursor: POINT,
    win_x: f32,
    win_y: f32,
    dragging: bool,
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

struct App {
    hwnd: HWND,
    mem_dc: HDC,
    dib: HBITMAP,
    old_obj: HGDIOBJ,
    bits: *mut u32,

    anims: cat::AnimSet,
    bubble: Vec<u32>,
    bubble_w: i32,
    bubble_h: i32,

    work: RECT,
    screen: RECT,
    platforms: Vec<Platform>,
    next_enum: Instant,
    last_tick: Instant,

    x: f32,
    y: f32,
    vy: f32,
    dir: i32,
    standing: bool,
    behavior: Behavior,
    next_decision: f32,
    rng: u32,

    press: Option<Press>,

    frame: usize,
    anim_kind: AnimKind,
    anim_phase: u8,
    reaction_t: f32,
    bubble_t: f32,

    media_playing: bool,
    media_off_t: f32,
    headset_t: f32,
}

// ---------- small helpers ----------
static GLOBAL: AtomicPtr<App> = AtomicPtr::new(null_mut());

#[inline]
fn blend_over(dst: &mut u32, s: u32) {
    let sa = s >> 24;
    if sa == 0 {
        return;
    }
    if sa == 255 {
        *dst = s;
        return;
    }
    let d = *dst;
    if d == 0 {
        *dst = s;
        return;
    }
    let da = d >> 24;
    let inv = 255 - sa;
    let r = ((s >> 16) & 255) + (((d >> 16) & 255) * inv) / 255;
    let g = ((s >> 8) & 255) + (((d >> 8) & 255) * inv) / 255;
    let b = (s & 255) + ((d & 255) * inv) / 255;
    let a = sa + (da * inv) / 255;
    *dst = (a << 24) | (r << 16) | (g << 8) | b;
}

fn decode_png(data: &[u8]) -> (Vec<u32>, i32, i32) {
    let img = image::load_from_memory(data)
        .expect("failed to decode embedded png")
        .to_rgba8();
    let (w, h) = img.dimensions();
    let mut out = Vec::with_capacity((w * h) as usize);
    for px in img.pixels() {
        let a = px[3] as u32;
        // premultiplied BGRA packed as 0xAARRGGBB (little-endian memory: B,G,R,A)
        let b = (px[2] as u32 * a) / 255;
        let g = (px[1] as u32 * a) / 255;
        let r = (px[0] as u32 * a) / 255;
        out.push((a << 24) | (r << 16) | (g << 8) | b);
    }
    (out, w as i32, h as i32)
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

impl App {
    fn rnd(&mut self) -> u32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        x
    }

    fn frand(&mut self) -> f32 {
        (self.rnd() & 0x00FF_FFFF) as f32 / 16_777_216.0
    }

    fn choose_behavior(&mut self) {
        let r = self.frand();
        if r < 0.40 {
            self.behavior = Behavior::Idle;
            self.next_decision = 1.5 + self.frand() * 3.5;
        } else {
            self.behavior = Behavior::Walk;
            self.next_decision = 2.0 + self.frand() * 4.0;
            if self.frand() < 0.55 {
                self.dir = if self.frand() < 0.5 { -1 } else { 1 };
            }
        }
    }

    fn floor_y(&self) -> f32 {
        // Taskbar at the bottom shrinks the work area bottom; for any other
        // taskbar position the work area bottom is the screen bottom itself.
        self.work.bottom.min(self.screen.bottom) as f32
    }

    unsafe fn refresh_work_area(&mut self) {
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

    fn support_top(&self, ax: f32, feet: f32) -> Option<f32> {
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

    unsafe fn enumerate_platforms(&mut self) {
        let mut ctx = EnumCtx {
            me: self.hwnd,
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

    fn land_or_fall(&mut self) {
        self.standing = false;
        self.vy = 0.0;
    }

    fn trigger_op(&mut self) {
        // Ignore clicks while the previous «оп!» is still playing (sound, jump and bubble),
        // so it is never cut off and restarted.
        if self.reaction_t > 0.0 || self.bubble_t > 0.0 {
            return;
        }
        unsafe {
            PlaySoundW(
                OP_WAV.as_ptr() as *const u16,
                null_mut(),
                SND_ASYNC | SND_MEMORY | SND_NODEFAULT,
            );
        }
        self.reaction_t = REACT_TIME;
        self.bubble_t = BUBBLE_TIME;
        self.behavior = Behavior::Idle;
        if self.next_decision < 1.0 {
            self.next_decision = 1.0;
        }
    }

    fn tick(&mut self) {
        let now = Instant::now();
        let dt = (now - self.last_tick).as_secs_f32().clamp(0.0, 0.05);
        self.last_tick = now;

        let dragging = self.press.as_ref().map(|p| p.dragging).unwrap_or(false);

        // Keep the work area fresh even while dragging; window enumeration is skipped
        // then because it would hitch the drag.
        if now >= self.next_enum {
            unsafe {
                self.refresh_work_area();
                if !dragging {
                    self.enumerate_platforms();
                }
            }
            self.next_enum = now + std::time::Duration::from_millis(220);
        }

        if self.reaction_t > 0.0 {
            self.reaction_t = (self.reaction_t - dt).max(0.0);
        }
        if self.bubble_t > 0.0 {
            self.bubble_t = (self.bubble_t - dt).max(0.0);
        }

        // ---- OS media playback -> headphones + dance ----
        if MEDIA_PLAYING.load(Ordering::Relaxed) {
            self.media_playing = true;
            self.media_off_t = 0.0;
        } else if self.media_playing {
            self.media_off_t += dt;
            if self.media_off_t >= MEDIA_OFF_DELAY {
                self.media_playing = false;
                self.media_off_t = 0.0;
            }
        }
        if self.standing && !dragging && self.reaction_t <= 0.0 {
            let target = if self.media_playing { 1.0 } else { 0.0 };
            let prev = self.headset_t;
            let step = dt / HEADSET_TIME;
            if self.headset_t < target {
                self.headset_t = (self.headset_t + step).min(target);
            } else if self.headset_t > target {
                self.headset_t = (self.headset_t - step).max(target);
            }
            if self.headset_t == 0.0 && prev > 0.0 {
                // finished taking the headphones off: go back to regular idle/walk
                self.behavior = Behavior::Idle;
                self.next_decision = 0.8 + self.frand() * 1.2;
            }
        }
        let music_mode = self.media_playing || self.headset_t > 0.0;

        if !dragging {
            let ax = self.x + WIN_W as f32 / 2.0;
            let feet = self.y + (SPRITE_Y + cat::FEET_Y) as f32;

            if self.standing {
                match self.support_top(ax, feet) {
                    None => {
                        // the window we were standing on moved or closed
                        self.land_or_fall();
                    }
                    Some(top) => {
                        if self.reaction_t <= 0.0 && self.press.is_none() && !music_mode {
                            self.next_decision -= dt;
                            if self.next_decision <= 0.0 {
                                self.choose_behavior();
                            }
                            if self.behavior == Behavior::Walk {
                                let mut nax = ax + self.dir as f32 * WALK_SPEED * dt;
                                let min_ax = self.screen.left as f32 + 26.0;
                                let max_ax = self.screen.right as f32 - 26.0;
                                if nax < min_ax {
                                    nax = min_ax;
                                    self.dir = 1;
                                }
                                if nax > max_ax {
                                    nax = max_ax;
                                    self.dir = -1;
                                }
                                let ahead = nax + self.dir as f32 * 9.0;
                                let still_supported = self.platforms.iter().any(|p| {
                                    ahead >= p.left + 2.0
                                        && ahead <= p.right - 2.0
                                        && (p.top - top).abs() <= 3.5
                                });
                                if still_supported {
                                    self.x = nax - WIN_W as f32 / 2.0;
                                } else if self.frand() < 0.62 {
                                    // turn around at the edge of the platform
                                    self.dir = -self.dir;
                                } else {
                                    // walk off the edge and fall onto whatever is below
                                    self.x = nax - WIN_W as f32 / 2.0;
                                    self.land_or_fall();
                                }
                            }
                        }
                        self.y = top - (SPRITE_Y + cat::FEET_Y) as f32;
                    }
                }
            } else {
                self.vy = (self.vy + GRAVITY * dt).min(MAX_FALL);
                let new_feet = feet + self.vy * dt;
                let cur_ax = self.x + WIN_W as f32 / 2.0;
                let mut land: Option<f32> = None;
                for p in &self.platforms {
                    if cur_ax >= p.left + 2.0
                        && cur_ax <= p.right - 2.0
                        && p.top >= feet - 0.5
                        && p.top <= new_feet + 0.5
                    {
                        land = Some(match land {
                            Some(t) => t.min(p.top),
                            None => p.top,
                        });
                    }
                }
                // The desktop floor always catches the cat, even if it was released
                // below the floor after the taskbar or a window moved.
                let floor_y = self.floor_y();
                if land.is_none()
                    && new_feet >= floor_y - 0.5
                    && cur_ax >= self.screen.left as f32
                    && cur_ax <= self.screen.right as f32
                {
                    land = Some(floor_y);
                }
                if let Some(top) = land {
                    self.y = top - (SPRITE_Y + cat::FEET_Y) as f32;
                    self.vy = 0.0;
                    self.standing = true;
                    self.next_decision = 0.4 + self.frand() * 1.8;
                    self.behavior = Behavior::Idle;
                } else {
                    self.y = new_feet - (SPRITE_Y + cat::FEET_Y) as f32;
                }
            }
        }

        // ---- animation frame selection ----
        // The pump ticks at ~120 Hz; each animation frame is shown for exactly
        // two ticks, i.e. a steady 60 fps with no beat/jitter from timer rounding.
        let hp = self.headset_t > 0.0;
        let kind = if self.reaction_t > 0.0 {
            if hp {
                AnimKind::ReactionHp
            } else {
                AnimKind::Reaction
            }
        } else if dragging {
            if hp {
                AnimKind::DragHp
            } else {
                AnimKind::Drag
            }
        } else if self.standing {
            if hp {
                if self.headset_t >= 1.0 && self.media_playing {
                    AnimKind::Dance
                } else {
                    AnimKind::Headphones
                }
            } else if self.behavior == Behavior::Idle {
                AnimKind::Idle
            } else {
                AnimKind::Walk
            }
        } else if hp {
            AnimKind::FallHp
        } else {
            AnimKind::Fall
        };
        if kind != self.anim_kind {
            self.anim_kind = kind;
            self.anim_phase = 0;
            self.frame = 0;
        }
        if kind == AnimKind::Headphones {
            // Forward when putting on, backward when taking off, tied to headset_t.
            let n = self.anims.headphones.len();
            self.frame = ((self.headset_t * (n - 1) as f32).round() as usize).min(n - 1);
        } else {
            self.anim_phase += 1;
            if self.anim_phase >= 2 {
                self.anim_phase = 0;
                let n = match kind {
                    AnimKind::Idle => self.anims.idle.len(),
                    AnimKind::Walk => self.anims.walk.len(),
                    AnimKind::Fall => self.anims.fall.len(),
                    AnimKind::Drag => self.anims.drag.len(),
                    AnimKind::Reaction => self.anims.reaction.len(),
                    AnimKind::Dance => self.anims.dance.len(),
                    AnimKind::FallHp => self.anims.fall_hp.len(),
                    AnimKind::DragHp => self.anims.drag_hp.len(),
                    AnimKind::ReactionHp => self.anims.reaction_hp.len(),
                    AnimKind::Headphones => unreachable!(),
                };
                self.frame = match kind {
                    AnimKind::Reaction | AnimKind::ReactionHp => (self.frame + 1).min(n - 1),
                    _ => (self.frame + 1) % n,
                };
            }
        }
    }

    unsafe fn render(&mut self) {
        let n = (WIN_W * WIN_H) as usize;
        let buf = std::slice::from_raw_parts_mut(self.bits, n);
        buf.fill(0);

        // current vector frame
        let pixels: &Vec<u32> = match self.anim_kind {
            AnimKind::Idle => &self.anims.idle[self.frame % self.anims.idle.len()],
            AnimKind::Walk => &self.anims.walk[self.frame % self.anims.walk.len()],
            AnimKind::Fall => &self.anims.fall[self.frame % self.anims.fall.len()],
            AnimKind::Drag => &self.anims.drag[self.frame % self.anims.drag.len()],
            AnimKind::Reaction => {
                &self.anims.reaction[self.frame.min(self.anims.reaction.len() - 1)]
            }
            AnimKind::Headphones => {
                &self.anims.headphones[self.frame.min(self.anims.headphones.len() - 1)]
            }
            AnimKind::Dance => &self.anims.dance[self.frame % self.anims.dance.len()],
            AnimKind::FallHp => &self.anims.fall_hp[self.frame % self.anims.fall_hp.len()],
            AnimKind::DragHp => &self.anims.drag_hp[self.frame % self.anims.drag_hp.len()],
            AnimKind::ReactionHp => {
                &self.anims.reaction_hp[self.frame.min(self.anims.reaction_hp.len() - 1)]
            }
        };
        let flip = self.dir < 0
            && matches!(
                self.anim_kind,
                AnimKind::Walk
                    | AnimKind::Fall
                    | AnimKind::Drag
                    | AnimKind::FallHp
                    | AnimKind::DragHp
            );
        for y in 0..CELL_H {
            let dy = SPRITE_Y + y;
            if dy < 0 || dy >= WIN_H {
                continue;
            }
            let srow_base = (y * CELL_W) as usize;
            let drow_base = (dy * WIN_W) as usize;
            for x in 0..CELL_W {
                let dx = SPRITE_X + x;
                if dx < 0 || dx >= WIN_W {
                    continue;
                }
                let sx = if flip { CELL_W - 1 - x } else { x };
                let s = pixels[srow_base + sx as usize];
                if s != 0 {
                    blend_over(&mut buf[drow_base + dx as usize], s);
                }
            }
        }

        // "оп!" bubble
        if self.bubble_t > 0.0 {
            let dw = self.bubble_w;
            let dh = self.bubble_h;
            let bx = (WIN_W - dw) / 2;
            let by = ((self.work.top as f32 - self.y).ceil() as i32).clamp(0, BUBBLE_H + 8);
            for y in 0..dh {
                let dy = by + y;
                if dy < 0 || dy >= WIN_H {
                    continue;
                }
                for x in 0..dw {
                    let dx = bx + x;
                    if dx < 0 || dx >= WIN_W {
                        continue;
                    }
                    let s = self.bubble[(y * dw + x) as usize];
                    if s != 0 {
                        blend_over(&mut buf[(dy * WIN_W + dx) as usize], s);
                    }
                }
            }
        }

        // push to the layered window
        let pt_dst = POINT {
            x: self.x.round() as i32,
            y: self.y.round() as i32,
        };
        let sz = SIZE {
            cx: WIN_W,
            cy: WIN_H,
        };
        let pt_src = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        UpdateLayeredWindow(
            self.hwnd,
            null_mut(),
            &pt_dst,
            &sz,
            self.mem_dc,
            &pt_src,
            0,
            &blend,
            ULW_ALPHA,
        );
    }

    unsafe fn on_press(&mut self) {
        let mut pt: POINT = zeroed();
        GetCursorPos(&mut pt);
        SetCapture(self.hwnd);
        if self.standing {
            self.behavior = Behavior::Idle;
            self.next_decision = self.next_decision.max(1.0);
        }
        self.press = Some(Press {
            cursor: pt,
            win_x: self.x,
            win_y: self.y,
            dragging: false,
        });
    }

    unsafe fn on_move(&mut self) {
        let floor_y = self.floor_y();
        let Some(p) = self.press.as_mut() else {
            return;
        };
        let mut pt: POINT = zeroed();
        GetCursorPos(&mut pt);
        let dx = pt.x - p.cursor.x;
        let dy = pt.y - p.cursor.y;
        if !p.dragging && (dx.abs() > 4 || dy.abs() > 4) {
            p.dragging = true;
        }
        if p.dragging {
            let minx = self.screen.left as f32 - 30.0;
            let maxx = self.screen.right as f32 - WIN_W as f32 + 30.0;
            // let the cat be pulled all the way to the top edge of the screen:
            // the top ~14px of the sprite cell is empty, so the ears touch the screen top here
            let miny = self.screen.top as f32 - (SPRITE_Y + cat::CAT_TOP) as f32 + 2.0;
            // never let the feet go below the floor, or the cat would drop off the screen
            let maxy = floor_y - (SPRITE_Y + cat::FEET_Y) as f32;
            self.x = (p.win_x + dx as f32).clamp(minx, maxx);
            self.y = (p.win_y + dy as f32).clamp(miny, maxy);
            self.standing = false;
            self.vy = 0.0;
        }
    }

    unsafe fn on_release(&mut self) {
        let was = self.press.take();
        ReleaseCapture();
        if let Some(p) = was {
            if p.dragging {
                self.standing = false;
                self.vy = 0.0;
                self.behavior = Behavior::Idle;
                self.next_decision = 1.0;
                // refresh platforms shortly after the drop without hitching the first fall frame
                self.next_enum = Instant::now() + Duration::from_millis(40);
            } else {
                self.trigger_op();
            }
        }
    }

    unsafe fn on_capture_lost(&mut self) {
        if let Some(p) = self.press.take() {
            if p.dragging {
                self.standing = false;
                self.vy = 0.0;
            }
        }
    }

    unsafe fn show_menu(&mut self) {
        let mut pt: POINT = zeroed();
        GetCursorPos(&mut pt);
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return;
        }
        let text: Vec<u16> = "Закрыть кота\0".encode_utf16().collect();
        AppendMenuW(menu, MF_STRING, 100, text.as_ptr());
        let cmd = TrackPopupMenu(
            menu,
            TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
            pt.x,
            pt.y,
            0,
            self.hwnd,
            null(),
        );
        DestroyMenu(menu);
        if cmd == 100 {
            DestroyWindow(self.hwnd);
        }
    }
}

unsafe extern "system" fn enum_windows_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = &mut *(lparam as *mut EnumCtx);
    if hwnd == ctx.me || IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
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
    let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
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

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let app = || -> Option<&'static mut App> {
        let p = GLOBAL.load(Ordering::Relaxed);
        if p.is_null() {
            None
        } else {
            Some(&mut *p)
        }
    };
    match msg {
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
        WM_LBUTTONDOWN => {
            if let Some(a) = app() {
                a.on_press();
            }
            0
        }
        WM_MOUSEMOVE => {
            if let Some(a) = app() {
                a.on_move();
            }
            0
        }
        WM_LBUTTONUP => {
            if let Some(a) = app() {
                a.on_release();
            }
            0
        }
        WM_CAPTURECHANGED => {
            if let Some(a) = app() {
                a.on_capture_lost();
            }
            0
        }
        WM_RBUTTONUP => {
            if let Some(a) = app() {
                a.show_menu();
            }
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

fn main() {
    unsafe {
        // per-monitor DPI awareness keeps window rects and our layered window in the same pixel space
        let _ = SetProcessDpiAwarenessContext(-4isize as *mut c_void);

        let screen = RECT {
            left: 0,
            top: 0,
            right: GetSystemMetrics(SM_CXSCREEN),
            bottom: GetSystemMetrics(SM_CYSCREEN),
        };
        let mut work: RECT = zeroed();
        SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut work as *mut RECT as *mut c_void, 0);
        if work.right <= work.left || work.bottom <= work.top {
            work = screen;
        }

        let hinstance: HINSTANCE = GetModuleHandleW(null());
        let class_name: Vec<u16> = "OpPetWindowClass\0".encode_utf16().collect();
        let title: Vec<u16> = "оп-пет\0".encode_utf16().collect();
        let hand = LoadCursorW(null_mut(), 32649 as *const u16); // IDC_HAND
        let wc = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: null_mut(),
            hCursor: hand,
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: class_name.as_ptr(),
        };
        RegisterClassW(&wc);

        // start on the desktop floor, near the right side
        let floor_y = work.bottom.min(screen.bottom) as f32;
        let start_x = (screen.right - 300) as f32;
        let start_y = floor_y - (SPRITE_Y + cat::FEET_Y) as f32;

        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
            start_x as i32,
            start_y as i32,
            WIN_W,
            WIN_H,
            null_mut(),
            null_mut(),
            hinstance,
            null(),
        );
        if hwnd.is_null() {
            return;
        }

        // back buffer: 32-bit top-down DIBSection selected into a memory DC
        let screen_dc = GetDC(null_mut());
        let mem_dc = CreateCompatibleDC(screen_dc);
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: WIN_W,
                biHeight: -WIN_H,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: [RGBQUAD {
                rgbBlue: 0,
                rgbGreen: 0,
                rgbRed: 0,
                rgbReserved: 0,
            }],
        };
        let mut bits_ptr: *mut c_void = null_mut();
        let dib = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits_ptr, null_mut(), 0);
        if dib.is_null() {
            return;
        }
        let old_obj = SelectObject(mem_dc, dib as HGDIOBJ);
        ReleaseDC(null_mut(), screen_dc);

        let anims = cat::build_anims();
        let (bubble, bubble_w, bubble_h) = decode_png(BUBBLE_PNG);

        let app = Box::new(App {
            hwnd,
            mem_dc,
            dib,
            old_obj,
            bits: bits_ptr as *mut u32,
            anims,
            bubble,
            bubble_w,
            bubble_h,
            work,
            screen,
            platforms: Vec::new(),
            next_enum: Instant::now(),
            last_tick: Instant::now(),
            x: start_x,
            y: start_y,
            vy: 0.0,
            dir: -1,
            standing: true,
            behavior: Behavior::Idle,
            next_decision: 1.2,
            rng: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.subsec_nanos())
                .unwrap_or(0x9E37_79B9)
                | 1,
            press: None,
            frame: 0,
            anim_kind: AnimKind::Idle,
            anim_phase: 0,
            reaction_t: 0.0,
            bubble_t: 0.0,
            media_playing: false,
            media_off_t: 0.0,
            headset_t: 0.0,
        });
        let raw = Box::into_raw(app);
        GLOBAL.store(raw, Ordering::Relaxed);
        let a = &mut *raw;
        a.enumerate_platforms();
        a.render();

        spawn_media_watcher();
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);

        // 120 Hz pump = exactly 2 ticks per 60 fps animation frame. A high-resolution
        // waitable timer gives sub-millisecond tick spacing (WM_TIMER was low priority
        // and ~15.6 ms granular, which made falling/dragging look choppy).
        timeBeginPeriod(1);
        const FRAME: Duration = Duration::from_nanos(8_333_333); // 120 Hz
        let timer = CreateWaitableTimerExW(
            null(),
            null(),
            CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
            TIMER_ALL_ACCESS as u32,
        );
        let mut next_frame = Instant::now();
        let mut msg: MSG = zeroed();
        'pump: loop {
            loop {
                if PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) == 0 {
                    break;
                }
                if msg.message == WM_QUIT {
                    break 'pump;
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            let a = &mut *raw;
            let now = Instant::now();
            if now >= next_frame {
                a.tick();
                a.render();
                next_frame += FRAME;
                let after = Instant::now();
                if next_frame < after {
                    next_frame = after + FRAME;
                }
                continue;
            }
            if !timer.is_null() {
                // FILETIME / waitable timer due times use 100 ns units
                let remaining_100ns = ((next_frame - now).as_nanos() as i64 / 100).max(50);
                let due = -remaining_100ns;
                SetWaitableTimer(timer, &due, 0, None, null_mut(), 0);
                MsgWaitForMultipleObjects(1, &timer, 0, INFINITE, QS_ALLINPUT);
            } else {
                let wait_ms = (((next_frame - now).as_micros() + 999) / 1000).max(1) as u32;
                MsgWaitForMultipleObjects(0, null(), 0, wait_ms, QS_ALLINPUT);
            }
        }
        if !timer.is_null() {
            CloseHandle(timer);
        }
        timeEndPeriod(1);

        // cleanup
        let raw = GLOBAL.swap(null_mut(), Ordering::Relaxed);
        if !raw.is_null() {
            let a = &mut *raw;
            SelectObject(a.mem_dc, a.old_obj);
            DeleteObject(a.dib as HGDIOBJ);
            DeleteDC(a.mem_dc);
            let _ = Box::from_raw(raw);
        }
    }
}
