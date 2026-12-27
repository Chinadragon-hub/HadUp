<p align="center">
  <img src="assets/hadup_icon.png" alt="HadUp Logo" width="96" />
</p>

<h1 align="center">HadUp</h1>

<p align="center">
  <strong>Low-latency real-time Windows audio enhancer, 10-band parametric EQ &amp; studio DSP suite — built in pure Rust.</strong>
</p>

<p align="center">
  <img alt="Rust" src="https://img.shields.io/badge/Rust-2021-orange?logo=rust" />
  <img alt="Platform" src="https://img.shields.io/badge/Platform-Windows%2010%2F11-0078D4?logo=windows" />
  <img alt="License" src="https://img.shields.io/badge/License-MIT-green" />
  <img alt="Audio" src="https://img.shields.io/badge/Engine-WASAPI%20%7C%20IAudioClient3-blueviolet" />
</p>

<p align="center">
  <img src="docs/screenshots/theme_obsidian.png" alt="HadUp Studio UI — Obsidian Theme" width="840" />
</p>

---

## Highlights

- **Ultra-Low Resource Footprint** — ~`0.94%–1.25%` of 1 core when minimized to tray (down from `96.25%` baseline), `0.14%–0.51%` DSP CPU, zero-allocation real-time audio path, and zero forced working-set trimming on active audio threads.
- **Studio-Grade `f32` DSP Pipeline (`sonic-dsp`)** — zero runtime dependencies, portable straight to a future Windows APO:
  - 10-band interactive parametric EQ (**Cytomic TPT State Variable Filter** with ~4 ms zipper-free coefficient smoothing, per-band independent `Q`, `Peak`, `LowShelf`, `HighShelf`, `LowPass`, `HighPass`) with drag-to-gain, scroll-to-Q (`Shift+Scroll` global), double-click reset, right-click filter types, and EQ-only ghost curve.
  - Pre/post **4096-point FFT spectrum analyzer** (~11.7 Hz/bin @ 48 kHz).
  - Enhancer suite: `Clarity`, `Ambience`, `Surround`, `Dynamic`, `Bass`, `Crossfeed`, `Volume Leveling`, `Balance`, and K-weighted loudness-matched **A/B Match**.
  - `10 Hz` DC blocker, AutoEq negative-preamp headroom protection, unity-decay AGC, **3-sample lookahead `SoftLimiter` (`-0.30 dBTP`)**, and clean tail flushes when bypassing effects.
- **Rock-Solid WASAPI Engine (`sonic-engine`)**:
  - Event-driven shared-mode routing with **MMCSS `"Pro Audio"`** thread priority.
  - `IAudioClient3::GetSharedModeEnginePeriod` hardware period discovery with automatic `IAudioClient::GetDevicePeriod` fallback.
  - Zero-alloc **Kaiser polyphase sinc `StereoResampler`** (48-tap downsample / 32-tap drift & upsample) + PI `RateAdjuster` clock-drift compensation + click-free 16-frame underrun fade-out.
  - `IMMNotificationClient` instant device-change watcher + **`IPolicyConfig` Bluetooth/USB auto-routing** (keeps `CABLE Input` locked as Windows default playback so newly connected AirPods Pro / JBL Go route *through* HadUp automatically instead of bypassing it, and falls back to speakers on disconnect) + built-in **anti-feedback guard**.
- **9 Curated Themes (5 Static + 4 Live FX)** — instant lock-free `AtomicU8` switching, grouped scrollable `STUDIO THEMES` popover, persistent `FX ON/OFF` toggle, and strict **0 FPS repaint freeze when hidden/minimized**.
- **Desktop Integration (`hadup`)** — frameless `egui`/`eframe` studio UI, system tray host, single-instance Win32 mutex (`Local\HadUp_SingleInstance_v1`), global hotkeys, per-device/per-game auto-switching, `.fac` / AutoEq `.txt` / JSON preset manager, and CLI IPC.

---

## Architecture

```mermaid
flowchart LR
    A["System Audio / Game"] --> B["VB-Audio Virtual Cable<br/>(CABLE Input → CABLE Output)"]
    B --> C["WASAPI Capture Thread<br/>MMCSS 'Pro Audio'"]
    C --> D["Lock-Free Ring Buffer<br/>+ PI RateAdjuster"]
    D --> E["Kaiser Polyphase<br/>StereoResampler"]
    E --> F["sonic-dsp Chain<br/>DC Block → 10-Band EQ →<br/>Enhancer / Reverb / Crossfeed →<br/>AGC → -0.30 dBTP Lookahead Limiter"]
    F --> G["WASAPI Render Thread<br/>IAudioClient3 Period Aware"]
    G --> H["Speakers / Headphones / AirPods"]
    F -.-> I["4096-pt Pre/Post FFT<br/>(Gated when Hidden)"]
    I -.-> J["egui Studio UI<br/>5 Static + 4 Live FX Themes"]
```

### Workspace Layout

| Crate | Purpose | Runtime Deps |
| --- | --- | --- |
| `crates/sonic-dsp` | Pure `f32` biquad EQ, enhancer, reverb, dynamics, limiter, `.fac` / AutoEq parser | **Zero** |
| `crates/sonic-engine` | WASAPI capture/render loops, resampler, clock-drift PI controller, FFT, device watcher | `ringbuf`, `rustfft`, `wasapi`, `windows` |
| `crates/sonic-app` (`HadUp.exe`) | Frameless `egui`/`eframe` UI, themes, live FX, tray, hotkeys, IPC, config | `eframe`, `image`, `serde`, `tray-icon` |

---

## Measured Benchmarks

| Metric | Baseline | HadUp v1.0 |
| --- | --- | --- |
| Idle CPU (`--minimized`) | `96.25%` of 1 core (`4,812.5 ms / 5s`) | **`0.94% – 1.25%`** of 1 core (`46.9 ms / 5s` settled) |
| Idle RAM (`--minimized` WS) | `~91.7 MB` (AMD GL working set) | `~91 MB` *(no `EmptyWorkingSet` paging jitter on live audio threads)* |
| DSP CPU load | `~0.5%` | **`0.14% – 0.51%`** |
| Underruns / Drift skips / Recoveries | Frequent | **`0 / 0 / 0`** |
| Resampler 48-tap downsample | — | **`-83.68 dB`** alias @ 22.5 kHz, **`-95.08 dB`** THD+N @ 1 kHz |
| Resampler 32-tap drift / upsample | — | **`-87.01 dB`** THD+N @ 1 kHz |
| True-peak limiter ceiling | — | **`-0.30 dBTP`** (3-sample lookahead) |
| FFT resolution | `1024` pts (`~46.9 Hz/bin`) | **`4096` pts** (`~11.7 Hz/bin` @ 48 kHz) |
| Test suite | — | **`91/91` passed, 0 warnings** |
| Release binary size | — | **`5.69 MB`** (`opt-level=3`, thin LTO, stripped) |

---

## Theme Gallery

Every theme changes **corner geometry, border weight, knob mechanics, meter style, EQ display mode, and typography** — not just colors.

### Static Audio Machines
| Pro-Q Studio (`obsidian`) | Catppuccin Comfy (`catppuccin`) | Braun Hi-Fi (`analog`) |
| :---: | :---: | :---: |
| ![Pro-Q Studio](docs/screenshots/theme_obsidian.png) | ![Catppuccin Comfy](docs/screenshots/theme_catppuccin.png) | ![Braun Hi-Fi](docs/screenshots/theme_analog.png) |

| Kanagawa Wave (`midnight`) | TE-Field (`frost`) | Theme Switcher Popover |
| :---: | :---: | :---: |
| ![Kanagawa Wave](docs/screenshots/theme_midnight.png) | ![TE-Field](docs/screenshots/theme_frost.png) | ![Themes Popover](docs/screenshots/theme_popover.png) |

### Live FX Themes (~30 FPS Visible · 0 FPS Hidden)
| Alpine Cabin (`christmas`) | Night City (`cyberpunk`) |
| :---: | :---: |
| ![Alpine Cabin](docs/screenshots/theme_christmas.png) | ![Night City](docs/screenshots/theme_cyberpunk.png) |

| Bloom Glass (`aurora`) | Outrun 84 (`synthwave`) |
| :---: | :---: |
| ![Bloom Glass](docs/screenshots/theme_aurora.png) | ![Outrun 84](docs/screenshots/theme_synthwave.png) |

---

## Prerequisites & Setup

### System-Wide Routing (VB-Audio Virtual Cable)
HadUp's `Route` mode processes **all Windows audio** using a virtual audio cable as the capture bridge:

1. Download and install **VB-Audio Virtual Cable** from the official site:  
   **https://vb-audio.com/Cable/**  
   *(Third-party driver files are intentionally excluded from this repository.)*
2. Set your Windows default Playback device to **`CABLE Input (VB-Audio Virtual Cable)`**.
3. Launch **HadUp** in `Route` mode and pick your physical output (Speakers, Headphones, AirPods Pro, etc.).  
   HadUp blocks routing back into VB-Cable Input automatically to prevent feedback loops.

> **No virtual cable?** Use **Monitor** mode (WASAPI Loopback spectrum & meters) or **Audition** mode (built-in stereo test loop) right out of the box.

### Optional Admin Switchover Script
`Finish_Switchover_Admin.bat` uses relative paths (`%~dp0`) to add `HadUp.exe --minimized` to Windows Startup, back up any existing FxSound `.fac` preset, and install VB-Cable if you place `VBCABLE_Setup_x64.exe` inside `installer\vbcable\`.

---

## Build & Test

Requires **Rust stable** on **Windows 10/11 (x64)**:

```powershell
# Run full workspace test suite
cargo test --workspace

# Build optimized release binary (target\release\HadUp.exe)
cargo build --release
```

---

## CLI Flags & IPC

HadUp enforces a single instance via `Local\HadUp_SingleInstance_v1`. Passing flags to `HadUp.exe` while it is already running forwards the command to the live instance without duplicating processes.

| Flag | Example | Description |
| --- | --- | --- |
| `--preset` | `--preset=gaming` | Switch active preset (`normal`, `gaming`, `music`, or custom ID) |
| `--power` | `--power=1` / `--power=0` | Enable or bypass DSP processing |
| `--mode` | `--mode=route` | Engine mode: `route`, `loopback`, or `audition` |
| `--output` | `--output="Speakers"` | Match & switch render output device by substring |
| `--theme` | `--theme=cyberpunk` | Switch active theme (`obsidian`, `catppuccin`, `analog`, `midnight`, `frost`, `christmas`, `cyberpunk`, `aurora`, `synthwave`) |
| `--show-themes` | `--show-themes` | Open the `STUDIO THEMES` popover |
| `--diagnose` | `--diagnose` | Print live JSON audio/BT/`IAudioClient3` diagnostics and exit |
| `--minimized` | `--minimized` | Launch hidden to system tray (0 FPS idle UI) |

Runtime telemetry is exported continuously to `%APPDATA%\HadUp\state.json`, and settings/theme preferences persist in `%APPDATA%\HadUp\config.json`.

---

## Global Hotkeys

| Shortcut | Action |
| --- | --- |
| `Ctrl + Alt + H` | Toggle DSP `ACTIVE` / `BYPASS` |
| `Ctrl + Alt + 1` | Switch to `Normal` preset |
| `Ctrl + Alt + 2` | Switch to `Gaming` preset |
| `Ctrl + Alt + 3` | Switch to `Music` preset |
| `Ctrl + Alt + Up` / `Down` | Step master output gain `±1.0 dB` (`-12.0` to `+12.0 dB`) |

*(Registered globally via Win32 so shortcuts remain responsive inside fullscreen games.)*

---

## License

Licensed under the [MIT License](LICENSE).  
VB-Audio Virtual Cable is a third-party product by VB-Audio Software and is not bundled in this repository.
