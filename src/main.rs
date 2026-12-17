#![windows_subsystem = "windows"]

mod app;
mod audio;
mod cat;
mod media;
mod platform;
mod render;
mod window;

use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::{
    DwmFlush, DwmGetCompositionTimingInfo, DWM_TIMING_INFO,
};
use windows_sys::Win32::Graphics::Gdi::{DeleteDC, DeleteObject, SelectObject, HGDIOBJ};
use windows_sys::Win32::System::Performance::{
    QueryPerformanceCounter, QueryPerformanceFrequency,
};
use windows_sys::Win32::System::Threading::{
    CreateWaitableTimerExW, SetWaitableTimer, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, INFINITE,
    TIMER_ALL_ACCESS,
};
use windows_sys::Win32::UI::HiDpi::SetProcessDpiAwarenessContext;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use app::App;
use platform::Desk;

#[link(name = "winmm")]
extern "system" {
    fn timeBeginPeriod(uperiod: u32) -> u32;
    fn timeEndPeriod(uperiod: u32) -> u32;
}

/// Render this long before the next DWM composition so the pushed frame lands
/// in that composition. The waitable timer can wake up 1-1.5 ms late under
/// load, so the lead leaves room for that jitter plus compositing the frame.
fn render_lead(period: Duration) -> Duration {
    let secs = period.as_secs_f64();
    Duration::from_secs_f64((secs * 0.25).clamp(0.0025, 0.005))
}

/// Query the next DWM composition time and return the deadline to build/push
/// the frame for it plus the display refresh period. Returns None when
/// composition timing is unavailable.
unsafe fn next_vsync_deadline(qpc_freq: i64) -> Option<(Instant, Duration)> {
    if qpc_freq <= 0 {
        return None;
    }
    let mut ti: DWM_TIMING_INFO = zeroed();
    ti.cbSize = size_of::<DWM_TIMING_INFO>() as u32;
    if DwmGetCompositionTimingInfo(null_mut(), &mut ti) != 0 {
        return None;
    }
    if ti.qpcRefreshPeriod == 0 {
        return None;
    }
    let mut now_qpc: i64 = 0;
    if QueryPerformanceCounter(&mut now_qpc) == 0 {
        return None;
    }
    let until_next = time_until_next_vblank(
        ti.qpcVBlank,
        now_qpc as u64,
        ti.qpcRefreshPeriod,
    )?;
    let freq = qpc_freq as f64;
    let period = Duration::from_secs_f64(ti.qpcRefreshPeriod as f64 / freq);
    let to_vblank = Duration::from_secs_f64(until_next as f64 / freq);
    let wait = to_vblank.saturating_sub(render_lead(period));
    Some((Instant::now() + wait, period))
}

/// DWM may report qpcVBlank a couple of refresh periods ahead (or just behind
/// if the timing info update races us). Project it modulo the refresh period
/// so the deadline always targets the next vblank. Returns None when the
/// timing info is stale (paused compositor / display off).
fn time_until_next_vblank(vblank: u64, now: u64, period: u64) -> Option<u64> {
    if period == 0 {
        return None;
    }
    let period = period as i128;
    let delta = vblank as i128 - now as i128;
    if delta < -period || delta > period * 4 {
        return None;
    }
    let until = delta.rem_euclid(period);
    Some(if until == 0 { period as u64 } else { until as u64 })
}

/// Animation frames (at 60 fps) to advance per composition tick.
fn anim_step_for_period(period: Duration) -> f32 {
    let step = 60.0 * period.as_secs_f32();
    // Snap nominal 60 Hz displays to exactly one frame per tick.
    if (step - 1.0).abs() < 0.01 {
        1.0
    } else {
        step
    }
}

fn main() {
    unsafe {
        // per-monitor DPI awareness keeps window rects and our layered window in the same pixel space
        let _ = SetProcessDpiAwarenessContext(-4isize as *mut c_void);

        let desk = Desk::new();

        // start on the desktop floor, near the right side
        let floor_y = desk.floor_y();
        let start_x = (desk.screen.right - 300) as f32;
        let start_y = floor_y - (render::SPRITE_Y + cat::FEET_Y) as f32;

        let Some(surface) = window::create(start_x as i32, start_y as i32) else {
            return;
        };
        let hwnd = surface.hwnd;

        let app = Box::new(App::new(surface, desk, start_x, start_y));
        let raw = Box::into_raw(app);
        window::set_global(raw);
        let a = &mut *raw;
        a.start();

        media::spawn_watcher();
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);

        // Frame pacing: waitable timer + MsgWaitForMultipleObjects keeps input
        // responsive, while DwmGetCompositionTimingInfo tells us when the next
        // composition is so we tick/render just before it. A short DwmFlush then
        // pins the pushed frame to that composition. Fall back to a 120 Hz timer
        // pump if composition timing is unavailable.
        timeBeginPeriod(1);
        const FALLBACK_FRAME: Duration = Duration::from_nanos(8_333_333); // 120 Hz
        let timer = CreateWaitableTimerExW(
            null_mut(),
            null_mut(),
            CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
            TIMER_ALL_ACCESS as u32,
        );
        let mut qpc_freq: i64 = 0;
        QueryPerformanceFrequency(&mut qpc_freq);
        let mut next_frame = Instant::now();
        let mut deadline: Option<Instant> = None;
        let mut anim_step: f32 = 0.5;
        const FALLBACK_ANIM_STEP: f32 = 0.5; // 60 fps on the 120 Hz fallback pump
        let mut vsync = true;
        let mut stall_returns = 0u8;
        let mut msg: MSG = zeroed();
        if vsync && DwmFlush() != 0 {
            // no composition (DWM off / remote session)
            vsync = false;
        }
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

            if vsync {
                let now = Instant::now();
                if deadline.is_none() {
                    match next_vsync_deadline(qpc_freq) {
                        Some((due, period)) => {
                            deadline = Some(due);
                            anim_step = anim_step_for_period(period);
                        }
                        None => {
                            vsync = false;
                            next_frame = now;
                            continue;
                        }
                    }
                }
                let due = deadline.unwrap();
                if now >= due {
                    a.tick(anim_step);
                    a.render();
                    let t0 = Instant::now();
                    let hr = DwmFlush();
                    if hr != 0 {
                        vsync = false;
                        next_frame = Instant::now();
                        deadline = None;
                        continue;
                    }
                    if t0.elapsed() < Duration::from_micros(300) {
                        // compositor seems paused (display off / lock screen); avoid spinning
                        stall_returns += 1;
                        if stall_returns >= 8 {
                            vsync = false;
                            next_frame = Instant::now();
                            deadline = None;
                            continue;
                        }
                    } else {
                        stall_returns = 0;
                    }
                    a.poll_desktop();
                    deadline = None;
                    continue;
                }
                let wait = due - now;
                if !timer.is_null() {
                    // FILETIME / waitable timer due times use 100 ns units
                    let remaining_100ns = (wait.as_nanos() as i64 / 100).max(50);
                    let due = -remaining_100ns;
                    SetWaitableTimer(timer, &due, 0, None, null_mut(), 0);
                    MsgWaitForMultipleObjects(1, &timer, 0, INFINITE, QS_ALLINPUT);
                } else {
                    let wait_ms = (((wait.as_micros() + 999) / 1000).max(1)) as u32;
                    MsgWaitForMultipleObjects(0, null(), 0, wait_ms, QS_ALLINPUT);
                }
                continue;
            }

            a.poll_desktop();
            let now = Instant::now();
            if now >= next_frame {
                a.tick(FALLBACK_ANIM_STEP);
                a.render();
                next_frame += FALLBACK_FRAME;
                let after = Instant::now();
                if next_frame < after {
                    next_frame = after + FALLBACK_FRAME;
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
        let raw = window::take_global();
        if !raw.is_null() {
            let a = &mut *raw;
            SelectObject(a.mem_dc, a.old_obj);
            DeleteObject(a.dib as HGDIOBJ);
            DeleteDC(a.mem_dc);
            let _ = Box::from_raw(raw);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::time_until_next_vblank;

    const PERIOD: u64 = 166_666;
    const NOW: u64 = 1_000_000_000;

    #[test]
    fn normal_next_vblank() {
        assert_eq!(
            time_until_next_vblank(NOW + 150_000, NOW, PERIOD),
            Some(150_000)
        );
    }

    #[test]
    fn lookahead_vblank_targets_next_frame() {
        assert_eq!(
            time_until_next_vblank(NOW + PERIOD + 150_000, NOW, PERIOD),
            Some(150_000)
        );
        assert_eq!(
            time_until_next_vblank(NOW + 2 * PERIOD + 150_000, NOW, PERIOD),
            Some(150_000)
        );
    }

    #[test]
    fn slightly_past_vblank_rolls_to_next_frame() {
        assert_eq!(
            time_until_next_vblank(NOW - 1_000, NOW, PERIOD),
            Some(PERIOD - 1_000)
        );
        assert_eq!(time_until_next_vblank(NOW, NOW, PERIOD), Some(PERIOD));
    }

    #[test]
    fn stale_timing_info_is_rejected() {
        assert_eq!(time_until_next_vblank(NOW - PERIOD - 1, NOW, PERIOD), None);
        assert_eq!(time_until_next_vblank(NOW + 5 * PERIOD, NOW, PERIOD), None);
        assert_eq!(time_until_next_vblank(NOW, NOW, 0), None);
    }
}
