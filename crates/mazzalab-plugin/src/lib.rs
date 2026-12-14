//! Plugins for MazzaLab, version 1 of the API.
//!
//! A plugin is a folder in `plugins/` beside the show with a `plugin.json`
//! manifest. What it can add, in this version:
//!
//! * **panels**: a page of its own (HTML, scripts, styles) that the interface
//!   shows in the side bar, in a sandbox that reaches the show only through
//!   what the manifest asks for;
//! * **devices**: descriptions of devices that Network cues can send to
//!   (`docs/protocols/device.schema.json`).
//!
//! Cue types and output backends are not part of version 1: a program that
//! needs them talks to the server through its client API from another
//! process, where a crash cannot reach the show.
//!
//! The manifest lists every file of the plugin with its SHA-256, so that a
//! changed file is noticed, and may carry an Ed25519 signature over those
//! hashes and what the plugin asks for. A plugin is *trusted* when it is
//! signed with a key the operator listed in `plugins/trusted-keys.txt`; only
//! trusted plugins may ask for the right to control the show.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// The version of the plugin API this build speaks.
pub const API_VERSION: u32 = 1;

/// The name of a manifest.
pub const MANIFEST: &str = "plugin.json";

/// The file of public keys (hex, one a line, `#` for comments) whose plugins
/// are trusted.
pub const TRUSTED_KEYS: &str = "trusted-keys.txt";

const MAGIC: &str = "mazzalab-plugin 1";

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Invalid(String),
    #[error("{path}: {source}")]
    Io {
        path: String,
        source: std::io::Error,
    },
}

fn invalid(message: impl Into<String>) -> Error {
    Error::Invalid(message.into())
}

fn io(path: &Path, source: std::io::Error) -> Error {
    Error::Io {
        path: path.display().to_string(),
        source,
    }
}

/// What a plugin may ask the interface to let it do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    /// Send commands to the show (GO, stop...). Only for a trusted plugin.
    Control,
}

impl Permission {
    fn name(self) -> &'static str {
        match self {
            Permission::Control => "control",
        }
    }
}

/// A page the interface shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Panel {
    pub id: String,
    pub title: String,
    /// The page to load, one of the plugin's files.
    pub entry: String,
}

/// A key and what it signed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signed {
    /// The public key, 64 hex digits.
    pub key: String,
    /// The signature, 128 hex digits.
    pub sig: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    /// The API version the plugin was written for.
    pub api: u32,
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub author: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub panels: Vec<Panel>,
    /// Device descriptions, as paths of files of the plugin.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub devices: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub permissions: Vec<Permission>,
    /// Every file but the manifest, with its SHA-256 in hex.
    #[serde(default)]
    pub files: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature: Option<Signed>,
}

impl Manifest {
    /// What a signature covers, as text that does not depend on how the
    /// manifest happens to be written: what the plugin is, what it asks for
    /// and every file's hash.
    pub fn signed_text(&self) -> String {
        let mut text = format!(
            "{MAGIC}\nid {}\nversion {}\napi {}\n",
            self.id, self.version, self.api
        );
        let mut permissions: Vec<_> = self.permissions.iter().map(|p| p.name()).collect();
        permissions.sort_unstable();
        for permission in permissions {
            let _ = writeln!(text, "permission {permission}");
        }
        for panel in &self.panels {
            let _ = writeln!(text, "panel {}\t{}\t{}", panel.id, panel.title, panel.entry);
        }
        for device in &self.devices {
            let _ = writeln!(text, "device {device}");
        }
        for (path, hash) in &self.files {
            let _ = writeln!(text, "file {path}\t{hash}");
        }
        text
    }

    /// Whether the manifest is well formed, whatever the files say.
    pub fn check(&self) -> Result<(), Error> {
        if self.api != API_VERSION {
            return Err(invalid(format!(
                "it is written for plugin API {}, and this is version {API_VERSION}",
                self.api
            )));
        }
        if !sound_id(&self.id) {
            return Err(invalid(
                "the id may only have letters, digits, - _ and ., and cannot start with a dot",
            ));
        }
        if self.name.trim().is_empty() || self.version.trim().is_empty() {
            return Err(invalid("a name and a version are needed"));
        }
        let plain = |text: &str| !text.contains(['\n', '\r', '\t']);
        if !plain(&self.version) {
            return Err(invalid("the version is one line"));
        }
        for panel in &self.panels {
            if !sound_id(&panel.id) || panel.title.trim().is_empty() || !plain(&panel.title) {
                return Err(invalid(format!(
                    "the panel {:?} needs an id of letters and digits and a one-line title",
                    panel.id
                )));
            }
            if !self.files.contains_key(&panel.entry) {
                return Err(invalid(format!(
                    "the panel {} opens {}, which is not among the files",
                    panel.id, panel.entry
                )));
            }
        }
        for device in &self.devices {
            if !self.files.contains_key(device) {
                return Err(invalid(format!(
                    "the device description {device} is not among the files"
                )));
            }
        }
        for path in self.files.keys().chain(&self.devices) {
            if !sound_path(path) {
                return Err(invalid(format!(
                    "{path:?} is not a path inside the plugin (use / and no ..)"
                )));
            }
        }
        for hash in self.files.values() {
            if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(invalid("a file's hash is 64 hex digits"));
            }
        }
        Ok(())
    }
}

fn sound_id(id: &str) -> bool {
    !id.is_empty()
        && !id.starts_with('.')
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

fn sound_path(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.contains(['\\', '\n', '\t', ':'])
        && path != MANIFEST
        && path
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut out, byte| {
        let _ = write!(out, "{byte:02x}");
        out
    })
}

fn unhex<const N: usize>(text: &str) -> Option<[u8; N]> {
    if text.len() != N * 2 || !text.is_ascii() {
        return None;
    }
    let mut out = [0_u8; N];
    for (byte, pair) in out.iter_mut().zip(text.as_bytes().chunks(2)) {
        *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    Some(out)
}

fn hash_of(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// How far a plugin can be relied on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trust {
    /// No signature: its files are what the manifest says, nothing more.
    Unsigned,
    /// Signed, with a key the operator has not listed.
    Untrusted,
    /// Signed with a listed key.
    Trusted,
}

/// A plugin that was read and checked.
#[derive(Debug, Clone)]
pub struct Plugin {
    pub manifest: Manifest,
    pub folder: PathBuf,
    pub trust: Trust,
}

impl Plugin {
    /// A file of the plugin, read and checked against its hash again so that
    /// one changed after loading is never served.
    pub fn read(&self, path: &str) -> Result<Vec<u8>, Error> {
        let expected = self
            .manifest
            .files
            .get(path)
            .ok_or_else(|| invalid(format!("{path} is not one of the plugin's files")))?;
        let full = self.folder.join(path);
        let bytes = std::fs::read(&full).map_err(|error| io(&full, error))?;
        if hash_of(&bytes) != *expected {
            return Err(invalid(format!("{path} is not what the manifest says")));
        }
        Ok(bytes)
    }

    /// What its panels may do: control the show only if it asks and is trusted.
    pub fn may_control(&self) -> bool {
        self.trust == Trust::Trusted && self.manifest.permissions.contains(&Permission::Control)
    }
}

/// A plugin folder that could not be loaded, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Problem {
    pub folder: String,
    pub message: String,
}

/// The public keys listed in a `trusted-keys.txt`.
pub fn parse_trusted(text: &str) -> Vec<String> {
    text.lines()
        .map(|line| line.split('#').next().unwrap_or("").trim().to_lowercase())
        .filter(|line| unhex::<32>(line).is_some())
        .collect()
}

/// Reads one plugin folder: the manifest, every file's hash, the signature.
pub fn load(folder: &Path, trusted: &[String]) -> Result<Plugin, Error> {
    let manifest_path = folder.join(MANIFEST);
    let text =
        std::fs::read_to_string(&manifest_path).map_err(|error| io(&manifest_path, error))?;
    let manifest: Manifest =
        serde_json::from_str(&text).map_err(|error| invalid(format!("{MANIFEST}: {error}")))?;
    manifest.check()?;
    for (path, expected) in &manifest.files {
        let full = folder.join(path);
        let bytes = std::fs::read(&full).map_err(|error| io(&full, error))?;
        if hash_of(&bytes) != *expected {
            return Err(invalid(format!(
                "{path} is not what the manifest says: it was changed after the plugin was sealed"
            )));
        }
    }
    let trust = match &manifest.signature {
        None => Trust::Unsigned,
        Some(signed) => {
            verify(&manifest, signed)?;
            if trusted
                .iter()
                .any(|key| key.eq_ignore_ascii_case(&signed.key))
            {
                Trust::Trusted
            } else {
                Trust::Untrusted
            }
        }
    };
    Ok(Plugin {
        manifest,
        folder: folder.to_owned(),
        trust,
    })
}

fn verify(manifest: &Manifest, signed: &Signed) -> Result<(), Error> {
    let key =
        unhex::<32>(&signed.key).ok_or_else(|| invalid("the signing key is 64 hex digits"))?;
    let sig = unhex::<64>(&signed.sig).ok_or_else(|| invalid("the signature is 128 hex digits"))?;
    let key =
        VerifyingKey::from_bytes(&key).map_err(|_| invalid("the signing key is not valid"))?;
    key.verify(
        manifest.signed_text().as_bytes(),
        &Signature::from_bytes(&sig),
    )
    .map_err(|_| {
        invalid("the signature does not match: the manifest was changed after it was signed")
    })
}

/// Every plugin in a `plugins` folder, and those that could not be loaded.
/// The folder may hold a `trusted-keys.txt`.
pub fn load_all(root: &Path) -> (Vec<Plugin>, Vec<Problem>) {
    let trusted = std::fs::read_to_string(root.join(TRUSTED_KEYS))
        .map(|text| parse_trusted(&text))
        .unwrap_or_default();
    let mut plugins = Vec::new();
    let mut problems = Vec::new();
    let mut folders: Vec<_> = std::fs::read_dir(root)
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.is_dir())
                .collect()
        })
        .unwrap_or_default();
    folders.sort();
    for folder in folders {
        let name = folder
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        match load(&folder, &trusted) {
            Ok(plugin)
                if plugins
                    .iter()
                    .any(|known: &Plugin| known.manifest.id == plugin.manifest.id) =>
            {
                problems.push(Problem {
                    folder: name,
                    message: format!("another plugin already has the id {}", plugin.manifest.id),
                });
            }
            Ok(plugin) => plugins.push(plugin),
            Err(error) => problems.push(Problem {
                folder: name,
                message: error.to_string(),
            }),
        }
    }
    (plugins, problems)
}

fn files_under(folder: &Path, base: &Path, out: &mut Vec<String>) -> Result<(), Error> {
    let mut entries: Vec<_> = std::fs::read_dir(folder)
        .map_err(|error| io(folder, error))?
        .flatten()
        .map(|entry| entry.path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            files_under(&path, base, out)?;
        } else if let Ok(relative) = path.strip_prefix(base) {
            let relative = relative
                .components()
                .map(|part| part.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            if relative != MANIFEST {
                out.push(relative);
            }
        }
    }
    Ok(())
}

/// Writes the hash of every file of a plugin folder into its manifest, and
/// signs it with `secret` (64 hex digits) if one is given. Returns the sealed
/// manifest.
pub fn seal(folder: &Path, secret: Option<&str>) -> Result<Manifest, Error> {
    let manifest_path = folder.join(MANIFEST);
    let text =
        std::fs::read_to_string(&manifest_path).map_err(|error| io(&manifest_path, error))?;
    let mut manifest: Manifest =
        serde_json::from_str(&text).map_err(|error| invalid(format!("{MANIFEST}: {error}")))?;
    let mut paths = Vec::new();
    files_under(folder, folder, &mut paths)?;
    manifest.files.clear();
    for path in paths {
        let full = folder.join(&path);
        let bytes = std::fs::read(&full).map_err(|error| io(&full, error))?;
        manifest.files.insert(path, hash_of(&bytes));
    }
    manifest.signature = None;
    manifest.check()?;
    if let Some(secret) = secret {
        let secret =
            unhex::<32>(secret.trim()).ok_or_else(|| invalid("the secret key is 64 hex digits"))?;
        let key = SigningKey::from_bytes(&secret);
        let sig = key.sign(manifest.signed_text().as_bytes());
        manifest.signature = Some(Signed {
            key: hex(key.verifying_key().as_bytes()),
            sig: hex(&sig.to_bytes()),
        });
    }
    let json =
        serde_json::to_string_pretty(&manifest).map_err(|error| invalid(error.to_string()))?;
    std::fs::write(&manifest_path, json + "\n").map_err(|error| io(&manifest_path, error))?;
    Ok(manifest)
}

/// A new key pair: the secret (keep it) and the public key (publish it, and
/// list it in `trusted-keys.txt` where the plugin is to be trusted), in hex.
pub fn generate_key() -> Result<(String, String), Error> {
    let mut secret = [0_u8; 32];
    getrandom::fill(&mut secret).map_err(|error| invalid(format!("no random numbers: {error}")))?;
    let public = SigningKey::from_bytes(&secret).verifying_key();
    Ok((hex(&secret), hex(public.as_bytes())))
}

/// The public key of a secret key.
pub fn public_key(secret: &str) -> Result<String, Error> {
    let secret =
        unhex::<32>(secret.trim()).ok_or_else(|| invalid("the secret key is 64 hex digits"))?;
    Ok(hex(SigningKey::from_bytes(&secret)
        .verifying_key()
        .as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder =
            std::env::temp_dir().join(format!("mazzalab-plugin-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join("ui")).unwrap();
        folder
    }

    fn write_plugin(folder: &Path, permissions: &str) {
        std::fs::write(folder.join("ui/index.html"), "<p>hello</p>").unwrap();
        std::fs::write(
            folder.join(MANIFEST),
            format!(
                r#"{{"api":1,"id":"hello","name":"Hello","version":"1.0.0",
                "panels":[{{"id":"main","title":"Hello","entry":"ui/index.html"}}],
                "permissions":[{permissions}]}}"#
            ),
        )
        .unwrap();
    }

    #[test]
    fn a_sealed_plugin_loads_and_serves_its_files() {
        let dir = folder("sealed");
        write_plugin(&dir, "");
        // Before it is sealed, its files are not listed, so the panel is refused.
        assert!(load(&dir, &[]).is_err());
        seal(&dir, None).unwrap();
        let plugin = load(&dir, &[]).unwrap();
        assert_eq!(plugin.trust, Trust::Unsigned);
        assert_eq!(plugin.read("ui/index.html").unwrap(), b"<p>hello</p>");
        assert!(plugin.read("plugin.json").is_err());
        assert!(plugin.read("../x").is_err());
        assert!(!plugin.may_control());
    }

    #[test]
    fn a_file_changed_after_sealing_is_refused_when_loading_and_when_serving() {
        let dir = folder("changed");
        write_plugin(&dir, "");
        seal(&dir, None).unwrap();
        let plugin = load(&dir, &[]).unwrap();
        std::fs::write(dir.join("ui/index.html"), "<script>evil()</script>").unwrap();
        assert!(plugin.read("ui/index.html").is_err());
        let error = load(&dir, &[]).unwrap_err().to_string();
        assert!(
            error.contains("changed after the plugin was sealed"),
            "{error}"
        );
    }

    #[test]
    fn a_signature_makes_a_plugin_trusted_only_for_a_listed_key() {
        let dir = folder("signed");
        write_plugin(&dir, r#""control""#);
        let (secret, public) = generate_key().unwrap();
        assert_eq!(public_key(&secret).unwrap(), public);
        seal(&dir, Some(&secret)).unwrap();

        let unknown = load(&dir, &[]).unwrap();
        assert_eq!(unknown.trust, Trust::Untrusted);
        assert!(!unknown.may_control(), "asking is not enough");

        let known = load(&dir, std::slice::from_ref(&public)).unwrap();
        assert_eq!(known.trust, Trust::Trusted);
        assert!(known.may_control());
    }

    #[test]
    fn asking_for_more_after_signing_breaks_the_signature() {
        let dir = folder("greedy");
        write_plugin(&dir, "");
        let (secret, public) = generate_key().unwrap();
        seal(&dir, Some(&secret)).unwrap();
        let text = std::fs::read_to_string(dir.join(MANIFEST)).unwrap();
        let greedy = text.replace(
            r#""version": "1.0.0","#,
            r#""version": "1.0.0", "permissions": ["control"],"#,
        );
        assert_ne!(text, greedy);
        std::fs::write(dir.join(MANIFEST), greedy).unwrap();
        let error = load(&dir, &[public]).unwrap_err().to_string();
        assert!(error.contains("signature does not match"), "{error}");
    }

    #[test]
    fn a_plugin_for_another_api_is_not_loaded() {
        let dir = folder("future");
        write_plugin(&dir, "");
        let text = std::fs::read_to_string(dir.join(MANIFEST)).unwrap();
        std::fs::write(dir.join(MANIFEST), text.replace(r#""api":1"#, r#""api":2"#)).unwrap();
        let error = seal(&dir, None).unwrap_err().to_string();
        assert!(error.contains("plugin API 2"), "{error}");
    }

    #[test]
    fn paths_cannot_leave_the_plugin() {
        for bad in [
            "../x",
            "/etc/passwd",
            "a/../b",
            "a\\b",
            "",
            "plugin.json",
            "c:/x",
        ] {
            assert!(!sound_path(bad), "{bad}");
        }
        assert!(sound_path("ui/index.html"));
    }

    #[test]
    fn a_folder_of_plugins_is_read_and_the_broken_ones_are_reported() {
        let root = folder("root");
        let good = root.join("hello");
        std::fs::create_dir_all(good.join("ui")).unwrap();
        write_plugin(&good, "");
        seal(&good, None).unwrap();
        std::fs::create_dir_all(root.join("broken")).unwrap();
        std::fs::write(root.join("broken").join(MANIFEST), "{").unwrap();
        // A second plugin with the same id.
        let twin = root.join("zz-twin");
        std::fs::create_dir_all(twin.join("ui")).unwrap();
        write_plugin(&twin, "");
        seal(&twin, None).unwrap();
        std::fs::remove_dir_all(root.join("ui")).unwrap();

        let (plugins, problems) = load_all(&root);
        assert_eq!(plugins.len(), 1);
        assert_eq!(plugins[0].manifest.id, "hello");
        assert_eq!(problems.len(), 2);
        assert!(problems.iter().any(|p| p.folder == "broken"));
        assert!(
            problems
                .iter()
                .any(|p| p.folder == "zz-twin" && p.message.contains("already"))
        );
    }

    #[test]
    fn trusted_keys_are_read_from_a_text_file() {
        let key = "ab".repeat(32);
        let keys = parse_trusted(&format!("# mine\n{key}  # the stage manager\nnot a key\n"));
        assert_eq!(keys, vec![key]);
    }
}
