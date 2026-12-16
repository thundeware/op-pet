// ---------- win32 window, message pump glue ----------
use std::ffi::c_void;
use std::mem::size_of;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicPtr, Ordering};

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::app::App;
use crate::render::{WIN_H, WIN_W};

/// Raw pointer to the single App instance, used by the window procedure.
static GLOBAL: AtomicPtr<App> = AtomicPtr::new(null_mut());

pub fn set_global(app: *mut App) {
    GLOBAL.store(app, Ordering::Relaxed);
}

pub fn take_global() -> *mut App {
    GLOBAL.swap(null_mut(), Ordering::Relaxed)
}

fn current() -> Option<&'static mut App> {
    let p = GLOBAL.load(Ordering::Relaxed);
    if p.is_null() {
        None
    } else {
        unsafe { Some(&mut *p) }
    }
}

/// The layered popup window plus its top-down 32-bit DIB back buffer.
pub struct Surface {
    pub hwnd: HWND,
    pub mem_dc: HDC,
    pub dib: HBITMAP,
    pub old_obj: HGDIOBJ,
    pub bits: *mut c_void,
}

pub unsafe fn create(x: i32, y: i32) -> Option<Surface> {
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

    let hwnd = CreateWindowExW(
        WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
        class_name.as_ptr(),
        title.as_ptr(),
        WS_POPUP,
        x,
        y,
        WIN_W,
        WIN_H,
        null_mut(),
        null_mut(),
        hinstance,
        null(),
    );
    if hwnd.is_null() {
        return None;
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
        return None;
    }
    let old_obj = SelectObject(mem_dc, dib as HGDIOBJ);
    ReleaseDC(null_mut(), screen_dc);

    Some(Surface {
        hwnd,
        mem_dc,
        dib,
        old_obj,
        bits: bits_ptr,
    })
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => MA_NOACTIVATE as LRESULT,
        WM_LBUTTONDOWN => {
            if let Some(a) = current() {
                a.on_press();
            }
            0
        }
        WM_MOUSEMOVE => {
            if let Some(a) = current() {
                a.on_move();
            }
            0
        }
        WM_LBUTTONUP => {
            if let Some(a) = current() {
                a.on_release();
            }
            0
        }
        WM_CAPTURECHANGED => {
            if let Some(a) = current() {
                a.on_capture_lost();
            }
            0
        }
        WM_RBUTTONUP => {
            if let Some(a) = current() {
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
