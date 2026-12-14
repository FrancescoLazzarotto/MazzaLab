//! How a stage is put on a projector: where its corners land (a corner pin,
//! to square up a picture thrown at an angle), a mesh that bends it further
//! (a curved screen, a wall that is not flat), masks that black out what the
//! picture must not touch, how its edges fade out where another projector
//! overlaps, and a grid to line the projectors up with.
//!
//! The numbers are whole thousandths so that a stage can still be compared
//! and kept exactly.

use serde::{Deserialize, Serialize};

/// A whole picture, in thousandths.
pub const WHOLE: i32 = 1000;

/// The most a corner may be from where it belongs: half a picture beyond it.
pub const MAX_CORNER: i32 = 1500;
pub const MIN_CORNER: i32 = -500;

/// The mesh has this many control points across and down.
pub const MESH_SIZE: usize = 5;
/// How far a control point may be moved, in thousandths of the output.
pub const MAX_PUSH: i32 = 300;

/// The most masks a stage may have, and the most corners of one.
pub const MAX_MASKS: usize = 4;
pub const MAX_MASK_POINTS: usize = 8;

/// The most of the picture an edge blend may take: half.
pub const MAX_BLEND: u16 = 500;

fn default_gamma() -> u16 {
    220
}

fn is_default_gamma(value: &u16) -> bool {
    *value == default_gamma()
}

/// Where the four corners of the stage land on the output, in thousandths of
/// its width and height from its top left corner; clockwise from the top left.
pub type Corners = [[i32; 2]; 4];

/// The corners of a picture that fills the output.
pub const FILL: Corners = [[0, 0], [WHOLE, 0], [WHOLE, WHOLE], [0, WHOLE]];

fn fill() -> Corners {
    FILL
}

fn is_fill(corners: &Corners) -> bool {
    *corners == FILL
}

/// How much of each edge fades out, in thousandths of the stage's width
/// (left and right) or height (top and bottom), where a neighbouring
/// projector overlaps this one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct EdgeBlend {
    #[serde(default)]
    pub left: u16,
    #[serde(default)]
    pub right: u16,
    #[serde(default)]
    pub top: u16,
    #[serde(default)]
    pub bottom: u16,
    /// The gamma of the display, in hundredths (220 is 2.2): the fade is
    /// made even in the light, not in the signal.
    #[serde(default = "default_gamma", skip_serializing_if = "is_default_gamma")]
    pub gamma: u16,
}

impl EdgeBlend {
    pub fn is_none(&self) -> bool {
        self.left == 0 && self.right == 0 && self.top == 0 && self.bottom == 0
    }
}

/// How far each control point of the mesh is pushed from where it rests (an
/// even grid over the output), in thousandths of the output, row by row from
/// the top left. Empty when the picture is not bent.
pub type Mesh = Vec<[i32; 2]>;

/// A shape on the output, as corners in thousandths of it, that is blacked out.
pub type Mask = Vec<[i32; 2]>;

/// A stage as the projector shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Projection {
    #[serde(default = "fill", skip_serializing_if = "is_fill")]
    pub corners: Corners,
    /// A smooth warp on top of the corner pin: `MESH_SIZE` by `MESH_SIZE`
    /// pushes, or none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mesh: Mesh,
    /// Shapes of the output that stay black.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub masks: Vec<Mask>,
    #[serde(default, skip_serializing_if = "EdgeBlend::is_none")]
    pub blend: EdgeBlend,
    /// Shows an alignment grid instead of the picture.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub grid: bool,
}

impl Default for Projection {
    fn default() -> Self {
        Self {
            corners: FILL,
            mesh: Mesh::new(),
            masks: Vec::new(),
            blend: EdgeBlend::default(),
            grid: false,
        }
    }
}

impl Projection {
    /// The picture goes on the output as it is.
    pub fn is_default(&self) -> bool {
        is_fill(&self.corners)
            && self.mesh.is_empty()
            && self.masks.is_empty()
            && self.blend.is_none()
            && !self.grid
    }

    /// The same, with every number kept within what makes sense.
    pub fn sanitized(mut self) -> Self {
        for corner in &mut self.corners {
            for value in corner {
                *value = (*value).clamp(MIN_CORNER, MAX_CORNER);
            }
        }
        for edge in [
            &mut self.blend.left,
            &mut self.blend.right,
            &mut self.blend.top,
            &mut self.blend.bottom,
        ] {
            *edge = (*edge).min(MAX_BLEND);
        }
        self.blend.gamma = self.blend.gamma.clamp(100, 400);
        // A mesh of the wrong size cannot be told apart from a mistake: none.
        if self.mesh.len() != MESH_SIZE * MESH_SIZE || self.mesh.iter().all(|push| *push == [0, 0])
        {
            self.mesh.clear();
        }
        for push in &mut self.mesh {
            *push = push.map(|value| value.clamp(-MAX_PUSH, MAX_PUSH));
        }
        // A mask needs a surface: at least three corners.
        self.masks.retain(|mask| mask.len() >= 3);
        self.masks.truncate(MAX_MASKS);
        for mask in &mut self.masks {
            mask.truncate(MAX_MASK_POINTS);
            for corner in mask {
                *corner = corner.map(|value| value.clamp(MIN_CORNER, MAX_CORNER));
            }
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stage_is_projected_as_it_is_until_told_otherwise() {
        let projection = Projection::default();
        assert!(projection.is_default());
        assert_eq!(serde_json::to_string(&projection).unwrap(), "{}");
        assert!(
            !Projection {
                grid: true,
                ..Projection::default()
            }
            .is_default()
        );
        let pinned = Projection {
            corners: [[20, 10], [980, 0], [1000, 1000], [0, 990]],
            mesh: vec![[1, 2]; MESH_SIZE * MESH_SIZE],
            masks: vec![vec![[0, 0], [100, 0], [0, 100]]],
            ..Projection::default()
        };
        assert!(!pinned.is_default());
        let back: Projection =
            serde_json::from_str(&serde_json::to_string(&pinned).unwrap()).unwrap();
        assert_eq!(back, pinned);
    }

    #[test]
    fn what_is_missing_from_the_file_is_the_default() {
        let blended: Projection = serde_json::from_str(r#"{"blend":{"left":150}}"#).unwrap();
        assert_eq!(blended.blend.left, 150);
        assert_eq!(blended.blend.gamma, 220);
        assert_eq!(blended.corners, FILL);
    }

    #[test]
    fn numbers_are_kept_within_bounds() {
        let wild = Projection {
            corners: [[-9000, 9000], [0, 0], [0, 0], [0, 0]],
            blend: EdgeBlend {
                left: 900,
                gamma: 5,
                ..EdgeBlend::default()
            },
            ..Projection::default()
        }
        .sanitized();
        assert_eq!(wild.corners[0], [MIN_CORNER, MAX_CORNER]);
        assert_eq!(wild.blend.left, MAX_BLEND);
        assert_eq!(wild.blend.gamma, 100);
    }

    #[test]
    fn a_mesh_and_masks_are_kept_only_when_they_make_sense() {
        // The wrong number of control points, or none moved: no mesh.
        let short = Projection {
            mesh: vec![[10, 10]; 7],
            ..Projection::default()
        };
        assert!(short.sanitized().mesh.is_empty());
        let still = Projection {
            mesh: vec![[0, 0]; MESH_SIZE * MESH_SIZE],
            ..Projection::default()
        };
        assert!(still.sanitized().is_default());

        let mut mesh = vec![[0, 0]; MESH_SIZE * MESH_SIZE];
        mesh[12] = [9000, -9000];
        let bent = Projection {
            mesh,
            masks: vec![
                vec![[0, 0], [10, 10]],
                vec![[-9000, 0]; MAX_MASK_POINTS + 3],
                vec![[0, 0], [1, 0], [0, 1]],
                vec![[0, 0], [1, 0], [0, 1]],
                vec![[0, 0], [1, 0], [0, 1]],
                vec![[0, 0], [1, 0], [0, 1]],
                vec![[0, 0], [1, 0], [0, 1]],
            ],
            ..Projection::default()
        }
        .sanitized();
        assert_eq!(bent.mesh[12], [MAX_PUSH, -MAX_PUSH]);
        // Two corners are no shape; the rest is capped in number and size.
        assert_eq!(bent.masks.len(), MAX_MASKS);
        assert_eq!(bent.masks[0].len(), MAX_MASK_POINTS);
        assert_eq!(bent.masks[0][0], [MIN_CORNER, 0]);
    }
}
