use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use sonic_engine::{enumerate_devices, DeviceEventWatcher};

use crate::config::WATCHED_GAMES;

#[derive(Clone, Debug)]
pub enum WatchEvent {
    GameChanged(Option<&'static str>),
    DefaultRenderChanged { id: String, name: String },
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
                let mut last_default_render_id: Option<String> = None;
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

                    // 2. Check active Windows default render device ONLY on IMMNotificationClient callback
                    //    (or every 4s if event registration failed on an unusual environment).
                    fallback_ticks = fallback_ticks.wrapping_add(1);
                    let check_devs = dev_dirty.swap(false, Ordering::AcqRel)
                        || (!has_event_watcher && (fallback_ticks % 2 == 0));
                    if check_devs {
                        if let Ok(devs) = enumerate_devices() {
                            if let Some(def) = devs.render.iter().find(|d| d.is_default && !d.is_virtual_cable) {
                                if last_default_render_id.as_deref() != Some(def.id.as_str()) {
                                    last_default_render_id = Some(def.id.clone());
                                    if let Ok(mut q) = ev_bg.lock() {
                                        q.push(WatchEvent::DefaultRenderChanged {
                                            id: def.id.clone(),
                                            name: def.name.clone(),
                                        });
                                        pushed = true;
                                    }
                                }
                            }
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
