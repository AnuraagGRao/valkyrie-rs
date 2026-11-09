//! Valkyrie Cyber Dashboard (Kei OS)
//!
//! Visual dashboard matching Dual Audio Mirror's cyberpunk aesthetic.
//! Allows Radi to:
//! - Switch active player accounts (RadiCalzMad, PIRO UCHIHA, FakeyFakerson)
//! - Toggle combat highlights (Kills, Deaths)
//! - Change the clips storage folder via native Windows file dialog
//! - Persist configuration to `valkyrie_config.json`
//! - Monitor live capture telemetry (FPS, buffer span, RAM, NVENC status)
//! - Trigger manual 20-second instant replay dumps
//! - Open the clips folder directly in Windows Explorer
//! - Minimize cleanly to Windows System Tray

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, Rounding, Stroke};
use parking_lot::RwLock;

use crate::config::ValkyrieConfig;
use crate::tray::{open_clips_directory, UiSignal};

pub const BG_COLOR: Color32 = Color32::from_rgb(12, 16, 23);
pub const CARD_BG: Color32 = Color32::from_rgb(19, 27, 38);
pub const BORDER_COLOR: Color32 = Color32::from_rgb(30, 41, 59);
pub const CYAN_ACCENT: Color32 = Color32::from_rgb(0, 242, 254);
pub const GREEN_SYNCED: Color32 = Color32::from_rgb(16, 185, 129);
pub const MUTED_TEXT: Color32 = Color32::from_rgb(148, 163, 184);
pub const CRIMSON_ACCENT: Color32 = Color32::from_rgb(255, 70, 85);
pub const CRIMSON_BG: Color32 = Color32::from_rgb(185, 28, 28);
pub const BUTTON_BG: Color32 = Color32::from_rgb(30, 41, 59);
pub const BLUE_ACTION: Color32 = Color32::from_rgb(2, 132, 199);

#[derive(Debug, Clone, Default)]
pub struct CaptureTelemetry {
    pub fps: f32,
    pub frame_count: u64,
    pub buffer_span_secs: f64,
    pub buffer_packets: usize,
    pub ram_usage_mb: f64,
    pub total_clips_saved: u32,
    pub last_saved_clip: Option<SavedClipInfo>,
}

#[derive(Debug, Clone)]
pub struct SavedClipInfo {
    pub filename: String,
    pub full_path: PathBuf,
    pub duration_secs: f64,
    pub size_mb: f64,
    pub timestamp_str: String,
}

pub struct ValkyrieDashboardApp {
    pub config: Arc<RwLock<ValkyrieConfig>>,
    pub output_dir: Arc<RwLock<PathBuf>>,
    pub running: Arc<AtomicBool>,
    pub trigger_manual_save: Arc<AtomicBool>,
    pub telemetry: Arc<RwLock<CaptureTelemetry>>,
    pub ui_rx: crossbeam_channel::Receiver<UiSignal>,
    pub status_message: Option<(String, Instant, Color32)>,
    pub recent_clips: Vec<SavedClipInfo>,
}

impl ValkyrieDashboardApp {
    pub fn new(
        config: Arc<RwLock<ValkyrieConfig>>,
        output_dir: Arc<RwLock<PathBuf>>,
        running: Arc<AtomicBool>,
        trigger_manual_save: Arc<AtomicBool>,
        telemetry: Arc<RwLock<CaptureTelemetry>>,
        ui_rx: crossbeam_channel::Receiver<UiSignal>,
    ) -> Self {
        println!("✔ [DASHBOARD] Valkyrie Cyber Dashboard initialized!");
        Self {
            config,
            output_dir,
            running,
            trigger_manual_save,
            telemetry,
            ui_rx,
            status_message: None,
            recent_clips: Vec::new(),
        }
    }

    pub fn setup_theme(ctx: &egui::Context) {
        let mut visuals = egui::Visuals::dark();
        visuals.panel_fill = BG_COLOR;
        visuals.window_fill = BG_COLOR;
        visuals.override_text_color = Some(Color32::from_rgb(241, 245, 249));
        visuals.widgets.inactive.bg_fill = BUTTON_BG;
        visuals.widgets.inactive.rounding = Rounding::same(6.0);
        visuals.widgets.hovered.bg_fill = Color32::from_rgb(51, 65, 85);
        visuals.widgets.hovered.rounding = Rounding::same(6.0);
        visuals.widgets.active.bg_fill = CYAN_ACCENT;
        visuals.widgets.active.rounding = Rounding::same(6.0);
        ctx.set_visuals(visuals);
    }

    pub fn set_status(&mut self, msg: &str, color: Color32) {
        self.status_message = Some((msg.to_string(), Instant::now(), color));
    }
}

impl eframe::App for ValkyrieDashboardApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // 1. Process signals from System Tray and SingleInstance guard
        while let Ok(sig) = self.ui_rx.try_recv() {
            match sig {
                UiSignal::ShowDashboard => {
                    println!("⚡ [DASHBOARD] ShowDashboard signal received! Setting Visible(true), Minimized(false), Focus");
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                    ctx.request_repaint();
                }
                UiSignal::Exit => {
                    self.running.store(false, Ordering::SeqCst);
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    return;
                }
            }
        }

        // 2. Intercept window 'X' close button -> minimize/hide to tray instead of killing daemon
        if ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }

        // 3. Periodic telemetry sync
        let telem = self.telemetry.read().clone();
        if let Some(ref last_clip) = telem.last_saved_clip {
            if self.recent_clips.first().map(|c| &c.filename) != Some(&last_clip.filename) {
                self.recent_clips.insert(0, last_clip.clone());
                if self.recent_clips.len() > 8 {
                    self.recent_clips.truncate(8);
                }
                let icon = if last_clip.filename.contains("Death") { "💀" } else { "🎯" };
                self.set_status(
                    &format!("{} Saved: {} ({:.1}s, {:.1} MB)", icon, last_clip.filename, last_clip.duration_secs, last_clip.size_mb),
                    GREEN_SYNCED,
                );
            }
        }

        // Request constant frame repaint for smooth telemetry and animations
        ctx.request_repaint_after(Duration::from_millis(100));

        let cfg_snapshot = self.config.read().clone();

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.spacing_mut().item_spacing = egui::vec2(0.0, 10.0);

            // =========================================================
            // 1. Cyberpunk Header Bar
            // =========================================================
            egui::Frame::none()
                .fill(CARD_BG)
                .rounding(Rounding::same(12.0))
                .stroke(Stroke::new(1.0_f32, BORDER_COLOR))
                .inner_margin(egui::Margin::symmetric(16.0, 12.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let (rect, _) = ui.allocate_exact_size(egui::vec2(8.0, 26.0), egui::Sense::hover());
                        ui.painter().rect_filled(rect, 4.0, CYAN_ACCENT);

                        ui.add_space(10.0);

                        ui.vertical(|ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new("VALKYRIE")
                                        .font(egui::FontId::proportional(15.0))
                                        .strong()
                                        .color(Color32::WHITE),
                                );
                                ui.label(
                                    egui::RichText::new("// ZERO-OBS SHADOWPLAY ENGINE")
                                        .font(egui::FontId::proportional(13.0))
                                        .color(CYAN_ACCENT),
                                );
                            });

                            ui.horizontal(|ui| {
                                let is_game = crate::capture::is_game_focused();
                                if is_game {
                                    ui.label(
                                        egui::RichText::new("● VALORANT FOCUSED")
                                            .font(egui::FontId::proportional(10.5))
                                            .strong()
                                            .color(GREEN_SYNCED),
                                    );
                                } else {
                                    ui.label(
                                        egui::RichText::new("○ STANDBY (TABBED OUT)")
                                            .font(egui::FontId::proportional(10.5))
                                            .color(Color32::from_rgb(148, 163, 184)),
                                    );
                                }

                                let codec_info = if cfg_snapshot.hdr_enabled {
                                    format!("• NVENC HEVC Main 10 HDR @ {} FPS", cfg_snapshot.capture_fps)
                                } else {
                                    format!("• NVENC H.264 @ {} FPS", cfg_snapshot.capture_fps)
                                };

                                ui.label(
                                    egui::RichText::new(codec_info)
                                        .font(egui::FontId::proportional(10.5))
                                        .color(MUTED_TEXT),
                                );
                            });
                        });

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let btn_hide = egui::Button::new(
                                egui::RichText::new("Hide to Tray 🗕")
                                    .font(egui::FontId::proportional(11.0))
                                    .color(MUTED_TEXT),
                            )
                            .fill(BUTTON_BG)
                            .rounding(Rounding::same(6.0));

                            if ui.add(btn_hide).clicked() {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                            }
                        });
                    });
                });

            // =========================================================
            // 2. Status Banner (if active)
            // =========================================================
            if let Some((ref msg, time, color)) = self.status_message {
                if time.elapsed() < Duration::from_secs(6) {
                    egui::Frame::none()
                        .fill(CARD_BG)
                        .rounding(Rounding::same(8.0))
                        .stroke(Stroke::new(1.0_f32, color))
                        .inner_margin(egui::Margin::symmetric(14.0, 8.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(msg)
                                        .font(egui::FontId::proportional(11.5))
                                        .color(color)
                                        .strong(),
                                );
                            });
                        });
                }
            }

            // =========================================================
            // 3. Player Account & Combat Capture Targets Card
            // =========================================================
            egui::Frame::none()
                .fill(CARD_BG)
                .rounding(Rounding::same(12.0))
                .stroke(Stroke::new(1.0_f32, BORDER_COLOR))
                .inner_margin(egui::Margin::same(16.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("ACTIVE PLAYER ACCOUNT")
                                .font(egui::FontId::proportional(11.0))
                                .strong()
                                .color(MUTED_TEXT),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                egui::RichText::new("1-Click Instant Switch")
                                    .font(egui::FontId::proportional(10.0))
                                    .color(CYAN_ACCENT),
                            );
                        });
                    });

                    ui.add_space(8.0);

                    // Account Selector Pills
                    ui.horizontal(|ui| {
                        for name in &cfg_snapshot.player_names {
                            let is_active = cfg_snapshot.player_name == *name;
                            let btn = egui::Button::new(
                                egui::RichText::new(format!("👤 {}", name))
                                    .font(egui::FontId::proportional(12.0))
                                    .strong()
                                    .color(if is_active { Color32::from_rgb(10, 15, 25) } else { Color32::from_rgb(226, 232, 240) }),
                            )
                            .fill(if is_active { CYAN_ACCENT } else { BUTTON_BG })
                            .stroke(Stroke::new(1.0_f32, if is_active { CYAN_ACCENT } else { BORDER_COLOR }))
                            .rounding(Rounding::same(6.0));

                            if ui.add(btn).clicked() {
                                {
                                    let mut c = self.config.write();
                                    c.player_name = name.clone();
                                    let _ = c.save();
                                }
                                self.set_status(&format!("✔ Active account set to: {}", name), CYAN_ACCENT);
                            }
                        }
                    });

                    ui.add_space(10.0);

                    // Combat Highlight Targets Checkboxes (Kills & Deaths)
                    ui.horizontal(|ui| {
                        let mut rec_kills = cfg_snapshot.record_kills;
                        let mut rec_deaths = cfg_snapshot.record_deaths;

                        let kill_cb = ui.checkbox(&mut rec_kills, egui::RichText::new("🎯 Record Kills").color(Color32::WHITE));
                        if kill_cb.changed() {
                            {
                                let mut c = self.config.write();
                                c.record_kills = rec_kills;
                                let _ = c.save();
                            }
                            self.set_status(if rec_kills { "🎯 Kill highlights enabled" } else { "Kill highlights paused" }, CYAN_ACCENT);
                        }

                        ui.add_space(16.0);

                        let death_cb = ui.checkbox(&mut rec_deaths, egui::RichText::new("💀 Record Deaths").color(CRIMSON_ACCENT));
                        if death_cb.changed() {
                            {
                                let mut c = self.config.write();
                                c.record_deaths = rec_deaths;
                                let _ = c.save();
                            }
                            self.set_status(if rec_deaths { "💀 Death highlights enabled" } else { "Death highlights paused" }, CRIMSON_ACCENT);
                        }

                        ui.add_space(16.0);

                        let mut auto_shorts = cfg_snapshot.auto_render_shorts;
                        let shorts_cb = ui.checkbox(&mut auto_shorts, egui::RichText::new("⚡ Auto-Shorts").color(CYAN_ACCENT));
                        if shorts_cb.changed() {
                            {
                                let mut c = self.config.write();
                                c.auto_render_shorts = auto_shorts;
                                let _ = c.save();
                            }
                            self.set_status(if auto_shorts { "⚡ Auto-render vertical shorts enabled" } else { "Auto-render shorts paused" }, CYAN_ACCENT);
                        }
                    });
                });

            // =========================================================
            // 4. Clips Storage Directory Card
            // =========================================================
            egui::Frame::none()
                .fill(CARD_BG)
                .rounding(Rounding::same(12.0))
                .stroke(Stroke::new(1.0_f32, BORDER_COLOR))
                .inner_margin(egui::Margin::same(16.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("CLIPS STORAGE DIRECTORY")
                                .font(egui::FontId::proportional(11.0))
                                .strong()
                                .color(MUTED_TEXT),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                egui::RichText::new("Auto-Persisted in valkyrie_config.json")
                                    .font(egui::FontId::proportional(10.0))
                                    .color(CYAN_ACCENT),
                            );
                        });
                    });

                    ui.add_space(8.0);

                    let current_dir = self.output_dir.read().clone();
                    let path_display = current_dir.to_string_lossy().to_string();

                    // Path Pill Display
                    egui::Frame::none()
                        .fill(Color32::from_rgb(12, 16, 23))
                        .rounding(Rounding::same(6.0))
                        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(40, 50, 70)))
                        .inner_margin(egui::Margin::symmetric(12.0, 10.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new("📁")
                                        .font(egui::FontId::proportional(14.0)),
                                );
                                ui.label(
                                    egui::RichText::new(&path_display)
                                        .font(egui::FontId::monospace(12.0))
                                        .color(Color32::from_rgb(226, 232, 240)),
                                );
                            });
                        });

                    ui.add_space(10.0);

                    ui.horizontal(|ui| {
                        // Change Folder Button
                        let btn_change = egui::Button::new(
                            egui::RichText::new("📁 Change Folder...")
                                .font(egui::FontId::proportional(12.0))
                                .strong()
                                .color(Color32::WHITE),
                        )
                        .fill(BLUE_ACTION)
                        .rounding(Rounding::same(6.0));

                        if ui.add(btn_change).clicked() {
                            if let Some(picked_path) = rfd::FileDialog::new()
                                .set_directory(&current_dir)
                                .set_title("Select Valkyrie Clips Directory")
                                .pick_folder()
                            {
                                *self.output_dir.write() = picked_path.clone();
                                {
                                    let mut c = self.config.write();
                                    c.output_dir = picked_path.clone();
                                    let _ = c.save();
                                }
                                self.set_status(
                                    &format!("✔ Storage directory updated to: {}", picked_path.display()),
                                    CYAN_ACCENT,
                                );
                            }
                        }

                        // Open Folder Button
                        let btn_open = egui::Button::new(
                            egui::RichText::new("📂 Open in Explorer")
                                .font(egui::FontId::proportional(12.0))
                                .strong()
                                .color(Color32::from_rgb(241, 245, 249)),
                        )
                        .fill(BUTTON_BG)
                        .rounding(Rounding::same(6.0));

                        if ui.add(btn_open).clicked() {
                            open_clips_directory(&current_dir);
                            self.set_status("📂 Opened clips directory in Explorer", GREEN_SYNCED);
                        }
                    });
                });

            // =========================================================
            // 5. Rolling RAM Replay Buffer & Instant Replay Card
            // =========================================================
            egui::Frame::none()
                .fill(CARD_BG)
                .rounding(Rounding::same(12.0))
                .stroke(Stroke::new(1.0_f32, BORDER_COLOR))
                .inner_margin(egui::Margin::same(16.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("ROLLING RAM BUFFER & INSTANT REPLAY")
                                .font(egui::FontId::proportional(11.0))
                                .strong()
                                .color(MUTED_TEXT),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                egui::RichText::new("Zero Disk Wear • In-Memory Ring Buffer")
                                    .font(egui::FontId::proportional(10.0))
                                    .color(GREEN_SYNCED),
                            );
                        });
                    });

                    ui.add_space(8.0);

                    // Telemetry Grid
                    ui.horizontal(|ui| {
                        metric_tile(ui, "BUFFER TIME", &format!("{:.1}s", telem.buffer_span_secs), CYAN_ACCENT);
                        metric_tile(ui, "PACKETS IN RAM", &format!("{}", telem.buffer_packets), Color32::WHITE);
                        metric_tile(ui, "FPS", &format!("{:.1}", telem.fps), GREEN_SYNCED);
                        metric_tile(ui, "TOTAL CLIPS", &format!("{}", telem.total_clips_saved), CRIMSON_ACCENT);
                    });

                    ui.add_space(12.0);

                    // Big Manual Instant Replay Button
                    let btn_save = egui::Button::new(
                        egui::RichText::new("🎬 SAVE CLIP NOW (20s Instant Replay)")
                            .font(egui::FontId::proportional(13.5))
                            .strong()
                            .color(Color32::WHITE),
                    )
                    .fill(CRIMSON_BG)
                    .min_size(egui::vec2(ui.available_width(), 38.0))
                    .rounding(Rounding::same(8.0));

                    if ui.add(btn_save).clicked() {
                        self.trigger_manual_save.store(true, Ordering::SeqCst);
                        self.set_status("⚡ Dumping rolling 20s buffer to MP4 clip...", CRIMSON_ACCENT);
                    }
                });

            // =========================================================
            // 6. Recent Highlights List
            // =========================================================
            if !self.recent_clips.is_empty() {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("RECENT HIGHLIGHTS")
                            .font(egui::FontId::proportional(11.0))
                            .strong()
                            .color(MUTED_TEXT),
                    );
                });

                let mut trigger_short_action: Option<(PathBuf, String)> = None;

                egui::ScrollArea::vertical()
                    .max_height(140.0)
                    .show(ui, |ui| {
                        for clip in &self.recent_clips {
                            let icon = if clip.filename.contains("Death") { "💀" } else if clip.filename.contains("Kill") { "🎯" } else { "🎬" };
                            egui::Frame::none()
                                .fill(CARD_BG)
                                .rounding(Rounding::same(8.0))
                                .stroke(Stroke::new(1.0_f32, BORDER_COLOR))
                                .inner_margin(egui::Margin::symmetric(12.0, 8.0))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            egui::RichText::new(icon)
                                                .font(egui::FontId::proportional(14.0)),
                                        );
                                        ui.vertical(|ui| {
                                            ui.label(
                                                egui::RichText::new(&clip.filename)
                                                    .font(egui::FontId::proportional(11.5))
                                                    .strong()
                                                    .color(Color32::WHITE),
                                            );
                                            ui.label(
                                                egui::RichText::new(format!("{:.1}s • {:.1} MB • {}", clip.duration_secs, clip.size_mb, clip.timestamp_str))
                                                    .font(egui::FontId::proportional(10.0))
                                                    .color(MUTED_TEXT),
                                            );
                                        });

                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            let btn_open_clip = egui::Button::new(
                                                egui::RichText::new("Open")
                                                    .font(egui::FontId::proportional(10.5))
                                                    .color(CYAN_ACCENT),
                                            )
                                            .fill(BUTTON_BG)
                                            .rounding(Rounding::same(4.0));

                                            if ui.add(btn_open_clip).clicked() {
                                                open_clips_directory(&clip.full_path);
                                            }

                                            let btn_short = egui::Button::new(
                                                egui::RichText::new("⚡ Short")
                                                    .font(egui::FontId::proportional(10.5))
                                                    .strong()
                                                    .color(CRIMSON_ACCENT),
                                            )
                                            .fill(BUTTON_BG)
                                            .rounding(Rounding::same(4.0));

                                            if ui.add(btn_short).clicked() {
                                                trigger_short_action = Some((clip.full_path.clone(), clip.filename.clone()));
                                            }
                                        });
                                    });
                                });
                        }
                    });

                if let Some((clip_target, clip_name)) = trigger_short_action {
                    std::thread::spawn(move || {
                        #[cfg(windows)]
                        use std::os::windows::process::CommandExt;
                        let mut cmd = std::process::Command::new("python");
                        cmd.args(&[
                            "z:\\Coding\\Weekend Stuff\\valorant-shorts\\generate_shorts.py",
                            "--mode", "ffmpeg",
                            "--clip", &clip_target.to_string_lossy(),
                        ]);
                        #[cfg(windows)]
                        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
                        let _ = cmd.spawn();
                    });
                    self.set_status(&format!("⚡ Rendering vertical short for {}...", clip_name), CYAN_ACCENT);
                }
            }

            // =========================================================
            // 7. Footer
            // =========================================================
            egui::Frame::none()
                .fill(CARD_BG)
                .rounding(Rounding::same(10.0))
                .stroke(Stroke::new(1.0_f32, BORDER_COLOR))
                .inner_margin(egui::Margin::symmetric(14.0, 10.0))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("Pure Rust (Win32 + NVENC + egui) • Zero OBS Bloat • Vanguard Safe")
                                .font(egui::FontId::proportional(10.0))
                                .color(Color32::from_rgb(100, 116, 139)),
                        );

                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(
                                egui::RichText::new("v0.1.0 • Kei OS")
                                    .font(egui::FontId::proportional(10.0))
                                    .color(CYAN_ACCENT),
                            );
                        });
                    });
                });
        });
    }
}

fn metric_tile(ui: &mut egui::Ui, label: &str, val: &str, val_color: Color32) {
    egui::Frame::none()
        .fill(Color32::from_rgb(14, 20, 29))
        .rounding(Rounding::same(8.0))
        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(26, 36, 51)))
        .inner_margin(egui::Margin::symmetric(14.0, 8.0))
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.label(
                    egui::RichText::new(label)
                        .font(egui::FontId::proportional(9.5))
                        .strong()
                        .color(MUTED_TEXT),
                );
                ui.label(
                    egui::RichText::new(val)
                        .font(egui::FontId::proportional(14.0))
                        .strong()
                        .color(val_color),
                );
            });
        });
}
