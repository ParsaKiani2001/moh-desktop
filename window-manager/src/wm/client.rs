use std::convert::TryInto;

use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ConfigureWindowAux, AtomEnum, InputFocus, ClientMessageEvent};
use x11rb::rust_connection::RustConnection;
use x11rb::protocol::xproto::ConnectionExt;
use common::AppResult;
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ClientState {
    Normal,
    Minimized,
}

pub struct Client {
    pub window: u32,
    pub frame: u32,
    pub x: i16,
    pub y: i16,
    pub width: u16,
    pub height: u16,
    pub state: ClientState,
    pub pid: u32,
    pub focused: bool,
    pub wm_delete_window: u32,
    pub title: String,
}

impl Client {
    pub fn new(
        conn: &RustConnection,
        window: u32,
        wm_delete_window: u32,
    ) -> AppResult<Self> {
        let geom = conn.get_geometry(window)?.reply()?;

        // ✅ Minimum size تعیین کن
        // Fetch WM_NAME property for title
        let pid_val = conn
            .get_property(
                false,
                window,
                conn.intern_atom(false, b"_NET_WM_PID")?.reply()?.atom,
                AtomEnum::CARDINAL,
                0,
                1,
            )?
            .reply()?
            .value
            .chunks_exact(4)
            .next()
            .map(|chunk| {
                let bytes: [u8; 4] = chunk.try_into().unwrap_or([0; 4]);
                u32::from_ne_bytes(bytes)
            })
            .unwrap_or(0);
        let wm_name_atom = conn.intern_atom(false, b"WM_NAME")?.reply()?.atom;
        let name_prop = conn
            .get_property(false, window, wm_name_atom, AtomEnum::STRING, 0, u32::MAX)?
            .reply()?;
        let title = String::from_utf8_lossy(&name_prop.value).to_string();

        let width = geom.width.max(400);
        let height = geom.height.max(300);

        Ok(Self {
            window,
            frame: 0,
            x: geom.x,
            y: geom.y,
            width,
            height,
            state: ClientState::Normal,
            focused: true,
            title,
            wm_delete_window,
            pid: pid_val,
        })
    }

    
pub fn close(&self, conn: &RustConnection) -> AppResult<()> {
    let wm_protocols = conn
        .intern_atom(false, b"WM_PROTOCOLS")?
        .reply()?
        .atom;

    let event = ClientMessageEvent::new(
        32,
        self.window,
        wm_protocols,
        [
            self.wm_delete_window,
            x11rb::CURRENT_TIME,
            0,
            0,
            0,
        ],
    );

    conn.send_event(
        false,
        self.window,
        x11rb::protocol::xproto::EventMask::NO_EVENT,
        event,
    )?;

    conn.flush()?;

    println!("[WM] Sent close request to {}", self.window);

    Ok(())
}


    pub fn minimize(&mut self, conn: &RustConnection) -> AppResult<()> {
        conn.unmap_window(self.frame)?;
        conn.flush()?;
        self.state = ClientState::Minimized;
        println!("[WM] Window {} minimized", self.window);
        Ok(())
    }

    pub fn restore(&mut self, conn: &RustConnection) -> AppResult<()> {
        conn.map_window(self.frame)?;
        conn.flush()?;
        self.state = ClientState::Normal;
        println!("[WM] Window {} restored", self.window);
        Ok(())
    }

    pub fn move_to(&mut self, conn: &RustConnection, x: i16, y: i16) ->AppResult<()> {
        self.x = x;
        self.y = y;

        conn.configure_window(
            self.frame,
            &ConfigureWindowAux::new().x(x as i32).y(y as i32),
        )?;
        conn.flush()?;
        Ok(())
    }

    pub fn resize(
    &mut self,
    conn: &RustConnection,
    width: u16,
    height: u16,
    title_height: u16,
) -> AppResult<()>{
    self.width = width;
    self.height = height;

    conn.configure_window(
        self.frame,
        &ConfigureWindowAux::new()
            .width(width as u32)
            .height((height + title_height) as u32),
    )?;

    conn.configure_window(
        self.window,
        &ConfigureWindowAux::new()
            .x(0)
            .y(0)
            .width(width as u32)
            .height(height as u32),
    )?;

    conn.flush()?;
    Ok(())
}

    pub fn focus(&mut self, conn: &RustConnection) -> AppResult<()> {
        conn.set_input_focus(
            x11rb::protocol::xproto::InputFocus::POINTER_ROOT,
            self.window,
            x11rb::CURRENT_TIME,
        )?;
        conn.flush()?;
        self.focused = true;
        Ok(())
    }
}
