//! Start/stop cues: a short, soft "pop" (a pure tone gliding up when listening begins, down when it
//! ends), synthesized in memory and played asynchronously.
use std::sync::Mutex;
use windows::core::PCWSTR;
use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};

const RATE: u32 = 44_100;
const SECONDS: f32 = 0.11;
/// Peak amplitude at 100% volume: cues should sit well below the user's music and voice.
const PEAK: f32 = 0.32;

#[derive(Clone, Copy, PartialEq)]
pub enum Cue { Start, Stop }

fn pop(from: f32, to: f32, volume: f32) -> Vec<u8> {
    let total = (RATE as f32 * SECONDS) as usize;
    let mut phase = 0f32;
    let samples: Vec<f32> = (0..total).map(|i| {
        let x = i as f32 / total as f32;
        // Exponential glide sounds like a single pitch movement rather than a slide.
        let frequency = from * (to / from).powf((x * 1.6).min(1.0));
        phase += std::f32::consts::TAU * frequency / RATE as f32;
        let attack = (x / 0.06).min(1.0);
        let release = (1.0 - x).powi(2);
        let envelope = (attack * std::f32::consts::FRAC_PI_2).sin() * release;
        PEAK * volume * envelope * phase.sin()
    }).collect();
    wav(&samples)
}

fn wav(samples: &[f32]) -> Vec<u8> {
    let data = (samples.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&RATE.to_le_bytes());
    out.extend_from_slice(&(RATE * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data.to_le_bytes());
    for sample in samples { out.extend_from_slice(&((sample.clamp(-1.0, 1.0) * i16::MAX as f32) as i16).to_le_bytes()); }
    out
}

/// `volume` is 1-100.
pub fn play(cue: Cue, volume: u8) {
    // PlaySound with SND_ASYNC reads the buffer while it plays: it must outlive the call, so the last
    // buffer stays here until the next cue replaces it (PlaySound stops the previous one first).
    static PLAYING: Mutex<Vec<u8>> = Mutex::new(Vec::new());
    let volume = f32::from(volume.clamp(1, 100)) / 100.0;
    let bytes = match cue { Cue::Start => pop(520.0, 860.0, volume), Cue::Stop => pop(860.0, 520.0, volume) };
    let Ok(mut playing) = PLAYING.lock() else { return };
    unsafe {
        let _ = PlaySoundW(PCWSTR::null(), None, SND_NODEFAULT);
        *playing = bytes;
        let _ = PlaySoundW(PCWSTR(playing.as_ptr().cast()), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT);
    }
}

#[cfg(test)]
mod tests {
    #[test] fn pop_is_a_quiet_valid_pcm_wav() {
        let bytes = super::pop(520.0, 860.0, 1.0);
        assert_eq!(&bytes[..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(bytes[40..44].try_into().unwrap()) as usize, bytes.len() - 44);
        let peak = bytes[44..].chunks(2).map(|c| i16::from_le_bytes([c[0], c[1]]).unsigned_abs()).max().unwrap();
        assert!(peak <= (super::PEAK * i16::MAX as f32) as u16 + 1);
    }
}
