//! Audio output devices via Core Audio (MMDevice API) and the undocumented
//! `IPolicyConfig` interface to change the default endpoint.
//!
//! ConsoleDeck tried three different IIDs (one of them was actually the CLSID)
//! with an unsafe vtable fallback. `F8679F50-…` is the IID used by every
//! Windows version since 7, so that's the only one used here.

#![allow(non_snake_case)]

use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::{
    DEVICE_STATE, DEVICE_STATE_ACTIVE, DEVICE_STATEMASK_ALL, ERole, IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eMultimedia,
    eCommunications, eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, STGM_READ,
};
use windows::core::{GUID, HRESULT, IUnknown, IUnknown_Vtbl, Interface, PCWSTR, interface};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioDevice {
    pub id: String,
    pub name: String,
    /// false for unplugged / disabled devices (still known to Windows).
    pub active: bool,
}

#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    // Only the vtable position matters for the methods we never call.
    fn GetMixFormat(&self) -> HRESULT;
    fn GetDeviceFormat(&self) -> HRESULT;
    fn ResetDeviceFormat(&self) -> HRESULT;
    fn SetDeviceFormat(&self) -> HRESULT;
    fn GetProcessingPeriod(&self) -> HRESULT;
    fn SetProcessingPeriod(&self) -> HRESULT;
    fn GetShareMode(&self) -> HRESULT;
    fn SetShareMode(&self) -> HRESULT;
    fn GetPropertyValue(&self) -> HRESULT;
    fn SetPropertyValue(&self) -> HRESULT;
    fn SetDefaultEndpoint(&self, device_id: PCWSTR, role: ERole) -> HRESULT;
    fn SetEndpointVisibility(&self) -> HRESULT;
}

const CLSID_POLICY_CONFIG_CLIENT: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

/// Make sure COM is usable on the calling thread. Harmless if it already is
/// (also when the thread is an STA – then the existing apartment is used).
fn ensure_com() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}

fn enumerator() -> windows::core::Result<IMMDeviceEnumerator> {
    ensure_com();
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}

/// All render endpoints Windows knows about, active ones first.
pub fn output_devices() -> Vec<AudioDevice> {
    let run = || -> windows::core::Result<Vec<AudioDevice>> {
        let en = enumerator()?;
        let mut out = Vec::new();
        unsafe {
            let coll = en.EnumAudioEndpoints(eRender, DEVICE_STATE(DEVICE_STATEMASK_ALL))?;
            for i in 0..coll.GetCount()? {
                let dev = coll.Item(i)?;
                let active = dev.GetState().map(|st| st == DEVICE_STATE_ACTIVE).unwrap_or(false);
                let id_ptr = dev.GetId()?;
                let id = id_ptr.to_string().unwrap_or_default();
                CoTaskMemFree(Some(id_ptr.0 as _));
                let name = dev
                    .OpenPropertyStore(STGM_READ)
                    .and_then(|store| store.GetValue(&PKEY_Device_FriendlyName))
                    .map(|v| v.to_string())
                    .ok()
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| id.clone());
                out.push(AudioDevice { id, name, active });
            }
        }
        out.sort_by_key(|d| (!d.active, d.name.to_lowercase()));
        Ok(out)
    };
    run().unwrap_or_else(|e| {
        log::warn!("Audiogeräte konnten nicht gelesen werden: {e}");
        Vec::new()
    })
}

pub fn default_output_id() -> Option<String> {
    let en = enumerator().ok()?;
    unsafe {
        let dev = en.GetDefaultAudioEndpoint(eRender, eMultimedia).ok()?;
        let id_ptr = dev.GetId().ok()?;
        let id = id_ptr.to_string().ok();
        CoTaskMemFree(Some(id_ptr.0 as _));
        id
    }
}

pub fn set_default_output(device_id: &str) -> Result<(), String> {
    ensure_com();
    let wide: Vec<u16> = device_id.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let unk: IUnknown = CoCreateInstance(&CLSID_POLICY_CONFIG_CLIENT, None, CLSCTX_ALL)
            .map_err(|e| format!("PolicyConfig nicht verfügbar: {e}"))?;
        let policy: IPolicyConfig = unk.cast().map_err(|e| format!("IPolicyConfig: {e}"))?;
        for role in [eConsole, eMultimedia, eCommunications] {
            policy
                .SetDefaultEndpoint(PCWSTR(wide.as_ptr()), role)
                .ok()
                .map_err(|e| format!("Gerät konnte nicht gesetzt werden: {e}"))?;
        }
    }
    Ok(())
}

/// Switches to whichever of the two devices is currently *not* the default.
pub fn toggle_output(a: &str, b: &str) -> Result<(), String> {
    let next = if default_output_id().as_deref() == Some(a) { b } else { a };
    set_default_output(next)
}

