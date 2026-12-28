use crate::dsp::{self, DspProcessor};
use crate::emit_event;
use once_cell::sync::Lazy;
use parking_lot::Mutex;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::Arc;
use windows::core::{implement, PCWSTR, PWSTR};
use windows::Win32::Foundation::VARIANT_TRUE;
use windows::Win32::Media::Audio::{
    eConsole, eMultimedia, eRender, IAudioClient, IAudioRenderClient, IMMDeviceEnumerator,
    IMMNotificationClient, IMMNotificationClient_Impl, MMDeviceEnumerator, AUDCLNT_SHAREMODE_SHARED,
    AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, DEVICE_STATE,
    DEVICE_STATE_ACTIVE, DEVICE_STATE_DISABLED, DEVICE_STATE_UNPLUGGED, EDataFlow, ERole,
    WAVEFORMATEX, WAVEFORMATEXTENSIBLE,
};
use windows::Win32::Media::KernelStreaming::WAVE_FORMAT_EXTENSIBLE;
use windows::Win32::Media::MediaFoundation::{
    IMFMediaBuffer, IMFMediaType, IMFSample, IMFSourceReader, MFAudioFormat_Float,
    MFCreateMediaType, MFCreateSourceReaderFromURL, MFMediaType_Audio, MFStartup,
    MF_MT_AUDIO_BITS_PER_SAMPLE, MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND,
    MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE, MF_PD_DURATION, MF_SOURCE_READERF_ENDOFSTREAM,
    MF_SOURCE_READER_FIRST_AUDIO_STREAM, MF_SOURCE_READER_MEDIASOURCE, MF_VERSION,
    MFSTARTUP_NOSOCKET,
};
use windows::Win32::Media::Multimedia::WAVE_FORMAT_IEEE_FLOAT;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED,
};
use windows::Win32::System::Com::StructuredStorage::PropVariantToInt64;
use windows::Win32::System::Threading::AvSetMmThreadCharacteristicsW;
use windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY;
use windows_core::PROPVARIANT;

const PROPVARIANT_CLEANUP_DUMMY: () = ();

pub fn parse_webm_clusters(path: &Path) -> Vec<f64> {
    let mut clusters = Vec::new();
    let Ok(mut f) = File::open(path) else {
        return clusters;
    };
    let mut hdr = [0u8; 4];
    if f.read_exact(&mut hdr).is_err() || hdr != [0x1A, 0x45, 0xDF, 0xA3] {
        return clusters;
    }
    let Ok(mut f) = File::open(path) else {
        return clusters;
    };
    let mut buf = vec![0u8; 65536];
    let mut overlap = 0usize;
    while let Ok(n) = f.read(&mut buf[overlap..]) {
        if n == 0 {
            break;
        }
        let total = overlap + n;
        let mut i = 0usize;
        while i + 4 <= total {
            if buf[i] == 0x1F && buf[i + 1] == 0x43 && buf[i + 2] == 0xB6 && buf[i + 3] == 0x75 {
                let lim = (i + 35).min(total.saturating_sub(2));
                for j in (i + 4)..lim {
                    if buf[j] == 0xE7 {
                        let len = (buf[j + 1] & 0x07) as usize;
                        if len > 0 && len <= 8 && j + 2 + len <= total {
                            let mut tc: u64 = 0;
                            for k in 0..len {
                                tc = (tc << 8) | (buf[j + 2 + k] as u64);
                            }
                            clusters.push((tc as f64) / 1000.0);
                            i = j + 2 + len;
                            break;
                        }
                    }
                }
            }
            i += 1;
        }
        overlap = total.min(40);
        if overlap > 0 {
            buf.copy_within((total - overlap)..total, 0);
        }
    }
    clusters
}

enum EngineCmd {
    LoadAndPlay {
        path: String,
        generation: u64,
    },
    QueueCrossfade {
        path: String,
        next_video_id: String,
        for_generation: u64,
    },
    Play,
    Pause,
    Stop,
    SeekMs(i64),
    DeviceChanged,
}

pub struct EngineShared {
    pub is_playing: AtomicBool,
    pub has_track: AtomicBool,
    pub loop_one: AtomicBool,
    pub volume_bits: AtomicU32,
    pub position_ms: AtomicI64,
    pub duration_ms: AtomicI64,
    pub generation: AtomicU64,
}

impl Default for EngineShared {
    fn default() -> Self {
        Self {
            is_playing: AtomicBool::new(false),
            has_track: AtomicBool::new(false),
            loop_one: AtomicBool::new(false),
            volume_bits: AtomicU32::new(1.0f32.to_bits()),
            position_ms: AtomicI64::new(0),
            duration_ms: AtomicI64::new(0),
            generation: AtomicU64::new(0),
        }
    }
}

pub static SHARED: Lazy<Arc<EngineShared>> = Lazy::new(|| Arc::new(EngineShared::default()));
static CMD_TX: Lazy<Mutex<Sender<EngineCmd>>> = Lazy::new(|| Mutex::new(spawn_engine_thread()));

pub fn ensure_started() {
    Lazy::force(&CMD_TX);
}

pub fn load_and_play_file(path: &str, generation: u64) {
    ensure_started();
    let _ = CMD_TX.lock().send(EngineCmd::LoadAndPlay {
        path: path.to_owned(),
        generation,
    });
}

pub fn queue_crossfade_file(path: &str, next_video_id: &str, for_generation: u64) {
    ensure_started();
    let _ = CMD_TX.lock().send(EngineCmd::QueueCrossfade {
        path: path.to_owned(),
        next_video_id: next_video_id.to_owned(),
        for_generation,
    });
}

pub fn play() {
    ensure_started();
    let _ = CMD_TX.lock().send(EngineCmd::Play);
}

pub fn pause() {
    ensure_started();
    let _ = CMD_TX.lock().send(EngineCmd::Pause);
}

pub fn stop() {
    ensure_started();
    let _ = CMD_TX.lock().send(EngineCmd::Stop);
}

pub fn seek_ms(ms: i64) {
    ensure_started();
    let _ = CMD_TX.lock().send(EngineCmd::SeekMs(ms.max(0)));
}

pub fn set_volume(vol: f32) {
    let clamped = vol.clamp(0.0, 1.0);
    SHARED.volume_bits.store(clamped.to_bits(), Ordering::Relaxed);
}

pub fn get_volume() -> f32 {
    f32::from_bits(SHARED.volume_bits.load(Ordering::Relaxed))
}

pub fn set_loop_one(loop_one: bool) {
    SHARED.loop_one.store(loop_one, Ordering::Relaxed);
}

pub fn notify_device_changed() {
    ensure_started();
    let _ = CMD_TX.lock().send(EngineCmd::DeviceChanged);
}

#[implement(IMMNotificationClient)]
struct DeviceNotifier;

impl IMMNotificationClient_Impl for DeviceNotifier_Impl {
    fn OnDeviceStateChanged(&self, _device_id: &PCWSTR, new_state: DEVICE_STATE) -> windows::core::Result<()> {
        if new_state == DEVICE_STATE_ACTIVE
            || new_state == DEVICE_STATE_DISABLED
            || new_state == DEVICE_STATE_UNPLUGGED
        {
            notify_device_changed();
        }
        Ok(())
    }
    fn OnDeviceAdded(&self, _device_id: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnDeviceRemoved(&self, _device_id: &PCWSTR) -> windows::core::Result<()> {
        Ok(())
    }
    fn OnDefaultDeviceChanged(
        &self,
        flow: EDataFlow,
        role: ERole,
        _default_device_id: &PCWSTR,
    ) -> windows::core::Result<()> {
        if flow == eRender && (role == eMultimedia || role == eConsole) {
            notify_device_changed();
        }
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _device_id: &PCWSTR, _key: &PROPERTYKEY) -> windows::core::Result<()> {
        Ok(())
    }
}

struct MfDecoder {
    reader: IMFSourceReader,
    sample_rate: u32,
    channels: u16,
    duration_ms: i64,
    clusters: Vec<f64>,
}

impl MfDecoder {
    unsafe fn open(path: &str) -> Result<Self, String> {
        let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
        let reader: IMFSourceReader =
            MFCreateSourceReaderFromURL(PCWSTR(wide.as_ptr()), None).map_err(|e| format!("{e}"))?;

        let partial: IMFMediaType = MFCreateMediaType().map_err(|e| format!("{e}"))?;
        partial
            .SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)
            .map_err(|e| format!("{e}"))?;
        partial
            .SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)
            .map_err(|e| format!("{e}"))?;
        reader
            .SetCurrentMediaType(MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32, None, &partial)
            .map_err(|e| format!("{e}"))?;

        let actual: IMFMediaType = reader
            .GetCurrentMediaType(MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32)
            .map_err(|e| format!("{e}"))?;
        let sample_rate = actual.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND).unwrap_or(48000);
        let channels = actual.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS).unwrap_or(2) as u16;
        let _bits = actual.GetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE).unwrap_or(32);

        let mut duration_ms = 0i64;
        if let Ok(pv) = reader.GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION) {
            if let Ok(dur_100ns) = PropVariantToInt64(&pv) {
                duration_ms = dur_100ns / 10_000;
            }
        }

        let clusters = parse_webm_clusters(Path::new(path));
        Ok(Self {
            reader,
            sample_rate,
            channels,
            duration_ms,
            clusters,
        })
    }

    unsafe fn seek_ms(&self, target_ms: i64) -> i64 {
        let mut seek_sec = (target_ms as f64) / 1000.0;
        if !self.clusters.is_empty() {
            let mut best = 0.0;
            for &c in &self.clusters {
                if c <= seek_sec + 0.05 {
                    best = c;
                } else {
                    break;
                }
            }
            seek_sec = best;
        }
        let pos_100ns = (seek_sec * 10_000_000.0) as i64;
        let pv = PROPVARIANT::from(pos_100ns);
        let _ = self.reader.SetCurrentPosition(&windows::core::GUID::zeroed(), &pv);
        (seek_sec * 1000.0) as i64
    }

    unsafe fn read_samples(&self, out: &mut Vec<f32>) -> Result<bool, String> {
        let mut flags = 0u32;
        let mut sample_opt: Option<IMFSample> = None;
        self.reader
            .ReadSample(
                MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32,
                0,
                None,
                Some(&mut flags),
                None,
                Some(&mut sample_opt),
            )
            .map_err(|e| format!("{e}"))?;

        if (flags & (MF_SOURCE_READERF_ENDOFSTREAM.0 as u32)) != 0 {
            return Ok(true); // EOF
        }
        let Some(sample) = sample_opt else {
            return Ok(false);
        };
        let buf: IMFMediaBuffer = sample
            .ConvertToContiguousBuffer()
            .map_err(|e| format!("{e}"))?;
        let mut data_ptr: *mut u8 = std::ptr::null_mut();
        let mut cur_len = 0u32;
        buf.Lock(&mut data_ptr, None, Some(&mut cur_len))
            .map_err(|e| format!("{e}"))?;
        if !data_ptr.is_null() && cur_len >= 4 {
            let count = (cur_len as usize) / 4;
            let slice = std::slice::from_raw_parts(data_ptr as *const f32, count);
            out.extend_from_slice(slice);
        }
        let _ = buf.Unlock();
        Ok(false)
    }
}

struct WasapiOut {
    client: IAudioClient,
    render: IAudioRenderClient,
    buffer_frames: u32,
    channels: u16,
    sample_rate: u32,
}

impl WasapiOut {
    unsafe fn open(sample_rate: u32, channels: u16) -> Result<Self, String> {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).map_err(|e| format!("{e}"))?;
        let device = enumerator
            .GetDefaultAudioEndpoint(eRender, eMultimedia)
            .map_err(|e| format!("{e}"))?;
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None).map_err(|e| format!("{e}"))?;

        let block_align = channels * 4;
        let fmt = WAVEFORMATEXTENSIBLE {
            Format: WAVEFORMATEX {
                wFormatTag: WAVE_FORMAT_EXTENSIBLE as u16,
                nChannels: channels,
                nSamplesPerSec: sample_rate,
                nAvgBytesPerSec: sample_rate * (block_align as u32),
                nBlockAlign: block_align,
                wBitsPerSample: 32,
                cbSize: (std::mem::size_of::<WAVEFORMATEXTENSIBLE>() - std::mem::size_of::<WAVEFORMATEX>()) as u16,
            },
            Samples: windows::Win32::Media::Audio::WAVEFORMATEXTENSIBLE_0 {
                wValidBitsPerSample: 32,
            },
            dwChannelMask: if channels == 1 { 4 } else { 3 },
            SubFormat: MFAudioFormat_Float,
        };

        let hns_buffer: i64 = 2_000_000; // 200ms
        let flags = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
        if client
            .Initialize(AUDCLNT_SHAREMODE_SHARED, flags, hns_buffer, 0, &fmt.Format, None)
            .is_err()
        {
            // Fallback to mix format or simple IEEE float WAVEFORMATEX
            let simple = WAVEFORMATEX {
                wFormatTag: WAVE_FORMAT_IEEE_FLOAT as u16,
                nChannels: channels,
                nSamplesPerSec: sample_rate,
                nAvgBytesPerSec: sample_rate * (block_align as u32),
                nBlockAlign: block_align,
                wBitsPerSample: 32,
                cbSize: 0,
            };
            client
                .Initialize(AUDCLNT_SHAREMODE_SHARED, flags, hns_buffer, 0, &simple, None)
                .map_err(|e| format!("{e}"))?;
        }

        let buffer_frames = client.GetBufferSize().map_err(|e| format!("{e}"))?;
        let render: IAudioRenderClient = client.GetService().map_err(|e| format!("{e}"))?;

        Ok(Self {
            client,
            render,
            buffer_frames,
            channels,
            sample_rate,
        })
    }

    unsafe fn start(&self) {
        let _ = self.client.Start();
    }

    unsafe fn stop(&self) {
        let _ = self.client.Stop();
    }

    unsafe fn reset(&self) {
        let _ = self.client.Reset();
    }

    unsafe fn available_frames(&self) -> Result<u32, windows::core::Error> {
        let padding = self.client.GetCurrentPadding()?;
        Ok(self.buffer_frames.saturating_sub(padding))
    }

    unsafe fn write_frames(&self, frames_f32: &[f32], num_frames: u32) -> Result<(), windows::core::Error> {
        if num_frames == 0 {
            return Ok(());
        }
        let ptr = self.render.GetBuffer(num_frames)?;
        let total_samples = (num_frames as usize) * (self.channels as usize);
        let dst = std::slice::from_raw_parts_mut(ptr as *mut f32, total_samples);
        dst.copy_from_slice(&frames_f32[..total_samples]);
        self.render.ReleaseBuffer(num_frames, 0)?;
        Ok(())
    }
}

struct CrossfadeTrack {
    dec: MfDecoder,
    path: String,
    next_video_id: String,
    pcm: Vec<f32>,
    read_idx: usize,
    eof: bool,
    elapsed_frames: u64,
    total_frames: u64,
    src_pos_f64: f64,
}

impl CrossfadeTrack {
    unsafe fn ensure_samples(&mut self, min_src_samples: usize) {
        while self.pcm.len().saturating_sub(self.read_idx) < min_src_samples && !self.eof {
            if self.read_idx > 16384 {
                self.pcm.drain(..self.read_idx);
                self.read_idx = 0;
            }
            match self.dec.read_samples(&mut self.pcm) {
                Ok(true) | Err(_) => self.eof = true,
                Ok(false) => {}
            }
        }
    }

    unsafe fn mix_into(
        &mut self,
        dst: &mut [f32],
        out_frames: usize,
        out_sr: u32,
        out_ch: usize,
    ) -> bool {
        let src_ch = (self.dec.channels as usize).max(1);
        let ratio = (self.dec.sample_rate as f64) / (out_sr.max(1) as f64);
        let needed_src_frames = ((out_frames as f64) * ratio).ceil() as usize + 4;
        self.ensure_samples(needed_src_frames * src_ch);

        let total_f = self.total_frames.max(1) as f32;
        for f in 0..out_frames {
            let t = ((self.elapsed_frames + f as u64) as f32 / total_f).clamp(0.0, 1.0);
            let fade_out = (t * std::f32::consts::FRAC_PI_2).cos();
            let fade_in = (t * std::f32::consts::FRAC_PI_2).sin();

            let src_frame_f = self.src_pos_f64;
            let idx0 = src_frame_f.floor() as usize;
            let frac = (src_frame_f - idx0 as f64) as f32;
            let s0_base = self.read_idx + idx0 * src_ch;
            let s1_base = s0_base + src_ch;

            let base = f * out_ch;
            for c in 0..out_ch {
                let sc = c.min(src_ch - 1);
                let v0 = self.pcm.get(s0_base + sc).copied().unwrap_or(0.0);
                let v1 = self.pcm.get(s1_base + sc).copied().unwrap_or(v0);
                let cf_s = v0 + (v1 - v0) * frac;
                dst[base + c] = dst[base + c] * fade_out + cf_s * fade_in;
            }

            self.src_pos_f64 += ratio;
        }

        let consumed_frames = self.src_pos_f64.floor() as usize;
        let consumed_samples = consumed_frames * src_ch;
        let max_avail = self.pcm.len().saturating_sub(self.read_idx);
        self.read_idx += consumed_samples.min(max_avail);
        self.src_pos_f64 -= consumed_frames as f64;
        self.elapsed_frames += out_frames as u64;

        self.elapsed_frames >= self.total_frames || (self.eof && self.pcm.len().saturating_sub(self.read_idx) < src_ch)
    }
}

fn spawn_engine_thread() -> Sender<EngineCmd> {
    let (tx, rx) = mpsc::channel::<EngineCmd>();
    std::thread::Builder::new()
        .name("kahoii-wasapi-engine".into())
        .spawn(move || unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let _ = MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET);

            let mut task_idx = 0u32;
            let task_name: Vec<u16> = "Pro Audio\0".encode_utf16().collect();
            let _ = AvSetMmThreadCharacteristicsW(PCWSTR(task_name.as_ptr()), &mut task_idx);

            // Register device hot-swap notifier
            let _notifier_holder: Option<(IMMDeviceEnumerator, IMMNotificationClient)> = (|| {
                let enumerator: IMMDeviceEnumerator =
                    CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
                let client: IMMNotificationClient = DeviceNotifier.into();
                enumerator.RegisterEndpointNotificationCallback(&client).ok()?;
                Some((enumerator, client))
            })();

            let mut decoder: Option<MfDecoder> = None;
            let mut output: Option<WasapiOut> = None;
            let mut current_path: Option<String> = None;
            let mut pcm_queue: Vec<f32> = Vec::with_capacity(32768);
            let mut pcm_read_idx: usize = 0;
            let mut eof_reached = false;
            let mut consecutive_silent_frames: u64 = 0;
            let mut frames_played_since_seek: u64 = 0;
            let mut base_pos_ms: i64 = 0;
            let mut active_gen: u64 = 0;
            let mut dsp = DspProcessor::new(48000, 2);
            let mut crossfade_queued: Option<(String, String, u64)> = None;
            let mut crossfade_requested_gen: u64 = 0;
            let mut crossfade_active: Option<CrossfadeTrack> = None;

            loop {
                while let Ok(cmd) = rx.try_recv() {
                    match cmd {
                        EngineCmd::LoadAndPlay { path, generation } => {
                            if generation < SHARED.generation.load(Ordering::SeqCst) {
                                continue;
                            }
                            active_gen = generation;
                            crossfade_queued = None;
                            crossfade_requested_gen = 0;
                            crossfade_active = None;
                            if let Some(ref o) = output {
                                o.stop();
                                o.reset();
                            }
                            output = None;
                            decoder = None;
                            pcm_queue.clear();
                            pcm_read_idx = 0;
                            eof_reached = false;
                            consecutive_silent_frames = 0;
                            frames_played_since_seek = 0;
                            base_pos_ms = 0;
                            dsp.reset_state();
                            SHARED.position_ms.store(0, Ordering::Relaxed);

                            match MfDecoder::open(&path) {
                                Ok(dec) => {
                                    let dur_ms = dec.duration_ms;
                                    match WasapiOut::open(dec.sample_rate, dec.channels) {
                                        Ok(out) => {
                                            dsp.set_format(dec.sample_rate, dec.channels as usize);
                                            out.start();
                                            SHARED.duration_ms.store(dur_ms, Ordering::Relaxed);
                                            SHARED.has_track.store(true, Ordering::Relaxed);
                                            SHARED.is_playing.store(true, Ordering::Relaxed);
                                            current_path = Some(path);
                                            decoder = Some(dec);
                                            output = Some(out);
                                            crate::player::on_engine_track_ready(active_gen, dur_ms);
                                        }
                                        Err(e) => {
                                            SHARED.is_playing.store(false, Ordering::Relaxed);
                                            emit_event(
                                                "engine_error",
                                                &serde_json::json!({ "message": format!("Lỗi WASAPI: {e}") }).to_string(),
                                            );
                                        }
                                    }
                                }
                                Err(e) => {
                                    let is_http = path.starts_with("http://") || path.starts_with("https://");
                                    if is_http {
                                        crate::player::on_stream_open_failed(active_gen);
                                    } else {
                                        SHARED.is_playing.store(false, Ordering::Relaxed);
                                        emit_event(
                                            "engine_error",
                                            &serde_json::json!({ "message": format!("Lỗi giải mã audio: {e}") }).to_string(),
                                        );
                                    }
                                }
                            }
                        }
                        EngineCmd::QueueCrossfade {
                            path,
                            next_video_id,
                            for_generation,
                        } => {
                            if for_generation == active_gen {
                                crossfade_queued = Some((path, next_video_id, for_generation));
                            }
                        }
                        EngineCmd::Play => {
                            if let (Some(ref dec), Some(ref out)) = (&decoder, &output) {
                                let dur = SHARED.duration_ms.load(Ordering::Relaxed);
                                let cur = SHARED.position_ms.load(Ordering::Relaxed);
                                if dur > 0 && cur >= dur - 500 {
                                    out.stop();
                                    out.reset();
                                    pcm_queue.clear();
                                    pcm_read_idx = 0;
                                    eof_reached = false;
                                    consecutive_silent_frames = 0;
                                    frames_played_since_seek = 0;
                                    dsp.reset_state();
                                    crossfade_active = None;
                                    base_pos_ms = dec.seek_ms(0);
                                    SHARED.position_ms.store(base_pos_ms, Ordering::Relaxed);
                                }
                                out.start();
                                SHARED.is_playing.store(true, Ordering::Relaxed);
                                emit_event("audio_state_changed", "{}");
                            }
                        }
                        EngineCmd::Pause => {
                            if let Some(ref out) = output {
                                out.stop();
                            }
                            dsp::clear_spectrum();
                            SHARED.is_playing.store(false, Ordering::Relaxed);
                            emit_event("audio_state_changed", "{}");
                        }
                        EngineCmd::Stop => {
                            if let Some(ref out) = output {
                                out.stop();
                                out.reset();
                            }
                            output = None;
                            decoder = None;
                            current_path = None;
                            crossfade_queued = None;
                            crossfade_requested_gen = 0;
                            crossfade_active = None;
                            pcm_queue.clear();
                            pcm_read_idx = 0;
                            dsp.reset_state();
                            SHARED.is_playing.store(false, Ordering::Relaxed);
                            SHARED.has_track.store(false, Ordering::Relaxed);
                            SHARED.position_ms.store(0, Ordering::Relaxed);
                            SHARED.duration_ms.store(0, Ordering::Relaxed);
                        }
                        EngineCmd::SeekMs(target) => {
                            if let Some(ref dec) = decoder {
                                let was_playing = SHARED.is_playing.load(Ordering::Relaxed);
                                if let Some(ref out) = output {
                                    out.stop();
                                    out.reset();
                                }
                                pcm_queue.clear();
                                pcm_read_idx = 0;
                                eof_reached = false;
                                consecutive_silent_frames = 0;
                                frames_played_since_seek = 0;
                                crossfade_active = None;
                                crossfade_requested_gen = 0;
                                dsp.reset_state();
                                base_pos_ms = dec.seek_ms(target);
                                SHARED.position_ms.store(base_pos_ms, Ordering::Relaxed);
                                if was_playing {
                                    if let Some(ref out) = output {
                                        out.start();
                                    }
                                }
                            }
                        }
                        EngineCmd::DeviceChanged => {
                            if let Some(ref path) = current_path {
                                let resume_ms = SHARED.position_ms.load(Ordering::Relaxed);
                                let was_playing = SHARED.is_playing.load(Ordering::Relaxed);
                                if let Some(ref o) = output {
                                    o.stop();
                                }
                                output = None;
                                decoder = None;
                                crossfade_active = None;
                                pcm_queue.clear();
                                pcm_read_idx = 0;
                                std::thread::sleep(std::time::Duration::from_millis(250));
                                if let Ok(dec) = MfDecoder::open(path) {
                                    if let Ok(out) = WasapiOut::open(dec.sample_rate, dec.channels) {
                                        dsp.set_format(dec.sample_rate, dec.channels as usize);
                                        base_pos_ms = dec.seek_ms(resume_ms);
                                        frames_played_since_seek = 0;
                                        eof_reached = false;
                                        consecutive_silent_frames = 0;
                                        if was_playing {
                                            out.start();
                                        }
                                        decoder = Some(dec);
                                        output = Some(out);
                                    }
                                }
                            }
                        }
                    }
                }

                if SHARED.is_playing.load(Ordering::Relaxed) {
                    let mut handoff_cf: Option<CrossfadeTrack> = None;
                    if let (Some(ref dec), Some(ref out)) = (&decoder, &output) {
                        let ch = dec.channels as usize;
                        let sr = dec.sample_rate as u64;
                        let cf_ms = dsp::crossfade_ms() as i64;
                        let loop_one = SHARED.loop_one.load(Ordering::Relaxed);
                        let dur_ms_now = SHARED.duration_ms.load(Ordering::Relaxed);
                        let cur_ms_now = SHARED.position_ms.load(Ordering::Relaxed);

                        if cf_ms > 0 && !loop_one && dur_ms_now > cf_ms + 8000 {
                            if cur_ms_now >= dur_ms_now - cf_ms - 6000 && crossfade_requested_gen != active_gen {
                                crossfade_requested_gen = active_gen;
                                crate::player::on_crossfade_prepare_needed(active_gen);
                            }
                            if crossfade_active.is_none() && cur_ms_now >= dur_ms_now - cf_ms {
                                if let Some((cf_path, next_vid, for_gen)) = crossfade_queued.take() {
                                    if for_gen == active_gen {
                                        if let Ok(cf_dec) = MfDecoder::open(&cf_path) {
                                            let total_frames = ((cf_ms as u64) * sr.max(1)) / 1000;
                                            crossfade_active = Some(CrossfadeTrack {
                                                dec: cf_dec,
                                                path: cf_path,
                                                next_video_id: next_vid,
                                                pcm: Vec::with_capacity(16384),
                                                read_idx: 0,
                                                eof: false,
                                                elapsed_frames: 0,
                                                total_frames: total_frames.max(1),
                                                src_pos_f64: 0.0,
                                            });
                                        }
                                    }
                                }
                            }
                        }

                        match out.available_frames() {
                            Ok(avail) if avail > 0 => {
                                let needed_samples = (avail as usize) * ch;
                                while pcm_queue.len().saturating_sub(pcm_read_idx) < needed_samples && !eof_reached {
                                    if pcm_read_idx > 16384 {
                                        pcm_queue.drain(..pcm_read_idx);
                                        pcm_read_idx = 0;
                                    }
                                    match dec.read_samples(&mut pcm_queue) {
                                        Ok(true) => eof_reached = true,
                                        Ok(false) => {}
                                        Err(_) => eof_reached = true,
                                    }
                                }

                                let avail_samples = pcm_queue.len().saturating_sub(pcm_read_idx);
                                let writable_frames = (avail_samples / ch).min(avail as usize);
                                let mut cut_to_end = false;
                                let mut cf_completed = false;

                                if writable_frames > 0 {
                                    let writable_samples = writable_frames * ch;
                                    let vol = f32::from_bits(SHARED.volume_bits.load(Ordering::Relaxed));
                                    let dur_ms = SHARED.duration_ms.load(Ordering::Relaxed);
                                    let cur_ms = SHARED.position_ms.load(Ordering::Relaxed);

                                    let chunk = &mut pcm_queue[pcm_read_idx..pcm_read_idx + writable_samples];

                                    // Trailing silence check (last 20s) only when not crossfading
                                    if crossfade_active.is_none() && dur_ms > 20_000 && cur_ms >= dur_ms - 20_000 {
                                        let is_silent = chunk.iter().all(|&s| s.abs() <= 0.001);
                                        if is_silent {
                                            consecutive_silent_frames += writable_frames as u64;
                                        } else {
                                            consecutive_silent_frames = 0;
                                        }
                                        if consecutive_silent_frames >= sr / 2 {
                                            cut_to_end = true;
                                        }
                                    }

                                    if !cut_to_end {
                                        if let Some(ref mut cf) = crossfade_active {
                                            cf_completed = cf.mix_into(chunk, writable_frames, dec.sample_rate, ch);
                                        }
                                        dsp.process_chunk(chunk, vol);
                                        if out.write_frames(chunk, writable_frames as u32).is_err() {
                                            let _ = CMD_TX.lock().send(EngineCmd::DeviceChanged);
                                        }
                                        pcm_read_idx += writable_samples;
                                        frames_played_since_seek += writable_frames as u64;
                                        let played_ms = (frames_played_since_seek * 1000) / sr.max(1);
                                        let pos = (base_pos_ms + played_ms as i64).min(if dur_ms > 0 { dur_ms } else { i64::MAX });
                                        SHARED.position_ms.store(pos, Ordering::Relaxed);
                                    }
                                }

                                let primary_ended = cut_to_end || (eof_reached && pcm_queue.len().saturating_sub(pcm_read_idx) < ch);
                                if cf_completed || (primary_ended && crossfade_active.is_some()) {
                                    handoff_cf = crossfade_active.take();
                                } else if primary_ended {
                                    if SHARED.loop_one.load(Ordering::Relaxed) {
                                        out.stop();
                                        out.reset();
                                        pcm_queue.clear();
                                        pcm_read_idx = 0;
                                        eof_reached = false;
                                        consecutive_silent_frames = 0;
                                        frames_played_since_seek = 0;
                                        dsp.reset_state();
                                        base_pos_ms = dec.seek_ms(0);
                                        SHARED.position_ms.store(0, Ordering::Relaxed);
                                        out.start();
                                        emit_event("audio_playback_looped", "{}");
                                    } else {
                                        dsp::clear_spectrum();
                                        SHARED.is_playing.store(false, Ordering::Relaxed);
                                        out.stop();
                                        emit_event("audio_playback_ended", "{}");
                                    }
                                }
                            }
                            Err(_) => {
                                let _ = CMD_TX.lock().send(EngineCmd::DeviceChanged);
                            }
                            Ok(_) => {}
                        }
                    }

                    if let Some(cf) = handoff_cf {
                        let out_sr = decoder.as_ref().map(|d| d.sample_rate).unwrap_or(cf.dec.sample_rate);
                        let out_ch = decoder.as_ref().map(|d| d.channels).unwrap_or(cf.dec.channels);
                        let played_cf_ms = ((cf.elapsed_frames * 1000) / out_sr.max(1) as u64) as i64;
                        let next_dur = cf.dec.duration_ms;

                        if cf.dec.sample_rate != out_sr || cf.dec.channels != out_ch {
                            if let Some(ref o) = output {
                                o.stop();
                                o.reset();
                            }
                            if let Ok(new_out) = WasapiOut::open(cf.dec.sample_rate, cf.dec.channels) {
                                dsp.set_format(cf.dec.sample_rate, cf.dec.channels as usize);
                                new_out.start();
                                output = Some(new_out);
                            }
                        }

                        pcm_queue.clear();
                        pcm_read_idx = 0;
                        eof_reached = cf.eof;
                        consecutive_silent_frames = 0;
                        frames_played_since_seek = 0;
                        base_pos_ms = cf.dec.seek_ms(played_cf_ms);
                        current_path = Some(cf.path);
                        decoder = Some(cf.dec);
                        crossfade_queued = None;
                        crossfade_requested_gen = 0;
                        active_gen = SHARED.generation.fetch_add(1, Ordering::SeqCst) + 1;

                        SHARED.duration_ms.store(next_dur, Ordering::Relaxed);
                        SHARED.position_ms.store(base_pos_ms, Ordering::Relaxed);
                        SHARED.has_track.store(true, Ordering::Relaxed);
                        SHARED.is_playing.store(true, Ordering::Relaxed);

                        crate::player::on_crossfade_committed(cf.next_video_id, next_dur, active_gen);
                    }
                }

                std::thread::sleep(std::time::Duration::from_millis(12));
            }
            #[allow(unreachable_code)]
            {
                drop(_notifier_holder);
                let _ = VARIANT_TRUE;
                let _ = PROPVARIANT_CLEANUP_DUMMY;
                let _ = PWSTR::null();
            }
        })
        .expect("spawn audio engine thread");
    tx
}
