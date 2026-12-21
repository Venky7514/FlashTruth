use flashtruth_core::*;
use std::{
    io::{BufRead, BufReader, Write},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver},
    time::{Duration, Instant},
};
static CLEANUP: std::sync::Mutex<Vec<std::thread::JoinHandle<()>>> =
    std::sync::Mutex::new(Vec::new());
/// Called after the event loop closes, so process exit cannot abandon child cleanup.
pub fn finish_cleanup() {
    let handles = CLEANUP
        .lock()
        .map(|mut h| std::mem::take(&mut *h))
        .unwrap_or_default();
    for h in handles {
        let _ = h.join();
    }
}
pub fn entry() -> Result<()> {
    let stdin = std::io::stdin();
    let mut line = String::new();
    stdin.read_line(&mut line)?;
    let job: Job = serde_json::from_str(&line)?;
    let _lease = recovery::OwnedDirectory::worker_lease(&job.directory)?;
    let cancel = Cancellation::default();
    let c = cancel.clone();
    std::thread::spawn(move || {
        let mut line = String::new();
        loop {
            match std::io::stdin().read_line(&mut line) {
                Ok(0) | Err(_) => {
                    c.cancel();
                    break;
                }
                Ok(_) => {
                    if line.trim() == "cancel" {
                        c.cancel();
                        break;
                    }
                    line.clear();
                }
            }
        }
    });
    let mut out = std::io::stdout().lock();
    let mut emit = |event: Event| {
        if serde_json::to_writer(&mut out, &event).is_ok() {
            let _ = writeln!(out);
            let _ = out.flush();
        }
    };
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        flashtruth_engines::Engine.run(&job, &cancel, &mut emit)
    }));
    if cancel.check().is_err() {
        emit(Event::Cancelled);
        return Ok(());
    }
    match result {
        Ok(Ok(r)) => emit(Event::Complete(Box::new(r))),
        Ok(Err(Error::Cancelled)) => emit(Event::Cancelled),
        Ok(Err(Error::Unsupported(reason))) => emit(Event::Skipped(reason)),
        Ok(Err(e)) => emit(Event::Failed(e.to_string())),
        Err(payload) => {
            let reason = payload
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| payload.downcast_ref::<&str>().copied())
                .unwrap_or("Unknown panic");
            emit(Event::Failed(format!(
                "Worker fault: {}",
                reason.chars().take(2000).collect::<String>()
            )));
        }
    }
    Ok(())
}
pub struct Worker {
    #[cfg(windows)]
    job_guard: Option<windows_job::Guard>,
    child: Option<Child>,
    input: Option<ChildStdin>,
    pub rx: Receiver<Event>,
    pub test: Test,
    pub config: Config,
    pub started: Instant,
    pub cancelling: Option<Instant>,
    owned: Option<recovery::OwnedDirectory>,
}
impl Worker {
    #[cfg(test)]
    pub fn test_receiver(test: Test, rx: Receiver<Event>) -> Self {
        Self {
            #[cfg(windows)]
            job_guard: None,
            child: None,
            input: None,
            rx,
            test,
            config: Config::default(),
            started: Instant::now(),
            cancelling: None,
            owned: None,
        }
    }

    pub fn start(mut job: Job, ctx: eframe::egui::Context) -> Result<Self> {
        let base = if job.test.uses_files() {
            job.directory.clone()
        } else {
            std::env::temp_dir()
        };
        let owned = recovery::OwnedDirectory::create(&base, &journal_path()?)?;
        job.directory = owned.path().into();
        let mut command = Command::new(std::env::current_exe()?);
        command
            .arg("--internal-worker")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        let mut child = command.spawn()?;
        #[cfg(windows)]
        let job_guard = Some(windows_job::Guard::new(&mut child)?);
        let (mut input, output) = match (child.stdin.take(), child.stdout.take()) {
            (Some(i), Some(o)) => (i, o),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(Error::Invalid("worker pipes unavailable".into()));
            }
        };
        if let Err(e) = serde_json::to_writer(&mut input, &job)
            .map_err(Error::from)
            .and_then(|_| writeln!(input).map_err(Error::from))
        {
            let _ = child.kill();
            let _ = child.wait();
            return Err(e);
        }
        input.flush()?;
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut terminal = false;
            for line in BufReader::new(output).lines() {
                let event = match line {
                    Ok(s) => match serde_json::from_str::<Event>(&s) {
                        Ok(e) => e,
                        Err(_) => Event::Failed("Invalid worker response".into()),
                    },
                    Err(e) => Event::Failed(e.to_string()),
                };
                terminal |= matches!(
                    event,
                    Event::Complete(_) | Event::Failed(_) | Event::Skipped(_) | Event::Cancelled
                );
                if tx.send(event).is_err() {
                    break;
                }
                ctx.request_repaint();
            }
            if !terminal {
                let _ = tx.send(Event::Failed(
                    "Worker exited without a result (crash or device loss)".into(),
                ));
                ctx.request_repaint();
            }
        });
        Ok(Self {
            #[cfg(windows)]
            job_guard,
            child: Some(child),
            input: Some(input),
            rx,
            test: job.test,
            config: job.config,
            started: Instant::now(),
            cancelling: None,
            owned: Some(owned),
        })
    }
    pub fn cancel(&mut self) {
        if self.cancelling.is_none() {
            if let Some(i) = self.input.as_mut() {
                let _ = writeln!(i, "cancel");
                let _ = i.flush();
            }
            self.cancelling = Some(Instant::now());
        }
    }
    pub fn watchdog(&mut self) {
        let timeout = self.test.estimated_seconds(&self.config) + 120;
        if self.started.elapsed() > Duration::from_secs(timeout) {
            self.cancel();
        }
        if self
            .cancelling
            .is_some_and(|t| t.elapsed() > Duration::from_secs(5))
            && let Some(c) = self.child.as_mut()
        {
            kill_tree(c);
        }
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.input.take();
        let child = self.child.take();
        let owned = self.owned.take();
        #[cfg(windows)]
        let job_guard = self.job_guard.take();
        let handle = std::thread::spawn(move || {
            #[cfg(windows)]
            drop(job_guard);
            if let Some(mut c) = child {
                if !matches!(c.try_wait(), Ok(Some(_))) {
                    kill_tree(&mut c);
                }
                let _ = c.wait();
            }
            if let Some(owned) = owned
                && let Err(error) = owned.close()
            {
                tracing::warn!(%error,"Could not remove owned worker directory");
            }
        });
        if let Ok(mut handles) = CLEANUP.lock() {
            handles.retain(|h| !h.is_finished());
            handles.push(handle);
        }
    }
}

pub fn journal_path() -> Result<std::path::PathBuf> {
    directories::ProjectDirs::from("org", "FlashTruth", "FlashTruth")
        .map(|d| d.data_local_dir().join("recovery"))
        .ok_or_else(|| Error::Safety("recovery journal directory unavailable".into()))
}
fn kill_tree(child: &mut Child) {
    #[cfg(unix)]
    {
        // Worker is the leader of its own process group; helpers inherit it.
        unsafe { libc::kill(-(child.id() as i32), libc::SIGKILL) };
    }
    let _ = child.kill();
}

#[cfg(windows)]
mod windows_job {
    use super::*;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::{
        Foundation::{CloseHandle, HANDLE},
        System::JobObjects::*,
    };
    pub struct Guard(HANDLE);
    // HANDLE ownership is transferred to the cleanup thread; no shared mutation.
    unsafe impl Send for Guard {}
    impl Guard {
        pub fn new(child: &mut Child) -> Result<Self> {
            let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
            if handle.is_null() {
                let _ = child.kill();
                let _ = child.wait();
                return Err(std::io::Error::last_os_error().into());
            }
            let guard = Self(handle);
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            if unsafe {
                SetInformationJobObject(
                    handle,
                    JobObjectExtendedLimitInformation,
                    (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                    std::mem::size_of_val(&info) as u32,
                )
            } == 0
                || unsafe { AssignProcessToJobObject(handle, child.as_raw_handle()) } == 0
            {
                let e = std::io::Error::last_os_error();
                let _ = child.kill();
                let _ = child.wait();
                return Err(e.into());
            }
            Ok(guard)
        }
    }
    impl Drop for Guard {
        fn drop(&mut self) {
            unsafe { CloseHandle(self.0) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn killed_child_cleanup_preserves_sibling() {
        let parent = tempfile::tempdir().unwrap();
        let keep = parent.path().join("user-file");
        std::fs::write(&keep, "keep").unwrap();
        let journal = tempfile::tempdir().unwrap();
        let owned = recovery::OwnedDirectory::create(parent.path(), journal.path()).unwrap();
        let path = owned.path().to_owned();
        std::fs::write(path.join("owned"), "test").unwrap();
        let mut child = Command::new(std::env::current_exe().unwrap())
            .arg("--help")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let _ = child.kill();
        let (_, rx) = mpsc::channel();
        let worker = Worker {
            #[cfg(windows)]
            job_guard: None,
            child: Some(child),
            input: None,
            rx,
            test: Test::SequentialRead,
            config: Config::default(),
            started: Instant::now(),
            cancelling: None,
            owned: Some(owned),
        };
        drop(worker);
        finish_cleanup();
        assert!(!path.exists());
        assert_eq!(std::fs::read_to_string(keep).unwrap(), "keep");
    }
}
