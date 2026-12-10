//! The ringtone of an incoming call.
//!
//! A call that only shows a bar in the window is missed by whoever is not
//! looking at it (#62). The tone is synthesised, two soft notes and a pause,
//! so there is no sound file to ship and nothing to decode: a short sum of
//! sines on the default output, for as long as the call rings.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use tracing::{info, warn};

/// One ring: the two notes and the pause after them, in seconds.
const CYCLE: f64 = 3.0;
/// The notes, as (start, length, frequency): a falling major third, the
/// kind of interval a phone chime uses, soft enough not to startle.
const NOTES: [(f64, f64, f64); 2] = [(0.0, 0.42, 659.25), (0.45, 0.6, 523.25)];
/// Loudness, of a full-scale sample. Kept low: it plays on top of whatever
/// else is on.
const GAIN: f32 = 0.22;

/// The tone's sample at `t` seconds from when it started ringing.
///
/// Each note opens in 10 ms (no click) and decays like a struck bell; a
/// quieter octave above gives it some body. Between the notes and in the
/// pause after them it is silence.
pub fn sample_at(t: f64) -> f32 {
    let at = t.rem_euclid(CYCLE);
    let mut v = 0.0f64;
    for (start, len, freq) in NOTES {
        let n = at - start;
        if !(0.0..len).contains(&n) {
            continue;
        }
        let attack = (n / 0.010).min(1.0);
        let decay = (-n * 5.0).exp() * (1.0 - n / len).max(0.0);
        let phase = std::f64::consts::TAU * freq * n;
        v += attack * decay * (phase.sin() + 0.3 * (2.0 * phase).sin()) / 1.3;
    }
    (v as f32 * GAIN).clamp(-1.0, 1.0)
}

/// The ringtone, playing until dropped.
///
/// The stream lives on a thread of its own: a cpal stream cannot move
/// between threads, and the state that decides when to ring is async.
pub struct Ringer {
    stop: Arc<AtomicBool>,
}

impl Ringer {
    /// Starts ringing on the default output.
    pub fn start() -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        std::thread::spawn(move || {
            let stream = match open() {
                Ok(s) => s,
                Err(e) => {
                    warn!("ringtone not played: {e:#}");
                    return;
                }
            };
            info!("ringing");
            while !flag.load(Ordering::Relaxed) {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            drop(stream);
        });
        Ringer { stop }
    }
}

impl Drop for Ringer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// The output stream that plays [`sample_at`], in the device's own format:
/// an `f32` stream on a 16-bit card plays silence, without an error.
fn open() -> Result<cpal::Stream> {
    let device = cpal::default_host()
        .default_output_device()
        .context("no output device")?;
    let config = device
        .default_output_config()
        .context("output configuration not readable")?;
    let rate = config.sample_rate().0 as f64;
    let channels = config.channels() as usize;
    let format = config.sample_format();
    let cfg: cpal::StreamConfig = config.into();

    fn build<T: cpal::SizedSample + cpal::FromSample<f32>>(
        device: &cpal::Device,
        cfg: &cpal::StreamConfig,
        rate: f64,
        channels: usize,
    ) -> Result<cpal::Stream> {
        let mut n: u64 = 0;
        let stream = device.build_output_stream(
            cfg,
            move |out: &mut [T], _: &cpal::OutputCallbackInfo| {
                for frame in out.chunks_mut(channels) {
                    let s = T::from_sample(sample_at(n as f64 / rate));
                    frame.fill(s);
                    n += 1;
                }
            },
            |e| warn!("ringtone output error: {e}"),
            None,
        )?;
        Ok(stream)
    }

    let stream = match format {
        cpal::SampleFormat::F32 => build::<f32>(&device, &cfg, rate, channels)?,
        cpal::SampleFormat::I16 => build::<i16>(&device, &cfg, rate, channels)?,
        cpal::SampleFormat::U16 => build::<u16>(&device, &cfg, rate, channels)?,
        other => anyhow::bail!("output format {other:?} not supported"),
    };
    stream.play().context("ringtone stream not started")?;
    Ok(stream)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_rings_then_pauses() {
        let loud = |from: f64, to: f64| {
            (0..((to - from) * 8000.0) as usize)
                .map(|i| sample_at(from + i as f64 / 8000.0).abs())
                .fold(0.0f32, f32::max)
        };
        assert!(loud(0.05, 0.3) > 0.05, "the first note is heard");
        assert!(loud(0.5, 0.8) > 0.05, "the second note is heard");
        assert_eq!(loud(1.2, 2.9), 0.0, "the pause is silent");
        assert!(loud(3.05, 3.3) > 0.05, "and it rings again");
    }

    /// Writes two rings to `SLAQ_RING_WAV`, to hear the tone without a call.
    #[test]
    #[ignore]
    fn write_ring_wav() {
        let Some(path) = std::env::var_os("SLAQ_RING_WAV") else {
            return;
        };
        let samples: Vec<i16> = (0..(2.0 * CYCLE * 48_000.0) as usize)
            .map(|i| (sample_at(i as f64 / 48_000.0) * i16::MAX as f32) as i16)
            .collect();
        let mut w = crate::calls::wav::WavWriter::create(std::path::Path::new(&path)).unwrap();
        w.write(&samples).unwrap();
        w.finish().unwrap();
    }

    #[test]
    fn it_never_clips_and_starts_without_a_click() {
        for i in 0..(CYCLE * 8000.0) as usize {
            assert!(sample_at(i as f64 / 8000.0).abs() <= GAIN);
        }
        assert!(sample_at(0.0).abs() < 1e-6);
    }
}
