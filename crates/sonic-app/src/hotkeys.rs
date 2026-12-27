use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeyAction {
    ToggleBypass,
    PresetNormal,
    PresetGaming,
    PresetMusic,
    OutputUp,
    OutputDown,
}

pub struct HotkeyManager {
    queue: Arc<Mutex<Vec<HotkeyAction>>>,
    thread_id: Arc<AtomicU32>,
    stop: Arc<AtomicBool>,
    finished: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl HotkeyManager {
    pub fn start<F>(on_action: F) -> Self
    where
        F: Fn() + Send + 'static,
    {
        let queue: Arc<Mutex<Vec<HotkeyAction>>> = Arc::new(Mutex::new(Vec::new()));
        let thread_id = Arc::new(AtomicU32::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let finished = Arc::new(AtomicBool::new(false));
        let q_bg = queue.clone();
        let tid_bg = thread_id.clone();
        let stop_bg = stop.clone();
        let fin_bg = finished.clone();

        let handle = thread::Builder::new()
            .name("hadup-hotkeys".into())
            .spawn(move || {
                #[cfg(windows)]
                run_win32_hotkeys(q_bg, tid_bg, stop_bg, on_action);
                #[cfg(not(windows))]
                {
                    let _ = (q_bg, tid_bg, stop_bg, on_action);
                }
                fin_bg.store(true, Ordering::Release);
            })
            .ok();

        Self {
            queue,
            thread_id,
            stop,
            finished,
            handle,
        }
    }

    pub fn drain(&self) -> Vec<HotkeyAction> {
        self.queue
            .lock()
            .map(|mut q| q.drain(..).collect())
            .unwrap_or_default()
    }
}

impl Drop for HotkeyManager {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        #[cfg(windows)]
        {
            #[link(name = "user32")]
            extern "system" {
                fn PostThreadMessageW(id_thread: u32, msg: u32, wparam: usize, lparam: isize) -> i32;
            }
            const WM_QUIT: u32 = 0x0012;
            let deadline = Instant::now() + Duration::from_secs(2);
            while !self.finished.load(Ordering::Acquire) && Instant::now() < deadline {
                let tid = self.thread_id.load(Ordering::Acquire);
                if tid != 0 {
                    let ok = unsafe { PostThreadMessageW(tid, WM_QUIT, 0, 0) };
                    if ok != 0 {
                        break;
                    }
                }
                thread::sleep(Duration::from_millis(5));
            }
        }
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

#[cfg(windows)]
fn run_win32_hotkeys<F: Fn()>(
    queue: Arc<Mutex<Vec<HotkeyAction>>>,
    thread_id_out: Arc<AtomicU32>,
    stop: Arc<AtomicBool>,
    on_action: F,
) {
    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }
    #[repr(C)]
    struct Msg {
        hwnd: isize,
        message: u32,
        wparam: usize,
        lparam: isize,
        time: u32,
        pt: Point,
        l_private: u32,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetCurrentThreadId() -> u32;
    }
    #[link(name = "user32")]
    extern "system" {
        fn PeekMessageW(msg: *mut Msg, hwnd: isize, min: u32, max: u32, remove: u32) -> i32;
        fn GetMessageW(msg: *mut Msg, hwnd: isize, min: u32, max: u32) -> i32;
        fn RegisterHotKey(hwnd: isize, id: i32, fs_modifiers: u32, vk: u32) -> i32;
        fn UnregisterHotKey(hwnd: isize, id: i32) -> i32;
    }

    const MOD_ALT: u32 = 0x0001;
    const MOD_CONTROL: u32 = 0x0002;
    const MOD_NOREPEAT: u32 = 0x4000;
    const WM_HOTKEY: u32 = 0x0312;
    const PM_NOREMOVE: u32 = 0x0000;

    const ID_BYPASS: i32 = 1;
    const ID_NORMAL: i32 = 2;
    const ID_GAMING: i32 = 3;
    const ID_MUSIC: i32 = 4;
    const ID_UP: i32 = 5;
    const ID_DOWN: i32 = 6;

    const VK_H: u32 = 0x48;
    const VK_1: u32 = 0x31;
    const VK_2: u32 = 0x32;
    const VK_3: u32 = 0x33;
    const VK_UP: u32 = 0x26;
    const VK_DOWN: u32 = 0x28;

    let mods = MOD_CONTROL | MOD_ALT | MOD_NOREPEAT;

    unsafe {
        // Ensure a thread message queue exists before publishing thread ID
        let mut msg = std::mem::zeroed::<Msg>();
        PeekMessageW(&mut msg, 0, 0, 0, PM_NOREMOVE);
        thread_id_out.store(GetCurrentThreadId(), Ordering::Release);
        if stop.load(Ordering::Acquire) {
            return;
        }

        let _ = RegisterHotKey(0, ID_BYPASS, mods, VK_H);
        let _ = RegisterHotKey(0, ID_NORMAL, mods, VK_1);
        let _ = RegisterHotKey(0, ID_GAMING, mods, VK_2);
        let _ = RegisterHotKey(0, ID_MUSIC, mods, VK_3);
        let _ = RegisterHotKey(0, ID_UP, mods, VK_UP);
        let _ = RegisterHotKey(0, ID_DOWN, mods, VK_DOWN);

        while !stop.load(Ordering::Acquire) && GetMessageW(&mut msg, 0, 0, 0) > 0 {
            if msg.message == WM_HOTKEY {
                let action = match msg.wparam as i32 {
                    ID_BYPASS => Some(HotkeyAction::ToggleBypass),
                    ID_NORMAL => Some(HotkeyAction::PresetNormal),
                    ID_GAMING => Some(HotkeyAction::PresetGaming),
                    ID_MUSIC => Some(HotkeyAction::PresetMusic),
                    ID_UP => Some(HotkeyAction::OutputUp),
                    ID_DOWN => Some(HotkeyAction::OutputDown),
                    _ => None,
                };
                if let Some(a) = action {
                    if let Ok(mut q) = queue.lock() {
                        q.push(a);
                    }
                    on_action();
                }
            }
        }

        let _ = UnregisterHotKey(0, ID_BYPASS);
        let _ = UnregisterHotKey(0, ID_NORMAL);
        let _ = UnregisterHotKey(0, ID_GAMING);
        let _ = UnregisterHotKey(0, ID_MUSIC);
        let _ = UnregisterHotKey(0, ID_UP);
        let _ = UnregisterHotKey(0, ID_DOWN);
    }
}
