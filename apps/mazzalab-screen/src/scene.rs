//! What one stage shows: a player for each video that is up, and the
//! pictures they give.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};

use mazzalab_core::{CueId, TextStyle};
use mazzalab_decode::{Player, Region};
use mazzalab_render::{Layer, Picture, stage_layers};
use mazzalab_video::{Content, StageItem, StageState};

use crate::link::media_url;
use crate::text::TextPainter;

/// Where the files of the cues come from.
#[derive(Debug, Clone)]
pub struct Source {
    pub server: String,
    pub passcode: Option<String>,
    pub ffmpeg: Option<PathBuf>,
}

#[derive(Debug)]
enum Video {
    /// Being opened: FFmpeg is asked about the file, which can take a moment.
    Opening(Receiver<Result<Player, String>>),
    Playing {
        player: Box<Player>,
        /// The moment of the picture last taken from it.
        shown: Option<f64>,
        /// The show has been told it played out.
        reported: bool,
    },
    /// Could not be opened; it is not tried again until the item is gone.
    Failed,
}

#[derive(Debug)]
struct Slot {
    region: Region,
    video: Video,
}

/// The videos of one stage.
#[derive(Debug)]
pub struct Scene {
    stage: String,
    source: Source,
    slots: HashMap<CueId, Slot>,
    pictures: HashMap<CueId, Picture>,
    /// What went wrong, once each, for the person at the machine.
    problems: Vec<String>,
    /// The texts that have been drawn, to draw again only if they change.
    texts: HashMap<CueId, (String, TextStyle)>,
    /// Made when the first text comes: it reads the machine's fonts.
    painter: Option<TextPainter>,
}

fn region(content: &Content) -> Option<Region> {
    match content {
        Content::Video {
            start_time,
            end_time,
            looped,
            hold,
            rate,
            ..
        } => Some(Region {
            start: *start_time,
            end: *end_time,
            looped: *looped,
            hold: *hold,
            rate: *rate,
        }),
        Content::Text { .. } => None,
    }
}

impl Scene {
    pub fn new(stage: &str, source: Source) -> Self {
        Self {
            stage: stage.to_owned(),
            source,
            slots: HashMap::new(),
            pictures: HashMap::new(),
            problems: Vec::new(),
            texts: HashMap::new(),
            painter: None,
        }
    }

    /// Takes what went wrong since the last time it was asked.
    pub fn take_problems(&mut self) -> Vec<String> {
        std::mem::take(&mut self.problems)
    }

    /// Brings the videos up to `now` on the show's clock: opens those that
    /// have come up, drops those that are gone, and takes the picture of
    /// the moment from each. Returns the cues whose file has played out.
    pub fn advance(&mut self, state: &StageState, now: f64) -> Vec<CueId> {
        let size = state
            .stages
            .iter()
            .find(|stage| stage.name == self.stage)
            .map_or((1920, 1080), |stage| (stage.width, stage.height));
        let items: Vec<&StageItem> = state
            .items
            .iter()
            .filter(|item| item.stage == self.stage)
            .collect();

        let up: HashSet<CueId> = items.iter().map(|item| item.cue).collect();
        self.slots.retain(|cue, _| up.contains(cue));
        self.pictures.retain(|cue, _| up.contains(cue));
        self.texts.retain(|cue, _| up.contains(cue));

        let mut ended = Vec::new();
        for item in items {
            let Some(wanted) = region(&item.content) else {
                if let Content::Text { text, style } = &item.content {
                    self.paint(item.cue, text, style, size.0);
                }
                continue;
            };
            // A cue that comes up again with other trims starts over.
            if self
                .slots
                .get(&item.cue)
                .is_some_and(|slot| slot.region != wanted)
            {
                self.slots.remove(&item.cue);
                self.pictures.remove(&item.cue);
            }
            if !self.slots.contains_key(&item.cue) {
                let video = self.open(item.cue, wanted, size);
                self.slots.insert(
                    item.cue,
                    Slot {
                        region: wanted,
                        video,
                    },
                );
            }
            let Some(slot) = self.slots.get_mut(&item.cue) else {
                continue;
            };
            if let Video::Opening(opened) = &slot.video {
                match opened.try_recv() {
                    Ok(Ok(player)) => {
                        slot.video = Video::Playing {
                            player: Box::new(player),
                            shown: None,
                            reported: false,
                        };
                    }
                    Ok(Err(error)) => {
                        self.problems.push(error);
                        slot.video = Video::Failed;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => {}
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => slot.video = Video::Failed,
                }
            }
            if let Video::Playing {
                player,
                shown,
                reported,
            } = &mut slot.video
            {
                let position = item.position(now);
                if let Some(frame) = player.frame_at(position)
                    && *shown != Some(frame.time)
                {
                    *shown = Some(frame.time);
                    if let Ok(picture) = Picture::new(frame.width, frame.height, frame.rgba.clone())
                    {
                        self.pictures.insert(item.cue, picture);
                    }
                }
                if !*reported && player.finished(position) {
                    *reported = true;
                    ended.push(item.cue);
                }
            }
        }
        ended
    }

    /// Draws a text, unless it is the one already drawn.
    fn paint(&mut self, cue: CueId, text: &str, style: &TextStyle, stage_width: u32) {
        if self
            .texts
            .get(&cue)
            .is_some_and(|(drawn, with)| drawn == text && with == style)
        {
            return;
        }
        let painter = self.painter.get_or_insert_with(TextPainter::new);
        if !painter.has_fonts() {
            if !self.texts.contains_key(&cue) {
                self.problems
                    .push("there are no fonts on this machine: texts are not shown".into());
            }
        } else if let Some(picture) = painter.paint(text, style, stage_width as f32) {
            self.pictures.insert(cue, picture);
        } else {
            self.pictures.remove(&cue);
        }
        // Remembered even when nothing could be drawn, so as not to try at every frame.
        self.texts.insert(cue, (text.to_owned(), style.clone()));
    }

    fn open(&mut self, cue: CueId, region: Region, size: (u32, u32)) -> Video {
        let Some(ffmpeg) = self.source.ffmpeg.clone() else {
            self.problems
                .push("no FFmpeg that runs was found: videos are not shown".into());
            return Video::Failed;
        };
        let url = media_url(&self.source.server, cue, self.source.passcode.as_deref());
        let (sender, opened) = channel();
        let spawned = std::thread::Builder::new()
            .name("mazzalab-open".into())
            .spawn(move || {
                let player = Player::open(&ffmpeg, &url, region, size)
                    .map_err(|error| format!("cue {cue}: {error}"));
                let _ = sender.send(player);
            });
        match spawned {
            Ok(_) => Video::Opening(opened),
            Err(_) => Video::Failed,
        }
    }

    /// The layers to draw, lowest first.
    pub fn layers<'a>(&'a self, state: &StageState, now: f64) -> Vec<Layer<'a>> {
        stage_layers(state, &self.stage, now, |item| self.pictures.get(&item.cue))
    }

    /// Whether every video that is up has a picture.
    pub fn ready(&self, state: &StageState) -> bool {
        state
            .items
            .iter()
            .filter(|item| item.stage == self.stage)
            .all(|item| self.pictures.contains_key(&item.cue))
    }
}
