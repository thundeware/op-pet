//! Vector "оп-кот": the cat is drawn as SVG (see `assets/cat.svg` for the static
//! reference copy) and animated by generating SVG poses that are rasterised with
//! resvg into small premultiplied BGRA frames at startup.

use std::f32::consts::PI;

pub const CELL_W: u32 = 168;
pub const CELL_H: u32 = 184;
/// The cat drawing itself is authored in a 144x150 box; it is centred
/// horizontally and shifted down inside the cell to leave room for the swinging
/// tail on the right and headroom for jumping.
const DRAW_W: f32 = 144.0;
const SHIFT_X: f32 = (CELL_W as f32 - DRAW_W) / 2.0;
const SHIFT_Y: f32 = 26.0;
/// Approximate top of the cat's head/headphones inside the cell (for screen clamping).
pub const CAT_TOP: i32 = 24;
/// Vertical position of the foot soles inside the cell (rest pose); the physics
/// uses this as the contact point on platforms.
pub const FEET_Y: i32 = 176;

const TAU: f32 = 2.0 * PI;

#[derive(Clone, Copy)]
pub struct Pose {
    pub tilt: f32,
    pub sx: f32,
    pub sy: f32,
    pub jump_dy: f32,
    pub head_rot: f32,
    pub head_dy: f32,
    pub tail_rot: f32,
    pub arm_l: f32,
    pub arm_r: f32,
    pub foot_l_dx: f32,
    pub foot_l_dy: f32,
    pub foot_l_rot: f32,
    pub foot_r_dx: f32,
    pub foot_r_dy: f32,
    pub foot_r_rot: f32,
    pub blink: f32,
    pub eye_wide: f32,
    pub mouth_open: f32,
    /// Headphone placement: 0.0 = not visible, 1.0 = worn on the head.
    pub headphones: f32,
}

impl Default for Pose {
    fn default() -> Self {
        Pose {
            tilt: 0.0,
            sx: 1.0,
            sy: 1.0,
            jump_dy: 0.0,
            head_rot: 0.0,
            head_dy: 0.0,
            tail_rot: 0.0,
            arm_l: 4.0,
            arm_r: -4.0,
            foot_l_dx: 0.0,
            foot_l_dy: 0.0,
            foot_l_rot: 0.0,
            foot_r_dx: 0.0,
            foot_r_dy: 0.0,
            foot_r_rot: 0.0,
            blink: 0.0,
            eye_wide: 0.0,
            mouth_open: 0.0,
            headphones: 0.0,
        }
    }
}

fn clamp01(v: f32) -> f32 {
    v.clamp(0.0, 1.0)
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = clamp01((x - a) / (b - a));
    t * t * (3.0 - 2.0 * t)
}

fn pads_opacity(angle: f32) -> f32 {
    clamp01((angle.abs() - 45.0) / 35.0)
}

// ---------------------------------------------------------------------------
// poses (p is normalised phase 0..1)
// ---------------------------------------------------------------------------

pub fn pose_idle(p: f32) -> Pose {
    let a = TAU * p;
    let breath = a.sin();
    // one blink per loop around p = 0.62
    let mut blink = 0.0;
    let b0 = 0.56;
    let b1 = 0.68;
    if p > b0 && p < b1 {
        let t = (p - b0) / (b1 - b0);
        blink = (PI * t).sin();
    }
    Pose {
        sx: 1.0 + 0.010 * breath,
        sy: 1.0 + 0.016 * breath,
        head_dy: -1.2 * breath,
        head_rot: 1.6 * (a - 0.5).sin(),
        tail_rot: 11.0 * (a + 0.4).sin(),
        arm_l: 5.0 + 3.5 * (a + 0.2).sin(),
        arm_r: -(5.0 + 3.5 * (a + 1.0).sin()),
        blink,
        ..Pose::default()
    }
}

pub fn pose_walk(p: f32) -> Pose {
    let a = TAU * p;
    let s = a.sin();
    let lift_l = s.max(0.0);
    let lift_r = (-s).max(0.0);
    let bob = (2.0 * a).sin().abs();
    Pose {
        tilt: 2.6 * s,
        sx: 1.0 + 0.015 * (2.0 * a).sin(),
        sy: 1.0 - 0.012 * bob,
        jump_dy: -2.2 * bob,
        head_rot: -1.8 * s,
        head_dy: -0.8 * bob,
        tail_rot: 7.0 + 15.0 * (2.0 * a + 0.4).sin(),
        arm_l: 20.0 + 14.0 * s,
        arm_r: -(20.0 - 14.0 * s),
        foot_l_dx: 2.0 * s,
        foot_l_dy: -5.5 * lift_l,
        foot_l_rot: 10.0 * lift_l,
        foot_r_dx: -2.0 * s,
        foot_r_dy: -5.5 * lift_r,
        foot_r_rot: -10.0 * lift_r,
        ..Pose::default()
    }
}

pub fn pose_fall(p: f32) -> Pose {
    let a = TAU * p;
    let s = a.sin();
    let c = (2.0 * a).sin();
    Pose {
        tilt: 6.0 * s,
        sx: 0.985,
        sy: 1.035,
        jump_dy: 0.0,
        head_rot: -3.0 * s,
        head_dy: -1.0,
        tail_rot: 22.0 * c,
        arm_l: 128.0 + 20.0 * s,
        arm_r: -(128.0 - 20.0 * s),
        foot_l_dx: 1.5,
        foot_l_dy: -2.0 + 3.0 * s,
        foot_l_rot: 12.0 * s,
        foot_r_dx: -1.5,
        foot_r_dy: -2.0 - 3.0 * s,
        foot_r_rot: -12.0 * s,
        mouth_open: 0.55 + 0.25 * c,
        eye_wide: 0.15,
        ..Pose::default()
    }
}

pub fn pose_drag(p: f32) -> Pose {
    let a = TAU * p;
    let s = a.sin();
    let ds = (2.0 * a).sin();
    Pose {
        tilt: 4.0 * s,
        sx: 1.0,
        sy: 1.025,
        jump_dy: -1.0,
        head_rot: 2.6 * (a + 0.5).sin(),
        tail_rot: 18.0 * ds,
        arm_l: 132.0 + 13.0 * ds,
        arm_r: -(132.0 - 13.0 * ds),
        foot_l_dx: 2.0,
        foot_l_dy: 1.0 + 2.5 * ds,
        foot_l_rot: 10.0 * ds,
        foot_r_dx: -2.0,
        foot_r_dy: 1.0 - 2.5 * ds,
        foot_r_rot: -10.0 * ds,
        mouth_open: 0.25 + 0.15 * ds,
        ..Pose::default()
    }
}

/// Puts the headphones on: raises the paws, lifts the headphones onto the head,
/// then lowers the arms. Played forwards to put them on and backwards to take them off.
pub fn pose_headphones(p: f32) -> Pose {
    let p = clamp01(p);
    let lift = smoothstep(0.0, 0.42, p);
    let lower = smoothstep(0.78, 1.0, p);
    let arms_up = lift * (1.0 - lower);
    let place = smoothstep(0.10, 0.78, p);
    let sway = (PI * p).sin();
    Pose {
        sx: 1.0 + 0.012 * arms_up,
        sy: 1.0 - 0.012 * arms_up,
        head_dy: -1.1 * arms_up,
        head_rot: 1.6 * sway * arms_up,
        tail_rot: 8.0 * sway,
        arm_l: 6.0 + 146.0 * arms_up,
        arm_r: -(6.0 + 146.0 * arms_up),
        foot_l_dx: 1.5 * arms_up,
        foot_r_dx: -1.5 * arms_up,
        headphones: place,
        mouth_open: 0.18 * arms_up,
        ..Pose::default()
    }
}

/// Loop of the cat dancing while wearing headphones: sways to the beat, bounces,
/// raises its paws alternately, taps its feet and swishes its tail.
pub fn pose_dance(p: f32) -> Pose {
    let a = TAU * p;
    let sway = a.sin();
    let beat = (2.0 * a).sin();
    let hop = (2.0 * a).sin().max(0.0);
    let lift_l = sway.max(0.0);
    let lift_r = (-sway).max(0.0);
    let mut blink = 0.0;
    if p > 0.72 && p < 0.80 {
        blink = (PI * (p - 0.72) / 0.08).sin();
    }
    Pose {
        tilt: 7.5 * sway,
        sx: 1.0 + 0.018 * beat,
        sy: 1.0 - 0.022 * beat,
        jump_dy: -2.0 - 4.0 * hop,
        head_rot: 5.0 * (a + 0.4).sin(),
        head_dy: -1.5 * hop,
        tail_rot: 18.0 * (2.0 * a + 0.7).sin(),
        arm_l: 84.0 + 54.0 * sway,
        arm_r: -(84.0 - 54.0 * sway),
        foot_l_dx: 3.0 * sway,
        foot_l_dy: -5.0 * lift_l,
        foot_l_rot: 14.0 * lift_l,
        foot_r_dx: -3.0 * sway,
        foot_r_dy: -5.0 * lift_r,
        foot_r_rot: -14.0 * lift_r,
        blink,
        eye_wide: 0.06,
        mouth_open: 0.28 + 0.28 * beat.max(0.0),
        headphones: 1.0,
        ..Pose::default()
    }
}

fn with_headphones(mut pose: Pose) -> Pose {
    pose.headphones = 1.0;
    // The headphone band sits a little higher than the ears, so trim the jump
    // height of the reaction variant to keep it inside the sprite cell.
    pose.jump_dy = pose.jump_dy.max(-12.0);
    pose
}

/// Reaction to a click ("оп!"): a bouncy jump with arms flung out and an open mouth.
pub fn pose_reaction(p: f32) -> Pose {
    let p = clamp01(p);
    let arc = (PI * p).sin(); // 0 -> 1 -> 0
    let wob = (TAU * p).sin();
    Pose {
        tilt: 0.0,
        sx: 1.0 - 0.025 * arc,
        sy: 1.0 + 0.055 * arc,
        jump_dy: -17.0 * arc,
        head_rot: -2.0 * wob,
        head_dy: -1.0 * arc,
        tail_rot: 24.0 * wob * arc,
        arm_l: 95.0 + 48.0 * arc,
        arm_r: -(95.0 + 48.0 * arc),
        foot_l_dx: 2.5 * arc,
        foot_l_dy: -4.0 * arc,
        foot_l_rot: 14.0 * arc,
        foot_r_dx: -2.5 * arc,
        foot_r_dy: -4.0 * arc,
        foot_r_rot: -14.0 * arc,
        blink: 0.0,
        eye_wide: 0.18 * arc,
        mouth_open: 0.25 + 0.75 * arc,
        ..Pose::default()
    }
}

// ---------------------------------------------------------------------------
// SVG
// ---------------------------------------------------------------------------

fn arm_svg(x: f32, y: f32, angle: f32) -> String {
    let pads = pads_opacity(angle);
    let pads_svg = if pads > 0.01 {
        format!(
            r##"<g opacity="{pads:.2}">
              <ellipse cx="0" cy="23.2" rx="4.7" ry="3.7" fill="#F58FA0" stroke="#B55A6C" stroke-width="0.9"/>
              <circle cx="-4.2" cy="18.0" r="1.8" fill="#F58FA0" stroke="#B55A6C" stroke-width="0.7"/>
              <circle cx="0" cy="16.2" r="1.8" fill="#F58FA0" stroke="#B55A6C" stroke-width="0.7"/>
              <circle cx="4.2" cy="18.0" r="1.8" fill="#F58FA0" stroke="#B55A6C" stroke-width="0.7"/>
            </g>"##,
            pads = pads
        )
    } else {
        String::new()
    };
    format!(
        r##"<g transform="translate({x:.2} {y:.2}) rotate({angle:.2})">
          <path d="M 0 -1.5 C 5 -1.5 8.6 1.5 9.2 6.5 C 9.9 12.5 9.9 20 6.6 25.6 C 3.3 30.4 -3.3 30.4 -6.6 25.6 C -9.9 20 -9.9 12.5 -9.2 6.5 C -8.6 1.5 -5 -1.5 0 -1.5 Z"
                fill="url(#armGrad)" stroke="#6B3410" stroke-width="2.2" stroke-linejoin="round"/>
          <path d="M -5.5 8 C -7 12 -7 17 -5 21" fill="none" stroke="#D2691A" stroke-width="2.4" stroke-linecap="round" opacity="0.75"/>
          {pads_svg}
        </g>"##,
        x = x,
        y = y,
        angle = angle,
        pads_svg = pads_svg
    )
}

fn foot_svg(cx: f32, dx: f32, dy: f32, rot: f32) -> String {
    format!(
        r##"<g transform="translate({cx:.2} 140.5) translate({dx:.2} {dy:.2}) rotate({rot:.2})">
          <ellipse cx="0" cy="0" rx="12.6" ry="8.6" fill="url(#footGrad)" stroke="#6B3410" stroke-width="2.2"/>
          <ellipse cx="-5.2" cy="4.4" rx="2.5" ry="2.9" fill="#FFEBC9"/>
          <ellipse cx="0.2" cy="5.0" rx="2.7" ry="3.1" fill="#FFEBC9"/>
          <ellipse cx="5.6" cy="4.4" rx="2.5" ry="2.9" fill="#FFEBC9"/>
        </g>"##,
        cx = cx,
        dx = dx,
        dy = dy,
        rot = rot
    )
}

fn headphones_band_svg(hp: f32) -> String {
    if hp <= 0.01 {
        return String::new();
    }
    let hp = clamp01(hp);
    let dy = (1.0 - hp) * 34.0;
    let scale = 0.35 + 0.65 * hp;
    let opacity = clamp01(hp * 3.0);
    format!(
        r##"<g transform="translate(0 {dy:.2}) translate(72 54) scale({scale:.3}) translate(-72 -54)" opacity="{opacity:.2}">
          <path d="M 36 51 C 31 17 43 3 72 3 C 101 3 113 17 108 51" fill="none" stroke="#243454" stroke-width="9" stroke-linecap="round"/>
          <path d="M 36 51 C 31 17 43 3 72 3 C 101 3 113 17 108 51" fill="none" stroke="#4D73B8" stroke-width="4.4" stroke-linecap="round"/>
          <path d="M 35.84 24.15 C 37.0 19.7 39.2 15.4 42.3 12.1 C 45.2 9.1 48.8 6.9 52.6 5.4 C 56.9 3.7 61.5 3.0 66.1 2.6" fill="none" stroke="#9CBCEB" stroke-width="2" stroke-linecap="round" opacity="0.8"/>
        </g>"##,
        dy = dy,
        scale = scale,
        opacity = opacity
    )
}

fn headphones_cups_svg(hp: f32) -> String {
    if hp <= 0.01 {
        return String::new();
    }
    let hp = clamp01(hp);
    let dy = (1.0 - hp) * 34.0;
    let scale = 0.35 + 0.65 * hp;
    let opacity = clamp01(hp * 3.0);
    format!(
        r##"<g transform="translate(0 {dy:.2}) translate(72 54) scale({scale:.3}) translate(-72 -54)" opacity="{opacity:.2}">
          <g transform="translate(35 53) rotate(-4)">
            <rect x="-11" y="-16" width="22" height="32" rx="11" fill="#243454" stroke="#1B2740" stroke-width="2.2"/>
            <rect x="-8.4" y="-13.4" width="16.8" height="26.8" rx="8.4" fill="url(#hpGrad)" stroke="#2C3E68" stroke-width="1.2"/>
            <rect x="3.2" y="-10" width="5.8" height="20" rx="2.9" fill="#223255" opacity="0.85"/>
            <path d="M -5 -9 C -6.5 -4 -6.5 4 -5 9" fill="none" stroke="#A9C6F2" stroke-width="1.5" stroke-linecap="round" opacity="0.75"/>
          </g>
          <g transform="translate(109 53) rotate(4)">
            <rect x="-11" y="-16" width="22" height="32" rx="11" fill="#243454" stroke="#1B2740" stroke-width="2.2"/>
            <rect x="-8.4" y="-13.4" width="16.8" height="26.8" rx="8.4" fill="url(#hpGrad)" stroke="#2C3E68" stroke-width="1.2"/>
            <rect x="-9" y="-10" width="5.8" height="20" rx="2.9" fill="#223255" opacity="0.85"/>
            <path d="M 5 -9 C 6.5 -4 6.5 4 5 9" fill="none" stroke="#A9C6F2" stroke-width="1.5" stroke-linecap="round" opacity="0.75"/>
          </g>
        </g>"##,
        dy = dy,
        scale = scale,
        opacity = opacity
    )
}

fn eye_svg(cx: f32, cy: f32, blink: f32, wide: f32) -> String {
    let open = (1.0 - blink).max(0.06);
    let stretch = 1.0 + 0.12 * wide;
    let lid = if blink > 0.55 {
        format!(
            r##"<path d="M {x0:.2} {y:.2} Q {cx:.2} {y2:.2} {x1:.2} {y:.2}" fill="none" stroke="#6B3410" stroke-width="2.2" stroke-linecap="round" opacity="{o:.2}"/>"##,
            x0 = cx - 6.8,
            x1 = cx + 6.8,
            cx = cx,
            y = cy + 0.5,
            y2 = cy + 3.6,
            o = clamp01((blink - 0.55) / 0.25)
        )
    } else {
        String::new()
    };
    format!(
        r##"<g transform="translate({cx:.2} {cy:.2}) scale(1 {sy:.3})">
          <ellipse cx="0" cy="0" rx="7.3" ry="8.3" fill="#2A1509"/>
          <ellipse cx="0" cy="2.4" rx="5.2" ry="5.0" fill="#A05E22"/>
          <ellipse cx="0" cy="-0.4" rx="5.6" ry="{inner_ry:.2}" fill="#24120A"/>
          <circle cx="-2.5" cy="-2.8" r="2.3" fill="#FFFFFF"/>
          <circle cx="2.6" cy="2.5" r="1.05" fill="#FFFFFF" opacity="0.85"/>
        </g>{lid}"##,
        cx = cx,
        cy = cy,
        sy = open * stretch,
        inner_ry = 6.1 * stretch,
        lid = lid
    )
}

/// Builds the full SVG document for a pose. `w`/`h` are the pixmap dimensions;
/// the cat is authored at 144x172 logical units and scaled if necessary.
pub fn build_svg(pose: &Pose, w: u32, h: u32) -> String {
    let p = pose;
    let eye_l = eye_svg(57.5, 51.5, p.blink, p.eye_wide);
    let eye_r = eye_svg(86.5, 51.5, p.blink, p.eye_wide);
    let hp_band = headphones_band_svg(p.headphones);
    let hp_cups = headphones_cups_svg(p.headphones);

    let mouth = if p.mouth_open > 0.22 {
        let rx = 2.6 + 1.6 * p.mouth_open;
        let ry = 1.0 + 3.0 * p.mouth_open;
        format!(
            r##"<ellipse cx="72" cy="69.6" rx="{rx:.2}" ry="{ry:.2}" fill="#5C2815" stroke="#6B3410" stroke-width="1.4"/>
               <ellipse cx="72" cy="{ty:.2}" rx="{trx:.2}" ry="{try_:.2}" fill="#E77C86" opacity="0.85"/>"##,
            rx = rx,
            ry = ry,
            ty = 69.6 + ry * 0.35,
            trx = rx * 0.55,
            try_ = ry * 0.38
        )
    } else {
        r##"<path d="M 65.2 67.4 Q 68.6 71.6 72 67.8 Q 75.4 71.6 78.8 67.4" fill="none" stroke="#6B3410" stroke-width="2.0" stroke-linecap="round"/>"##.to_string()
    };

    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}">
  <defs>
    <linearGradient id="bodyGrad" x1="0" y1="62" x2="0" y2="140" gradientUnits="userSpaceOnUse">
      <stop offset="0" stop-color="#FBB664"/>
      <stop offset="0.55" stop-color="#F3993F"/>
      <stop offset="1" stop-color="#E7812B"/>
    </linearGradient>
    <linearGradient id="headGrad" x1="0" y1="18" x2="0" y2="86" gradientUnits="userSpaceOnUse">
      <stop offset="0" stop-color="#FDBE72"/>
      <stop offset="0.6" stop-color="#F49A42"/>
      <stop offset="1" stop-color="#EB8732"/>
    </linearGradient>
    <linearGradient id="bellyGrad" x1="0" y1="80" x2="0" y2="138" gradientUnits="userSpaceOnUse">
      <stop offset="0" stop-color="#FFF7E6"/>
      <stop offset="0.6" stop-color="#FBECCF"/>
      <stop offset="1" stop-color="#F2DCB6"/>
    </linearGradient>
    <linearGradient id="muzzleGrad" x1="0" y1="54" x2="0" y2="80" gradientUnits="userSpaceOnUse">
      <stop offset="0" stop-color="#FFF9EC"/>
      <stop offset="1" stop-color="#F7E4C2"/>
    </linearGradient>
    <linearGradient id="armGrad" x1="0" y1="0" x2="0" y2="30" gradientUnits="userSpaceOnUse">
      <stop offset="0" stop-color="#F8A54E"/>
      <stop offset="1" stop-color="#EC8B33"/>
    </linearGradient>
    <linearGradient id="footGrad" x1="0" y1="-9" x2="0" y2="9" gradientUnits="userSpaceOnUse">
      <stop offset="0" stop-color="#F6A049"/>
      <stop offset="1" stop-color="#E9852E"/>
    </linearGradient>
    <linearGradient id="earGrad" x1="0" y1="6" x2="0" y2="34" gradientUnits="userSpaceOnUse">
      <stop offset="0" stop-color="#F9AB5A"/>
      <stop offset="1" stop-color="#EC8B34"/>
    </linearGradient>
    <linearGradient id="tailGrad" x1="104" y1="130" x2="138" y2="100" gradientUnits="userSpaceOnUse">
      <stop offset="0" stop-color="#EE8F39"/>
      <stop offset="1" stop-color="#F7A64F"/>
    </linearGradient>
    <linearGradient id="hpGrad" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0" stop-color="#6E9AE6"/>
      <stop offset="0.55" stop-color="#4B74BC"/>
      <stop offset="1" stop-color="#34538F"/>
    </linearGradient>
    <clipPath id="bodyClip">
      <path d="M 72 64 C 97 64 115 82 115 106 C 115 126 97 137 72 137 C 47 137 29 126 29 106 C 29 82 47 64 72 64 Z"/>
    </clipPath>
    <clipPath id="headClip">
      <path d="M 72 19 C 94 19 110 34 110 54 C 110 70 98 84 72 84 C 46 84 34 70 34 54 C 34 34 50 19 72 19 Z"/>
    </clipPath>
  </defs>

  <g transform="translate({xshift:.1} {shift:.1})">
    <g transform="translate(72 147) rotate({tilt:.2}) scale({sx:.3} {sy:.3}) translate(-72 -147)">
      <g transform="translate(0 {jump_dy:.2})">

        <!-- tail (behind everything) -->
        <g transform="rotate({tail_rot:.2} 106 126)">
          <path d="M 106 126 C 124 134 140 122 134 102" fill="none" stroke="#6B3410" stroke-width="16" stroke-linecap="round"/>
          <path d="M 106 126 C 124 134 140 122 134 102" fill="none" stroke="url(#tailGrad)" stroke-width="11.6" stroke-linecap="round"/>
          <path d="M 113 131 L 117 124 M 121 131 L 124 123 M 130 125 L 127 118 M 135 114 L 130 112"
                fill="none" stroke="#D2691A" stroke-width="3.6" stroke-linecap="round"/>
          <circle cx="134.2" cy="101.8" r="6.4" fill="#FFF3DA" stroke="#6B3410" stroke-width="2.2"/>
        </g>

        <!-- feet (under the body) -->
        {foot_l}
        {foot_r}

        <!-- body -->
        <path d="M 72 64 C 97 64 115 82 115 106 C 115 126 97 137 72 137 C 47 137 29 126 29 106 C 29 82 47 64 72 64 Z"
              fill="url(#bodyGrad)" stroke="#6B3410" stroke-width="2.4"/>
        <g clip-path="url(#bodyClip)">
          <path d="M 29 92 C 35 96 41 96 46 93 M 28 105 C 35 108 42 107 47 103 M 30 118 C 36 120 43 118 48 114"
                fill="none" stroke="#CF6617" stroke-width="4.2" stroke-linecap="round" opacity="0.9"/>
          <path d="M 115 92 C 109 96 103 96 98 93 M 116 105 C 109 108 102 107 97 103 M 114 118 C 108 120 101 118 96 114"
                fill="none" stroke="#CF6617" stroke-width="4.2" stroke-linecap="round" opacity="0.9"/>
          <!-- belly -->
          <path d="M 55 84 C 61 78.5 67 79 72 84 C 77 79 83 78.5 89 84 C 100 94 102 112 94 124 C 86 135 58 135 50 124 C 42 112 44 94 55 84 Z"
                fill="url(#bellyGrad)" stroke="#D8A96C" stroke-width="1.2"/>
          <path d="M 60 93 Q 62 99 67 97 M 84 93 Q 82 99 77 97 M 67 112 Q 71 117 72 110 Q 74 117 78 112"
                fill="none" stroke="#E6C99A" stroke-width="1.6" stroke-linecap="round" opacity="0.9"/>
          <ellipse cx="72" cy="132" rx="17" ry="4" fill="#E3C391" opacity="0.45"/>
        </g>

        <!-- arms (in front of the body, behind the head) -->
        {arm_l}
        {arm_r}

        <!-- head -->
        <g transform="translate(0 {head_dy:.2}) rotate({head_rot:.2} 72 82)">
          {hp_band}
          <!-- ears -->
          <path d="M 40 34 L 43 7 L 63 24 Z" fill="url(#earGrad)" stroke="#6B3410" stroke-width="2.4" stroke-linejoin="round"/>
          <path d="M 45.4 28.6 L 47.2 13.4 L 58 23.4 Z" fill="#F9A8A0"/>
          <path d="M 104 34 L 101 7 L 81 24 Z" fill="url(#earGrad)" stroke="#6B3410" stroke-width="2.4" stroke-linejoin="round"/>
          <path d="M 98.6 28.6 L 96.8 13.4 L 86 23.4 Z" fill="#F9A8A0"/>

          <!-- head -->
          <path d="M 72 19 C 94 19 110 34 110 54 C 110 70 98 84 72 84 C 46 84 34 70 34 54 C 34 34 50 19 72 19 Z"
                fill="url(#headGrad)" stroke="#6B3410" stroke-width="2.4"/>
          <g clip-path="url(#headClip)">
            <path d="M 72 19 L 72 33 M 65.6 20 L 63.8 33 M 78.4 20 L 80.2 33"
                  fill="none" stroke="#CF6617" stroke-width="3.6" stroke-linecap="round"/>
            <path d="M 34 46 L 43 49 M 34 54 L 43 54 M 34 62 L 42 60 M 110 46 L 101 49 M 110 54 L 101 54 M 110 62 L 102 60"
                  fill="none" stroke="#CF6617" stroke-width="3.4" stroke-linecap="round" opacity="0.9"/>
            <ellipse cx="46.5" cy="65" rx="5.6" ry="3.1" fill="#F07F5B" opacity="0.33"/>
            <ellipse cx="97.5" cy="65" rx="5.6" ry="3.1" fill="#F07F5B" opacity="0.33"/>
          </g>

          <!-- muzzle -->
          <ellipse cx="63.5" cy="66.5" rx="11.6" ry="10.2" fill="url(#muzzleGrad)"/>
          <ellipse cx="80.5" cy="66.5" rx="11.6" ry="10.2" fill="url(#muzzleGrad)"/>
          <ellipse cx="72" cy="72.8" rx="14.2" ry="8.8" fill="url(#muzzleGrad)"/>
          <ellipse cx="72" cy="78.4" rx="12.5" ry="3.2" fill="#E2C595" opacity="0.55"/>

          <!-- eyes -->
          {eye_l}
          {eye_r}

          <!-- nose -->
          <path d="M 68.4 59.4 Q 72 57.4 75.6 59.4 Q 75.6 63.1 72 64.8 Q 68.4 63.1 68.4 59.4 Z"
                fill="#F58C9B" stroke="#99503F" stroke-width="1.5" stroke-linejoin="round"/>
          <ellipse cx="70.6" cy="60.2" rx="1.3" ry="0.8" fill="#FFFFFF" opacity="0.6"/>

          <!-- mouth -->
          {mouth}

          <!-- whiskers -->
          <path d="M 49 62.5 Q 36 58.5 25 57.5 M 48 66.5 Q 35 66.5 23 67.5 M 49 70.5 Q 37 73.5 27 77.5"
                fill="none" stroke="#7A4A24" stroke-width="1.35" stroke-linecap="round" opacity="0.8"/>
          <path d="M 95 62.5 Q 108 58.5 119 57.5 M 96 66.5 Q 109 66.5 121 67.5 M 95 70.5 Q 107 73.5 117 77.5"
                fill="none" stroke="#7A4A24" stroke-width="1.35" stroke-linecap="round" opacity="0.8"/>

          <!-- headphones ear cups -->
          {hp_cups}
        </g>

      </g>
    </g>
  </g>
</svg>"##,
        w = w,
        h = h,
        xshift = SHIFT_X,
        shift = SHIFT_Y,
        tilt = p.tilt,
        sx = p.sx,
        sy = p.sy,
        jump_dy = p.jump_dy,
        tail_rot = p.tail_rot,
        foot_l = foot_svg(57.5, p.foot_l_dx, p.foot_l_dy, p.foot_l_rot),
        foot_r = foot_svg(86.5, p.foot_r_dx, p.foot_r_dy, p.foot_r_rot),
        arm_l = arm_svg(40.0, 86.0, p.arm_l),
        arm_r = arm_svg(104.0, 86.0, p.arm_r),
        head_dy = p.head_dy,
        head_rot = p.head_rot,
        eye_l = eye_l,
        eye_r = eye_r,
        mouth = mouth,
        hp_band = hp_band,
        hp_cups = hp_cups,
    )
}

// ---------------------------------------------------------------------------
// rasterisation
// ---------------------------------------------------------------------------

pub fn render_pose(pose: &Pose, w: u32, h: u32) -> Vec<u32> {
    let svg = build_svg(pose, w, h);
    let opts = resvg::usvg::Options::default();
    let resolvers = resvg::usvg::Resolvers::default();
    let tree = resvg::usvg::Tree::from_str(&svg, &opts, &resolvers).expect("valid cat svg");
    let mut pm = resvg::tiny_skia::Pixmap::new(w, h).expect("pixmap");
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut pm.as_mut(),
    );
    let data = pm.data();
    let mut out = Vec::with_capacity((w * h) as usize);
    for px in data.chunks_exact(4) {
        let r = px[0] as u32;
        let g = px[1] as u32;
        let b = px[2] as u32;
        let a = px[3] as u32;
        out.push((a << 24) | (r << 16) | (g << 8) | b);
    }
    out
}

pub struct AnimSet {
    pub idle: Vec<Vec<u32>>,
    pub walk: Vec<Vec<u32>>,
    pub fall: Vec<Vec<u32>>,
    pub drag: Vec<Vec<u32>>,
    pub reaction: Vec<Vec<u32>>,
    pub headphones: Vec<Vec<u32>>,
    pub dance: Vec<Vec<u32>>,
    pub fall_hp: Vec<Vec<u32>>,
    pub drag_hp: Vec<Vec<u32>>,
    pub reaction_hp: Vec<Vec<u32>>,
}

pub fn build_anims() -> AnimSet {
    let w = CELL_W;
    let h = CELL_H;
    // All cycles are 60 fps (one unique pose per 16.7 ms).
    const IDLE_N: usize = 120; // 2.0 s
    const WALK_N: usize = 48; // 0.8 s
    const FALL_N: usize = 36; // 0.6 s
    const DRAG_N: usize = 36; // 0.6 s
    const REACT_N: usize = 34; // ~0.56 s, plays once
    const HEADSET_N: usize = 30; // 0.5 s, forward = put on, backward = take off
    const DANCE_N: usize = 60; // 1.0 s, two beats

    let mut poses: Vec<Pose> = Vec::with_capacity(
        IDLE_N
            + WALK_N
            + FALL_N
            + DRAG_N
            + REACT_N
            + HEADSET_N
            + DANCE_N
            + FALL_N
            + DRAG_N
            + REACT_N,
    );
    for i in 0..IDLE_N {
        poses.push(pose_idle(i as f32 / IDLE_N as f32));
    }
    for i in 0..WALK_N {
        poses.push(pose_walk(i as f32 / WALK_N as f32));
    }
    for i in 0..FALL_N {
        poses.push(pose_fall(i as f32 / FALL_N as f32));
    }
    for i in 0..DRAG_N {
        poses.push(pose_drag(i as f32 / DRAG_N as f32));
    }
    for i in 0..REACT_N {
        poses.push(pose_reaction(i as f32 / (REACT_N - 1) as f32));
    }
    for i in 0..HEADSET_N {
        poses.push(pose_headphones(i as f32 / (HEADSET_N - 1) as f32));
    }
    for i in 0..DANCE_N {
        poses.push(pose_dance(i as f32 / DANCE_N as f32));
    }
    for i in 0..FALL_N {
        poses.push(with_headphones(pose_fall(i as f32 / FALL_N as f32)));
    }
    for i in 0..DRAG_N {
        poses.push(with_headphones(pose_drag(i as f32 / DRAG_N as f32)));
    }
    for i in 0..REACT_N {
        poses.push(with_headphones(pose_reaction(
            i as f32 / (REACT_N - 1) as f32,
        )));
    }

    let total = poses.len();
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4)
        .clamp(1, 8);
    let mut frames: Vec<Vec<u32>> = vec![Vec::new(); total];
    {
        let chunk = (total + threads - 1) / threads;
        std::thread::scope(|scope| {
            for (t, part) in frames.chunks_mut(chunk).enumerate() {
                let start = t * chunk;
                let poses_ref = &poses;
                scope.spawn(move || {
                    for (j, slot) in part.iter_mut().enumerate() {
                        *slot = render_pose(&poses_ref[start + j], w, h);
                    }
                });
            }
        });
    }

    let mut it = frames.into_iter();
    let mut take = |n: usize| -> Vec<Vec<u32>> { it.by_ref().take(n).collect() };
    let idle = take(IDLE_N);
    let walk = take(WALK_N);
    let fall = take(FALL_N);
    let drag = take(DRAG_N);
    let reaction = take(REACT_N);
    let headphones = take(HEADSET_N);
    let dance = take(DANCE_N);
    let fall_hp = take(FALL_N);
    let drag_hp = take(DRAG_N);
    let reaction_hp = take(REACT_N);
    AnimSet {
        idle,
        walk,
        fall,
        drag,
        reaction,
        headphones,
        dance,
        fall_hp,
        drag_hp,
        reaction_hp,
    }
}

/// Static reference copy of the cat (idle pose), also saved as `assets/cat.svg`.
#[allow(dead_code)]
pub fn reference_svg() -> String {
    build_svg(&pose_idle(0.0), CELL_W, CELL_H)
}
