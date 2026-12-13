use std::collections::HashMap;
#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};

#[cfg(windows)]
use std::net::{TcpListener as UnixListener, TcpStream as UnixStream};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};
use serde::{Serialize, Deserialize};
use crate::wm::client::Client;

/// Represents a window entry managed by the controller.
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct WindowInfo {
    pub id: u32,
    pub title: String,
    pub focused: bool,
    pub state: String, // "normal" | "minimized"
    pub pid: u32,
}

/// The core controller: keeps a list of windows and exposes an IPC socket.
pub struct Controller {
    pub windows: Arc<Mutex<HashMap<u32, WindowInfo>>>,
    pub socket_path: String,
}

impl Controller {
    pub fn new(socket_path: &str) -> Self {
        Self {
            windows: Arc::new(Mutex::new(HashMap::new())),
            socket_path: socket_path.to_string(),
        }
    }

    /// Start listening on the Unix domain socket.
    #[cfg(unix)] pub fn serve(&self) -> std::io::Result<()> {
        // Remove old socket if it exists.
        let _ = std::fs::remove_file(&self.socket_path);
        let listener = UnixListener::bind(&self.socket_path)?;
        for stream in listener.incoming() {
            if let Ok(mut stream) = stream {
                let windows = self.windows.clone();
                std::thread::spawn(move || {
                    if let Err(e) = handle_connection(&mut stream, &windows) {
                        eprintln!("IPC error: {}", e);
                    }
                });
            }
        }
        Ok(())
    }

    /// Helper to register a newly mapped client.
    pub fn add_client(&self, client: &Client) {
        let mut win_map = self.windows.lock().unwrap();
        let info = WindowInfo {
            id: client.window,
            title: client.title.clone(),
            focused: client.focused,
            state: if client.state == crate::wm::client::ClientState::Normal {
                "normal".into()
            } else {
                "minimized".into()
            },
            pid: client.pid,
        };
        win_map.insert(client.window, info);
    }

#[cfg(windows)] pub fn serve(&self) -> std::io::Result<()> {
    Ok(())
}
}

fn handle_connection(stream: &mut UnixStream, windows: &Arc<Mutex<HashMap<u32, WindowInfo>>>) -> std::io::Result<()> {
    let mut buffer = [0u8; 4096];
    let n = stream.read(&mut buffer)?;
    let request: serde_json::Value = serde_json::from_slice(&buffer[..n])?;
    let mut resp = serde_json::Map::new();

    match request.get("action").and_then(|a| a.as_str()) {
        Some("list") => {
            let list: Vec<WindowInfo> = {
                let win_map = windows.lock().unwrap();
                win_map.values().cloned().collect()
            };
            resp.insert("windows".into(), serde_json::to_value(list).unwrap());
        }
        Some("close") => {
            if let Some(id) = request.get("id").and_then(|v| v.as_u64()) {
                let mut win_map = windows.lock().unwrap();
                win_map.remove(&(id as u32));
                resp.insert("status".into(), "closed".into());
            }
        }
        Some("minimize") => {
            if let Some(id) = request.get("id").and_then(|v| v.as_u64()) {
                let mut win_map = windows.lock().unwrap();
                if let Some(win) = win_map.get_mut(&(id as u32)) {
                    win.state = "minimized".into();
                    resp.insert("status".into(), "minimized".into());
                }
            }
        }
        Some("restore") => {
            if let Some(id) = request.get("id").and_then(|v| v.as_u64()) {
                let mut win_map = windows.lock().unwrap();
                if let Some(win) = win_map.get_mut(&(id as u32)) {
                    win.state = "normal".into();
                    resp.insert("status".into(), "restored".into());
                }
            }
        }
        _ => {
            resp.insert("error".into(), "unknown action".into());
        }
    }

    let resp_bytes = serde_json::to_vec(&serde_json::Value::Object(resp))?;
    stream.write_all(&resp_bytes)?;
    Ok(())
}

