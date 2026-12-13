//! Keeps SteamVR's windows off the user's screen: the rig runs itself again on a desktop of
//! its own (not the one the user sees), and everything it starts (SteamVR, the compositor's
//! headset window, the status window, the scene app) opens there and inherits it.
//!
//! The copy shares the rig's stdin, stdout and stderr, so whoever drives the rig sees no
//! difference.

use windows::core::{HSTRING, PWSTR};
use windows::Win32::Foundation::{CloseHandle, SetHandleInformation, HANDLE_FLAG_INHERIT};
use windows::Win32::System::Console::{
    GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
};
use windows::Win32::System::StationsAndDesktops::{
    CloseDesktop, CreateDesktopW, DESKTOP_CONTROL_FLAGS,
};
use windows::Win32::System::Threading::{
    CreateProcessW, GetExitCodeProcess, WaitForSingleObject, INFINITE, PROCESS_CREATION_FLAGS,
    PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOW,
};

/// Set in the copy that runs on the hidden desktop.
const INSIDE: &str = "STEAMVR_TEST_RIG_HIDDEN_DESKTOP";
/// The desktop's name (in the user's window station).
const NAME: &str = "steamvr-test-rig";
/// `GENERIC_ALL`.
const ALL: u32 = 0x1000_0000;

/// Whether this process already runs on the rig's hidden desktop.
pub fn inside() -> bool {
    std::env::var_os(INSIDE).is_some()
}

/// Runs this process again, with the same arguments and standard handles, on the hidden
/// desktop, waits for it and returns its exit code.
pub fn run_hidden() -> Result<i32, String> {
    // SAFETY: plain Win32 calls; every handle made here is closed before returning.
    unsafe {
        let desktop = CreateDesktopW(
            &HSTRING::from(NAME),
            None,
            None,
            DESKTOP_CONTROL_FLAGS(0),
            ALL,
            None,
        )
        .map_err(|e| format!("CreateDesktop: {e}"))?;
        let code = spawn_and_wait();
        let _ = CloseDesktop(desktop);
        code
    }
}

unsafe fn spawn_and_wait() -> Result<i32, String> {
    let handles = [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE]
        .map(|h| GetStdHandle(h).unwrap_or_default());
    for h in handles {
        if !h.is_invalid() && !h.0.is_null() {
            let _ = SetHandleInformation(h, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT);
        }
    }
    let mut desktop: Vec<u16> = format!("WinSta0\\{NAME}\0").encode_utf16().collect();
    let startup = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        lpDesktop: PWSTR(desktop.as_mut_ptr()),
        dwFlags: STARTF_USESTDHANDLES,
        hStdInput: handles[0],
        hStdOutput: handles[1],
        hStdError: handles[2],
        ..Default::default()
    };
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    // The command line as this process got it: same arguments, same quoting.
    let mut line: Vec<u16> = windows::Win32::System::Environment::GetCommandLineW()
        .as_wide()
        .iter()
        .copied()
        .chain([0])
        .collect();
    // SAFETY: still one thread; the copy inherits it.
    std::env::set_var(INSIDE, "1");
    let mut info = PROCESS_INFORMATION::default();
    let made = CreateProcessW(
        &HSTRING::from(exe.as_os_str()),
        Some(PWSTR(line.as_mut_ptr())),
        None,
        None,
        true,
        PROCESS_CREATION_FLAGS(0),
        None,
        None,
        &startup,
        &mut info,
    );
    std::env::remove_var(INSIDE);
    made.map_err(|e| format!("CreateProcess: {e}"))?;
    WaitForSingleObject(info.hProcess, INFINITE);
    let mut code = 1u32;
    let _ = GetExitCodeProcess(info.hProcess, &mut code);
    let _ = CloseHandle(info.hThread);
    let _ = CloseHandle(info.hProcess);
    Ok(code as i32)
}
