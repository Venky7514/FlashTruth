//! One local, replaceable snapshot. Imports and unsuccessful attempts never replace it.
use super::*;
use std::{fs, path::Path, thread::JoinHandle};

pub(super) struct Store {
    tx: Option<Sender<Option<Report>>>,
    thread: Option<JoinHandle<()>>,
}

fn load(path: &Path) -> Result<Option<Report>> {
    if !path.try_exists()? {
        return Ok(None);
    }
    let report = Report::read(path)?;
    if report.results.is_empty() || report.results.iter().any(|r| r.samples.is_empty()) {
        return Err(Error::Invalid(
            "No completed measurements in snapshot".into(),
        ));
    }
    Ok(Some(report))
}

fn write(path: &Path, report: Option<&Report>) -> Result<()> {
    if let Some(r) = report {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        reports::export(r, path)
    } else {
        match fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }
}

impl Store {
    pub(super) fn start(path: PathBuf, tx: Sender<Message>, ctx: egui::Context) -> Self {
        let (send, recv) = mpsc::channel::<Option<Report>>();
        let thread = std::thread::spawn(move || {
            match load(&path) {
                Ok(Some(r)) => {
                    let _ = tx.send(Message::Restored(Box::new(r)));
                }
                Ok(None) => {}
                Err(e) => {
                    let _ = tx.send(Message::CacheError(format!(
                        "Could not restore last run · {e}"
                    )));
                }
            }
            ctx.request_repaint();
            for report in recv {
                if let Err(e) = write(&path, report.as_ref()) {
                    let action = if report.is_some() { "save" } else { "clear" };
                    let _ = tx.send(Message::CacheError(format!(
                        "Could not {action} the local snapshot · {e}"
                    )));
                    ctx.request_repaint();
                } else if report.is_none() {
                    let _ = tx.send(Message::Cleared);
                    ctx.request_repaint();
                }
            }
        });
        Self {
            tx: Some(send),
            thread: Some(thread),
        }
    }
    pub(super) fn update(&self, report: Option<Report>) -> bool {
        self.tx.as_ref().is_some_and(|tx| tx.send(report).is_ok())
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        self.tx.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ordered_writes_flush_on_exit_and_clear_only_the_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("last.json");
        let other = dir.path().join("manual.json");
        fs::write(&other, "keep").unwrap();
        assert!(load(&path).unwrap().is_none());
        fs::write(&path, "incomplete").unwrap();
        assert!(load(&path).is_err());
        let (tx, rx) = mpsc::channel();
        let store = Store::start(path.clone(), tx, egui::Context::default());
        let mut report = Report::new(hardware::Hardware::default());
        report.hardware.volumes.push(hardware::Volume {
            mount: "private-target".into(),
            ..Default::default()
        });
        report.results.push(super::super::tests::measurement());
        assert!(store.update(Some(report.clone())));
        report.unix_time = 123;
        assert!(store.update(Some(report)));
        drop(store);
        assert!(matches!(rx.recv().unwrap(), Message::CacheError(_)));
        let restored = load(&path).unwrap().unwrap();
        assert_eq!(restored.unix_time, 123);
        assert!(restored.hardware.volumes[0].mount.is_empty());
        assert_eq!(restored.results.len(), 1);
        write(&path, None).unwrap();
        assert!(!path.exists());
        assert_eq!(fs::read_to_string(other).unwrap(), "keep");
    }
}
