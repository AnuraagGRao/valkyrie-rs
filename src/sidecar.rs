//! Ground-Truth Sidecar Metadata Writer

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use serde::Serialize;
use crate::detector::CombatEvent;

#[derive(Debug, Serialize)]
pub struct SidecarMetadata {
    pub source_video: String,
    pub video_path: String,
    pub buffer_duration_sec: u64,
    pub estimated_impact_sec: f64,
    pub event: Option<CombatEvent>,
    pub created_by: String,
}

pub struct SidecarWriter;

impl SidecarWriter {
    pub fn write_sidecar(
        video_path: &Path,
        event: Option<CombatEvent>,
        buffer_duration: u64,
    ) -> anyhow::Result<PathBuf> {
        let sidecar_path = video_path.with_extension("json");
        let file_name = video_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("replay.mp4")
            .to_string();

        let metadata = SidecarMetadata {
            source_video: file_name,
            video_path: video_path.to_string_lossy().to_string(),
            buffer_duration_sec: buffer_duration,
            estimated_impact_sec: event.as_ref().map(|e| e.estimated_impact_sec).unwrap_or(18.0),
            event,
            created_by: "Valkyrie Native Rust Engine v0.1.0 (Kei OS)".to_string(),
        };

        let json_str = serde_json::to_string_pretty(&metadata)?;
        let mut file = File::create(&sidecar_path)?;
        file.write_all(json_str.as_bytes())?;

        Ok(sidecar_path)
    }
}

