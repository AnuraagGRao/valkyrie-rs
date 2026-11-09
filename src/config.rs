//! Valkyrie Configuration (Kei OS)

use std::path::PathBuf;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ValkyrieConfig {
    /// Active player name used for current highlight tags
    pub player_name: String,
    /// Known player account roster
    #[serde(default = "default_player_names")]
    pub player_names: Vec<String>,
    /// Whether to record death moments
    #[serde(default = "default_record_deaths")]
    pub record_deaths: bool,
    /// Whether to record kill moments
    #[serde(default = "default_record_kills")]
    pub record_kills: bool,
    pub replay_duration_secs: u64,
    pub post_roll_secs: u64,
    pub output_dir: PathBuf,
    pub trigger_cooldown_secs: f64,
    pub obs_host: String,
    pub obs_port: u16,
    pub obs_password: String,
    /// Capture frame rate (60 or 120)
    #[serde(default = "default_capture_fps")]
    pub capture_fps: u32,
    /// Enable HDR capture via DXGI Desktop Duplication + HEVC Main 10
    #[serde(default = "default_hdr_enabled")]
    pub hdr_enabled: bool,
    /// Brightness calibration offset (counteracts Windows HDR overexposure)
    #[serde(default = "default_brightness_adjust")]
    pub brightness_adjust: f32,
    /// Contrast calibration multiplier
    #[serde(default = "default_contrast_adjust")]
    pub contrast_adjust: f32,
    /// Saturation calibration multiplier
    #[serde(default = "default_saturation_adjust")]
    pub saturation_adjust: f32,
    /// Automatically render vertical 1080x1920 shorts via valorant-shorts pipeline
    #[serde(default = "default_auto_render_shorts")]
    pub auto_render_shorts: bool,
}

fn default_player_names() -> Vec<String> {
    vec![
        "RadiCalzMad".to_string(),
        "PIRO UCHIHA".to_string(),
        "FakeyFakerson".to_string(),
    ]
}

fn default_record_deaths() -> bool {
    true
}

fn default_record_kills() -> bool {
    true
}

fn default_capture_fps() -> u32 {
    60
}

fn default_hdr_enabled() -> bool {
    true
}

fn default_brightness_adjust() -> f32 {
    -0.05
}

fn default_contrast_adjust() -> f32 {
    1.08
}

fn default_saturation_adjust() -> f32 {
    1.12
}

fn default_auto_render_shorts() -> bool {
    false
}

impl Default for ValkyrieConfig {
    fn default() -> Self {
        let videos_dir = dirs_next::video_dir().unwrap_or_else(|| {
            dirs_next::home_dir()
                .map(|h| h.join("Videos"))
                .unwrap_or_else(|| PathBuf::from("."))
        });

        Self {
            player_name: "RadiCalzMad".to_string(),
            player_names: default_player_names(),
            record_deaths: true,
            record_kills: true,
            replay_duration_secs: 20,
            post_roll_secs: 3,
            output_dir: videos_dir,
            trigger_cooldown_secs: 4.0,
            obs_host: "127.0.0.1".to_string(),
            obs_port: 4455,
            obs_password: "WGUuDUPWn1f025Yf".to_string(),
            capture_fps: default_capture_fps(),
            hdr_enabled: default_hdr_enabled(),
            brightness_adjust: default_brightness_adjust(),
            contrast_adjust: default_contrast_adjust(),
            saturation_adjust: default_saturation_adjust(),
            auto_render_shorts: false,
        }
    }
}

impl ValkyrieConfig {
    pub fn config_path() -> PathBuf {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|p| p.to_path_buf()))
            .unwrap_or_else(|| PathBuf::from("."));
        let candidate = exe_dir.join("valkyrie_config.json");
        if candidate.exists() {
            return candidate;
        }
        let local_candidate = PathBuf::from("valkyrie_config.json");
        if local_candidate.exists() {
            return local_candidate;
        }
        candidate
    }

    pub fn load() -> Self {
        let path = Self::config_path();
        if let Ok(content) = std::fs::read_to_string(&path) {
            if let Ok(mut cfg) = serde_json::from_str::<ValkyrieConfig>(&content) {
                if cfg.player_names.is_empty() {
                    cfg.player_names = default_player_names();
                }
                return cfg;
            }
        }
        let default_cfg = Self::default();
        let _ = default_cfg.save();
        default_cfg
    }

    pub fn save(&self) -> anyhow::Result<()> {
        let path = Self::config_path();
        let content = serde_json::to_string_pretty(self)?;
        std::fs::write(path, content)?;
        Ok(())
    }
}

mod dirs_next {
    use std::path::PathBuf;
    pub fn home_dir() -> Option<PathBuf> {
        std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from)
    }
    pub fn video_dir() -> Option<PathBuf> {
        home_dir().map(|h| h.join("Videos"))
    }
}
