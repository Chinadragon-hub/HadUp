# Changelog

All notable changes to **HadUp** are documented in this file.
Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and [Semantic Versioning](https://semver.org/).

## [1.3.1] - 2026-12-27

### Fixed
- **Bluetooth Disconnect Silent-Audio Recovery Loop**:
  - Added `open_safe_route_render_device` in `sonic-engine` so `EnhanceRoute` never falls back to Windows default playback (`CABLE Input`) when a Bluetooth/USB headset disconnects or starts with a stale device ID.
  - Immediately falls back to the active real stereo output (e.g., `Speakers (Realtek(R) Audio)`) even while HadUp is hidden in the system tray, automatically re-locking capture/render sample rates (44.1 kHz ↔ 48 kHz) with zero anti-feedback spin loop.
  - Added `EngineTelemetry::active_output` so `state.json` (both UI and background IPC writers) always reports the actual active hardware endpoint instead of a stale disconnected ID from `config.json`.
  - Added regression test `stale_disconnected_bt_id_falls_back_to_realtek_never_cable`.

## [1.3.0] - 2026-12-27

### Added
- **Structural Theme Remake — 9 Genuinely Distinct Audio Machines**:
  - Themes now change **corner radii** (`3 px` OP-1 industrial ↔ `16 px` borderless velvet/glass), **border weight** (`0.0 px` floating cards ↔ `1.4 px` machined bezels), **knob mechanics** (`CleanArc`, 11-tick `TickedHardware`, OP-1 `IndustrialDot`, dual-halo `GlowRing`), **meter styles** (`SmoothBar` vs 14-segment `SegmentedLed`), **EQ displays** (10-color `PerBandColor`, dark recessed `LcdScope`, 32-column `RetroBars`, `MonoGlow`), and **monospace hardware readouts**.
  - **Static (5):** `Pro-Q Studio` (`obsidian`), `Catppuccin Comfy` (`catppuccin`), `Braun Hi-Fi` (`analog`), `Kanagawa Wave` (`midnight`), `TE-Field` (`frost` — warm putty OP-1 chassis with recessed matte-black LCD EQ screen & safety orange).
  - **Live FX (4):** `Alpine Cabin` (`christmas`), `Night City` (`cyberpunk`), `Bloom Glass` (`aurora`), `Outrun 84` (`synthwave`).
  - All 9 existing theme IDs are preserved for full config/CLI backwards compatibility.

## [1.2.0] - 2026-12-27

### Added
- **Cytomic TPT SVF Equalizer Engine (`StereoSvf`)**: Upgraded the 10-band parametric EQ from raw RBJ Direct Form II Transposed biquads to Andy Simper's Trapezoidal TPT State Variable Filter with ~4 ms one-pole coefficient smoothing — **unconditionally stable** under rapid sweeps and **100% zipper-free** when dragging EQ nodes or switching presets live.
- **Exact Closed-Form SVF Response Plotting**: `StereoSvf::magnitude_db` evaluates the exact complex trapezoidal transfer function for all 5 filter types.
- **Modulation & Accuracy Tests**: Added `tpt_svf_rapid_sweep_stays_click_free_and_finite` and `tpt_svf_matches_exact_magnitude_across_types`.
- **`--diagnose` Headless Audio Probe**: Running `HadUp.exe --diagnose` prints live JSON diagnostics (all render/capture endpoints, `CABLE Input` selection, Bluetooth A2DP vs HFP classification, and `IAudioClient3` hardware period constraints) without opening a GUI window.

### Engineering Note
- Intentionally retained VB-Audio Virtual Cable over an unsigned `audiodg.exe` Windows APO because unsigned APOs require Windows Test Signing Mode, which triggers anti-cheat bans in live multiplayer games (e.g., Rust, BloodStrike).

## [1.1.0] - 2026-12-27

### Added
- **Per-Band EQ `Q` (`eq_qs: [f32; 10]`)**: Scroll directly over any EQ node to tune that band's independent `Q` (hold `Shift+Scroll` to scale all 10 bands globally); AutoEq imports preserve exact per-band `Q` values; backwards-compatible with legacy JSON presets/configs.
- **Full System Tray Preset Menu**: Right-click tray menu dynamically lists **all** built-in, imported (`.fac` / AutoEq), and studio presets (rebuilt automatically on save/import/rename/delete).
- **GUI Device Auto-Profile Picker**: Bind any connected real/Bluetooth output directly to a preset inside the `+` drawer (`DEVICE AUTO-PROFILES`) without editing `config.json`.

### Fixed
- **Live AirPods Pro Auto-Routing Fixes**:
  - `find_vbcable_render_device` now strictly selects 2ch `CABLE Input` and ignores `CABLE In 16ch`.
  - `is_hands_free_name` strictly excludes mono 16 kHz `Hands-Free` / `AG Audio` endpoints so HadUp always routes to stereo A2DP `Headphones` (e.g., `Headphones (AirPods Pro #8)`).
  - Startup auto-routing immediately attaches to already-connected stereo Bluetooth headphones and locks `CABLE Input` as Windows default playback.
- **Eliminated Hidden-Tray 99% AMD GL CPU Spin**: Stopped calling `ctx.request_repaint()` from `watcher`, `hotkeys`, `tray`, and `ipc` while the window is hidden (`WM_NULL` wakes command draining only, zero `SwapBuffers` spin).

## [1.0.1] - 2026-12-27

### Fixed
- **Automatic Bluetooth / USB Hot-Plug Routing (`IPolicyConfig`)**: When headphones (e.g., AirPods Pro, JBL Go) connect, Windows no longer bypasses HadUp. HadUp detects newly connected real endpoints even when `CABLE Input` stays default, automatically switches output to them, falls back to speakers on disconnect, and re-locks `CABLE Input` as Windows default playback (`Lock Cable` toggle in `Tune +`) so all audio stays routed through HadUp.
- **Hidden-Tray IPC Completeness**: `IpcBridge` now handles `--theme` and `--mode` even when minimized to tray.
- **Real-Time Audio Safety**: Removed `K32EmptyWorkingSet` from hide/minimize so live WASAPI capture/render threads never suffer forced hard page-fault dropouts.
- **GitHub Actions Windows CI**: `device_enum_and_vbcable_safety` skips gracefully on headless CI runners with zero audio endpoints.
- **Theme RGBA & WCAG Contrast**: Fixed invalid premultiplied RGBA `grid_major` colors (`R/G/B > A`) in `christmas`, `cyberpunk`, `aurora`, and `synthwave`; improved `frost` accent & muted `text_low` contrast across all 9 themes.
- **Live FX Smoothness & Readability**: Replaced banded concentric `circle_filled` corner halos with a cached dithered `128×128` radial glow texture (zero bullseye banding, crisp top-left text), kept `Christmas` fairy lights unclipped and snow clear of the footer dock, and repositioned the `Synthwave` sunset corona cleanly above the knob deck.
- **UI & Popover Polish**: All 9 themes now fit inside the `STUDIO THEMES` popover with no cutoff; dynamic footer device dropdown widths fill available space cleanly without clipping at `780 px` or leaving dead space at `860 px`; added EQ-only ghost curve so draggable nodes always sit on a line; fixed `Frost` knob center detent dot; aligned `Ctrl+Alt+Up/Down` output gain clamp (`-12..=12 dB`) with the rotary knob; removed off-thread `win32_show_hadup()` race from `tray.rs`.
- **Packaging & Docs**: Added MSVC `rc.exe` fallback in `build.rs`, apostrophe-safe env var quoting in `Finish_Switchover_Admin.bat`, and exact global hotkey bindings (`Ctrl+Alt+H`, `1/2/3`, `Up/Down`) in `README.md`.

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
