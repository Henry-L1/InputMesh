//! Process-wide logging setup.
//!
//! The desktop application is started from a window server session, so the
//! standard error stream is not visible anywhere. The same diagnostics are
//! therefore mirrored into a log file inside the application data directory.
//! That file is the first thing to ask for when a field problem has to be
//! reproduced on another computer.

use std::{
    fs::{File, OpenOptions},
    io::Write,
    path::PathBuf,
    sync::Mutex,
};

use tracing_subscriber::{EnvFilter, Layer, fmt, layer::SubscriberExt, util::SubscriberInitExt};

/// The log file is truncated when it grows past this size so that a long
/// running session cannot fill the user's disk.
const MAX_LOG_BYTES: u64 = 4 * 1024 * 1024;

/// Location of the diagnostic log file.
pub fn log_file_path() -> Option<PathBuf> {
    let project = directories::ProjectDirs::from("com", "InputMesh", "InputMesh")?;
    Some(project.data_dir().join("inputmesh.log"))
}

/// Installs the tracing subscriber.
///
/// The console stream keeps the quieter defaults, while the file records the
/// debug level that is needed to follow the pointer and keyboard routing.
pub fn init() {
    let console_filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| "inputmesh=info,warn".into());
    let file_filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| "inputmesh=debug,warn".into());

    let console = fmt::layer().with_target(false).compact();

    let file_layer = log_file_path()
        .and_then(|path| open_log_file(&path))
        .map(|file| {
            fmt::layer()
                .with_ansi(false)
                .with_target(false)
                .compact()
                .with_writer(Mutex::new(file))
        });

    match file_layer {
        Some(file_layer) => {
            tracing_subscriber::registry()
                .with(console.with_filter(console_filter))
                .with(file_layer.with_filter(file_filter))
                .init();
        }
        None => {
            tracing_subscriber::registry()
                .with(console.with_filter(console_filter))
                .init();
        }
    }
}

/// Opens the log file for appending, starting a fresh file when the previous
/// one grew past the size limit.
fn open_log_file(path: &std::path::Path) -> Option<File> {
    if let Ok(metadata) = std::fs::metadata(path)
        && metadata.len() >= MAX_LOG_BYTES
    {
        let _ = std::fs::remove_file(path);
    }
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .ok()?;
    let mut file = file;
    let _ = writeln!(file, "--- InputMesh log started ---");
    Some(file)
}
