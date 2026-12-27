use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use sonic_engine::{
    choose_auto_route_target, enumerate_devices, find_vbcable_render_device, is_hands_free_name,
    is_virtual_cable_name, DeviceEventWatcher,
};

use crate::config::WATCHED_GAMES;

#[derive(Clone, Debug)]
pub enum WatchEvent {
    GameChanged(Option<&'static str>),
    /// A new real physical/Bluetooth/USB device connected (or current device unplugged -> fallback).
    RenderRouteSuggested { id: String, name: String },
    /// Windows switched OS default playback away from VB-Cable Input (e.g., when Bluetooth connected).
    CableDefaultLost { cable_id: String },
}

pub struct SystemWatcher {
    stop: Arc<AtomicBool>,
    events: Arc<Mutex<Vec<WatchEvent>>>,
    handle: Option<JoinHandle<()>>,
}

impl SystemWatcher {
    pub fn start<F>(on_event: F) -> Self
    where
        F: Fn() + Send + 'static,
    {
        let stop = Arc::new(AtomicBool::new(false));
        let events: Arc<Mutex<Vec<WatchEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let stop_bg = stop.clone();
        let ev_bg = events.clone();

        let handle = thread::Builder::new()
            .name("hadup-watcher".into())
            .spawn(move || {
                let mut last_game: Option<&'static str> = None;
                let mut known_real_ids: HashSet<String> = HashSet::new();
                let mut initialized_devs = false;
                let mut last_default_id: Option<String> = None;
                let dev_dirty = Arc::new(AtomicBool::new(true));
                let dev_dirty_cb = dev_dirty.clone();
                let _dev_watcher = DeviceEventWatcher::register(move || {
                    dev_dirty_cb.store(true, Ordering::Release);
                })
                .ok();
                let has_event_watcher = _dev_watcher.is_some();
                let mut fallback_ticks = 0u32;

                while !stop_bg.load(Ordering::Acquire) {
                    let mut pushed = false;

                    // 1. Check watched games (pure Win32 Toolhelp snapshot, ~0% CPU, zero spawns)
                    let active_game = find_running_watched_game();
                    if active_game != last_game {
                        last_game = active_game;
                        if let Ok(mut q) = ev_bg.lock() {
                            q.push(WatchEvent::GameChanged(active_game));
                            pushed = true;
                        }
                    }

                    // 2. Check audio endpoints on IMMNotificationClient event (or 4s fallback if unavailable).
                    //    Detects newly connected Bluetooth/USB headsets even when Windows leaves CABLE Input
                    //    as default, AND detects when Windows hijacks default playback away from CABLE Input!
                    fallback_ticks = fallback_ticks.wrapping_add(1);
                    let check_devs = dev_dirty.swap(false, Ordering::AcqRel)
                        || (!has_event_watcher && (fallback_ticks % 2 == 0));
                    if check_devs {
                        if let Ok(devs) = enumerate_devices() {
                            let cur_real_ids: HashSet<String> = devs
                                .render
                                .iter()
                                .filter(|d| {
                                    !d.is_virtual_cable
                                        && !is_virtual_cable_name(&d.name)
                                        && !is_hands_free_name(&d.name)
                                })
                                .map(|d| d.id.clone())
                                .collect();

                            let cur_def = devs.render.iter().find(|d| d.is_default);
                            let cur_def_id = cur_def.map(|d| d.id.clone());

                            if initialized_devs {
                                // Check for newly connected BT/USB device or unplugged fallback
                                if let Some(target) =
                                    choose_auto_route_target(&known_real_ids, &devs, None)
                                {
                                    if let Ok(mut q) = ev_bg.lock() {
                                        q.push(WatchEvent::RenderRouteSuggested {
                                            id: target.id,
                                            name: target.name,
                                        });
                                        pushed = true;
                                    }
                                } else {
                                    // Also check if a real device disappeared (let UI compare against active render_id)
                                    let removed: Vec<String> =
                                        known_real_ids.difference(&cur_real_ids).cloned().collect();
                                    if !removed.is_empty() {
                                        if let Some(fb) = devs.render.iter().find(|d| {
                                            !d.is_virtual_cable
                                                && !is_virtual_cable_name(&d.name)
                                                && !is_hands_free_name(&d.name)
                                        }) {
                                            if let Ok(mut q) = ev_bg.lock() {
                                                q.push(WatchEvent::RenderRouteSuggested {
                                                    id: fb.id.clone(),
                                                    name: fb.name.clone(),
                                                });
                                                pushed = true;
                                            }
                                        }
                                    }
                                }

                                // If Windows switched OS default playback away from CABLE Input -> flag it!
                                if let Some(cable) = find_vbcable_render_device(&devs) {
                                    if cur_def_id.as_deref() != Some(cable.id.as_str())
                                        && cur_def_id != last_default_id
                                    {
                                        if let Ok(mut q) = ev_bg.lock() {
                                            q.push(WatchEvent::CableDefaultLost {
                                                cable_id: cable.id.clone(),
                                            });
                                            pushed = true;
                                        }
                                    }
                                }
                            } else {
                                initialized_devs = true;
                                // Even on startup, ensure CABLE Input is flagged if OS default is elsewhere
                                if let Some(cable) = find_vbcable_render_device(&devs) {
                                    if cur_def_id.as_deref() != Some(cable.id.as_str()) {
                                        if let Ok(mut q) = ev_bg.lock() {
                                            q.push(WatchEvent::CableDefaultLost {
                                                cable_id: cable.id.clone(),
                                            });
                                            pushed = true;
                                        }
                                    }
                                }
                            }

                            known_real_ids = cur_real_ids;
                            last_default_id = cur_def_id;
                        }
                    }

                    if pushed {
                        on_event();
                    }

                    // Sleep 2s in small slices so shutdown is instant and hot-plug stays responsive.
                    for _ in 0..20 {
                        if stop_bg.load(Ordering::Acquire) || dev_dirty.load(Ordering::Acquire) {
                            break;
                        }
                        thread::sleep(Duration::from_millis(100));
                    }
                }
            })
            .ok();

        Self {
            stop,
            events,
            handle,
        }
    }

    pub fn drain(&self) -> Vec<WatchEvent> {
        self.events
            .lock()
            .map(|mut q| q.drain(..).collect())
            .unwrap_or_default()
    }
}

impl Drop for SystemWatcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

/// Pure matcher over running process image names (case-insensitive).
pub fn match_watched_game(process_names: &[String]) -> Option<&'static str> {
    for &game in WATCHED_GAMES {
        let g_low = game.to_ascii_lowercase();
        if process_names.iter().any(|p| p.trim().to_ascii_lowercase() == g_low) {
            return Some(game);
        }
    }
    None
}

#[cfg(windows)]
pub fn find_running_watched_game() -> Option<&'static str> {
    #[repr(C)]
    struct ProcessEntry32W {
        dw_size: u32,
        cnt_usage: u32,
        th32_process_id: u32,
        th32_default_heap_id: usize,
        th32_module_id: u32,
        cnt_threads: u32,
        th32_parent_process_id: u32,
        pc_pri_class_base: i32,
        dw_flags: u32,
        sz_exe_file: [u16; 260],
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateToolhelp32Snapshot(dw_flags: u32, th32_process_id: u32) -> isize;
        fn Process32FirstW(h_snapshot: isize, lppe: *mut ProcessEntry32W) -> i32;
        fn Process32NextW(h_snapshot: isize, lppe: *mut ProcessEntry32W) -> i32;
        fn CloseHandle(h_object: isize) -> i32;
    }

    const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
    const INVALID_HANDLE_VALUE: isize = -1;

    let mut names = Vec::with_capacity(128);
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE || snap == 0 {
            return None;
        }
        let mut entry = std::mem::zeroed::<ProcessEntry32W>();
        entry.dw_size = std::mem::size_of::<ProcessEntry32W>() as u32;

        if Process32FirstW(snap, &mut entry) != 0 {
            loop {
                let len = entry.sz_exe_file.iter().position(|&c| c == 0).unwrap_or(260);
                names.push(String::from_utf16_lossy(&entry.sz_exe_file[..len]));
                if Process32NextW(snap, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
    }
    match_watched_game(&names)
}

#[cfg(not(windows))]
pub fn find_running_watched_game() -> Option<&'static str> {
    None
}
