//! TypeSafe Jev System 1 Evaluation Bridge (Kei OS)
//!
//! Evaluates play potential and highlight viability in ~300ms via Jev decision engine.

use std::path::PathBuf;
use std::process::Command;
use serde_json::Value;
use crate::detector::{CombatEvent, CombatEventType};

pub struct JevEvaluator;

impl JevEvaluator {
    pub fn evaluate_clip(event: &CombatEvent) -> String {
        let artisan_bin = PathBuf::from(r"z:\Coding\Weekend Stuff\artisan-rs\target\x86_64-pc-windows-gnu\debug\artisan-rs.exe");
        if !artisan_bin.exists() {
            return match event.event_type {
                CombatEventType::Kill | CombatEventType::Ace => "standard_kill".to_string(),
                CombatEventType::Death => "standard_death".to_string(),
                CombatEventType::Manual => "manual_replay".to_string(),
            };
        }

        let (context, choices) = match event.event_type {
            CombatEventType::Kill | CombatEventType::Ace => (
                format!(
                    "Player {} scored a {:?} on {} with {} (Headshot: {}).",
                    event.killer, event.event_type, event.victim, event.weapon, event.headshot
                ),
                "viral_clip:Spectacular high-speed play,clutch_material:Solid round winner,standard_kill:Normal trade",
            ),
            CombatEventType::Death => (
                format!(
                    "Player {} was eliminated by {} with {}.",
                    event.victim, event.killer, event.weapon
                ),
                "tough_trade:High stakes trade,bad_timing:Caught off guard,standard_death:Standard elimination",
            ),
            CombatEventType::Manual => (
                format!("Player {} triggered a manual instant replay.", event.killer),
                "manual_highlight:User triggered highlight,bookmark:Saved moment,review_clip:Review gameplay",
            ),
        };

        let output = Command::new(&artisan_bin)
            .args([
                "decide",
                "-S", &context,
                "-c", choices,
                "--json",
            ])
            .output();

        if let Ok(res) = output {
            if let Ok(json_val) = serde_json::from_slice::<Value>(&res.stdout) {
                if let Some(choice) = json_val["answers"]["choice"]["choice"].as_str() {
                    return choice.to_string();
                }
            }
        }

        match event.event_type {
            CombatEventType::Kill | CombatEventType::Ace => "standard_kill".to_string(),
            CombatEventType::Death => "standard_death".to_string(),
            CombatEventType::Manual => "manual_replay".to_string(),
        }
    }
}
