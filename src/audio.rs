use std::ptr::null_mut;

use windows_sys::Win32::Media::Audio::*;

const OP_WAV: &[u8] = include_bytes!("../assets/op.wav");

/// Play the «оп!» sound asynchronously from the embedded wav bytes.
pub unsafe fn play_op() {
    PlaySoundW(
        OP_WAV.as_ptr() as *const u16,
        null_mut(),
        SND_ASYNC | SND_MEMORY | SND_NODEFAULT,
    );
}
