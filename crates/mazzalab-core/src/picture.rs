//! Effects on a picture: the colour adjustments and the blur of a video.
//!
//! They are the effects of CSS filters, with the same meaning and the same
//! amounts, so that the browser's stage (which applies them as a CSS filter)
//! and the native one (which applies the colour ones in its shader, as the
//! matrix [`color_transform`] makes of them) show the same picture.

use serde::{Deserialize, Serialize};

/// What an effect does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PictureEffectKind {
    /// Percent; 100 leaves it as it is, 0 is black.
    Brightness,
    /// Percent; 100 leaves it as it is, 0 is flat grey.
    Contrast,
    /// Percent; 100 leaves it as it is, 0 is grey, more is vivid.
    Saturation,
    /// Degrees round the colour wheel.
    Hue,
    /// Percent towards grey.
    Grayscale,
    /// Percent towards sepia.
    Sepia,
    /// Percent towards the negative.
    Invert,
    /// Pixels of the stage, the radius of the blur.
    Blur,
}

/// One effect on a picture, with its amount.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PictureEffect {
    pub kind: PictureEffectKind,
    pub amount: f64,
}

impl PictureEffect {
    /// The effect with an amount the picture can take: finite, and within
    /// what the effect means.
    pub fn sanitized(self) -> Self {
        use PictureEffectKind::*;
        let (neutral, least, most) = match self.kind {
            Brightness | Contrast | Saturation => (100.0, 0.0, 400.0),
            Hue => (0.0, -360.0, 360.0),
            Grayscale | Sepia | Invert => (0.0, 0.0, 100.0),
            Blur => (0.0, 0.0, 100.0),
        };
        let amount = if self.amount.is_finite() {
            self.amount.clamp(least, most)
        } else {
            neutral
        };
        Self { amount, ..self }
    }

    /// The effect does nothing at this amount.
    pub fn is_neutral(self) -> bool {
        use PictureEffectKind::*;
        let amount = self.sanitized().amount;
        match self.kind {
            Brightness | Contrast | Saturation => amount == 100.0,
            Hue => amount % 360.0 == 0.0,
            Grayscale | Sepia | Invert | Blur => amount == 0.0,
        }
    }
}

/// The effects a picture can take, in order: each cleaned up, and those that
/// do nothing left out.
pub fn sanitized(effects: &[PictureEffect]) -> Vec<PictureEffect> {
    effects
        .iter()
        .map(|effect| effect.sanitized())
        .filter(|effect| !effect.is_neutral())
        .collect()
}

/// What the colour effects do to a pixel: `rgb' = matrix * rgb + offset`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColorTransform {
    /// Row by row.
    pub matrix: [[f32; 3]; 3],
    pub offset: [f32; 3],
}

impl ColorTransform {
    /// Leaves colours as they are.
    pub const NONE: Self = Self {
        matrix: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        offset: [0.0; 3],
    };

    /// Whether this leaves colours as they are.
    pub fn is_none(&self) -> bool {
        *self == Self::NONE
    }

    /// The colour of a pixel after it (not clamped).
    pub fn apply(&self, rgb: [f32; 3]) -> [f32; 3] {
        let row = |index: usize| {
            self.matrix[index][0] * rgb[0]
                + self.matrix[index][1] * rgb[1]
                + self.matrix[index][2] * rgb[2]
                + self.offset[index]
        };
        [row(0), row(1), row(2)]
    }

    /// Doing `self` first and then `next`.
    fn then(&self, next: &Self) -> Self {
        let mut matrix = [[0.0; 3]; 3];
        for (row, out) in matrix.iter_mut().enumerate() {
            for (column, value) in out.iter_mut().enumerate() {
                *value = (0..3)
                    .map(|k| next.matrix[row][k] * self.matrix[k][column])
                    .sum();
            }
        }
        // next(self(rgb)) = next.matrix * self.matrix * rgb
        //                   + next.matrix * self.offset + next.offset
        Self {
            matrix,
            offset: next.apply(self.offset),
        }
    }

    fn of(effect: PictureEffect) -> Self {
        use PictureEffectKind::*;
        let amount = effect.sanitized().amount;
        let scale = |gain: f64, intercept: f64| Self {
            matrix: [
                [gain as f32, 0.0, 0.0],
                [0.0, gain as f32, 0.0],
                [0.0, 0.0, gain as f32],
            ],
            offset: [intercept as f32; 3],
        };
        let rows = |m: [[f64; 3]; 3]| Self {
            matrix: m.map(|row| row.map(|value| value as f32)),
            offset: [0.0; 3],
        };
        match effect.kind {
            Brightness => scale(amount / 100.0, 0.0),
            Contrast => {
                let gain = amount / 100.0;
                scale(gain, 0.5 - 0.5 * gain)
            }
            Saturation => {
                let s = amount / 100.0;
                rows([
                    [0.213 + 0.787 * s, 0.715 - 0.715 * s, 0.072 - 0.072 * s],
                    [0.213 - 0.213 * s, 0.715 + 0.285 * s, 0.072 - 0.072 * s],
                    [0.213 - 0.213 * s, 0.715 - 0.715 * s, 0.072 + 0.928 * s],
                ])
            }
            Hue => {
                let (sin, cos) = amount.to_radians().sin_cos();
                rows([
                    [
                        0.213 + cos * 0.787 - sin * 0.213,
                        0.715 - cos * 0.715 - sin * 0.715,
                        0.072 - cos * 0.072 + sin * 0.928,
                    ],
                    [
                        0.213 - cos * 0.213 + sin * 0.143,
                        0.715 + cos * 0.285 + sin * 0.140,
                        0.072 - cos * 0.072 - sin * 0.283,
                    ],
                    [
                        0.213 - cos * 0.213 - sin * 0.787,
                        0.715 - cos * 0.715 + sin * 0.715,
                        0.072 + cos * 0.928 + sin * 0.072,
                    ],
                ])
            }
            Grayscale => {
                let s = 1.0 - amount / 100.0;
                rows([
                    [
                        0.2126 + 0.7874 * s,
                        0.7152 - 0.7152 * s,
                        0.0722 - 0.0722 * s,
                    ],
                    [
                        0.2126 - 0.2126 * s,
                        0.7152 + 0.2848 * s,
                        0.0722 - 0.0722 * s,
                    ],
                    [
                        0.2126 - 0.2126 * s,
                        0.7152 - 0.7152 * s,
                        0.0722 + 0.9278 * s,
                    ],
                ])
            }
            Sepia => {
                let s = 1.0 - amount / 100.0;
                rows([
                    [0.393 + 0.607 * s, 0.769 - 0.769 * s, 0.189 - 0.189 * s],
                    [0.349 - 0.349 * s, 0.686 + 0.314 * s, 0.168 - 0.168 * s],
                    [0.272 - 0.272 * s, 0.534 - 0.534 * s, 0.131 + 0.869 * s],
                ])
            }
            Invert => {
                let a = amount / 100.0;
                scale(1.0 - 2.0 * a, a)
            }
            Blur => Self::NONE,
        }
    }
}

/// What the colour effects, one after the other, do to a pixel. The blur is
/// not a colour effect and is left to the caller.
pub fn color_transform(effects: &[PictureEffect]) -> ColorTransform {
    effects.iter().fold(ColorTransform::NONE, |all, effect| {
        all.then(&ColorTransform::of(*effect))
    })
}

/// The blur's radius in pixels: the effects' blurs added.
pub fn blur_radius(effects: &[PictureEffect]) -> f64 {
    effects
        .iter()
        .map(|effect| effect.sanitized())
        .filter(|effect| effect.kind == PictureEffectKind::Blur)
        .map(|effect| effect.amount)
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use PictureEffectKind::*;

    fn effect(kind: PictureEffectKind, amount: f64) -> PictureEffect {
        PictureEffect { kind, amount }
    }

    fn close(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-4)
    }

    #[test]
    fn no_effects_and_neutral_ones_leave_colours_alone() {
        assert!(color_transform(&[]).is_none());
        let neutral = [
            effect(Brightness, 100.0),
            effect(Contrast, 100.0),
            effect(Hue, 0.0),
            effect(Hue, 360.0),
            effect(Grayscale, 0.0),
            effect(Invert, 0.0),
        ];
        assert!(sanitized(&neutral).is_empty());
        for each in neutral {
            let transform = color_transform(&[each]);
            assert!(
                close(transform.apply([0.2, 0.5, 0.9]), [0.2, 0.5, 0.9]),
                "{each:?}"
            );
        }
    }

    #[test]
    fn each_effect_does_what_a_css_filter_does() {
        let pixel = [0.8, 0.4, 0.2];
        let go = |kind, amount| color_transform(&[effect(kind, amount)]).apply(pixel);
        assert!(close(go(Brightness, 50.0), [0.4, 0.2, 0.1]));
        assert!(close(go(Contrast, 0.0), [0.5, 0.5, 0.5]));
        assert!(close(go(Contrast, 200.0), [1.1, 0.3, -0.1]));
        assert!(close(go(Invert, 100.0), [0.2, 0.6, 0.8]));
        assert!(close(go(Invert, 50.0), [0.5, 0.5, 0.5]));
        // Fully grey: the luminance, in every channel.
        let luminance = 0.2126 * 0.8 + 0.7152 * 0.4 + 0.0722 * 0.2;
        assert!(close(go(Grayscale, 100.0), [luminance; 3]));
        let grey = go(Saturation, 0.0);
        assert!((grey[0] - grey[1]).abs() < 1e-4 && (grey[1] - grey[2]).abs() < 1e-4);
        // Turning the hue keeps the grey axis where it is.
        let white = color_transform(&[effect(Hue, 90.0)]).apply([1.0; 3]);
        assert!(close(white, [1.0; 3]));
        // Sepia on white is warm: red over green over blue.
        let warm = color_transform(&[effect(Sepia, 100.0)]).apply([1.0; 3]);
        assert!(warm[0] > warm[1] && warm[1] > warm[2]);
    }

    #[test]
    fn effects_apply_in_order() {
        let pixel = [0.5, 0.5, 0.5];
        let both = color_transform(&[effect(Invert, 100.0), effect(Brightness, 50.0)]).apply(pixel);
        // Inverted (0.5), then halved.
        assert!(close(both, [0.25; 3]));
        let other = color_transform(&[effect(Brightness, 50.0), effect(Invert, 100.0)])
            .apply([1.0, 0.0, 0.5]);
        // Halved (0.5, 0, 0.25), then inverted.
        assert!(close(other, [0.5, 1.0, 0.75]));
    }

    #[test]
    fn amounts_are_kept_within_what_they_mean() {
        assert_eq!(effect(Brightness, 9000.0).sanitized().amount, 400.0);
        assert_eq!(effect(Grayscale, -5.0).sanitized().amount, 0.0);
        assert_eq!(effect(Hue, f64::NAN).sanitized().amount, 0.0);
        assert_eq!(effect(Contrast, f64::INFINITY).sanitized().amount, 100.0);
    }

    #[test]
    fn blurs_add_up_and_are_no_colour_effect() {
        let effects = [effect(Blur, 4.0), effect(Blur, 2.5), effect(Sepia, 0.0)];
        assert_eq!(blur_radius(&effects), 6.5);
        assert!(color_transform(&effects).is_none());
        assert_eq!(sanitized(&effects).len(), 2);
    }

    #[test]
    fn effects_survive_the_show_file() {
        let json = r#"[{"kind":"saturation","amount":150.0},{"kind":"blur","amount":3.0}]"#;
        let effects: Vec<PictureEffect> = serde_json::from_str(json).unwrap();
        assert_eq!(effects[0], effect(Saturation, 150.0));
        assert_eq!(serde_json::to_string(&effects).unwrap(), json);
    }
}
