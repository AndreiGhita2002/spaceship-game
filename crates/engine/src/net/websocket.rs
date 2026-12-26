//! WebSockets, because browsers can use them too. See `websocket_web.rs` for their side.

#[cfg(unix)]
use std::os::unix::{
    fs::{FileTypeExt, PermissionsExt},
    net::{UnixListener, UnixStream},
};
use std::{
    io::{self, ErrorKind, Read, Write},
    net::{TcpListener, TcpStream, ToSocketAddrs},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
        mpsc::{Receiver, channel},
    },
    thread,
    time::{Duration, Instant},
};

use tungstenite::{Error, Message, WebSocket, protocol::WebSocketConfig};

use super::{Server, Simulation};

/// Players only send their input.
const MAX_FROM_CLIENT: usize = 16 << 10;
const MAX_FROM_SERVER: usize = 16 << 20;
/// Someone who falls this far behind, in bytes, is dropped.
const MAX_UNSENT: usize = 32 << 20;
const HANDSHAKE_TIME: Duration = Duration::from_secs(5);
/// Connections that can be shaking hands at the same time.
const MAX_HANDSHAKES: usize = 16;

/// Below the WebSocket: a network connection, or a file that programs on the same computer can meet
/// at, which works without any network. Addresses of the second kind start with `unix:`.
enum Stream {
    Tcp(TcpStream),
    #[cfg(unix)]
    Unix(UnixStream),
}

/// Does the same with either kind.
macro_rules! either {
    ($stream:expr, $inner:ident => $result:expr) => {
        match $stream {
            Stream::Tcp($inner) => $result,
            #[cfg(unix)]
            Stream::Unix($inner) => $result,
        }
    };
}

impl Stream {
    fn connect(address: &str) -> io::Result<Self> {
        if let Some(path) = address.strip_prefix("unix:") {
            #[cfg(unix)]
            return UnixStream::connect(path).map(Self::Unix);
            #[cfg(not(unix))]
            return Err(io::Error::new(ErrorKind::Unsupported, path.to_string()));
        }
        let to = address.to_socket_addrs()?.next().ok_or(ErrorKind::NotFound)?;
        TcpStream::connect_timeout(&to, HANDSHAKE_TIME).map(Self::Tcp)
    }

    /// How long to wait for the other side, for the handshake.
    fn set_patience(&self, time: Duration) -> io::Result<()> {
        either!(self, stream => {
            stream.set_read_timeout(Some(time))?;
            stream.set_write_timeout(Some(time))
        })
    }

    /// From now on, never wait.
    fn stop_waiting(&self) -> io::Result<()> {
        if let Self::Tcp(stream) = self {
            stream.set_nodelay(true)?;
        }
        either!(self, stream => stream.set_nonblocking(true))
    }
}

impl Read for Stream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        either!(self, stream => stream.read(buffer))
    }
}

impl Write for Stream {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        either!(self, stream => stream.write(buffer))
    }

    fn flush(&mut self) -> io::Result<()> {
        either!(self, stream => stream.flush())
    }
}

pub struct Socket {
    socket: WebSocket<Stream>,
    open: bool,
}

fn config(max_message: usize) -> WebSocketConfig {
    WebSocketConfig::default()
        .max_message_size(Some(max_message))
        .max_frame_size(Some(max_message))
        .max_write_buffer_size(MAX_UNSENT)
}

impl Socket {
    fn new(socket: WebSocket<Stream>) -> io::Result<Self> {
        socket.get_ref().stop_waiting()?;
        Ok(Self { socket, open: true })
    }

    /// Waits until connected. The address looks like `ws://127.0.0.1:7777` or `unix:/some/file`.
    pub fn connect(address: &str) -> Result<Self, String> {
        let host = address.strip_prefix("ws://").unwrap_or(address).trim_end_matches('/');
        let failed = |e: &dyn std::fmt::Display| format!("could not connect to {host}: {e}");
        let stream = Stream::connect(host).map_err(|e| failed(&e))?;
        stream.set_patience(HANDSHAKE_TIME).map_err(|e| failed(&e))?;
        let url = match host.starts_with("unix:") {
            true => "ws://localhost/".to_string(),
            false => format!("ws://{host}/"),
        };
        let config = Some(config(MAX_FROM_SERVER));
        let (socket, _) =
            tungstenite::client::client_with_config(url, stream, config).map_err(|e| failed(&e))?;
        Self::new(socket).map_err(|e| failed(&e))
    }

    /// Not being able to do more right now is fine.
    fn check(&mut self, result: Result<(), Error>) {
        match result {
            Ok(()) => {}
            Err(Error::Io(e)) if e.kind() == ErrorKind::WouldBlock => {}
            Err(_) => self.open = false,
        }
    }
}

impl super::Connection for Socket {
    fn send(&mut self, message: Vec<u8>) {
        if self.open {
            let result = self.socket.send(Message::binary(message));
            self.check(result);
        }
    }

    fn receive(&mut self) -> Option<Vec<u8>> {
        while self.open {
            match self.socket.read() {
                Ok(Message::Binary(bytes)) => return Some(bytes.to_vec()),
                Ok(_) => {}
                Err(e) => {
                    self.check(Err(e));
                    // Also sends what didn't fit earlier.
                    if self.open {
                        let result = self.socket.flush();
                        self.check(result);
                    }
                    return None;
                }
            }
        }
        None
    }

    fn is_open(&self) -> bool {
        self.open
    }
}

/// Lets players in, on threads of its own.
pub struct Listener {
    address: String,
    connected: Receiver<Socket>,
}

impl Listener {
    /// The address looks like `127.0.0.1:7777` or `unix:/some/file`.
    pub fn new(address: &str) -> io::Result<Self> {
        if let Some(path) = address.strip_prefix("unix:") {
            #[cfg(unix)]
            {
                // Left over from last time. Other kinds of files are not ours to remove.
                if std::fs::symlink_metadata(path).is_ok_and(|file| file.file_type().is_socket()) {
                    std::fs::remove_file(path)?;
                }
                let listener = UnixListener::bind(path)?;
                // Whoever can open the folder may join, like with a port.
                std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o666))?;
                let next = move || listener.accept().map(|(stream, _)| Stream::Unix(stream));
                return Ok(Self::listen(address.to_string(), next));
            }
            #[cfg(not(unix))]
            return Err(io::Error::new(ErrorKind::Unsupported, path.to_string()));
        }
        let listener = TcpListener::bind(address)?;
        let address = format!("ws://{}", listener.local_addr()?);
        let next = move || listener.accept().map(|(stream, _)| Stream::Tcp(stream));
        Ok(Self::listen(address, next))
    }

    fn listen(address: String, next: impl Fn() -> io::Result<Stream> + Send + 'static) -> Self {
        let (sender, connected) = channel();
        let shaking = Arc::new(AtomicUsize::new(0));
        thread::spawn(move || {
            loop {
                let Ok(stream) = next() else {
                    thread::sleep(Duration::from_millis(50));
                    continue;
                };
                if shaking.load(Ordering::Relaxed) >= MAX_HANDSHAKES {
                    continue;
                }
                shaking.fetch_add(1, Ordering::Relaxed);
                let (sender, shaking) = (sender.clone(), shaking.clone());
                thread::spawn(move || {
                    if let Some(socket) = accept(stream) {
                        // Fails only if the server is gone.
                        let _ = sender.send(socket);
                    }
                    shaking.fetch_sub(1, Ordering::Relaxed);
                });
            }
        });
        Self { address, connected }
    }

    /// What to give to `Socket::connect`.
    pub fn address(&self) -> &str {
        &self.address
    }

    /// Whoever connected since last time.
    pub fn accept(&self) -> impl Iterator<Item = Socket> + '_ {
        self.connected.try_iter()
    }
}

fn accept(stream: Stream) -> Option<Socket> {
    stream.set_patience(HANDSHAKE_TIME).ok()?;
    let socket = tungstenite::accept_with_config(stream, Some(config(MAX_FROM_CLIENT))).ok()?;
    Socket::new(socket).ok()
}

impl<S: Simulation> Server<S> {
    /// Runs forever in real time, letting in everyone who connects.
    pub fn run(mut self, listener: Listener) -> ! {
        let tick = Duration::from_secs(1) / S::TICK_RATE;
        let mut next = Instant::now();
        loop {
            for socket in listener.accept() {
                self.add_remote(socket);
            }
            self.tick();
            next += tick;
            match next.checked_duration_since(Instant::now()) {
                Some(early) => thread::sleep(early),
                // Too slow, or the computer was asleep. Don't try to catch up.
                None => next = Instant::now(),
            }
        }
    }
}
