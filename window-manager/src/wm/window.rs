use std::collections::HashMap;
use std::process::exit;
use std::sync::mpsc;
use x11rb::protocol::xproto::ConnectionExt as XprotoConnectionExt;
use x11rb::wrapper::ConnectionExt as WrapperConnectionExt;
use crate::config::Configs;
use crate::theme::Theme;
use crate::wm::client::{Client, ClientState};
use crate::wm::event::{self, WmEvent};
use crate::wm::frame::{Frame, CLOSE_BTN_SIZE, CLOSE_BTN_X, MIN_BTN_SIZE, MIN_BTN_X};
use crate::x11::xserver::XServer;
use common::{HubClient, IncomingMessage};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{AtomEnum, ConfigureWindowAux, StackMode};
use common::AppResult;
struct DragState {
    active: bool,
    client_window: u32,
    start_root_x: i16,  // absolute root coordinates
    start_root_y: i16,
    orig_x: i16,
    orig_y: i16,
}

pub struct WindowManager {
    x: XServer,
    config: Configs,
    theme: Theme,
    hub: Option<HubClient>,
    clients: HashMap<u32, Client>,
    window_to_client: HashMap<u32, u32>,
    frames: HashMap<u32, Frame>,
    wm_delete_window: u32,
    drag: DragState,
}

impl WindowManager {
    pub fn new(
        config: Configs,
        theme: Theme,
        hub: HubClient,
    ) ->AppResult<Self> {
        let x = XServer::connect()?;
        println!("[WM] Connected to X server ({}x{})", x.width, x.height);

        let wm_delete_window = x.conn
            .intern_atom(false, b"WM_DELETE_WINDOW")?
            .reply()?
            .atom;

        println!("[WM] Initialized with theme: titlebar_height={}", theme.titlebar_height);

        Ok(Self {
            x,
            config,
            theme,
            hub: Some(hub),
            clients: HashMap::new(),
            window_to_client: HashMap::new(),
            frames: HashMap::new(),
            wm_delete_window,
            drag: DragState {
                active: false,
                client_window: 0,
                start_root_x: 0,
                start_root_y: 0,
                orig_x: 0,
                orig_y: 0,
            },
        })
    }

    fn is_desktop_window(&self, window: u32) -> bool {
        let net_wm_window_type = self.x.conn
            .intern_atom(false, b"_NET_WM_WINDOW_TYPE")
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| r.atom);

        let desktop_type = self.x.conn
            .intern_atom(false, b"_NET_WM_WINDOW_TYPE_DESKTOP")
            .ok()
            .and_then(|c| c.reply().ok())
            .map(|r| r.atom);

        let (type_atom, desktop_atom) = match (net_wm_window_type, desktop_type) {
            (Some(t), Some(d)) => (t, d),
            _ => return false,
        };

        let reply = self.x.conn
            .get_property(false, window, type_atom, AtomEnum::ATOM, 0, 1)
            .ok()
            .and_then(|c| c.reply().ok());

        let reply = match reply {
            Some(r) => r,
            None => return false,
        };

        if reply.value.is_empty() || reply.value.len() < 4 {
            return false;
        }

        let atom_value = u32::from_ne_bytes([
            reply.value[0],
            reply.value[1],
            reply.value[2],
            reply.value[3],
        ]);

        atom_value == desktop_atom
    }

    fn map_client(&mut self, window: u32) -> AppResult<()> {
        if let Some(client) = self.clients.get_mut(&window) {
            client.restore(&self.x.conn)?;
            return Ok(());
        }

        println!("[WM] Creating new client for window {}", window);

        let mut client = Client::new(&self.x.conn, window, self.wm_delete_window)?;

        let offset = (self.clients.len() as i16 * 30) % 200;
        client.x = 100 + offset;
        client.y = 100 + offset;

        let frame = Frame::new(
            &self.x.conn,
            self.x.root,
            window,
            client.x,
            client.y,
            client.width,
            client.height,
            self.theme.clone(),
        )?;

        client.frame = frame.window;
        // In the title bar we currently draw the placeholder "Window {}".
        // To show the real application name we need to ask the window manager
        // for its WM_NAME/WM_CLASS.
        // We already have the WM_CLASS in the Client struct: `client.title`.
        // But we didn't store it.
        // Let's extend Client to store a title field and fill it when mapping.
        // For now, modify the draw call to use client.title if available, else fallback.
        // We'll modify the Client struct later.
        // Keep the existing frame.draw call as is.

        let wm_protocols = self.x.conn
            .intern_atom(false, b"WM_PROTOCOLS")?
            .reply()?
            .atom;
        self.x.conn.change_property32(
            x11rb::protocol::xproto::PropMode::REPLACE,
            window,
            wm_protocols,
            AtomEnum::ATOM,
            &[self.wm_delete_window],
        )?;

        self.window_to_client.insert(frame.window, window);
        self.window_to_client.insert(frame.title_bar, window);
        self.frames.insert(window, frame);

        client.focus(&self.x.conn)?;
        self.clients.insert(window, client);
        println!("[WM] Client {} mapped with frame", window);

        Ok(())
    }

    fn close_client(&mut self, window: u32) -> AppResult<()> {
        if let Some(client) = self.clients.get(&window) {
            client.close(&self.x.conn)?;
        }
        Ok(())
    }

    fn minimize_client(&mut self, window: u32) -> AppResult<()> {
        if let Some(client) = self.clients.get_mut(&window) {
            client.minimize(&self.x.conn)?;
        }
        Ok(())
    }

    // Bring frame to top
    fn raise_client(&mut self, client_window: u32) -> AppResult<()>{
        if let Some(frame) = self.frames.get(&client_window) {
            self.x.conn.configure_window(
                frame.window,
                &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE),
            )?;
            self.x.conn.flush()?;
        }
        Ok(())
    }

    // Start dragging
    fn start_drag(&mut self, client_window: u32, root_x: i16, root_y: i16) {
        if let Some(client) = self.clients.get(&client_window) {
            self.drag.active = true;
            self.drag.client_window = client_window;
            self.drag.start_root_x = root_x;
            self.drag.start_root_y = root_y;
            self.drag.orig_x = client.x;
            self.drag.orig_y = client.y;
            println!(
                "[WM] Starting drag for {} at root ({},{})",
                client_window, root_x, root_y
            );
        }
    }

    fn handle_drag_motion(&mut self, root_x: i16, root_y: i16) {
        if !self.drag.active {
            return;
        }

        if let Some(client) = self.clients.get_mut(&self.drag.client_window) {
            let dx = root_x - self.drag.start_root_x;
            let dy = root_y - self.drag.start_root_y;

            let new_x = self.drag.orig_x + dx;
            let new_y = self.drag.orig_y + dy;

            println!(
                "[WM] Drag motion: delta=({},{}) new_pos=({},{})",
                dx, dy, new_x, new_y
            );

            if let Err(e) = client.move_to(&self.x.conn, new_x, new_y) {
                eprintln!("[WM] Move error: {}", e);
            }
        }
    }

    fn end_drag(&mut self) {
        if self.drag.active {
            println!("[WM] Drag ended");
            self.drag.active = false;
        }
    }

    fn handle_title_bar_click(
        &mut self,
        window: u32,
        event_x: i16,
        root_x: i16,
        root_y: i16,
    ) -> AppResult<()> {
        let client_window = match self.window_to_client.get(&window) {
            Some(&w) => w,
            None => return Ok(()),
        };

        println!(
            "[WM] Title bar click: event_x={}, root=({},{})",
            event_x, root_x, root_y
        );

        // Bring to front and set focus
        self.raise_client(client_window)?;
        if let Some(client) = self.clients.get_mut(&client_window) {
            let _ = client.focus(&self.x.conn);
        }

        // Close button
        if event_x >= CLOSE_BTN_X as i16 && event_x <= (CLOSE_BTN_X + CLOSE_BTN_SIZE) as i16 {
            println!("[WM] Close button for {}", client_window);
            self.close_client(client_window)?;
            return Ok(());
        }

        // Minimize button
        if event_x >= MIN_BTN_X as i16 && event_x <= (MIN_BTN_X + MIN_BTN_SIZE) as i16 {
            println!("[WM] Minimize button for {}", client_window);
            self.minimize_client(client_window)?;
            return Ok(());
        }

        // Start drag
        self.start_drag(client_window, root_x, root_y);

        Ok(())
    }

    pub fn run(&mut self) -> AppResult<()> {
        println!("[WM] Entering event loop");

        let (tx, rx) = mpsc::channel::<IncomingMessage>();

        if let Some(hub) = &self.hub {
            hub.on_message(move |msg: IncomingMessage| {
                let _ = tx.send(msg.clone());
            });
            hub.start_listener()?;
        }

        loop {
            while let Ok(msg) = rx.try_recv() {
                let topic = msg.topic.as_str();
                match topic {
                    "system.exit" => exit(0),
                    "window.close_request" => {
                        let id = msg
                            .payload
                            .get("id")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(0) as u32;
                        let _ = self.close_client(id);
                    }
                    "window.minimize_request" => {
                        let id = msg
                            .payload
                            .get("id")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(0) as u32;
                        let _ = self.minimize_client(id);
                    }
                    "window.maximize_request" => {
                        let id = msg
                            .payload
                            .get("id")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(0) as u32;
                        if let Some(client) = self.clients.get_mut(&id) {
                            let _ = client.resize(
    &self.x.conn,
    self.x.width,
    self.x.height - self.theme.titlebar_height,
    self.theme.titlebar_height,
);
                        }
                    }
                    "window.focus_request" => {
                        let id = msg
                            .payload
                            .get("id")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(0) as u32;
                        let _ = self.raise_client(id);
                        if let Some(client) = self.clients.get_mut(&id) {
                            let _ = client.focus(&self.x.conn);
                        }
                    }
                    _ => {}
                }
            }

            let event = self.x.conn.wait_for_event()?;

            match event::parse(event) {
                WmEvent::MapRequest(window) => {
                    if self.is_desktop_window(window) {
                        println!("[WM] Ignoring desktop window {}", window);
                        let _ = self.x.conn.map_window(window);
                        let _ = self.x.conn.flush();
                        continue;
                    }

                    println!("[WM] MapRequest for {}", window);
                    if let Err(e) = self.map_client(window) {
                        eprintln!("[WM] Failed to map client: {}", e);
                    }
                }
                WmEvent::UnmapNotify(window) => {
                    println!("[WM] UnmapNotify for {}", window);
                    if let Some(client) = self.clients.get_mut(&window) {
                        client.state = ClientState::Minimized;
                    }
                }
                WmEvent::DestroyNotify(window) => {
                    println!("[WM] DestroyNotify for {}", window);
                    if let Some(client) = self.clients.remove(&window) {
                        let _ = self.x.conn.destroy_window(client.frame);
                        let _ = self.x.conn.flush();
                        self.window_to_client.retain(|_, v| *v != window);
                        self.frames.remove(&window);
                    }
                }
                WmEvent::ButtonPress {
                    x,
                    y,
                    root_x,
                    root_y,
                    button,
                } => {
                    if button != 1 {
                        continue;
                    }

                    println!(
                        "[WM] ButtonPress at event=({},{}) root=({},{})",
                        x, y, root_x, root_y
                    );

                    for (&win, &client_win) in self.window_to_client.iter() {
                        if let Some(frame) = self.frames.get(&client_win) {
                            if frame.title_bar == win {
                                self.handle_title_bar_click(win, x, root_x, root_y)?;
                                break;
                            }
                        }
                    }
                }
                WmEvent::MotionNotify { root_x, root_y, .. } => {
                    self.handle_drag_motion(root_x, root_y);
                }
                WmEvent::ButtonRelease { .. } => {
                    self.end_drag();
                }
                WmEvent::Expose(window) => {
                    for (&client_win, frame) in self.frames.iter() {
                        if frame.title_bar == window {
                        if let Some(client) = self.clients.get(&client_win) {
                            let title = &client.title;
                            if title.is_empty() {
                                let _ = frame.draw(&self.x.conn, &format!("Window {}", client_win));
                            } else {
                                let _ = frame.draw(&self.x.conn, title);
                            }
                        } else {
                            let _ = frame.draw(&self.x.conn, &format!("Window {}", client_win));
                        }
                            break;
                        }
                    }
                }
                WmEvent::ConfigureRequest {
                    window,
                    x,
                    y,
                    width,
                    height,
                } => {
                    println!(
                        "[WM] ConfigureRequest for {} ({}x{} at {},{})",
                        window, width, height, x, y
                    );

                    if let Some(client) = self.clients.get_mut(&window) {
                        let new_width = width.max(200);
                        let new_height = height.max(150);

                        client.width = new_width;
                        client.height = new_height;

                        let title_height = self.theme.titlebar_height;

                        if let Err(e) = self.x.conn.configure_window(
                            window,
                            &ConfigureWindowAux::new()
                                .x(0)
                                .y(title_height as i32)
                                .width(new_width as u32)
                                .height(new_height as u32),
                        ) {
                            eprintln!("[WM] Client resize error: {}", e);
                        }

                        let _ = self.x.conn.flush();
                    } else {
                        let _ = self.x.conn.configure_window(
                            window,
                            &ConfigureWindowAux::new()
                                .x(x as i32)
                                .y(y as i32)
                                .width(width as u32)
                                .height(height as u32),
                        );
                        let _ = self.x.conn.flush();
                    }
                }
                WmEvent::Unknown => {}
                _ => {}
            }
        }
    }
}
