# Valkyrie-RS ⚡🦅

> **High-Performance Autonomous Frag & Death Capture Engine written in 100% Rust.**

Valkyrie-RS is an ultra-lightweight (<4 MB RAM, 0% CPU idle), Vanguard-safe autonomous clipping system and Cyberpunk egui Dashboard that replaces heavy third-party recording suites (Overwolf, GeForce Experience, Outplayed).

---

## ⚡ Architecture & Features

- **Win32 DWM Display Capture**:
  - Sub-3ms frame grabs using native Windows Desktop Window Manager APIs.
  - Zero Vanguard interference or hooks (100% external screen capture).
- **Rolling RAM Replay Buffer**:
  - Circular in-memory buffer with zero disk thrashing.
  - Slices last 20 seconds backwards from confirmed kill/death impact moments.
- **NVENC Hardware Acceleration**:
  - Hardware-accelerated NVIDIA NVENC (HEVC Main 10 / H.264) 60 FPS video encoding.
- **WASAPI Stereo Loopback Audio**:
  - High-fidelity 48kHz stereo loopback audio capture synchronized to video frames.
- **Millisecond Sidecar Generator**:
  - Emits JSON sidecars with ground-truth impact timestamps, weapon identifiers, and headshot data.
- **Remotion & FFmpeg 1-Click Bridge**:
  - Built-in `⚡ Short` trigger and autonomous background worker rendering 1080x1920 60FPS vertical YouTube Shorts via `valorant-shorts`.
- **Cyberpunk egui Dashboard**:
  - Real-time memory telemetry, account switching, folder browsing, and Windows system tray minimization.

---

## 🚀 Usage

```powershell
# Build optimized release binary
cargo build --release

# Run standalone benchmark
cargo run --release -- --test

# Run single-click Windows launcher
./run_valkyrie_rs.bat
```
