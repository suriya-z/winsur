//! In-memory 8-bit chiptune PCM WAV synthesizer + Win32 `PlaySoundW` (`SND_MEMORY | SND_ASYNC`) alerts.

use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use crate::model::NotifyKind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SoundCue {
    Done,
    Permission,
    Question,
    Plan,
    Error,
    Send,
    Jump,
}

impl From<NotifyKind> for SoundCue {
    fn from(kind: NotifyKind) -> Self {
        match kind {
            NotifyKind::Permission => Self::Permission,
            NotifyKind::Plan => Self::Plan,
            NotifyKind::Question => Self::Question,
            NotifyKind::Done => Self::Done,
        }
    }
}

#[derive(Clone, Copy)]
enum WaveShape {
    Square,
    Sawtooth,
}

/// Generates a 22.05 kHz 16-bit mono PCM WAV in memory matching `src/lib/sounds.ts` note sequences.
pub fn synthesize_wav(cue: SoundCue, volume_pct: u8) -> Vec<u8> {
    let sample_rate: u32 = 22_050;
    let (freqs, note_sec, shape): (&[f32], f32, WaveShape) = match cue {
        SoundCue::Done => (&[523.0, 659.0, 784.0], 0.08, WaveShape::Square),
        SoundCue::Permission => (&[392.0, 392.0, 330.0], 0.10, WaveShape::Square),
        SoundCue::Question => (&[440.0, 554.0], 0.09, WaveShape::Square),
        SoundCue::Plan => (&[349.0, 440.0, 523.0, 440.0], 0.07, WaveShape::Square),
        SoundCue::Error => (&[200.0, 150.0], 0.12, WaveShape::Sawtooth),
        SoundCue::Send => (&[660.0, 880.0], 0.05, WaveShape::Square),
        SoundCue::Jump => (&[300.0, 600.0], 0.05, WaveShape::Square),
    };

    let vol = (f32::from(volume_pct.min(100)) / 100.0) * 0.22;
    let note_samples = ((sample_rate as f32) * note_sec) as usize;
    let total_samples = note_samples * freqs.len();
    let data_bytes = (total_samples * 2) as u32;
    let mut wav = Vec::with_capacity(44 + data_bytes as usize);

    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&(sample_rate * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());

    for &freq in freqs {
        for i in 0..note_samples {
            let t = i as f32 / sample_rate as f32;
            let progress = i as f32 / (note_samples.max(1) as f32);
            let env = if progress < 0.08 {
                progress / 0.08
            } else {
                (1.0 - progress).powf(1.5)
            };
            let phase = (t * freq).fract();
            let raw = match shape {
                WaveShape::Square => {
                    if phase < 0.5 {
                        1.0
                    } else {
                        -1.0
                    }
                }
                WaveShape::Sawtooth => 2.0 * phase - 1.0,
            };
            let s = (raw * vol * env * 32767.0).clamp(-32767.0, 32767.0) as i16;
            wav.extend_from_slice(&s.to_le_bytes());
        }
    }
    wav
}

fn custom_wav_path(cue: SoundCue) -> Option<PathBuf> {
    let home = std::env::var_os("USERPROFILE")?;
    let name = match cue {
        SoundCue::Done => "done.wav",
        SoundCue::Permission => "permission.wav",
        SoundCue::Question => "question.wav",
        SoundCue::Plan => "plan.wav",
        SoundCue::Error => "error.wav",
        SoundCue::Send => "send.wav",
        SoundCue::Jump => "jump.wav",
    };
    let p = PathBuf::from(home)
        .join(".winsur")
        .join("sounds")
        .join(name);
    p.is_file().then_some(p)
}

fn active_wav_slot() -> &'static Mutex<Vec<u8>> {
    static SLOT: OnceLock<Mutex<Vec<u8>>> = OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(Vec::new()))
}

pub fn play_cue(cue: SoundCue, enabled: bool, volume_pct: u8) {
    if !enabled || volume_pct == 0 {
        return;
    }
    let wav = custom_wav_path(cue)
        .and_then(|p| std::fs::read(p).ok())
        .filter(|b| b.len() > 44)
        .unwrap_or_else(|| synthesize_wav(cue, volume_pct));

    use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};
    use windows::core::PCWSTR;

    let Ok(mut slot) = active_wav_slot().lock() else {
        return;
    };
    // Stop any currently playing async memory waveform before replacing its backing buffer.
    // SAFETY: Passing `None` stops active playback safely so the old buffer can be dropped.
    unsafe {
        let _ = PlaySoundW(PCWSTR::null(), None, SND_MEMORY);
    }
    *slot = wav;
    let ptr = slot.as_ptr() as *const u16;
    // SAFETY: `slot` remains locked-protected static memory until stopped before replacement.
    unsafe {
        let _ = PlaySoundW(PCWSTR(ptr), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wav_header_and_payload_match_riff_pcm_spec() {
        let wav = synthesize_wav(SoundCue::Done, 80);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        let data_len = u32::from_le_bytes([wav[40], wav[41], wav[42], wav[43]]) as usize;
        assert_eq!(wav.len(), 44 + data_len);
    }
}
