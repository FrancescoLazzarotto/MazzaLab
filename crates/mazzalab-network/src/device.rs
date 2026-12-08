//! Descriptions of the devices Network cues talk to.
//!
//! A description is a JSON file (see `docs/protocols/device.schema.json`):
//! the device's name, how it is reached (a protocol and a default port) and
//! the commands it takes, each a message in the form the protocol sends it
//! (an OSC line, text for a plain connection, a path for HTTP) with
//! `{placeholders}` for what changes from one use to the next. Descriptions
//! are data, not code: anyone can write one for a device, and a show picks a
//! command from the list instead of typing the message.
//!
//! The descriptions that ship with MazzaLab are in [`library`].

use mazzalab_core::NetworkProtocol;
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// The version of the format this build reads.
pub const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum DeviceError {
    #[error("not a device description: {0}")]
    Invalid(String),
    #[error("this is version {0} of the device format; this build reads version {SCHEMA_VERSION}")]
    Version(u32),
    #[error("{0}")]
    Mistake(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParameterType {
    #[default]
    String,
    Integer,
    Number,
}

/// Something that changes between uses of a command.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeviceParameter {
    /// The word between braces in the message.
    pub name: String,
    #[serde(rename = "type", default)]
    pub kind: ParameterType,
    /// What the placeholder is filled with when nothing else is given:
    /// a number or text.
    pub default: serde_json::Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeviceCommand {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// The message in the form of the device's protocol, with
    /// `{placeholders}` for its parameters.
    pub message: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parameters: Vec<DeviceParameter>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeviceDescription {
    /// The version of the format; this build reads [`SCHEMA_VERSION`].
    pub schema: u32,
    /// A short name that is the same across versions of the description, in
    /// lowercase letters, digits and hyphens.
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub manufacturer: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub category: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    pub protocol: NetworkProtocol,
    /// The port the device listens on, for protocols that have one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    pub commands: Vec<DeviceCommand>,
}

/// The pieces of a message: text (where `{{` and `}}` stand for a brace of
/// the message itself) and the placeholders between single braces.
enum Piece<'a> {
    Text(String),
    Placeholder(&'a str),
}

fn pieces(message: &str) -> Vec<Piece<'_>> {
    let mut found = Vec::new();
    let mut text = String::new();
    let mut at = 0;
    while at < message.len() {
        let rest = &message[at..];
        if rest.starts_with("{{") || rest.starts_with("}}") {
            text.push_str(&rest[..1]);
            at += 2;
        } else if let Some(inner) = rest.strip_prefix('{')
            && let Some(close) = inner.find('}')
        {
            if !text.is_empty() {
                found.push(Piece::Text(std::mem::take(&mut text)));
            }
            found.push(Piece::Placeholder(&inner[..close]));
            at += close + 2;
        } else {
            let c = rest.chars().next().unwrap_or_default();
            text.push(c);
            at += c.len_utf8().max(1);
        }
    }
    if !text.is_empty() {
        found.push(Piece::Text(text));
    }
    found
}

/// The placeholders a message names, in order.
fn placeholders(message: &str) -> Vec<&str> {
    pieces(message)
        .into_iter()
        .filter_map(|piece| match piece {
            Piece::Placeholder(name) => Some(name),
            Piece::Text(_) => None,
        })
        .collect()
}

impl DeviceCommand {
    /// The message with each placeholder filled: from `values` (by name),
    /// else with the parameter's default. A value outside the parameter's
    /// range, or text where it takes a number, is refused.
    pub fn render(&self, values: &[(&str, &str)]) -> Result<String, DeviceError> {
        let mut filled: Vec<(&str, String)> = Vec::new();
        for parameter in &self.parameters {
            let given = values
                .iter()
                .find(|(name, _)| *name == parameter.name)
                .map(|(_, value)| (*value).to_owned());
            let text = match given {
                Some(text) => text,
                None => match &parameter.default {
                    serde_json::Value::String(text) => text.clone(),
                    other => other.to_string(),
                },
            };
            if parameter.kind != ParameterType::String {
                let number: f64 = text.trim().parse().map_err(|_| {
                    DeviceError::Mistake(format!(
                        "{:?} is not a number for {}",
                        text, parameter.name
                    ))
                })?;
                if parameter.kind == ParameterType::Integer && number.fract() != 0.0 {
                    return Err(DeviceError::Mistake(format!(
                        "{} takes a whole number, not {text:?}",
                        parameter.name
                    )));
                }
                if parameter.min.is_some_and(|min| number < min)
                    || parameter.max.is_some_and(|max| number > max)
                {
                    return Err(DeviceError::Mistake(format!(
                        "{} is out of range for {}",
                        text.trim(),
                        parameter.name
                    )));
                }
            }
            filled.push((&parameter.name, text.trim().to_owned()));
        }
        let mut message = String::new();
        for piece in pieces(&self.message) {
            match piece {
                Piece::Text(text) => message.push_str(&text),
                Piece::Placeholder(name) => match filled.iter().find(|(known, _)| *known == name) {
                    Some((_, value)) => message.push_str(value),
                    None => {
                        return Err(DeviceError::Mistake(format!("{name} is not a parameter")));
                    }
                },
            }
        }
        Ok(message)
    }
}

impl DeviceDescription {
    /// Whether the description is sound: the version, an id of lowercase
    /// letters, digits and hyphens, and commands whose placeholders are all
    /// declared, with defaults of the type they declare.
    pub fn check(&self) -> Result<(), DeviceError> {
        let mistake = |text: String| Err(DeviceError::Mistake(text));
        if self.schema != SCHEMA_VERSION {
            return Err(DeviceError::Version(self.schema));
        }
        if self.id.is_empty()
            || !self
                .id
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        {
            return mistake(format!(
                "the id {:?} is made of lowercase letters, digits and hyphens",
                self.id
            ));
        }
        if self.name.trim().is_empty() {
            return mistake("a device has a name".to_owned());
        }
        if self.commands.is_empty() {
            return mistake(format!("{} has no commands", self.id));
        }
        for command in &self.commands {
            if command.name.trim().is_empty() || command.message.is_empty() {
                return mistake(format!(
                    "a command of {} needs a name and a message",
                    self.id
                ));
            }
            for word in placeholders(&command.message) {
                if !command.parameters.iter().any(|p| p.name == word) {
                    return mistake(format!(
                        "{}: {{{word}}} is not a parameter of {:?}",
                        self.id, command.name
                    ));
                }
            }
            // Every default fits what the parameter says it is.
            command.render(&[]).map_err(|error| match error {
                DeviceError::Mistake(text) => {
                    DeviceError::Mistake(format!("{}: {:?}: {text}", self.id, command.name))
                }
                other => other,
            })?;
        }
        Ok(())
    }
}

/// Reads a description from JSON and checks it.
pub fn parse_device(json: &str) -> Result<DeviceDescription, DeviceError> {
    let description: DeviceDescription =
        serde_json::from_str(json).map_err(|error| DeviceError::Invalid(error.to_string()))?;
    description.check()?;
    Ok(description)
}

const BUILT_IN: &[&str] = &[
    include_str!("../devices/behringer-x32.json"),
    include_str!("../devices/blackmagic-hyperdeck.json"),
    include_str!("../devices/bitfocus-companion.json"),
    include_str!("../devices/etc-eos.json"),
    include_str!("../devices/mazzalab.json"),
    include_str!("../devices/panasonic-ptz.json"),
    include_str!("../devices/pjlink-projector.json"),
    include_str!("../devices/ptzoptics.json"),
    include_str!("../devices/qlab.json"),
    include_str!("../devices/qsys-core.json"),
    include_str!("../devices/resolume-arena.json"),
    include_str!("../devices/shelly-gen1-relay.json"),
    include_str!("../devices/shelly-gen2-switch.json"),
];

/// The descriptions that ship with MazzaLab, by name.
pub fn library() -> Vec<DeviceDescription> {
    let mut devices: Vec<DeviceDescription> = BUILT_IN
        .iter()
        .filter_map(|json| parse_device(json).ok())
        .collect();
    devices.sort_by(|a, b| a.name.cmp(&b.name));
    devices
}

/// The descriptions in a folder (every `.json` file of it), and what is wrong
/// with the files that are not sound, as `file: reason`.
pub fn load_folder(folder: &std::path::Path) -> (Vec<DeviceDescription>, Vec<String>) {
    let mut devices = Vec::new();
    let mut problems = Vec::new();
    let Ok(entries) = std::fs::read_dir(folder) else {
        return (devices, problems);
    };
    let mut files: Vec<_> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .collect();
    files.sort();
    for path in files {
        let name = path
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        match std::fs::read_to_string(&path)
            .map_err(|error| error.to_string())
            .and_then(|text| parse_device(&text).map_err(|error| error.to_string()))
        {
            Ok(device) => devices.push(device),
            Err(error) => problems.push(format!("{name}: {error}")),
        }
    }
    (devices, problems)
}

/// The library and the descriptions in a show's own folder, which take the
/// place of a library one with the same id.
pub fn library_with(folder: Option<&std::path::Path>) -> (Vec<DeviceDescription>, Vec<String>) {
    let mut devices = library();
    let mut problems = Vec::new();
    if let Some(folder) = folder {
        let (own, wrong) = load_folder(folder);
        problems = wrong;
        for device in own {
            devices.retain(|known| known.id != device.id);
            devices.push(device);
        }
        devices.sort_by(|a, b| a.name.cmp(&b.name));
    }
    (devices, problems)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_built_in_description_is_sound() {
        for json in BUILT_IN {
            parse_device(json).unwrap_or_else(|error| panic!("{error}\n{json}"));
        }
        assert_eq!(library().len(), BUILT_IN.len());
        let mut ids: Vec<_> = library().into_iter().map(|device| device.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), BUILT_IN.len(), "ids are unique");
    }

    #[test]
    fn a_folder_of_descriptions_adds_to_the_library_and_can_replace_one() {
        let folder = std::env::temp_dir().join(format!("mazzalab-devices-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let mut own: serde_json::Value = serde_json::from_str(BUILT_IN[0]).unwrap();
        own["id"] = "my-lamp".into();
        own["name"] = "My lamp".into();
        std::fs::write(folder.join("lamp.json"), own.to_string()).unwrap();
        own["id"] = "qlab".into();
        own["name"] = "QLab, mine".into();
        std::fs::write(folder.join("qlab.json"), own.to_string()).unwrap();
        std::fs::write(folder.join("broken.json"), "{ nope").unwrap();
        std::fs::write(folder.join("notes.txt"), "not read").unwrap();

        let (devices, problems) = library_with(Some(&folder));
        assert!(devices.iter().any(|device| device.id == "my-lamp"));
        let qlab: Vec<_> = devices
            .iter()
            .filter(|device| device.id == "qlab")
            .collect();
        assert_eq!(qlab.len(), 1);
        assert_eq!(qlab[0].name, "QLab, mine");
        assert_eq!(devices.len(), library().len() + 1);
        assert_eq!(problems.len(), 1);
        assert!(problems[0].starts_with("broken.json:"), "{problems:?}");
        // No folder, or one that is not there: just the library.
        assert_eq!(library_with(None).0.len(), library().len());
        assert_eq!(
            library_with(Some(&folder.join("none"))).0.len(),
            library().len()
        );
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn doubled_braces_are_braces_of_the_message() {
        let qsys = library()
            .into_iter()
            .find(|device| device.id == "qsys-core")
            .unwrap();
        let set = qsys
            .commands
            .iter()
            .find(|c| c.name == "Set a control")
            .unwrap();
        assert_eq!(
            set.render(&[("control", "main"), ("value", "-6.5")])
                .unwrap(),
            "{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"Control.Set\",\"params\":{\"Name\":\"main\",\"Value\":-6.5}}\\x00"
        );
    }

    #[test]
    fn every_command_of_the_library_renders_with_its_defaults() {
        for device in library() {
            for command in &device.commands {
                let message = command
                    .render(&[])
                    .unwrap_or_else(|error| panic!("{} / {}: {error}", device.id, command.name));
                if matches!(
                    device.protocol,
                    NetworkProtocol::OscUdp | NetworkProtocol::OscTcp
                ) {
                    assert!(message.starts_with('/'), "{}: {message}", device.id);
                }
            }
        }
    }

    #[test]
    fn commands_fill_their_placeholders() {
        let pjlink = library()
            .into_iter()
            .find(|device| device.id == "pjlink-projector")
            .unwrap();
        let input = pjlink.commands.iter().find(|c| c.name == "Input").unwrap();
        assert_eq!(input.render(&[]).unwrap(), "%1INPT 31\\r");
        assert_eq!(input.render(&[("input", "32")]).unwrap(), "%1INPT 32\\r");
        assert!(input.render(&[("input", "99")]).is_err(), "out of range");
        assert!(input.render(&[("input", "3.5")]).is_err(), "not whole");
        assert!(input.render(&[("input", "hdmi")]).is_err(), "not a number");

        let cue = library()
            .into_iter()
            .find(|device| device.id == "mazzalab")
            .unwrap()
            .commands
            .into_iter()
            .find(|c| c.name == "Start a cue")
            .unwrap();
        assert_eq!(cue.render(&[("cue", "12.5")]).unwrap(), "/cue/12.5/start");
        assert_eq!(cue.render(&[]).unwrap(), "/cue/1/start");
    }

    #[test]
    fn a_description_with_a_mistake_is_refused_with_the_reason() {
        let with = |change: &dyn Fn(&mut serde_json::Value)| {
            let mut value: serde_json::Value = serde_json::from_str(BUILT_IN[0]).unwrap();
            change(&mut value);
            parse_device(&value.to_string()).unwrap_err()
        };
        assert_eq!(with(&|v| v["schema"] = 2.into()), DeviceError::Version(2));
        assert!(matches!(
            with(&|v| v["id"] = "Bad Id".into()),
            DeviceError::Mistake(_)
        ));
        assert!(matches!(
            with(&|v| v["commands"] = serde_json::json!([])),
            DeviceError::Mistake(_)
        ));
        assert!(matches!(
            with(&|v| v["protocol"] = "carrier_pigeon".into()),
            DeviceError::Invalid(_)
        ));
        // A placeholder nobody declared.
        let error = with(&|v| v["commands"][0]["message"] = "/go/{where}".into());
        assert!(error.to_string().contains("{where}"), "{error}");
        // A default that does not fit its own type.
        let error = with(&|v| {
            v["commands"][3]["parameters"][0]["type"] = "integer".into();
            v["commands"][3]["parameters"][0]["default"] = "abc".into();
        });
        assert!(error.to_string().contains("not a number"), "{error}");
    }
}
