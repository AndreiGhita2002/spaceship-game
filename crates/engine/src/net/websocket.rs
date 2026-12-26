//! WebSockets, because browsers can use them too. See `websocket_web.rs` for their side.

use std::{
    io::ErrorKind,
    net::{SocketAddr, TcpListener, TcpStream, ToSocketAddrs},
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

pub struct Socket {
    socket: WebSocket<TcpStream>,
    open: bool,
}

fn config(max_message: usize) -> WebSocketConfig {
    WebSocketConfig::default()
        .max_message_size(Some(max_message))
        .max_frame_size(Some(max_message))
        .max_write_buffer_size(MAX_UNSENT)
}

impl Socket {
    fn new(socket: WebSocket<TcpStream>) -> std::io::Result<Self> {
        let stream = socket.get_ref();
        stream.set_nodelay(true)?;
        stream.set_nonblocking(true)?;
        Ok(Self { socket, open: true })
    }

    /// Waits until connected. The address looks like `ws://127.0.0.1:7777`.
    pub fn connect(address: &str) -> Result<Self, String> {
        let host = address.strip_prefix("ws://").unwrap_or(address).trim_end_matches('/');
        let failed = |e: &dyn std::fmt::Display| format!("could not connect to {host}: {e}");
        let to = host
            .to_socket_addrs()
            .map_err(|e| failed(&e))?
            .next()
            .ok_or_else(|| failed(&"no such address"))?;
        let stream = TcpStream::connect_timeout(&to, HANDSHAKE_TIME).map_err(|e| failed(&e))?;
        stream.set_read_timeout(Some(HANDSHAKE_TIME)).map_err(|e| failed(&e))?;
        let url = format!("ws://{host}/");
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
    address: SocketAddr,
    connected: Receiver<Socket>,
}

impl Listener {
    pub fn new(address: impl ToSocketAddrs) -> std::io::Result<Self> {
        let listener = TcpListener::bind(address)?;
        let address = listener.local_addr()?;
        let (sender, connected) = channel();
        let shaking = Arc::new(AtomicUsize::new(0));
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else {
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
        Ok(Self { address, connected })
    }

    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// Whoever connected since last time.
    pub fn accept(&self) -> impl Iterator<Item = Socket> + '_ {
        self.connected.try_iter()
    }
}

fn accept(stream: TcpStream) -> Option<Socket> {
    stream.set_read_timeout(Some(HANDSHAKE_TIME)).ok()?;
    stream.set_write_timeout(Some(HANDSHAKE_TIME)).ok()?;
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
