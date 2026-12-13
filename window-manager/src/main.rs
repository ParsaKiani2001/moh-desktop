use gtk4::prelude::*;
use gtk4::{Application, ApplicationWindow, Button, Box, Orientation};
use std::sync::mpsc::{self, Sender};
use std::thread;
use common::{socket_path, HubClient, AppResult};
use serde_json::json;
use log::{info, debug, warn, error};
use common::logging::init_logging;

fn main() -> AppResult<()> {
    init_logging();
    info!("Starting Window‑Manager");

    let app = Application::new(
        Some("com.example.wm"),
        Default::default(),
    );

    let (tx, rx) = mpsc::channel::<String>();
    let app_tx = tx.clone();

    app.connect_activate(move |app| {
        let win = ApplicationWindow::new(app);
        win.set_title(Some("Window Manager"));
        win.set_default_size(600, 400);

        let hbox = Box::new(Orientation::Horizontal, 5);
        win.set_child(Some(&hbox));

        let exit_btn = Button::with_label("Exit");
        hbox.append(&exit_btn);

        let exit_tx = app_tx.clone();

exit_btn.connect_clicked(move |_| {
    debug!("WM exit button clicked");
    send_to_wm(&exit_tx, "system.exit");
});

        win.show();
    });

    let mut hub = HubClient::connect("wm", &socket_path())?;
    hub.register(vec![
        "system.exit",
        "wm.created",
    ])?;

    let hub_tx = tx.clone();
    thread::spawn(move || {
        hub.on_message(move |msg| {
            let serialized = serde_json::to_string(&msg)
                .unwrap_or_default();
            let _ = hub_tx.send(serialized);
        });

        if let Err(e) = hub.start_listener() {
            error!("WM hub listener failed: {}", e);
        }
    });

    app.run();
    Ok(())
}

fn send_to_wm(sender: &Sender<String>, action: &str) {
    let msg = json!({"action": action}).to_string();
    let _ = sender.send(msg);
}
