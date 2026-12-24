use std::fs::{self, File};
use std::io::{BufWriter, Read, Write};
use std::path::Path;

pub const SAMPLE_RATE: u32 = 44_100;

#[derive(Debug, Clone)]
pub struct ProcessedAudio {
    pub duration_sec: f64,
    pub size_bytes: u64,
    pub peak_db: f32,
}

struct CombFilter {
    buf: Vec<f32>,
    idx: usize,
    feedback: f32,
    damp1: f32,
    damp2: f32,
    filter_store: f32,
}

impl CombFilter {
    fn new(size: usize, feedback: f32, damp: f32) -> Self {
        Self {
            buf: vec![0.0; size.max(1)],
            idx: 0,
            feedback,
            damp1: damp,
            damp2: 1.0 - damp,
            filter_store: 0.0,
        }
    }

    #[inline]
    fn process(&mut self, input: f32) -> f32 {
        let output = self.buf[self.idx];
        self.filter_store = output * self.damp2 + self.filter_store * self.damp1;
        self.buf[self.idx] = input + self.filter_store * self.feedback;
        self.idx += 1;
        if self.idx >= self.buf.len() {
            self.idx = 0;
        }
        output
    }
}

struct AllpassFilter {
    buf: Vec<f32>,
    idx: usize,
    feedback: f32,
}

impl AllpassFilter {
    fn new(size: usize, feedback: f32) -> Self {
        Self {
            buf: vec![0.0; size.max(1)],
            idx: 0,
            feedback,
        }
    }

    #[inline]
    fn process(&mut self, input: f32) -> f32 {
        let buf_out = self.buf[self.idx];
        let output = -input + buf_out;
        self.buf[self.idx] = input + buf_out * self.feedback;
        self.idx += 1;
        if self.idx >= self.buf.len() {
            self.idx = 0;
        }
        output
    }
}

/// Apply pure-Rust vocal mastering & write a 44.1kHz mono 16-bit PCM WAV file.
pub fn process_pcm_to_wav(
    raw_pcm_path: &Path,
    out_wav_path: &Path,
    preset: &str,
) -> Result<ProcessedAudio, String> {
    let mut raw_file =
        File::open(raw_pcm_path).map_err(|e| format!("Gagal membuka file PCM mentah: {}", e))?;
    let mut bytes = Vec::new();
    raw_file
        .read_to_end(&mut bytes)
        .map_err(|e| format!("Gagal membaca data audio: {}", e))?;

    if bytes.len() < 4 {
        return Err("Rekaman kosong atau terlalu pendek.".to_string());
    }

    let sample_count = bytes.len() / 2;
    let mut samples = Vec::with_capacity(sample_count);
    for chunk in bytes.chunks_exact(2) {
        let s = i16::from_le_bytes([chunk[0], chunk[1]]);
        samples.push(s as f32 / 32768.0);
    }

    // 1. Remove DC offset
    let mean = samples.iter().copied().sum::<f32>() / (samples.len() as f32);
    for s in &mut samples {
        *s -= mean;
    }

    // 2. First-order high-pass filter (~80 Hz) to cut rumble & plosive thumps
    let dt = 1.0 / SAMPLE_RATE as f32;
    let rc = 1.0 / (2.0 * std::f32::consts::PI * 80.0);
    let alpha = rc / (rc + dt);
    let mut prev_x = 0.0f32;
    let mut prev_y = 0.0f32;
    for s in &mut samples {
        let x = *s;
        let y = alpha * (prev_y + x - prev_x);
        prev_x = x;
        prev_y = y;
        *s = y;
    }

    let mode = preset.trim().to_ascii_lowercase();
    match mode.as_str() {
        "natural" => {
            apply_soft_limiter(&mut samples, 1.05);
        }
        "studio" => {
            apply_presence_tilt(&mut samples, 0.16);
            apply_compressor(&mut samples, 0.35, 3.0, 1.35);
            apply_reverb(&mut samples, 0.10, 0.66, 0.40);
            apply_soft_limiter(&mut samples, 1.15);
        }
        _ => {
            // "karaoke" (default): warm vocal presence + smooth compression + Schroeder reverb
            apply_presence_tilt(&mut samples, 0.18);
            apply_compressor(&mut samples, 0.32, 3.0, 1.40);
            apply_reverb(&mut samples, 0.18, 0.78, 0.32);
            apply_soft_limiter(&mut samples, 1.15);
        }
    }

    // 3. Peak normalize to -1.0 dBFS (~0.891) without boosting pure silence excessively
    let mut max_abs = 0.0f32;
    for &s in &samples {
        let a = s.abs();
        if a > max_abs {
            max_abs = a;
        }
    }

    let target_peak = 0.89125f32; // -1.0 dBFS
    if max_abs > 0.002 {
        let gain = (target_peak / max_abs).min(8.0);
        for s in &mut samples {
            *s = (*s * gain).clamp(-0.999, 0.999);
        }
        max_abs = (max_abs * gain).min(0.999);
    }

    let peak_db = if max_abs > 1e-6 {
        20.0 * max_abs.log10()
    } else {
        -96.0
    };

    if let Some(parent) = out_wav_path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Gagal membuat folder rekaman: {}", e))?;
    }

    let data_bytes = (samples.len() as u32) * 2;
    let riff_size = 36u32.saturating_add(data_bytes);
    let byte_rate = SAMPLE_RATE * 2;

    let out_file =
        File::create(out_wav_path).map_err(|e| format!("Gagal membuat file WAV: {}", e))?;
    let mut writer = BufWriter::with_capacity(64 * 1024, out_file);

    writer.write_all(b"RIFF").map_err(|e| e.to_string())?;
    writer.write_all(&riff_size.to_le_bytes()).map_err(|e| e.to_string())?;
    writer.write_all(b"WAVE").map_err(|e| e.to_string())?;
    writer.write_all(b"fmt ").map_err(|e| e.to_string())?;
    writer.write_all(&16u32.to_le_bytes()).map_err(|e| e.to_string())?; // PCM fmt chunk size
    writer.write_all(&1u16.to_le_bytes()).map_err(|e| e.to_string())?; // PCM format
    writer.write_all(&1u16.to_le_bytes()).map_err(|e| e.to_string())?; // Mono
    writer.write_all(&SAMPLE_RATE.to_le_bytes()).map_err(|e| e.to_string())?;
    writer.write_all(&byte_rate.to_le_bytes()).map_err(|e| e.to_string())?;
    writer.write_all(&2u16.to_le_bytes()).map_err(|e| e.to_string())?; // Block align
    writer.write_all(&16u16.to_le_bytes()).map_err(|e| e.to_string())?; // Bits per sample
    writer.write_all(b"data").map_err(|e| e.to_string())?;
    writer.write_all(&data_bytes.to_le_bytes()).map_err(|e| e.to_string())?;

    for s in samples {
        let q = (s * 32767.0).round().clamp(-32768.0, 32767.0) as i16;
        writer.write_all(&q.to_le_bytes()).map_err(|e| e.to_string())?;
    }
    writer.flush().map_err(|e| e.to_string())?;

    let size_bytes = 44u64 + data_bytes as u64;
    let duration_sec = (sample_count as f64) / (SAMPLE_RATE as f64);
    Ok(ProcessedAudio {
        duration_sec,
        size_bytes,
        peak_db,
    })
}

fn apply_presence_tilt(samples: &mut [f32], amount: f32) {
    // Gentle high-frequency vocal clarity boost using a 1-sample differentiator blend.
    let mut prev = 0.0f32;
    for s in samples.iter_mut() {
        let x = *s;
        let high = x - prev;
        prev = x;
        *s = x + high * amount;
    }
}

fn apply_compressor(samples: &mut [f32], threshold: f32, ratio: f32, makeup: f32) {
    let attack = (-1.0 / (SAMPLE_RATE as f32 * 0.008)).exp();
    let release = (-1.0 / (SAMPLE_RATE as f32 * 0.120)).exp();
    let mut env = 0.0f32;
    let slope = 1.0 - (1.0 / ratio);

    for s in samples.iter_mut() {
        let abs_s = s.abs();
        let coeff = if abs_s > env { attack } else { release };
        env = coeff * env + (1.0 - coeff) * abs_s;

        let gain = if env > threshold {
            let over = env / threshold;
            over.powf(-slope)
        } else {
            1.0
        };
        *s *= gain * makeup;
    }
}

fn apply_reverb(samples: &mut [f32], wet: f32, feedback: f32, damp: f32) {
    let mut combs = [
        CombFilter::new(1557, feedback, damp),
        CombFilter::new(1617, feedback, damp),
        CombFilter::new(1491, feedback, damp),
        CombFilter::new(1422, feedback, damp),
    ];
    let mut ap1 = AllpassFilter::new(225, 0.5);
    let mut ap2 = AllpassFilter::new(556, 0.5);
    let dry = 1.0 - (wet * 0.45);

    for s in samples.iter_mut() {
        let x = *s;
        let inp = x * 0.25;
        let mut sum = 0.0f32;
        for c in &mut combs {
            sum += c.process(inp);
        }
        let diffused = ap2.process(ap1.process(sum));
        *s = x * dry + diffused * wet;
    }
}

fn apply_soft_limiter(samples: &mut [f32], drive: f32) {
    for s in samples.iter_mut() {
        *s = (*s * drive).tanh();
    }
}
