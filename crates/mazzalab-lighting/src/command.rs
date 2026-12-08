//! The text of light cues: `selection @ level`.

use std::time::Duration;

use mazzalab_core::{Fixture, FixtureGroup, Palette, WorkspaceSettings};
use thiserror::Error;

use crate::UNIVERSE_SIZE;
use crate::effect::{Effect, Wave};

/// One DMX slot: a universe (counted from 1) and an address in it (1–512).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Slot {
    pub universe: u16,
    pub address: u16,
}

/// A level for a set of slots.
#[derive(Debug, Clone, PartialEq)]
pub struct Assignment {
    pub slots: Vec<Slot>,
    /// From 0.0 (out) to 1.0 (full).
    pub level: f32,
    /// The slots are intensities, which merge highest-takes-precedence with
    /// the looks held beside this one, rather than colours or positions,
    /// where the latest takes precedence.
    pub intensity: bool,
    /// How long this level takes to get there, when the line says (`@ 50
    /// fade 3`); otherwise the fade of the cue or the programmer.
    pub fade: Option<Duration>,
    /// How long to wait before the level starts to move (`@ 50 delay 2`).
    pub delay: Option<Duration>,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum LightError {
    #[error("{0:?} is not a time; write \"fade\" or \"delay\" and seconds, like \"@ 50 fade 3\"")]
    BadFade(String),
    #[error("a light command reads \"channels @ level\", like \"1 thru 10 @ 50\"")]
    NoLevel,
    #[error("{0:?} is not a level; use 0 to 100, \"full\", \"out\" or a colour like #ff8000")]
    BadLevel(String),
    #[error("{0:?} is not a channel; use an address from 1 to 512, or universe/address")]
    BadChannel(String),
    #[error("{0:?} is neither a fixture nor a group of the patch")]
    UnknownName(String),
    #[error("{target:?} has no {parameter:?}")]
    NoParameter { target: String, parameter: String },
    #[error("{0:?} has no red, green and blue (or cyan, magenta and yellow) to mix a colour")]
    NoColour(String),
    #[error("{0:?} is not a fixture or group: only fixtures take a colour")]
    ColourNeedsFixtures(String),
    #[error("fixture {0:?} does not fit in its universe: its channels run past 512")]
    OutOfUniverse(String),
    #[error("a range runs from a lower channel to a higher one in the same universe, unlike {0:?}")]
    BadRange(String),
    #[error("no channels before the level")]
    NoChannels,
    #[error("{0}")]
    BadEffect(String),
    #[error("{0:?} is not a palette of the show")]
    UnknownPalette(String),
    #[error("the palette {0:?} has no lines")]
    EmptyPalette(String),
    #[error("a palette cannot use another palette ({0:?})")]
    NestedPalette(String),
    #[error("{0:?} is not a fixture or group: a palette parameter needs fixtures")]
    PaletteNeedsFixtures(String),
}

/// One line of a Light cue: a look to set, or an effect on it.
#[derive(Debug, Clone, PartialEq)]
pub enum Line {
    Look(Vec<Assignment>),
    Effect(Effect),
}

/// A number with an optional unit, as in `2`, `2hz` or `30%`.
fn effect_number(word: &str, what: &str, unit: &str) -> Result<f32, LightError> {
    let bad = || {
        LightError::BadEffect(format!(
            "{word:?} is not a number for the {what} of an effect"
        ))
    };
    let lower = word.to_ascii_lowercase();
    let digits = lower.strip_suffix(unit).unwrap_or(&lower);
    digits
        .parse::<f32>()
        .ok()
        .filter(|value| value.is_finite())
        .ok_or_else(bad)
}

/// What a command sets its selection to.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Value {
    Level(f32),
    /// Red, green and blue, each from 0.0 to 1.0.
    Colour([f32; 3]),
}

/// How long a line takes to start and to get there, from the ends of it.
#[derive(Debug, Clone, Copy, Default)]
struct Timing {
    fade: Option<Duration>,
    delay: Option<Duration>,
}

/// A value with its `fade seconds` and `delay seconds` taken off the end,
/// in either order.
fn split_timing(mut text: &str) -> Result<(&str, Timing), LightError> {
    let mut timing = Timing::default();
    loop {
        let lower = text.to_ascii_lowercase();
        // The last of the two words that stands alone.
        let found = ["fade", "delay"]
            .into_iter()
            .filter_map(|word| {
                lower
                    .rmatch_indices(word)
                    .map(|(at, _)| at)
                    .find(|&at| {
                        let before = lower[..at].chars().next_back();
                        before.is_none_or(char::is_whitespace)
                            && lower[at + word.len()..]
                                .chars()
                                .next()
                                .is_some_and(char::is_whitespace)
                    })
                    .map(|at| (at, word))
            })
            .max_by_key(|(at, _)| *at);
        let Some((at, word)) = found else {
            return Ok((text, timing));
        };
        let seconds = text[at + word.len()..].trim();
        let bad = || LightError::BadFade(seconds.to_owned());
        let number: f32 = seconds
            .strip_suffix('s')
            .unwrap_or(seconds)
            .trim()
            .replace(',', ".")
            .parse()
            .map_err(|_| bad())?;
        if !number.is_finite() || !(0.0..=3600.0).contains(&number) {
            return Err(bad());
        }
        let time = Some(Duration::from_secs_f32(number));
        if word == "fade" {
            timing.fade = timing.fade.or(time);
        } else {
            timing.delay = timing.delay.or(time);
        }
        text = &text[..at];
    }
}

fn read_value(text: &str) -> Result<Value, LightError> {
    let text = text.trim();
    let bad = || LightError::BadLevel(text.to_owned());
    if let Some(hex) = text.strip_prefix('#') {
        if hex.len() != 6 || !hex.is_ascii() {
            return Err(bad());
        }
        let mut colour = [0.0; 3];
        for (component, digits) in colour.iter_mut().zip([&hex[0..2], &hex[2..4], &hex[4..6]]) {
            *component = f32::from(u8::from_str_radix(digits, 16).map_err(|_| bad())?) / 255.0;
        }
        return Ok(Value::Colour(colour));
    }
    match text.to_ascii_lowercase().as_str() {
        "full" | "ff" | "fl" => return Ok(Value::Level(1.0)),
        "out" | "off" => return Ok(Value::Level(0.0)),
        _ => {}
    }
    let percent: f32 = text
        .strip_suffix('%')
        .unwrap_or(text)
        .trim()
        .replace(',', ".")
        .parse()
        .map_err(|_| bad())?;
    if !(0.0..=100.0).contains(&percent) {
        return Err(bad());
    }
    Ok(Value::Level(percent / 100.0))
}

/// `7` is address 7 of universe 1; `2/7` is address 7 of universe 2.
fn slot(text: &str) -> Result<Slot, LightError> {
    let text = text.trim();
    let bad = || LightError::BadChannel(text.to_owned());
    let (universe, address) = match text.split_once('/') {
        Some((universe, address)) => (universe.trim().parse().map_err(|_| bad())?, address.trim()),
        None => (1, text),
    };
    let address: u16 = address.parse().map_err(|_| bad())?;
    if universe == 0 || address == 0 || usize::from(address) > UNIVERSE_SIZE {
        return Err(bad());
    }
    Ok(Slot { universe, address })
}

/// A term made of addresses: a slot, a range, or a whole universe.
fn addresses(text: &str, slots: &mut Vec<Slot>) -> Result<(), LightError> {
    let text = text.trim();
    let lower = text.to_ascii_lowercase();
    // `all` is every slot of universe 1, `2/all` of universe 2.
    if let Some(universe) = lower
        .strip_suffix("all")
        .map(|rest| rest.trim().trim_end_matches('/').trim())
    {
        let universe: u16 = if universe.is_empty() {
            1
        } else {
            universe
                .parse()
                .ok()
                .filter(|universe| *universe > 0)
                .ok_or_else(|| LightError::BadChannel(text.to_owned()))?
        };
        slots.extend((1..=UNIVERSE_SIZE as u16).map(|address| Slot { universe, address }));
        return Ok(());
    }
    let range = lower
        .split_once("thru")
        .or_else(|| lower.split_once('>'))
        .or_else(|| lower.split_once('-'));
    match range {
        Some((first, last)) => {
            let first = slot(first)?;
            // The end of a range may leave the universe out: `2/1 thru 10`.
            let last = if last.contains('/') {
                slot(last)?
            } else {
                Slot {
                    universe: first.universe,
                    ..slot(last)?
                }
            };
            if last.universe != first.universe || last.address < first.address {
                return Err(LightError::BadRange(text.to_owned()));
            }
            slots.extend((first.address..=last.address).map(|address| Slot {
                universe: first.universe,
                address,
            }));
        }
        None => slots.push(slot(&lower)?),
    }
    Ok(())
}

/// Names are matched ignoring case and runs of spaces.
fn normalize(name: &str) -> String {
    name.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// What one term of a selection names.
enum Term<'a> {
    Slots(Vec<Slot>),
    Fixtures {
        /// As written, for messages.
        name: String,
        fixtures: Vec<&'a Fixture>,
        parameter: Option<String>,
    },
}

/// The fixtures and groups that Light cues can call by name, on top of
/// plain DMX addresses.
#[derive(Debug, Clone, Copy, Default)]
pub struct Patch<'a> {
    pub fixtures: &'a [Fixture],
    pub groups: &'a [FixtureGroup],
    pub palettes: &'a [Palette],
}

impl<'a> Patch<'a> {
    pub fn new(fixtures: &'a [Fixture], groups: &'a [FixtureGroup]) -> Self {
        Self {
            fixtures,
            groups,
            palettes: &[],
        }
    }

    /// The same patch with palettes, called as `$name` in the place of a value.
    pub fn with_palettes(self, palettes: &'a [Palette]) -> Self {
        Self { palettes, ..self }
    }

    /// The show's own patch.
    pub fn of(settings: &'a WorkspaceSettings) -> Self {
        Self::new(&settings.fixtures, &settings.fixture_groups).with_palettes(&settings.palettes)
    }

    /// The fixtures a name stands for: the fixture itself, or every fixture
    /// of a group and of the groups in it. `None` if nothing has that name.
    pub fn resolve(&self, name: &str) -> Result<Option<Vec<&'a Fixture>>, LightError> {
        let key = normalize(name);
        if let Some(fixture) = self.fixture(&key) {
            return Ok(Some(vec![fixture]));
        }
        if self.group(&key).is_none() {
            return Ok(None);
        }
        let mut fixtures = Vec::new();
        let mut seen = Vec::new();
        self.collect(&key, &mut fixtures, &mut seen)?;
        Ok(Some(fixtures))
    }

    fn fixture(&self, key: &str) -> Option<&'a Fixture> {
        self.fixtures
            .iter()
            .find(|fixture| normalize(&fixture.name) == key)
    }

    fn group(&self, key: &str) -> Option<&'a FixtureGroup> {
        self.groups
            .iter()
            .find(|group| normalize(&group.name) == key)
    }

    fn collect(
        &self,
        key: &str,
        fixtures: &mut Vec<&'a Fixture>,
        seen: &mut Vec<String>,
    ) -> Result<(), LightError> {
        if seen.iter().any(|visited| visited == key) {
            return Ok(());
        }
        seen.push(key.to_owned());
        if let Some(fixture) = self.fixture(key) {
            if !fixtures.iter().any(|known| std::ptr::eq(*known, fixture)) {
                fixtures.push(fixture);
            }
            return Ok(());
        }
        let group = self
            .group(key)
            .ok_or_else(|| LightError::UnknownName(key.to_owned()))?;
        for member in &group.members {
            self.collect(&normalize(member), fixtures, seen)?;
        }
        Ok(())
    }

    fn term(&self, text: &str) -> Result<Term<'a>, LightError> {
        let text = text.trim();
        if let Some(fixtures) = self.resolve(text)? {
            return Ok(Term::Fixtures {
                name: text.to_owned(),
                fixtures,
                parameter: None,
            });
        }
        // `front wash.red`: a parameter of a fixture or of a group.
        if let Some((name, parameter)) = text.rsplit_once('.')
            && let Some(fixtures) = self.resolve(name)?
        {
            return Ok(Term::Fixtures {
                name: name.trim().to_owned(),
                fixtures,
                parameter: Some(normalize(parameter)),
            });
        }
        let mut slots = Vec::new();
        match addresses(text, &mut slots) {
            Ok(()) => Ok(Term::Slots(slots)),
            // Words that are neither a name nor an address are a name that
            // is missing from the patch.
            Err(LightError::BadChannel(_))
                if text.starts_with(|first: char| first.is_alphabetic()) =>
            {
                Err(LightError::UnknownName(text.to_owned()))
            }
            Err(error) => Err(error),
        }
    }

    /// Reads one command: channels, fixtures and groups joined by `+` (or
    /// `and`), addresses single or as ranges with `thru`, then `@` (or `=`)
    /// and a level in percent, `full`, `out`, or a colour as `#rrggbb`.
    ///
    /// A fixture or group on its own sets its `intensity` (or, without one,
    /// all its channels); `name.parameter` sets one parameter.
    ///
    /// ```
    /// use mazzalab_core::{Fixture, FixtureGroup};
    /// use mazzalab_lighting::Patch;
    /// let fixtures = [
    ///     Fixture::dimmer("Front left", 1, 1),
    ///     Fixture::dimmer("Front right", 1, 2),
    ///     Fixture::dimmer("Back", 1, 3).with_parameters(["red", "green", "blue"]),
    /// ];
    /// let groups = [FixtureGroup { name: "Front".into(), members: vec!["Front left".into(), "Front right".into()] }];
    /// let patch = Patch::new(&fixtures, &groups);
    /// assert_eq!(patch.parse("front + 10 @ 75").unwrap()[0].slots.len(), 3);
    /// assert_eq!(patch.parse("back @ #ff8000").unwrap().len(), 3);
    /// ```
    pub fn parse(&self, line: &str) -> Result<Vec<Assignment>, LightError> {
        self.parse_look(line)
    }

    /// Reads a line of a Light cue: a look (see [`parse`](Self::parse)) or an
    /// effect, `selection effect kind [rate hz] [period seconds] [depth %]
    /// [spread %]`, where the kind is `sine`, `ramp`, `square`, `chase` or
    /// `random`. Each fixture of the selection (each channel of a range) is
    /// a step of the effect, in the order written.
    ///
    /// ```
    /// use mazzalab_core::Fixture;
    /// use mazzalab_lighting::{Line, Patch};
    /// let fixtures = [Fixture::dimmer("A", 1, 1), Fixture::dimmer("B", 1, 2)];
    /// let patch = Patch::new(&fixtures, &[]);
    /// assert!(matches!(patch.parse_line("a + b effect chase rate 2").unwrap(), Line::Effect(_)));
    /// assert!(matches!(patch.parse_line("a + b @ 50").unwrap(), Line::Look(_)));
    /// ```
    pub fn parse_line(&self, line: &str) -> Result<Line, LightError> {
        if !line.contains('@') && !line.contains('=') {
            let lower = line.to_ascii_lowercase();
            let at = lower.find(" effect ").or_else(|| {
                lower
                    .trim_end()
                    .ends_with(" effect")
                    .then(|| lower.trim_end().len() - " effect".len())
            });
            if let Some(at) = at {
                let spec = line[at..].trim().get("effect".len()..).unwrap_or("");
                return self.parse_effect(&line[..at], spec).map(Line::Effect);
            }
        }
        self.parse_look(line).map(Line::Look)
    }

    fn parse_effect(&self, selection: &str, spec: &str) -> Result<Effect, LightError> {
        let bad = |message: String| LightError::BadEffect(message);
        let mut words = spec.split_whitespace();
        let kind = words.next().ok_or_else(|| {
            bad(
                "an effect needs a kind: sine, ramp, square, chase, random, rainbow or circle"
                    .to_owned(),
            )
        })?;
        let wave = Wave::from_name(&kind.to_ascii_lowercase()).ok_or_else(|| {
            bad(format!(
                "{kind:?} is not an effect; use sine, ramp, square, chase, random or rainbow"
            ))
        })?;
        let (mut rate, mut depth, mut spread) = (1.0_f32, 1.0_f32, 0.0_f32);
        while let Some(key) = words.next() {
            let value = words
                .next()
                .ok_or_else(|| bad(format!("{key:?} needs a value")))?;
            match key.to_ascii_lowercase().as_str() {
                "rate" | "speed" => rate = effect_number(value, "rate", "hz")?,
                "period" => {
                    let seconds = effect_number(value, "period", "s")?;
                    rate = if seconds > 0.0 { 1.0 / seconds } else { 0.0 };
                }
                "depth" => depth = effect_number(value, "depth", "%")? / 100.0,
                "spread" => spread = effect_number(value, "spread", "%")? / 100.0,
                other => {
                    return Err(bad(format!(
                        "{other:?} is not an effect setting; use rate, period, depth or spread"
                    )));
                }
            }
        }
        if !(0.01..=20.0).contains(&rate) {
            return Err(bad(
                "the rate of an effect runs from 0.01 to 20 cycles a second".to_owned(),
            ));
        }
        if !(0.0..=1.0).contains(&depth) || !(0.0..=1.0).contains(&spread) {
            return Err(bad(
                "the depth and the spread of an effect go from 0 to 100".to_owned(),
            ));
        }
        let mut steps: Vec<Vec<Slot>> = Vec::new();
        for part in selection.split('+').flat_map(split_and) {
            if part.trim().is_empty() {
                return Err(LightError::NoChannels);
            }
            match self.term(part)? {
                Term::Slots(_) if wave == Wave::Circle => {
                    return Err(bad(
                        "a circle moves the pan and tilt of fixtures; name fixtures, not addresses"
                            .to_owned(),
                    ));
                }
                Term::Slots(slots) => steps.extend(slots.into_iter().map(|slot| vec![slot])),
                Term::Fixtures {
                    name,
                    fixtures,
                    parameter,
                } => {
                    for fixture in fixtures {
                        if wave == Wave::Circle {
                            // The pan, then the tilt.
                            let found = channels(fixture)?;
                            let pick = |wanted: &str| {
                                found
                                    .iter()
                                    .find(|(name, _)| name == wanted)
                                    .map(|(_, slot)| *slot)
                            };
                            let (Some(pan), Some(tilt)) = (pick("pan"), pick("tilt")) else {
                                return Err(bad(format!(
                                    "a circle needs a pan and a tilt, which {} does not have",
                                    fixture.name
                                )));
                            };
                            steps.push(vec![pan, tilt]);
                            continue;
                        }
                        let slots = parameter_slots(&name, &[fixture], parameter.as_deref())?;
                        steps.push(slots.into_iter().map(|(slot, _)| slot).collect());
                    }
                }
            }
        }
        if steps.is_empty() {
            return Err(LightError::NoChannels);
        }
        Ok(Effect::new(wave, rate, depth, spread, steps))
    }

    fn parse_look(&self, line: &str) -> Result<Vec<Assignment>, LightError> {
        self.parse_value_line(line, true)
    }

    /// A palette's lines, on a selection.
    fn palette(&self, selection: &str, name: &str) -> Result<Vec<Assignment>, LightError> {
        let key = normalize(name);
        let palette = self
            .palettes
            .iter()
            .find(|palette| normalize(&palette.name) == key)
            .ok_or_else(|| LightError::UnknownPalette(name.to_owned()))?;
        let lines: Vec<&str> = palette
            .lines
            .iter()
            .map(|line| line.trim())
            .filter(|line| !line.is_empty())
            .collect();
        if lines.is_empty() {
            return Err(LightError::EmptyPalette(palette.name.clone()));
        }
        let mut assignments = Vec::new();
        for line in lines {
            let command = match line.split_once('@').or_else(|| line.split_once('=')) {
                // One parameter of each term, which has to be a fixture.
                Some((parameter, value)) => {
                    let mut terms = Vec::new();
                    for part in selection.split('+').flat_map(split_and) {
                        if matches!(self.term(part)?, Term::Slots(_)) {
                            return Err(LightError::PaletteNeedsFixtures(part.trim().to_owned()));
                        }
                        terms.push(format!("{}.{}", part.trim(), parameter.trim()));
                    }
                    format!("{} @ {}", terms.join(" + "), value.trim())
                }
                None => format!("{} @ {line}", selection.trim()),
            };
            assignments.extend(self.parse_value_line(&command, false)?);
        }
        Ok(assignments)
    }

    /// A line with a level, a colour or a palette, which may end with
    /// `fade seconds` to take its own time.
    fn parse_value_line(&self, line: &str, palettes: bool) -> Result<Vec<Assignment>, LightError> {
        let (selection, value) = line
            .split_once('@')
            .or_else(|| line.split_once('='))
            .ok_or(LightError::NoLevel)?;
        let (value, timing) = split_timing(value)?;
        let mut assignments = self.parse_value(selection, value, palettes)?;
        for assignment in &mut assignments {
            assignment.fade = assignment.fade.or(timing.fade);
            assignment.delay = assignment.delay.or(timing.delay);
        }
        Ok(assignments)
    }

    fn parse_value(
        &self,
        selection: &str,
        value: &str,
        palettes: bool,
    ) -> Result<Vec<Assignment>, LightError> {
        if let Some(name) = value.trim().strip_prefix('$') {
            if !palettes {
                return Err(LightError::NestedPalette(format!("${name}")));
            }
            return self.palette(selection, name.trim());
        }
        let value = read_value(value)?;
        let mut terms = Vec::new();
        for part in selection.split('+').flat_map(split_and) {
            if part.trim().is_empty() {
                return Err(LightError::NoChannels);
            }
            terms.push(self.term(part)?);
        }
        match value {
            Value::Level(level) => {
                // Intensities and everything else merge differently, so they
                // are told apart.
                let mut intensities = Vec::new();
                let mut others = Vec::new();
                for term in terms {
                    match term {
                        Term::Slots(more) => intensities.extend(more),
                        Term::Fixtures {
                            name,
                            fixtures,
                            parameter,
                        } => {
                            for (slot, intensity) in
                                parameter_slots(&name, &fixtures, parameter.as_deref())?
                            {
                                if intensity {
                                    intensities.push(slot);
                                } else {
                                    others.push(slot);
                                }
                            }
                        }
                    }
                }
                let mut assignments = Vec::new();
                for (mut slots, intensity) in [(intensities, true), (others, false)] {
                    slots.sort_unstable();
                    slots.dedup();
                    if !slots.is_empty() || (intensity && assignments.is_empty()) {
                        assignments.push(Assignment {
                            slots,
                            level,
                            intensity,
                            fade: None,
                            delay: None,
                        });
                    }
                }
                Ok(assignments)
            }
            Value::Colour(colour) => {
                let mut assignments = Vec::new();
                for term in terms {
                    let Term::Fixtures {
                        name,
                        fixtures,
                        parameter: None,
                    } = term
                    else {
                        return Err(LightError::ColourNeedsFixtures(selection.trim().to_owned()));
                    };
                    let before = assignments.len();
                    for fixture in fixtures {
                        assignments.extend(colour_assignments(fixture, colour)?);
                    }
                    if assignments.len() == before {
                        return Err(LightError::NoColour(name));
                    }
                }
                Ok(assignments)
            }
        }
    }
}

/// `+` and the word `and` both join terms.
fn split_and(part: &str) -> impl Iterator<Item = &str> {
    let mut rest = part;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let lower = rest.to_ascii_lowercase();
        match lower.find(" and ") {
            Some(at) => {
                let (term, tail) = rest.split_at(at);
                rest = &tail[" and ".len()..];
                Some(term)
            }
            None => Some(std::mem::take(&mut rest)),
        }
    })
}

/// The slot of each of a fixture's channels, with its parameter's name.
fn channels(fixture: &Fixture) -> Result<Vec<(String, Slot)>, LightError> {
    let last = usize::from(fixture.address) + fixture.parameters.len().max(1) - 1;
    if fixture.universe == 0 || fixture.address == 0 || last > UNIVERSE_SIZE {
        return Err(LightError::OutOfUniverse(fixture.name.clone()));
    }
    Ok(fixture
        .parameters
        .iter()
        .zip(fixture.address..)
        .map(|(parameter, address)| {
            (
                normalize(parameter),
                Slot {
                    universe: fixture.universe,
                    address,
                },
            )
        })
        .collect())
}

/// Which channels a level goes to on some fixtures: the named parameter, or
/// the intensity, or, on fixtures that have none, every channel.
fn parameter_slots(
    name: &str,
    fixtures: &[&Fixture],
    parameter: Option<&str>,
) -> Result<Vec<(Slot, bool)>, LightError> {
    let is_intensity = |name: &str| name == "intensity" || name == "dimmer";
    let mut slots = Vec::new();
    for fixture in fixtures {
        let channels = channels(fixture)?;
        match parameter {
            Some(parameter) => slots.extend(
                channels
                    .iter()
                    .filter(|(name, _)| name == parameter)
                    .map(|(name, slot)| (*slot, is_intensity(name))),
            ),
            None => {
                let intensity: Vec<(Slot, bool)> = channels
                    .iter()
                    .filter(|(name, _)| is_intensity(name))
                    .map(|(_, slot)| (*slot, true))
                    .collect();
                if intensity.is_empty() {
                    slots.extend(channels.iter().map(|(_, slot)| (*slot, false)));
                } else {
                    slots.extend(intensity);
                }
            }
        }
    }
    if let (Some(parameter), true) = (parameter, slots.is_empty()) {
        return Err(LightError::NoParameter {
            target: name.to_owned(),
            parameter: parameter.to_owned(),
        });
    }
    Ok(slots)
}

/// A colour on one fixture: red, green and blue as they are, cyan, magenta
/// and yellow as what they take away. Nothing for a fixture with neither.
fn colour_assignments(fixture: &Fixture, colour: [f32; 3]) -> Result<Vec<Assignment>, LightError> {
    let mut assignments = Vec::new();
    for (parameter, slot) in channels(fixture)? {
        let level = match parameter.as_str() {
            "red" => colour[0],
            "green" => colour[1],
            "blue" => colour[2],
            "cyan" => 1.0 - colour[0],
            "magenta" => 1.0 - colour[1],
            "yellow" => 1.0 - colour[2],
            _ => continue,
        };
        assignments.push(Assignment {
            slots: vec![slot],
            level,
            intensity: false,
            fade: None,
            delay: None,
        });
    }
    Ok(assignments)
}

/// Reads one command made of DMX addresses only, with no patch: channels
/// joined by `+` (or `and`), single or as ranges with `thru`, then `@` (or
/// `=`) and a level in percent, `full` or `out`.
///
/// ```
/// use mazzalab_lighting::parse_command;
/// let look = parse_command("1 thru 4 + 2/10 @ 75").unwrap();
/// assert_eq!(look.slots.len(), 5);
/// assert_eq!(look.level, 0.75);
/// ```
pub fn parse_command(line: &str) -> Result<Assignment, LightError> {
    let mut assignments = Patch::default().parse(line)?;
    // Without fixtures there is no colour, so there is a single level.
    Ok(assignments.remove(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn addresses(line: &str) -> Vec<(u16, u16)> {
        parse_command(line)
            .unwrap()
            .slots
            .iter()
            .map(|slot| (slot.universe, slot.address))
            .collect()
    }

    fn effect(patch: &Patch, line: &str) -> Effect {
        match patch.parse_line(line).unwrap() {
            Line::Effect(effect) => effect,
            other => panic!("{line}: {other:?}"),
        }
    }

    #[test]
    fn a_line_can_take_its_own_time() {
        let fixtures = [
            Fixture::dimmer("Back", 1, 3).with_parameters(["red", "green", "blue"]),
            Fixture::dimmer("Front", 1, 20),
        ];
        let palettes = [Palette {
            name: "Warm".into(),
            lines: vec!["#ff8000".into(), "red @ 50 fade 1".into()],
        }];
        let patch = Patch::new(&fixtures, &[]).with_palettes(&palettes);
        let secs = |s: f32| Some(Duration::from_secs_f32(s));
        let fade = |line: &str| -> Vec<Option<Duration>> {
            patch.parse(line).unwrap().iter().map(|a| a.fade).collect()
        };
        assert_eq!(fade("1 thru 3 @ 50"), [None]);
        assert_eq!(fade("1 thru 3 @ 50 fade 3"), [secs(3.0)]);
        let both = patch.parse("1 @ 50 delay 2 fade 3").unwrap();
        assert_eq!((both[0].delay, both[0].fade), (secs(2.0), secs(3.0)));
        let both = patch.parse("1 @ 50 fade 3 delay 1,5s").unwrap();
        assert_eq!((both[0].delay, both[0].fade), (secs(1.5), secs(3.0)));
        assert!(matches!(
            patch.parse("1 @ 50 delay"),
            Err(LightError::BadFade(_)) | Err(LightError::BadLevel(_))
        ));
        assert_eq!(fade("1 @ full FADE 2,5s"), [secs(2.5)]);
        assert_eq!(fade("back @ #ff0000 fade 4"), [secs(4.0); 3]);
        // A palette takes the time of the line unless one of its own lines has one.
        assert_eq!(
            fade("back @ $warm fade 2"),
            [secs(2.0), secs(2.0), secs(2.0), secs(1.0), secs(1.0)]
        );
        // A name with "fade" in it is not a time.
        let fades = [Fixture::dimmer("Fade", 1, 9)];
        assert_eq!(
            Patch::new(&fades, &[]).parse("fade @ 50").unwrap()[0].fade,
            None
        );
        assert!(matches!(
            patch.parse("1 @ 50 fade"),
            Err(LightError::BadFade(_)) | Err(LightError::BadLevel(_))
        ));
        assert!(matches!(
            patch.parse("1 @ 50 fade soon"),
            Err(LightError::BadFade(_))
        ));
        assert!(matches!(
            patch.parse("1 @ 50 fade -1"),
            Err(LightError::BadFade(_))
        ));
    }

    #[test]
    fn effect_lines_name_their_steps_and_settings() {
        let fixtures = [
            Fixture::dimmer("Left", 1, 1),
            Fixture::dimmer("Right", 1, 2),
            Fixture::dimmer("Back", 1, 3).with_parameters(["red", "green", "blue"]),
        ];
        let groups = [FixtureGroup {
            name: "Front".into(),
            members: vec!["Left".into(), "Right".into()],
        }];
        let patch = Patch::new(&fixtures, &groups);

        let chase = effect(&patch, "front effect chase");
        assert_eq!(chase.wave, Wave::Chase);
        assert_eq!(chase.steps.len(), 2);
        assert_eq!((chase.rate, chase.depth, chase.spread), (1.0, 1.0, 0.0));

        // Each fixture is a step, with all its channels; ranges step per channel.
        let rgb = effect(
            &patch,
            "back + 10 thru 12 effect sine period 4 depth 30% spread 50",
        );
        assert_eq!(rgb.steps.len(), 4);
        assert_eq!(rgb.steps[0].len(), 3);
        assert_eq!((rgb.rate, rgb.depth, rgb.spread), (0.25, 0.3, 0.5));

        // A circle takes the pan and the tilt of each fixture.
        let mover = Fixture::dimmer("Mover", 1, 30).with_parameters(["intensity", "pan", "tilt"]);
        let movers = [mover];
        let circle = effect(&Patch::new(&movers, &[]), "mover effect circle depth 40");
        assert_eq!(circle.wave, Wave::Circle);
        assert_eq!(circle.steps.len(), 1);
        assert_eq!(
            circle.steps[0]
                .iter()
                .map(|s| s.address)
                .collect::<Vec<_>>(),
            [31, 32]
        );
        assert!(patch.parse_line("left effect circle").is_err());
        assert!(patch.parse_line("1 thru 3 effect circle").is_err());

        // A rainbow takes the red, green and blue of each fixture.
        let rainbow = effect(&patch, "back effect rainbow period 5");
        assert_eq!(rainbow.wave, Wave::Rainbow);
        assert_eq!(rainbow.steps, vec![rgb.steps[0].clone()]);

        let fast = effect(&patch, "1 thru 3 EFFECT Random rate 5hz");
        assert_eq!(fast.rate, 5.0);

        // Lines with a level are still looks.
        assert!(matches!(patch.parse_line("front @ 50"), Ok(Line::Look(_))));
    }

    #[test]
    fn a_broken_effect_is_explained() {
        let patch = Patch::default();
        let explain = |line: &str| patch.parse_line(line).unwrap_err().to_string();
        assert!(explain("1 effect").contains("needs a kind"));
        assert!(explain("1 effect wobble").contains("not an effect"));
        assert!(explain("1 effect sine rate").contains("needs a value"));
        assert!(explain("1 effect sine rate fast").contains("not a number"));
        assert!(explain("1 effect sine rate 100").contains("0.01 to 20"));
        assert!(explain("1 effect sine depth 150").contains("0 to 100"));
        assert!(explain("1 effect sine colour 3").contains("not an effect setting"));
        assert!(explain("nowhere effect sine").contains("neither a fixture nor a group"));
        assert!(explain(" effect sine").contains("no channels"));
    }

    #[test]
    fn single_channels_ranges_and_sums() {
        assert_eq!(addresses("7 @ 50"), [(1, 7)]);
        assert_eq!(addresses("1 thru 3 @ 50"), [(1, 1), (1, 2), (1, 3)]);
        assert_eq!(addresses("1-3 @ 50"), [(1, 1), (1, 2), (1, 3)]);
        assert_eq!(
            addresses("5 + 1 THRU 2 and 9 @ full"),
            [(1, 1), (1, 2), (1, 5), (1, 9)]
        );
        assert_eq!(addresses("5 AND 6 @ full"), [(1, 5), (1, 6)]);
        // Named twice, set once.
        assert_eq!(addresses("1 thru 2 + 2 @ 10"), [(1, 1), (1, 2)]);
    }

    #[test]
    fn other_universes() {
        assert_eq!(addresses("2/7 @ 50"), [(2, 7)]);
        assert_eq!(addresses("2/1 thru 3 @ 50"), [(2, 1), (2, 2), (2, 3)]);
        assert_eq!(addresses("2/1 thru 2/2 @ 50"), [(2, 1), (2, 2)]);
        assert_eq!(parse_command("all @ out").unwrap().slots.len(), 512);
        let second = parse_command("3/all @ 0").unwrap();
        assert_eq!(second.slots.len(), 512);
        assert!(second.slots.iter().all(|slot| slot.universe == 3));
    }

    #[test]
    fn levels() {
        let level = |line| parse_command(line).unwrap().level;
        assert_eq!(level("1 @ 0"), 0.0);
        assert_eq!(level("1 @ 50"), 0.5);
        assert_eq!(level("1 @ 12,5 %"), 0.125);
        assert_eq!(level("1 @ Full"), 1.0);
        assert_eq!(level("1 @ out"), 0.0);
        assert_eq!(level("1 = 75"), 0.75);
    }

    #[test]
    fn mistakes_are_explained() {
        assert_eq!(parse_command("1 thru 10"), Err(LightError::NoLevel));
        assert_eq!(
            parse_command("1 @ bright"),
            Err(LightError::BadLevel("bright".into()))
        );
        assert_eq!(
            parse_command("1 @ 101"),
            Err(LightError::BadLevel("101".into()))
        );
        assert_eq!(
            parse_command("1 @ #12345"),
            Err(LightError::BadLevel("#12345".into()))
        );
        assert_eq!(
            parse_command("0 @ 50"),
            Err(LightError::BadChannel("0".into()))
        );
        assert_eq!(
            parse_command("513 @ 50"),
            Err(LightError::BadChannel("513".into()))
        );
        assert_eq!(
            parse_command("front wash @ 50"),
            Err(LightError::UnknownName("front wash".into()))
        );
        assert_eq!(
            parse_command("1 @ #ff0000"),
            Err(LightError::ColourNeedsFixtures("1".into()))
        );
        assert!(matches!(
            parse_command("10 thru 1 @ 50"),
            Err(LightError::BadRange(_))
        ));
        assert!(matches!(
            parse_command("1/5 thru 2/6 @ 50"),
            Err(LightError::BadRange(_))
        ));
        assert_eq!(parse_command(" @ 50"), Err(LightError::NoChannels));
        assert_eq!(parse_command("1 + @ 50"), Err(LightError::NoChannels));
    }

    /// Two dimmers on stage, an LED bar with a dimmer and a moving head
    /// with CMY on universe 2.
    fn rig() -> (Vec<Fixture>, Vec<FixtureGroup>) {
        let fixtures = vec![
            Fixture::dimmer("Front left", 1, 1),
            Fixture::dimmer("Front right", 1, 2),
            Fixture::dimmer("Cyc", 1, 10).with_parameters(["intensity", "red", "green", "blue"]),
            Fixture::dimmer("Spot", 2, 101).with_parameters([
                "pan",
                "tilt",
                "intensity",
                "cyan",
                "magenta",
                "yellow",
            ]),
            Fixture::dimmer("Par", 1, 20).with_parameters(["red", "green", "blue"]),
        ];
        let group = |name: &str, members: &[&str]| FixtureGroup {
            name: name.into(),
            members: members.iter().map(|member| (*member).to_owned()).collect(),
        };
        let groups = vec![
            group("Front wash", &["Front left", "Front right"]),
            group("Colour", &["Cyc", "Spot", "Par"]),
            // Groups in groups, even in a loop, and a fixture named twice.
            group(
                "Everything",
                &["front wash", "Colour", "Front left", "Everything"],
            ),
        ];
        (fixtures, groups)
    }

    fn set(patch: &Patch, line: &str) -> Vec<(u16, u16, f32)> {
        let mut out: Vec<(u16, u16, f32)> = patch
            .parse(line)
            .unwrap()
            .into_iter()
            .flat_map(|assignment| {
                assignment
                    .slots
                    .into_iter()
                    .map(move |slot| (slot.universe, slot.address, assignment.level))
            })
            .collect();
        out.sort_by_key(|(universe, address, _)| (*universe, *address));
        out
    }

    #[test]
    fn fixtures_and_groups_by_name() {
        let (fixtures, groups) = rig();
        let patch = Patch::new(&fixtures, &groups);
        assert_eq!(set(&patch, "front left @ 50"), [(1, 1, 0.5)]);
        assert_eq!(
            set(&patch, "  FRONT   wash @ full"),
            [(1, 1, 1.0), (1, 2, 1.0)]
        );
        // The intensity, wherever it is among the channels.
        assert_eq!(set(&patch, "spot @ 40"), [(2, 103, 0.4)]);
        // Without one, every channel.
        assert_eq!(
            set(&patch, "par @ 20"),
            [(1, 20, 0.2), (1, 21, 0.2), (1, 22, 0.2)]
        );
        // Mixed with addresses.
        assert_eq!(
            set(&patch, "front right + 2/1 and cyc @ 30"),
            [(1, 2, 0.3), (1, 10, 0.3), (2, 1, 0.3)]
        );
        // Groups of groups, each fixture once.
        assert_eq!(set(&patch, "everything @ out").len(), 2 + 1 + 1 + 3);
    }

    #[test]
    fn parameters() {
        let (fixtures, groups) = rig();
        let patch = Patch::new(&fixtures, &groups);
        assert_eq!(set(&patch, "spot.pan @ 50"), [(2, 101, 0.5)]);
        assert_eq!(
            set(&patch, "Front wash.Intensity @ 10"),
            [(1, 1, 0.1), (1, 2, 0.1)]
        );
        // Fixtures of the group that lack the parameter are left alone.
        assert_eq!(
            set(&patch, "colour.red @ full"),
            [(1, 11, 1.0), (1, 20, 1.0)]
        );
        assert_eq!(
            patch.parse("front wash.pan @ 50"),
            Err(LightError::NoParameter {
                target: "front wash".into(),
                parameter: "pan".into()
            })
        );
        assert_eq!(
            patch.parse("ghost.red @ 50"),
            Err(LightError::UnknownName("ghost.red".into()))
        );
    }

    #[test]
    fn colours() {
        let (fixtures, groups) = rig();
        let patch = Patch::new(&fixtures, &groups);
        assert_eq!(
            set(&patch, "cyc @ #ff8000"),
            [(1, 11, 1.0), (1, 12, 128.0 / 255.0), (1, 13, 0.0)]
        );
        // Subtractive mixing takes away what is not wanted.
        assert_eq!(
            set(&patch, "spot @ #FF0000"),
            [(2, 104, 0.0), (2, 105, 1.0), (2, 106, 1.0)]
        );
        // A group colours those of its fixtures that can.
        assert_eq!(set(&patch, "everything @ #ffffff").len(), 9);
        assert_eq!(
            patch.parse("front wash @ #ffffff"),
            Err(LightError::NoColour("front wash".into()))
        );
        assert_eq!(
            patch.parse("cyc.red @ #ffffff"),
            Err(LightError::ColourNeedsFixtures("cyc.red".into()))
        );
    }

    #[test]
    fn palettes_stand_for_values_and_parameters() {
        let (fixtures, groups) = rig();
        let palette = |name: &str, lines: &[&str]| Palette {
            name: name.into(),
            lines: lines.iter().map(|line| (*line).to_owned()).collect(),
        };
        let palettes = vec![
            palette("Warm", &["#ff8000"]),
            palette("Half", &["50"]),
            palette("Stage Left", &["pan @ 25", "tilt @ 60", ""]),
            palette("Empty", &["", "  "]),
            palette("Loop", &["$warm"]),
        ];
        let patch = Patch::new(&fixtures, &groups).with_palettes(&palettes);

        // A palette of a value is that value; names ignore case and spacing.
        assert_eq!(set(&patch, "cyc @ $WARM"), set(&patch, "cyc @ #ff8000"));
        assert_eq!(
            set(&patch, "front wash @ $ half"),
            set(&patch, "front wash @ 50")
        );
        // Parameters go to each fixture it selects.
        assert_eq!(
            set(&patch, "spot @ $stage left"),
            [(2, 101, 0.25), (2, 102, 0.6)]
        );
        assert_eq!(set(&patch, "spot @ $stage left"), {
            let mut both = set(&patch, "spot.pan @ 25");
            both.extend(set(&patch, "spot.tilt @ 60"));
            both
        });
        // Mistakes say what is wrong.
        let explain = |line: &str| patch.parse(line).unwrap_err();
        assert_eq!(
            explain("cyc @ $nope"),
            LightError::UnknownPalette("nope".into())
        );
        assert_eq!(
            explain("cyc @ $empty"),
            LightError::EmptyPalette("Empty".into())
        );
        assert_eq!(
            explain("cyc @ $loop"),
            LightError::NestedPalette("$warm".into())
        );
        assert_eq!(
            explain("1 thru 3 @ $stage left"),
            LightError::PaletteNeedsFixtures("1 thru 3".into())
        );
        // Without palettes, a name is not a level.
        assert!(Patch::new(&fixtures, &groups).parse("cyc @ $warm").is_err());
    }

    #[test]
    fn a_broken_patch_is_reported() {
        let fixtures =
            vec![Fixture::dimmer("Edge", 1, 511).with_parameters(["red", "green", "blue"])];
        let groups = vec![FixtureGroup {
            name: "Stray".into(),
            members: vec!["Nobody".into()],
        }];
        let patch = Patch::new(&fixtures, &groups);
        assert_eq!(
            patch.parse("edge @ 50"),
            Err(LightError::OutOfUniverse("Edge".into()))
        );
        assert_eq!(
            patch.parse("stray @ 50"),
            Err(LightError::UnknownName("nobody".into()))
        );
    }
}
