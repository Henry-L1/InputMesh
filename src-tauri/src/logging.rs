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

/// The tracing targets of the application.
///
/// The library crate is called inputmesh_lib and the binary that starts it is
/// called inputmesh. A filter directive only matches a target when the module
/// path continues with a colon, so both names have to be listed for the events
/// of the application to be recorded.
const CONSOLE_TARGETS: &str = "inputmesh_lib=info,inputmesh=info,warn";
const FILE_TARGETS: &str = "inputmesh_lib=debug,inputmesh=debug,warn";

/// Location of the diagnostic log file.
pub fn log_file_path() -> Option<PathBuf> {
    let project = directories::ProjectDirs::from("com", "InputMesh", "InputMesh")?;
    Some(project.data_dir().join("inputmesh.log"))
}

/// A second copy of the log next to the running program.
///
/// A portable copy of the program lives in a folder that the user may write
/// to. Keeping a copy there makes the log easy to find and to hand over,
/// while the main log stays in the user data directory.
fn portable_log_path() -> Option<PathBuf> {
    let executable = std::env::current_exe().ok()?;
    let directory = executable.parent()?.to_path_buf();
    let probe = directory.join("inputmesh.log");
    match OpenOptions::new().create(true).append(true).open(&probe) {
        Ok(_) => Some(directory),
        Err(_) => None,
    }
}

/// Installs the tracing subscriber.
///
/// The console stream keeps the quieter defaults, while the file records the
/// debug level that is needed to follow the pointer and keyboard routing.
pub fn init() {
    let console_filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| CONSOLE_TARGETS.into());
    let file_filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| FILE_TARGETS.into());

    let console = fmt::layer().with_target(false).compact();

    let mut layers = vec![console.with_filter(console_filter).boxed()];
    let mut paths = Vec::new();
    if let Some(path) = log_file_path() {
        paths.push(path);
    }
    if let Some(directory) = portable_log_path() {
        let path = directory.join("inputmesh.log");
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
    for path in paths {
        if let Some(file) = open_log_file(&path) {
            layers.push(
                fmt::layer()
                    .with_ansi(false)
                    .with_target(false)
                    .compact()
                    .with_writer(Mutex::new(file))
                    .with_filter(file_filter.clone())
                    .boxed(),
            );
        }
    }
    tracing_subscriber::registry().with(layers).init();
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use tracing_subscriber::layer::SubscriberExt;

    struct Buffer(Arc<Mutex<Vec<u8>>>);

    impl Write for Buffer {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl<'a> fmt::MakeWriter<'a> for Buffer {
        type Writer = Buffer;

        fn make_writer(&'a self) -> Self::Writer {
            Buffer(self.0.clone())
        }
    }

    fn captured(filter: &str, emit: impl FnOnce()) -> bool {
        let out = Arc::new(Mutex::new(Vec::new()));
        let subscriber = tracing_subscriber::registry()
            .with(
                fmt::layer()
                    .with_ansi(false)
                    .with_writer(Buffer(out.clone())),
            )
            .with(EnvFilter::new(filter));
        tracing::subscriber::with_default(subscriber, emit);
        !out.lock().unwrap().is_empty()
    }

    #[test]
    fn default_filters_capture_the_own_events() {
        assert!(captured(CONSOLE_TARGETS, || {
            tracing::info!(target: "inputmesh_lib::runtime", "probe")
        }));
        assert!(captured(CONSOLE_TARGETS, || {
            tracing::info!(target: "inputmesh_lib::input::mod", "probe")
        }));
        assert!(captured(CONSOLE_TARGETS, || {
            tracing::info!(target: "inputmesh", "probe")
        }));
        assert!(captured(FILE_TARGETS, || {
            tracing::info!(target: "inputmesh_lib::runtime", "probe")
        }));
        assert!(captured(FILE_TARGETS, || {
            tracing::info!(target: "inputmesh", "probe")
        }));
    }
}
