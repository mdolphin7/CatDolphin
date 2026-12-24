//! Bound output backpressure before finalizing an ask run.
use std::{
    io, thread,
    time::{Duration, Instant},
};

pub fn publish(bytes: Vec<u8>) -> io::Result<()> {
    let budget = Duration::from_secs(3);
    #[cfg(windows)]
    {
        use std::{io::IsTerminal, os::windows::io::AsHandle};
        if !io::stdout().is_terminal() {
            // Avoid a buffered flush on process exit after cancelling a pipe write.
            let handle = io::stdout().as_handle().try_clone_to_owned()?;
            return send(std::fs::File::from(handle), bytes, budget);
        }
    }
    send(io::stdout(), bytes, budget)
}

pub fn warn(message: String) {
    let _ = send(
        io::stderr(),
        message.into_bytes(),
        Duration::from_millis(250),
    );
}

fn stalled() -> io::Error {
    io::Error::new(io::ErrorKind::TimedOut, "output stalled")
}

#[cfg(unix)]
fn send(fd: impl std::os::fd::AsFd, bytes: Vec<u8>, budget: Duration) -> io::Result<()> {
    use rustix::{
        fs::{OFlags, fcntl_getfl, fcntl_setfl},
        io::{Errno, write},
    };
    let deadline = Instant::now() + budget;
    let mut remaining = bytes.as_slice();
    while !remaining.is_empty() {
        if Instant::now() >= deadline {
            return Err(stalled());
        }
        // Status flags are shared with duplicates. Restore before sleeping or
        // returning, even on a broken pipe. Direct writes need no user-space flush.
        let flags = fcntl_getfl(&fd)?;
        fcntl_setfl(&fd, flags | OFlags::NONBLOCK)?;
        let result = write(&fd, remaining);
        fcntl_setfl(&fd, flags)?;
        match result {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(n) => remaining = &remaining[n..],
            Err(Errno::AGAIN) => thread::sleep(Duration::from_millis(10)),
            Err(Errno::INTR) => continue,
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

#[cfg(windows)]
fn send(
    mut out: impl io::Write + Send + 'static,
    bytes: Vec<u8>,
    budget: Duration,
) -> io::Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::IO::CancelSynchronousIo;
    let deadline = Instant::now() + budget;
    let worker = thread::Builder::new().spawn(move || {
        let mut remaining = bytes.as_slice();
        while !remaining.is_empty() {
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
    let mut expired = false;
    while !worker.is_finished() {
        if Instant::now() >= deadline {
            expired = true;
            // SAFETY: the live JoinHandle owns this thread handle. Repeat if
            // cancellation raced with submission of the synchronous write.
            unsafe {
                CancelSynchronousIo(worker.as_raw_handle());
            }
        }
        thread::sleep(Duration::from_millis(1));
    }
    let result = worker
        .join()
        .map_err(|_| io::Error::other("output worker failed"))?;
    if expired { Err(stalled()) } else { result }
}
