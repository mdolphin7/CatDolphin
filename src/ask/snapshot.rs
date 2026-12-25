//! Bind a preview to the file object and bytes that supplied the model's evidence.
use super::Result;
#[cfg(not(unix))]
use same_file::Handle;
use sha2::{Digest, Sha256};
use std::{
    fs::{File, Metadata},
    io::{Read, Seek},
    path::Path,
};

const FILE_LIMIT: u64 = 256 * 1024;

#[derive(Debug, thiserror::Error)]
#[error("stderr aliases the source file")]
pub(crate) struct SourceOnStderr;

#[cfg(unix)]
mod identity {
    use rustix::fs::{FileType, Stat, fstat, stat};
    use std::{fs::File, io, path::Path};

    pub type Id = Stat;
    pub fn path(p: &Path) -> io::Result<Id> {
        Ok(stat(p)?)
    }
    pub fn file(f: &File) -> io::Result<Id> {
        Ok(fstat(f)?)
    }
    pub fn stdout() -> io::Result<Option<Id>> {
        let stat = fstat(io::stdout())?;
        Ok((FileType::from_raw_mode(stat.st_mode) == FileType::RegularFile).then_some(stat))
    }
    pub fn stderr() -> io::Result<Option<Id>> {
        let stat = fstat(io::stderr())?;
        Ok((FileType::from_raw_mode(stat.st_mode) == FileType::RegularFile).then_some(stat))
    }
    pub fn same(a: &Id, b: &Id) -> bool {
        (a.st_dev, a.st_ino) == (b.st_dev, b.st_ino)
    }
}

#[cfg(not(unix))]
mod identity {
    use std::{fs::File, io, path::Path};
    pub type Id = same_file::Handle;
    pub fn path(p: &Path) -> io::Result<Id> {
        Id::from_path(p)
    }
    pub fn file(f: &File) -> io::Result<Id> {
        Id::from_file(f.try_clone()?)
    }
    #[cfg(windows)]
    fn redirected(stream: impl std::os::windows::io::AsHandle) -> io::Result<Option<Id>> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{FILE_TYPE_DISK, GetFileType};
        let handle = stream.as_handle();
        // SAFETY: GetFileType only inspects the borrowed standard handle.
        if unsafe { GetFileType(handle.as_raw_handle()) } != FILE_TYPE_DISK {
            return Ok(None);
        }
        Id::from_file(File::from(handle.try_clone_to_owned()?)).map(Some)
    }
    pub fn stdout() -> io::Result<Option<Id>> {
        #[cfg(windows)]
        {
            redirected(io::stdout())
        }
        #[cfg(not(windows))]
        Id::stdout().map(Some)
    }
    pub fn stderr() -> io::Result<Option<Id>> {
        #[cfg(windows)]
        {
            redirected(io::stderr())
        }
        #[cfg(not(windows))]
        Id::stderr().map(Some)
    }
    pub fn same(a: &Id, b: &Id) -> bool {
        a == b
    }
}

// Clap can return help before parsing --file. Inspect all candidate sources,
// including those after --help, without executing a partially parsed command.
pub(crate) fn help_allowed() -> bool {
    let target = match identity::stdout() {
        Ok(None) => return true,
        Ok(Some(target)) => target,
        Err(_) => return false,
    };
    let mut args = std::env::args_os().skip(1).peekable();
    while let Some(arg) = args.next() {
        let path = if arg == "--file" {
            let Some(value) = args.peek() else {
                return false;
            };
            if value.as_encoded_bytes().starts_with(b"-") {
                return false;
            }
            Path::new(value)
        } else if arg.as_encoded_bytes().starts_with(b"--file=") {
            let Some(value) = arg.to_str().and_then(|s| s.strip_prefix("--file=")) else {
                return false;
            };
            Path::new(value)
        } else {
            continue;
        };
        if !identity::path(path).is_ok_and(|input| !identity::same(&input, &target)) {
            return false;
        }
    }
    true
}

// Without a parsed source, only non-file diagnostics are safe. A missing
// path is distinct from an inaccessible file (including exclusive stderr).
pub(crate) fn diagnostics_allowed(source: Option<&Path>) -> bool {
    let target = match identity::stderr() {
        Ok(None) => return true,
        Ok(Some(target)) => target,
        Err(_) => return false,
    };
    let Some(path) = source else { return false };
    match identity::path(path) {
        Ok(input) => !identity::same(&input, &target),
        Err(err) => err.kind() == std::io::ErrorKind::NotFound,
    }
}

pub(super) fn check_path(path: &Path) -> Result<()> {
    check_outputs(&identity::path(path)?)
}

pub(super) fn check_ledger(path: &Path, db: &Path) -> Result<()> {
    let source = identity::path(path)?;
    // SQLite can place sidecars beside either the supplied name or its target.
    let resolved = match db.canonicalize() {
        Ok(path) => path,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => match db.symlink_metadata() {
            Ok(_) => return Err("unresolved ledger path".into()),
            Err(missing) if missing.kind() == std::io::ErrorKind::NotFound => db.to_owned(),
            Err(other) => return Err(other.into()),
        },
        Err(err) => return Err(err.into()),
    };
    check_database_files(&source, db)?;
    if resolved != db {
        check_database_files(&source, &resolved)?;
    }
    Ok(())
}

fn check_database_files(source: &identity::Id, db: &Path) -> Result<()> {
    for suffix in ["", "-journal", "-wal", "-shm"] {
        let mut candidate = db.as_os_str().to_owned();
        candidate.push(suffix);
        match identity::path(Path::new(&candidate)) {
            Ok(target) if identity::same(source, &target) => {
                return Err("ledger aliases the source file".into());
            }
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => return Err(err.into()),
            _ => (),
        }
    }
    Ok(())
}

fn check_outputs(source: &identity::Id) -> Result<()> {
    if identity::stderr()
        .map_err(|_| SourceOnStderr)?
        .is_some_and(|target| identity::same(source, &target))
    {
        return Err(SourceOnStderr.into());
    }
    if identity::stdout()?.is_some_and(|target| identity::same(source, &target)) {
        return Err("stdout aliases the source file".into());
    }
    Ok(())
}

pub(super) struct Snapshot {
    file: Option<File>,
    before: Metadata,
    pub(super) data: String,
}

pub(super) struct PublicationLock(Snapshot);

impl Drop for PublicationLock {
    fn drop(&mut self) {
        // A concurrent fork or duplicate descriptor can keep the file open.
        if let Some(file) = &self.0.file {
            let _ = file.unlock();
        }
    }
}

impl Snapshot {
    pub(super) fn open(path: &Path, propose: bool) -> Result<Self> {
        Self::read(path, None, propose)
    }

    pub(super) fn open_target(path: &Path, target: &Path, propose: bool) -> Result<Self> {
        Self::read(path, Some(target), propose)
    }

    fn read(path: &Path, target: Option<&Path>, propose: bool) -> Result<Self> {
        let selected = target.unwrap_or(path);
        if !selected.is_file() {
            return Err("expected a regular file".into());
        }
        let mut options = File::options();
        options.read(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            // A FIFO may replace a regular file between the path check and open.
            let nofollow = if target.is_some() {
                libc::O_NOFOLLOW
            } else {
                0
            };
            options.custom_flags(libc::O_NONBLOCK | nofollow);
        }
        let mut file = options.open(selected)?;
        let before = file.metadata()?;
        if !before.is_file() {
            return Err("expected a regular file".into());
        }
        let opened = identity::file(&file)?;
        check_outputs(&opened)?;
        // Verify the selected path and the open handle before reading any bytes.
        if let Some(target) = target
            && (path.canonicalize()? != target
                || !identity::same(&opened, &identity::path(target)?))
        {
            return Err("memory source changed before capture".into());
        }
        let mut data = String::new();
        (&mut file).take(FILE_LIMIT + 1).read_to_string(&mut data)?;
        if data.is_empty() || data.len() as u64 > FILE_LIMIT {
            return Err("expected 1 byte to 256 KiB of UTF-8".into());
        }
        let snapshot = Self {
            file: propose.then_some(file),
            before,
            data,
        };
        if propose {
            snapshot.check_version(path)?;
        }
        Ok(snapshot)
    }

    pub(super) fn digest(&self) -> String {
        format!("{:x}", Sha256::digest(self.data.as_bytes()))
    }

    fn handle(&self) -> Result<&File> {
        self.file
            .as_ref()
            .ok_or_else(|| "missing proposal handle".into())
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
            && Handle::from_path(path)? == Handle::from_file(self.handle()?.try_clone()?)?;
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

    // The caller must retain the returned handle until output is complete.
    // Writers that ignore advisory locks may still race with stdout.
    pub(super) fn lock_for_publication(self, path: &Path) -> Result<PublicationLock> {
        self.handle()?.try_lock_shared()?;
        let guard = PublicationLock(self);
        let snapshot = &guard.0;
        snapshot.check_version(path)?;
        let mut current = Vec::with_capacity(snapshot.data.len());
        let mut file = snapshot.handle()?;
        file.rewind()?;
        file.take(FILE_LIMIT + 1).read_to_end(&mut current)?;
        if current != snapshot.data.as_bytes() {
            return Err("file changed during proposal".into());
        }
        snapshot.check_version(path)?;
        Ok(guard)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{self, OpenOptions};
    use std::io::Write;

    #[cfg(unix)]
    #[test]
    fn retargeted_link_is_rejected_before_memory_or_inference() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("project");
        fs::create_dir(&project).unwrap();
        let inside = project.join("inside");
        let outside = dir.path().join("outside");
        let link = project.join("link");
        fs::write(&inside, "approved").unwrap();
        fs::write(&outside, "unrelated").unwrap();
        symlink(&inside, &link).unwrap();
        let key = catdolphin::MemoryKey::new(&project, "style").unwrap();
        let target = key.resolve_source(&link).unwrap();
        assert_eq!(
            Snapshot::open_target(&link, &target, false).unwrap().data,
            "approved"
        );
        fs::remove_file(&link).unwrap();
        symlink(&outside, &link).unwrap();
        assert!(key.resolve_source(&link).is_err());
        for propose in [false, true] {
            assert!(Snapshot::open_target(&link, &target, propose).is_err());
        }
    }

    #[test]
    fn replacing_path_with_same_bytes_invalidates_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("source");
        fs::write(&path, "original").unwrap();
        let snapshot = Snapshot::open(&path, true).unwrap();
        fs::rename(&path, dir.path().join("old")).unwrap();
        fs::write(&path, "original").unwrap();
        assert!(snapshot.lock_for_publication(&path).is_err());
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
        assert!(snapshot.lock_for_publication(&path).is_err());
    }

    #[test]
    fn refuses_contended_file_without_emitting_output() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("source");
        fs::write(&path, "old").unwrap();
        let snapshot = Snapshot::open(&path, true).unwrap();
        let writer = OpenOptions::new().write(true).open(&path).unwrap();
        writer.try_lock().unwrap();
        assert!(snapshot.lock_for_publication(&path).is_err());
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
        let guard = Snapshot::open(&path, true)
            .unwrap()
            .lock_for_publication(&path)
            .unwrap();
        (&probe).write_all(b"test").unwrap();
        (&probe).flush().unwrap();
        #[cfg(unix)]
        let _duplicate = guard.0.handle().unwrap().try_clone().unwrap();
        drop(guard);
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
            let failed = snapshot.lock_for_publication(&path).is_err();
            tx.send(failed).unwrap();
        });
        let result = rx.recv_timeout(std::time::Duration::from_secs(3)).unwrap();
        assert!(result);
    }
}
