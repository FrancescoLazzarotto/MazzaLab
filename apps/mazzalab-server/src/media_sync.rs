//! A hot backup needs the same media files as the main server. It fetches
//! them over the main server's HTTP API, into a folder of its own, laid out
//! the way the show names them.

use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use mazzalab_core::CueId;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;

use crate::actor::{NoticeLevel, ShowHandle};
use crate::media_manage;

/// The main server, as `host:port` and the query that carries its passcode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Remote {
    host: String,
    query: String,
}

impl Remote {
    /// Reads an address like `http://10.0.0.2:53080/?passcode=1234`. Only
    /// plain HTTP, which is what the server speaks.
    pub fn parse(url: &str) -> Option<Self> {
        let (base, query) = url.split_once('?').unwrap_or((url, ""));
        let base = base.strip_prefix("http://").unwrap_or(base);
        if base.contains("://") {
            return None;
        }
        let host = base.split('/').next()?.trim();
        if host.is_empty() {
            return None;
        }
        Some(Self {
            host: host.to_owned(),
            query: query.to_owned(),
        })
    }

    fn target(&self, cue: CueId) -> String {
        let mut target = format!("/api/cue-media?cue={cue}");
        if !self.query.is_empty() {
            target.push('&');
            target.push_str(&self.query);
        }
        target
    }
}

/// What fetching one file came to.
#[derive(Debug, PartialEq, Eq)]
pub enum Fetched {
    Downloaded(u64),
    /// A file of the same length was already there.
    UpToDate,
}

/// A file path a show can name safely inside a folder: relative, going
/// nowhere above it.
pub fn stays_inside(file: &Path) -> bool {
    !file.as_os_str().is_empty()
        && file
            .components()
            .all(|part| matches!(part, Component::Normal(_) | Component::CurDir))
}

/// Fetches the file of `cue` from the main server to `dest`, unless a file
/// of the same length is there.
pub async fn fetch(remote: &Remote, cue: CueId, dest: &Path) -> Result<Fetched, String> {
    let error = |what: &str, cause: &dyn std::fmt::Display| format!("{what}: {cause}");
    let stream = TcpStream::connect(&remote.host)
        .await
        .map_err(|cause| error("cannot reach the main server", &cause))?;
    let mut stream = BufReader::new(stream);
    let request = format!(
        "GET {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n",
        remote.target(cue),
        remote.host
    );
    stream
        .write_all(request.as_bytes())
        .await
        .map_err(|cause| error("request not sent", &cause))?;

    let mut line = String::new();
    stream
        .read_line(&mut line)
        .await
        .map_err(|cause| error("no answer", &cause))?;
    let status = line
        .split_whitespace()
        .nth(1)
        .unwrap_or_default()
        .to_owned();
    if status != "200" {
        return Err(format!("the main server answered {status}"));
    }
    let mut length = None;
    loop {
        line.clear();
        let read = stream
            .read_line(&mut line)
            .await
            .map_err(|cause| error("answer cut short", &cause))?;
        let header = line.trim_end();
        if read == 0 || header.is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':') {
            match name.trim().to_ascii_lowercase().as_str() {
                "content-length" => length = value.trim().parse::<u64>().ok(),
                "transfer-encoding" => return Err("answer in chunks is not supported".into()),
                _ => {}
            }
        }
    }
    let length = length.ok_or("the main server did not say how long the file is")?;
    if tokio::fs::metadata(dest)
        .await
        .is_ok_and(|meta| meta.is_file() && meta.len() == length)
    {
        return Ok(Fetched::UpToDate);
    }

    if let Some(folder) = dest.parent() {
        tokio::fs::create_dir_all(folder)
            .await
            .map_err(|cause| error("cannot make the folder", &cause))?;
    }
    let mut partial = dest.as_os_str().to_owned();
    partial.push(".part");
    let partial = PathBuf::from(partial);
    let copied = copy_exactly(&mut stream, &partial, length).await;
    match copied {
        Ok(()) => tokio::fs::rename(&partial, dest)
            .await
            .map(|()| Fetched::Downloaded(length))
            .map_err(|cause| error("cannot place the file", &cause)),
        Err(cause) => {
            let _ = tokio::fs::remove_file(&partial).await;
            Err(cause)
        }
    }
}

async fn copy_exactly(
    from: &mut (impl tokio::io::AsyncRead + Unpin),
    to: &Path,
    length: u64,
) -> Result<(), String> {
    let mut file = tokio::fs::File::create(to)
        .await
        .map_err(|cause| format!("cannot write the file: {cause}"))?;
    let copied = tokio::io::copy(&mut from.take(length), &mut file)
        .await
        .map_err(|cause| format!("download interrupted: {cause}"))?;
    if copied != length {
        return Err(format!("download cut short at {copied} of {length} bytes"));
    }
    file.flush()
        .await
        .map_err(|cause| format!("cannot write the file: {cause}"))
}

/// Brings every media file of the show the backup follows into `base`.
/// Reports on the result as a notice.
pub async fn sync(url: String, handle: ShowHandle, base: PathBuf, running: Arc<AtomicBool>) {
    if running.swap(true, Ordering::SeqCst) {
        return;
    }
    run(&url, &handle, &base).await;
    running.store(false, Ordering::SeqCst);
}

async fn run(url: &str, handle: &ShowHandle, base: &Path) {
    let Some(remote) = Remote::parse(url) else {
        return;
    };
    let Some(snapshot) = handle.snapshot().await else {
        return;
    };
    let mut seen = std::collections::HashSet::new();
    let (mut downloaded, mut bytes) = (0_usize, 0_u64);
    let mut failed: Vec<String> = Vec::new();
    for reference in media_manage::references(&snapshot.workspace) {
        if !seen.insert(reference.file.clone()) {
            continue;
        }
        let name = media_manage::portable(&reference.file);
        if !stays_inside(&reference.file) {
            // Outside the show's folder: it cannot be put in place here.
            if !media_manage::resolve(base, &reference.file).is_file() {
                failed.push(name);
            }
            continue;
        }
        let dest = base.join(&reference.file);
        match fetch(&remote, reference.cue, &dest).await {
            Ok(Fetched::Downloaded(size)) => {
                downloaded += 1;
                bytes += size;
            }
            Ok(Fetched::UpToDate) => {}
            Err(cause) => {
                tracing::warn!(file = %name, %cause, "media not fetched");
                failed.push(name);
            }
        }
    }
    if downloaded > 0 {
        handle.notify(
            NoticeLevel::Info,
            format!(
                "Media from the main server: {downloaded} file(s), {} MB.",
                bytes.div_ceil(1_000_000)
            ),
        );
    }
    if !failed.is_empty() {
        let shown: Vec<&str> = failed.iter().take(3).map(String::as_str).collect();
        handle.notify(
            NoticeLevel::Warning,
            format!(
                "{} media file(s) could not be fetched from the main server ({}{}).",
                failed.len(),
                shown.join(", "),
                if failed.len() > shown.len() {
                    ", …"
                } else {
                    ""
                }
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_main_servers_address_gives_host_and_passcode() {
        let remote = Remote::parse("http://10.0.0.2:53080/?passcode=1234").unwrap();
        assert_eq!(remote.host, "10.0.0.2:53080");
        let cue = CueId::default();
        assert!(
            remote
                .target(cue)
                .ends_with(&format!("cue={cue}&passcode=1234"))
        );
        assert_eq!(Remote::parse("10.0.0.2:53080").unwrap().query, "");
        assert!(Remote::parse("https://main:1").is_none());
    }

    #[test]
    fn only_paths_inside_the_folder_are_written() {
        assert!(stays_inside(Path::new("media/a.wav")));
        assert!(stays_inside(Path::new("./media/a.wav")));
        assert!(!stays_inside(Path::new("../a.wav")));
        assert!(!stays_inside(Path::new("media/../../a.wav")));
        assert!(!stays_inside(Path::new("")));
        #[cfg(windows)]
        assert!(!stays_inside(Path::new("C:/a.wav")));
        #[cfg(not(windows))]
        assert!(!stays_inside(Path::new("/etc/a.wav")));
    }
}
