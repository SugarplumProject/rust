//! What the tests share: a compositor at the other end of the presenter's socket.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::FileExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use sugarplum_ipc::render_server::{FromRenderServer, ToRenderServer};
use sugarplum_ipc::{Hello, MessageDecoder, encode, send_with_descriptors};
use sugarplum_models::{BufferId, FrameNumber, PixelSize, RowBytes, Rows, WindowId};

/// The tests open sockets and some count them, so they take turns.
static TAKE_TURNS: Mutex<()> = Mutex::new(());

/// The test's turn, until this is dropped.
pub fn turn() -> MutexGuard<'static, ()> {
    TAKE_TURNS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A new directory for a test's files. It is in `/tmp` whatever `TMPDIR` is, because a socket's path is limited to about 100
/// bytes and `TMPDIR` can be long.
pub fn scratch_dir(name: &str) -> PathBuf {
    let process = std::process::id();
    let dir = PathBuf::from(format!("/tmp/sugarplum-presenter-{name}-{process}"));
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn numbered_dir() -> PathBuf {
    static NUMBER: AtomicU32 = AtomicU32::new(0);
    scratch_dir(&NUMBER.fetch_add(1, Ordering::Relaxed).to_string())
}

/// A file of `bytes` zeros that has no name, in place of the memory that WindowServer makes on Linux.
pub fn memory(bytes: usize) -> File {
    let dir = numbered_dir();
    let mut options = OpenOptions::new();
    let options = options.read(true).write(true).create_new(true);
    let file = options.open(dir.join("memory")).unwrap();
    fs::remove_dir_all(dir).unwrap();
    file.set_len(bytes as u64).unwrap();
    file
}

/// The contents of a file.
pub fn read(file: &File) -> Vec<u8> {
    let mut bytes = vec![0; file.metadata().unwrap().len() as usize];
    file.read_exact_at(&mut bytes, 0).unwrap();
    bytes
}

/// A decoder with the next message, and not a byte more, so that the one after it is still in the stream.
fn read_one(stream: &mut UnixStream) -> io::Result<MessageDecoder> {
    let mut decoder = MessageDecoder::default();
    let mut length = [0; 4];
    stream.read_exact(&mut length)?;
    let mut body = vec![0; u32::from_le_bytes(length) as usize];
    stream.read_exact(&mut body)?;
    decoder.push(&length);
    decoder.push(&body);
    Ok(decoder)
}

/// The next message after the hello.
pub fn read_message(stream: &mut UnixStream) -> io::Result<FromRenderServer> {
    Ok(read_one(stream)?.next_message().unwrap().unwrap())
}

/// The first message of a presenter has to say that it is the render server.
pub fn read_hello(stream: &mut UnixStream) {
    let hello: Hello = read_one(stream).unwrap().next_message().unwrap().unwrap();
    assert_eq!(hello, Hello::RenderServer);
}

/// Send a message without descriptors.
pub fn say(stream: &mut UnixStream, message: &ToRenderServer) {
    let mut bytes = Vec::new();
    encode(message, &mut bytes);
    stream.write_all(&bytes).unwrap();
}

/// Accept the presenter.
pub fn say_attached(stream: &mut UnixStream) {
    say(stream, &ToRenderServer::Attached);
}

/// Where a compositor listens.
pub struct Fake {
    dir: PathBuf,
    /// The listening socket.
    pub listener: UnixListener,
}

impl Fake {
    /// A socket in a directory of its own.
    pub fn new() -> Self {
        let dir = numbered_dir();
        let listener = UnixListener::bind(dir.join("windowserver.sock")).unwrap();
        listener.set_nonblocking(true).unwrap();
        Self { dir, listener }
    }

    /// The socket's path.
    pub fn path(&self) -> PathBuf {
        self.dir.join("windowserver.sock")
    }

    /// The next connection, waiting up to three seconds for it.
    pub fn accept(&self) -> UnixStream {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            match self.listener.accept() {
                Ok((stream, _)) => {
                    stream.set_nonblocking(false).unwrap();
                    stream
                        .set_read_timeout(Some(Duration::from_secs(3)))
                        .unwrap();
                    return stream;
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    assert!(Instant::now() < deadline, "the presenter did not connect");
                    thread::sleep(Duration::from_millis(5));
                }
                Err(error) => panic!("{error}"),
            }
        }
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// A frame that a presenter announced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Announced {
    /// The buffer it is in.
    pub buffer: BufferId,
    /// Its number.
    pub frame: FrameNumber,
    /// The rows that changed.
    pub rows: Rows,
}

/// A compositor that accepted a presenter, for one window. It answers when the test says so, and keeps a copy of the window as
/// WindowServer does.
pub struct Compositor {
    /// The connection.
    pub stream: UnixStream,
    wid: WindowId,
    size: PixelSize,
    buffers: Vec<(BufferId, File)>,
    made: u64,
    /// The window's pixels.
    pub screen: Vec<u8>,
}

impl Compositor {
    /// Take the next connection's hello and accept it.
    pub fn attach(fake: &Fake, wid: WindowId) -> Self {
        let mut stream = fake.accept();
        read_hello(&mut stream);
        say_attached(&mut stream);
        Self {
            stream,
            wid,
            size: PixelSize::new(0, 0),
            buffers: Vec::new(),
            made: 0,
            screen: Vec::new(),
        }
    }

    /// The next message has to ask for buffers. Returns the size.
    pub fn requested(&mut self) -> PixelSize {
        match read_message(&mut self.stream).unwrap() {
            FromRenderServer::RequestBuffers { wid, size } if wid == self.wid => size,
            other => panic!("{other:?}"),
        }
    }

    /// Send a new pair of buffers.
    pub fn send_buffers(&mut self, size: PixelSize) {
        let stride = RowBytes::packed(size.width);
        let bytes = Rows::all(size).bytes(stride).end;
        let files = [memory(bytes), memory(bytes)];
        let buffers = [self.made + 1, self.made + 2].map(BufferId);
        self.made += 2;
        self.size = size;
        let message = ToRenderServer::WindowBuffers {
            wid: self.wid,
            size,
            stride,
            buffers,
        };
        let descriptors = files
            .each_ref()
            .map(|file| file.try_clone().unwrap().into());
        let mut bytes = Vec::new();
        encode(&message, &mut bytes);
        let sent = send_with_descriptors(&self.stream, &bytes, &descriptors).unwrap();
        self.stream.write_all(&bytes[sent..]).unwrap();
        self.buffers = buffers.into_iter().zip(files).collect();
    }

    /// Refuse to make buffers.
    pub fn refuse_buffers(&mut self, size: PixelSize) {
        let wid = self.wid;
        say(
            &mut self.stream,
            &ToRenderServer::BuffersRefused { wid, size },
        );
    }

    /// Drop the buffers and what was on screen, and say so.
    pub fn drop_buffers(&mut self) {
        self.screen.clear();
        let ids: Vec<_> = self.buffers.drain(..).map(|(id, _)| id).collect();
        let message = ToRenderServer::BuffersDropped {
            wid: self.wid,
            buffers: ids.try_into().unwrap(),
        };
        say(&mut self.stream, &message);
    }

    /// Say that the window is gone.
    pub fn drop_window(&mut self) {
        let wid = self.wid;
        say(&mut self.stream, &ToRenderServer::WindowGone { wid });
    }

    /// The next message has to announce a frame.
    pub fn announced(&mut self) -> Announced {
        match read_message(&mut self.stream).unwrap() {
            FromRenderServer::Flush {
                wid,
                buffer,
                frame,
                rows,
            } if wid == self.wid => Announced {
                buffer,
                frame,
                rows,
            },
            other => panic!("{other:?}"),
        }
    }

    /// Release the buffer of a frame, having taken the frame or not.
    pub fn release(&mut self, announced: Announced, taken: bool) {
        let Announced {
            buffer,
            frame,
            rows,
        } = announced;
        if taken {
            let found = self.buffers.iter().find(|(id, _)| *id == buffer);
            let contents = read(&found.expect("a live buffer").1);
            self.screen.resize(contents.len(), 0);
            let range = rows.bytes(RowBytes::packed(self.size.width));
            self.screen[range.clone()].copy_from_slice(&contents[range]);
        }
        let released = ToRenderServer::BufferReleased {
            wid: self.wid,
            buffer,
            frame,
            taken,
        };
        say(&mut self.stream, &released);
    }
}
