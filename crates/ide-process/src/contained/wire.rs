//! Framed messages with descriptors over a Unix stream socket. Each frame
//! is written with one `sendmsg`, its descriptors attached; received
//! descriptors are close-on-exec from the moment they exist
//! (`MSG_CMSG_CLOEXEC`), so no process either side starts inherits them.

use std::io::{self, IoSlice, IoSliceMut};
use std::mem::MaybeUninit;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;

use rustix::net::{
    RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, SendAncillaryBuffer,
    SendAncillaryMessage, SendFlags, recvmsg, sendmsg,
};

use super::protocol::{MAX_MESSAGE, body_len};

/// Descriptors one frame may carry (a start request's three).
pub const MAX_FDS: usize = 3;

/// No `SIGPIPE` on a closed peer. Apple systems have no `MSG_NOSIGNAL`;
/// there the Rust runtime ignores `SIGPIPE` in every executable, so a
/// closed peer is an error return either way.
#[cfg(not(target_vendor = "apple"))]
const SEND_FLAGS: SendFlags = SendFlags::NOSIGNAL;
#[cfg(target_vendor = "apple")]
const SEND_FLAGS: SendFlags = SendFlags::empty();

/// Received descriptors are close-on-exec from the start where the system
/// can (`MSG_CMSG_CLOEXEC`). Apple systems cannot: there the flag is set
/// right after receipt, which is safe because only the supervisor
/// receives descriptors and it is single-threaded (nothing can start a
/// process in between).
#[cfg(not(target_vendor = "apple"))]
const RECV_FLAGS: RecvFlags = RecvFlags::CMSG_CLOEXEC;
#[cfg(target_vendor = "apple")]
const RECV_FLAGS: RecvFlags = RecvFlags::empty();

/// Write one framed message with `fds` attached.
pub fn send(socket: &UnixStream, frame: &[u8], fds: &[BorrowedFd<'_>]) -> io::Result<()> {
    if fds.len() > MAX_FDS {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "too many descriptors",
        ));
    }
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(MAX_FDS))];
    let mut control = SendAncillaryBuffer::new(&mut space);
    if !fds.is_empty() && !control.push(SendAncillaryMessage::ScmRights(fds)) {
        return Err(io::Error::other("descriptor buffer too small"));
    }
    let mut sent = 0;
    while sent < frame.len() {
        let n = if sent == 0 {
            sendmsg(
                socket,
                &[IoSlice::new(frame)],
                &mut control,
                SEND_FLAGS,
            )
        } else {
            // Descriptors went with the first byte.
            sendmsg(
                socket,
                &[IoSlice::new(&frame[sent..])],
                &mut SendAncillaryBuffer::default(),
                SEND_FLAGS,
            )
        };
        match n {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(n) => sent += n,
            Err(rustix::io::Errno::INTR) => {}
            Err(err) => return Err(err.into()),
        }
    }
    Ok(())
}

/// Read exactly `buf.len()` bytes, collecting any descriptors that come
/// with them. `Ok(false)` at a clean end of stream before the first byte.
fn read_exact(socket: &UnixStream, buf: &mut [u8], fds: &mut Vec<OwnedFd>) -> io::Result<bool> {
    let mut got = 0;
    while got < buf.len() {
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(MAX_FDS))];
        let mut control = RecvAncillaryBuffer::new(&mut space);
        let result = recvmsg(
            socket,
            &mut [IoSliceMut::new(&mut buf[got..])],
            &mut control,
            RECV_FLAGS,
        );
        let msg = match result {
            Ok(msg) => msg,
            Err(rustix::io::Errno::INTR) => continue,
            Err(err) => return Err(err.into()),
        };
        for message in control.drain() {
            if let RecvAncillaryMessage::ScmRights(received) = message {
                for fd in received {
                    if fds.len() >= MAX_FDS {
                        // Dropped (closed) at once; the frame is refused.
                        return Err(io::Error::other("too many descriptors"));
                    }
                    #[cfg(target_vendor = "apple")]
                    rustix::io::fcntl_setfd(&fd, rustix::io::FdFlags::CLOEXEC)?;
                    fds.push(fd);
                }
            }
        }
        if msg.flags.contains(rustix::net::ReturnFlags::CTRUNC) {
            return Err(io::Error::other("descriptors truncated"));
        }
        if msg.bytes == 0 {
            if got == 0 {
                return Ok(false);
            }
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        got += msg.bytes;
    }
    Ok(true)
}

/// One message body and its descriptors; `None` at end of stream.
pub fn recv(socket: &UnixStream) -> io::Result<Option<(Vec<u8>, Vec<OwnedFd>)>> {
    let mut fds = Vec::new();
    let mut prefix = [0u8; 4];
    if !read_exact(socket, &mut prefix, &mut fds)? {
        return Ok(None);
    }
    let n = body_len(prefix).map_err(io::Error::other)?;
    debug_assert!(n <= MAX_MESSAGE);
    let mut body = vec![0u8; n];
    if !read_exact(socket, &mut body, &mut fds)? {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(Some((body, fds)))
}

/// Whether `fd` is a pipe or a character device (`/dev/null`): what a
/// start request's descriptors must be.
pub fn is_pipe_or_null(fd: impl AsFd) -> bool {
    match rustix::fs::fstat(fd) {
        Ok(st) => {
            let kind = rustix::fs::FileType::from_raw_mode(st.st_mode);
            matches!(
                kind,
                rustix::fs::FileType::Fifo | rustix::fs::FileType::CharacterDevice
            )
        }
        Err(_) => false,
    }
}
