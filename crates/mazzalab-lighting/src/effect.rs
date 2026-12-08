//! Effects: waves, chases and random flicker that move the level of the
//! slots a held Light cue names.
//!
//! An effect does not set a level, it modulates the one the look gives: the
//! factor goes from 1 (the look as it is) down to `1 - depth`, following the
//! wave. So `front @ 100` with `front effect sine` breathes between full and
//! out, and with `depth 30` between full and 70%.

use std::collections::HashMap;

use crate::command::Slot;

/// How the level moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wave {
    /// A smooth swell, full at the start of each cycle.
    Sine,
    /// Climbs from out to full over each cycle and drops back.
    Ramp,
    /// Full for half a cycle, out for the other half.
    Square,
    /// One step at a time is full, the others out: the cycle is shared
    /// between the steps.
    Chase,
    /// Every step takes a new level at random each cycle.
    Random,
    /// The colour of each step travels round the hue wheel, once a cycle.
    /// Its steps are fixtures with red, green and blue, and it takes their
    /// colour over (as much as the depth) instead of dimming it.
    Rainbow,
    /// The pan and the tilt of each step go round a circle once a cycle,
    /// around where the look has them, with a radius of half the depth. Its
    /// steps are fixtures with a pan and a tilt, in that order.
    Circle,
}

impl Wave {
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "sine" | "wave" => Self::Sine,
            "ramp" | "saw" => Self::Ramp,
            "square" | "flash" => Self::Square,
            "chase" => Self::Chase,
            "random" | "flicker" => Self::Random,
            "rainbow" => Self::Rainbow,
            "circle" => Self::Circle,
            _ => return None,
        })
    }
}

/// A wave over some steps. Each step is one fixture (or one channel) and
/// all the slots of a step move together.
#[derive(Debug, Clone, PartialEq)]
pub struct Effect {
    pub wave: Wave,
    /// Cycles a second.
    pub rate: f32,
    /// How far down the level goes, from 0.0 to 1.0.
    pub depth: f32,
    /// How much of a cycle the wave is behind between the first step and
    /// the last, from 0.0 (all together) to 1.0.
    pub spread: f32,
    pub steps: Vec<Vec<Slot>>,
    step_of: HashMap<Slot, usize>,
}

impl Effect {
    pub fn new(wave: Wave, rate: f32, depth: f32, spread: f32, steps: Vec<Vec<Slot>>) -> Self {
        let mut step_of = HashMap::new();
        for (index, step) in steps.iter().enumerate() {
            for slot in step {
                step_of.entry(*slot).or_insert(index);
            }
        }
        Self {
            wave,
            rate,
            depth: depth.clamp(0.0, 1.0),
            spread: spread.clamp(0.0, 1.0),
            steps,
            step_of,
        }
    }

    /// How far the effect takes over, from 0.0 to 1.0.
    pub fn depth(&self) -> f32 {
        self.depth
    }

    /// What the level of `slot` is multiplied by `seconds` after the effect
    /// began; 1.0 for a slot the effect does not name.
    pub fn factor(&self, slot: Slot, seconds: f32) -> f32 {
        if matches!(self.wave, Wave::Rainbow | Wave::Circle) {
            return 1.0;
        }
        let Some(&step) = self.step_of.get(&slot) else {
            return 1.0;
        };
        1.0 - self.depth * (1.0 - self.level(step, seconds))
    }

    /// How far a circle moves `slot`, which is the pan (first of a step) or
    /// the tilt (second) of a step, from where the look has it; `None` for
    /// other slots and the other waves.
    pub fn offset(&self, slot: Slot, seconds: f32) -> Option<f32> {
        if self.wave != Wave::Circle {
            return None;
        }
        let &step = self.step_of.get(&slot)?;
        let component = self.steps[step].iter().position(|known| *known == slot)?;
        let count = self.steps.len().max(1);
        let cycles = f64::from(seconds) * f64::from(self.rate);
        let turn = (cycles + f64::from(self.spread) * step as f64 / count as f64).rem_euclid(1.0);
        let angle = turn * std::f64::consts::TAU;
        let radius = f64::from(self.depth) * 0.5;
        match component {
            0 => Some((radius * angle.cos()) as f32),
            1 => Some((radius * angle.sin()) as f32),
            _ => None,
        }
    }

    /// The level a rainbow gives `slot`, which is one of the red, green and
    /// blue of a step; `None` for slots it does not colour and for the
    /// other waves.
    pub fn colour(&self, slot: Slot, seconds: f32) -> Option<f32> {
        if self.wave != Wave::Rainbow {
            return None;
        }
        let &step = self.step_of.get(&slot)?;
        let component = self.steps[step].iter().position(|known| *known == slot)?;
        let count = self.steps.len().max(1);
        let cycles = f64::from(seconds) * f64::from(self.rate);
        let hue = (cycles + f64::from(self.spread) * step as f64 / count as f64).rem_euclid(1.0);
        // Hue at full saturation and value, one component of it.
        let sector = hue * 6.0;
        let rise = sector.fract() as f32;
        let (red, green, blue) = match sector as u8 {
            0 => (1.0, rise, 0.0),
            1 => (1.0 - rise, 1.0, 0.0),
            2 => (0.0, 1.0, rise),
            3 => (0.0, 1.0 - rise, 1.0),
            4 => (rise, 0.0, 1.0),
            _ => (1.0, 0.0, 1.0 - rise),
        };
        [red, green, blue].get(component).copied()
    }

    /// The wave of a step, from 0.0 to 1.0.
    fn level(&self, step: usize, seconds: f32) -> f32 {
        let count = self.steps.len().max(1);
        let cycles = f64::from(seconds) * f64::from(self.rate);
        let behind = f64::from(self.spread) * step as f64 / count as f64;
        let phase = (cycles + behind).rem_euclid(1.0) as f32;
        match self.wave {
            Wave::Sine => 0.5 + 0.5 * (std::f32::consts::TAU * phase).cos(),
            Wave::Ramp => phase,
            Wave::Square => f32::from(u8::from(phase < 0.5)),
            Wave::Chase => {
                let turn = cycles.rem_euclid(1.0);
                f32::from(u8::from((turn * count as f64) as usize == step))
            }
            Wave::Random => random(step as u64, cycles.floor() as i64 as u64),
            // Handled by `colour`: the level of a step is not dimmed.
            Wave::Rainbow | Wave::Circle => 1.0,
        }
    }
}

/// A repeatable number from 0.0 to 1.0 for a step in a cycle.
fn random(step: u64, cycle: u64) -> f32 {
    // SplitMix64 on the two numbers.
    let mut z = step
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(cycle.wrapping_mul(0xD1B5_4A32_D192_ED03))
        .wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    (z >> 40) as f32 / (1_u64 << 24) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slot(address: u16) -> Slot {
        Slot {
            universe: 1,
            address,
        }
    }

    fn steps(count: u16) -> Vec<Vec<Slot>> {
        (1..=count).map(|address| vec![slot(address)]).collect()
    }

    #[test]
    fn a_sine_breathes_between_full_and_the_depth() {
        let effect = Effect::new(Wave::Sine, 1.0, 0.4, 0.0, steps(2));
        assert!((effect.factor(slot(1), 0.0) - 1.0).abs() < 1e-6);
        assert!((effect.factor(slot(1), 0.5) - 0.6).abs() < 1e-5);
        assert!((effect.factor(slot(1), 1.0) - 1.0).abs() < 1e-5);
        // Together, with no spread.
        assert_eq!(effect.factor(slot(1), 0.3), effect.factor(slot(2), 0.3));
        // Slots it does not name are left alone.
        assert_eq!(effect.factor(slot(9), 0.5), 1.0);
    }

    #[test]
    fn spread_puts_the_steps_behind_one_another() {
        let effect = Effect::new(Wave::Ramp, 1.0, 1.0, 1.0, steps(4));
        // A ramp climbing, each step a quarter of a cycle further on.
        for (index, expected) in [0.0, 0.25, 0.5, 0.75].into_iter().enumerate() {
            let got = effect.factor(slot(index as u16 + 1), 0.0);
            assert!((got - expected).abs() < 1e-6, "step {index}: {got}");
        }
    }

    #[test]
    fn a_chase_lights_one_step_at_a_time() {
        let effect = Effect::new(Wave::Chase, 1.0, 1.0, 0.0, steps(4));
        for (seconds, on) in [(0.0, 1), (0.3, 2), (0.6, 3), (0.9, 4), (1.1, 1)] {
            let lit: Vec<u16> = (1..=4)
                .filter(|address| effect.factor(slot(*address), seconds) > 0.5)
                .collect();
            assert_eq!(lit, vec![on], "at {seconds}");
        }
    }

    #[test]
    fn a_square_flashes() {
        let effect = Effect::new(Wave::Square, 2.0, 1.0, 0.0, steps(1));
        assert_eq!(effect.factor(slot(1), 0.1), 1.0);
        assert_eq!(effect.factor(slot(1), 0.3), 0.0);
        assert_eq!(effect.factor(slot(1), 0.6), 1.0);
    }

    #[test]
    fn random_is_repeatable_and_varies_by_step_and_cycle() {
        let effect = Effect::new(Wave::Random, 1.0, 1.0, 0.0, steps(8));
        let again = effect.clone();
        let at = |effect: &Effect, address, seconds| effect.factor(slot(address), seconds);
        // Steady within a cycle, the same on a second run.
        assert_eq!(at(&effect, 1, 0.1), at(&effect, 1, 0.9));
        assert_eq!(at(&effect, 3, 2.5), at(&again, 3, 2.5));
        // Not all alike, and in range.
        let values: Vec<f32> = (1..=8).map(|a| at(&effect, a, 0.5)).collect();
        assert!(values.iter().all(|v| (0.0..=1.0).contains(v)));
        assert!(values.iter().any(|v| (*v - values[0]).abs() > 0.01));
        let later: Vec<f32> = (1..=8).map(|a| at(&effect, a, 1.5)).collect();
        assert_ne!(values, later);
    }

    #[test]
    fn a_circle_moves_pan_and_tilt_round_where_the_look_has_them() {
        let effect = Effect::new(Wave::Circle, 1.0, 0.4, 0.0, vec![vec![slot(1), slot(2)]]);
        let at = |address: u16, seconds: f32| effect.offset(slot(address), seconds).unwrap();
        // Radius 0.2: right at the start, up a quarter on, left, down.
        assert!((at(1, 0.0) - 0.2).abs() < 1e-5 && at(2, 0.0).abs() < 1e-5);
        assert!(at(1, 0.25).abs() < 1e-5 && (at(2, 0.25) - 0.2).abs() < 1e-5);
        assert!((at(1, 0.5) + 0.2).abs() < 1e-5);
        assert!((at(2, 0.75) + 0.2).abs() < 1e-5);
        assert_eq!(effect.factor(slot(1), 0.3), 1.0);
        assert_eq!(effect.offset(slot(9), 0.0), None);
    }

    #[test]
    fn a_rainbow_takes_the_colour_round_the_wheel() {
        let groups = vec![
            vec![slot(1), slot(2), slot(3)],
            vec![slot(4), slot(5), slot(6)],
        ];
        let effect = Effect::new(Wave::Rainbow, 1.0, 1.0, 0.5, groups);
        let rgb = |step: u16, seconds: f32| {
            [1, 2, 3].map(|c| effect.colour(slot(step * 3 + c), seconds).unwrap())
        };
        let near =
            |got: [f32; 3], want: [f32; 3]| got.iter().zip(want).all(|(g, w)| (g - w).abs() < 1e-4);
        // Red at the start, then yellow, green, cyan, blue, magenta.
        assert!(near(rgb(0, 0.0), [1.0, 0.0, 0.0]));
        assert!(near(rgb(0, 1.0 / 6.0), [1.0, 1.0, 0.0]));
        assert!(near(rgb(0, 2.0 / 6.0), [0.0, 1.0, 0.0]));
        assert!(near(rgb(0, 0.5), [0.0, 1.0, 1.0]));
        assert!(near(rgb(0, 4.0 / 6.0), [0.0, 0.0, 1.0]));
        assert!(near(rgb(0, 5.0 / 6.0), [1.0, 0.0, 1.0]));
        assert!(near(rgb(0, 1.0), [1.0, 0.0, 0.0]));
        // The second step is a quarter of a turn on: spread 0.5 over two steps.
        assert!(near(rgb(1, 0.0), [0.5, 1.0, 0.0]));
        // It dims nothing, and colours nothing else.
        assert_eq!(effect.factor(slot(1), 0.3), 1.0);
        assert_eq!(effect.colour(slot(9), 0.0), None);
        let sine = Effect::new(Wave::Sine, 1.0, 1.0, 0.0, steps(1));
        assert_eq!(sine.colour(slot(1), 0.0), None);
    }

    #[test]
    fn every_slot_of_a_step_moves_together() {
        let effect = Effect::new(
            Wave::Square,
            1.0,
            1.0,
            0.0,
            vec![vec![slot(1), slot(2), slot(3)]],
        );
        assert_eq!(effect.factor(slot(1), 0.7), 0.0);
        assert_eq!(effect.factor(slot(3), 0.7), 0.0);
    }
}
