//! Real-Time Optical Combat Event Detector (Kei OS)
//!
//! Precision-calibrated against Valorant's bottom-center Kill Banner skull (#ff4655)
//! and the center-upper Elimination Death Card.
//! Uses strict density & pixel count thresholds to completely reject weapon skins,
//! glove emblems, loading screens, and background scene false positives.
//! Sub-millisecond evaluation with zero DLL injection and zero memory reads.

use std::time::Instant;
use serde::{Serialize, Deserialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CombatEventType {
    Kill,
    Death,
    Ace,
    Manual,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CombatEvent {
    pub event_type: CombatEventType,
    pub killer: String,
    pub victim: String,
    pub weapon: String,
    pub headshot: bool,
    pub timestamp_epoch_ms: u64,
    pub estimated_impact_sec: f64,
}

pub struct OpticalDetector {
    _threshold_percent: f32,
    last_trigger: Option<Instant>,
    cooldown_secs: f32,
}

impl OpticalDetector {
    pub fn new(threshold_percent: f32, cooldown_secs: f32) -> Self {
        Self {
            _threshold_percent: threshold_percent,
            last_trigger: None,
            cooldown_secs,
        }
    }

    /// Evaluates an image frame (RGB or BGRA) for authentic combat events.
    /// Returns Some(CombatEvent) ONLY when an authentic kill banner or death card is detected.
    pub fn evaluate_frame(
        &mut self,
        data: &[u8],
        width: usize,
        height: usize,
        channels: usize,
        is_bgra: bool,
        active_player: &str,
        record_kills: bool,
        record_deaths: bool,
    ) -> Option<CombatEvent> {
        let now = Instant::now();
        if let Some(last) = self.last_trigger {
            if now.duration_since(last).as_secs_f32() < self.cooldown_secs {
                return None;
            }
        }

        // =========================================================================
        // 0. Settings Menu & In-Game UI Guard
        // Checks bottom center for "CLOSE SETTINGS" button (#38424b border / white button)
        // and top bar for menu tab strip to prevent false positives when paused or in menus.
        // =========================================================================
        let menu_btn_y_start = (height as f32 * 0.92) as usize;
        let menu_btn_y_end = (height as f32 * 0.97) as usize;
        let menu_btn_x_start = (width as f32 * 0.44) as usize;
        let menu_btn_x_end = (width as f32 * 0.56) as usize;

        let mut menu_btn_hits = 0usize;
        let mut menu_btn_total = 0usize;
        for y in menu_btn_y_start..menu_btn_y_end.min(height) {
            for x in menu_btn_x_start..menu_btn_x_end.min(width) {
                let idx = (y * width + x) * channels;
                if idx + 2 < data.len() {
                    let (r, g, b) = if is_bgra {
                        (data[idx + 2], data[idx + 1], data[idx])
                    } else {
                        (data[idx], data[idx + 1], data[idx + 2])
                    };
                    // Valorant Close Settings button slate-white tint (#c3cbcf / #4a545c)
                    if (r > 170 && g > 175 && b > 180 && (r as i16 - g as i16).abs() < 15)
                        || (r > 60 && r < 90 && g > 70 && g < 100 && b > 80 && b < 110)
                    {
                        menu_btn_hits += 1;
                    }
                    menu_btn_total += 1;
                }
            }
        }
        if menu_btn_total > 0 && (menu_btn_hits as f32 / menu_btn_total as f32) > 0.40 {
            // Player is in Settings Menu (Controls, Video, etc.)
            return None;
        }

        // =========================================================================
        // 1. Kill Banner Evaluation (Tight Bottom Center: y 79%..91%, x 45%..55%)
        // The authentic Kill Banner skull is centered at x:960, y:915 in 1080p
        // =========================================================================
        let y_start = (height as f32 * 0.79) as usize;
        let y_end = (height as f32 * 0.91) as usize;
        let x_start = (width as f32 * 0.45) as usize;
        let x_end = (width as f32 * 0.55) as usize;

        let mut kill_red_hits = 0usize;
        let mut kill_total_pixels = 0usize;

        for y in y_start..y_end.min(height) {
            for x in x_start..x_end.min(width) {
                let idx = (y * width + x) * channels;
                if idx + 2 < data.len() {
                    let (r, g, b) = if is_bgra {
                        (data[idx + 2] as f32, data[idx + 1] as f32, data[idx] as f32)
                    } else {
                        (data[idx] as f32, data[idx + 1] as f32, data[idx + 2] as f32)
                    };

                    // Signature Valorant Crimson Kill Banner (#ff4655)
                    // High red intensity (>185) and sharp saturation (R > 2.0*G and R > 1.85*B)
                    if r > 185.0 && r > g * 2.0 && r > b * 1.85 {
                        kill_red_hits += 1;
                    }
                    kill_total_pixels += 1;
                }
            }
        }

        let kill_ratio = if kill_total_pixels > 0 {
            (kill_red_hits as f32 / kill_total_pixels as f32) * 100.0
        } else {
            0.0
        };

        // Strict validation: Must have genuine skull detonation density (>= 14.0%) AND at least 2,200 crimson pixels
        // This completely rejects resting HUD elements, weapon skins, glove badges, and inspects (<800 px)
        if record_kills && kill_ratio >= 14.0 && kill_red_hits >= 2200 {
            self.last_trigger = Some(now);

            let epoch_ms = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64;

            return Some(CombatEvent {
                event_type: CombatEventType::Kill,
                killer: active_player.to_string(),
                victim: "Enemy".to_string(),
                weapon: "Gunplay".to_string(),
                headshot: true,
                timestamp_epoch_ms: epoch_ms,
                estimated_impact_sec: 17.5,
            });
        }

        // =========================================================================
        // 2. Death Screen Evaluation (Center-Upper: y 22%..38%, x 40%..60%)
        // When eliminated: massive dark slate banner with crimson skull emblem
        // =========================================================================
        if record_deaths && kill_red_hits < 200 {
            let death_y_start = (height as f32 * 0.22) as usize;
            let death_y_end = (height as f32 * 0.38) as usize;
            let death_x_start = (width as f32 * 0.40) as usize;
            let death_x_end = (width as f32 * 0.60) as usize;

            let mut dark_slate_hits = 0usize;
            let mut death_crimson_hits = 0usize;
            let mut death_total_pixels = 0usize;

            for y in death_y_start..death_y_end.min(height) {
                for x in death_x_start..death_x_end.min(width) {
                    let idx = (y * width + x) * channels;
                    if idx + 2 < data.len() {
                        let (r, g, b) = if is_bgra {
                            (data[idx + 2] as f32, data[idx + 1] as f32, data[idx] as f32)
                        } else {
                            (data[idx] as f32, data[idx + 1] as f32, data[idx + 2] as f32)
                        };

                        // Dark slate death card background (#0f1923)
                        if r < 35.0 && g < 40.0 && b < 50.0 {
                            dark_slate_hits += 1;
                        }

                        // Crimson death skull / elimination accent (#ff4655)
                        if r > 185.0 && r > g * 2.0 && r > b * 1.85 {
                            death_crimson_hits += 1;
                        }

                        death_total_pixels += 1;
                    }
                }
            }

            if death_total_pixels > 0 {
                let slate_ratio = (dark_slate_hits as f32 / death_total_pixels as f32) * 100.0;
                let crimson_ratio = (death_crimson_hits as f32 / death_total_pixels as f32) * 100.0;

                // Strict Death Card signature: massive dark banner (>50%) with authentic crimson emblem (>=1200 px)
                if slate_ratio > 50.0 && crimson_ratio >= 2.5 && death_crimson_hits >= 1200 {
                    self.last_trigger = Some(now);

                    let epoch_ms = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_millis() as u64;

                    return Some(CombatEvent {
                        event_type: CombatEventType::Death,
                        killer: "Enemy".to_string(),
                        victim: active_player.to_string(),
                        weapon: "Eliminated".to_string(),
                        headshot: false,
                        timestamp_epoch_ms: epoch_ms,
                        estimated_impact_sec: 17.5,
                    });
                }
            }
        }

        None
    }
}
