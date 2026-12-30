//! Default microphone through cpal (WASAPI), mixed to mono and resampled to Whisper's 16 kHz.
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample};
use std::sync::{atomic::{AtomicU32, Ordering}, Arc, Mutex};

pub const RATE: u32 = 16_000;

pub struct Capture {
    stream: cpal::Stream,
    samples: Arc<Mutex<Vec<f32>>>,
    rate: u32,
    level: Arc<AtomicU32>,
}

fn build<T>(device: &cpal::Device, config: cpal::StreamConfig, samples: Arc<Mutex<Vec<f32>>>, level: Arc<AtomicU32>) -> Result<cpal::Stream, String>
where T: SizedSample, f32: FromSample<T> {
    let channels = usize::from(config.channels.max(1));
    device.build_input_stream::<T, _, _>(config, move |data: &[T], _| {
        let mut peak = 0f32;
        let mut buffer = samples.lock().unwrap();
        for frame in data.chunks(channels) {
            let value = frame.iter().map(|s| s.to_sample::<f32>()).sum::<f32>() / frame.len() as f32;
            peak = peak.max(value.abs());
            buffer.push(value);
        }
        // Smoothed peak for the overlay: rises at once, falls gently.
        let previous = f32::from_bits(level.load(Ordering::Relaxed));
        level.store(peak.max(previous * 0.82).to_bits(), Ordering::Relaxed);
    }, |error| eprintln!("Dictation microphone: {error}"), None).map_err(|e| format!("dictation_microphone: {e}"))
}

impl Capture {
    pub fn start() -> Result<Self, String> {
        let device = cpal::default_host().default_input_device().ok_or("dictation_no_microphone")?;
        let supported = device.default_input_config().map_err(|e| format!("dictation_microphone: {e}"))?;
        let (rate, format, config) = (supported.sample_rate(), supported.sample_format(), supported.config());
        let samples = Arc::new(Mutex::new(Vec::with_capacity(rate as usize * 30)));
        let level = Arc::new(AtomicU32::new(0));
        let (s, l) = (samples.clone(), level.clone());
        let stream = match format {
            SampleFormat::F32 => build::<f32>(&device, config, s, l),
            SampleFormat::I16 => build::<i16>(&device, config, s, l),
            SampleFormat::I32 => build::<i32>(&device, config, s, l),
            SampleFormat::U16 => build::<u16>(&device, config, s, l),
            SampleFormat::U8 => build::<u8>(&device, config, s, l),
            other => Err(format!("dictation_microphone: unsupported sample format {other}")),
        }?;
        stream.play().map_err(|e| format!("dictation_microphone: {e}"))?;
        Ok(Self { stream, samples, rate, level })
    }

    /// Current input level, 0..1.
    pub fn level(&self) -> f32 { f32::from_bits(self.level.load(Ordering::Relaxed)).clamp(0.0, 1.0) }

    pub fn seconds(&self) -> f32 { self.samples.lock().unwrap().len() as f32 / self.rate as f32 }

    /// Stops the microphone and returns 16 kHz mono samples.
    pub fn finish(self) -> Vec<f32> {
        drop(self.stream);
        let samples = std::mem::take(&mut *self.samples.lock().unwrap());
        resample(&samples, self.rate)
    }
}

/// Box-filtered decimation (an adequate low-pass for speech) or linear interpolation when upsampling.
pub fn resample(input: &[f32], from: u32) -> Vec<f32> {
    let clamp = |v: f32| if v.is_finite() { v.clamp(-1.0, 1.0) } else { 0.0 };
    if from == RATE || input.is_empty() { return input.iter().copied().map(clamp).collect(); }
    let ratio = from as f64 / RATE as f64;
    let count = (input.len() as f64 / ratio).floor() as usize;
    (0..count).map(|i| {
        let start = i as f64 * ratio;
        let a = start.floor() as usize;
        if ratio >= 1.0 {
            let b = ((start + ratio).floor() as usize).clamp(a + 1, input.len());
            clamp(input[a..b].iter().sum::<f32>() / (b - a) as f32)
        } else {
            let t = (start - a as f64) as f32;
            let next = input.get(a + 1).copied().unwrap_or(input[a]);
            clamp(input[a] * (1.0 - t) + next * t)
        }
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn resampling_keeps_duration_and_range() {
        let tone: Vec<f32> = (0..48_000).map(|i| (i as f32 * 0.05).sin() * 1.5).collect();
        let out = resample(&tone, 48_000);
        assert_eq!(out.len(), 16_000);
        assert!(out.iter().all(|v| v.abs() <= 1.0));
        assert_eq!(resample(&vec![0.25; 8_000], 8_000).len(), 16_000);
        assert_eq!(resample(&[0.5, f32::NAN], RATE), vec![0.5, 0.0]);
        // A constant survives decimation unchanged.
        assert!(resample(&vec![0.3; 44_100], 44_100).iter().all(|v| (v - 0.3).abs() < 1e-6));
    }
}
