//! Single-Instance Process Mutex & Focus IPC (Kei OS)
//!
//! Uses a lightweight local loopback socket on port 48992.
//! If another instance is launched, it sends a focus signal to the running instance and exits.

use crossbeam_channel::Sender;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::thread;

pub const VALKYRIE_IPC_PORT: u16 = 48992;

pub struct SingleInstanceGuard {
    _listener_thread: Option<thread::JoinHandle<()>>,
}

impl SingleInstanceGuard {
    pub fn new(wakeup_tx: Sender<()>) -> Result<Self, ()> {
        match TcpListener::bind(("127.0.0.1", VALKYRIE_IPC_PORT)) {
            Ok(listener) => {
                let listener_clone = listener.try_clone().ok();
                let handle = thread::spawn(move || {
                    if let Some(l) = listener_clone {
                        for stream in l.incoming() {
                            if let Ok(mut s) = stream {
                                let mut buf = [0u8; 16];
                                let _ = s.read(&mut buf);
                                let _ = wakeup_tx.send(());
                            }
                        }
                    }
                });

                Ok(Self {
                    _listener_thread: Some(handle),
                })
            }
            Err(_) => {
                // Another instance is already bound. Send focus signal!
                if let Ok(mut stream) = TcpStream::connect(("127.0.0.1", VALKYRIE_IPC_PORT)) {
                    let _ = stream.write_all(b"FOCUS\n");
                }
                eprintln!("[*] Another instance of Valkyrie is already active. Focusing dashboard window.");
                Err(())
            }
        }
    }
}

