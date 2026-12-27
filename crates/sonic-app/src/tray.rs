use std::sync::{Arc, Mutex};

use eframe::egui;
use tray_icon::{
    menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem},
    Icon as TrayIconImg, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
};

use crate::win32::win32_show_hadup;
use crate::ICON_PNG;

fn load_tray_icon() -> Option<TrayIconImg> {
    let img = image::load_from_memory(ICON_PNG)
        .ok()?
        .resize(32, 32, image::imageops::FilterType::Lanczos3)
        .to_rgba8();
    let (width, height) = img.dimensions();
    TrayIconImg::from_rgba(img.into_raw(), width, height).ok()
}

#[derive(Clone, Copy, Debug)]
pub enum TrayAction {
    Show,
    SetPreset(&'static str),
    TogglePower,
    Quit,
}

pub struct TrayState {
    _icon: TrayIcon,
    power_item: MenuItem,
    pub actions: Arc<Mutex<Vec<TrayAction>>>,
}

impl TrayState {
    pub fn new(ctx: egui::Context) -> Option<Self> {
        let icon_img = load_tray_icon()?;
        let menu = Menu::new();
        let show_item = MenuItem::new("Show HadUp", true, None);
        let sep1 = PredefinedMenuItem::separator();
        let normal_item = MenuItem::new("Preset: Normal", true, None);
        let gaming_item = MenuItem::new("Preset: Gaming", true, None);
        let music_item = MenuItem::new("Preset: Music", true, None);
        let sep2 = PredefinedMenuItem::separator();
        let power_item = MenuItem::new("Bypass Audio", true, None);
        let sep3 = PredefinedMenuItem::separator();
        let quit_item = MenuItem::new("Quit HadUp", true, None);

        let _ = menu.append(&show_item);
        let _ = menu.append(&sep1);
        let _ = menu.append(&normal_item);
        let _ = menu.append(&gaming_item);
        let _ = menu.append(&music_item);
        let _ = menu.append(&sep2);
        let _ = menu.append(&power_item);
        let _ = menu.append(&sep3);
        let _ = menu.append(&quit_item);

        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip("HadUp Audio Enhancer")
            .with_icon(icon_img)
            .with_menu_on_left_click(false)
            .build()
            .ok()?;

        let actions: Arc<Mutex<Vec<TrayAction>>> = Arc::new(Mutex::new(Vec::new()));

        let id_show: MenuId = show_item.id().clone();
        let id_norm: MenuId = normal_item.id().clone();
        let id_game: MenuId = gaming_item.id().clone();
        let id_mus: MenuId = music_item.id().clone();
        let id_pwr: MenuId = power_item.id().clone();
        let id_quit: MenuId = quit_item.id().clone();

        let actions_m = actions.clone();
        let ctx_m = ctx.clone();
        MenuEvent::set_event_handler(Some(move |ev: MenuEvent| {
            let act = if ev.id == id_show {
                Some(TrayAction::Show)
            } else if ev.id == id_norm {
                Some(TrayAction::SetPreset("normal"))
            } else if ev.id == id_game {
                Some(TrayAction::SetPreset("gaming"))
            } else if ev.id == id_mus {
                Some(TrayAction::SetPreset("music"))
            } else if ev.id == id_pwr {
                Some(TrayAction::TogglePower)
            } else if ev.id == id_quit {
                Some(TrayAction::Quit)
            } else {
                None
            };
            if let Some(a) = act {
                if let Ok(mut q) = actions_m.lock() {
                    q.push(a);
                }
                if matches!(a, TrayAction::Show) {
                    win32_show_hadup();
                    ctx_m.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                    ctx_m.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx_m.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                ctx_m.request_repaint();
            }
        }));

        let actions_t = actions.clone();
        let ctx_t = ctx.clone();
        TrayIconEvent::set_event_handler(Some(move |ev: TrayIconEvent| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = ev
            {
                if let Ok(mut q) = actions_t.lock() {
                    q.push(TrayAction::Show);
                }
                win32_show_hadup();
                ctx_t.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                ctx_t.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                ctx_t.send_viewport_cmd(egui::ViewportCommand::Focus);
                ctx_t.request_repaint();
            }
        }));

        Some(Self {
            _icon: tray,
            power_item,
            actions,
        })
    }

    pub fn update_status(&self, preset_name: &str, enabled: bool) {
        let state_lbl = if enabled { "ON" } else { "BYPASS" };
        let _ = self._icon.set_tooltip(Some(format!("HadUp · {preset_name} · {state_lbl}")));
        self.power_item.set_text(if enabled { "Bypass Audio" } else { "Enable Audio" });
    }
}
