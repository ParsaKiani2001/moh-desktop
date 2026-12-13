use serde::Deserialize;
use std::fs;
use std::path::Path;
use std::process::Command;
use common::{HubServer, socket_path};
use log::{info, debug, warn, error};
use toml;

#[derive(Debug, Deserialize)]
pub struct Modules {
    pub wallpaper: String,
    pub window_manager: String,
    pub panel: String,
    pub cursor: String,
    pub ui: String,
}
use common::AppResult;
#[derive(Debug, Deserialize)]
pub struct Config {
    pub developer: bool,
    pub modules: Modules,
}

impl Config {
    pub fn load() -> AppResult<Self> {
     let config_paths = [
            Path::new("target/debug/settings/desktop.toml"),
            Path::new("settings/desktop.toml"),
        ];
        let config_path = config_paths
            .iter()
            .find(|path| path.exists())
            .ok_or("Desktop config file not found")?;

        let config_text = if config_path.exists() {
            fs::read_to_string(config_path)?
        } else {
            fs::read_to_string("desktop.toml")?
        };
        let config: Config = toml::from_str(&config_text)?;
        Ok(config)    }
}

fn start_module(path: &str) -> AppResult<u32> {
    if !std::path::Path::new(path).exists() {
        return Err(format!("Module not found: {}", path).into());
    }

    let child = Command::new(path)
        .spawn()
        .map_err(|e| format!("Failed to start {}: {}", path, e))?;

    let pid = child.id();
    info!("[desktop] Started {} (PID: {})", path, pid);

    std::thread::spawn(move || {
        let mut child = child;
        let _ = child.wait();
    });

    Ok(pid)
}

fn main() -> AppResult<()> {
    // Create log directory relative to the current directory
    
    let log_dir = Path::new("target/debug/logs");
    
    std::fs::create_dir_all(log_dir).ok();
    let log_file = log_dir.join("desktop.log");
    unsafe { std::env::set_var("LOG_FILE", log_file.to_str().unwrap()); }
    common::logging::init_logging();

    info!("Starting desktop orchestrator");

    let config = Config::load()?;

    start_module(&config.modules.wallpaper)?;
    start_module(&config.modules.window_manager)?;
    start_module(&config.modules.cursor)?;
    start_module(&config.modules.panel)?;
    start_module(&config.modules.ui)?;

    let mut server = HubServer::new(&socket_path())?;
    server.run(|| {
        info!("[desktop] Shutting down");
        std::process::exit(0);
    })?;

    Ok(())
}
