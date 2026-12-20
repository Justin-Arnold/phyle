//! A captured tool owns a process group. One pipe preserves the order of
//! stdout and stderr and keeps either stream from blocking the other.
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

pub(super) struct Process {
    child: Child,
    pipe: io::PipeReader,
}

impl Process {
    pub(super) fn spawn(mut command: Command) -> io::Result<Self> {
        let (pipe, writer) = io::pipe()?;
        // The read end is ours and starts in blocking mode. Never make the
        // program's writes nonblocking.
        if unsafe { libc::fcntl(pipe.as_raw_fd(), libc::F_SETFL, libc::O_NONBLOCK) } < 0 {
            return Err(io::Error::last_os_error());
        }
        let child = command
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(writer.try_clone()?)
            .stderr(writer)
            .spawn()?;
        Ok(Self { child, pipe })
    }

    fn stop(&self, signal: libc::c_int) {
        // Only signal before wait reaps the leader, while the ID is ours.
        unsafe {
            libc::kill(-(self.child.id() as i32), signal);
        }
    }

    pub(super) fn drain(
        mut self,
        mut consume: impl FnMut(&[u8]) -> bool,
    ) -> io::Result<(ExitStatus, bool)> {
        let mut buffer = [0; 65536];
        let mut stopping = None;
        let mut done = None;
        loop {
            let read = match self.pipe.read(&mut buffer) {
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => 0,
                Err(e) => {
                    if done.is_none() {
                        self.stop(libc::SIGKILL);
                        let _ = self.child.wait();
                    }
                    return Err(e);
                }
            };
            let requested = consume(&buffer[..read]);
            if let Some((status, since)) = done {
                // A detached descendant can hold a pipe indefinitely.
                if read == 0 || Instant::now().duration_since(since) >= Duration::from_millis(100) {
                    return Ok((status, stopping.is_some()));
                }
            } else if let Some(deadline) = stopping {
                if Instant::now() >= deadline {
                    self.stop(libc::SIGKILL);
                    done = Some((self.child.wait()?, Instant::now()));
                }
            } else if requested {
                self.stop(libc::SIGTERM);
                stopping = Some(Instant::now() + Duration::from_millis(250));
            } else if let Some(status) = self.child.try_wait()? {
                done = Some((status, Instant::now()));
            }
            if read == 0 {
                thread::sleep(Duration::from_millis(15));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captures_both_streams_and_status() {
        let mut command = Command::new("sh");
        command.args(["-c", "printf out; printf err >&2; exit 7"]);
        let mut output = Vec::new();
        let result = Process::spawn(command)
            .unwrap()
            .drain(|bytes| {
                output.extend_from_slice(bytes);
                false
            })
            .unwrap();
        assert_eq!(output, b"outerr");
        assert_eq!(result.0.code(), Some(7));
        assert!(!result.1);
    }

    #[test]
    fn stop_reaches_children_that_ignore_term() {
        let mut command = Command::new("sh");
        command.args([
            "-c",
            "trap '' TERM; sh -c 'printf ready; exec sleep 8' & wait",
        ]);
        let start = Instant::now();
        let (_, stopped) = Process::spawn(command)
            .unwrap()
            .drain(|bytes| !bytes.is_empty())
            .unwrap();
        assert!(stopped);
        assert!(start.elapsed() < Duration::from_secs(4));
    }
}
