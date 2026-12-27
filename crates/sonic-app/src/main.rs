#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod config;
mod hotkeys;
mod ipc;
mod live_fx;
mod theme;
mod tray;
mod watcher;
mod widgets;
mod win32;

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use config::{match_device_profile, parse_cli, sanitize_preset_filename, AppConfig, CliCommand, RuntimeState};
use eframe::egui::{
    self, Align, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Layout, RichText,
    Stroke, Vec2,
};
use hotkeys::{HotkeyAction, HotkeyManager};
use ipc::IpcBridge;
#[cfg(test)]
use ipc::pick_safe_ipc_output;
use sonic_dsp::{builtin_presets, AtomicParams, DspChain, HadUpParams, Preset, NUM_EQ_BANDS};
use sonic_engine::{
    enumerate_devices, find_vbcable_render_device, is_bluetooth_or_headset_name,
    is_hands_free_name, is_safe_route_output, is_virtual_cable_name, match_device_by_name,
    pick_safe_render_device, query_safe_buffer_ms, set_default_render_device, AudioEngine,
    DeviceList, EngineConfig, EngineMode, SpectrumState,
};
use tray::{TrayAction, TrayState};
use watcher::{SystemWatcher, WatchEvent};
use widgets::{interactive_eq_canvas, lerp_col, power_toggle, rotary_knob, vertical_meter};
use win32::{acquire_single_instance_mutex, open_preset_file_dialog, win32_hide_hadup, win32_wake_ui};

pub const ICON_PNG: &[u8] = include_bytes!("../../../assets/hadup_icon.png");

fn load_app_icon() -> Option<Arc<egui::IconData>> {
    let img = image::load_from_memory(ICON_PNG).ok()?.to_rgba8();
    let (width, height) = img.dimensions();
    Some(Arc::new(egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    }))
}

fn install_crisp_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    if let Ok(bytes) = std::fs::read("C:\\Windows\\Fonts\\segoeui.ttf") {
        fonts.font_data.insert("segoe".into(), Arc::new(FontData::from_owned(bytes)));
        fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "segoe".into());
    }
    if let Ok(bytes) = std::fs::read("C:\\Windows\\Fonts\\seguisb.ttf") {
        fonts.font_data.insert("segoe-sb".into(), Arc::new(FontData::from_owned(bytes)));
        fonts.families.entry(FontFamily::Name("semibold".into())).or_default().insert(0, "segoe-sb".into());
    }
    ctx.set_fonts(fonts);
}

struct HadUpApp {
    presets: Vec<Preset>,
    active_preset_id: String,
    cfg: AppConfig,
    params: HadUpParams,
    atomics: Arc<AtomicParams>,
    pre_spectrum: Arc<SpectrumState>,
    spectrum: Arc<SpectrumState>,
    engine: AudioEngine,
    devices: DeviceList,
    logo_tex: Option<egui::TextureHandle>,
    curve_dsp: DspChain,
    dragging_node: Option<usize>,
    ctx_menu_node: Option<usize>,
    last_save: Instant,
    last_state_write: Instant,
    ipc_queue: Arc<Mutex<Vec<CliCommand>>>,
    ipc_bridge: IpcBridge,
    window_vis_flag: Arc<std::sync::atomic::AtomicBool>,
    active_game_shared: Arc<Mutex<Option<&'static str>>>,
    hotkeys: HotkeyManager,
    watcher: SystemWatcher,
    active_game: Option<&'static str>,
    saved_before_game: Option<(String, u32)>,
    dirty: bool,
    start_minimized: bool,
    minimized_applied: bool,
    window_visible: bool,
    force_quit: bool,
    tray: Option<TrayState>,
    show_tuning_bar: bool,
    show_preset_drawer: bool,
    show_diag_popover: bool,
    show_theme_popover: bool,
    new_preset_name: String,
    preset_status_msg: Option<(String, Instant)>,
}

impl HadUpApp {
    fn new(cc: &eframe::CreationContext<'_>, initial_cmd: CliCommand) -> Self {
        install_crisp_fonts(&cc.egui_ctx);

        let mut presets = builtin_presets();
        let presets_dir = AppConfig::presets_dir();
        let user_presets = AppConfig::load_user_presets_from(&presets_dir);
        presets.extend(user_presets);
        // Auto-import user's backed-up AirPods Pro FPS.fac if present and not yet imported (non-destructive!)
        let fac_backup = presets_dir.join("AirPods Pro FPS.fac");
        if fac_backup.exists() && !presets.iter().any(|p| p.id == "airpods_pro_fps") {
            if let Ok(p) = AppConfig::import_preset_file_to(&presets_dir, &fac_backup) {
                presets.push(p);
            }
        }
        let mut cfg = AppConfig::load();
        theme::set_live_fx_enabled(cfg.live_fx);
        theme::apply_to_ctx(&cc.egui_ctx, &cfg.theme);
        let devices = enumerate_devices().unwrap_or_default();

        // Auto-select VB-Cable Input & switch to EnhanceRoute if virtual cable is installed
        if cfg.capture_device_id.is_none() {
            if let Some(cab) = devices.capture.iter().find(|d| d.is_virtual_cable) {
                cfg.capture_device_id = Some(cab.id.clone());
                cfg.mode = "route".into();
            }
        }
        // Anti-feedback guard: NEVER let EnhanceRoute output into a virtual cable
        if cfg.engine_mode() == EngineMode::EnhanceRoute {
            if cfg.auto_switch_devices {
                // Startup BT priority: if stereo Bluetooth headphones (e.g. AirPods Pro #8) are already
                // connected, route straight to them (never Hands-Free HFP!) and apply their profile.
                if let Some(bt) = devices.render.iter().find(|d| {
                    !d.is_virtual_cable
                        && !is_virtual_cable_name(&d.name)
                        && !is_hands_free_name(&d.name)
                        && is_bluetooth_or_headset_name(&d.name)
                }) {
                    cfg.render_device_id = Some(bt.id.clone());
                    if let Some(target_id) = match_device_profile(&bt.name, &cfg.device_profiles) {
                        if let Some(p) = presets.iter().find(|p| p.id == target_id) {
                            cfg.active_preset = p.id.clone();
                            cfg.apply_params(&p.params);
                        }
                    }
                }
            }
            if let Some(safe_out) = pick_safe_render_device(&devices, cfg.render_device_id.as_deref()) {
                cfg.render_device_id = Some(safe_out);
            }
            // Keep Windows default playback locked to 2ch CABLE Input (never CABLE In 16ch!)
            if cfg.auto_route_cable {
                if let Some(cable) = find_vbcable_render_device(&devices) {
                    if !cable.is_default {
                        let _ = set_default_render_device(&cable.id);
                    }
                }
            }
        }

        let params = cfg.to_params();
        let atomics = Arc::new(AtomicParams::new(&params));
        let pre_spectrum = Arc::new(SpectrumState::new());
        let spectrum = Arc::new(SpectrumState::new());
        let engine = AudioEngine::new_with_pre(atomics.clone(), spectrum.clone(), pre_spectrum.clone());

        let logo_tex = image::load_from_memory(ICON_PNG).ok().map(|img| {
            let rgba = img.to_rgba8();
            let size = [rgba.width() as usize, rgba.height() as usize];
            let tex_img = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
            cc.egui_ctx.load_texture("hadup-logo", tex_img, egui::TextureOptions::LINEAR)
        });

        let mut curve_dsp = DspChain::new(48_000.0);
        curve_dsp.apply_params(params.clone());

        let ipc_queue: Arc<Mutex<Vec<CliCommand>>> = Arc::new(Mutex::new(Vec::new()));
        let window_vis_flag = Arc::new(std::sync::atomic::AtomicBool::new(!initial_cmd.minimized));
        let active_game_shared: Arc<Mutex<Option<&'static str>>> = Arc::new(Mutex::new(None));
        let tel_reader = engine.telemetry_reader();
        let ipc_bridge = IpcBridge::start(
            ipc_queue.clone(),
            cc.egui_ctx.clone(),
            window_vis_flag.clone(),
            active_game_shared.clone(),
            atomics.clone(),
            presets.clone(),
            tel_reader,
            cfg.clone(),
            &devices,
        );

        let ctx_hk = cc.egui_ctx.clone();
        let vis_hk = window_vis_flag.clone();
        let hotkeys = HotkeyManager::start(move || {
            if vis_hk.load(std::sync::atomic::Ordering::Acquire) {
                ctx_hk.request_repaint();
            }
            win32_wake_ui();
        });
        let ctx_w = cc.egui_ctx.clone();
        let vis_w = window_vis_flag.clone();
        let watcher = SystemWatcher::start(move || {
            // Avoid calling request_repaint() while hidden (prevents AMD OpenGL SwapBuffers 99% spin!)
            if vis_w.load(std::sync::atomic::Ordering::Acquire) {
                ctx_w.request_repaint();
            }
            win32_wake_ui();
        });

        let tray_list: Vec<(String, String)> = presets
            .iter()
            .map(|p| (p.id.clone(), p.name.clone()))
            .collect();
        let tray = TrayState::new(
            cc.egui_ctx.clone(),
            window_vis_flag.clone(),
            &tray_list,
            params.enabled,
        );
        let start_minimized = initial_cmd.minimized;
        let mut app = Self {
            presets,
            active_preset_id: cfg.active_preset.clone(),
            cfg,
            params,
            atomics,
            pre_spectrum,
            spectrum,
            engine,
            devices,
            logo_tex,
            curve_dsp,
            dragging_node: None,
            ctx_menu_node: None,
            last_save: Instant::now(),
            last_state_write: Instant::now() - Duration::from_secs(2),
            ipc_queue,
            ipc_bridge,
            window_vis_flag,
            active_game_shared,
            hotkeys,
            watcher,
            active_game: None,
            saved_before_game: None,
            dirty: false,
            start_minimized,
            minimized_applied: false,
            window_visible: !start_minimized,
            force_quit: false,
            tray,
            show_tuning_bar: false,
            show_preset_drawer: false,
            show_diag_popover: false,
            show_theme_popover: false,
            new_preset_name: String::new(),
            preset_status_msg: None,
        };

        app.engine.set_ui_visible(!start_minimized);
        app.apply_cli_command(initial_cmd);
        theme::apply_to_ctx(&cc.egui_ctx, &app.cfg.theme);
        app.restart_engine();
        app.write_state_now();
        app.sync_tray_status();
        app
    }

    fn sync_tray_status(&self) {
        if let Some(tray) = &self.tray {
            let label = self
                .presets
                .iter()
                .find(|p| p.id == self.active_preset_id)
                .map(|p| p.name.as_str())
                .unwrap_or_else(|| {
                    if self.active_preset_id == "custom" { "Custom" } else { "Normal" }
                });
            tray.update_status(label, self.params.enabled);
        }
    }

    fn reload_user_presets(&mut self) {
        let mut all = builtin_presets();
        all.extend(AppConfig::load_user_presets_from(&AppConfig::presets_dir()));
        self.presets = all;
        if let Some(tray) = &mut self.tray {
            let tray_list: Vec<(String, String)> = self
                .presets
                .iter()
                .map(|p| (p.id.clone(), p.name.clone()))
                .collect();
            tray.rebuild_presets(&tray_list, self.params.enabled);
        }
    }

    fn current_output_name(&self) -> String {
        self.devices
            .render
            .iter()
            .find(|d| self.cfg.render_device_id.as_deref() == Some(d.id.as_str()))
            .map(|d| d.name.clone())
            .unwrap_or_else(|| "Default Output".into())
    }

    fn flash_preset_msg(&mut self, msg: impl Into<String>) {
        self.preset_status_msg = Some((msg.into(), Instant::now()));
    }

    fn hide_to_tray(&mut self, ctx: &egui::Context) {
        self.window_visible = false;
        self.window_vis_flag.store(false, std::sync::atomic::Ordering::Release);
        self.engine.set_ui_visible(false);
        self.cfg.save();
        self.write_state_now();
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        win32_hide_hadup();
    }

    fn show_from_tray(&mut self, ctx: &egui::Context) {
        self.window_visible = true;
        self.window_vis_flag.store(true, std::sync::atomic::Ordering::Release);
        self.engine.set_ui_visible(true);
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    }

    fn apply_cli_command(&mut self, cmd: CliCommand) -> bool {
        let mut need_restart = false;
        let mut changed_params = false;

        if let Some(ref mode_s) = cmd.mode {
            let target = match mode_s.to_lowercase().as_str() {
                "route" => EngineMode::EnhanceRoute,
                "audition" => EngineMode::TestTone,
                _ => EngineMode::LoopbackMonitor,
            };
            if self.cfg.engine_mode() != target {
                self.cfg.set_engine_mode(target);
                need_restart = true;
            }
        }

        if let Some(ref out_match) = cmd.output {
            self.devices = enumerate_devices().unwrap_or_default();
            if let Some(dev) = match_device_by_name(&self.devices.render, out_match) {
                if self.cfg.render_device_id.as_deref() != Some(dev.id.as_str()) {
                    self.cfg.render_device_id = Some(dev.id.clone());
                    need_restart = true;
                }
            }
        }

        if let Some(ref preset_name) = cmd.preset {
            let needle = preset_name.to_lowercase();
            if let Some(preset) = self.presets.iter().find(|p| p.id == needle || p.name.to_lowercase() == needle).cloned() {
                self.params = preset.params;
                self.active_preset_id = preset.id;
                changed_params = true;
            }
        }

        if let Some(pwr) = cmd.power {
            self.params.enabled = pwr;
            changed_params = true;
        }

        if let Some(ref theme_id) = cmd.theme {
            let idx = theme::index_for_id(theme_id);
            self.cfg.theme = theme::THEMES[idx].id.to_string();
            self.dirty = true;
        }
        if cmd.show_themes {
            self.show_theme_popover = true;
            self.show_preset_drawer = false;
            self.show_diag_popover = false;
        }

        if changed_params {
            self.push_params(false);
        }
        need_restart
    }

    fn push_params(&mut self, mark_custom: bool) {
        if mark_custom {
            self.active_preset_id = "custom".into();
        }
        self.atomics.store(&self.params);
        self.curve_dsp.apply_params(self.params.clone());
        self.cfg.active_preset = self.active_preset_id.clone();
        self.cfg.apply_params(&self.params);
        self.dirty = true;
        self.sync_tray_status();
    }

    fn select_preset(&mut self, preset: &Preset) {
        let was_enabled = self.params.enabled;
        self.params = preset.params.clone();
        self.params.enabled = was_enabled;
        self.active_preset_id = preset.id.clone();
        self.push_params(false);
        self.cfg.save();
        self.write_state_now();
    }

    fn restart_engine(&mut self) {
        // Anti-feedback guard: in EnhanceRoute mode, never render into VB-Cable Input!
        if self.cfg.engine_mode() == EngineMode::EnhanceRoute
            && !is_safe_route_output(self.cfg.render_device_id.as_deref(), &self.devices)
        {
            if let Some(safe_out) = pick_safe_render_device(&self.devices, self.cfg.render_device_id.as_deref()) {
                self.cfg.render_device_id = Some(safe_out);
            }
        }
        self.engine.start(EngineConfig {
            mode: self.cfg.engine_mode(),
            capture_device_id: self.cfg.capture_device_id.clone(),
            render_device_id: self.cfg.render_device_id.clone(),
            buffer_ms: self.cfg.buffer_ms,
        });
        self.dirty = true;
    }

    fn write_state_now(&mut self) {
        let tel = self.engine.telemetry();
        let out_name = if !tel.active_output.is_empty() {
            tel.active_output.clone()
        } else {
            self.devices
                .render
                .iter()
                .find(|d| self.cfg.render_device_id.as_deref() == Some(d.id.as_str()))
                .map(|d| d.name.clone())
                .unwrap_or_else(|| "Default Output".into())
        };
        let in_name = self
            .devices
            .capture
            .iter()
            .find(|d| self.cfg.capture_device_id.as_deref() == Some(d.id.as_str()))
            .map(|d| d.name.clone())
            .unwrap_or_else(|| "Default Input".into());
        AppConfig::write_state(&RuntimeState {
            running: tel.running,
            power: self.params.enabled,
            preset: self.active_preset_id.clone(),
            mode: self.cfg.mode.clone(),
            output_device: out_name,
            input_device: in_name,
            sample_rate: tel.sample_rate,
            buffer_ms: tel.buffer_ms,
            dsp_cpu_pct: tel.dsp_cpu_pct,
            underruns: tel.underruns,
            drift_skips: tel.drift_skips,
            recoveries: tel.recoveries,
            active_game: self.active_game.map(|s| s.to_string()),
            loudness_match: self.params.loudness_match,
        });
        self.last_state_write = Instant::now();
    }

    fn maybe_save(&mut self) {
        if self.dirty && self.last_save.elapsed() > Duration::from_millis(650) {
            self.cfg.save();
            self.dirty = false;
            self.last_save = Instant::now();
        }
    }

    fn render_top_bar(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let tel = self.engine.telemetry();
        let top_rect = ui.available_rect_before_wrap();
        let bar_rect = egui::Rect::from_min_size(top_rect.min, Vec2::new(top_rect.width(), 34.0));
        // Register window drag handle FIRST (behind all interactive buttons) so it NEVER steals clicks!
        let drag_resp = ui.interact(bar_rect, egui::Id::new("title_drag_bg"), egui::Sense::drag());
        if drag_resp.drag_started() {
            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
        }

        ui.horizontal(|ui| {
            ui.set_width(ui.available_width());
            // Left: Brand + compact live chip
            if let Some(tex) = &self.logo_tex {
                ui.image((tex.id(), Vec2::splat(30.0)));
            }
            ui.add_space(4.0);
            ui.label(RichText::new("HadUp").size(19.0).strong().color(theme::text_hi()));
            ui.add_space(6.0);
            let chip_txt = format!(
                "{}k · {}ms · {:.1}%{}",
                tel.sample_rate / 1000,
                tel.buffer_ms,
                tel.dsp_cpu_pct,
                if self.active_game.is_some() { " · GAME" } else { "" }
            );
            let chip_btn = egui::Button::new(
                RichText::new(chip_txt).size(10.5).color(if self.show_diag_popover {
                    theme::accent()
                } else if tel.running {
                    theme::text_mid()
                } else {
                    theme::text_low()
                }),
            )
            .fill(if self.show_diag_popover {
                theme::with_alpha(theme::accent(), 24)
            } else {
                Color32::TRANSPARENT
            })
            .stroke(if self.show_diag_popover {
                Stroke::new(1.0_f32, theme::with_alpha(theme::accent(), 120))
            } else {
                Stroke::NONE
            })
            .corner_radius(CornerRadius::same(6));
            if ui.add(chip_btn).on_hover_text("Click for self-diagnostics report").clicked() {
                self.show_diag_popover = !self.show_diag_popover;
                if self.show_diag_popover {
                    self.show_preset_drawer = false;
                    self.show_theme_popover = false;
                }
            }

            // Right: Window controls + Power switch + Presets + Theme swatch
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let close_btn = egui::Button::new(RichText::new("×").size(16.0).color(theme::text_mid()))
                    .fill(Color32::TRANSPARENT)
                    .stroke(Stroke::NONE)
                    .min_size(Vec2::new(28.0, 28.0));
                if ui.add(close_btn).on_hover_text("Hide to system tray").clicked() {
                    self.hide_to_tray(ctx);
                }
                let min_btn = egui::Button::new(RichText::new("—").size(12.0).color(theme::text_mid()))
                    .fill(Color32::TRANSPARENT)
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius::same(8))
                    .min_size(Vec2::new(28.0, 28.0));
                if ui.add(min_btn).on_hover_text("Minimize").clicked() {
                    self.window_vis_flag.store(false, std::sync::atomic::Ordering::Release);
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                }
                ui.add_space(6.0);
                if power_toggle(ui, &mut self.params.enabled) {
                    self.push_params(false);
                    self.cfg.save();
                    self.write_state_now();
                }
                ui.add_space(6.0);
                ui.label(
                    RichText::new(if self.params.enabled { "ACTIVE" } else { "BYPASS" })
                        .size(10.0)
                        .strong()
                        .color(if self.params.enabled { theme::accent() } else { theme::text_low() }),
                );

                // Theme swatch button (uniform 28x28)
                ui.add_space(8.0);
                let (swatch_rect, swatch_resp) =
                    ui.allocate_exact_size(Vec2::new(28.0, 28.0), egui::Sense::click());
                let swatch_fill = if self.show_theme_popover {
                    theme::with_alpha(theme::accent(), 30)
                } else {
                    theme::bg_surface()
                };
                let swatch_stroke = if self.show_theme_popover || swatch_resp.hovered() {
                    theme::accent()
                } else {
                    theme::border()
                };
                let btn_r = theme::corner_btn();
                let sp = ui.painter();
                sp.rect_filled(swatch_rect, btn_r, swatch_fill);
                sp.rect_stroke(
                    swatch_rect,
                    btn_r,
                    if theme::current().card_border_w <= 0.01 && !self.show_theme_popover && !swatch_resp.hovered() {
                        Stroke::NONE
                    } else {
                        Stroke::new(1.0_f32, swatch_stroke)
                    },
                    egui::StrokeKind::Inside,
                );
                let sc = swatch_rect.center();
                sp.circle_filled(sc + Vec2::new(-3.2, -1.0), 4.0, theme::accent());
                sp.circle_filled(sc + Vec2::new(3.2, 1.5), 3.6, theme::accent_violet());
                if swatch_resp
                    .on_hover_text(format!("Theme: {} (click to switch)", theme::current().name))
                    .clicked()
                {
                    self.show_theme_popover = !self.show_theme_popover;
                    if self.show_theme_popover {
                        self.show_preset_drawer = false;
                        self.show_diag_popover = false;
                    }
                }

                // Center-right segmented preset selector pill (builtins + compact '+' drawer button)
                ui.add_space(4.0);
                let plus_btn = egui::Button::new(
                    RichText::new("+")
                        .size(13.5)
                        .strong()
                        .color(if self.show_preset_drawer { theme::accent() } else { theme::text_mid() }),
                )
                .fill(if self.show_preset_drawer {
                    theme::with_alpha(theme::accent(), 28)
                } else {
                    theme::bg_surface()
                })
                .stroke(Stroke::new(
                    1.0_f32,
                    if self.show_preset_drawer { theme::accent() } else { theme::border() },
                ))
                .corner_radius(theme::corner_btn())
                .min_size(Vec2::new(28.0, 28.0));
                if ui.add(plus_btn).on_hover_text("Save, import (.fac / AutoEq .txt), delete, or bind preset").clicked() {
                    self.show_preset_drawer = !self.show_preset_drawer;
                    if self.show_preset_drawer {
                        self.show_theme_popover = false;
                        self.show_diag_popover = false;
                    }
                }
                ui.add_space(4.0);
                egui::Frame::new()
                    .fill(theme::bg_surface())
                    .stroke(theme::card_stroke())
                    .corner_radius(theme::corner_btn())
                    .inner_margin(egui::Margin::same(2))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            let primary: Vec<Preset> = self.presets.iter().take(3).cloned().collect();
                            for preset in primary.iter().rev() {
                                let is_sel = self.active_preset_id == preset.id;
                                let pill_accent = match preset.id.as_str() {
                                    "gaming" => theme::accent_violet(),
                                    "music" => theme::accent_mint(),
                                    _ => theme::accent(),
                                };
                                let fill = if is_sel {
                                    theme::with_alpha(pill_accent, 40)
                                } else {
                                    Color32::TRANSPARENT
                                };
                                let stroke = if is_sel {
                                    Stroke::new(1.0_f32, theme::with_alpha(pill_accent, 145))
                                } else {
                                    Stroke::NONE
                                };
                                let btn = egui::Button::new(
                                    RichText::new(&preset.name)
                                        .size(11.5)
                                        .strong()
                                        .color(if is_sel { theme::text_hi() } else { theme::text_mid() }),
                                )
                                .fill(fill)
                                .stroke(stroke)
                                .corner_radius(CornerRadius::same(6))
                                .min_size(Vec2::new(72.0, 22.0));
                                if ui.add(btn).on_hover_text(&preset.subtitle).clicked() {
                                    self.select_preset(preset);
                                }
                            }
                        });
                    });
            });
        });
    }

    fn render_eq_stage(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;
        // Minimal floating toolbar row right above curve
        ui.horizontal(|ui| {
            ui.set_width(ui.available_width());
            ui.label(
                RichText::new("DRAG NODES  ·  SCROLL Q  ·  RIGHT-CLICK TYPE  ·  DBL-CLICK RESET")
                    .size(9.5)
                    .color(theme::text_low()),
            );
            if self.active_preset_id == "custom" {
                ui.add_space(6.0);
                ui.label(RichText::new("CUSTOM").size(9.5).strong().color(theme::accent()));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                let btn_r = theme::corner_btn();
                let _ = btn_r;
                let flat_btn = egui::Button::new(RichText::new("Flatten").size(10.0).color(theme::text_mid()))
                    .fill(theme::bg_surface())
                    .stroke(theme::card_stroke())
                    .corner_radius(theme::corner_btn())
                    .min_size(Vec2::new(52.0, 22.0));
                if ui.add(flat_btn).clicked() {
                    self.params.eq_gains_db = [0.0; NUM_EQ_BANDS];
                    changed = true;
                }
                let eq_on = self.params.eq_enabled;
                let eq_btn = egui::Button::new(
                    RichText::new(if eq_on { "EQ ON" } else { "EQ OFF" })
                        .size(10.0)
                        .strong()
                        .color(if eq_on { theme::accent() } else { theme::text_low() }),
                )
                .fill(if eq_on { theme::with_alpha(theme::accent(), 26) } else { theme::bg_surface() })
                .stroke(Stroke::new(
                    1.0_f32,
                    if eq_on { theme::with_alpha(theme::accent(), 120) } else { theme::border() },
                ))
                .corner_radius(theme::corner_btn())
                .min_size(Vec2::new(54.0, 22.0));
                if ui.add(eq_btn).clicked() {
                    self.params.eq_enabled = !self.params.eq_enabled;
                    changed = true;
                }
                let lm_on = self.params.loudness_match;
                let lm_db = self.atomics.load_match_gain_db();
                let lm_lbl = if lm_on {
                    format!("A/B {:+.1}dB", lm_db)
                } else {
                    "A/B Match".into()
                };
                let lm_btn = egui::Button::new(
                    RichText::new(lm_lbl)
                        .size(10.0)
                        .strong()
                        .color(if lm_on { theme::accent_mint() } else { theme::text_low() }),
                )
                .fill(if lm_on { theme::with_alpha(theme::accent_mint(), 26) } else { theme::bg_surface() })
                .stroke(Stroke::new(
                    1.0_f32,
                    if lm_on { theme::with_alpha(theme::accent_mint(), 120) } else { theme::border() },
                ))
                .corner_radius(theme::corner_btn())
                .min_size(Vec2::new(66.0, 22.0));
                if ui
                    .add(lm_btn)
                    .on_hover_text("K-weighted loudness-matched A/B reference comparison")
                    .clicked()
                {
                    self.params.loudness_match = !self.params.loudness_match;
                    changed = true;
                }
                ui.add_space(4.0);
                let active_q = self
                    .dragging_node
                    .map(|i| self.params.eq_qs[i])
                    .unwrap_or(self.params.filter_q);
                ui.label(
                    RichText::new(format!("Q {:.2}", active_q))
                        .size(10.0)
                        .color(theme::text_mid()),
                )
                .on_hover_text("Scroll over any EQ node for per-band Q (Shift+Scroll for all bands)");
            });
        });

        let pre_bins = self.pre_spectrum.read();
        let bins = self.spectrum.read();
        changed |= interactive_eq_canvas(
            ui,
            &mut self.params,
            &self.curve_dsp,
            &pre_bins,
            &bins,
            224.0,
            &mut self.dragging_node,
            &mut self.ctx_menu_node,
        );

        if changed {
            self.push_params(true);
        }
    }

    fn render_preset_drawer(&mut self, ctx: &egui::Context) {
        if !self.show_preset_drawer {
            return;
        }
        let cur_out = self.current_output_name();
        let mut close = false;
        let mut select_p: Option<Preset> = None;
        let mut delete_id: Option<String> = None;
        let mut rename_req: Option<(String, String)> = None;

        egui::Area::new(egui::Id::new("preset_drawer"))
            .anchor(egui::Align2::RIGHT_TOP, Vec2::new(-18.0, 54.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(theme::popup_bg())
                    .stroke(Stroke::new(1.0_f32, theme::with_alpha(theme::accent(), 105)))
                    .corner_radius(CornerRadius::same(11))
                    .inner_margin(egui::Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_width(305.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("PRESETS & IMPORT").size(10.5).strong().color(theme::accent()));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.small_button("×").clicked() {
                                    close = true;
                                }
                            });
                        });
                        ui.add_space(6.0);

                        // Save current settings as JSON
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut self.new_preset_name)
                                    .hint_text("New preset name...")
                                    .desired_width(196.0),
                            );
                            if ui.button(RichText::new("Save").size(11.0).strong()).clicked() {
                                let name = self.new_preset_name.trim().to_string();
                                if !name.is_empty() {
                                    let p = Preset {
                                        id: sanitize_preset_filename(&name),
                                        name: name.clone(),
                                        subtitle: "Custom user preset".into(),
                                        params: self.params.clone(),
                                    };
                                    match AppConfig::save_user_preset_to(&AppConfig::presets_dir(), &p) {
                                        Ok(_) => {
                                            self.reload_user_presets();
                                            self.active_preset_id = p.id.clone();
                                            self.new_preset_name.clear();
                                            self.flash_preset_msg(format!("Saved '{name}'"));
                                            self.sync_tray_status();
                                        }
                                        Err(e) => self.flash_preset_msg(format!("Err: {e}")),
                                    }
                                }
                            }
                        });
                        ui.add_space(6.0);

                        // Import .fac / AutoEq .txt / .json & Bind to Current Device
                        ui.horizontal(|ui| {
                            if ui
                                .button(RichText::new("Import .fac / AutoEq .txt").size(10.5))
                                .on_hover_text("Import FxSound .fac v9, AutoEq / Equalizer APO .txt, or JSON")
                                .clicked()
                            {
                                if let Some(path) = open_preset_file_dialog() {
                                    match AppConfig::import_preset_file_to(&AppConfig::presets_dir(), &path) {
                                        Ok(p) => {
                                            self.reload_user_presets();
                                            select_p = Some(p.clone());
                                            self.flash_preset_msg(format!("Imported '{}'", p.name));
                                        }
                                        Err(e) => self.flash_preset_msg(format!("Err: {e}")),
                                    }
                                }
                            }
                            if ui
                                .button(RichText::new("Bind Device").size(10.5))
                                .on_hover_text("Auto-switch to active preset when this output connects")
                                .clicked()
                            {
                                let key = cur_out.to_lowercase();
                                let preset_id = self.active_preset_id.clone();
                                if preset_id != "custom" {
                                    self.cfg.device_profiles.insert(key, preset_id.clone());
                                    self.cfg.save();
                                    self.flash_preset_msg(format!("Bound {} → {preset_id}", truncate(&cur_out, 18)));
                                } else {
                                    self.flash_preset_msg("Save preset first before binding");
                                }
                            }
                        });

                        // Custom presets list
                        let customs: Vec<Preset> = self
                            .presets
                            .iter()
                            .filter(|p| !matches!(p.id.as_str(), "normal" | "gaming" | "music"))
                            .cloned()
                            .collect();
                        if !customs.is_empty() {
                            ui.add_space(8.0);
                            ui.separator();
                            ui.label(RichText::new("Custom Library").size(9.5).color(theme::text_low()));
                            for cp in customs {
                                let is_sel = self.active_preset_id == cp.id;
                                ui.horizontal(|ui| {
                                    if ui
                                        .selectable_label(
                                            is_sel,
                                            RichText::new(truncate(&cp.name, 24))
                                                .size(11.0)
                                                .color(if is_sel { theme::accent() } else { theme::text_hi() }),
                                        )
                                        .on_hover_text(&cp.subtitle)
                                        .clicked()
                                    {
                                        select_p = Some(cp.clone());
                                    }
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if ui.small_button(RichText::new("Del").size(9.5).color(theme::accent_warn())).clicked() {
                                            delete_id = Some(cp.id.clone());
                                        }
                                        let new_n = self.new_preset_name.trim().to_string();
                                        if ui
                                            .add_enabled(
                                                !new_n.is_empty(),
                                                egui::Button::new(RichText::new("Ren").size(9.5).color(theme::text_mid())).small(),
                                            )
                                            .on_hover_text("Rename using the name box above")
                                            .clicked()
                                        {
                                            rename_req = Some((cp.id.clone(), new_n));
                                        }
                                    });
                                });
                            }
                        }

                        // Device auto-profile bindings (GUI picker, no manual JSON editing needed!)
                        let real_devs: Vec<(String, String)> = self
                            .devices
                            .render
                            .iter()
                            .filter(|d| {
                                !d.is_virtual_cable
                                    && !is_virtual_cable_name(&d.name)
                                    && !is_hands_free_name(&d.name)
                            })
                            .map(|d| (d.id.clone(), d.name.clone()))
                            .collect();
                        if !real_devs.is_empty() {
                            ui.add_space(8.0);
                            ui.separator();
                            ui.label(RichText::new("DEVICE AUTO-PROFILES").size(9.2).strong().color(theme::accent()));
                            let preset_opts: Vec<(String, String)> = self
                                .presets
                                .iter()
                                .map(|p| (p.id.clone(), p.name.clone()))
                                .collect();
                            for (_id, dev_name) in real_devs {
                                let dev_key = dev_name.to_lowercase();
                                let cur_match = match_device_profile(&dev_name, &self.cfg.device_profiles);
                                let sel_lbl = cur_match
                                    .as_deref()
                                    .and_then(|pid| preset_opts.iter().find(|(id, _)| id == pid))
                                    .map(|(_, n)| n.as_str())
                                    .unwrap_or("(none)");
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(truncate(&dev_name, 21))
                                            .size(10.0)
                                            .color(theme::text_mid()),
                                    )
                                    .on_hover_text(&dev_name);
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        egui::ComboBox::from_id_salt(("dev_prof", &dev_key))
                                            .width(106.0)
                                            .selected_text(truncate(sel_lbl, 13))
                                            .show_ui(ui, |ui| {
                                                if ui.selectable_label(cur_match.is_none(), "(none)").clicked() {
                                                    self.cfg.device_profiles.retain(|k, _| {
                                                        !dev_key.contains(&k.trim().to_lowercase())
                                                    });
                                                    self.cfg.save();
                                                }
                                                for (pid, pname) in &preset_opts {
                                                    let is_s = cur_match.as_deref() == Some(pid.as_str());
                                                    if ui.selectable_label(is_s, pname).clicked() {
                                                        self.cfg.device_profiles.insert(dev_key.clone(), pid.clone());
                                                        self.cfg.save();
                                                        self.flash_preset_msg(format!("{} → {pname}", truncate(&dev_name, 14)));
                                                    }
                                                }
                                            });
                                    });
                                });
                            }
                        }

                        if let Some((ref msg, ts)) = self.preset_status_msg {
                            if ts.elapsed() < Duration::from_secs(4) {
                                ui.add_space(4.0);
                                ui.label(RichText::new(msg).size(10.0).color(theme::accent_mint()));
                            }
                        }
                    });
            });

        if let Some(p) = select_p {
            self.select_preset(&p);
        }
        if let Some((old_id, new_name)) = rename_req {
            match AppConfig::rename_user_preset_in(&AppConfig::presets_dir(), &old_id, &new_name) {
                Ok(p) => {
                    self.reload_user_presets();
                    if self.active_preset_id == old_id {
                        self.active_preset_id = p.id.clone();
                    }
                    self.new_preset_name.clear();
                    self.flash_preset_msg(format!("Renamed → '{}'", p.name));
                    self.sync_tray_status();
                }
                Err(e) => self.flash_preset_msg(format!("Err: {e}")),
            }
        }
        if let Some(id) = delete_id {
            AppConfig::delete_user_preset_from(&AppConfig::presets_dir(), &id);
            self.reload_user_presets();
            if self.active_preset_id == id {
                self.active_preset_id = "normal".into();
            }
            self.flash_preset_msg("Deleted preset");
        }
        if close || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.show_preset_drawer = false;
        }
    }

    fn render_diag_popover(&mut self, ctx: &egui::Context) {
        if !self.show_diag_popover {
            return;
        }
        let tel = self.engine.telemetry();
        let out_name = self.current_output_name();
        let bound_profile = match_device_profile(&out_name, &self.cfg.device_profiles)
            .unwrap_or_else(|| "none".into());
        let game_str = self.active_game.unwrap_or("none");
        let lm_db = self.atomics.load_match_gain_db();

        let report = format!(
            "HadUp v1.0 Diagnostics\n\
             Status: {}\n\
             Preset: {} (power={})\n\
             Mode: {}\n\
             Device: {} (auto-profile: {})\n\
             Sample Rate: {} Hz | Buffer: {} ms\n\
             DSP CPU: {:.2}% ({:.1} us/block)\n\
             Underruns: {} | Drift Skips: {} | Recoveries: {} (last {} ms)\n\
             Game Watcher: {} | Loudness Match: {} ({:+.2} dB)",
            tel.status,
            self.active_preset_id,
            self.params.enabled,
            self.cfg.mode,
            out_name,
            bound_profile,
            tel.sample_rate,
            tel.buffer_ms,
            tel.dsp_cpu_pct,
            tel.dsp_us_per_block,
            tel.underruns,
            tel.drift_skips,
            tel.recoveries,
            tel.last_recovery_ms,
            game_str,
            self.params.loudness_match,
            lm_db,
        );

        let mut close = false;
        egui::Area::new(egui::Id::new("diag_popover"))
            .fixed_pos(egui::Pos2::new(18.0, 54.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(theme::popup_bg())
                    .stroke(Stroke::new(1.0_f32, theme::with_alpha(theme::accent(), 105)))
                    .corner_radius(CornerRadius::same(11))
                    .inner_margin(egui::Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_width(320.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("SELF-DIAGNOSTICS").size(10.5).strong().color(theme::accent()));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.small_button("×").clicked() {
                                    close = true;
                                }
                            });
                        });
                        ui.add_space(6.0);
                        ui.label(RichText::new(format!("Profile: {}  ·  Game: {}", self.active_preset_id, game_str)).size(10.5).color(theme::text_hi()));
                        ui.label(RichText::new(format!("Output: {} ({bound_profile})", truncate(&out_name, 26))).size(10.5).color(theme::text_mid()));
                        ui.label(
                            RichText::new(format!(
                                "Underruns: {}   Drift Skips: {}   Recoveries: {}",
                                tel.underruns, tel.drift_skips, tel.recoveries
                            ))
                            .size(10.5)
                            .color(if tel.underruns > 0 || tel.recoveries > 0 { theme::accent_warn() } else { theme::accent_mint() }),
                        );
                        ui.label(
                            RichText::new(format!(
                                "DSP: {:.2}% ({:.1} µs)  ·  A/B Match: {:+.1} dB",
                                tel.dsp_cpu_pct, tel.dsp_us_per_block, lm_db
                            ))
                            .size(10.5)
                            .color(theme::text_mid()),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("Hotkeys: Ctrl+Alt+H · 1/2/3 · Up/Down")
                                .size(9.5)
                                .color(theme::text_low()),
                        );
                        ui.add_space(6.0);
                        if ui.button(RichText::new("Copy Report").size(10.5).strong()).clicked() {
                            ctx.copy_text(report);
                            self.flash_preset_msg("Copied diagnostics");
                            close = true;
                        }
                    });
            });

        if close || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.show_diag_popover = false;
        }
    }

    fn render_theme_popover(&mut self, ctx: &egui::Context) {
        if !self.show_theme_popover {
            return;
        }
        let mut close = false;
        let mut picked: Option<&'static str> = None;

        egui::Area::new(egui::Id::new("theme_popover"))
            .anchor(egui::Align2::RIGHT_TOP, Vec2::new(-18.0, 54.0))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(theme::popup_bg())
                    .stroke(Stroke::new(1.0_f32, theme::with_alpha(theme::accent(), 110)))
                    .corner_radius(CornerRadius::same(11))
                    .inner_margin(egui::Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_width(262.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("STUDIO THEMES")
                                    .size(10.5)
                                    .strong()
                                    .color(theme::accent()),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                let close_btn = egui::Button::new(
                                    RichText::new("×").size(12.0).color(theme::text_mid()),
                                )
                                .fill(Color32::TRANSPARENT)
                                .stroke(Stroke::NONE)
                                .min_size(Vec2::new(20.0, 20.0));
                                if ui.add(close_btn).clicked() {
                                    close = true;
                                }
                                let fx_on = self.cfg.live_fx;
                                let fx_btn = egui::Button::new(
                                    RichText::new(if fx_on { "FX ON" } else { "FX OFF" })
                                        .size(9.5)
                                        .strong()
                                        .color(if fx_on { theme::accent_mint() } else { theme::text_low() }),
                                )
                                .fill(if fx_on {
                                    theme::with_alpha(theme::accent_mint(), 26)
                                } else {
                                    theme::bg_elevated()
                                })
                                .stroke(Stroke::new(
                                    1.0_f32,
                                    if fx_on {
                                        theme::with_alpha(theme::accent_mint(), 120)
                                    } else {
                                        theme::border()
                                    },
                                ))
                                .corner_radius(CornerRadius::same(6))
                                .min_size(Vec2::new(48.0, 20.0));
                                if ui
                                    .add(fx_btn)
                                    .on_hover_text("Toggle ambient live theme animations (0 FPS when hidden)")
                                    .clicked()
                                {
                                    self.cfg.live_fx = !self.cfg.live_fx;
                                    theme::set_live_fx_enabled(self.cfg.live_fx);
                                    self.cfg.save();
                                }
                            });
                        });
                        ui.add_space(6.0);

                        ui.spacing_mut().item_spacing.y = 1.0;
                        for (group_idx, group_title, is_live_group) in [
                            (0usize, "STATIC", false),
                            (1usize, "LIVE FX · 30 FPS", true),
                        ] {
                            if group_idx > 0 {
                                ui.add_space(6.0);
                            }
                            ui.label(
                                RichText::new(group_title)
                                    .size(8.8)
                                    .strong()
                                    .color(if is_live_group {
                                        theme::accent_mint()
                                    } else {
                                        theme::text_low()
                                    }),
                            );
                            ui.add_space(2.0);

                            for t in theme::THEMES
                                .iter()
                                .filter(|t| theme::is_live(t) == is_live_group)
                            {
                                let is_active = self.cfg.theme.eq_ignore_ascii_case(t.id)
                                    || (theme::index_for_id(&self.cfg.theme) == 0
                                        && t.id == "obsidian");
                                let (row_rect, row_resp) = ui.allocate_exact_size(
                                    Vec2::new(260.0, 34.0),
                                    egui::Sense::click(),
                                );
                                let fill = if is_active {
                                    theme::with_alpha(t.accent, 34)
                                } else if row_resp.hovered() {
                                    theme::bg_elevated()
                                } else {
                                    Color32::TRANSPARENT
                                };
                                let stroke = if is_active {
                                    Stroke::new(1.0_f32, theme::with_alpha(t.accent, 155))
                                } else if row_resp.hovered() {
                                    Stroke::new(1.0_f32, theme::border())
                                } else {
                                    Stroke::NONE
                                };
                                let p = ui.painter();
                                p.rect_filled(row_rect, CornerRadius::same(8), fill);
                                p.rect_stroke(
                                    row_rect,
                                    CornerRadius::same(8),
                                    stroke,
                                    egui::StrokeKind::Inside,
                                );

                                // 3-dot palette swatch preview
                                let cy = row_rect.center().y;
                                let x0 = row_rect.left() + 14.0;
                                p.circle_filled(egui::Pos2::new(x0, cy), 6.5, t.bg_surface);
                                p.circle_stroke(
                                    egui::Pos2::new(x0, cy),
                                    6.5,
                                    Stroke::new(1.0_f32, t.border),
                                );
                                p.circle_filled(egui::Pos2::new(x0 + 13.0, cy), 5.8, t.accent);
                                p.circle_filled(
                                    egui::Pos2::new(x0 + 25.0, cy),
                                    5.2,
                                    t.accent_violet,
                                );

                                p.text(
                                    egui::Pos2::new(x0 + 40.0, row_rect.top() + 5.0),
                                    egui::Align2::LEFT_TOP,
                                    t.name,
                                    egui::FontId::proportional(11.6),
                                    if is_active {
                                        theme::text_hi()
                                    } else {
                                        theme::text_mid()
                                    },
                                );
                                p.text(
                                    egui::Pos2::new(x0 + 40.0, row_rect.top() + 19.0),
                                    egui::Align2::LEFT_TOP,
                                    t.subtitle,
                                    egui::FontId::proportional(8.8),
                                    theme::text_low(),
                                );
                                if is_active {
                                    p.text(
                                        egui::Pos2::new(row_rect.right() - 10.0, cy),
                                        egui::Align2::RIGHT_CENTER,
                                        "ACTIVE",
                                        egui::FontId::proportional(8.8),
                                        t.accent,
                                    );
                                } else if is_live_group {
                                    p.text(
                                        egui::Pos2::new(row_rect.right() - 10.0, cy),
                                        egui::Align2::RIGHT_CENTER,
                                        "LIVE",
                                        egui::FontId::proportional(8.5),
                                        theme::with_alpha(t.accent_mint, 190),
                                    );
                                }
                                if row_resp.clicked() {
                                    picked = Some(t.id);
                                }
                            }
                        }
                    });
            });

        if let Some(id) = picked {
            self.cfg.theme = id.to_string();
            theme::apply_to_ctx(ctx, id);
            self.cfg.save();
            self.flash_preset_msg(&format!("Theme: {}", theme::current().name));
            close = true;
        }
        if close || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.show_theme_popover = false;
        }
    }

    fn render_knob_deck(&mut self, ui: &mut egui::Ui) {
        let mut changed = false;
        let (_, _, out_l, out_r, gr) = self.atomics.load_meters();
        let active = self.params.enabled;

        let total_w = ui.available_width();
        let inner_w = (total_w - 34.0).max(560.0); // 16px margin*2 + 1px stroke*2

        egui::Frame::new()
            .fill(theme::surface_canvas())
            .stroke(theme::card_stroke())
            .corner_radius(theme::corner_card())
            .inner_margin(egui::Margin::symmetric(16, 14))
            .show(ui, |ui| {
                ui.set_width(inner_w);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    // Exact pixel-symmetric layout: deck_w + div_w + output_w == inner_w
                    let div_w = 24.0;
                    let output_w = 148.0;
                    let deck_w = (inner_w - div_w - output_w).max(380.0);
                    ui.allocate_ui(Vec2::new(deck_w, 108.0), |ui| {
                        ui.columns(5, |cols| {
                            let clarity_txt = format!("{}%", (self.params.clarity * 100.0).round() as i32);
                            changed |= rotary_knob(&mut cols[0], "Clarity", &mut self.params.clarity, 0.0..=1.0, 0.0, &clarity_txt, theme::accent(), 64.0, active);

                            let amb_txt = format!("{}%", (self.params.ambience * 100.0).round() as i32);
                            changed |= rotary_knob(&mut cols[1], "Ambience", &mut self.params.ambience, 0.0..=1.0, 0.0, &amb_txt, lerp_col(theme::accent(), theme::accent_violet(), 0.45), 64.0, active);

                            let sur_txt = format!("{}%", (self.params.surround * 100.0).round() as i32);
                            changed |= rotary_knob(&mut cols[2], "Surround", &mut self.params.surround, 0.0..=1.0, 0.0, &sur_txt, theme::accent_violet(), 64.0, active);

                            let dyn_txt = format!("{}%", (self.params.dynamic_boost * 100.0).round() as i32);
                            changed |= rotary_knob(&mut cols[3], "Dynamic", &mut self.params.dynamic_boost, 0.0..=1.0, 0.0, &dyn_txt, theme::accent_mint(), 64.0, active);

                            let bass_txt = format!("{}%", (self.params.bass_boost * 100.0).round() as i32);
                            changed |= rotary_knob(&mut cols[4], "Bass", &mut self.params.bass_boost, 0.0..=1.0, 0.0, &bass_txt, theme::bass_col(), 64.0, active);
                        });
                    });

                    // Subtle vertical divider
                    let (div, _) = ui.allocate_exact_size(Vec2::new(div_w, 96.0), egui::Sense::hover());
                    ui.painter().line_segment(
                        [egui::Pos2::new(div.center().x, div.top() + 8.0), egui::Pos2::new(div.center().x, div.bottom() - 8.0)],
                        Stroke::new(1.0_f32, theme::border()),
                    );

                    // Output Gain Knob + Slim Stereo Meters
                    ui.allocate_ui(Vec2::new(output_w, 108.0), |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            let gain_txt = format!("{:+.1} dB", self.params.master_gain_db);
                            ui.allocate_ui(Vec2::new(98.0, 108.0), |ui| {
                                changed |= rotary_knob(
                                    ui,
                                    "Output",
                                    &mut self.params.master_gain_db,
                                    -12.0..=12.0,
                                    0.0,
                                    &gain_txt,
                                    theme::text_hi(),
                                    60.0,
                                    active,
                                );
                            });
                            ui.add_space(10.0);
                            ui.vertical(|ui| {
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 5.0;
                                    vertical_meter(ui, out_l, 76.0);
                                    vertical_meter(ui, out_r, 76.0);
                                });
                                ui.add_space(4.0);
                                let lim = gr > 0.02;
                                ui.label(
                                    RichText::new("LIM")
                                        .size(9.0)
                                        .strong()
                                        .color(if lim { theme::accent_warn() } else { theme::text_low() }),
                                );
                            });
                        });
                    });
                });
            });

        if changed {
            self.push_params(true);
        }
    }

    fn render_footer_dock(&mut self, ui: &mut egui::Ui) {
        let mut restart = false;
        let mut param_changed = false;
        let tel = self.engine.telemetry();

        ui.horizontal(|ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().interact_size.y = 26.0;
            ui.spacing_mut().item_spacing.x = 5.0;
            // Mode pills (uniform 26px height)
            let cur = self.cfg.engine_mode();
            for (mode, label, tip) in [
                (EngineMode::EnhanceRoute, "Route", "System-wide: VB-Cable → HadUp DSP → Output"),
                (EngineMode::LoopbackMonitor, "Monitor", "WASAPI Loopback spectrum monitor"),
                (EngineMode::TestTone, "Audition", "Built-in test loop to hear presets instantly"),
            ] {
                let sel = cur == mode;
                let r = ui
                    .add(
                        egui::Button::new(
                            RichText::new(label)
                                .size(11.0)
                                .color(if sel { theme::accent() } else { theme::text_mid() }),
                        )
                        .fill(if sel { theme::with_alpha(theme::accent(), 26) } else { theme::bg_surface() })
                        .stroke(if sel { Stroke::new(1.0_f32, theme::with_alpha(theme::accent(), 115)) } else { theme::card_stroke() })
                        .corner_radius(theme::corner_btn())
                        .min_size(Vec2::new(56.0, 26.0)),
                    )
                    .on_hover_text(tip);
                if r.clicked() && !sel {
                    self.cfg.set_engine_mode(mode);
                    restart = true;
                }
            }

            ui.add_space(6.0);
            let is_route = self.cfg.engine_mode() == EngineMode::EnhanceRoute;
            let combo_space = (ui.available_width() - 184.0).max(160.0);
            let (out_w, in_w) = if is_route {
                let w = ((combo_space - 6.0) * 0.5).clamp(124.0, 224.0);
                (w, w)
            } else {
                (combo_space.clamp(160.0, 320.0), 0.0)
            };
            let out_chars = ((out_w - 30.0) / 6.3).round().max(14.0) as usize;
            let in_chars = ((in_w - 30.0) / 6.3).round().max(12.0) as usize;
            // Output device dropdown
            let selected_out = self
                .devices
                .render
                .iter()
                .find(|d| self.cfg.render_device_id.as_deref() == Some(d.id.as_str()))
                .map(|d| d.name.as_str())
                .unwrap_or("Default Output");
            egui::ComboBox::from_id_salt("out_dev")
                .width(out_w)
                .selected_text(truncate(selected_out, out_chars))
                .show_ui(ui, |ui| {
                    for d in &self.devices.render {
                        if is_route && d.is_virtual_cable {
                            continue; // Never allow routing back into VB-Cable Input (feedback loop)
                        }
                        let sel = self.cfg.render_device_id.as_deref() == Some(d.id.as_str());
                        if ui.selectable_label(sel, &d.name).clicked() {
                            self.cfg.render_device_id = Some(d.id.clone());
                            restart = true;
                        }
                    }
                });

            if is_route {
                let selected_in = self
                    .devices
                    .capture
                    .iter()
                    .find(|d| self.cfg.capture_device_id.as_deref() == Some(d.id.as_str()))
                    .map(|d| d.name.as_str())
                    .unwrap_or("Default Input");
                egui::ComboBox::from_id_salt("in_dev")
                    .width(in_w)
                    .selected_text(truncate(selected_in, in_chars))
                    .show_ui(ui, |ui| {
                        for d in &self.devices.capture {
                            let sel = self.cfg.capture_device_id.as_deref() == Some(d.id.as_str());
                            if ui.selectable_label(sel, &d.name).clicked() {
                                self.cfg.capture_device_id = Some(d.id.clone());
                                restart = true;
                            }
                        }
                    });
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                let scan_btn = egui::Button::new(RichText::new("Scan").size(10.5).color(theme::text_mid()))
                    .fill(theme::bg_surface())
                    .stroke(theme::card_stroke())
                    .corner_radius(theme::corner_btn())
                    .min_size(Vec2::new(48.0, 26.0));
                if ui.add(scan_btn).on_hover_text("Refresh devices").clicked() {
                    self.devices = enumerate_devices().unwrap_or_default();
                }
                let tune_btn = egui::Button::new(
                    RichText::new(if self.show_tuning_bar { "Tune -" } else { "Tune +" })
                        .size(10.5)
                        .color(if self.show_tuning_bar { theme::accent() } else { theme::text_mid() }),
                )
                .fill(if self.show_tuning_bar {
                    theme::with_alpha(theme::accent(), 26)
                } else {
                    theme::bg_surface()
                })
                .stroke(Stroke::new(
                    1.0_f32,
                    if self.show_tuning_bar {
                        theme::with_alpha(theme::accent(), 115)
                    } else {
                        theme::border()
                    },
                ))
                .corner_radius(theme::corner_btn())
                .min_size(Vec2::new(56.0, 26.0));
                if ui.add(tune_btn).clicked() {
                    self.show_tuning_bar = !self.show_tuning_bar;
                }
                egui::ComboBox::from_id_salt("lat_ms")
                    .width(56.0)
                    .selected_text(format!("{}ms", self.cfg.buffer_ms))
                    .show_ui(ui, |ui| {
                        for ms in [10u32, 15, 25, 30, 40, 60] {
                            if ui.selectable_value(&mut self.cfg.buffer_ms, ms, format!("{ms} ms")).clicked() {
                                restart = true;
                            }
                        }
                    });
            });
        });

        if self.show_tuning_bar {
            ui.add_space(4.0);
            egui::Frame::new()
                .fill(theme::bg_surface())
                .stroke(Stroke::new(1.0_f32, theme::border()))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(egui::Margin::symmetric(14, 8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Leveling").size(10.5).color(theme::text_mid()));
                        let mut lvl = self.params.volume_leveling * 100.0;
                        if ui.add(egui::Slider::new(&mut lvl, 0.0..=100.0).suffix("%").fixed_decimals(0)).changed() {
                            self.params.volume_leveling = lvl / 100.0;
                            param_changed = true;
                        }
                        ui.add_space(10.0);
                        ui.label(RichText::new("Crossfeed").size(10.5).color(theme::text_mid()));
                        let mut cf = self.params.crossfeed * 100.0;
                        if ui.add(egui::Slider::new(&mut cf, 0.0..=100.0).suffix("%").fixed_decimals(0)).changed() {
                            self.params.crossfeed = cf / 100.0;
                            param_changed = true;
                        }
                        ui.add_space(10.0);
                        ui.label(RichText::new("Balance").size(10.5).color(theme::text_mid()));
                        param_changed |= ui.add(egui::Slider::new(&mut self.params.balance, -1.0..=1.0).fixed_decimals(2)).changed();
                        ui.add_space(10.0);
                        ui.checkbox(&mut self.cfg.auto_switch_devices, RichText::new("Auto-BT").size(10.0).color(theme::text_mid()))
                            .on_hover_text("Automatically route newly connected Bluetooth/USB headsets through HadUp");
                        ui.checkbox(&mut self.cfg.auto_route_cable, RichText::new("Lock Cable").size(10.0).color(theme::text_mid()))
                            .on_hover_text("Keep CABLE Input as Windows default playback so Bluetooth never bypasses HadUp");
                        ui.checkbox(&mut self.cfg.auto_switch_games, RichText::new("Auto-Game").size(10.0).color(theme::text_mid()));
                    });
                });
        }

        if let Some(err) = &tel.error {
            ui.label(RichText::new(format!("⚠ {err}")).size(10.5).color(theme::accent_warn()));
        }

        if param_changed {
            self.push_params(false);
        }
        if restart {
            self.restart_engine();
        }
    }
}

impl eframe::App for HadUpApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Intercept OS close (Alt+F4, taskbar close) -> hide to system tray unless Quit was clicked
        if ctx.input(|i| i.viewport().close_requested()) && !self.force_quit {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.hide_to_tray(ctx);
        }

        if self.start_minimized && !self.minimized_applied {
            self.minimized_applied = true;
            if self.tray.is_some() {
                self.hide_to_tray(ctx);
            } else {
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            }
        }

        // Drain system tray events
        let tray_actions: Vec<TrayAction> = self
            .tray
            .as_ref()
            .and_then(|t| t.actions.lock().ok().map(|mut q| q.drain(..).collect()))
            .unwrap_or_default();
        for act in tray_actions {
            match act {
                TrayAction::Show => self.show_from_tray(ctx),
                TrayAction::SetPresetId(id) => {
                    if let Some(p) = self.presets.iter().find(|p| p.id == id).cloned() {
                        self.select_preset(&p);
                    }
                }
                TrayAction::TogglePower => {
                    self.params.enabled = !self.params.enabled;
                    self.push_params(false);
                    self.cfg.save();
                    self.write_state_now();
                }
                TrayAction::Quit => {
                    self.force_quit = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }

        // Drain global Win32 hotkey actions (work even in fullscreen games!)
        for hk in self.hotkeys.drain() {
            match hk {
                HotkeyAction::ToggleBypass => {
                    self.params.enabled = !self.params.enabled;
                    self.push_params(false);
                }
                HotkeyAction::PresetNormal => {
                    if let Some(p) = self.presets.iter().find(|p| p.id == "normal").cloned() {
                        self.select_preset(&p);
                    }
                }
                HotkeyAction::PresetGaming => {
                    if let Some(p) = self.presets.iter().find(|p| p.id == "gaming").cloned() {
                        self.select_preset(&p);
                    }
                }
                HotkeyAction::PresetMusic => {
                    if let Some(p) = self.presets.iter().find(|p| p.id == "music").cloned() {
                        self.select_preset(&p);
                    }
                }
                HotkeyAction::OutputUp => {
                    self.params.master_gain_db = (self.params.master_gain_db + 1.0).clamp(-12.0, 12.0);
                    self.push_params(false);
                }
                HotkeyAction::OutputDown => {
                    self.params.master_gain_db = (self.params.master_gain_db - 1.0).clamp(-12.0, 12.0);
                    self.push_params(false);
                }
            }
            self.cfg.save();
            self.write_state_now();
        }

        // Drain background game & audio-device auto-switch events
        for ev in self.watcher.drain() {
            match ev {
                WatchEvent::GameChanged(game_opt) => {
                    self.active_game = game_opt;
                    if let Ok(mut g) = self.active_game_shared.lock() {
                        *g = game_opt;
                    }
                    if self.cfg.auto_switch_games {
                        if game_opt.is_some() {
                            if self.saved_before_game.is_none() {
                                self.saved_before_game = Some((self.active_preset_id.clone(), self.cfg.buffer_ms));
                            }
                            if let Some(p) = self.presets.iter().find(|p| p.id == "gaming").cloned() {
                                self.select_preset(&p);
                            }
                            let safe_ms = query_safe_buffer_ms(self.cfg.render_device_id.as_deref(), 10);
                            if self.cfg.buffer_ms != safe_ms {
                                self.cfg.buffer_ms = safe_ms;
                                self.restart_engine();
                            }
                        } else if let Some((prev_id, prev_ms)) = self.saved_before_game.take() {
                            if let Some(p) = self.presets.iter().find(|p| p.id == prev_id).cloned() {
                                self.select_preset(&p);
                            }
                            if self.cfg.buffer_ms != prev_ms {
                                self.cfg.buffer_ms = prev_ms;
                                self.restart_engine();
                            }
                        }
                        self.cfg.save();
                        self.write_state_now();
                    }
                }
                WatchEvent::RenderRouteSuggested { id, name } => {
                    if self.cfg.auto_switch_devices {
                        self.devices = enumerate_devices().unwrap_or_default();
                        if is_safe_route_output(Some(&id), &self.devices) {
                            let need_restart = self.cfg.render_device_id.as_deref() != Some(id.as_str());
                            if need_restart {
                                self.cfg.render_device_id = Some(id);
                                self.restart_engine();
                                self.flash_preset_msg(format!("Routed → {}", truncate(&name, 22)));
                            }
                            if self.active_game.is_none() {
                                if let Some(target_id) = match_device_profile(&name, &self.cfg.device_profiles) {
                                    if let Some(p) = self.presets.iter().find(|p| p.id == target_id).cloned() {
                                        self.select_preset(&p);
                                    }
                                }
                            }
                            self.cfg.save();
                            self.write_state_now();
                        }
                    }
                }
                WatchEvent::CableDefaultLost { cable_id } => {
                    // When Bluetooth/USB connects, Windows often hijacks Default Playback away from
                    // CABLE Input — bypassing HadUp completely! Re-lock CABLE Input as OS default
                    // so ALL system audio continues flowing: App -> CABLE Input -> HadUp DSP -> BT/Speakers.
                    if self.cfg.engine_mode() == EngineMode::EnhanceRoute && self.cfg.auto_route_cable {
                        if set_default_render_device(&cable_id).is_ok() {
                            self.devices = enumerate_devices().unwrap_or_default();
                        }
                    }
                }
            }
        }

        // Drain IPC commands sent from Desktop icon reopen or gaming .bat (works even while hidden in tray!)
        let pending_cmds: Vec<CliCommand> = self
            .ipc_queue
            .lock()
            .ok()
            .map(|mut q| q.drain(..).collect())
            .unwrap_or_default();
        for cmd in pending_cmds {
            let want_min = cmd.minimized;
            let want_show = cmd.show;
            let restart = self.apply_cli_command(cmd);
            if restart {
                self.restart_engine();
            }
            if want_show {
                self.show_from_tray(ctx);
            } else if want_min {
                self.hide_to_tray(ctx);
            }
            self.cfg.save();
            self.write_state_now();
        }

        if self.last_state_write.elapsed() >= Duration::from_millis(600) {
            self.write_state_now();
        }
        self.maybe_save();

        let is_minimized = ctx.input(|i| i.viewport().minimized.unwrap_or(false));
        let should_render = self.window_visible && !is_minimized;
        self.window_vis_flag.store(should_render, std::sync::atomic::Ordering::Release);
        self.engine.set_ui_visible(should_render);

        // Sync egui Visuals whenever theme changes via IPC/CLI command
        let wanted_theme_idx = theme::index_for_id(&self.cfg.theme);
        if theme::THEMES[wanted_theme_idx].id != theme::current().id {
            theme::apply_to_ctx(ctx, &self.cfg.theme);
        }

        // Only schedule continuous repaints while visible & unminimized! On Windows + glow/AMD OpenGL,
        // request_repaint_after() on a hidden/minimized window spins SwapBuffers at ~96% CPU.
        let live_fx_active = theme::is_live(theme::current()) && self.cfg.live_fx;
        if should_render {
            let interval_ms = if live_fx_active { 33 } else { 16 };
            ctx.request_repaint_after(Duration::from_millis(interval_ms));
        } else {
            return;
        }

        let live_time = ctx.input(|i| i.time);
        let (_, _, out_l, out_r, _) = self.atomics.load_meters();
        let live_energy = (out_l + out_r) * 0.5;

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(theme::bg_base())
                    .stroke(Stroke::new(1.0_f32, theme::border()))
                    .inner_margin(egui::Margin::symmetric(18, 14)),
            )
            .show(ctx, |ui| {
                if live_fx_active {
                    let full_rect = ui.max_rect().expand2(Vec2::new(17.0, 13.0));
                    live_fx::paint_live_backdrop(ctx, ui.painter(), full_rect, live_time, live_energy);
                }
                ui.spacing_mut().item_spacing.y = 11.0;
                self.render_top_bar(ui, ctx);
                self.render_eq_stage(ui);
                self.render_knob_deck(ui);
                self.render_footer_dock(ui);
            });

        self.render_preset_drawer(ctx);
        self.render_diag_popover(ctx);
        self.render_theme_popover(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.ipc_bridge.stop();
        self.cfg.save();
        self.engine.stop();
        AppConfig::write_state(&RuntimeState {
            running: false,
            power: false,
            preset: self.active_preset_id.clone(),
            mode: self.cfg.mode.clone(),
            output_device: "Stopped".into(),
            input_device: "".into(),
            sample_rate: 48_000,
            buffer_ms: self.cfg.buffer_ms,
            dsp_cpu_pct: 0.0,
            underruns: 0,
            drift_skips: 0,
            recoveries: 0,
            active_game: None,
            loudness_match: self.params.loudness_match,
        });
    }
}

fn truncate(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let cut: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        format!("{cut}…")
    }
}

fn print_audio_diagnostics() {
    let devs = enumerate_devices().unwrap_or_default();
    let cable = find_vbcable_render_device(&devs).map(|d| serde_json::json!({
        "id": d.id,
        "name": d.name,
        "is_default": d.is_default,
    }));
    let period = sonic_engine::query_shared_engine_period(None).map(|p| serde_json::json!({
        "sample_rate": p.sample_rate,
        "min_frames": p.min_frames,
        "default_frames": p.default_frames,
        "max_frames": p.max_frames,
        "fundamental_frames": p.fundamental_frames,
        "min_ms": p.min_ms(),
        "default_ms": p.default_ms(),
    }));
    let render: Vec<_> = devs.render.iter().map(|d| serde_json::json!({
        "id": d.id,
        "name": d.name,
        "is_default": d.is_default,
        "is_virtual_cable": d.is_virtual_cable,
        "is_hands_free": is_hands_free_name(&d.name),
        "is_bt_stereo": is_bluetooth_or_headset_name(&d.name),
    })).collect();
    let out = serde_json::json!({
        "version": env!("CARGO_PKG_VERSION"),
        "vbcable_input": cable,
        "shared_engine_period": period,
        "render_devices": render,
        "capture_count": devs.capture.len(),
    });
    if let Ok(s) = serde_json::to_string_pretty(&out) {
        println!("{s}");
    }
}

fn main() -> eframe::Result<()> {
    if std::env::args().any(|a| a == "--diagnose") {
        print_audio_diagnostics();
        return Ok(());
    }
    let (mut cli, has_flags) = parse_cli();

    // Real OS-level single-instance mutex (never fooled by stale state.json after force-kill!)
    let _instance_mutex = match acquire_single_instance_mutex() {
        Some(h) => h,
        None => {
            // Another live HadUp instance owns the mutex -> forward command instead of duplicating!
            if !has_flags {
                cli.show = true;
            }
            AppConfig::write_command(&cli);
            win32_wake_ui();
            return Ok(());
        }
    };

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("HadUp")
        .with_decorations(false)
        .with_inner_size([860.0, 560.0])
        .with_min_inner_size([780.0, 535.0])
        .with_visible(!cli.minimized);
    if let Some(icon) = load_app_icon() {
        viewport = viewport.with_icon(icon);
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "HadUp",
        options,
        Box::new(move |cc| Ok(Box::new(HadUpApp::new(cc, cli)))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::UserPresetFile;
    use crate::watcher::match_watched_game;
    use sonic_dsp::FilterKind;

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("hadup_test_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn device_auto_profile_matching_and_emoji() {
        let cfg = AppConfig::default();
        assert_eq!(match_device_profile("Headphones (AirPods Pro)", &cfg.device_profiles).as_deref(), Some("gaming"));
        assert_eq!(match_device_profile("Speakers (Realtek(R) Audio)", &cfg.device_profiles).as_deref(), Some("normal"));
        assert_eq!(match_device_profile("JBL Go 3 Stereo 🎵", &cfg.device_profiles).as_deref(), Some("music"));
        assert!(match_device_profile("Unknown USB DAC", &cfg.device_profiles).is_none());
    }

    #[test]
    fn device_profile_longest_match_wins() {
        let mut profiles = std::collections::BTreeMap::new();
        profiles.insert("airpods".into(), "music".into());
        profiles.insert("airpods pro".into(), "gaming".into());
        assert_eq!(match_device_profile("Headphones (AirPods Pro)", &profiles).as_deref(), Some("gaming"));
    }

    #[test]
    fn watched_game_matching_case_insensitive() {
        assert_eq!(match_watched_game(&["explorer.exe".into(), "rustclient.exe".into()]), Some("RustClient.exe"));
        assert_eq!(match_watched_game(&["BLOODSTRIKE.EXE".into()]), Some("BloodStrike.exe"));
        assert_eq!(match_watched_game(&["ROB RUN.exe".into()]), Some("ROB RUN.exe"));
        assert_eq!(match_watched_game(&["chrome.exe".into(), "discord.exe".into()]), None);
    }

    #[test]
    fn ipc_output_guard_blocks_virtual_cable_feedback_loop() {
        let devs = DeviceList {
            render: vec![
                sonic_engine::AudioDeviceInfo {
                    id: "cab".into(),
                    name: "CABLE Input (VB-Audio Virtual Cable)".into(),
                    is_default: true,
                    is_virtual_cable: true,
                },
                sonic_engine::AudioDeviceInfo {
                    id: "spk".into(),
                    name: "Speakers (Realtek(R) Audio)".into(),
                    is_default: false,
                    is_virtual_cable: false,
                },
            ],
            capture: vec![],
        };
        assert_eq!(pick_safe_ipc_output("cable", &devs), None);
        assert_eq!(pick_safe_ipc_output("vb-audio", &devs), None);
        assert_eq!(pick_safe_ipc_output("realtek", &devs).as_deref(), Some("spk"));
    }

    #[test]
    fn hotkey_manager_rapid_create_drop_x10_never_deadlocks() {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for _ in 0..10 {
                let hk = HotkeyManager::start(|| {});
                drop(hk);
            }
            let _ = tx.send(());
        });
        rx.recv_timeout(Duration::from_secs(5))
            .expect("HotkeyManager rapid create/drop deadlocked");
    }

    #[test]
    fn malformed_config_json_recovers_to_default() {
        let cfg = AppConfig::load_from_str("{not valid json!!!");
        assert_eq!(cfg.active_preset, "normal");
        assert!(cfg.enabled);
        assert_eq!(cfg.buffer_ms, 30);
    }

    #[test]
    fn legacy_config_json_loads_with_v1_defaults() {
        let legacy = r#"{
            "active_preset": "gaming",
            "mode": "route",
            "capture_device_id": "cap1",
            "render_device_id": "ren1",
            "buffer_ms": 40,
            "enabled": true,
            "clarity": 0.44,
            "ambience": 0.0,
            "surround": 0.26,
            "dynamic_boost": 0.62,
            "bass_boost": 0.14,
            "eq_enabled": true,
            "eq_gains_db": [-2,-2,1,2,2,3,4,3,1,0],
            "filter_q": 1.0,
            "volume_leveling": 0.15,
            "balance": 0.0,
            "master_gain_db": 0.0
        }"#;
        let cfg = AppConfig::load_from_str(legacy);
        assert_eq!(cfg.active_preset, "gaming");
        assert_eq!(cfg.buffer_ms, 40);
        assert_eq!(cfg.eq_kinds[0], "Peak");
        assert!(cfg.auto_switch_devices);
        assert!(cfg.auto_switch_games);
    }

    #[test]
    fn malformed_command_json_returns_none() {
        assert!(AppConfig::parse_command_str("{corrupt").is_none());
        let ok = AppConfig::parse_command_str(r#"{"preset":"gaming","power":true,"minimized":true}"#).unwrap();
        assert_eq!(ok.preset.as_deref(), Some("gaming"));
        assert_eq!(ok.power, Some(true));
    }

    #[test]
    fn state_json_preserves_bat_contract_schema() {
        let st = RuntimeState {
            running: true,
            power: true,
            preset: "gaming".into(),
            mode: "route".into(),
            output_device: "Headphones (AirPods Pro)".into(),
            input_device: "CABLE Output (VB-Audio Virtual Cable)".into(),
            sample_rate: 48_000,
            buffer_ms: 10,
            dsp_cpu_pct: 0.42,
            underruns: 0,
            drift_skips: 1,
            recoveries: 0,
            active_game: Some("RustClient.exe".into()),
            loudness_match: true,
        };
        let json = serde_json::to_string(&st).unwrap();
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        for key in ["running", "power", "preset", "mode", "output_device", "input_device", "sample_rate", "buffer_ms", "dsp_cpu_pct"] {
            assert!(v.get(key).is_some(), "missing required state.json key '{key}'");
        }
    }

    #[test]
    fn user_preset_json_roundtrip_preserves_filter_kinds() {
        let mut p = builtin_presets()[1].clone();
        p.id = "my_custom".into();
        p.name = "My Custom".into();
        p.params.eq_kinds[0] = FilterKind::HighPass;
        p.params.eq_kinds[9] = FilterKind::HighShelf;
        p.params.crossfeed = 0.35;
        p.params.loudness_match = true;

        let file = UserPresetFile::from_preset(&p);
        let json = serde_json::to_string(&file).unwrap();
        let back: UserPresetFile = serde_json::from_str(&json).unwrap();
        let p2 = back.to_preset();
        assert_eq!(p2.params.eq_kinds[0], FilterKind::HighPass);
        assert_eq!(p2.params.eq_kinds[9], FilterKind::HighShelf);
        assert!((p2.params.crossfeed - 0.35).abs() < 1e-4);
        assert!(p2.params.loudness_match);
    }

    #[test]
    fn user_preset_save_rename_delete_lifecycle() {
        let dir = temp_dir("lifecycle");
        let mut p = builtin_presets()[0].clone();
        p.id = "night_mix".into();
        p.name = "Night Mix".into();
        AppConfig::save_user_preset_to(&dir, &p).unwrap();
        assert_eq!(AppConfig::load_user_presets_from(&dir).len(), 1);

        let renamed = AppConfig::rename_user_preset_in(&dir, "night_mix", "Late Night").unwrap();
        assert_eq!(renamed.name, "Late Night");
        assert_eq!(AppConfig::load_user_presets_from(&dir).len(), 1);

        assert!(AppConfig::delete_user_preset_from(&dir, &renamed.id));
        assert!(AppConfig::load_user_presets_from(&dir).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn user_preset_unicode_emoji_roundtrip() {
        let dir = temp_dir("unicode");
        let mut p = builtin_presets()[2].clone();
        p.name = "🎧 Café العربي".into();
        p.id = sanitize_preset_filename(&p.name);
        AppConfig::save_user_preset_to(&dir, &p).unwrap();
        let loaded = AppConfig::load_user_presets_from(&dir);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].name, "🎧 Café العربي");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn import_backed_up_fac_to_json_if_present() {
        let dir = temp_dir("fac_import");
        let src = AppConfig::presets_dir().join("AirPods Pro FPS.fac");
        if src.exists() {
            let p = AppConfig::import_preset_file_to(&dir, &src).unwrap();
            assert_eq!(p.name, "AirPods Pro FPS");
            assert_eq!(AppConfig::load_user_presets_from(&dir).len(), 1);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sanitize_filename_blocks_path_traversal() {
        let safe = sanitize_preset_filename("../../evil/name.json");
        assert!(!safe.contains('/'));
        assert!(!safe.contains('\\'));
        assert!(!safe.contains(".."));
        let dir = temp_dir("bad_ext");
        let bad = dir.join("nope.exe");
        std::fs::write(&bad, b"mz").unwrap();
        assert!(AppConfig::import_preset_file_to(&dir, &bad).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn themes_have_unique_ids_and_safe_fallback() {
        let mut ids = std::collections::HashSet::new();
        let mut static_count = 0usize;
        let mut live_count = 0usize;
        for t in theme::THEMES.iter() {
            assert!(ids.insert(t.id), "duplicate theme id: {}", t.id);
            for c in [t.grid_major, t.grid_minor] {
                assert!(
                    c.r() <= c.a() && c.g() <= c.a() && c.b() <= c.a(),
                    "invalid premultiplied RGBA on theme {}: {:?}",
                    t.id,
                    c
                );
            }
            if theme::is_live(t) {
                live_count += 1;
            } else {
                static_count += 1;
            }
        }
        assert_eq!(theme::THEMES.len(), 9);
        assert_eq!(static_count, 5);
        assert_eq!(live_count, 4);
        assert_eq!(theme::index_for_id("unknown_theme"), 0);
        assert_eq!(theme::THEMES[theme::index_for_id("CATPPUCCIN")].id, "catppuccin");
        assert_eq!(theme::THEMES[theme::index_for_id("christmas")].live_fx, theme::LiveFxKind::Christmas);
        assert_eq!(theme::THEMES[theme::index_for_id("cyberpunk")].live_fx, theme::LiveFxKind::Cyberpunk);
        assert!(theme::THEMES[theme::index_for_id("frost")].is_light);
    }

    #[test]
    fn config_theme_defaults_and_persists_json() {
        let mut val = serde_json::to_value(AppConfig::default()).unwrap();
        val.as_object_mut().unwrap().remove("theme");
        val.as_object_mut().unwrap().remove("live_fx");
        let legacy: AppConfig = serde_json::from_value(val).unwrap();
        assert_eq!(legacy.theme, "obsidian");
        assert!(legacy.live_fx);
        let mut cfg = legacy;
        cfg.theme = "cyberpunk".into();
        cfg.live_fx = false;
        let json = serde_json::to_string(&cfg).unwrap();
        let parsed: AppConfig = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.theme, "cyberpunk");
        assert!(!parsed.live_fx);
    }
}
