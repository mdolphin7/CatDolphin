//! Bound output backpressure before finalizing an ask run.
use std::{
    io,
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
        event::{PollFd, PollFlags, Timespec, poll},
        fs::{FileType, fstat},
        io::{Errno, write},
    };
    let deadline = Instant::now() + budget;
    let original = fstat(&fd)?;
    let kind = FileType::from_raw_mode(original.st_mode);
    // Polling a terminal does not guarantee that a whole UTF-8 preview fits.
    // Use an independent nonblocking handle to the same terminal.
    let tty = if rustix::termios::isatty(&fd) {
        use rustix::fs::{Mode, OFlags, open};
        let path = rustix::termios::ttyname(&fd, Vec::new())?;
        let file = open(
            path,
            OFlags::WRONLY | OFlags::NOCTTY | OFlags::NONBLOCK | OFlags::CLOEXEC | OFlags::NOFOLLOW,
            Mode::empty(),
        )?;
        let actual = fstat(&file)?;
        if (original.st_dev, original.st_ino, original.st_rdev)
            != (actual.st_dev, actual.st_ino, actual.st_rdev)
        {
            return Err(io::Error::other("terminal changed"));
        }
        Some(file)
    } else {
        None
    };
    use std::os::fd::AsFd;
    let fd = tty.as_ref().map_or(fd.as_fd(), AsFd::as_fd);
    let pipe = matches!(kind, FileType::Fifo | FileType::Socket);
    let mut remaining = bytes.as_slice();
    while !remaining.is_empty() {
        let left = deadline
            .checked_duration_since(Instant::now())
            .ok_or_else(stalled)?;
        if pipe {
            // Never change flags on an inherited open file description. Use
            // small writes (the POSIX minimum PIPE_BUF) after each readiness check.
            let timeout = Timespec::try_from(left).map_err(|_| stalled())?;
            match poll(&mut [PollFd::new(&fd, PollFlags::OUT)], Some(&timeout)) {
                Ok(0) => return Err(stalled()),
                Err(Errno::INTR) => continue,
                Err(e) => return Err(e.into()),
                Ok(_) if Instant::now() >= deadline => return Err(stalled()),
                Ok(_) => (),
            }
        }
        let n = if pipe {
            remaining.len().min(512)
        } else {
            remaining.len()
        };
        match write(fd, &remaining[..n]) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(n) => remaining = &remaining[n..],
            Err(Errno::AGAIN) => std::thread::sleep(Duration::from_millis(10)),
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
    use std::{os::windows::io::AsRawHandle, thread};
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

#[cfg(all(test, unix))]
#[test]
fn timeout_stops_publication_before_the_caller_resumes() {
    use std::io::Read;
    let (mut reader, writer) = io::pipe().unwrap();
    let result = send(writer, vec![1; 2 * 1024 * 1024], Duration::from_millis(100));
    assert_eq!(result.unwrap_err().kind(), io::ErrorKind::TimedOut);
    // The consumer resumes while this process is still alive. Only bytes
    // already in the pipe at the deadline may arrive.
    let buffered = rustix::io::ioctl_fionread(&reader).unwrap();
    let mut data = Vec::new();
    reader.read_to_end(&mut data).unwrap();
    assert_eq!(data.len() as u64, buffered);
}
