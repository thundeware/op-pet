// ---------- pet state machine, input handling, context menu ----------
use std::mem::zeroed;
use std::ptr::null;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::audio;
use crate::cat;
use crate::media;
use crate::platform::Desk;
use crate::render::{decode_png, BUBBLE_PNG, SPRITE_Y, WIN_W};
use crate::window::Surface;

const REACT_TIME: f32 = 0.57;
const BUBBLE_TIME: f32 = 0.72;
const HEADSET_TIME: f32 = 0.5; // put on / take off transition
const MEDIA_OFF_DELAY: f32 = 0.25; // ignore short gaps between tracks or while seeking

const GRAVITY: f32 = 2300.0;
const MAX_FALL: f32 = 1800.0;
const WALK_SPEED: f32 = 64.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Behavior {
    Idle,
    Walk,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum AnimKind {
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

struct Press {
    cursor: POINT,
    win_x: f32,
    win_y: f32,
    dragging: bool,
}

// last pushed layered-window state: (dst x, dst y, kind, frame, flip, bubble, bubble y)
pub(crate) type RenderKey = (i32, i32, AnimKind, usize, bool, bool, i32);

pub struct App {
    pub(crate) hwnd: HWND,
    pub(crate) mem_dc: HDC,
    pub dib: HBITMAP,
    pub old_obj: HGDIOBJ,
    pub(crate) bits: *mut u32,

    pub(crate) anims: cat::AnimSet,
    pub(crate) bubble: Vec<u32>,
    pub(crate) bubble_w: i32,
    pub(crate) bubble_h: i32,

    pub(crate) desk: Desk,
    next_enum: Instant,
    last_tick: Instant,

    pub(crate) x: f32,
    pub(crate) y: f32,
    vy: f32,
    pub(crate) dir: i32,
    standing: bool,
    behavior: Behavior,
    next_decision: f32,
    rng: u32,

    press: Option<Press>,

    pub(crate) frame: usize,
    pub(crate) anim_kind: AnimKind,
    anim_acc: f32,
    pub(crate) last_draw: Option<RenderKey>,
    reaction_t: f32,
    pub(crate) bubble_t: f32,

    media_playing: bool,
    media_off_t: f32,
    headset_t: f32,
}

impl App {
    pub fn new(surface: Surface, desk: Desk, start_x: f32, start_y: f32) -> App {
        let anims = cat::build_anims();
        let (bubble, bubble_w, bubble_h) = decode_png(BUBBLE_PNG);
        App {
            hwnd: surface.hwnd,
            mem_dc: surface.mem_dc,
            dib: surface.dib,
            old_obj: surface.old_obj,
            bits: surface.bits as *mut u32,
            anims,
            bubble,
            bubble_w,
            bubble_h,
            desk,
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
            anim_acc: 0.0,
            last_draw: None,
            reaction_t: 0.0,
            bubble_t: 0.0,
            media_playing: false,
            media_off_t: 0.0,
            headset_t: 0.0,
        }
    }

    /// Enumerate platforms and push the very first frame before the window is shown.
    pub(crate) unsafe fn start(&mut self) {
        self.desk.enumerate(self.hwnd);
        self.next_enum = Instant::now() + Duration::from_millis(220);
        self.render();
    }

    /// Refresh the work area and platforms when due. Called right after a
    /// composition so enumeration never eats into the pre-vsync render budget.
    pub(crate) fn poll_desktop(&mut self) {
        let now = Instant::now();
        if now < self.next_enum {
            return;
        }
        let dragging = self.press.as_ref().map(|p| p.dragging).unwrap_or(false);
        unsafe {
            self.desk.refresh();
            if !dragging {
                self.desk.enumerate(self.hwnd);
            }
        }
        self.next_enum = now + Duration::from_millis(220);
    }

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
            audio::play_op();
        }
        self.reaction_t = REACT_TIME;
        self.bubble_t = BUBBLE_TIME;
        self.behavior = Behavior::Idle;
        if self.next_decision < 1.0 {
            self.next_decision = 1.0;
        }
    }

    pub(crate) fn tick(&mut self, anim_step: f32) {
        let now = Instant::now();
        let dt = (now - self.last_tick).as_secs_f32().clamp(0.0, 0.05);
        self.last_tick = now;

        let dragging = self.press.as_ref().map(|p| p.dragging).unwrap_or(false);

        if self.reaction_t > 0.0 {
            self.reaction_t = (self.reaction_t - dt).max(0.0);
        }
        if self.bubble_t > 0.0 {
            self.bubble_t = (self.bubble_t - dt).max(0.0);
        }

        // ---- OS media playback -> headphones + dance ----
        if media::is_playing() {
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
                match self.desk.support_top(ax, feet) {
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
                                let min_ax = self.desk.screen.left as f32 + 26.0;
                                let max_ax = self.desk.screen.right as f32 - 26.0;
                                if nax < min_ax {
                                    nax = min_ax;
                                    self.dir = 1;
                                }
                                if nax > max_ax {
                                    nax = max_ax;
                                    self.dir = -1;
                                }
                                let ahead = nax + self.dir as f32 * 9.0;
                                let still_supported = self.desk.platforms.iter().any(|p| {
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
                for p in &self.desk.platforms {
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
                let floor_y = self.desk.floor_y();
                if land.is_none()
                    && new_feet >= floor_y - 0.5
                    && cur_ax >= self.desk.screen.left as f32
                    && cur_ax <= self.desk.screen.right as f32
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
        // The pump advances the animation by a fixed fraction of a 60 fps frame
        // per display tick, so OS timer jitter cannot turn into hold/skip pairs
        // while higher refresh rates still get evenly spaced animation frames.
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
            self.anim_acc = 0.0;
            self.frame = 0;
        }
        if kind == AnimKind::Headphones {
            // Forward when putting on, backward when taking off, tied to headset_t.
            let n = self.anims.headphones.len();
            self.frame = ((self.headset_t * (n - 1) as f32).round() as usize).min(n - 1);
        } else {
            self.anim_acc += anim_step.clamp(0.0, 4.0);
            while self.anim_acc >= 1.0 {
                self.anim_acc -= 1.0;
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

    pub(crate) unsafe fn on_press(&mut self) {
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

    pub(crate) unsafe fn on_move(&mut self) {
        let floor_y = self.desk.floor_y();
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
            let minx = self.desk.screen.left as f32 - 30.0;
            let maxx = self.desk.screen.right as f32 - WIN_W as f32 + 30.0;
            // let the cat be pulled all the way to the top edge of the screen:
            // the top ~14px of the sprite cell is empty, so the ears touch the screen top here
            let miny = self.desk.screen.top as f32 - (SPRITE_Y + cat::CAT_TOP) as f32 + 2.0;
            // never let the feet go below the floor, or the cat would drop off the screen
            let maxy = floor_y - (SPRITE_Y + cat::FEET_Y) as f32;
            self.x = (p.win_x + dx as f32).clamp(minx, maxx);
            self.y = (p.win_y + dy as f32).clamp(miny, maxy);
            self.standing = false;
            self.vy = 0.0;
        }
    }

    pub(crate) unsafe fn on_release(&mut self) {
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

    pub(crate) unsafe fn on_capture_lost(&mut self) {
        if let Some(p) = self.press.take() {
            if p.dragging {
                self.standing = false;
                self.vy = 0.0;
            }
        }
    }

    pub(crate) unsafe fn show_menu(&mut self) {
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
