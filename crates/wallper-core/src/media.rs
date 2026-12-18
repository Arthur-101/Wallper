use std::io::Cursor;
use std::sync::{
    Arc, Once,
    atomic::{AtomicBool, Ordering},
};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use wallper_shared::ipc::WsBroadcast;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus,
};
use windows::Storage::Streams::{DataReader, InputStreamOptions};
use windows::Win32::System::Com::CoIncrementMTAUsage;
use windows::Win32::System::WinRT::{IBufferByteAccess, RO_INIT_MULTITHREADED, RoInitialize};
use windows::core::Interface;

static MTA_KEEPALIVE: Once = Once::new();

fn pin_process_mta() {
    MTA_KEEPALIVE.call_once(|| unsafe {
        if let Ok(cookie) = CoIncrementMTAUsage() {
            // Keep MTA alive for process lifetime so Windows never unloads WinRT
            // activation factories while `windows-rs` caches them in static `FactoryCache`.
            let _ = cookie;
        }
    });
}

#[derive(Clone, PartialEq, Eq, Default)]
pub struct CachedMediaState {
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub cover_data_url: Option<String>,
}

pub struct MediaSessionService {
    stop_flag: Arc<AtomicBool>,
    active_flag: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl MediaSessionService {
    pub fn start(active: bool, on_media: impl Fn(CachedMediaState) + Send + 'static) -> Self {
        let stop_flag = Arc::new(AtomicBool::new(false));
        let active_flag = Arc::new(AtomicBool::new(active));
        let stop_clone = Arc::clone(&stop_flag);
        let active_clone = Arc::clone(&active_flag);
        let handle = thread::Builder::new()
            .name("wallper-media-gsmtc".to_string())
            .spawn(move || run_media_loop(stop_clone, active_clone, on_media))
            .ok();
        Self {
            stop_flag,
            active_flag,
            handle,
        }
    }

    pub fn set_active(&self, active: bool) {
        self.active_flag.store(active, Ordering::Release);
    }

    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for MediaSessionService {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run_media_loop(
    stop: Arc<AtomicBool>,
    active: Arc<AtomicBool>,
    on_media: impl Fn(CachedMediaState),
) {
    pin_process_mta();
    unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
    }

    let mut manager: Option<GlobalSystemMediaTransportControlsSessionManager> = None;
    let mut last_track_key = String::new();
    let mut last_cover: Option<String> = None;
    let mut last_emitted: Option<CachedMediaState> = None;

    while !stop.load(Ordering::Acquire) {
        if active.load(Ordering::Acquire) {
            if manager.is_none() {
                if let Ok(op) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync() {
                    if let Ok(mgr) = op.join() {
                        manager = Some(mgr);
                    }
                }
            }

            if let Some(mgr) = manager.as_ref() {
                let current = poll_current_session(mgr, &mut last_track_key, &mut last_cover);
                if last_emitted.as_ref() != Some(&current) {
                    on_media(current.clone());
                    last_emitted = Some(current);
                }
            }
        }

        for _ in 0..15 {
            if stop.load(Ordering::Acquire) {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
}

fn poll_current_session(
    manager: &GlobalSystemMediaTransportControlsSessionManager,
    last_track_key: &mut String,
    last_cover: &mut Option<String>,
) -> CachedMediaState {
    let Ok(session) = manager.GetCurrentSession() else {
        *last_track_key = String::new();
        *last_cover = None;
        return CachedMediaState::default();
    };

    let playing = session
        .GetPlaybackInfo()
        .and_then(|info| info.PlaybackStatus())
        .map(|s| s == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing)
        .unwrap_or(false);

    let Ok(props_op) = session.TryGetMediaPropertiesAsync() else {
        return CachedMediaState {
            playing,
            ..Default::default()
        };
    };
    let Ok(props) = props_op.join() else {
        return CachedMediaState {
            playing,
            ..Default::default()
        };
    };

    let title = props.Title().map(|s| s.to_string()).unwrap_or_default();
    let artist = props.Artist().map(|s| s.to_string()).unwrap_or_default();
    let track_key = format!("{title}\u{1F}{artist}");

    if *last_track_key != track_key {
        *last_track_key = track_key;
        *last_cover = read_thumbnail_data_url(&props);
    }

    CachedMediaState {
        title,
        artist,
        playing,
        cover_data_url: last_cover.clone(),
    }
}

fn read_thumbnail_data_url(
    props: &windows::Media::Control::GlobalSystemMediaTransportControlsSessionMediaProperties,
) -> Option<String> {
    let thumb_ref = props.Thumbnail().ok()?;
    let stream = thumb_ref.OpenReadAsync().ok()?.join().ok()?;
    let size = stream.Size().ok()?;
    if size == 0 || size > 4_000_000 {
        return None;
    }

    let reader = DataReader::CreateDataReader(&stream).ok()?;
    let _ = reader.SetInputStreamOptions(InputStreamOptions::ReadAhead);
    let loaded = reader.LoadAsync(size as u32).ok()?.join().ok()? as usize;
    if loaded == 0 {
        return None;
    }

    let buffer = reader.DetachBuffer().ok()?;
    let access: IBufferByteAccess = buffer.cast().ok()?;
    let raw_bytes = unsafe {
        let ptr = access.Buffer().ok()?;
        std::slice::from_raw_parts(ptr, loaded).to_vec()
    };

    let img = image::load_from_memory(&raw_bytes).ok()?;
    let resized = img.resize_to_fill(128, 128, image::imageops::FilterType::Triangle);
    let mut jpg_bytes = Vec::with_capacity(8192);
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpg_bytes, 84);
    encoder
        .encode_image(&resized.to_rgb8())
        .ok()?;
    Some(format!("data:image/jpeg;base64,{}", encode_base64(&jpg_bytes)))
}

fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as usize;
        let b1 = if chunk.len() > 1 { chunk[1] as usize } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as usize } else { 0 };
        out.push(TABLE[b0 >> 2] as char);
        out.push(TABLE[((b0 & 0x03) << 4) | (b1 >> 4)] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((b1 & 0x0f) << 2) | (b2 >> 6)] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[b2 & 0x3f] as char);
        } else {
            out.push('=');
        }
    }
    out
}

pub fn into_ws_broadcast(m: &CachedMediaState) -> WsBroadcast {
    WsBroadcast::MediaInfo {
        title: m.title.clone(),
        artist: m.artist.clone(),
        playing: m.playing,
        cover_data_url: m.cover_data_url.clone(),
    }
}

#[allow(dead_code)]
fn _keep_cursor(_c: Cursor<Vec<u8>>) {}
