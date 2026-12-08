//! The state of every DMX slot, and the fades between looks.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use mazzalab_core::CueId;

use crate::UNIVERSE_SIZE;
use crate::command::{Assignment, Slot};
use crate::effect::Effect;

#[derive(Debug, Clone, Copy)]
struct Fade {
    from: f32,
    to: f32,
    start: Duration,
    length: Duration,
}

#[derive(Debug, Clone, Copy, Default)]
struct Channel {
    level: f32,
    fade: Option<Fade>,
    /// An intensity (merged highest takes precedence) rather than a colour,
    /// a position or the like (latest takes precedence).
    intensity: bool,
    /// When it was last given a level, to tell which is the latest.
    seq: u64,
}

/// What one source of looks has set: the show's tracking looks, or a held
/// Light cue.
#[derive(Debug, Clone, Default)]
struct Layer {
    /// `None` for the tracking looks.
    owner: Option<CueId>,
    channels: BTreeMap<Slot, Channel>,
    /// Being let go: its intensities are fading out, and it goes when done.
    releasing: bool,
    /// Effects that move what this layer names, with when each began.
    effects: Vec<(Effect, Duration)>,
}

/// Every slot a show has touched, from two kinds of look.
///
/// A look applied with [`apply`](Self::apply) takes over the slots it names
/// (latest takes precedence) and leaves the others where they are, so looks
/// build on each other the way they do on a tracking console.
///
/// A look held with [`hold`](Self::hold) stays a layer of its own until it is
/// [released](Self::release), and layers merge the way consoles do: the
/// highest of the intensities that name a slot wins (HTP), and for anything
/// else (colours, positions) the latest to name it wins (LTP). Letting a layer
/// go brings back what is under it.
///
/// Time is whatever the caller says it is: the rig does no I/O and gives the
/// same output for the same calls.
#[derive(Debug, Clone)]
pub struct Rig {
    /// The tracking looks first, then held ones in the order they came.
    layers: Vec<Layer>,
    seq: u64,
    /// The last time the rig was told, which effects run on.
    now: Duration,
}

impl Default for Rig {
    fn default() -> Self {
        Self {
            layers: vec![Layer::default()],
            seq: 0,
            now: Duration::ZERO,
        }
    }
}

fn start(layer: &mut Layer, assignments: &[Assignment], fade: Duration, now: Duration, seq: u64) {
    for assignment in assignments {
        let fade = assignment.fade.unwrap_or(fade);
        let delay = assignment.delay.unwrap_or_default();
        let to = assignment.level.clamp(0.0, 1.0);
        for slot in &assignment.slots {
            let channel = layer.channels.entry(*slot).or_default();
            channel.intensity = assignment.intensity;
            channel.seq = seq;
            if fade.is_zero() && delay.is_zero() {
                channel.level = to;
                channel.fade = None;
            } else {
                // A delay alone is a jump that waits: a fade of one millisecond.
                channel.fade = Some(Fade {
                    from: channel.level,
                    to,
                    start: now + delay,
                    length: fade.max(Duration::from_millis(1)),
                });
            }
        }
    }
}

impl Rig {
    pub fn new() -> Self {
        Self::default()
    }

    /// Sends slots to new levels over `fade`, starting at `now` from
    /// wherever each of them is at that moment.
    pub fn apply(&mut self, assignments: &[Assignment], fade: Duration, now: Duration) {
        self.advance(now);
        self.seq += 1;
        let seq = self.seq;
        start(&mut self.layers[0], assignments, fade, now, seq);
    }

    /// Holds a look as a layer of its own, owned by `owner`, which merges
    /// with the others until it is released, with `effects` moving what it
    /// names from `now` on. Holding again replaces what that owner held.
    pub fn hold(
        &mut self,
        owner: CueId,
        assignments: &[Assignment],
        effects: &[Effect],
        fade: Duration,
        now: Duration,
    ) {
        self.advance(now);
        self.seq += 1;
        let seq = self.seq;
        let at = self
            .layers
            .iter()
            .position(|layer| layer.owner == Some(owner));
        let layer = match at {
            Some(at) => &mut self.layers[at],
            None => {
                self.layers.push(Layer {
                    owner: Some(owner),
                    ..Layer::default()
                });
                self.layers.last_mut().unwrap_or_else(|| unreachable!())
            }
        };
        layer.releasing = false;
        layer.effects = effects.iter().map(|effect| (effect.clone(), now)).collect();
        start(layer, assignments, fade, now, seq);
    }

    /// Lets go of what `owner` held: its intensities fade out over `fade`
    /// and everything else goes at once, and what was under shows again.
    pub fn release(&mut self, owner: CueId, fade: Duration, now: Duration) {
        self.advance(now);
        let Some(at) = self
            .layers
            .iter()
            .position(|layer| layer.owner == Some(owner))
        else {
            return;
        };
        let layer = &mut self.layers[at];
        layer.channels.retain(|_, channel| channel.intensity);
        if fade.is_zero() || layer.channels.is_empty() {
            self.layers.remove(at);
            return;
        }
        layer.releasing = true;
        for channel in layer.channels.values_mut() {
            channel.fade = Some(Fade {
                from: channel.level,
                to: 0.0,
                start: now,
                length: fade,
            });
        }
    }

    /// Whether `owner` holds a look.
    pub fn holds(&self, owner: CueId) -> bool {
        self.layers
            .iter()
            .any(|layer| layer.owner == Some(owner) && !layer.releasing)
    }

    /// Moves every running fade to where it is at `now`. Returns whether any
    /// level changed.
    pub fn advance(&mut self, now: Duration) -> bool {
        // Effects move with every moment.
        let mut changed =
            now != self.now && self.layers.iter().any(|layer| !layer.effects.is_empty());
        self.now = now;
        for layer in &mut self.layers {
            for channel in layer.channels.values_mut() {
                let Some(fade) = channel.fade else {
                    continue;
                };
                let elapsed = now.saturating_sub(fade.start);
                let level = if elapsed >= fade.length {
                    channel.fade = None;
                    fade.to
                } else {
                    let t = elapsed.as_secs_f32() / fade.length.as_secs_f32();
                    fade.from + (fade.to - fade.from) * t
                };
                changed |= level != channel.level;
                channel.level = level;
            }
        }
        // A released layer goes once everything of it has faded out.
        let before = self.layers.len();
        self.layers
            .retain(|layer| !layer.releasing || layer.channels.values().any(|c| c.fade.is_some()));
        changed || self.layers.len() != before
    }

    /// Whether any slot is still on its way to a level.
    pub fn is_fading(&self) -> bool {
        self.layers.iter().any(|layer| {
            !layer.effects.is_empty()
                || layer
                    .channels
                    .values()
                    .any(|channel| channel.fade.is_some())
        })
    }

    fn slots(&self) -> BTreeSet<Slot> {
        self.layers
            .iter()
            .flat_map(|layer| layer.channels.keys().copied())
            .collect()
    }

    /// The universes that have ever been given a level, in order.
    pub fn universes(&self) -> Vec<u16> {
        let mut universes: Vec<u16> = self.slots().into_iter().map(|slot| slot.universe).collect();
        universes.dedup();
        universes
    }

    /// The level of a slot, from 0.0 to 1.0, after merging the layers.
    pub fn level(&self, slot: Slot) -> f32 {
        let mut named = self
            .layers
            .iter()
            .filter_map(|layer| layer.channels.get(&slot))
            .peekable();
        if named.peek().is_none() {
            return 0.0;
        }
        let named: Vec<&Channel> = named.collect();
        let merged = if named.iter().all(|channel| channel.intensity) {
            named
                .iter()
                .fold(0.0, |most, channel| channel.level.max(most))
        } else {
            named
                .iter()
                .max_by_key(|channel| channel.seq)
                .map_or(0.0, |channel| channel.level)
        };
        let mut level = merged * self.effect_factor(slot);
        // A rainbow takes the colour over, as far as its depth says.
        for (effect, began) in self.layers.iter().flat_map(|layer| &layer.effects) {
            let seconds = self.now.saturating_sub(*began).as_secs_f32();
            if let Some(colour) = effect.colour(slot, seconds) {
                level += effect.depth() * (colour - level);
            }
        }
        // A circle moves pan and tilt about where the look has them.
        for (effect, began) in self.layers.iter().flat_map(|layer| &layer.effects) {
            let seconds = self.now.saturating_sub(*began).as_secs_f32();
            if let Some(offset) = effect.offset(slot, seconds) {
                level = (level + offset).clamp(0.0, 1.0);
            }
        }
        level
    }

    /// What the effects running on a slot multiply its level by.
    fn effect_factor(&self, slot: Slot) -> f32 {
        self.layers
            .iter()
            .flat_map(|layer| &layer.effects)
            .map(|(effect, began)| {
                effect.factor(slot, self.now.saturating_sub(*began).as_secs_f32())
            })
            .product()
    }

    /// One universe as the bytes that go on the wire.
    pub fn frame(&self, universe: u16) -> [u8; UNIVERSE_SIZE] {
        let mut frame = [0; UNIVERSE_SIZE];
        let first = Slot {
            universe,
            address: 1,
        };
        let last = Slot {
            universe,
            address: UNIVERSE_SIZE as u16,
        };
        let slots: BTreeSet<Slot> = self
            .layers
            .iter()
            .flat_map(|layer| layer.channels.range(first..=last).map(|(slot, _)| *slot))
            .collect();
        for slot in slots {
            frame[usize::from(slot.address) - 1] = (self.level(slot) * 255.0).round() as u8;
        }
        frame
    }

    /// Every slot that is not at zero, with its level as a DMX value.
    pub fn lit(&self) -> Vec<(Slot, u8)> {
        self.slots()
            .into_iter()
            .map(|slot| (slot, (self.level(slot) * 255.0).round() as u8))
            .filter(|(_, value)| *value > 0)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse_command;

    const fn slot(universe: u16, address: u16) -> Slot {
        Slot { universe, address }
    }

    fn secs(value: f32) -> Duration {
        Duration::from_secs_f32(value)
    }

    fn look(lines: &[&str]) -> Vec<Assignment> {
        lines
            .iter()
            .map(|line| parse_command(line).unwrap())
            .collect()
    }

    #[test]
    fn a_look_without_time_snaps() {
        let mut rig = Rig::new();
        rig.apply(
            &look(&["1 thru 2 @ 50", "2/3 @ full"]),
            Duration::ZERO,
            secs(0.0),
        );
        assert!(!rig.is_fading());
        assert_eq!(rig.frame(1)[..3], [128, 128, 0]);
        assert_eq!(rig.frame(2)[2], 255);
        assert_eq!(rig.universes(), [1, 2]);
        assert_eq!(
            rig.lit(),
            [(slot(1, 1), 128), (slot(1, 2), 128), (slot(2, 3), 255)]
        );
    }

    #[test]
    fn fades_run_from_where_each_slot_is() {
        let mut rig = Rig::new();
        rig.apply(&look(&["1 @ full"]), secs(4.0), secs(10.0));
        assert!(rig.is_fading());
        assert!(rig.advance(secs(11.0)));
        assert_eq!(rig.level(slot(1, 1)), 0.25);

        // A new look takes the slot over halfway and fades from there.
        rig.apply(&look(&["1 @ out"]), secs(2.0), secs(12.0));
        assert_eq!(rig.level(slot(1, 1)), 0.5);
        rig.advance(secs(13.0));
        assert_eq!(rig.level(slot(1, 1)), 0.25);
        rig.advance(secs(20.0));
        assert_eq!(rig.level(slot(1, 1)), 0.0);
        assert!(!rig.is_fading());
        // Nothing moves once the fades are done.
        assert!(!rig.advance(secs(21.0)));
    }

    #[test]
    fn looks_build_on_each_other() {
        let mut rig = Rig::new();
        rig.apply(&look(&["1 thru 4 @ 40"]), Duration::ZERO, secs(0.0));
        rig.apply(&look(&["2 @ full", "4 @ out"]), Duration::ZERO, secs(1.0));
        assert_eq!(rig.frame(1)[..4], [102, 255, 102, 0]);
        // Within one look the later line wins.
        rig.apply(&look(&["all @ 10", "1 @ 90"]), Duration::ZERO, secs(2.0));
        assert_eq!(rig.frame(1)[..3], [230, 26, 26]);
        assert_eq!(rig.frame(1)[511], 26);
    }

    fn colour(channel: u16, level: f32) -> Assignment {
        Assignment {
            slots: vec![slot(1, channel)],
            level,
            intensity: false,
            fade: None,
            delay: None,
        }
    }

    #[test]
    fn a_level_with_its_own_fade_ignores_the_one_of_the_cue() {
        let mut rig = Rig::new();
        let mut slow = colour(1, 1.0);
        slow.fade = Some(Duration::from_secs(4));
        let quick = colour(2, 1.0);
        rig.apply(&[slow, quick], Duration::from_secs(1), Duration::ZERO);
        rig.advance(Duration::from_secs(1));
        assert_eq!(rig.level(slot(1, 2)), 1.0);
        assert!((rig.level(slot(1, 1)) - 0.25).abs() < 1e-4);
    }

    #[test]
    fn a_level_can_wait_before_it_moves() {
        let mut rig = Rig::new();
        let mut late = colour(1, 1.0);
        late.delay = Some(Duration::from_secs(2));
        let mut slow = colour(2, 1.0);
        slow.delay = Some(Duration::from_secs(1));
        slow.fade = Some(Duration::from_secs(2));
        rig.apply(&[late, slow], Duration::ZERO, Duration::ZERO);
        rig.advance(Duration::from_millis(900));
        assert_eq!((rig.level(slot(1, 1)), rig.level(slot(1, 2))), (0.0, 0.0));
        rig.advance(Duration::from_secs(2));
        assert_eq!(rig.level(slot(1, 1)), 0.0);
        assert!((rig.level(slot(1, 2)) - 0.5).abs() < 1e-4);
        rig.advance(Duration::from_millis(2100));
        assert_eq!(rig.level(slot(1, 1)), 1.0);
        rig.advance(Duration::from_secs(4));
        assert_eq!(rig.level(slot(1, 2)), 1.0);
    }

    #[test]
    fn held_looks_merge_highest_takes_precedence_for_intensities() {
        let (a, b) = (CueId::new(), CueId::new());
        let mut rig = Rig::new();
        rig.hold(a, &look(&["1 @ 50"]), &[], Duration::ZERO, secs(0.0));
        rig.hold(
            b,
            &look(&["1 @ 30", "2 @ 80"]),
            &[],
            Duration::ZERO,
            secs(1.0),
        );
        assert_eq!(rig.frame(1)[..3], [128, 204, 0]);
        // The tracking looks merge with them too.
        rig.apply(&look(&["1 @ 90"]), Duration::ZERO, secs(2.0));
        assert_eq!(rig.frame(1)[0], 230);

        // Letting the highest go brings back the next.
        rig.apply(&look(&["1 @ out"]), Duration::ZERO, secs(3.0));
        rig.release(a, Duration::ZERO, secs(4.0));
        assert_eq!(rig.frame(1)[..2], [77, 204]);
        assert!(!rig.holds(a));
        assert!(rig.holds(b));
        rig.release(b, Duration::ZERO, secs(5.0));
        assert!(rig.lit().is_empty() || rig.lit().iter().all(|(_, v)| *v == 0));
    }

    #[test]
    fn for_anything_else_the_latest_wins_and_going_brings_back_the_one_under() {
        let (a, b) = (CueId::new(), CueId::new());
        let mut rig = Rig::new();
        rig.hold(a, &[colour(5, 1.0)], &[], Duration::ZERO, secs(0.0));
        rig.hold(b, &[colour(5, 0.2)], &[], Duration::ZERO, secs(1.0));
        assert_eq!(rig.frame(1)[4], 51);
        rig.release(b, Duration::ZERO, secs(2.0));
        assert_eq!(rig.frame(1)[4], 255);
    }

    #[test]
    fn an_effect_modulates_a_held_look_and_goes_with_it() {
        use crate::effect::{Effect, Wave};
        let a = CueId::from_u128(1);
        let at = |address| slot(1, address);
        let mut rig = Rig::new();
        let square = Effect::new(Wave::Square, 1.0, 1.0, 0.0, vec![vec![at(1)]]);
        rig.hold(
            a,
            &look(&["1 @ full", "2 @ full"]),
            &[square],
            Duration::ZERO,
            secs(10.0),
        );
        // Slot 1 follows the square from when the effect began; 2 is not named.
        assert!(rig.advance(secs(10.25)) || rig.level(at(1)) == 1.0);
        assert_eq!(rig.level(at(1)), 1.0);
        assert!(rig.advance(secs(10.75)));
        assert_eq!(rig.level(at(1)), 0.0);
        assert_eq!(rig.level(at(2)), 1.0);
        assert!(rig.is_fading(), "an effect keeps the rig moving");
        assert_eq!(rig.frame(1)[..2], [0, 255]);
        // Holding again replaces the effects, and letting go ends them.
        rig.hold(a, &look(&["1 @ full"]), &[], Duration::ZERO, secs(11.0));
        rig.advance(secs(11.75));
        assert_eq!(rig.level(at(1)), 1.0);
        assert!(!rig.is_fading());
    }

    #[test]
    fn a_released_layer_fades_out_and_then_is_gone() {
        let a = CueId::new();
        let mut rig = Rig::new();
        rig.hold(a, &look(&["1 @ full"]), &[], Duration::ZERO, secs(0.0));
        rig.release(a, secs(4.0), secs(10.0));
        assert!(rig.is_fading());
        assert!(!rig.holds(a));
        rig.advance(secs(12.0));
        assert_eq!(rig.level(slot(1, 1)), 0.5);
        rig.advance(secs(15.0));
        assert_eq!(rig.level(slot(1, 1)), 0.0);
        assert!(!rig.is_fading());
        // Holding the same look again while it fades out takes it back.
        let mut rig = Rig::new();
        rig.hold(a, &look(&["1 @ full"]), &[], Duration::ZERO, secs(0.0));
        rig.release(a, secs(4.0), secs(10.0));
        rig.hold(a, &look(&["1 @ full"]), &[], Duration::ZERO, secs(11.0));
        assert!(rig.holds(a));
        rig.advance(secs(20.0));
        assert_eq!(rig.level(slot(1, 1)), 1.0);
    }
}
