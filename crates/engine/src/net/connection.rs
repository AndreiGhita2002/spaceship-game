use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};

/// A reliable, ordered way to exchange messages. Nothing here ever waits.
pub trait Connection {
    fn send(&mut self, message: Vec<u8>);
    /// The next message, if one has arrived.
    fn receive(&mut self) -> Option<Vec<u8>>;
    /// False once it is closed or broken. There may still be messages to receive.
    fn is_open(&self) -> bool;
}

/// Connects a client and a server in the same program.
pub struct Memory {
    sender: Sender<Vec<u8>>,
    receiver: Receiver<Vec<u8>>,
    open: bool,
}

pub fn memory_pair() -> (Memory, Memory) {
    let (to_b, from_a) = channel();
    let (to_a, from_b) = channel();
    let a = Memory { sender: to_b, receiver: from_b, open: true };
    let b = Memory { sender: to_a, receiver: from_a, open: true };
    (a, b)
}

impl Connection for Memory {
    fn send(&mut self, message: Vec<u8>) {
        self.open &= self.sender.send(message).is_ok();
    }

    fn receive(&mut self) -> Option<Vec<u8>> {
        match self.receiver.try_recv() {
            Ok(message) => Some(message),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                self.open = false;
                None
            }
        }
    }

    fn is_open(&self) -> bool {
        self.open
    }
}
