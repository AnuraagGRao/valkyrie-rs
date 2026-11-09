//! Real-Time Windows WASAPI Loopback Audio Capture Engine (Kei OS)
//!
//! Captures all in-game Valorant audio and Discord comms directly from the default
//! Windows audio endpoint using zero-latency WASAPI Loopback.
//! Stores rolling PCM samples in memory and exports synchronous 48kHz stereo WAV slices
//! for clean, gapless AAC remuxing alongside hardware NVENC video.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, Stream, StreamConfig};
use parking_lot::RwLock;

/// Rolling Circular Audio Buffer storing 16-bit PCM stereo samples
pub struct AudioRingBuffer {
    max_duration: Duration,
    sample_rate: u32,
    channels: u16,
    // (Timestamp, Left sample, Right sample)
    samples: VecDeque<(Instant, i16, i16)>,
}

impl AudioRingBuffer {
    pub fn new(max_duration: Duration, sample_rate: u32, channels: u16) -> Self {
        let capacity = (sample_rate as usize) * (max_duration.as_secs() as usize + 5);
        Self {
            max_duration,
            sample_rate,
            channels,
            samples: VecDeque::with_capacity(capacity),
        }
    }

    pub fn push_stereo_samples(&mut self, timestamp: Instant, left: i16, right: i16) {
        self.samples.push_back((timestamp, left, right));
        self.purge_expired();
    }

    fn purge_expired(&mut self) {
        let now = Instant::now();
        while let Some(&(ts, _, _)) = self.samples.front() {
            if now.duration_since(ts) > self.max_duration {
                self.samples.pop_front();
            } else {
                break;
            }
        }
    }

    /// Exports the last `duration` of audio as a standard 16-bit 48kHz stereo WAV file
    pub fn export_wav_slice(&self, duration: Duration, output_wav: &Path) -> Result<()> {
        let mut slice_samples: Vec<(i16, i16)> = Vec::with_capacity(self.samples.len());
        for &(ts, l, r) in &self.samples {
            if ts.elapsed() <= duration {
                slice_samples.push((l, r));
            }
        }

        if slice_samples.is_empty() {
            // Write 1 second of silence if empty to avoid muxer crash
            let silence_count = (self.sample_rate as usize) * (duration.as_secs() as usize).max(1);
            slice_samples.resize(silence_count, (0, 0));
        }

        let num_samples = slice_samples.len();
        let data_size = (num_samples * 2 * 2) as u32; // 2 channels * 2 bytes per sample
        let file_size = 36 + data_size;

        let file = File::create(output_wav)
            .with_context(|| format!("Failed to create audio WAV slice at {}", output_wav.display()))?;
        let mut writer = BufWriter::new(file);

        // RIFF Header
        writer.write_all(b"RIFF")?;
        writer.write_all(&file_size.to_le_bytes())?;
        writer.write_all(b"WAVE")?;

        // fmt chunk
        writer.write_all(b"fmt ")?;
        writer.write_all(&16u32.to_le_bytes())?; // Chunk size 16
        writer.write_all(&1u16.to_le_bytes())?;  // Audio format 1 (PCM)
        writer.write_all(&self.channels.to_le_bytes())?;
        writer.write_all(&self.sample_rate.to_le_bytes())?;
        let byte_rate = self.sample_rate * (self.channels as u32) * 2;
        writer.write_all(&byte_rate.to_le_bytes())?;
        let block_align = self.channels * 2;
        writer.write_all(&block_align.to_le_bytes())?;
        writer.write_all(&16u16.to_le_bytes())?; // Bits per sample: 16

        // data chunk
        writer.write_all(b"data")?;
        writer.write_all(&data_size.to_le_bytes())?;

        for (l, r) in slice_samples {
            writer.write_all(&l.to_le_bytes())?;
            writer.write_all(&r.to_le_bytes())?;
        }

        writer.flush()?;
        Ok(())
    }
}

pub struct StandaloneAudioCapture {
    pub ring_buffer: Arc<RwLock<AudioRingBuffer>>,
    _stream: Stream,
    _running: Arc<AtomicBool>,
}

impl StandaloneAudioCapture {
    pub fn start(replay_duration_secs: u64) -> Result<Self> {
        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .context("No default audio output endpoint found for WASAPI Loopback")?;

        let dev_name = device.name().unwrap_or_else(|_| "Default Audio Device".to_string());
        println!("  ✔ Audio Endpoint:  {} (WASAPI Loopback Active)", dev_name);

        let default_config = device
            .default_output_config()
            .context("Failed to query default output audio config")?;

        let sample_rate = default_config.sample_rate().0;
        let channels = default_config.channels();
        let sample_format = default_config.sample_format();

        let ring_buffer = Arc::new(RwLock::new(AudioRingBuffer::new(
            Duration::from_secs(replay_duration_secs + 5),
            sample_rate,
            2, // Always convert/store as stereo
        )));

        let buf_ref = ring_buffer.clone();
        let running = Arc::new(AtomicBool::new(true));

        let stream_config: StreamConfig = default_config.into();

        let err_fn = |err| {
            eprintln!("  ⚠ WASAPI Loopback audio capture warning: {}", err);
        };

        let stream = match sample_format {
            SampleFormat::F32 => {
                let channels_in = channels as usize;
                device.build_input_stream(
                    &stream_config,
                    move |data: &[f32], _| {
                        let now = Instant::now();
                        let mut b = buf_ref.write();
                        for frame in data.chunks_exact(channels_in) {
                            let left = (frame[0].clamp(-1.0, 1.0) * 32767.0) as i16;
                            let right = if channels_in > 1 {
                                (frame[1].clamp(-1.0, 1.0) * 32767.0) as i16
                            } else {
                                left
                            };
                            b.push_stereo_samples(now, left, right);
                        }
                    },
                    err_fn,
                    None,
                )?
            }
            SampleFormat::I16 => {
                let channels_in = channels as usize;
                device.build_input_stream(
                    &stream_config,
                    move |data: &[i16], _| {
                        let now = Instant::now();
                        let mut b = buf_ref.write();
                        for frame in data.chunks_exact(channels_in) {
                            let left = frame[0];
                            let right = if channels_in > 1 { frame[1] } else { left };
                            b.push_stereo_samples(now, left, right);
                        }
                    },
                    err_fn,
                    None,
                )?
            }
            SampleFormat::U16 => {
                let channels_in = channels as usize;
                device.build_input_stream(
                    &stream_config,
                    move |data: &[u16], _| {
                        let now = Instant::now();
                        let mut b = buf_ref.write();
                        for frame in data.chunks_exact(channels_in) {
                            let left = ((frame[0] as f32 / 32768.0 - 1.0) * 32767.0) as i16;
                            let right = if channels_in > 1 {
                                ((frame[1] as f32 / 32768.0 - 1.0) * 32767.0) as i16
                            } else {
                                left
                            };
                            b.push_stereo_samples(now, left, right);
                        }
                    },
                    err_fn,
                    None,
                )?
            }
            _ => anyhow::bail!("Unsupported WASAPI sample format: {:?}", sample_format),
        };

        stream.play().context("Failed to start WASAPI loopback audio stream")?;

        Ok(Self {
            ring_buffer,
            _stream: stream,
            _running: running,
        })
    }
}
