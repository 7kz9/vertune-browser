use serde_json::Value;
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::mpsc,
    thread,
};

pub fn directory() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("Luma")
}

pub fn runtime_directory(root: &Path, private: bool, safe: bool) -> PathBuf {
    if private {
        root.join("Private")
    } else if safe {
        root.join("SafeMode")
    } else {
        root.to_path_buf()
    }
}

// File locking (Rust 1.89+) releases automatically on exit or a crash. Never
// delete this file: every process must lock the same underlying file.
pub fn lock_normal(dir: &Path) -> io::Result<fs::File> {
    fs::create_dir_all(dir)?;
    let lease = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("session.lock"))?;
    lease.try_lock()?;
    Ok(lease)
}

// Backup rotation must never accept anything the recovery reader would reject.
fn compatible(v: &Value) -> bool {
    v["version"] == 1 && v["tabs"].is_array()
}
fn decode(bytes: &[u8]) -> Option<Value> {
    serde_json::from_slice(bytes).ok().filter(compatible)
}
pub fn read(dir: &Path) -> Value {
    let mut existing = false;
    for file in ["state.json", "previous.json"] {
        match fs::read(dir.join(file)) {
            Ok(bytes) => {
                if let Some(v) = decode(&bytes) {
                    return v;
                }
                existing = true;
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => (),
            Err(_) => existing = true,
        }
    }
    // Boot contract: null means a genuinely new profile. A non-null rejected
    // session triggers the shell's read-only recovery, including on quit.
    if existing { serde_json::json!({"tabs": null}) } else { Value::Null }
}

// Stage on the same volume; a failed write cannot truncate the published file.
fn replace(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    use io::Write;
    let tmp = dir.join(format!("{name}-{}.tmp", std::process::id()));
    let result = (|| {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, dir.join(name))
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}
fn commit(dir: &Path, text: &str) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let dest = dir.join("state.json");
    match fs::read(dest) {
        Ok(old) if decode(&old).is_some() => replace(dir, "previous.json", &old)?,
        Ok(_) => (), // We booted from the backup, or started fresh. Keep that backup.
        Err(e) if e.kind() == io::ErrorKind::NotFound => (),
        Err(e) => return Err(e), // Do not replace a profile we couldn't inspect.
    }
    replace(dir, "state.json", text.as_bytes())
}

// A single writer preserves order. Joining it at shutdown drains queued edits.
pub struct Writer(Option<mpsc::Sender<String>>, Option<thread::JoinHandle<()>>);
impl Writer {
    pub fn start(dir: PathBuf, on_error: impl Fn() + Send + 'static) -> Self {
        let (tx, rx) = mpsc::channel::<String>();
        let task = thread::spawn(move || {
            while let Ok(mut text) = rx.recv() {
                for newer in rx.try_iter() {
                    text = newer
                }
                if commit(&dir, &text).is_err() {
                    on_error()
                }
            }
        });
        Self(Some(tx), Some(task))
    }
    pub fn save(&self, v: &Value) {
        if !compatible(v) {
            return;
        }
        if let Some(tx) = &self.0 {
            let _ = tx.send(v.to_string());
        }
    }
    pub fn finish(&mut self) {
        self.0.take();
        if let Some(t) = self.1.take() {
            let _ = t.join();
        }
    }
}
impl Drop for Writer {
    fn drop(&mut self) {
        self.finish()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fresh_profile_is_distinct_from_unrecoverable_files() {
        let d = std::env::temp_dir().join(format!("vertune-unreadable-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        assert_eq!(read(&d), Value::Null);
        fs::write(d.join("state.json"), r#"{"version":2,"tabs":[]}"#).unwrap();
        fs::write(d.join("previous.json"), "{").unwrap();
        let recovered = read(&d);
        assert!(recovered.is_object() && !compatible(&recovered));
        assert_eq!(fs::read_to_string(d.join("previous.json")).unwrap(), "{");
        fs::remove_dir_all(d).unwrap()
    }
    #[test]
    fn fallback_save_keeps_last_readable_backup() {
        let d = std::env::temp_dir().join(format!("vertune-backup-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let good = r#"{"version":1,"tabs":[],"notes":"keep me"}"#;
        fs::write(d.join("previous.json"), good).unwrap();
        for rejected in [r#"{"version":2,"tabs":[]}"#, r#"{"version":1,"tabs":null}"#, "{"] {
            fs::write(d.join("state.json"), rejected).unwrap();
            assert_eq!(read(&d)["notes"], "keep me");
            commit(&d, r#"{"version":1,"tabs":[],"notes":"new"}"#).unwrap();
            assert_eq!(fs::read_to_string(d.join("previous.json")).unwrap(), good);
            assert_eq!(read(&d)["notes"], "new");
        }
        // A later failure of the new primary must still recover the last good data.
        fs::write(d.join("state.json"), "{").unwrap();
        assert_eq!(read(&d)["notes"], "keep me");
        fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn one_writer_per_profile() {
        let d = std::env::temp_dir().join(format!("vertune-profile-lock-{}", std::process::id()));
        let lease = lock_normal(&d).unwrap();
        let original = r#"{"version":1,"tabs":[],"favorites":[{"url":"https://favorite.test/"}]}"#;
        commit(&d, original).unwrap();
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "profile::tests::blocked_profile_child"])
            .env("VERTUNE_TEST_PROFILE_LOCK_DIR", &d)
            .output()
            .unwrap();
        assert!(child.status.success(), "{child:?}");
        assert!(String::from_utf8_lossy(&child.stdout).contains("1 passed"), "{child:?}");
        assert_eq!(fs::read_to_string(d.join("state.json")).unwrap(), original);
        drop(lease);
        assert!(d.join("session.lock").is_file(), "do not unlink the lease file");
        drop(lock_normal(&d).unwrap());
        fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn blocked_profile_child() {
        let Some(d) = std::env::var_os("VERTUNE_TEST_PROFILE_LOCK_DIR") else { return };
        assert_eq!(lock_normal(Path::new(&d)).unwrap_err().kind(), io::ErrorKind::WouldBlock);
    }
    #[test]
    fn runtime_logs_use_mode_directories() {
        let d = Path::new("temporary-test-profile");
        let file = |private, safe| runtime_directory(d, private, safe).join("startup.log");
        assert_eq!(file(false, false), d.join("startup.log"));
        assert_eq!(file(true, false), d.join("Private").join("startup.log"));
        assert_eq!(file(false, true), d.join("SafeMode").join("startup.log"));
        assert_eq!(file(true, true), file(true, false));
    }
    #[test]
    fn recovery() {
        let d = std::env::temp_dir().join(format!("vertune-test-{}", std::process::id()));
        commit(&d, r#"{"version":1,"tabs":[1]}"#).unwrap();
        commit(&d, r#"{"version":1,"tabs":[2]}"#).unwrap();
        assert_eq!(read(&d)["tabs"][0], 2);
        fs::write(d.join("state.json"), "{").unwrap();
        assert_eq!(read(&d)["tabs"][0], 1);
        fs::remove_dir_all(d).unwrap()
    }
}

#[test]
fn shutdown_flushes_latest_edit() {
    let d = std::env::temp_dir().join(format!("vertune-flush-{}", std::process::id()));
    let mut worker = Writer::start(d.clone(), || panic!("write failed"));
    for i in 0..20 {
        worker.save(&serde_json::json!({"version":1,"tabs":[],"next":i}));
    }
    worker.finish();
    assert_eq!(read(&d)["next"], 19);
    fs::remove_dir_all(d).unwrap()
}
