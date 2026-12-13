//! The app under test, launched by the rig: its own Job Object, so it ends with the rig along
//! with every process it started (a launcher that starts the real program and exits too).

use std::collections::BTreeMap;
use std::ffi::c_void;
use std::fs::File;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use serde_json::{json, Value};
use windows::core::{BOOL, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob,
    JobObjectBasicAccountingInformation, JobObjectBasicProcessIdList,
    JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
    TerminateJobObject, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};

/// A launched app.
pub(crate) struct App {
    child: Child,
    job: HANDLE,
    log: PathBuf,
}

impl App {
    /// Starts `exe` with the rig's environment plus `env`, its output going to `log`.
    pub(crate) fn launch(
        exe: &str,
        args: &[String],
        cwd: Option<&str>,
        env: &BTreeMap<String, String>,
        log: &Path,
    ) -> Result<Self, String> {
        if let Some(dir) = log.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        let out = File::create(log).map_err(|e| format!("{}: {e}", log.display()))?;
        let err = out.try_clone().map_err(|e| e.to_string())?;
        // SAFETY: plain Win32 calls on handles this function owns.
        let job = unsafe { kill_on_close_job()? };
        let mut command = Command::new(exe);
        command
            .args(args)
            .envs(env)
            .stdin(Stdio::null())
            .stdout(out)
            .stderr(err);
        if let Some(cwd) = cwd {
            command.current_dir(cwd);
        }
        let child = match command.spawn() {
            Ok(child) => child,
            Err(e) => {
                // SAFETY: made above, not used after.
                unsafe {
                    let _ = CloseHandle(job);
                }
                return Err(format!("{exe}: {e}"));
            }
        };
        let mut app = Self {
            child,
            job,
            log: log.to_path_buf(),
        };
        // SAFETY: the child's handle is open while `app.child` lives.
        unsafe {
            AssignProcessToJobObject(app.job, HANDLE(app.child.as_raw_handle()))
                .map_err(|e| format!("job object: {e}"))?;
        }
        if let Ok(Some(status)) = app.child.try_wait() {
            return Err(format!(
                "{exe} exited at once ({status}); see {}",
                app.log.display()
            ));
        }
        Ok(app)
    }

    pub(crate) fn pid(&self) -> u32 {
        self.child.id()
    }

    pub(crate) fn log(&self) -> &Path {
        &self.log
    }

    /// Processes still running in its job (it and what it started).
    fn active(&self) -> u32 {
        let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        // SAFETY: `info` is the size passed.
        let ok = unsafe {
            QueryInformationJobObject(
                Some(self.job),
                JobObjectBasicAccountingInformation,
                std::ptr::from_mut(&mut info).cast::<c_void>(),
                size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                None,
            )
        };
        if ok.is_ok() {
            info.ActiveProcesses
        } else {
            0
        }
    }

    /// The ids of the processes running in its job (up to 256).
    fn pids(&self) -> Vec<u32> {
        const MAX: usize = 256;
        // JOBOBJECT_BASIC_PROCESS_ID_LIST: two u32 counts, then the ids as usize.
        let mut buf = [0usize; 1 + MAX];
        // SAFETY: `buf` is the size passed and aligned for the struct.
        let ok = unsafe {
            QueryInformationJobObject(
                Some(self.job),
                JobObjectBasicProcessIdList,
                buf.as_mut_ptr().cast::<c_void>(),
                size_of_val(&buf) as u32,
                None,
            )
        };
        if ok.is_err() {
            return Vec::new();
        }
        // The second count (ids in the list) is the high half on 64-bit Windows.
        let listed = buf[0] >> 32;
        buf[1..=listed.min(MAX)]
            .iter()
            .filter_map(|&p| u32::try_from(p).ok())
            .collect()
    }

    /// `pid`, `running` (it or anything it started), `exit_code` (of the program itself,
    /// once it ended), `processes` (how many run in its job), `pids` (theirs), `log`.
    pub(crate) fn status(&mut self) -> Value {
        let exit = self.child.try_wait().ok().flatten().and_then(|s| s.code());
        let processes = self.active();
        json!({
            "pid": self.pid(),
            "running": processes > 0,
            "processes": processes,
            "pids": self.pids(),
            "exit_code": exit,
            "log": self.log,
        })
    }

    /// Whether process `pid` is in its job.
    pub(crate) fn owns(&self, pid: u32) -> bool {
        // SAFETY: the process handle is closed before returning.
        unsafe {
            let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
                return false;
            };
            let mut inside = BOOL(0);
            let ok = IsProcessInJob(process, Some(self.job), &mut inside).is_ok();
            let _ = CloseHandle(process);
            ok && inside.as_bool()
        }
    }

    /// Ends it and everything it started; the program's exit code.
    pub(crate) fn kill(mut self) -> Option<i32> {
        self.end()
    }

    fn end(&mut self) -> Option<i32> {
        // SAFETY: the job is open while `self` lives.
        unsafe {
            let _ = TerminateJobObject(self.job, 1);
        }
        self.child.wait().ok().and_then(|s| s.code())
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.end();
        // SAFETY: made in `launch`, not used after.
        unsafe {
            let _ = CloseHandle(self.job);
        }
    }
}

unsafe fn kill_on_close_job() -> Result<HANDLE, String> {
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

/// The full path of process `pid`'s program, if it can be read.
pub(crate) fn exe_of(pid: u32) -> Option<String> {
    // SAFETY: the handle is closed before returning; the buffer is the size passed.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(process);
        ok.then(|| String::from_utf16_lossy(&buf[..len as usize]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};
    use windows::Win32::System::Threading::GetExitCodeProcess;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "steamvr-test-rig-app-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn cmd(
        script: &str,
        cwd: Option<&str>,
        env: &[(&str, &str)],
        log: &Path,
    ) -> Result<App, String> {
        let env = env
            .iter()
            .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
            .collect();
        App::launch(
            "cmd.exe",
            &["/d".into(), "/c".into(), script.into()],
            cwd,
            &env,
            log,
        )
    }

    fn until(what: &str, mut f: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !f() {
            assert!(Instant::now() < deadline, "never: {what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn alive(pid: u32) -> bool {
        const STILL_ACTIVE: u32 = 259;
        // SAFETY: the handle is closed before returning.
        unsafe {
            let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
                return false;
            };
            let mut code = 0;
            let ok = GetExitCodeProcess(p, &mut code).is_ok();
            let _ = CloseHandle(p);
            ok && code == STILL_ACTIVE
        }
    }

    /// Waits for it to end by itself (an app that exits at once may be caught in `launch`).
    fn finished(app: Result<App, String>) -> Option<Value> {
        match app {
            Ok(mut app) => {
                until("it ends", || app.status()["running"] == false);
                Some(app.status())
            }
            Err(e) => {
                assert!(e.contains("exited at once"), "{e}");
                None
            }
        }
    }

    #[test]
    fn a_missing_program_is_an_error_naming_it() {
        let dir = temp("missing");
        let e = App::launch(
            "no-such-program-here.exe",
            &[],
            None,
            &BTreeMap::new(),
            &dir.join("log.txt"),
        )
        .err()
        .unwrap();
        assert!(e.contains("no-such-program-here.exe"), "{e}");
    }

    #[test]
    fn it_gets_the_environment_folder_and_log_it_was_given() {
        let dir = temp("env");
        let work = dir.join("work");
        std::fs::create_dir_all(&work).unwrap();
        let log = dir.join("logs").join("app.txt");
        let app = cmd(
            "echo var=%RIG_TEST_VAR% & cd & echo oops 1>&2 & exit 3",
            Some(work.to_str().unwrap()),
            &[("RIG_TEST_VAR", "hello-rig")],
            &log,
        );
        if let Some(status) = finished(app) {
            assert_eq!(status["exit_code"], 3, "{status}");
            assert_eq!(status["processes"], 0, "{status}");
            assert_eq!(status["pids"], json!([]), "{status}");
        }
        let text = std::fs::read_to_string(&log).unwrap();
        assert!(text.contains("var=hello-rig"), "{text}");
        assert!(text.contains(work.to_str().unwrap()), "the folder: {text}");
        assert!(text.contains("oops"), "stderr too: {text}");
    }

    #[test]
    fn it_runs_on_after_its_launcher_exits_and_kill_ends_it_all() {
        let dir = temp("launcher");
        // A launcher that starts the real program and exits.
        let mut app = cmd(
            "start /b ping -n 60 127.0.0.1 >nul",
            None,
            &[],
            &dir.join("log.txt"),
        )
        .unwrap();
        until("the launcher exits", || app.status()["exit_code"] == 0);
        let status = app.status();
        assert_eq!(status["running"], true, "{status}");
        assert_eq!(status["processes"], 1, "{status}");
        let real = status["pids"][0].as_u64().unwrap() as u32;
        assert_ne!(real, app.pid());
        assert!(app.owns(real));
        assert!(alive(real));
        assert_eq!(app.kill(), Some(0), "the launcher's own exit code");
        until("the real program ends", || !alive(real));
    }

    #[test]
    fn dropping_it_ends_its_children_too() {
        let dir = temp("drop");
        let mut app = cmd(
            "start /b ping -n 60 127.0.0.1 >nul & ping -n 60 127.0.0.1 >nul",
            None,
            &[],
            &dir.join("log.txt"),
        )
        .unwrap();
        until("both pings run", || app.status()["processes"] == 3);
        let pids: Vec<u32> = app.pids();
        assert_eq!(pids.len(), 3);
        assert!(pids.contains(&app.pid()));
        assert!(!app.owns(std::process::id()), "not the rig");
        drop(app);
        until("all of them end", || pids.iter().all(|&p| !alive(p)));
    }
}
