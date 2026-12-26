//! WebSockets in the browser, which can only join.

use std::{cell::RefCell, collections::VecDeque, rc::Rc};

use wasm_bindgen::{JsCast, prelude::Closure};
use web_sys::{BinaryType, MessageEvent, WebSocket};

#[derive(Default)]
struct Received {
    messages: VecDeque<Vec<u8>>,
    /// Sending only works once it is connected.
    unsent: Vec<Vec<u8>>,
    closed: bool,
}

pub struct Socket {
    socket: WebSocket,
    received: Rc<RefCell<Received>>,
    // Called by the browser for as long as they exist.
    _on_open: Closure<dyn FnMut()>,
    _on_message: Closure<dyn FnMut(MessageEvent)>,
    _on_close: Closure<dyn FnMut()>,
}

impl Socket {
    /// Connects in the background. The address looks like `ws://127.0.0.1:7777`.
    pub fn connect(address: &str) -> Result<Self, String> {
        let socket =
            WebSocket::new(address).map_err(|_| format!("'{address}' is not a valid address"))?;
        socket.set_binary_type(BinaryType::Arraybuffer);
        let received = Rc::new(RefCell::new(Received::default()));

        let on_open = Closure::<dyn FnMut()>::new({
            let (socket, received) = (socket.clone(), received.clone());
            move || {
                for message in std::mem::take(&mut received.borrow_mut().unsent) {
                    let _ = socket.send_with_u8_array(&message);
                }
            }
        });
        let on_message = Closure::<dyn FnMut(MessageEvent)>::new({
            let received = received.clone();
            move |event: MessageEvent| {
                if let Ok(buffer) = event.data().dyn_into::<js_sys::ArrayBuffer>() {
                    let bytes = js_sys::Uint8Array::new(&buffer).to_vec();
                    received.borrow_mut().messages.push_back(bytes);
                }
            }
        });
        // Also called after an error.
        let on_close = Closure::<dyn FnMut()>::new({
            let received = received.clone();
            move || received.borrow_mut().closed = true
        });
        socket.set_onopen(Some(on_open.as_ref().unchecked_ref()));
        socket.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
        socket.set_onclose(Some(on_close.as_ref().unchecked_ref()));
        Ok(Self {
            socket,
            received,
            _on_open: on_open,
            _on_message: on_message,
            _on_close: on_close,
        })
    }
}

impl super::Connection for Socket {
    fn send(&mut self, message: Vec<u8>) {
        if self.socket.ready_state() == WebSocket::CONNECTING {
            self.received.borrow_mut().unsent.push(message);
        } else if self.socket.send_with_u8_array(&message).is_err() {
            self.received.borrow_mut().closed = true;
        }
    }

    fn receive(&mut self) -> Option<Vec<u8>> {
        self.received.borrow_mut().messages.pop_front()
    }

    fn is_open(&self) -> bool {
        !self.received.borrow().closed
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        self.socket.set_onopen(None);
        self.socket.set_onmessage(None);
        self.socket.set_onclose(None);
        let _ = self.socket.close();
    }
}
