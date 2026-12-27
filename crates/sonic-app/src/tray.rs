use std::sync::{Arc, Mutex};

use eframe::egui;
use tray_icon::{
    menu::{Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem},
    Icon as TrayIconImg, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
};

use crate::win32::win32_wake_ui;
use crate::ICON_PNG;

fn load_tray_icon() -> Option<TrayIconImg> {
    let img = image::load_from_memory(ICON_PNG)
        .ok()?
        .resize(32, 32, image::imageops::FilterType::Lanczos3)
        .to_rgba8();
    let (width, height) = img.dimensions();
    TrayIconImg::from_rgba(img.into_raw(), width, height).ok()
}

#[derive(Clone, Debug)]
pub enum TrayAction {
    Show,
    SetPresetId(String),
    TogglePower,
    Quit,
}

pub struct TrayState {
    icon: TrayIcon,
    power_item: MenuItem,
    id_map: Arc<Mutex<Vec<(MenuId, String)>>>,
    pub actions: Arc<Mutex<Vec<TrayAction>>>,
}

fn build_menu(
    presets: &[(String, String)],
    enabled: bool,
) -> (Menu, MenuItem, MenuId, MenuId, MenuId, Vec<(MenuId, String)>) {
    let menu = Menu::new();
    let show_item = MenuItem::new("Show HadUp", true, None);
    let _ = menu.append(&show_item);
    let _ = menu.append(&PredefinedMenuItem::separator());

    let mut id_map = Vec::with_capacity(presets.len());
    for (id, name) in presets {
        let item = MenuItem::new(format!("Preset: {name}"), true, None);
        id_map.push((item.id().clone(), id.clone()));
        let _ = menu.append(&item);
    }

    let _ = menu.append(&PredefinedMenuItem::separator());
    let power_item = MenuItem::new(
        if enabled { "Bypass Audio" } else { "Enable Audio" },
        true,
        None,
    );
    let _ = menu.append(&power_item);
    let _ = menu.append(&PredefinedMenuItem::separator());
    let quit_item = MenuItem::new("Quit HadUp", true, None);
    let _ = menu.append(&quit_item);

    (
        menu,
        power_item.clone(),
        show_item.id().clone(),
        power_item.id().clone(),
        quit_item.id().clone(),
        id_map,
    )
}

impl TrayState {
    pub fn new(ctx: egui::Context, vis_flag: Arc<std::sync::atomic::AtomicBool>, presets: &[(String, String)], enabled: bool) -> Option<Self> {
        let icon_img = load_tray_icon()?;
        let (menu, power_item, id_show, id_pwr, id_quit, initial_map) = build_menu(presets, enabled);

        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip("HadUp Audio Enhancer")
            .with_icon(icon_img)
            .with_menu_on_left_click(false)
            .build()
            .ok()?;

        let actions: Arc<Mutex<Vec<TrayAction>>> = Arc::new(Mutex::new(Vec::new()));
        let id_map: Arc<Mutex<Vec<(MenuId, String)>>> = Arc::new(Mutex::new(initial_map));
        let fixed_ids = Arc::new(Mutex::new((id_show, id_pwr, id_quit)));

        let actions_m = actions.clone();
        let id_map_m = id_map.clone();
        let fixed_m = fixed_ids.clone();
        let ctx_m = ctx.clone();
        let vis_m = vis_flag.clone();
        MenuEvent::set_event_handler(Some(move |ev: MenuEvent| {
            let (show_id, pwr_id, quit_id) = match fixed_m.lock() {
                Ok(g) => g.clone(),
                Err(_) => return,
            };
            let act = if ev.id == show_id {
                Some(TrayAction::Show)
            } else if ev.id == pwr_id {
                Some(TrayAction::TogglePower)
            } else if ev.id == quit_id {
                Some(TrayAction::Quit)
            } else {
                id_map_m
                    .lock()
                    .ok()
                    .and_then(|m| m.iter().find(|(mid, _)| *mid == ev.id).map(|(_, pid)| TrayAction::SetPresetId(pid.clone())))
            };
            if let Some(a) = act {
                let want_wake = matches!(a, TrayAction::Show | TrayAction::Quit)
                    || vis_m.load(std::sync::atomic::Ordering::Acquire);
                if let Ok(mut q) = actions_m.lock() {
                    q.push(a);
                }
                if want_wake {
                    ctx_m.request_repaint();
                }
                win32_wake_ui();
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
                ctx_t.request_repaint();
                win32_wake_ui();
            }
        }));

        Some(Self {
            icon: tray,
            power_item,
            id_map,
            actions,
        })
    }

    /// Rebuilds the tray menu so every built-in, imported, and custom preset is 1 click away.
    #[allow(dead_code)]
    pub fn rebuild_presets(&mut self, presets: &[(String, String)], enabled: bool) {
        let (menu, power_item, _id_show, _id_pwr, _id_quit, new_map) = build_menu(presets, enabled);
        if let Ok(mut m) = self.id_map.lock() {
            *m = new_map;
        }
        self.power_item = power_item;
        self.icon.set_menu(Some(Box::new(menu)));
    }

    pub fn update_status(&self, preset_name: &str, enabled: bool) {
        let state_lbl = if enabled { "ON" } else { "BYPASS" };
        let _ = self.icon.set_tooltip(Some(format!("HadUp · {preset_name} · {state_lbl}")));
        self.power_item.set_text(if enabled { "Bypass Audio" } else { "Enable Audio" });
    }
}
