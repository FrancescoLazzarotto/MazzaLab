//! What a fault leaves behind: a report in a `crashes` folder, for the
//! operator to read and, if they choose, to send. Nothing is ever sent from
//! here. A report has the version, the system, where the program stopped and
//! what it said, and the stack: no show, no file names of the show, no
//! addresses, no names.

use std::backtrace::Backtrace;
use std::panic::PanicHookInfo;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde::Serialize;

static FOLDER: OnceLock<PathBuf> = OnceLock::new();

/// The prefix of a report's name, so that nothing else in the folder is touched.
const PREFIX: &str = "crash-";

/// From now on a panic is written to `folder` before the usual message.
pub fn install(folder: PathBuf) {
    if FOLDER.set(folder).is_err() {
        return;
    }
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Some(folder) = FOLDER.get() {
            let _ = write(folder, info);
        }
        previous(info);
    }));
}

/// The folder the reports go to, if reporting is on.
pub fn folder() -> Option<&'static Path> {
    FOLDER.get().map(PathBuf::as_path)
}

fn report(info: &PanicHookInfo<'_>, backtrace: &Backtrace) -> String {
    let message = info
        .payload()
        .downcast_ref::<&str>()
        .map(|text| (*text).to_owned())
        .or_else(|| info.payload().downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "(no message)".to_owned());
    let place = info
        .location()
        .map(|place| format!("{}:{}", place.file(), place.line()))
        .unwrap_or_else(|| "(unknown)".to_owned());
    let thread = std::thread::current();
    format!(
        "MazzaLab crash report\nversion: {}\nsystem: {} {}\nthread: {}\nwhere: {place}\nmessage: {message}\n\nstack:\n{backtrace}\n",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH,
        thread.name().unwrap_or("(unnamed)"),
    )
}

fn write(folder: &Path, info: &PanicHookInfo<'_>) -> std::io::Result<()> {
    std::fs::create_dir_all(folder)?;
    let text = report(info, &Backtrace::force_capture());
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    // Two faults in a second must not overwrite each other.
    let mut path = folder.join(format!("{PREFIX}{stamp}.txt"));
    let mut n = 1;
    while path.exists() {
        path = folder.join(format!("{PREFIX}{stamp}-{n}.txt"));
        n += 1;
    }
    std::fs::write(path, text)
}

/// A report in the folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Report {
    pub name: String,
    pub bytes: u64,
    /// The first lines that say what happened.
    pub summary: String,
}

/// Whether `name` is the name of a report: no way to reach anything else.
pub fn is_report(name: &str) -> bool {
    name.starts_with(PREFIX)
        && name.ends_with(".txt")
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.'))
}

/// The reports in `folder`, newest first.
pub fn list(folder: &Path) -> Vec<Report> {
    let mut reports: Vec<Report> = std::fs::read_dir(folder)
        .map(|entries| {
            entries
                .flatten()
                .filter_map(|entry| {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    if !is_report(&name) {
                        return None;
                    }
                    let text = std::fs::read_to_string(entry.path()).unwrap_or_default();
                    let summary = text
                        .lines()
                        .filter(|line| line.starts_with("where:") || line.starts_with("message:"))
                        .collect::<Vec<_>>()
                        .join("; ");
                    Some(Report {
                        bytes: entry.metadata().map(|m| m.len()).unwrap_or(0),
                        name,
                        summary,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    // The date is in the name, so the last name is the newest.
    reports.sort_by(|a, b| b.name.cmp(&a.name));
    reports
}

pub fn read(folder: &Path, name: &str) -> Option<String> {
    is_report(name)
        .then(|| std::fs::read_to_string(folder.join(name)).ok())
        .flatten()
}

pub fn remove(folder: &Path, name: &str) -> bool {
    is_report(name) && std::fs::remove_file(folder.join(name)).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_report_by_its_name_can_be_reached() {
        for good in ["crash-20261214-101500.txt", "crash-20261214-101500-2.txt"] {
            assert!(is_report(good), "{good}");
        }
        for bad in [
            "../crash-1.txt",
            "crash-1.txt/..",
            "show.mazzalab",
            "crash-a b.txt",
            "crash-1.json",
            "crash-/x.txt",
        ] {
            assert!(!is_report(bad), "{bad}");
        }
    }

    #[test]
    fn a_panic_writes_a_report_that_is_listed_read_and_removed() {
        let folder = std::env::temp_dir().join(format!("mazzalab-crash-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        // Take the hook for this one panic, by hand, so that the test does not
        // depend on the process-wide one.
        let target = folder.clone();
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let _ = write(&target, info);
        }));
        let _ = std::panic::catch_unwind(|| panic!("the lamp fell"));
        std::panic::set_hook(previous);

        let reports = list(&folder);
        assert_eq!(reports.len(), 1);
        assert!(
            reports[0].summary.contains("the lamp fell"),
            "{}",
            reports[0].summary
        );
        let text = read(&folder, &reports[0].name).unwrap();
        assert!(text.starts_with("MazzaLab crash report\nversion: "));
        assert!(text.contains("stack:"));
        assert!(read(&folder, "../x").is_none());
        assert!(remove(&folder, &reports[0].name));
        assert!(list(&folder).is_empty());
        let _ = std::fs::remove_dir_all(&folder);
    }
}
