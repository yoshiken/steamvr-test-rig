//! A D3D11 device on the adapter SteamVR renders with (the scene app draws with it).

use openvr_bindings as vr;
use windows::core::Interface;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
    D3D11_SDK_VERSION,
};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter, IDXGIFactory1};

/// The DXGI adapter index `IVRSystem::GetDXGIOutputInfo` names (−1: the default one).
///
/// # Safety
/// OpenVR must be initialized.
pub(crate) unsafe fn adapter(system: &vr::VR_IVRSystem_FnTable) -> i32 {
    let mut index = -1;
    if let Some(info) = system.GetDXGIOutputInfo {
        info(&mut index);
    }
    index
}

/// A D3D11 device on adapter `index` (the default one when negative).
pub(crate) fn device(index: i32) -> Result<(ID3D11Device, ID3D11DeviceContext), String> {
    // SAFETY: plain DXGI and D3D11 calls; the outputs are checked.
    unsafe {
        let adapter: Option<IDXGIAdapter> = match u32::try_from(index) {
            Ok(i) => {
                let factory: IDXGIFactory1 = CreateDXGIFactory1().map_err(|e| e.to_string())?;
                let adapter = factory.EnumAdapters1(i).map_err(|e| e.to_string())?;
                Some(adapter.cast().map_err(|e| e.to_string())?)
            }
            Err(_) => None,
        };
        let driver = if adapter.is_some() {
            D3D_DRIVER_TYPE_UNKNOWN
        } else {
            D3D_DRIVER_TYPE_HARDWARE
        };
        let (mut device, mut context) = (None, None);
        D3D11CreateDevice(
            adapter.as_ref(),
            driver,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )
        .map_err(|e| format!("D3D11CreateDevice: {e}"))?;
        Ok((
            device.ok_or("no D3D11 device")?,
            context.ok_or("no D3D11 context")?,
        ))
    }
}
