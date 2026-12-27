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

/// Selects a safe real render device (never a virtual cable; prefers non-Hands-Free stereo).
pub fn pick_safe_render_device(devs: &DeviceList, preferred_id: Option<&str>) -> Option<String> {
    if is_safe_route_output(preferred_id, devs) {
        return preferred_id.map(|s| s.to_string());
    }
    // Prefer Windows default if it is a real stereo output
    if let Some(d) = devs
        .render
        .iter()
        .find(|d| d.is_default && !d.is_virtual_cable && !is_virtual_cable_name(&d.name) && !is_hands_free_name(&d.name))
    {
        return Some(d.id.clone());
    }
    if let Some(d) = devs
        .render
        .iter()
        .find(|d| !d.is_virtual_cable && !is_virtual_cable_name(&d.name) && !is_hands_free_name(&d.name))
    {
        return Some(d.id.clone());
    }
    devs.render
        .iter()
        .find(|d| !d.is_virtual_cable && !is_virtual_cable_name(&d.name))
        .map(|d| d.id.clone())
}

/// Finds the primary 2ch VB-Audio Virtual Cable render endpoint (`CABLE Input`), strictly
/// avoiding `CABLE In 16ch` which often sorts earlier in Windows MMDevices order.
pub fn find_vbcable_render_device(devs: &DeviceList) -> Option<&AudioDeviceInfo> {
    if let Some(exact) = devs.render.iter().find(|d| {
        let low = d.name.to_lowercase();
        low.contains("cable input") && !low.contains("16ch")
    }) {
        return Some(exact);
    }
    devs.render.iter().find(|d| {
        let low = d.name.to_lowercase();
        low.contains("vb-audio") && low.contains("cable") && !low.contains("16ch")
    })
}

/// Returns true for low-bandwidth mono Bluetooth HFP / Hands-Free telephony endpoints that
/// should never be chosen automatically over stereo A2DP `Headphones`.
pub fn is_hands_free_name(name: &str) -> bool {
    let low = name.to_lowercase();
    ["hands-free", "ag audio", " hfp"]
        .iter()
        .any(|k| low.contains(k))
}

/// Heuristic identifying stereo Bluetooth / wireless / headphone endpoints that should be
/// auto-routed immediately upon connection (excluding mono Hands-Free telephony endpoints).
pub fn is_bluetooth_or_headset_name(name: &str) -> bool {
    if is_hands_free_name(name) {
        return false;
    }
    let low = name.to_lowercase();
    [
        "airpods",
        "bluetooth",
        "headphones",
        "headset",
        "earbuds",
        "buds",
        "jbl",
        "sony",
        "bose",
        "beats",
        "sennheiser",
        "jabra",
        "stereo)",
    ]
    .iter()
    .any(|k| low.contains(k))
}

/// Pure, unit-testable hot-plug routing selector for `EnhanceRoute` mode.
/// - If one or more new real stereo render devices appeared, returns the best new one
///   (preferring stereo Bluetooth/headset devices, never `Hands-Free` mono HFP).
/// - If the currently routed device disappeared, returns a safe fallback real stereo device.
/// - Returns `None` when no routing change is needed.
pub fn choose_auto_route_target(
    prev_real_ids: &std::collections::HashSet<String>,
    devs: &DeviceList,
    current_render_id: Option<&str>,
) -> Option<AudioDeviceInfo> {
    let new_real: Vec<&AudioDeviceInfo> = devs
        .render
        .iter()
        .filter(|d| {
            !d.is_virtual_cable
                && !is_virtual_cable_name(&d.name)
                && !is_hands_free_name(&d.name)
                && !prev_real_ids.contains(&d.id)
        })
        .collect();

    if !new_real.is_empty() {
        // Prefer stereo Bluetooth/headset devices when multiple endpoints appear together.
        if let Some(bt) = new_real.iter().find(|d| is_bluetooth_or_headset_name(&d.name)) {
            return Some((*bt).clone());
        }
        return Some(new_real[0].clone());
    }

    // Current device unplugged/disabled -> fall back cleanly to another real stereo output.
    if let Some(cur) = current_render_id.filter(|s| !s.is_empty()) {
        if !is_safe_route_output(Some(cur), devs) {
            if let Some(fb_id) = pick_safe_render_device(devs, None) {
                return devs.render.iter().find(|d| d.id == fb_id).cloned();
            }
        }
    }
    None
}

/// Sets the Windows default playback device for all three audio roles (`eConsole`, `eMultimedia`,
/// `eCommunications`) via the standard `IPolicyConfig::SetDefaultEndpoint` COM interface (no admin needed).
#[cfg(windows)]
pub fn set_default_render_device(device_id: &str) -> Result<(), String> {
    use windows::core::{GUID, HRESULT, IUnknown_Vtbl, PCWSTR};
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED};

    // {F8679F50-850A-41CF-9C72-430F290290C8}
    const IID_IPOLICY_CONFIG: GUID = GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);
    // {870AF99C-171D-4F9E-AF0D-E63DF40C2BC9}
    const CLSID_POLICY_CONFIG_CLIENT: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

    #[repr(C)]
    struct IPolicyConfigVtbl {
        base: IUnknown_Vtbl,
        _get_mix_format: usize,
        _get_device_format: usize,
        _reset_device_format: usize,
        _set_device_format: usize,
        _get_processing_period: usize,
        _set_processing_period: usize,
        _get_share_mode: usize,
        _set_share_mode: usize,
        _get_property_value: usize,
        _set_property_value: usize,
        // Slot 13: SetDefaultEndpoint(PCWSTR wszDeviceId, ERole eRole) -> HRESULT
        set_default_endpoint:
            unsafe extern "system" fn(this: *mut core::ffi::c_void, wsz_device_id: PCWSTR, e_role: u32) -> HRESULT,
    }

    #[repr(C)]
    struct IPolicyConfigRaw {
        vtbl: *const IPolicyConfigVtbl,
    }

    let wide: Vec<u16> = device_id.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let unk: windows::core::IUnknown =
            CoCreateInstance(&CLSID_POLICY_CONFIG_CLIENT, None, CLSCTX_ALL)
                .map_err(|e| format!("CPolicyConfigClient: {e}"))?;
        let mut raw_ptr: *mut core::ffi::c_void = core::ptr::null_mut();
        let hr = (windows::core::Interface::vtable(&unk).QueryInterface)(
            windows::core::Interface::as_raw(&unk),
            &IID_IPOLICY_CONFIG,
            &mut raw_ptr,
        );
        if hr.is_err() || raw_ptr.is_null() {
            return Err(format!("QueryInterface(IPolicyConfig) failed: {hr:?}"));
        }
        let cfg = raw_ptr as *mut IPolicyConfigRaw;
        let vtbl = (*cfg).vtbl;
        let mut last_err: Option<HRESULT> = None;
        for role in 0u32..=2u32 {
            let res = ((*vtbl).set_default_endpoint)(raw_ptr, PCWSTR(wide.as_ptr()), role);
            if res.is_err() {
                last_err = Some(res);
            }
        }
        ((*vtbl).base.Release)(raw_ptr);
        if let Some(e) = last_err {
            return Err(format!("SetDefaultEndpoint failed: {e:?}"));
        }
        Ok(())
    }
}

#[cfg(not(windows))]
pub fn set_default_render_device(_device_id: &str) -> Result<(), String> {
    Err("IPolicyConfig is Windows-only".into())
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
