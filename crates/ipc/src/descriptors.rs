//! File descriptors on the stream: the shared buffers that [`ToRenderServer::WindowBuffers`] hands to the render server.
//!
//! The kernel carries descriptors beside the bytes of a Unix socket (`SCM_RIGHTS`), and does not say which message they are
//! for. The rules that do:
//!
//! - **The sender** passes a message's descriptors with its first byte, in one call that has the bytes of no other message
//!   ([`send_with_descriptors`]). When the call has taken any byte, it has taken the descriptors too, so the rest of the
//!   message goes without them. A call that took nothing is made again with them.
//! - **The receiver** ([`ServerStream`]) queues descriptors as they arrive. One read can return the bytes of several messages,
//!   and Linux and macOS cut it at different places: on Linux descriptors can come with the end of a read that began in an
//!   earlier message, on macOS with its start. In both the first byte of their message has arrived with them or before them.
//!   So a message that needs descriptors finds them at the front of the queue once it is complete.
//! - **What is left over** after the last complete message can only be for one whose first byte is there and whose last is not.
//!   If there is no such message, or more is left than one can need, or a message did not find its own, the two ends disagree
//!   about the stream. So does the kernel saying that it had to cut descriptors off. Each of these ends the connection.
//!
//! The other ends read bytes only. Linux closes the descriptors that come with a plain read, so nobody can make WindowServer
//! hold any. (macOS itself opens them in the process, which never learns their numbers.)

use std::collections::VecDeque;
use std::io::{self, IoSlice, IoSliceMut};
use std::mem::MaybeUninit;
use std::os::fd::{AsFd, OwnedFd};

use rustix::cmsg_space;
use rustix::net::{
    RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, ReturnFlags, SendAncillaryBuffer,
    SendAncillaryMessage, SendFlags, recvmsg, sendmsg,
};

use crate::render_server::{BUFFERS_PER_WINDOW, ToRenderServer};
use crate::{DecodeError, MessageDecoder};

/// Write the start of a message to a socket, with the descriptors that belong to it: `bytes` begins with the message's first
/// byte and has nothing of another message. Returns how many bytes were taken. If that is any, the descriptors have been sent,
/// and the caller writes the rest of the message without them.
///
/// # Errors
///
/// Those of `sendmsg`. Nothing was sent then, neither bytes nor descriptors.
///
/// # Panics
///
/// Panics if there are more descriptors than any message comes with.
pub fn send_with_descriptors(
    socket: impl AsFd,
    bytes: &[u8],
    descriptors: &[OwnedFd],
) -> io::Result<usize> {
    let borrowed: Vec<_> = descriptors.iter().map(AsFd::as_fd).collect();
    let mut space = [MaybeUninit::uninit(); cmsg_space!(ScmRights(BUFFERS_PER_WINDOW))];
    let mut control = SendAncillaryBuffer::new(&mut space);
    if !borrowed.is_empty() {
        let fits = control.push(SendAncillaryMessage::ScmRights(&borrowed));
        assert!(fits, "no message comes with {} descriptors", borrowed.len());
    }
    // An error, and no signal, if the other end is gone. Apple's has no such flag, and there it is an option of the socket.
    #[cfg(not(target_vendor = "apple"))]
    let flags = SendFlags::NOSIGNAL;
    #[cfg(target_vendor = "apple")]
    let flags = SendFlags::empty();
    Ok(sendmsg(
        socket,
        &[IoSlice::new(bytes)],
        &mut control,
        flags,
    )?)
}

/// A message to the render server, and what came with it.
#[derive(Debug)]
pub struct Received {
    /// The message.
    pub message: ToRenderServer,
    /// The descriptors of the shared buffers, in the order of the message's `buffers`: there for a
    /// [`ToRenderServer::WindowBuffers`], and for no other.
    pub buffers: Option<[OwnedFd; BUFFERS_PER_WINDOW]>,
}

/// The render server's receiving end, on which messages come with descriptors.
#[derive(Debug, Default)]
pub struct ServerStream {
    decoder: MessageDecoder,
    /// Those of messages that are not complete yet, or not taken.
    descriptors: VecDeque<OwnedFd>,
    /// The kernel had no room for some.
    cut_off: bool,
}

impl ServerStream {
    /// Read once from `socket`, which takes bytes and descriptors. Returns the number of bytes, 0 at the end of the stream.
    /// The descriptors are closed when the process executes another program.
    ///
    /// # Errors
    ///
    /// Those of `recvmsg`, such as [`io::ErrorKind::WouldBlock`].
    pub fn receive(&mut self, socket: impl AsFd) -> io::Result<usize> {
        let mut bytes = [0; 4096];
        // No more than one message has: the kernel ends a read where the descriptors of one message end.
        let mut space = [MaybeUninit::uninit(); cmsg_space!(ScmRights(BUFFERS_PER_WINDOW))];
        let mut control = RecvAncillaryBuffer::new(&mut space);
        // Apple's has no such flag.
        #[cfg(not(target_vendor = "apple"))]
        let flags = RecvFlags::CMSG_CLOEXEC;
        #[cfg(target_vendor = "apple")]
        let flags = RecvFlags::empty();
        let received = recvmsg(
            socket,
            &mut [IoSliceMut::new(&mut bytes)],
            &mut control,
            flags,
        )?;
        for message in control.drain() {
            if let RecvAncillaryMessage::ScmRights(descriptors) = message {
                self.descriptors.extend(descriptors);
            }
        }
        #[cfg(target_vendor = "apple")]
        for descriptor in &self.descriptors {
            rustix::io::fcntl_setfd(descriptor, rustix::io::FdFlags::CLOEXEC)?;
        }
        self.cut_off |= received.flags.contains(ReturnFlags::CTRUNC);
        self.decoder.push(&bytes[..received.bytes]);
        Ok(received.bytes)
    }

    /// The next message, or `None` until more bytes arrive.
    ///
    /// # Errors
    ///
    /// Those of [`MessageDecoder::next_message`], and an error for descriptors that do not go with the messages.
    pub fn next_message(&mut self) -> Result<Option<Received>, DecodeError> {
        if self.cut_off {
            return Err(DecodeError::DescriptorsCutOff);
        }
        let Some(message) = self.decoder.next_message::<ToRenderServer>()? else {
            let left = self.descriptors.len();
            let expected = if self.decoder.has_part() {
                BUFFERS_PER_WINDOW
            } else {
                0
            };
            if left > expected {
                return Err(DecodeError::StrayDescriptors(left));
            }
            return Ok(None);
        };
        let needed = message.descriptors();
        let there = self.descriptors.len();
        if there < needed {
            return Err(DecodeError::MissingDescriptors { needed, there });
        }
        let taken: Vec<OwnedFd> = self.descriptors.drain(..needed).collect();
        Ok(Some(Received {
            message,
            // Two, or none.
            buffers: taken.try_into().ok(),
        }))
    }
}
