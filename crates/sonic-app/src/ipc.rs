use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use eframe::egui;
use sonic_dsp::{AtomicParams, HadUpParams, Preset};
use sonic_engine::{
    enumerate_devices, is_safe_route_output, match_device_by_name, DeviceList, TelemetryReader,
};

use crate::config::{AppConfig, CliCommand, RuntimeState};
use crate::win32::{win32_show_hadup, win32_wake_ui};

pub struct IpcBridge {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl IpcBridge {
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        ipc_queue: Arc<Mutex<Vec<CliCommand>>>,
        ctx_bg: egui::Context,
        vis_bg: Arc<AtomicBool>,
        game_bg: Arc<Mutex<Option<&'static str>>>,
        atomics_bg: Arc<AtomicParams>,
        presets_bg: Vec<Preset>,
        tel_ipc: TelemetryReader,
        init_cfg: AppConfig,
        devices: &DeviceList,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stop_bg = stop.clone();

        let init_out_name = devices
            .render
            .iter()
            .find(|d| init_cfg.render_device_id.as_deref() == Some(d.id.as_str()))
            .map(|d| d.name.clone())
            .unwrap_or_else(|| "Default Output".into());
        let init_in_name = devices
            .capture
            .iter()
            .find(|d| init_cfg.capture_device_id.as_deref() == Some(d.id.as_str()))
            .map(|d| d.name.clone())
            .unwrap_or_else(|| "Default Input".into());

        let handle = thread::Builder::new()
            .name("hadup-ipc".into())
            .spawn(move || {
                let mut ticks = 0u32;
                let mut cached_cfg = init_cfg;
                let mut cached_out_name = init_out_name;
                let mut cached_in_name = init_in_name;
                let mut last_sig: Option<(bool, String, Option<&'static str>, u32, u64, u64, u64)> = None;

                while !stop_bg.load(Ordering::Acquire) {
                    thread::sleep(Duration::from_millis(120));
                    if stop_bg.load(Ordering::Acquire) {
                        break;
                    }
                    ticks = ticks.wrapping_add(1);
                    let is_hidden = !vis_bg.load(Ordering::Acquire);
                    let cur_game = game_bg.lock().ok().and_then(|g| *g);

                    if let Some(cmd) = AppConfig::take_command() {
                        let show = cmd.show;
                        // When hidden in tray, winit stops calling egui::update() on Windows.
                        // Apply preset/power immediately to live DSP atomics + config.json + state.json!
                        if is_hidden {
                            let mut bg_cfg = AppConfig::load();
                            let mut bg_params = atomics_bg.load();
                            if let Some(ref pn) = cmd.preset {
                                let needle = pn.to_lowercase();
                                if let Some(preset) = presets_bg
                                    .iter()
                                    .find(|p| p.id == needle || p.name.to_lowercase() == needle)
                                {
                                    bg_params = preset.params.clone();
                                    bg_cfg.active_preset = preset.id.clone();
                                }
                            }
                            if let Some(pwr) = cmd.power {
                                bg_params.enabled = pwr;
                            }
                            if let Some(ref mode_s) = cmd.mode {
                                bg_cfg.mode = match mode_s.to_lowercase().as_str() {
                                    "route" => "route".into(),
                                    "audition" => "audition".into(),
                                    _ => "loopback".into(),
                                };
                            }
                            if let Some(ref th) = cmd.theme {
                                let idx = crate::theme::index_for_id(th);
                                bg_cfg.theme = crate::theme::THEMES[idx].id.to_string();
                            }
                            if let Some(ref out_match) = cmd.output {
                                let live_devs = enumerate_devices().unwrap_or_default();
                                if let Some(safe_id) = pick_safe_ipc_output(out_match, &live_devs) {
                                    if let Some(d) = live_devs.render.iter().find(|d| d.id == safe_id) {
                                        cached_out_name = d.name.clone();
                                    }
                                    bg_cfg.render_device_id = Some(safe_id);
                                }
                            }
                            atomics_bg.store(&bg_params);
                            bg_cfg.apply_params(&bg_params);
                            bg_cfg.save();
                            cached_cfg = bg_cfg;
                            write_bg_state(&cached_cfg, &bg_params, &tel_ipc, &cached_out_name, &cached_in_name, cur_game);
                            let tel = tel_ipc.snapshot();
                            last_sig = Some((
                                bg_params.enabled,
                                cached_cfg.active_preset.clone(),
                                cur_game,
                                tel.sample_rate,
                                tel.underruns,
                                tel.drift_skips,
                                tel.recoveries,
                            ));
                        }
                        if let Ok(mut lock) = ipc_queue.lock() {
                            lock.push(cmd);
                        }
                        if show {
                            vis_bg.store(true, Ordering::Release);
                            win32_show_hadup();
                            ctx_bg.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                            ctx_bg.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                            ctx_bg.send_viewport_cmd(egui::ViewportCommand::Focus);
                            ctx_bg.request_repaint();
                        } else if !is_hidden {
                            ctx_bg.request_repaint();
                        }
                        win32_wake_ui();
                    } else if is_hidden && (ticks % 42 == 0) {
                        // Low-churn ~5s heartbeat (or immediate on state change) without COM enumeration spam.
                        let bg_params = atomics_bg.load();
                        let tel = tel_ipc.snapshot();
                        let sig = (
                            bg_params.enabled,
                            cached_cfg.active_preset.clone(),
                            cur_game,
                            tel.sample_rate,
                            tel.underruns,
                            tel.drift_skips,
                            tel.recoveries,
                        );
                        if last_sig.as_ref() != Some(&sig) || (ticks % 84 == 0) {
                            let fresh_cfg = AppConfig::load();
                            if fresh_cfg.render_device_id != cached_cfg.render_device_id
                                || fresh_cfg.capture_device_id != cached_cfg.capture_device_id
                            {
                                let devs = enumerate_devices().unwrap_or_default();
                                cached_out_name = devs
                                    .render
                                    .iter()
                                    .find(|d| fresh_cfg.render_device_id.as_deref() == Some(d.id.as_str()))
                                    .map(|d| d.name.clone())
                                    .unwrap_or_else(|| "Default Output".into());
                                cached_in_name = devs
                                    .capture
                                    .iter()
                                    .find(|d| fresh_cfg.capture_device_id.as_deref() == Some(d.id.as_str()))
                                    .map(|d| d.name.clone())
                                    .unwrap_or_else(|| "Default Input".into());
                            }
                            cached_cfg = fresh_cfg;
                            write_bg_state(&cached_cfg, &bg_params, &tel_ipc, &cached_out_name, &cached_in_name, cur_game);
                            last_sig = Some(sig);
                        }
                    }
                }
            })
            .ok();

        Self { stop, handle }
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for IpcBridge {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn pick_safe_ipc_output(out_match: &str, devs: &DeviceList) -> Option<String> {
    let dev = match_device_by_name(&devs.render, out_match)?;
    if is_safe_route_output(Some(&dev.id), devs) {
        Some(dev.id.clone())
    } else {
        None
    }
}

fn write_bg_state(
    bg_cfg: &AppConfig,
    bg_params: &HadUpParams,
    tel_reader: &TelemetryReader,
    out_name: &str,
    in_name: &str,
    active_game: Option<&'static str>,
) {
    let tel = tel_reader.snapshot();
    let live_out = if !tel.active_output.is_empty() {
        tel.active_output.clone()
    } else {
        out_name.to_string()
    };
    AppConfig::write_state(&RuntimeState {
        running: tel.running,
        power: bg_params.enabled,
        preset: bg_cfg.active_preset.clone(),
        mode: bg_cfg.mode.clone(),
        output_device: live_out,
        input_device: in_name.to_string(),
        sample_rate: tel.sample_rate,
        buffer_ms: tel.buffer_ms,
        dsp_cpu_pct: tel.dsp_cpu_pct,
        underruns: tel.underruns,
        drift_skips: tel.drift_skips,
        recoveries: tel.recoveries,
        active_game: active_game.map(|s| s.to_string()),
        loudness_match: bg_params.loudness_match,
    });
}
