//! Object-based panning: a room with speakers at places, and a sound put
//! somewhere in it. The room works out how much of the sound each speaker
//! gets, as a routing matrix the mixer already understands.
//!
//! Positions are whole centimetres from the listener's seat (the origin):
//! `x` grows to the right, `y` away from the seat towards the stage.
//!
//! Two ways of panning:
//! * **DBAP** (distance-based amplitude panning): every speaker plays, the
//!   nearer the louder. It does not care how the speakers are arranged, so it
//!   suits rooms of any shape, and the listener need not sit in the middle.
//! * **VBAP** (vector-base amplitude panning, in two dimensions): the sound
//!   comes from the direction of its position, shared between the two
//!   speakers on either side of it. Sharper than DBAP, for speakers placed
//!   round a seat.
//!
//! Both keep the total power the same wherever the sound goes.

use serde::{Deserialize, Serialize};

/// The most speakers a room has.
pub const MAX_SPEAKERS: usize = 64;

/// The farthest a position may be from the seat: 100 m.
pub const MAX_DISTANCE_CM: i32 = 10_000;

/// A gain below this is not worth a crosspoint.
const AUDIBLE: f64 = 1.0e-4;

/// One loudspeaker of the room.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Speaker {
    pub name: String,
    pub x: i32,
    pub y: i32,
    /// The output channel of the device it is wired to, from 0.
    pub channel: u8,
}

/// How the room spreads a sound over its speakers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Panner {
    #[default]
    Dbap,
    Vbap,
}

fn default_rolloff() -> u8 {
    6
}

fn default_blur() -> u16 {
    50
}

fn is_default_rolloff(value: &u8) -> bool {
    *value == default_rolloff()
}

fn is_default_blur(value: &u16) -> bool {
    *value == default_blur()
}

/// The speakers and the way they are panned.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Room {
    #[serde(default)]
    pub speakers: Vec<Speaker>,
    #[serde(default)]
    pub panner: Panner,
    /// DBAP: how many dB a speaker loses each time its distance doubles.
    /// 6 is what free air does.
    #[serde(
        default = "default_rolloff",
        skip_serializing_if = "is_default_rolloff"
    )]
    pub rolloff_db: u8,
    /// DBAP: a distance in centimetres added to every speaker's, so that a
    /// sound right on a speaker does not play from it alone.
    #[serde(default = "default_blur", skip_serializing_if = "is_default_blur")]
    pub blur_cm: u16,
}

impl Default for Room {
    fn default() -> Self {
        Self {
            speakers: Vec::new(),
            panner: Panner::Dbap,
            rolloff_db: default_rolloff(),
            blur_cm: default_blur(),
        }
    }
}

/// Where a cue's sound is put in the room.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Placement {
    pub x: i32,
    pub y: i32,
    /// The channels of a stereo or multichannel file stand this many
    /// centimetres apart, side by side (left to right), round the position.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub width: u32,
}

fn is_zero(value: &u32) -> bool {
    *value == 0
}

/// The most points a path may have.
pub const MAX_PATH_POINTS: usize = 32;

/// `steps` places evenly along the length of the path through `path`, the
/// last being the path's end: where a sound moving along it is, one step
/// after the other. Positions and widths are worked out between the points.
/// Nothing for an empty path or no steps.
pub fn along(path: &[Placement], steps: usize) -> Vec<Placement> {
    let Some(first) = path.first() else {
        return Vec::new();
    };
    let path = &path[..path.len().min(MAX_PATH_POINTS)];
    let point = |p: &Placement| (f64::from(p.x), f64::from(p.y), f64::from(p.width));
    let lengths: Vec<f64> = path
        .windows(2)
        .map(|pair| {
            let (a, b) = (point(&pair[0]), point(&pair[1]));
            ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2)).sqrt()
        })
        .collect();
    let total: f64 = lengths.iter().sum();
    (1..=steps)
        .map(|step| {
            if total <= 0.0 {
                return *path.last().unwrap_or(first);
            }
            let mut left = total * step as f64 / steps as f64;
            for (pair, length) in path.windows(2).zip(&lengths) {
                if left <= *length || std::ptr::eq(&pair[1], path.last().unwrap()) {
                    let t = if *length > 0.0 {
                        (left / length).clamp(0.0, 1.0)
                    } else {
                        1.0
                    };
                    let (a, b) = (point(&pair[0]), point(&pair[1]));
                    return Placement {
                        x: (a.0 + (b.0 - a.0) * t).round() as i32,
                        y: (a.1 + (b.1 - a.1) * t).round() as i32,
                        width: (a.2 + (b.2 - a.2) * t).round().max(0.0) as u32,
                    };
                }
                left -= length;
            }
            *path.last().unwrap_or(first)
        })
        .collect()
}

impl Room {
    /// What every speaker of the room gets of a sound at (`x`, `y`) in
    /// centimetres, as (output channel, gain) pairs, loudest first. The
    /// squares of the gains add up to 1 (a room with no speakers has none).
    pub fn gains(&self, x: f64, y: f64) -> Vec<(usize, f64)> {
        let mut gains = match self.panner {
            Panner::Vbap => self.vbap(x, y).unwrap_or_else(|| self.dbap(x, y)),
            Panner::Dbap => self.dbap(x, y),
        };
        // Speakers wired to the same channel play together: their gains add.
        gains.sort_by_key(|(channel, _)| *channel);
        let mut merged: Vec<(usize, f64)> = Vec::new();
        for (channel, gain) in gains {
            match merged.last_mut() {
                Some((last, total)) if *last == channel => *total += gain,
                _ => merged.push((channel, gain)),
            }
        }
        merged.sort_by(|a, b| b.1.total_cmp(&a.1));
        merged
    }

    fn dbap(&self, x: f64, y: f64) -> Vec<(usize, f64)> {
        if self.speakers.is_empty() {
            return Vec::new();
        }
        // Gain falls as 1 / d^a, and a dB loss of `rolloff` per doubling is
        // a = rolloff / 6.02.
        let a = f64::from(self.rolloff_db) / 6.0206;
        let blur = f64::from(self.blur_cm).max(1.0);
        let raw: Vec<f64> = self
            .speakers
            .iter()
            .map(|speaker| {
                let dx = x - f64::from(speaker.x);
                let dy = y - f64::from(speaker.y);
                (dx * dx + dy * dy + blur * blur).sqrt().powf(-a)
            })
            .collect();
        let power: f64 = raw.iter().map(|gain| gain * gain).sum();
        let scale = power.sqrt().recip();
        self.speakers
            .iter()
            .zip(raw)
            .map(|(speaker, gain)| (usize::from(speaker.channel), gain * scale))
            .collect()
    }

    /// Two-dimensional VBAP, or `None` when the room cannot do it for this
    /// position (fewer than two speakers, a sound on the seat itself, or
    /// one outside every pair of neighbours), when DBAP stands in.
    fn vbap(&self, x: f64, y: f64) -> Option<Vec<(usize, f64)>> {
        if self.speakers.len() < 2 || x.hypot(y) < 1.0 {
            return None;
        }
        // Speakers by the direction they are in, seen from the seat.
        let mut ring: Vec<(f64, usize)> = self
            .speakers
            .iter()
            .filter(|speaker| speaker.x != 0 || speaker.y != 0)
            .map(|speaker| {
                (
                    f64::from(speaker.x).atan2(f64::from(speaker.y)),
                    usize::from(speaker.channel),
                )
            })
            .collect();
        if ring.len() < 2 {
            return None;
        }
        ring.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (px, py) = {
            let length = x.hypot(y);
            (x / length, y / length)
        };
        for (index, &(first, first_channel)) in ring.iter().enumerate() {
            let (second, second_channel) = ring[(index + 1) % ring.len()];
            // The unit vectors of the two speakers.
            let (ax, ay) = (first.sin(), first.cos());
            let (bx, by) = (second.sin(), second.cos());
            let determinant = ax * by - ay * bx;
            if determinant.abs() < 1.0e-9 {
                // Both the same way, or exactly opposite: no span between them.
                continue;
            }
            // p = g1 * a + g2 * b
            let g1 = (px * by - py * bx) / determinant;
            let g2 = (ax * py - ay * px) / determinant;
            // Inside the pair, and the pair is the short way round.
            if g1 >= -1.0e-9 && g2 >= -1.0e-9 && determinant < 0.0 {
                let (g1, g2) = (g1.max(0.0), g2.max(0.0));
                let norm = g1.hypot(g2);
                if norm < 1.0e-9 {
                    return None;
                }
                return Some(vec![
                    (first_channel, g1 / norm),
                    (second_channel, g2 / norm),
                ]);
            }
        }
        // All the speakers on one side: the nearest in direction plays alone.
        let nearest = ring
            .iter()
            .max_by(|a, b| {
                let da = a.0.sin() * px + a.0.cos() * py;
                let db = b.0.sin() * px + b.0.cos() * py;
                da.total_cmp(&db)
            })
            .map(|&(_, channel)| channel)?;
        Some(vec![(nearest, 1.0)])
    }

    /// The routing matrix (`[file channel][output channel]`, in dB) that puts
    /// a file of `channels` channels at `placement`. Channels of a wider file
    /// stand side by side round the position, `placement.width` apart.
    pub fn matrix(&self, placement: Placement, channels: usize) -> Vec<Vec<Option<f64>>> {
        let outputs = self
            .speakers
            .iter()
            .map(|speaker| usize::from(speaker.channel) + 1)
            .max()
            .unwrap_or(0);
        let channels = channels.max(1);
        (0..channels)
            .map(|channel| {
                let offset =
                    (channel as f64 - (channels as f64 - 1.0) / 2.0) * f64::from(placement.width);
                let mut row = vec![None; outputs];
                for (output, gain) in
                    self.gains(f64::from(placement.x) + offset, f64::from(placement.y))
                {
                    if gain > AUDIBLE {
                        row[output] = Some(20.0 * gain.log10());
                    }
                }
                row
            })
            .collect()
    }
}

/// The matrix a cue plays through: the one put in the room if it has a
/// placement and the room has speakers, else the cue's own.
pub fn effective_matrix(
    matrix: &Option<Vec<Vec<Option<f64>>>>,
    placement: Option<Placement>,
    room: Option<&Room>,
    channels: usize,
) -> Option<Vec<Vec<Option<f64>>>> {
    match (placement, room) {
        (Some(placement), Some(room)) if !room.speakers.is_empty() => {
            Some(room.matrix(placement, channels))
        }
        _ => matrix.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn speaker(name: &str, x: i32, y: i32, channel: u8) -> Speaker {
        Speaker {
            name: name.to_owned(),
            x,
            y,
            channel,
        }
    }

    /// Left and right in front, and two behind.
    fn quad(panner: Panner) -> Room {
        Room {
            speakers: vec![
                speaker("FL", -300, 400, 0),
                speaker("FR", 300, 400, 1),
                speaker("RL", -300, -400, 2),
                speaker("RR", 300, -400, 3),
            ],
            panner,
            ..Room::default()
        }
    }

    fn power(gains: &[(usize, f64)]) -> f64 {
        gains.iter().map(|(_, gain)| gain * gain).sum()
    }

    fn gain_of(gains: &[(usize, f64)], channel: usize) -> f64 {
        gains
            .iter()
            .find(|(candidate, _)| *candidate == channel)
            .map_or(0.0, |(_, gain)| *gain)
    }

    #[test]
    fn a_sound_on_a_speaker_is_mostly_that_speaker_and_the_power_is_kept() {
        let room = quad(Panner::Dbap);
        let gains = room.gains(-300.0, 400.0);
        assert!((power(&gains) - 1.0).abs() < 1e-9);
        assert_eq!(gains[0].0, 0);
        assert!(gains[0].1 > gain_of(&gains, 1));
    }

    #[test]
    fn a_sound_in_the_middle_is_the_same_in_every_speaker() {
        let gains = quad(Panner::Dbap).gains(0.0, 0.0);
        for (_, gain) in &gains {
            assert!((gain - 0.5).abs() < 1e-9);
        }
    }

    #[test]
    fn dbap_moving_right_moves_the_sound_to_the_right_speakers() {
        let room = quad(Panner::Dbap);
        let left = room.gains(-250.0, 100.0);
        let right = room.gains(250.0, 100.0);
        assert!(gain_of(&left, 0) > gain_of(&left, 1));
        assert!(gain_of(&right, 1) > gain_of(&right, 0));
        // Front beats back for a sound in front.
        assert!(gain_of(&left, 0) > gain_of(&left, 2));
    }

    #[test]
    fn a_steeper_rolloff_makes_the_nearest_speaker_stand_out_more() {
        let mut room = quad(Panner::Dbap);
        let gentle = room.gains(-300.0, 300.0)[0].1;
        room.rolloff_db = 12;
        let steep = room.gains(-300.0, 300.0)[0].1;
        assert!(steep > gentle);
    }

    #[test]
    fn vbap_shares_a_sound_between_the_two_speakers_either_side() {
        // Straight ahead, between the two front speakers.
        let room = quad(Panner::Vbap);
        let ahead = room.gains(0.0, 500.0);
        assert_eq!(ahead.len(), 2);
        assert!((gain_of(&ahead, 0) - gain_of(&ahead, 1)).abs() < 1e-9);
        assert!((power(&ahead) - 1.0).abs() < 1e-9);
        // On a speaker's own direction: that speaker alone.
        let on = room.gains(300.0, 400.0);
        assert!((gain_of(&on, 1) - 1.0).abs() < 1e-9);
        assert!(gain_of(&on, 0).abs() < 1e-9);
        // To the side, between the front and rear on that side.
        let side = room.gains(1000.0, 0.0);
        assert!(gain_of(&side, 1) > 0.0 && gain_of(&side, 3) > 0.0);
        assert!(gain_of(&side, 0) == 0.0 && gain_of(&side, 2) == 0.0);
    }

    #[test]
    fn vbap_makes_the_two_speakers_of_a_stereo_pair_a_pan_law() {
        let room = Room {
            speakers: vec![speaker("L", -200, 300, 0), speaker("R", 200, 300, 1)],
            panner: Panner::Vbap,
            ..Room::default()
        };
        let left = room.gains(-200.0, 300.0);
        assert!((gain_of(&left, 0) - 1.0).abs() < 1e-9);
        let centre = room.gains(0.0, 300.0);
        assert!((gain_of(&centre, 0) - std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-9);
        // Behind the listener, outside the pair: the nearest one by direction.
        let behind = room.gains(0.0, -300.0);
        assert!((power(&behind) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn vbap_on_the_seat_or_with_one_speaker_falls_back_to_dbap() {
        let room = quad(Panner::Vbap);
        let seat = room.gains(0.0, 0.0);
        assert_eq!(seat.len(), 4);
        let alone = Room {
            speakers: vec![speaker("Only", 0, 300, 2)],
            panner: Panner::Vbap,
            ..Room::default()
        };
        assert_eq!(alone.gains(100.0, 0.0), vec![(2, 1.0)]);
    }

    #[test]
    fn speakers_on_one_channel_play_together() {
        let room = Room {
            speakers: vec![speaker("A", -100, 100, 0), speaker("B", 100, 100, 0)],
            ..Room::default()
        };
        let gains = room.gains(0.0, 100.0);
        assert_eq!(gains.len(), 1);
        assert!(gains[0].1 > 1.0, "two speakers on a channel add up");
    }

    #[test]
    fn a_room_with_no_speakers_has_no_gains() {
        assert!(Room::default().gains(0.0, 0.0).is_empty());
        assert!(
            Room::default()
                .matrix(Placement::default(), 2)
                .iter()
                .all(Vec::is_empty)
        );
    }

    #[test]
    fn the_matrix_has_a_row_per_file_channel_and_a_column_per_output() {
        let room = quad(Panner::Dbap);
        let mono = room.matrix(
            Placement {
                x: 0,
                y: 0,
                width: 0,
            },
            1,
        );
        assert_eq!(mono.len(), 1);
        assert_eq!(mono[0].len(), 4);
        // -6 dB each: four speakers at a quarter of the power.
        assert!((mono[0][0].unwrap() + 6.0206).abs() < 1e-3);

        // A stereo file with its channels apart: the left channel sits left.
        let stereo = room.matrix(
            Placement {
                x: 0,
                y: 400,
                width: 600,
            },
            2,
        );
        assert_eq!(stereo.len(), 2);
        assert!(stereo[0][0].unwrap() > stereo[0][1].unwrap());
        assert!(stereo[1][1].unwrap() > stereo[1][0].unwrap());
    }

    #[test]
    fn a_speaker_that_would_not_be_heard_gets_no_crosspoint() {
        let room = Room {
            speakers: vec![speaker("Near", 0, 100, 0), speaker("Far", 0, 100_000, 1)],
            rolloff_db: 24,
            blur_cm: 1,
            ..Room::default()
        };
        let matrix = room.matrix(
            Placement {
                x: 0,
                y: 100,
                width: 0,
            },
            1,
        );
        assert!(matrix[0][0].is_some());
        assert!(matrix[0][1].is_none());
    }

    #[test]
    fn a_placement_replaces_the_cues_matrix_only_in_a_room_with_speakers() {
        let own = Some(vec![vec![Some(-3.0)]]);
        let placed = Placement {
            x: 0,
            y: 100,
            width: 0,
        };
        let room = quad(Panner::Dbap);
        assert_ne!(effective_matrix(&own, Some(placed), Some(&room), 1), own);
        assert_eq!(effective_matrix(&own, None, Some(&room), 1), own);
        assert_eq!(effective_matrix(&own, Some(placed), None, 1), own);
        assert_eq!(
            effective_matrix(&own, Some(placed), Some(&Room::default()), 1),
            own
        );
    }

    #[test]
    fn a_room_survives_the_show_file() {
        let room = quad(Panner::Vbap);
        let json = serde_json::to_string(&room).unwrap();
        assert_eq!(serde_json::from_str::<Room>(&json).unwrap(), room);
        // Defaults are not written.
        assert!(!json.contains("rolloff_db") && !json.contains("blur_cm"));
    }

    fn at(x: i32, y: i32) -> Placement {
        Placement { x, y, width: 0 }
    }

    #[test]
    fn a_path_is_walked_evenly_by_length_and_ends_where_it_ends() {
        // Along a corner: 100 cm right, then 100 cm up. Four steps are 50 cm each.
        let path = [at(0, 0), at(100, 0), at(100, 100)];
        let steps = along(&path, 4);
        assert_eq!(
            steps,
            vec![at(50, 0), at(100, 0), at(100, 50), at(100, 100)]
        );
        // One step is the end; one point, or no length, stays put.
        assert_eq!(along(&path, 1), vec![at(100, 100)]);
        assert_eq!(along(&[at(7, 8)], 3), vec![at(7, 8); 3]);
        assert_eq!(along(&[at(7, 8), at(7, 8)], 2), vec![at(7, 8); 2]);
        assert!(along(&[], 3).is_empty() && along(&path, 0).is_empty());
    }

    #[test]
    fn a_path_moves_the_width_with_the_position() {
        let path = [
            Placement {
                x: 0,
                y: 0,
                width: 0,
            },
            Placement {
                x: 200,
                y: 0,
                width: 100,
            },
        ];
        let steps = along(&path, 2);
        assert_eq!(
            steps[0],
            Placement {
                x: 100,
                y: 0,
                width: 50
            }
        );
        assert_eq!(
            steps[1],
            Placement {
                x: 200,
                y: 0,
                width: 100
            }
        );
    }
}
