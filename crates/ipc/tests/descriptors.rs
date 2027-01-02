//! Descriptors beside the messages, over real sockets: which message gets them, however the stream is cut, and what ends a
//! connection.

use std::fs::File;
use std::io::{self, IoSlice, PipeReader, Read, Write};
use std::mem::MaybeUninit;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::net::UnixStream;

use rustix::cmsg_space;
use rustix::io::{Errno, FdFlags};
use rustix::net::{SendAncillaryBuffer, SendAncillaryMessage, SendFlags, sendmsg};
use sugarplum_ipc::render_server::{BUFFERS_PER_WINDOW, ToRenderServer};
use sugarplum_ipc::{DecodeError, Received, ServerStream, encode, send_with_descriptors};
use sugarplum_models::{BufferId, PixelSize, RowBytes, WindowId};

const fn plain(wid: u32) -> ToRenderServer {
    ToRenderServer::WindowGone { wid: WindowId(wid) }
}

const fn buffers(wid: u32) -> ToRenderServer {
    ToRenderServer::WindowBuffers {
        wid: WindowId(wid),
        size: PixelSize::new(464, 642),
        stride: RowBytes(464 * 4),
        buffers: [BufferId(1), BufferId(2)],
    }
}

fn encoded(message: &ToRenderServer) -> Vec<u8> {
    let mut bytes = Vec::new();
    encode(message, &mut bytes);
    bytes
}

/// Two descriptors to send, and the ends that tell what becomes of them.
fn pair() -> ([PipeReader; BUFFERS_PER_WINDOW], Vec<OwnedFd>) {
    let pipes = [(); BUFFERS_PER_WINDOW].map(|()| io::pipe().unwrap());
    let mut sent = Vec::new();
    let kept = pipes.map(|(reader, writer)| {
        sent.push(OwnedFd::from(writer));
        reader
    });
    (kept, sent)
}

/// Check that `received` are the ends of `kept`, in the same order, and that nobody else has one of them.
fn assert_same(kept: [PipeReader; BUFFERS_PER_WINDOW], received: [OwnedFd; BUFFERS_PER_WINDOW]) {
    for (number, (mut reader, descriptor)) in (1..).zip(kept.into_iter().zip(received)) {
        File::from(descriptor).write_all(&[number]).unwrap();
        let mut all = Vec::new();
        reader.read_to_end(&mut all).unwrap();
        assert_eq!(all, [number]);
    }
}

/// Write a message with its descriptors, its first `split` bytes in a call of their own.
fn send(
    socket: &mut UnixStream,
    message: &ToRenderServer,
    descriptors: Vec<OwnedFd>,
    split: usize,
) {
    let bytes = encoded(message);
    let (start, rest) = bytes.split_at(split);
    let taken = send_with_descriptors(&*socket, start, &descriptors).unwrap();
    assert_eq!(taken, start.len());
    socket.write_all(rest).unwrap();
}

/// A connection whose receiving end does not block.
fn connection() -> (UnixStream, UnixStream) {
    let (server, client) = UnixStream::pair().unwrap();
    client.set_nonblocking(true).unwrap();
    (server, client)
}

/// Everything there is to read, up to the error that ends the connection.
fn receive(stream: &mut ServerStream, client: &UnixStream) -> Result<Vec<Received>, DecodeError> {
    let mut received = Vec::new();
    loop {
        match stream.receive(client) {
            Ok(0) => return Ok(received),
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(received),
            Err(error) => panic!("{error}"),
        }
        while let Some(message) = stream.next_message()? {
            received.push(message);
        }
    }
}

#[test]
fn descriptors_go_to_their_message_wherever_the_stream_is_cut() {
    let whole = encoded(&buffers(100)).len();
    for split in 1..=whole {
        // Everything is in the socket before the first read, so that a read can have bytes of several messages.
        let (mut server, client) = connection();
        let (first, first_sent) = pair();
        let (second, second_sent) = pair();
        server.write_all(&encoded(&plain(1))).unwrap();
        send(&mut server, &buffers(100), first_sent, split);
        send(&mut server, &buffers(101), second_sent, split);
        server.write_all(&encoded(&plain(2))).unwrap();

        let received = receive(&mut ServerStream::default(), &client).unwrap();
        let messages: Vec<_> = received.iter().map(|got| got.message.clone()).collect();
        assert_eq!(messages, [plain(1), buffers(100), buffers(101), plain(2)]);
        let mut descriptors = received.into_iter().map(|got| got.buffers);
        assert!(descriptors.next().unwrap().is_none());
        assert_same(first, descriptors.next().unwrap().unwrap());
        assert_same(second, descriptors.next().unwrap().unwrap());
        assert!(descriptors.next().unwrap().is_none());
    }
}

#[test]
fn descriptors_that_arrive_before_the_rest_of_their_message_wait_for_it() {
    let (mut server, client) = connection();
    let mut stream = ServerStream::default();
    let (kept, sent) = pair();
    let bytes = encoded(&buffers(100));
    send_with_descriptors(&server, &bytes[..1], &sent).unwrap();
    drop(sent);
    assert!(receive(&mut stream, &client).unwrap().is_empty());
    server.write_all(&bytes[1..]).unwrap();
    let received = receive(&mut stream, &client).unwrap().remove(0);
    assert_same(kept, received.buffers.unwrap());
}

#[test]
fn a_full_socket_takes_neither_bytes_nor_descriptors_and_later_takes_both_once() {
    let (mut server, client) = connection();
    server.set_nonblocking(true).unwrap();
    let filler = encoded(&plain(1));
    let mut fillers = 0;
    loop {
        match server.write(&filler) {
            Ok(count) => {
                assert_eq!(count, filler.len());
                fillers += 1;
            }
            Err(error) => {
                assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
                break;
            }
        }
    }
    let (kept, sent) = pair();
    let bytes = encoded(&buffers(100));
    let error = send_with_descriptors(&server, &bytes, &sent).unwrap_err();
    if cfg!(target_vendor = "apple") {
        // What macOS says when there is no room for the descriptors. Only tests send any there.
        assert_eq!(error.raw_os_error(), Some(Errno::MSGSIZE.raw_os_error()));
    } else {
        assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
    }

    let mut stream = ServerStream::default();
    assert_eq!(receive(&mut stream, &client).unwrap().len(), fillers);
    assert_eq!(
        send_with_descriptors(&server, &bytes, &sent).unwrap(),
        bytes.len()
    );
    drop(sent);
    server.write_all(&encoded(&plain(2))).unwrap();
    let mut received = receive(&mut stream, &client).unwrap();
    assert_eq!(received.len(), 2);
    assert_same(kept, received.remove(0).buffers.unwrap());
}

#[test]
fn a_message_without_its_descriptors_ends_the_connection() {
    for there in [0, 1] {
        let (server, client) = connection();
        let (_kept, mut sent) = pair();
        sent.truncate(there);
        send_with_descriptors(&server, &encoded(&buffers(100)), &sent).unwrap();
        assert_eq!(
            receive(&mut ServerStream::default(), &client).unwrap_err(),
            DecodeError::MissingDescriptors { needed: 2, there }
        );
    }
}

#[test]
fn descriptors_of_no_message_end_the_connection_and_are_closed() {
    // With a message that has none, whole or in two parts: the rest of the message shows it.
    let bytes = encoded(&plain(1));
    for split in [bytes.len(), 2] {
        let (mut server, client) = connection();
        let mut stream = ServerStream::default();
        let (kept, sent) = pair();
        send_with_descriptors(&server, &bytes[..split], &sent).unwrap();
        drop(sent);
        if split < bytes.len() {
            assert!(receive(&mut stream, &client).unwrap().is_empty());
            server.write_all(&bytes[split..]).unwrap();
        }
        assert_eq!(
            receive(&mut stream, &client).unwrap_err(),
            DecodeError::StrayDescriptors(2)
        );
        drop(stream);
        for mut reader in kept {
            assert_eq!(reader.read(&mut [0]).unwrap(), 0, "it is still open");
        }
    }
    // More than one message has, at the start of one.
    let (server, client) = connection();
    let mut stream = ServerStream::default();
    let part = &encoded(&buffers(100))[..1];
    let mut last = Ok(Vec::new());
    for _ in 0..2 {
        let (_kept, sent) = pair();
        send_with_descriptors(&server, part, &sent).unwrap();
        last = receive(&mut stream, &client);
    }
    assert_eq!(last.unwrap_err(), DecodeError::StrayDescriptors(4));
}

#[test]
fn descriptors_that_were_cut_off_end_the_connection() {
    const TOO_MANY: usize = 40;
    let (server, client) = connection();
    let (_reader, writer) = io::pipe().unwrap();
    let descriptors = [writer.as_fd(); TOO_MANY];
    let mut space = [MaybeUninit::uninit(); cmsg_space!(ScmRights(TOO_MANY))];
    let mut control = SendAncillaryBuffer::new(&mut space);
    assert!(control.push(SendAncillaryMessage::ScmRights(&descriptors)));
    let bytes = encoded(&buffers(100));
    sendmsg(
        &server,
        &[IoSlice::new(&bytes)],
        &mut control,
        SendFlags::empty(),
    )
    .unwrap();
    assert_eq!(
        receive(&mut ServerStream::default(), &client).unwrap_err(),
        DecodeError::DescriptorsCutOff
    );
}

#[test]
fn a_received_descriptor_is_closed_on_exec() {
    let (mut server, client) = connection();
    let (_kept, sent) = pair();
    send(&mut server, &buffers(100), sent, 1);
    let received = receive(&mut ServerStream::default(), &client).unwrap();
    for descriptor in received[0].buffers.as_ref().unwrap() {
        let flags = rustix::io::fcntl_getfd(descriptor).unwrap();
        assert!(flags.contains(FdFlags::CLOEXEC));
    }
}

/// WindowServer, the Mach relay and the tools read like this. All of them run on Linux.
#[cfg(target_os = "linux")]
#[test]
fn an_end_that_reads_without_asking_for_descriptors_gets_none_and_they_are_closed() {
    let (server, mut client) = connection();
    let (kept, sent) = pair();
    let bytes = encoded(&plain(1));
    send_with_descriptors(&server, &bytes, &sent).unwrap();
    drop(sent);
    let mut read = [0; 64];
    let count = client.read(&mut read).unwrap();
    assert_eq!(read[..count], bytes);
    for mut reader in kept {
        assert_eq!(reader.read(&mut [0]).unwrap(), 0, "it is still open");
    }
}
