use wasapi::{get_default_device, DeviceCollection, Direction};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioDeviceInfo {
    pub id: String,
    pub name: String,
    pub is_default: bool,
    pub is_virtual_cable: bool,
}

#[derive(Clone, Debug, Default)]
pub struct DeviceList {
    pub render: Vec<AudioDeviceInfo>,
    pub capture: Vec<AudioDeviceInfo>,
}

pub fn is_virtual_cable_name(name: &str) -> bool {
    let low = name.to_lowercase();
    low.contains("cable")
        || low.contains("fxsound")
        || low.contains("virtual")
        || low.contains("vb-audio")
        || low.contains("voicemeeter")
}

/// Unicode/emoji-safe case-insensitive substring matcher for audio devices.
pub fn match_device_by_name<'a>(devices: &'a [AudioDeviceInfo], needle: &str) -> Option<&'a AudioDeviceInfo> {
    let n = needle.trim().to_lowercase();
    if n.is_empty() {
        return None;
    }
    devices.iter().find(|d| d.name.to_lowercase().contains(&n))
}

/// Anti-feedback guard: returns true iff `render_id` points to a real (non-virtual-cable) render device.
pub fn is_safe_route_output(render_id: Option<&str>, devs: &DeviceList) -> bool {
    let Some(id) = render_id.filter(|s| !s.is_empty()) else {
        return false;
    };
    devs.render
        .iter()
        .find(|d| d.id == id)
        .map(|d| !d.is_virtual_cable && !is_virtual_cable_name(&d.name))
        .unwrap_or(false)
}

/// Selects a safe real render device (never a virtual cable) preferring `preferred_id` if safe.
pub fn pick_safe_render_device(devs: &DeviceList, preferred_id: Option<&str>) -> Option<String> {
    if is_safe_route_output(preferred_id, devs) {
        return preferred_id.map(|s| s.to_string());
    }
    // Prefer Windows default if it is a real physical output
    if let Some(d) = devs.render.iter().find(|d| d.is_default && !d.is_virtual_cable && !is_virtual_cable_name(&d.name)) {
        return Some(d.id.clone());
    }
    devs.render
        .iter()
        .find(|d| !d.is_virtual_cable && !is_virtual_cable_name(&d.name))
        .map(|d| d.id.clone())
}

pub fn enumerate_devices() -> Result<DeviceList, String> {
    let _ = wasapi::initialize_mta();

    let default_render_id = get_default_device(&Direction::Render)
        .ok()
        .and_then(|d| d.get_id().ok());
    let default_capture_id = get_default_device(&Direction::Capture)
        .ok()
        .and_then(|d| d.get_id().ok());

    let mut render = Vec::new();
    if let Ok(col) = DeviceCollection::new(&Direction::Render) {
        if let Ok(count) = col.get_nbr_devices() {
            for i in 0..count {
                if let Ok(dev) = col.get_device_at_index(i) {
                    let id = dev.get_id().unwrap_or_default();
                    let name = dev.get_friendlyname().unwrap_or_else(|_| format!("Output {i}"));
                    render.push(AudioDeviceInfo {
                        is_default: default_render_id.as_deref() == Some(id.as_str()),
                        is_virtual_cable: is_virtual_cable_name(&name),
                        id,
                        name,
                    });
                }
            }
        }
    }

    let mut capture = Vec::new();
    if let Ok(col) = DeviceCollection::new(&Direction::Capture) {
        if let Ok(count) = col.get_nbr_devices() {
            for i in 0..count {
                if let Ok(dev) = col.get_device_at_index(i) {
                    let id = dev.get_id().unwrap_or_default();
                    let name = dev.get_friendlyname().unwrap_or_else(|_| format!("Input {i}"));
                    capture.push(AudioDeviceInfo {
                        is_default: default_capture_id.as_deref() == Some(id.as_str()),
                        is_virtual_cable: is_virtual_cable_name(&name),
                        id,
                        name,
                    });
                }
            }
        }
    }

    Ok(DeviceList { render, capture })
}

/// Event-driven Windows Core Audio endpoint notification watcher (`IMMNotificationClient`).
/// Fires `on_change` immediately on hot-plug, unplug, state change, or default-device switch
/// with zero idle COM polling.
#[cfg(windows)]
pub struct DeviceEventWatcher {
    enumerator: windows::Win32::Media::Audio::IMMDeviceEnumerator,
    client: windows::Win32::Media::Audio::IMMNotificationClient,
}

#[cfg(windows)]
unsafe impl Send for DeviceEventWatcher {}

#[cfg(windows)]
impl DeviceEventWatcher {
    pub fn register<F>(on_change: F) -> Result<Self, String>
    where
        F: Fn() + Send + Sync + 'static,
    {
        use std::sync::Arc;
        use windows::core::{implement, Result as WinResult, PCWSTR};
        use windows::Win32::Foundation::PROPERTYKEY;
        use windows::Win32::Media::Audio::{
            eRender, EDataFlow, ERole, IMMDeviceEnumerator, IMMNotificationClient,
            IMMNotificationClient_Impl, MMDeviceEnumerator, DEVICE_STATE,
        };
        use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED};

        #[implement(IMMNotificationClient)]
        struct ClientImpl {
            cb: Arc<dyn Fn() + Send + Sync>,
        }

        impl IMMNotificationClient_Impl for ClientImpl_Impl {
            fn OnDeviceStateChanged(&self, _id: &PCWSTR, _state: DEVICE_STATE) -> WinResult<()> {
                (self.cb)();
                Ok(())
            }
            fn OnDeviceAdded(&self, _id: &PCWSTR) -> WinResult<()> {
                (self.cb)();
                Ok(())
            }
            fn OnDeviceRemoved(&self, _id: &PCWSTR) -> WinResult<()> {
                (self.cb)();
                Ok(())
            }
            fn OnDefaultDeviceChanged(&self, flow: EDataFlow, _role: ERole, _id: &PCWSTR) -> WinResult<()> {
                if flow == eRender {
                    (self.cb)();
                }
                Ok(())
            }
            fn OnPropertyValueChanged(&self, _id: &PCWSTR, _key: &PROPERTYKEY) -> WinResult<()> {
                Ok(())
            }
        }

        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                    .map_err(|e| format!("MMDeviceEnumerator: {e}"))?;
            let client: IMMNotificationClient = ClientImpl {
                cb: Arc::new(on_change),
            }
            .into();
            enumerator
                .RegisterEndpointNotificationCallback(&client)
                .map_err(|e| format!("RegisterEndpointNotificationCallback: {e}"))?;
            Ok(Self { enumerator, client })
        }
    }
}

#[cfg(windows)]
impl Drop for DeviceEventWatcher {
    fn drop(&mut self) {
        unsafe {
            let _ = self.enumerator.UnregisterEndpointNotificationCallback(&self.client);
        }
    }
}

#[cfg(not(windows))]
pub struct DeviceEventWatcher;

#[cfg(not(windows))]
impl DeviceEventWatcher {
    pub fn register<F>(_on_change: F) -> Result<Self, String>
    where
        F: Fn() + Send + Sync + 'static,
    {
        Err("IMMNotificationClient is Windows-only".into())
    }
}
