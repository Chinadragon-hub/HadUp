# Changelog

All notable changes to **HadUp** are documented in this file.
Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and [Semantic Versioning](https://semver.org/).

## [1.0.0] - 2026-12-27

### Added
- **3-Crate Rust Real-Time Audio Architecture** (`sonic-dsp`, `sonic-engine`, `hadup`): zero-allocation `f32` DSP pipeline, WASAPI event-driven shared-mode routing, and frameless `egui`/`eframe` studio UI.
- **10-Band Parametric EQ & Enhancer Suite**: interactive logarithmic EQ canvas with live pre/post 4096-point FFT spectrum (~11.7 Hz/bin @ 48 kHz), drag-to-gain, scroll-to-Q, right-click filter types (`Peak`, `LowShelf`, `HighShelf`, `LowPass`, `HighPass`), `Clarity`, `Ambience`, `Surround`, `Dynamic`, `Bass`, `Crossfeed`, `Leveling`, `Balance`, and K-weighted loudness-matched `A/B Match`.
- **Transparent Normal Preset & Mastering Safety**: `10 Hz` DC blocker, AutoEq negative-preamp headroom guard, unity-decay AGC, 3-sample lookahead `SoftLimiter` (`-0.30 dBTP`), and stale-buffer flush on `AmbienceReverb`, crossfeed delay lines, and `loudness_match` K-weighting filters.
- **Zero-Alloc Kaiser Polyphase Sinc Resampler**: 48-tap downsampling (`-83.68 dB` alias rejection @ 22.5 kHz, `-95.08 dB` THD+N @ 1 kHz) and 32-tap drift/upsampling (`-87.01 dB` THD+N) with PI `RateAdjuster` clock-drift compensation and click-free 16-frame underrun fade-out.
- **9 Curated Themes (5 Static + 4 Live FX)**:
  - *Static*: `Obsidian`, `Catppuccin`, `Analog`, `Midnight`, `Frost` (light mode).
  - *Live FX (~30 FPS when visible, 0 FPS when hidden)*: `Christmas` (drifting snow + warm fairy glow), `Cyberpunk` (neon perspective grid + scanline shimmer), `Aurora` (northern light waves), `Synthwave` (retro sunset horizon grid).
  - Grouped scrollable `STUDIO THEMES` popover with `FX ON/OFF` toggle persisted in `config.json`.
- **Windows Audio & System Integration**:
  - `IAudioClient3::GetSharedModeEnginePeriod` hardware period query with automatic `IAudioClient::GetDevicePeriod` fallback.
  - MMCSS `"Pro Audio"` thread priority and `IMMNotificationClient` instant device-change detection.
  - Anti-feedback virtual-cable routing guard (blocks routing `EnhanceRoute` back into VB-Cable Input).
  - Per-device & per-game auto-switching, global Win32 hotkeys, `.fac` / AutoEq `.txt` / JSON preset import/export, system tray host, single-instance mutex (`Local\HadUp_SingleInstance_v1`), and CLI IPC (`--preset`, `--power`, `--output`, `--mode`, `--minimized`, `--theme`, `--show-themes`).
  - `K32EmptyWorkingSet` memory trimming on hide-to-tray and minimize.
- **Portable Scripts & CI**: relative-path `Finish_Switchover_Admin.bat` (`%~dp0`), portable `assets/gen_logo.py`, and GitHub Actions Windows CI workflow (`.github/workflows/ci.yml`).

### Performance & Reliability
- Eliminated `eframe`/`glow` AMD OpenGL hidden-window spin: idle `--minimized` CPU reduced from **96.25%** of 1 core to **~1.25%** (0 FPS repaint gating + FFT gating when hidden).
- `dsp_cpu_pct` ~0.16–0.51%, `underruns=0`, `drift_skips=0`, `recoveries=0` across sustained real-time route sessions.
- Release binary: ~5.7 MB (`lto = "thin"`, `codegen-units = 1`, `panic = "abort"`, `strip = "symbols"`).
