// ---------- media playback detection ----------
// Shared with a background thread that polls Windows media sessions (SMTC).
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus,
};

#[link(
    name = "api-ms-win-core-winrt-l1-1-0.dll",
    kind = "raw-dylib",
    modifiers = "+verbatim"
)]
extern "system" {
    fn RoInitialize(init_type: i32) -> i32;
}

static MEDIA_PLAYING: AtomicBool = AtomicBool::new(false);
const MEDIA_POLL: Duration = Duration::from_millis(150);
const RO_INIT_MULTITHREADED: i32 = 1;

pub fn is_playing() -> bool {
    MEDIA_PLAYING.load(Ordering::Relaxed)
}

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

pub fn spawn_watcher() {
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
