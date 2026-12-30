//! Bound output backpressure before finalizing an ask run.
use std::{
    io,
    time::{Duration, Instant},
};

pub fn publish(bytes: Vec<u8>, guard: impl Send + 'static) -> io::Result<()> {
    publish_cancellable(bytes, guard, || false)
}

pub fn publish_cancellable(
    bytes: Vec<u8>,
    guard: impl Send + 'static,
    cancelled: impl Fn() -> bool + Clone + Send + 'static,
) -> io::Result<()> {
    let budget = Duration::from_secs(3);
    #[cfg(windows)]
    {
        use std::{io::IsTerminal, os::windows::io::AsHandle};
        if !io::stdout().is_terminal() {
            // Avoid a buffered flush on process exit after cancelling a pipe write.
            let handle = io::stdout().as_handle().try_clone_to_owned()?;
            return send(std::fs::File::from(handle), bytes, budget, guard, cancelled);
        }
    }
    send(io::stdout(), bytes, budget, guard, cancelled)
}

pub(crate) fn usage_line(id: i64, usage: &catdolphin::Totals) -> String {
    format!(
        "Run {id} | {} reported tokens | {} calls | {} missing usage reports\n",
        usage.input + usage.output,
        usage.calls + usage.unreported_calls,
        usage.unreported_calls
    )
}

pub fn warn(message: String) {
    let _ = send(
        io::stderr(),
        message.into_bytes(),
        Duration::from_millis(250),
        (),
        || false,
    );
}

fn stalled() -> io::Error {
    io::Error::new(io::ErrorKind::TimedOut, "output stalled")
}

#[cfg(unix)]
fn send(
    fd: impl std::os::fd::AsFd + Send + 'static,
    bytes: Vec<u8>,
    budget: Duration,
    guard: impl Send + 'static,
    cancelled: impl Fn() -> bool + Clone + Send + 'static,
) -> io::Result<()> {
    use rustix::io::{Errno, write};
    use std::{os::unix::thread::JoinHandleExt, thread};

    // macOS PTY masters are identified by their paired slave, not by a
    // fixed multiplexer device number. No probe bytes are sent.
    #[cfg(target_os = "macos")]
    if rustix::pty::ptsname(&fd, Vec::new()).is_ok() {
        return Err(io::Error::other("refusing PTY master output"));
    }
    #[cfg(target_os = "linux")]
    {
        use rustix::fs::{FileType, fstat, makedev};
        let info = fstat(&fd)?;
        // A PTY master writes input to a different terminal, not display output.
        if FileType::from_raw_mode(info.st_mode) == FileType::CharacterDevice
            && info.st_rdev == makedev(5, 2)
        {
            return Err(io::Error::other("refusing PTY master output"));
        }
    }

    // Poll readiness alone is racy when another writer shares the pipe. Interrupt
    // only the blocked syscall, without changing the inherited descriptor flags.
    extern "C" fn wake(_: libc::c_int) {}
    const SIGNAL: libc::c_int = libc::SIGURG;
    // SAFETY: the CLI serializes publications. Both signal sets are initialized
    // before use. The handler does nothing and deliberately omits SA_RESTART.
    let previous = unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        let mut old = std::mem::zeroed();
        action.sa_sigaction = wake as *const () as libc::sighandler_t;
        libc::sigemptyset(&mut action.sa_mask);
        if libc::sigaction(SIGNAL, &action, &mut old) != 0 {
            return Err(io::Error::last_os_error());
        }
        old
    };
    struct Restore(libc::sigaction);
    impl Drop for Restore {
        fn drop(&mut self) {
            // SAFETY: this is the disposition captured above, restored after the last interrupt.
            unsafe {
                libc::sigaction(SIGNAL, &self.0, std::ptr::null_mut());
            }
        }
    }
    let _restore = Restore(previous);
    let deadline = Instant::now() + budget;
    let stop_requested = cancelled.clone();
    let worker = thread::Builder::new().spawn(move || {
        let _guard = guard;
        // SAFETY: the signal mask is private to this short-lived writer thread.
        let error = unsafe {
            let mut set = std::mem::zeroed();
            libc::sigemptyset(&mut set);
            libc::sigaddset(&mut set, SIGNAL);
            libc::pthread_sigmask(libc::SIG_UNBLOCK, &set, std::ptr::null_mut())
        };
        if error != 0 {
            return Err(io::Error::from_raw_os_error(error));
        }
        let mut remaining = bytes.as_slice();
        while !remaining.is_empty() {
            if stop_requested() {
                return Err(io::ErrorKind::Interrupted.into());
            }
            if Instant::now() >= deadline {
                return Err(stalled());
            }
            match write(&fd, remaining) {
                Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                Ok(n) => remaining = &remaining[n..],
                Err(Errno::AGAIN) => thread::sleep(Duration::from_millis(10)),
                Err(Errno::INTR) => continue,
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    })?;
    finish(worker, deadline, cancelled, |worker| {
        // SAFETY: the joinable thread handle remains owned during this call.
        unsafe {
            libc::pthread_kill(worker.as_pthread_t(), SIGNAL);
        }
    })
}

#[cfg(windows)]
fn send(
    mut out: impl io::Write + Send + 'static,
    bytes: Vec<u8>,
    budget: Duration,
    guard: impl Send + 'static,
    cancelled: impl Fn() -> bool + Clone + Send + 'static,
) -> io::Result<()> {
    use std::{os::windows::io::AsRawHandle, thread};
    use windows_sys::Win32::System::IO::CancelSynchronousIo;
    let deadline = Instant::now() + budget;
    let stop_requested = cancelled.clone();
    let worker = thread::Builder::new().spawn(move || {
        let _guard = guard;
        let mut remaining = bytes.as_slice();
        while !remaining.is_empty() {
            if stop_requested() {
                return Err(io::ErrorKind::Interrupted.into());
            }
            if Instant::now() >= deadline {
                return Err(stalled());
            }
            let n = out.write(remaining)?;
            if n == 0 {
                return Err(io::ErrorKind::WriteZero.into());
            }
            remaining = &remaining[n..];
        }
        out.flush()
    })?;
    finish(worker, deadline, cancelled, |worker| {
        // SAFETY: the live JoinHandle owns this thread handle.
        unsafe {
            CancelSynchronousIo(worker.as_raw_handle());
        }
    })
}

// Retry cancellation briefly in case it raced with syscall entry. If the OS
// ignores it, the single-command CLI must still finalize the ledger and exit.
// The writer owns the guard until it returns or the process terminates.
fn finish(
    worker: std::thread::JoinHandle<io::Result<()>>,
    deadline: Instant,
    cancelled: impl Fn() -> bool,
    interrupt: impl Fn(&std::thread::JoinHandle<io::Result<()>>),
) -> io::Result<()> {
    let mut stop = deadline + Duration::from_millis(100);
    let mut expired = false;
    while !worker.is_finished() {
        if Instant::now() >= stop {
            return Err(stalled());
        }
        if cancelled() || Instant::now() >= deadline {
            stop = stop.min(Instant::now() + Duration::from_millis(100));
            expired = true;
            interrupt(&worker);
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let result = worker
        .join()
        .map_err(|_| io::Error::other("output worker failed"))?;
    if expired { Err(stalled()) } else { result }
}

#[cfg(all(test, unix))]
#[test]
fn timeout_stops_publication_before_the_caller_resumes() {
    use std::io::Read;
    let (mut reader, writer) = io::pipe().unwrap();
    let result = send(
        writer,
        vec![1; 2 * 1024 * 1024],
        Duration::from_millis(100),
        (),
        || false,
    );
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::TimedOut);
    // The consumer resumes while this process is still alive. Only bytes
    // already in the pipe at the deadline may arrive.
    let buffered = rustix::io::ioctl_fionread(&reader).unwrap();
    let mut data = Vec::new();
    reader.read_to_end(&mut data).unwrap();
    assert_eq!(data.len() as u64, buffered);
}

#[test]
fn ignored_cancellation_does_not_block_cleanup_or_release_the_writer_lock() {
    use std::{fs::File, sync::mpsc, thread};
    let source = tempfile::NamedTempFile::new().unwrap();
    let guard = File::open(source.path()).unwrap();
    guard.try_lock_shared().unwrap();
    let (release, blocked) = mpsc::channel();
    let (finished, done) = mpsc::channel();
    let worker = thread::spawn(move || {
        blocked.recv_timeout(Duration::from_secs(5)).unwrap();
        guard.unlock().unwrap();
        drop(guard);
        finished.send(()).unwrap();
        Ok(())
    });
    let error = finish(worker, Instant::now(), || false, |_| {}).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    assert!(matches!(
        source.as_file().try_lock(),
        Err(std::fs::TryLockError::WouldBlock)
    ));
    release.send(()).unwrap();
    done.recv_timeout(Duration::from_secs(2)).unwrap();
    source.as_file().try_lock().unwrap();
}
