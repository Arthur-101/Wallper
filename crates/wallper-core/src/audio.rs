use std::sync::{
    Arc, Once,
    atomic::{AtomicBool, Ordering},
};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use wallper_shared::ipc::WsBroadcast;
use windows::Win32::{
    Media::Audio::{
        AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK,
        IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator, MMDeviceEnumerator, WAVEFORMATEX,
        eConsole, eRender,
    },
    System::Com::{
        CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoIncrementMTAUsage, CoInitializeEx,
        CoTaskMemFree, CoUninitialize,
    },
};

static AUDIO_MTA_KEEPALIVE: Once = Once::new();

const BAND_FREQS: [f32; 16] = [
    55.0, 82.0, 120.0, 175.0, 250.0, 360.0, 520.0, 760.0, 1100.0, 1600.0, 2300.0, 3300.0, 4700.0,
    6700.0, 9400.0, 12500.0,
];

#[derive(Clone, Copy)]
pub struct AudioSnapshot {
    pub rms: f32,
    pub bass: f32,
    pub mid: f32,
    pub treble: f32,
    pub bins: [f32; 16],
}

pub struct AudioCaptureService {
    stop_flag: Arc<AtomicBool>,
    active_flag: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl AudioCaptureService {
    pub fn start(active: bool, on_spectrum: impl Fn(WsBroadcast) + Send + 'static) -> Self {
        let stop_flag = Arc::new(AtomicBool::new(false));
        let active_flag = Arc::new(AtomicBool::new(active));
        let stop_clone = Arc::clone(&stop_flag);
        let active_clone = Arc::clone(&active_flag);
        let handle = thread::Builder::new()
            .name("wallper-audio-fft".to_string())
            .spawn(move || run_capture_loop(stop_clone, active_clone, on_spectrum))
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

impl Drop for AudioCaptureService {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run_capture_loop(
    stop: Arc<AtomicBool>,
    active: Arc<AtomicBool>,
    on_spectrum: impl Fn(WsBroadcast),
) {
    AUDIO_MTA_KEEPALIVE.call_once(|| unsafe {
        if let Ok(cookie) = CoIncrementMTAUsage() {
            let _ = cookie;
        }
    });
    unsafe {
        let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        let did_init = hr.is_ok();

        let _ = capture_session(&stop, &active, &on_spectrum);

        if did_init {
            CoUninitialize();
        }
    }
}

unsafe fn capture_session(
    stop: &AtomicBool,
    active: &AtomicBool,
    on_spectrum: &impl Fn(WsBroadcast),
) -> windows::core::Result<()> {
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
        let fmt_ptr = client.GetMixFormat()?;
        if fmt_ptr.is_null() {
            return Ok(());
        }

        let fmt = *fmt_ptr;
        let sample_rate = fmt.nSamplesPerSec.max(8000) as f32;
        let channels = fmt.nChannels.max(1) as usize;
        let bits = fmt.wBitsPerSample;
        let format_tag = fmt.wFormatTag;

        // 100ms shared loopback buffer
        client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_LOOPBACK,
            1_000_000,
            0,
            fmt_ptr,
            None,
        )?;
        CoTaskMemFree(Some(fmt_ptr.cast()));

        let capture: IAudioCaptureClient = client.GetService()?;
        client.Start()?;

        let mut mono_ring: Vec<f32> = Vec::with_capacity(1024);
        let mut smoothed_bins = [0.0f32; 16];
        let mut smoothed_rms = 0.0f32;
        let mut was_silent = true;

        while !stop.load(Ordering::Acquire) {
            if !active.load(Ordering::Acquire) {
                if !was_silent {
                    on_spectrum(WsBroadcast::AudioSpectrum {
                        rms: 0.0,
                        bass: 0.0,
                        mid: 0.0,
                        treble: 0.0,
                        bins: [0.0; 16],
                    });
                    was_silent = true;
                }
                mono_ring.clear();
                thread::sleep(Duration::from_millis(120));
                continue;
            }
            thread::sleep(Duration::from_millis(65));
            if stop.load(Ordering::Acquire) {
                break;
            }

            let mut packet_len = capture.GetNextPacketSize().unwrap_or(0);
            while packet_len > 0 {
                let mut data_ptr: *mut u8 = std::ptr::null_mut();
                let mut num_frames = 0u32;
                let mut flags = 0u32;
                if capture
                    .GetBuffer(&mut data_ptr, &mut num_frames, &mut flags, None, None)
                    .is_err()
                {
                    break;
                }

                let frames = num_frames as usize;
                if (flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) != 0 || data_ptr.is_null() {
                    mono_ring.extend(std::iter::repeat_n(0.0, frames.min(512)));
                } else {
                    append_mono_samples(
                        data_ptr,
                        frames,
                        channels,
                        bits,
                        format_tag,
                        &mut mono_ring,
                    );
                }

                let _ = capture.ReleaseBuffer(num_frames);
                if mono_ring.len() > 1024 {
                    let excess = mono_ring.len() - 512;
                    mono_ring.drain(0..excess);
                }
                packet_len = capture.GetNextPacketSize().unwrap_or(0);
            }

            let snap = analyze_spectrum(&mono_ring, sample_rate, &mut smoothed_bins, &mut smoothed_rms);
            let active_now = snap.rms > 0.004 || smoothed_bins.iter().any(|&v| v > 0.01);
            if active_now || !was_silent {
                on_spectrum(WsBroadcast::AudioSpectrum {
                    rms: snap.rms,
                    bass: snap.bass,
                    mid: snap.mid,
                    treble: snap.treble,
                    bins: snap.bins,
                });
                was_silent = !active_now;
            }
        }

        let _ = client.Stop();
        Ok(())
    }
}

unsafe fn append_mono_samples(
    ptr: *const u8,
    frames: usize,
    channels: usize,
    bits: u16,
    format_tag: u16,
    out: &mut Vec<f32>,
) {
    // 3 = WAVE_FORMAT_IEEE_FLOAT, 65534 = WAVE_FORMAT_EXTENSIBLE (standard mix format on Win10/11 is 32-bit float)
    if bits == 32 && (format_tag == 3 || format_tag == 0xFFFE) {
        let slice = unsafe { std::slice::from_raw_parts(ptr.cast::<f32>(), frames * channels) };
        for frame in slice.chunks_exact(channels) {
            let sum: f32 = frame.iter().copied().sum();
            out.push((sum / channels as f32).clamp(-1.0, 1.0));
        }
    } else if bits == 16 {
        let slice = unsafe { std::slice::from_raw_parts(ptr.cast::<i16>(), frames * channels) };
        for frame in slice.chunks_exact(channels) {
            let sum: f32 = frame.iter().map(|&s| s as f32 / 32768.0).sum();
            out.push((sum / channels as f32).clamp(-1.0, 1.0));
        }
    }
}

fn analyze_spectrum(
    samples: &[f32],
    sample_rate: f32,
    smoothed_bins: &mut [f32; 16],
    smoothed_rms: &mut f32,
) -> AudioSnapshot {
    let take_n = samples.len().min(512);
    let window = if take_n > 0 {
        &samples[samples.len() - take_n..]
    } else {
        &[]
    };

    if window.len() < 32 {
        *smoothed_rms *= 0.80;
        for b in smoothed_bins.iter_mut() {
            *b *= 0.78;
        }
        return AudioSnapshot {
            rms: *smoothed_rms,
            bass: 0.0,
            mid: 0.0,
            treble: 0.0,
            bins: *smoothed_bins,
        };
    }

    let n = window.len() as f32;
    let rms_raw = (window.iter().map(|s| s * s).sum::<f32>() / n).sqrt();
    let norm_rms = (rms_raw * 3.8).clamp(0.0, 1.0);
    *smoothed_rms = *smoothed_rms * 0.65 + norm_rms * 0.35;

    // Lightweight 16-band Goertzel DFT over Hann-windowed samples
    let inv_n_m1 = 1.0 / (window.len().saturating_sub(1).max(1) as f32);
    for (idx, &freq) in BAND_FREQS.iter().enumerate() {
        let omega = 2.0 * std::f32::consts::PI * (freq / sample_rate).min(0.48);
        let coeff = 2.0 * omega.cos();
        let mut q0;
        let mut q1 = 0.0f32;
        let mut q2 = 0.0f32;
        for (i, &s) in window.iter().enumerate() {
            let hann = 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 * inv_n_m1).cos();
            q0 = coeff * q1 - q2 + s * hann;
            q2 = q1;
            q1 = q0;
        }
        let power = (q1 * q1 + q2 * q2 - q1 * q2 * coeff).max(0.0).sqrt();
        let mag = ((power / n) * 9.0).clamp(0.0, 1.0);
        let alpha = if mag > smoothed_bins[idx] { 0.48 } else { 0.20 };
        smoothed_bins[idx] = smoothed_bins[idx] * (1.0 - alpha) + mag * alpha;
    }

    let bass = (smoothed_bins[0..4].iter().sum::<f32>() / 4.0).clamp(0.0, 1.0);
    let mid = (smoothed_bins[4..10].iter().sum::<f32>() / 6.0).clamp(0.0, 1.0);
    let treble = (smoothed_bins[10..16].iter().sum::<f32>() / 6.0).clamp(0.0, 1.0);

    AudioSnapshot {
        rms: (*smoothed_rms * 1000.0).round() / 1000.0,
        bass: (bass * 1000.0).round() / 1000.0,
        mid: (mid * 1000.0).round() / 1000.0,
        treble: (treble * 1000.0).round() / 1000.0,
        bins: *smoothed_bins,
    }
}

#[allow(dead_code)]
fn _keep_waveformat(_f: WAVEFORMATEX) {}
