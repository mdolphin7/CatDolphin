//! Bind a preview to the file object and bytes that supplied the model's evidence.
use super::Result;
use same_file::Handle;
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Read, Seek, Write},
    path::Path,
    time::SystemTime,
};

const FILE_LIMIT: u64 = 256 * 1024;

pub(super) struct Snapshot {
    handle: Handle,
    modified: SystemTime,
    pub(super) data: String,
}

impl Snapshot {
    pub(super) fn open(path: &Path) -> Result<Self> {
        if !path.is_file() {
            return Err("expected a regular file".into());
        }
        let mut file = File::open(path)?;
        let before = file.metadata()?;
        if !before.is_file() {
            return Err("expected a regular file".into());
        }
        let mut data = String::new();
        (&mut file).take(FILE_LIMIT + 1).read_to_string(&mut data)?;
        if data.is_empty() || data.len() as u64 > FILE_LIMIT {
            return Err("expected 1 byte to 256 KiB of UTF-8".into());
        }
        let snapshot = Self {
            handle: Handle::from_file(file)?,
            modified: before.modified()?,
            data,
        };
        snapshot.check_version(path)?;
        Ok(snapshot)
    }

    pub(super) fn digest(&self) -> String {
        format!("{:x}", Sha256::digest(self.data.as_bytes()))
    }

    fn check_version(&self, path: &Path) -> Result<()> {
        let metadata = self.handle.as_file().metadata()?;
        if metadata.len() != self.data.len() as u64
            || metadata.modified()? != self.modified
            || Handle::from_path(path)? != self.handle
        {
            return Err("file changed during proposal".into());
        }
        Ok(())
    }

    // Consume the snapshot so dropping the handle releases the lock even on errors.
    // Writers that ignore advisory locks may still race with stdout.
    pub(super) fn publish(mut self, path: &Path, bytes: &[u8], mut out: impl Write) -> Result<()> {
        self.handle.as_file().try_lock_shared()?;
        self.check_version(path)?;
        let mut current = Vec::with_capacity(self.data.len());
        let file = self.handle.as_file_mut();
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
        let snapshot = Snapshot::open(&path).unwrap();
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
        let snapshot = Snapshot::open(&path).unwrap();
        fs::write(&path, "new").unwrap();
        OpenOptions::new()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(snapshot.modified)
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
        let snapshot = Snapshot::open(&path).unwrap();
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
        Snapshot::open(&path)
            .unwrap()
            .publish(&path, b"test", &probe)
            .unwrap();
        probe.0.try_lock().unwrap();
    }
}
