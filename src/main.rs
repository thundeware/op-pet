#![windows_subsystem = "windows"]

mod app;
mod audio;
mod cat;
mod media;
mod platform;
mod render;
mod window;

use std::ffi::c_void;
use std::mem::zeroed;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::{DeleteDC, DeleteObject, SelectObject, HGDIOBJ};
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

        // 120 Hz pump = exactly 2 ticks per 60 fps animation frame. A high-resolution
        // waitable timer gives sub-millisecond tick spacing (WM_TIMER was low priority
        // and ~15.6 ms granular, which made falling/dragging look choppy).
        timeBeginPeriod(1);
        const FRAME: Duration = Duration::from_nanos(8_333_333); // 120 Hz
        let timer = CreateWaitableTimerExW(
            null_mut(),
            null_mut(),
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
