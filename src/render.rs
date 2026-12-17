// ---------- assets, layout, frame compositing ----------
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::app::{AnimKind, App};
use crate::cat;

pub(crate) const BUBBLE_PNG: &[u8] = include_bytes!("../assets/bubble.png");

// ---------- layout ----------
pub const CELL_W: i32 = cat::CELL_W as i32;
pub const CELL_H: i32 = cat::CELL_H as i32;
pub const BUBBLE_H: i32 = 56;
pub const WIN_W: i32 = CELL_W;
pub const WIN_H: i32 = BUBBLE_H + CELL_H; // bubble headroom on top, cat cell at the bottom
pub const SPRITE_X: i32 = (WIN_W - CELL_W) / 2;
pub const SPRITE_Y: i32 = BUBBLE_H;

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

pub fn decode_png(data: &[u8]) -> (Vec<u32>, i32, i32) {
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

impl App {
    pub(crate) unsafe fn render(&mut self) {
        let pt_dst = POINT {
            x: self.x.round() as i32,
            y: self.y.round() as i32,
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
        let bubble_on = self.bubble_t > 0.0;
        let bubble_y = if bubble_on {
            ((self.desk.work.top as f32 - self.y).ceil() as i32).clamp(0, BUBBLE_H + 8)
        } else {
            0
        };
        // Skip pushing a frame identical to the one already on screen: above the
        // 60 fps animation frame rate most vsync ticks change nothing.
        let key: crate::app::RenderKey = (
            pt_dst.x,
            pt_dst.y,
            self.anim_kind,
            self.frame,
            flip,
            bubble_on,
            bubble_y,
        );
        if self.last_draw == Some(key) {
            return;
        }
        self.last_draw = Some(key);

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
            let by = ((self.desk.work.top as f32 - self.y).ceil() as i32).clamp(0, BUBBLE_H + 8);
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
}
