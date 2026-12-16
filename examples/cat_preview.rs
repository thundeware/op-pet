#[path = "../src/cat.rs"]
mod cat;

use image::{Rgba, RgbaImage};
use std::time::Instant;

fn frame_to_rgba(buf: &[u32], w: u32, h: u32) -> RgbaImage {
    let mut img = RgbaImage::new(w, h);
    for (i, &p) in buf.iter().enumerate() {
        let a = (p >> 24) & 255;
        let r = (p >> 16) & 255;
        let g = (p >> 8) & 255;
        let b = p & 255;
        // un-premultiply for png preview
        let (r, g, b) = if a > 0 {
            (
                ((r * 255 + a / 2) / a).min(255) as u8,
                ((g * 255 + a / 2) / a).min(255) as u8,
                ((b * 255 + a / 2) / a).min(255) as u8,
            )
        } else {
            (0, 0, 0)
        };
        img.put_pixel(
            (i as u32) % w,
            (i as u32) / w,
            Rgba([r, g, b, a as u8]),
        );
    }
    img
}

fn paste_scaled(dst: &mut RgbaImage, src: &RgbaImage, x: u32, y: u32, scale: u32, bg: [u8; 3]) {
    for sy in 0..src.height() {
        for sx in 0..src.width() {
            let p = src.get_pixel(sx, sy);
            let a = p[3] as f32 / 255.0;
            let out = [
                (p[0] as f32 * a + bg[0] as f32 * (1.0 - a)) as u8,
                (p[1] as f32 * a + bg[1] as f32 * (1.0 - a)) as u8,
                (p[2] as f32 * a + bg[2] as f32 * (1.0 - a)) as u8,
                255,
            ];
            for dy in 0..scale {
                for dx in 0..scale {
                    dst.put_pixel(x + sx * scale + dx, y + sy * scale + dy, Rgba(out));
                }
            }
        }
    }
}

fn main() {
    std::fs::create_dir_all("assets").ok();
    std::fs::write("assets/cat.svg", cat::reference_svg()).unwrap();

    // single big preview
    let idle = cat::render_pose(&cat::pose_idle(0.0), cat::CELL_W, cat::CELL_H);
    let img = frame_to_rgba(&idle, cat::CELL_W, cat::CELL_H);
    let mut big = RgbaImage::from_pixel(cat::CELL_W * 3, cat::CELL_H * 3, Rgba([70, 110, 150, 255]));
    paste_scaled(&mut big, &img, 0, 0, 3, [70, 110, 150]);
    big.save("work_cat_idle.png").unwrap();

    // poses preview: idle / walk / reaction / headphones / dance / drag / fall
    let poses: Vec<(&str, cat::Pose)> = vec![
        ("idle", cat::pose_idle(0.0)),
        ("idle_blink", cat::pose_idle(0.62)),
        ("walk_a", cat::pose_walk(0.25)),
        ("walk_b", cat::pose_walk(0.75)),
        ("reaction_a", cat::pose_reaction(0.25)),
        ("reaction_peak", cat::pose_reaction(0.5)),
        ("headphones_mid", cat::pose_headphones(0.5)),
        ("headphones_on", cat::pose_headphones(1.0)),
        ("dance_a", cat::pose_dance(0.25)),
        ("dance_b", cat::pose_dance(0.75)),
        ("drag", cat::pose_drag(0.25)),
        ("fall", cat::pose_fall(0.25)),
    ];
    let cw = cat::CELL_W;
    let ch = cat::CELL_H;
    let mut sheet = RgbaImage::from_pixel(cw * 4, ch * 3, Rgba([70, 110, 150, 255]));
    for (i, (name, pose)) in poses.iter().enumerate() {
        let buf = cat::render_pose(pose, cw, ch);
        let im = frame_to_rgba(&buf, cw, ch);
        let x = (i as u32 % 4) * cw;
        let y = (i as u32 / 4) * ch;
        paste_scaled(&mut sheet, &im, x, y, 1, [70, 110, 150]);
        println!("{:>14}: {}", name, "ok");
    }
    sheet.save("work_cat_poses.png").unwrap();

    // full animation timing + cycle contact sheets
    let t0 = Instant::now();
    let anims = cat::build_anims();
    let dt = t0.elapsed();
    let total = anims.idle.len()
        + anims.walk.len()
        + anims.fall.len()
        + anims.drag.len()
        + anims.reaction.len()
        + anims.headphones.len()
        + anims.dance.len()
        + anims.fall_hp.len()
        + anims.drag_hp.len()
        + anims.reaction_hp.len();
    println!("built {} frames in {:?} ({:.2} ms/frame)", total, dt, dt.as_secs_f32() * 1000.0 / total as f32);

    // check every animation frame for pixels touching the cell border (clipping)
    fn margins(buf: &[u32], w: u32, h: u32) -> (i32, i32, i32, i32) {
        let (mut l, mut t, mut r, mut b) = (w as i32, h as i32, -1i32, -1i32);
        for y in 0..h {
            for x in 0..w {
                if (buf[(y * w + x) as usize] >> 24) > 8 {
                    l = l.min(x as i32);
                    t = t.min(y as i32);
                    r = r.max(x as i32);
                    b = b.max(y as i32);
                }
            }
        }
        (l, t, (w as i32 - 1) - r, (h as i32 - 1) - b)
    }
    for (name, frames) in [
        ("idle", &anims.idle),
        ("walk", &anims.walk),
        ("fall", &anims.fall),
        ("drag", &anims.drag),
        ("reaction", &anims.reaction),
        ("headphones", &anims.headphones),
        ("dance", &anims.dance),
        ("fall_hp", &anims.fall_hp),
        ("drag_hp", &anims.drag_hp),
        ("reaction_hp", &anims.reaction_hp),
    ] {
        let mut worst = (i32::MAX, i32::MAX, i32::MAX, i32::MAX);
        let mut clipped = 0;
        for f in frames {
            let m = margins(f, cat::CELL_W, cat::CELL_H);
            worst = (worst.0.min(m.0), worst.1.min(m.1), worst.2.min(m.2), worst.3.min(m.3));
            if m.0 <= 0 || m.1 <= 0 || m.2 <= 0 || m.3 <= 0 {
                clipped += 1;
            }
        }
        println!(
            "{:>8}: min margins left={} top={} right={} bottom={} (clipped frames: {})",
            name, worst.0, worst.1, worst.2, worst.3, clipped
        );
    }

    // walk cycle sheet 8 frames of walk at 1x, 2 rows of 4
    let mut ws = RgbaImage::from_pixel(cw * 4, ch * 2, Rgba([70, 110, 150, 255]));
    for i in 0..8u32 {
        let idx = (i as usize * anims.walk.len()) / 8;
        let im = frame_to_rgba(&anims.walk[idx], cw, ch);
        paste_scaled(&mut ws, &im, (i % 4) * cw, (i / 4) * ch, 1, [70, 110, 150]);
    }
    ws.save("work_cat_walk.png").unwrap();

    let mut rs = RgbaImage::from_pixel(cw * 4, ch * 4, Rgba([70, 110, 150, 255]));
    for i in 0..16u32 {
        let im = frame_to_rgba(&anims.reaction[i as usize], cw, ch);
        paste_scaled(&mut rs, &im, (i % 4) * cw, (i / 4) * ch, 1, [70, 110, 150]);
    }
    rs.save("work_cat_reaction.png").unwrap();

    // headphones on transition sheet (8 key frames)
    let mut hs = RgbaImage::from_pixel(cw * 4, ch * 2, Rgba([70, 110, 150, 255]));
    for i in 0..8u32 {
        let idx = (i as usize * (anims.headphones.len() - 1)) / 7;
        let im = frame_to_rgba(&anims.headphones[idx], cw, ch);
        paste_scaled(&mut hs, &im, (i % 4) * cw, (i / 4) * ch, 1, [70, 110, 150]);
    }
    hs.save("work_cat_headphones.png").unwrap();

    // dance cycle sheet (8 frames)
    let mut ds = RgbaImage::from_pixel(cw * 4, ch * 2, Rgba([70, 110, 150, 255]));
    for i in 0..8u32 {
        let idx = (i as usize * anims.dance.len()) / 8;
        let im = frame_to_rgba(&anims.dance[idx], cw, ch);
        paste_scaled(&mut ds, &im, (i % 4) * cw, (i / 4) * ch, 1, [70, 110, 150]);
    }
    ds.save("work_cat_dance.png").unwrap();
}
