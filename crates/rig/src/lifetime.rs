//! What the rig starts ends with it: SteamVR, the launched app, a fake process. The rig
//! puts itself in a Job Object that kills everything in it when its last handle closes, and
//! holds that handle until it exits, however it exits (a test runner that kills it, a
//! crash). Everything it starts inherits the job, the copy on the hidden desktop included.

use std::ffi::c_void;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows::Win32::System::Threading::GetCurrentProcess;

/// Puts this process in a job that ends it and everything it starts when it exits. Call it
/// once, before starting anything.
pub fn end_all_with_this_process() -> Result<(), String> {
    // SAFETY: plain Win32 calls. The job's handle is kept open on purpose: closing it (at
    // exit, by the system) is what ends the rest.
    unsafe {
        let job = kill_on_close_job()?;
        if let Err(e) = AssignProcessToJobObject(job, GetCurrentProcess()) {
            let _ = CloseHandle(job);
            return Err(format!("job object: {e}"));
        }
    }
    Ok(())
}

/// A job that kills its processes when its last handle closes.
pub(crate) unsafe fn kill_on_close_job() -> Result<HANDLE, String> {
    let job = CreateJobObjectW(None, PCWSTR::null()).map_err(|e| format!("job object: {e}"))?;
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    if let Err(e) = SetInformationJobObject(
        job,
        JobObjectExtendedLimitInformation,
        std::ptr::from_ref(&limits).cast::<c_void>(),
        size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
    ) {
        let _ = CloseHandle(job);
        return Err(format!("job object: {e}"));
    }
    Ok(job)
}
