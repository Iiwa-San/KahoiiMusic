use crate::{emit_event, paths};
use once_cell::sync::Lazy;
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};
use std::f32::consts::PI;
use std::fs;
use std::sync::atomic::{AtomicI32, AtomicU64, Ordering};

pub const EQ_BAND_FREQS: [f32; 10] = [
    32.0, 64.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
];
pub const EQ_BAND_COUNT: usize = 10;
pub const SPECTRUM_BANDS: usize = 32;
pub const FFT_SIZE: usize = 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct AudioEffectsConfig {
    #[serde(default)]
    pub eq_enabled: bool,
    #[serde(default = "default_preset")]
    pub preset_name: String,
    #[serde(default)]
    pub preamp_db: f32,
    #[serde(default)]
    pub bands_db: [f32; 10],
    #[serde(default = "default_true")]
    pub normalize_enabled: bool,
    #[serde(default = "default_crossfade")]
    pub crossfade_ms: i32,
    #[serde(default = "default_true")]
    pub visualizer_enabled: bool,
}

fn default_preset() -> String {
    "Flat".to_owned()
}
fn default_true() -> bool {
    true
}
fn default_crossfade() -> i32 {
    2500
}

impl Default for AudioEffectsConfig {
    fn default() -> Self {
        Self {
            eq_enabled: false,
            preset_name: "Flat".to_owned(),
            preamp_db: 0.0,
            bands_db: [0.0; 10],
            normalize_enabled: true,
            crossfade_ms: 2500,
            visualizer_enabled: true,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct EqPresetInfo {
    pub name: &'static str,
    pub preamp_db: f32,
    pub bands_db: [f32; 10],
}

pub fn built_in_presets() -> Vec<EqPresetInfo> {
    vec![
        EqPresetInfo {
            name: "Flat",
            preamp_db: 0.0,
            bands_db: [0.0; 10],
        },
        EqPresetInfo {
            name: "Bass Boost",
            preamp_db: -2.0,
            bands_db: [6.5, 5.5, 4.0, 2.0, 0.0, 0.0, 0.5, 1.5, 2.0, 2.0],
        },
        EqPresetInfo {
            name: "Pop",
            preamp_db: -1.0,
            bands_db: [-1.5, 1.0, 3.0, 3.5, 2.0, -0.5, -1.0, 1.5, 2.5, 3.0],
        },
        EqPresetInfo {
            name: "Rock",
            preamp_db: -1.5,
            bands_db: [4.5, 3.5, 1.5, -1.5, -2.5, 0.5, 2.5, 3.5, 4.0, 4.5],
        },
        EqPresetInfo {
            name: "Vocal",
            preamp_db: -1.0,
            bands_db: [-2.5, -1.5, -0.5, 1.5, 3.5, 4.0, 3.0, 2.0, 1.0, 0.5],
        },
        EqPresetInfo {
            name: "EDM",
            preamp_db: -2.0,
            bands_db: [5.5, 4.5, 2.5, 0.0, -1.5, 1.0, 2.5, 3.5, 4.5, 4.0],
        },
        EqPresetInfo {
            name: "Jazz",
            preamp_db: -1.0,
            bands_db: [3.0, 2.0, 1.0, 2.0, -1.5, -1.5, 0.5, 2.0, 3.0, 3.5],
        },
        EqPresetInfo {
            name: "Late Night",
            preamp_db: 0.0,
            bands_db: [2.5, 2.0, 0.5, -0.5, 1.0, 2.0, 1.5, 0.5, -1.0, -2.0],
        },
    ]
}

static CONFIG: Lazy<RwLock<AudioEffectsConfig>> = Lazy::new(|| RwLock::new(load_from_disk()));
static CONFIG_VERSION: AtomicU64 = AtomicU64::new(1);
static CROSSFADE_MS_ATOMIC: AtomicI32 = AtomicI32::new(2500);
static SPECTRUM_SNAPSHOT: Lazy<Mutex<[f32; SPECTRUM_BANDS]>> =
    Lazy::new(|| Mutex::new([0.0; SPECTRUM_BANDS]));

fn load_from_disk() -> AudioEffectsConfig {
    let p = paths::audio_effects_json_file();
    let cfg = fs::read_to_string(p)
        .ok()
        .and_then(|s| serde_json::from_str::<AudioEffectsConfig>(&s).ok())
        .unwrap_or_default();
    let mut sanitized = cfg;
    sanitize_config(&mut sanitized);
    CROSSFADE_MS_ATOMIC.store(sanitized.crossfade_ms, Ordering::Relaxed);
    sanitized
}

fn sanitize_config(cfg: &mut AudioEffectsConfig) {
    cfg.preamp_db = cfg.preamp_db.clamp(-12.0, 12.0);
    for b in &mut cfg.bands_db {
        if !b.is_finite() {
            *b = 0.0;
        }
        *b = b.clamp(-12.0, 12.0);
    }
    if cfg.crossfade_ms < 0 {
        cfg.crossfade_ms = 0;
    } else if cfg.crossfade_ms > 8000 {
        cfg.crossfade_ms = 8000;
    }
    if cfg.preset_name.trim().is_empty() {
        cfg.preset_name = "Flat".to_owned();
    }
}

pub fn init_from_disk() {
    let cfg = load_from_disk();
    CROSSFADE_MS_ATOMIC.store(cfg.crossfade_ms, Ordering::Relaxed);
    *CONFIG.write() = cfg;
    CONFIG_VERSION.fetch_add(1, Ordering::Relaxed);
}

pub fn get_config() -> AudioEffectsConfig {
    CONFIG.read().clone()
}

pub fn set_config(mut next: AudioEffectsConfig, save: bool) {
    sanitize_config(&mut next);
    CROSSFADE_MS_ATOMIC.store(next.crossfade_ms, Ordering::Relaxed);
    if save {
        paths::ensure_directories_exist();
        if let Ok(json) = serde_json::to_string_pretty(&next) {
            let _ = fs::write(paths::audio_effects_json_file(), json);
        }
    }
    *CONFIG.write() = next;
    CONFIG_VERSION.fetch_add(1, Ordering::Relaxed);
    emit_event("audio_effects_changed", "{}");
}

pub fn crossfade_ms() -> i32 {
    CROSSFADE_MS_ATOMIC.load(Ordering::Relaxed)
}

pub fn get_spectrum_snapshot() -> [f32; SPECTRUM_BANDS] {
    *SPECTRUM_SNAPSHOT.lock()
}

pub fn clear_spectrum() {
    *SPECTRUM_SNAPSHOT.lock() = [0.0; SPECTRUM_BANDS];
}

#[derive(Clone, Copy, Default)]
struct BiquadCoeffs {
    b0: f32,
    b1: f32,
    b2: f32,
    a1: f32,
    a2: f32,
}

impl BiquadCoeffs {
    fn identity() -> Self {
        Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
        }
    }

    /// Robert Bristow-Johnson peaking EQ biquad coefficients.
    fn peaking(sample_rate: f32, freq_hz: f32, q: f32, gain_db: f32) -> Self {
        if gain_db.abs() < 0.05 || sample_rate <= 100.0 {
            return Self::identity();
        }
        let max_freq = sample_rate * 0.45;
        let f0 = freq_hz.min(max_freq).max(20.0);
        let a = 10.0f32.powf(gain_db / 40.0);
        let w0 = 2.0 * PI * f0 / sample_rate;
        let cos_w0 = w0.cos();
        let sin_w0 = w0.sin();
        let alpha = sin_w0 / (2.0 * q.max(0.1));

        let b0 = 1.0 + alpha * a;
        let b1 = -2.0 * cos_w0;
        let b2 = 1.0 - alpha * a;
        let a0 = 1.0 + alpha / a;
        let a1 = -2.0 * cos_w0;
        let a2 = 1.0 - alpha / a;

        let inv_a0 = 1.0 / a0;
        Self {
            b0: b0 * inv_a0,
            b1: b1 * inv_a0,
            b2: b2 * inv_a0,
            a1: a1 * inv_a0,
            a2: a2 * inv_a0,
        }
    }
}

#[derive(Clone, Copy, Default)]
struct BiquadState {
    x1: f32,
    x2: f32,
    y1: f32,
    y2: f32,
}

impl BiquadState {
    #[inline]
    fn process(&mut self, x: f32, c: &BiquadCoeffs) -> f32 {
        let y = c.b0 * x + c.b1 * self.x1 + c.b2 * self.x2 - c.a1 * self.y1 - c.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x;
        self.y2 = self.y1;
        self.y1 = y;
        y
    }
}

pub struct DspProcessor {
    sample_rate: u32,
    channels: usize,
    applied_version: u64,
    eq_enabled: bool,
    normalize_enabled: bool,
    preamp_linear: f32,
    coeffs: [BiquadCoeffs; EQ_BAND_COUNT],
    states: Vec<[BiquadState; EQ_BAND_COUNT]>,
    rms_env: f32,
    norm_gain: f32,
    fft_ring: [f32; FFT_SIZE],
    fft_pos: usize,
    hann: [f32; FFT_SIZE],
    smoothed_bands: [f32; SPECTRUM_BANDS],
}

impl DspProcessor {
    pub fn new(sample_rate: u32, channels: usize) -> Self {
        let mut hann = [0.0f32; FFT_SIZE];
        for (i, w) in hann.iter_mut().enumerate() {
            *w = 0.5 * (1.0 - (2.0 * PI * i as f32 / (FFT_SIZE - 1) as f32).cos());
        }
        let ch = channels.max(1).min(8);
        let mut proc_self = Self {
            sample_rate: sample_rate.max(8000),
            channels: ch,
            applied_version: 0,
            eq_enabled: false,
            normalize_enabled: true,
            preamp_linear: 1.0,
            coeffs: [BiquadCoeffs::identity(); EQ_BAND_COUNT],
            states: vec![[BiquadState::default(); EQ_BAND_COUNT]; ch],
            rms_env: 0.15,
            norm_gain: 1.0,
            fft_ring: [0.0; FFT_SIZE],
            fft_pos: 0,
            hann,
            smoothed_bands: [0.0; SPECTRUM_BANDS],
        };
        proc_self.sync_config();
        proc_self
    }

    pub fn set_format(&mut self, sample_rate: u32, channels: usize) {
        let ch = channels.max(1).min(8);
        let sr = sample_rate.max(8000);
        if sr != self.sample_rate || ch != self.channels {
            self.sample_rate = sr;
            self.channels = ch;
            self.states = vec![[BiquadState::default(); EQ_BAND_COUNT]; ch];
            self.applied_version = 0;
            self.sync_config();
        }
    }

    pub fn reset_state(&mut self) {
        for ch_states in &mut self.states {
            *ch_states = [BiquadState::default(); EQ_BAND_COUNT];
        }
        self.rms_env = 0.15;
        self.norm_gain = 1.0;
        self.fft_ring.fill(0.0);
        self.fft_pos = 0;
        self.smoothed_bands.fill(0.0);
        clear_spectrum();
    }

    fn sync_config(&mut self) {
        let ver = CONFIG_VERSION.load(Ordering::Relaxed);
        if ver == self.applied_version {
            return;
        }
        let cfg = CONFIG.read().clone();
        self.eq_enabled = cfg.eq_enabled;
        self.normalize_enabled = cfg.normalize_enabled;
        self.preamp_linear = if cfg.eq_enabled {
            10.0f32.powf(cfg.preamp_db / 20.0)
        } else {
            1.0
        };
        let sr = self.sample_rate as f32;
        for i in 0..EQ_BAND_COUNT {
            self.coeffs[i] = BiquadCoeffs::peaking(sr, EQ_BAND_FREQS[i], 1.414, cfg.bands_db[i]);
        }
        self.applied_version = ver;
    }

    /// Processes interleaved PCM frames in-place, then updates FFT spectrum & applies volume.
    pub fn process_chunk(&mut self, samples: &mut [f32], volume: f32) {
        self.sync_config();
        let ch = self.channels.max(1);
        let frames = samples.len() / ch;
        if frames == 0 {
            return;
        }

        let eq_on = self.eq_enabled;
        let preamp = self.preamp_linear;
        let norm_on = self.normalize_enabled;
        let mut sum_sq = 0.0f32;

        // 1. Apply 10-band EQ + preamp per channel and measure RMS
        for f in 0..frames {
            let base = f * ch;
            let mut mono = 0.0f32;
            for c in 0..ch {
                let mut s = samples[base + c];
                if eq_on {
                    s *= preamp;
                    let st = &mut self.states[c];
                    for b in 0..EQ_BAND_COUNT {
                        s = st[b].process(s, &self.coeffs[b]);
                    }
                }
                samples[base + c] = s;
                mono += s;
            }
            mono /= ch as f32;
            sum_sq += mono * mono;
        }

        // 2. Adaptive loudness normalization (~ -14 LUFS equivalent RMS target 0.18)
        let norm_gain = if norm_on {
            let chunk_rms = (sum_sq / frames as f32).sqrt();
            if chunk_rms > 0.008 {
                self.rms_env = self.rms_env * 0.96 + chunk_rms * 0.04;
                let desired = (0.18 / self.rms_env.max(0.03)).clamp(0.45, 2.0);
                let alpha = if desired < self.norm_gain { 0.08 } else { 0.015 };
                self.norm_gain = self.norm_gain * (1.0 - alpha) + desired * alpha;
            }
            self.norm_gain
        } else {
            1.0
        };

        // 3. Apply normalization + soft limiter + feed FFT ring + apply master volume
        let vol = volume.clamp(0.0, 1.0);
        for f in 0..frames {
            let base = f * ch;
            let mut mono_vis = 0.0f32;
            for c in 0..ch {
                let x = samples[base + c] * norm_gain;
                let limited = soft_limit(x);
                let final_s = if vol <= 0.001 { 0.0 } else { limited * vol };
                samples[base + c] = final_s;
                mono_vis += limited * (0.25 + 0.75 * vol);
            }
            self.fft_ring[self.fft_pos] = mono_vis / ch as f32;
            self.fft_pos = (self.fft_pos + 1) & (FFT_SIZE - 1);
        }

        self.update_fft_spectrum();
    }

    fn update_fft_spectrum(&mut self) {
        let mut real = [0.0f32; FFT_SIZE];
        let mut imag = [0.0f32; FFT_SIZE];
        for i in 0..FFT_SIZE {
            let idx = (self.fft_pos + i) & (FFT_SIZE - 1);
            real[i] = self.fft_ring[idx] * self.hann[i];
        }

        fft_radix2(&mut real, &mut imag);

        let nyquist = (self.sample_rate as f32) * 0.5;
        let min_f = 35.0f32;
        let max_f = nyquist.min(15500.0).max(4000.0);
        let ratio = max_f / min_f;

        for b in 0..SPECTRUM_BANDS {
            let f_lo = min_f * ratio.powf(b as f32 / SPECTRUM_BANDS as f32);
            let f_hi = min_f * ratio.powf((b + 1) as f32 / SPECTRUM_BANDS as f32);
            let k_lo = ((f_lo / nyquist) * (FFT_SIZE / 2) as f32).floor() as usize;
            let k_hi = ((f_hi / nyquist) * (FFT_SIZE / 2) as f32).ceil() as usize;
            let start = k_lo.clamp(1, FFT_SIZE / 2 - 1);
            let end = k_hi.clamp(start + 1, FFT_SIZE / 2);

            let mut peak = 0.0f32;
            for k in start..end {
                let mag = (real[k] * real[k] + imag[k] * imag[k]).sqrt() / (FFT_SIZE as f32 * 0.25);
                if mag > peak {
                    peak = mag;
                }
            }
            // dB scale mapping [-58dB .. 0dB] -> [0.0 .. 1.0]
            let db = 20.0 * (peak.max(1e-5)).log10();
            let norm = ((db + 54.0) / 52.0).clamp(0.0, 1.0).powf(1.15);
            let prev = self.smoothed_bands[b];
            let next = if norm > prev {
                prev * 0.32 + norm * 0.68
            } else {
                prev * 0.78 + norm * 0.22
            };
            self.smoothed_bands[b] = next;
        }

        *SPECTRUM_SNAPSHOT.lock() = self.smoothed_bands;
    }
}

#[inline]
fn soft_limit(x: f32) -> f32 {
    let ax = x.abs();
    if ax <= 0.85 {
        x
    } else {
        let sign = x.signum();
        let excess = (ax - 0.85) / 0.14;
        sign * (0.85 + 0.14 * excess.tanh())
    }
}

fn fft_radix2(real: &mut [f32; FFT_SIZE], imag: &mut [f32; FFT_SIZE]) {
    let mut j = 0usize;
    for i in 1..FFT_SIZE {
        let mut bit = FFT_SIZE >> 1;
        while (j & bit) != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            real.swap(i, j);
            imag.swap(i, j);
        }
    }

    let mut len = 2usize;
    while len <= FFT_SIZE {
        let ang = -2.0 * PI / (len as f32);
        let wlen_r = ang.cos();
        let wlen_i = ang.sin();
        let half = len >> 1;
        let mut i = 0usize;
        while i < FFT_SIZE {
            let mut wr = 1.0f32;
            let mut wi = 0.0f32;
            for k in 0..half {
                let u_r = real[i + k];
                let u_i = imag[i + k];
                let idx = i + k + half;
                let v_r = real[idx] * wr - imag[idx] * wi;
                let v_i = real[idx] * wi + imag[idx] * wr;

                real[i + k] = u_r + v_r;
                imag[i + k] = u_i + v_i;
                real[idx] = u_r - v_r;
                imag[idx] = u_i - v_i;

                let next_wr = wr * wlen_r - wi * wlen_i;
                wi = wr * wlen_i + wi * wlen_r;
                wr = next_wr;
            }
            i += len;
        }
        len <<= 1;
    }
}
