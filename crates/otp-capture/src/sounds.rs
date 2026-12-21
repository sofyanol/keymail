//! Pure-Rust synthesizer for modern, soothing micro-sounds (no external assets).

use crate::config::SoundStyle;
use std::f32::consts::TAU;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SoundEvent {
    /// Verification code captured / Cursor Orb popped in.
    CodeCaptured,
    /// Copy or auto-type succeeded.
    ActionSuccess,
    /// Activation link detected (calm distinctive alert).
    LinkAlert,
}

const SAMPLE_RATE: u32 = 44_100;

/// Plays a gentle synthesized sound asynchronously without blocking the UI thread.
pub fn play(style: SoundStyle, event: SoundEvent, volume_percent: u8) {
    if style == SoundStyle::Off || volume_percent == 0 {
        return;
    }
    #[cfg(target_os = "windows")]
    {
        if style == SoundStyle::System {
            let alias: Vec<u16> = "SystemNotification\0".encode_utf16().collect();
            unsafe {
                windows_sys::Win32::Media::Audio::PlaySoundW(
                    alias.as_ptr(),
                    std::ptr::null_mut(),
                    windows_sys::Win32::Media::Audio::SND_ALIAS
                        | windows_sys::Win32::Media::Audio::SND_ASYNC
                        | windows_sys::Win32::Media::Audio::SND_NODEFAULT,
                );
            }
            return;
        }
        let wav = synthesize_wav(style, event, volume_percent);
        std::thread::spawn(move || unsafe {
            // SND_MEMORY | SND_SYNC | SND_NODEFAULT keeps the buffer alive on this thread.
            let flags = windows_sys::Win32::Media::Audio::SND_MEMORY
                | windows_sys::Win32::Media::Audio::SND_SYNC
                | windows_sys::Win32::Media::Audio::SND_NODEFAULT;
            windows_sys::Win32::Media::Audio::PlaySoundW(
                wav.as_ptr().cast(),
                std::ptr::null_mut(),
                flags,
            );
        });
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (style, event, volume_percent);
    }
}

/// Generates a 44.1 kHz 16-bit mono PCM WAV buffer with soft attack and natural decay.
pub fn synthesize_wav(style: SoundStyle, event: SoundEvent, volume_percent: u8) -> Vec<u8> {
    let gain = (volume_percent.min(100) as f32 / 100.0) * 0.34;
    let notes: &[(f32, f32, f32)] = match (style, event) {
        // (start_secs, freq_hz, duration_secs)
        (SoundStyle::ModernGlass, SoundEvent::CodeCaptured) => {
            &[(0.0, 587.33, 0.22), (0.065, 880.0, 0.28)]
        }
        (SoundStyle::ModernGlass, SoundEvent::ActionSuccess) => {
            &[(0.0, 783.99, 0.10), (0.055, 1046.5, 0.18)]
        }
        (SoundStyle::ModernGlass, SoundEvent::LinkAlert) => &[
            (0.0, 523.25, 0.18),
            (0.09, 659.25, 0.20),
            (0.18, 783.99, 0.26),
        ],
        (SoundStyle::SoftWarm, SoundEvent::CodeCaptured) => {
            &[(0.0, 440.0, 0.24), (0.08, 554.37, 0.28)]
        }
        (SoundStyle::SoftWarm, SoundEvent::ActionSuccess) => {
            &[(0.0, 523.25, 0.14), (0.06, 659.25, 0.16)]
        }
        (SoundStyle::SoftWarm, SoundEvent::LinkAlert) => {
            &[(0.0, 392.0, 0.22), (0.11, 523.25, 0.26)]
        }
        _ => &[(0.0, 660.0, 0.14)],
    };

    let total_secs = notes.iter().map(|(s, _, d)| s + d).fold(0.2_f32, f32::max) + 0.04;
    let total_samples = (total_secs * SAMPLE_RATE as f32) as usize;
    let mut pcm = vec![0_i16; total_samples];

    for &(start, freq, dur) in notes {
        let start_idx = (start * SAMPLE_RATE as f32) as usize;
        let len = (dur * SAMPLE_RATE as f32) as usize;
        for i in 0..len {
            let idx = start_idx + i;
            if idx >= total_samples {
                break;
            }
            let t = i as f32 / SAMPLE_RATE as f32;
            let progress = t / dur;
            // Smooth fast attack (8ms) + silky exponential decay for zero clicks.
            let attack = (t / 0.008).min(1.0);
            let decay = (-progress * 5.2).exp() * (1.0 - progress.powi(4));
            let env = attack * decay;

            let tone = match style {
                SoundStyle::ModernGlass => {
                    // Pure sine + gentle harmonic shimmer.
                    (TAU * freq * t).sin()
                        + 0.22 * (TAU * freq * 2.0 * t).sin() * (-progress * 7.0).exp()
                }
                _ => {
                    // Warm rounded fundamental.
                    (TAU * freq * t).sin()
                        + 0.10 * (TAU * freq * 3.0 * t).sin() * (-progress * 9.0).exp()
                }
            };
            let sample = (tone * env * gain * 32_767.0).clamp(-32_767.0, 32_767.0);
            pcm[idx] = pcm[idx].saturating_add(sample as i16);
        }
    }

    encode_wav(&pcm)
}

fn encode_wav(samples: &[i16]) -> Vec<u8> {
    let data_bytes = (samples.len() * 2) as u32;
    let mut buf = Vec::with_capacity(44 + data_bytes as usize);
    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    buf.extend_from_slice(b"WAVE");
    buf.extend_from_slice(b"fmt ");
    buf.extend_from_slice(&16_u32.to_le_bytes()); // PCM chunk size
    buf.extend_from_slice(&1_u16.to_le_bytes()); // PCM format
    buf.extend_from_slice(&1_u16.to_le_bytes()); // Mono
    buf.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    buf.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes()); // Byte rate
    buf.extend_from_slice(&2_u16.to_le_bytes()); // Block align
    buf.extend_from_slice(&16_u16.to_le_bytes()); // Bits per sample
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&data_bytes.to_le_bytes());
    for &s in samples {
        buf.extend_from_slice(&s.to_le_bytes());
    }
    buf
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn synthesizes_valid_pcm_wav_header() {
        let wav = synthesize_wav(SoundStyle::ModernGlass, SoundEvent::CodeCaptured, 70);
        assert!(wav.len() > 1000);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[12..16], b"fmt ");
        assert_eq!(&wav[36..40], b"data");
    }
}
