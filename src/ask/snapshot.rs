//! Bind a preview to the file object and bytes that supplied the model's evidence.
use super::Result;
#[cfg(not(unix))]
use same_file::Handle;
use sha2::{Digest, Sha256};
use std::{
    fs::{File, Metadata},
    io::{Read, Seek, Write},
    path::Path,
};

const FILE_LIMIT: u64 = 256 * 1024;

pub(super) struct Snapshot {
    file: File,
    before: Metadata,
    pub(super) data: String,
}

impl Snapshot {
    pub(super) fn open(path: &Path, propose: bool) -> Result<Self> {
        if !path.is_file() {
            return Err("expected a regular file".into());
        }
        let mut options = File::options();
        options.read(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            // A FIFO may replace a regular file between the path check and open.
            options.custom_flags(libc::O_NONBLOCK);
        }
        let mut file = options.open(path)?;
        let before = file.metadata()?;
        if !before.is_file() {
            return Err("expected a regular file".into());
        }
        let mut data = String::new();
        (&mut file).take(FILE_LIMIT + 1).read_to_string(&mut data)?;
        if data.is_empty() || data.len() as u64 > FILE_LIMIT {
            return Err("expected 1 byte to 256 KiB of UTF-8".into());
        }
        let snapshot = Self { file, before, data };
        if propose {
            snapshot.check_version(path)?;
        }
        Ok(snapshot)
    }

    pub(super) fn digest(&self) -> String {
        format!("{:x}", Sha256::digest(self.data.as_bytes()))
    }

    fn check_version(&self, path: &Path) -> Result<()> {
        let metadata = path.metadata()?;
        #[cfg(unix)]
        let same = {
            use std::os::unix::fs::MetadataExt;
            metadata.dev() == self.before.dev() && metadata.ino() == self.before.ino()
        };
        #[cfg(not(unix))]
        let same = metadata.is_file()
            && Handle::from_path(path)? == Handle::from_file(self.file.try_clone()?)?;
        if !same
            || !metadata.is_file()
            || metadata.len() != self.data.len() as u64
            || self.before.len() != metadata.len()
            || metadata.modified()? != self.before.modified()?
        {
            return Err("file changed during proposal".into());
        }
        Ok(())
    }

    // Consume the snapshot so dropping the handle releases the lock even on errors.
    // Writers that ignore advisory locks may still race with stdout.
    pub(super) fn publish(mut self, path: &Path, bytes: &[u8], mut out: impl Write) -> Result<()> {
        self.file.try_lock_shared()?;
        self.check_version(path)?;
        let mut current = Vec::with_capacity(self.data.len());
        let file = &mut self.file;
        file.rewind()?;
        file.take(FILE_LIMIT + 1).read_to_end(&mut current)?;
        if current != self.data.as_bytes() {
            return Err("file changed during proposal".into());
        }
        self.check_version(path)?;
        out.write_all(bytes)?;
        out.flush()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{self, OpenOptions};

    #[test]
    fn replacing_path_with_same_bytes_invalidates_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("source");
        fs::write(&path, "original").unwrap();
        let snapshot = Snapshot::open(&path, true).unwrap();
        fs::rename(&path, dir.path().join("old")).unwrap();
        fs::write(&path, "original").unwrap();
        let mut out = Vec::new();
        assert!(snapshot.publish(&path, b"proposal", &mut out).is_err());
        assert!(out.is_empty());
    }

    #[test]
    fn equal_size_edit_with_restored_timestamp_is_detected() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("source");
        fs::write(&path, "old").unwrap();
        let snapshot = Snapshot::open(&path, true).unwrap();
        fs::write(&path, "new").unwrap();
        OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(snapshot.before.modified().unwrap())
            .unwrap();
        let mut out = Vec::new();
        assert!(snapshot.publish(&path, b"proposal", &mut out).is_err());
        assert!(out.is_empty());
    }

    #[test]
    fn refuses_contended_file_without_emitting_output() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("source");
        fs::write(&path, "old").unwrap();
        let snapshot = Snapshot::open(&path, true).unwrap();
        let writer = OpenOptions::new().write(true).open(&path).unwrap();
        writer.try_lock().unwrap();
        let mut out = Vec::new();
        assert!(snapshot.publish(&path, b"proposal", &mut out).is_err());
        assert!(out.is_empty());
    }

    #[test]
    fn cooperative_writer_is_excluded_through_flush() {
        struct Probe(File);
        impl Write for &Probe {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                assert!(matches!(
                    self.0.try_lock(),
                    Err(std::fs::TryLockError::WouldBlock)
                ));
                Ok(buf.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                assert!(matches!(
                    self.0.try_lock(),
                    Err(std::fs::TryLockError::WouldBlock)
                ));
                Ok(())
            }
        }
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("source");
        std::fs::write(&path, "before").unwrap();
        let probe = Probe(File::options().write(true).open(&path).unwrap());
        Snapshot::open(&path, true)
            .unwrap()
            .publish(&path, b"test", &probe)
            .unwrap();
        probe.0.try_lock().unwrap();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn ordinary_ask_allows_virtual_files_without_declared_size() {
        let path = Path::new("/proc/version");
        let snapshot = Snapshot::open(path, false).unwrap();
        assert!(!snapshot.data.is_empty());
        assert!(Snapshot::open(path, true).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn fifo_substitution_never_waits_for_a_writer() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("source");
        fs::write(&path, "source").unwrap();
        let snapshot = Snapshot::open(&path, true).unwrap();
        fs::remove_file(&path).unwrap();
        assert!(
            std::process::Command::new("mkfifo")
                .arg(&path)
                .status()
                .unwrap()
                .success()
        );
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut out = Vec::new();
            let failed = snapshot.publish(&path, b"preview", &mut out).is_err();
            tx.send((failed, out)).unwrap();
        });
        let result = rx.recv_timeout(std::time::Duration::from_secs(3)).unwrap();
        assert_eq!(result, (true, vec![]));
    }
}
