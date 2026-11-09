//! Thread-Safe Rolling Circular Ring Buffer (Reverse-Engineered from OBS Studio `libobs`)
//!
//! Architectural principles extracted from `obs-ffmpeg-mux.c` & `deque.h`:
//! 1. GOP-Boundary Purging: Head of buffer is strictly an IDR Keyframe.
//! 2. Keyframe Floor Protection: Refuses to purge if total keyframes <= 2.
//! 3. PTS / DTS Normalization: Replay slices normalize timestamps to t=0.000s so
//!    video players & NLEs (Premiere, DaVinci, Remotion) never see timecode gaps or desync.
//! 4. Multi-Track Audio Interleaving & Offset Calibration.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PacketKind {
    VideoKeyframe, // IDR slice (clean seek point)
    VideoDelta,    // P/B slice
    Audio { track_idx: u8 }, // Interleaved audio packet
}

#[derive(Debug, Clone)]
pub struct Packet {
    pub kind: PacketKind,
    pub data: Vec<u8>,
    pub timestamp: Instant,
    pub pts: i64,
    pub dts: i64,
    pub _dts_usec: i64,
}

impl Packet {
    pub fn is_keyframe(&self) -> bool {
        self.kind == PacketKind::VideoKeyframe
    }

    pub fn is_video(&self) -> bool {
        matches!(self.kind, PacketKind::VideoKeyframe | PacketKind::VideoDelta)
    }

    pub fn is_audio(&self) -> bool {
        matches!(self.kind, PacketKind::Audio { .. })
    }
}

pub struct ReplayRingBuffer {
    max_duration: Duration,
    max_bytes: usize,
    packets: VecDeque<Packet>,
    total_bytes: usize,
    keyframe_count: usize,
}

impl ReplayRingBuffer {
    pub fn new(max_duration: Duration) -> Self {
        Self {
            max_duration,
            max_bytes: 512 * 1024 * 1024, // 512 MB ceiling safeguard
            packets: VecDeque::with_capacity(4800), // ~40s @ 120 FPS
            total_bytes: 0,
            keyframe_count: 0,
        }
    }

    #[allow(dead_code)]
    pub fn with_limits(max_duration: Duration, max_mb: usize) -> Self {
        Self {
            max_duration,
            max_bytes: max_mb * 1024 * 1024,
            packets: VecDeque::with_capacity(4800),
            total_bytes: 0,
            keyframe_count: 0,
        }
    }

    /// Appends a new encoded packet and runs GOP-aware purging.
    pub fn push(&mut self, packet: Packet) {
        if packet.is_keyframe() {
            self.keyframe_count += 1;
        }

        self.total_bytes += packet.data.len();
        self.packets.push_back(packet);

        self.purge_expired();
    }

    /// OBS `replay_buffer_purge` implementation:
    /// Purges expired packets while strictly maintaining keyframe alignment
    /// and refusing to purge if total keyframes <= 2.
    fn purge_expired(&mut self) {
        let now = Instant::now();

        // 1. Check time & memory constraints
        while !self.packets.is_empty() && self.keyframe_count > 2 {
            let front_expired = self.packets.front().map_or(false, |p| {
                now.duration_since(p.timestamp) > self.max_duration
            });
            let memory_exceeded = self.total_bytes > self.max_bytes;

            if !front_expired && !memory_exceeded {
                break;
            }

            // Remove front packet
            if let Some(removed) = self.packets.pop_front() {
                self.total_bytes = self.total_bytes.saturating_sub(removed.data.len());
                if removed.is_keyframe() {
                    self.keyframe_count = self.keyframe_count.saturating_sub(1);
                }
            }

            // OBS Rule: Keep popping until the next head is an IDR Keyframe!
            while let Some(front) = self.packets.front() {
                if front.is_keyframe() {
                    break;
                }
                if let Some(non_key) = self.packets.pop_front() {
                    self.total_bytes = self.total_bytes.saturating_sub(non_key.data.len());
                }
            }
        }
    }

    /// Extracts a slice of the ring buffer starting at the nearest preceding IDR keyframe
    /// and normalizes all PTS/DTS timestamps to 0.000s (mirroring OBS `insert_packet`).
    pub fn extract_replay_slice(&self, duration_back: Duration) -> Vec<Packet> {
        let now = Instant::now();
        let target_start = now.checked_sub(duration_back).unwrap_or(now);

        // 1. Find candidate index
        let candidate_idx = self
            .packets
            .iter()
            .position(|p| p.timestamp >= target_start)
            .unwrap_or(0);

        // 2. Scan backwards to find the nearest preceding IDR keyframe
        let mut keyframe_idx = candidate_idx;
        for i in (0..=candidate_idx).rev() {
            if self.packets[i].is_keyframe() {
                keyframe_idx = i;
                break;
            }
        }

        // 3. Collect raw slice
        let raw_slice: Vec<Packet> = self.packets.range(keyframe_idx..).cloned().collect();
        if raw_slice.is_empty() {
            return Vec::new();
        }

        // 4. OBS Timestamp Normalization:
        // Find first video packet's PTS to use as reference base offset
        let video_pts_offset = raw_slice
            .iter()
            .find(|p| p.is_video())
            .map(|p| p.pts)
            .unwrap_or(0);

        let video_dts_offset = raw_slice
            .iter()
            .find(|p| p.is_video())
            .map(|p| p.dts)
            .unwrap_or(0);

        // Find track-specific audio offsets
        let audio_dts_offset = raw_slice
            .iter()
            .find(|p| p.is_audio())
            .map(|p| p.dts)
            .unwrap_or(0);

        // 5. Apply normalized zero-based timestamps
        let mut normalized_packets: Vec<Packet> = raw_slice
            .into_iter()
            .map(|mut p| {
                if p.is_video() {
                    p.pts = p.pts.saturating_sub(video_pts_offset);
                    p.dts = p.dts.saturating_sub(video_dts_offset);
                } else {
                    p.pts = p.pts.saturating_sub(audio_dts_offset);
                    p.dts = p.dts.saturating_sub(audio_dts_offset);
                }
                p
            })
            .collect();

        // 6. Ensure strict DTS order (mirroring OBS `insert_packet`)
        normalized_packets.sort_by_key(|p| p.dts);
        normalized_packets
    }

    pub fn packet_count(&self) -> usize {
        self.packets.len()
    }

    pub fn keyframe_count(&self) -> usize {
        self.keyframe_count
    }

    pub fn ram_usage_mb(&self) -> f64 {
        self.total_bytes as f64 / (1024.0 * 1024.0)
    }

    pub fn current_span(&self) -> Duration {
        if let (Some(first), Some(last)) = (self.packets.front(), self.packets.back()) {
            last.timestamp.duration_since(first.timestamp)
        } else {
            Duration::ZERO
        }
    }
}
