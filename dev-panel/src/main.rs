use gtk4::gdk::prelude::*;
use gtk4::{Application, ApplicationWindow, Button, Box, Orientation};
use gtk4::prelude::{
    ApplicationExt,
    ApplicationExtManual,
    GtkWindowExt,
    BoxExt,
    ButtonExt,
    WidgetExt,
    NativeExt,
};
use std::sync::mpsc::{self, Sender};
use std::thread;

use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as X11ConnectionExt;

use common::{socket_path, HubClient, AppResult};
use serde_json::json;
use log::{info, debug, warn, error};
use common::logging::init_logging;

// Helper to send IPC messages
fn send_to_wm(sender: &Sender<String>, action: &str) {
    let msg = json!({"action": action}).to_string();
    let _ = sender.send(msg);
}

fn configure_panel_x11(
    conn: &RustConnection,
    win_id: u32,
    screen_width: u32,
    panel_height: u32,
) -> AppResult<()> {
    let net_wm_state = conn.intern_atom(false, b"_NET_WM_STATE")?.reply()?.atom;
    let net_wm_above = conn.intern_atom(false, b"_NET_WM_STATE_ABOVE")?.reply()?.atom;
    let net_wm_sticky = conn.intern_atom(false, b"_NET_WM_STATE_STICKY")?.reply()?.atom;
    let net_wm_skip_taskbar = conn.intern_atom(false, b"_NET_WM_STATE_SKIP_TASKBAR")?.reply()?.atom;
    let net_wm_skip_pager = conn.intern_atom(false, b"_NET_WM_STATE_SKIP_PAGER")?.reply()?.atom;

    let net_wm_window_type = conn.intern_atom(false, b"_NET_WM_WINDOW_TYPE")?.reply()?.atom;
    let net_wm_window_type_dock = conn.intern_atom(false, b"_NET_WM_WINDOW_TYPE_DOCK")?.reply()?.atom;

    // پنجره از نوع Dock
    conn.change_property32(
        PropMode::REPLACE,
        win_id,
        net_wm_window_type,
        AtomEnum::ATOM,
        &[net_wm_window_type_dock],
    )?;

    // همیشه بالا، روی تمام Workspaceها و بدون Taskbar/Pager
    conn.change_property32(
        PropMode::REPLACE,
        win_id,
        net_wm_state,
        AtomEnum::ATOM,
        &[
            net_wm_above,
            net_wm_sticky,
            net_wm_skip_taskbar,
            net_wm_skip_pager,
        ],
    )?;

    // رزرو فضای بالای صفحه برای پنل
    let strut_partial = conn
        .intern_atom(false, b"_NET_WM_STRUT_PARTIAL")?
        .reply()?
        .atom;

    let strut = conn
        .intern_atom(false, b"_NET_WM_STRUT")?
        .reply()?
        .atom;

    conn.change_property32(
        PropMode::REPLACE,
        win_id,
        strut,
        AtomEnum::CARDINAL,
        &[0, 0, panel_height, 0],
    )?;

    conn.change_property32(
        PropMode::REPLACE,
        win_id,
        strut_partial,
        AtomEnum::CARDINAL,
        &[
            0,
            0,
            panel_height,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            screen_width.saturating_sub(1),
        ],
    )?;

    conn.flush()?;

    Ok(())
}

fn main() -> AppResult<()> {
    init_logging();
    info!("Starting Dev‑Panel");
    // 1. Create GTK app
    let app = Application::new(
        Some("com.example.devpanel"),
        Default::default(),
    );

    let (tx, rx) = mpsc::channel::<String>();

    // Sender clone for GTK activation closure
    let app_tx = tx.clone();

    // 2. Build UI
    app.connect_activate(move |app| {
        info!("Dev-Panel: GTK activate called");
        let win = ApplicationWindow::new(app);
        win.set_title(Some("Dev Panel"));
        info!("Dev-Panel: Window created");
        let display = gtk4::gdk::Display::default().unwrap();
        let monitors = display.monitors();
        let monitor = monitors
    .item(0)
    .expect("No monitor found")
    .downcast::<gtk4::gdk::Monitor>()
    .expect("Invalid monitor");
        let geometry = monitor.geometry();
        let panel_height = 40;
        let screen_width = geometry.width();
        win.set_default_size(screen_width, panel_height);
        win.set_decorated(false);
        win.set_resizable(false);
        win.set_hide_on_close(false);
        let hbox = Box::new(Orientation::Horizontal, 5);
        win.set_child(Some(&hbox));
        let exit_btn = Button::with_label("Exit");
        let term_btn = Button::with_label("Terminal");
        hbox.append(&exit_btn);
        hbox.append(&term_btn);
        // Independent sender for each callback
        let exit_tx = app_tx.clone();
        let terminal_tx = app_tx.clone();

        exit_btn.connect_clicked(move |_| {
            debug!("Exit button clicked");
            if let Ok(mut pub_hub) = HubClient::connect_simple("panel", &socket_path()) {
                let _ = pub_hub.publish("system.exit", serde_json::json!({}));
            } else {
                warn!("Failed to connect to hub for system exit");
            }
        });

        term_btn.connect_clicked(move |_| {
            debug!("Terminal button clicked");
            if let Err(e) = std::process::Command::new("xterm").spawn() {
                warn!("Failed to launch terminal: {}", e);
            }
        });

        win.show();
        info!("Dev-Panel: Window shown");
        let surface = win.surface().expect("Window surface not available");
        // تبدیل Surface به X11 Surface
        let x11_surface = surface.downcast::<gdk4_x11::X11Surface>().expect("Not running on X11");
        // گرفتن X11 Window ID
        let win_id = x11_surface.xid();
        info!("Dev-Panel: X11 Window ID = {}", win_id);
        debug!("Dev Panel X11 Window ID: {}", win_id);
        match RustConnection::connect(None) {
    Ok((conn, _screen_num)) => {
        if let Err(e) = configure_panel_x11(
            &conn,
            win_id as u32,
            screen_width as u32,
            panel_height as u32,
        ) {
            error!("Failed to configure panel X11 properties: {}", e);
        }
    }
    Err(e) => {
        error!("Failed to connect to X11: {}", e);
    }
}
    });

    // 3. Connect to IPC hub
    let mut hub = HubClient::connect("panel", &socket_path())?;
    hub.register(vec![
        "system.exit",
        "open_terminal",
        "panel.redraw",
        "wm.created",
    ])?;

    // 4. Start listener thread
    let hub_tx = tx.clone();

    thread::spawn(move || {
        hub.on_message(move |msg| {
            let serialized = serde_json::to_string(&msg)
                .unwrap_or_default();
            let _ = hub_tx.send(serialized);
        });

        if let Err(e) = hub.start_listener() {
            error!("Hub listener failed: {}", e);
        }
    });

    // 5. GTK loop
    app.run();

    // rx is currently not consumed.
    // Incoming messages need to be dispatched on the GTK main thread.
    Ok(())
}
