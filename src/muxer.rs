//! High-Performance MP4 Container Muxer (Reverse-Engineered from OBS Studio `libobs`)
//!
//! Architectural principles from `obs-ffmpeg-mux.c`:
//! 1. Dedicated Asynchronous Muxer Thread: Never blocks the real-time capture loop.
//! 2. Process Pipe Stream Copy: Feeds Annex-B byte stream into FFmpeg stdin with `-c copy`.
//! 3. Faststart Atom Reorganization: Pushes `moov` atom to head of file for instant web & Remotion preview.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use anyhow::{Context, Result};
use crossbeam_channel::{bounded, Receiver};
use crate::ring_buffer::Packet;

pub struct MuxResult {
    pub output_path: PathBuf,
    pub bytes_written: usize,
    pub _packet_count: usize,
    pub duration_secs: f64,
}

pub struct ReplayMuxer;

impl ReplayMuxer {
    /// Muxes raw NAL packets and optional WAV audio into a playable MP4 container via zero-copy stream copy (Synchronous).
    pub fn mux_packets_to_mp4(
        packets: &[Packet],
        audio_wav: Option<&Path>,
        output_path: &Path,
        is_hevc: bool,
        fps: u32,
    ) -> Result<MuxResult> {
        if packets.is_empty() {
            anyhow::bail!("Cannot mux empty packet slice");
        }

        let codec_fmt = if is_hevc { "hevc" } else { "h264" };
        let fps_str = fps.to_string();

        let mut args: Vec<String> = vec![
            "-y".to_string(),
            "-fflags".to_string(), "+genpts".to_string(),
            "-r".to_string(), fps_str,
            "-f".to_string(), codec_fmt.to_string(),
            "-i".to_string(), "pipe:0".to_string(),
        ];

        let has_audio = audio_wav.map_or(false, |p| p.exists());
        if let Some(wav) = audio_wav {
            if wav.exists() {
                args.push("-i".to_string());
                args.push(wav.to_string_lossy().to_string());
            }
        }

        args.extend_from_slice(&[
            "-c:v".to_string(), "copy".to_string(),
        ]);

        if has_audio {
            args.extend_from_slice(&[
                "-c:a".to_string(), "aac".to_string(),
                "-b:a".to_string(), "192k".to_string(),
                "-shortest".to_string(),
            ]);
        }

        if is_hevc {
            // Tag with pristine BT.709 colors so media players and Discord display rich, punchy contrast
            args.extend_from_slice(&[
                "-color_primaries".to_string(), "bt709".to_string(),
                "-color_trc".to_string(), "bt709".to_string(),
                "-colorspace".to_string(), "bt709".to_string(),
                "-color_range".to_string(), "tv".to_string(),
            ]);
        }

        args.extend_from_slice(&[
            "-movflags".to_string(), "+faststart".to_string(),
            output_path.to_str().unwrap_or("replay.mp4").to_string(),
        ]);

        let arg_slices: Vec<&str> = args.iter().map(|s| s.as_str()).collect();

        let mut child = Command::new("ffmpeg")
            .args(&arg_slices)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .context("Failed to spawn ffmpeg for packet muxing")?;

        let mut total_bytes = 0usize;
        if let Some(mut stdin) = child.stdin.take() {
            for packet in packets {
                total_bytes += packet.data.len();
                let _ = stdin.write_all(&packet.data);
            }
        }

        let output = child.wait_with_output()?;

        // Clean up temporary audio wav if present
        if let Some(wav) = audio_wav {
            let _ = std::fs::remove_file(wav);
        }

        if !output.status.success() {
            let stderr_str = String::from_utf8_lossy(&output.stderr);
            anyhow::bail!("FFmpeg remuxing error ({}): {}", output.status, stderr_str.trim());
        }

        Ok(MuxResult {
            output_path: output_path.to_path_buf(),
            bytes_written: total_bytes,
            _packet_count: packets.len(),
            duration_secs: packets.len() as f64 / fps as f64,
        })
    }

    /// Asynchronous Muxer Thread (OBS `replay_buffer_mux_thread` pattern).
    /// Clones packet slice and offloads muxing to a worker thread so real-time capture NEVER drops frames.
    pub fn mux_packets_async(
        packets: Vec<Packet>,
        audio_wav: Option<PathBuf>,
        output_path: PathBuf,
        is_hevc: bool,
        fps: u32,
    ) -> Receiver<Result<MuxResult>> {
        let (sender, receiver) = bounded(1);

        thread::spawn(move || {
            let res = Self::mux_packets_to_mp4(
                &packets,
                audio_wav.as_deref(),
                &output_path,
                is_hevc,
                fps,
            );
            let _ = sender.send(res);
        });

        receiver
    }
}
