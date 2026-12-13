use log::{Record, LevelFilter, Metadata, Log};
use std::sync::Mutex;
use std::fs::OpenOptions;
use chrono::Local;
use std::io::Write;
use std::str::FromStr;

struct FileLogger {
    file: Mutex<std::fs::File>,
    level: LevelFilter,
}

impl Log for FileLogger {
    fn enabled(&self, metadata: &Metadata) -> bool {
        metadata.level() <= self.level
    }

    fn log(&self, record: &Record) {
        if self.enabled(record.metadata()) {
            let mut file = self.file.lock().unwrap();
            let _ = writeln!(file, "{} - {}", record.level(), record.args());
        }
    }

    fn flush(&self) {}
}

use std::path::Path;

pub fn init_logging() {
    // Determine log level from RUST_LOG env var or default to Info
    let level = match std::env::var("RUST_LOG") {
        Ok(s) => match LevelFilter::from_str(&s) {
            Ok(l) => l,
            Err(_) => LevelFilter::Info,
        },
        Err(_) => LevelFilter::Info,
    };

    // Determine log file path
    let log_path = if let Ok(p) = std::env::var("LOG_FILE") {
        Path::new(&p).to_path_buf()
    } else {
        Path::new("desktop.log").to_path_buf()
    };

    // If we are using the default desktop.log, create a timestamped file name
    let log_file = if log_path.file_name().map(|n| n.to_str() == Some("desktop.log")).unwrap_or(false) {
        let now = Local::now();
        let filename = format!(
            "logfile-{}-{}.log",
            now.format("%Y%m%d"),
            now.format("%H%M%S")
        );
        let mut dir = log_path.clone();
        dir.pop(); // remove "desktop.log"
        std::fs::create_dir_all(&dir).ok();
        dir.join(filename)
    } else {
        log_path
    };

    let file = match OpenOptions::new().create(true).append(true).open(&log_file) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("Failed to open log file {}: {}", log_file.display(), e);
            std::process::exit(1);
        }
    };

    let logger = FileLogger {
        file: Mutex::new(file),
        level,
    };

    let _ = log::set_boxed_logger(Box::new(logger));
    log::set_max_level(level);
}
