//! Putting a finished stage frame on a projector: a corner pin, the fade of
//! the edges that overlap a neighbouring projector, and an alignment grid.
//!
//! The pixels are worked out by the presenting shader (`present.wgsl`); the
//! functions here make what it needs (the matrix that takes a point of the
//! output back to a point of the stage) and say what its blend does, so that
//! the shader can be checked against them.

use bytemuck::{Pod, Zeroable};
use mazzalab_core::{EdgeBlend, Projection};

/// The matrix that takes a point of the output, as a fraction of its width
/// and height from the top left, to the point of the stage that lands on it
/// (`[x, y, 1]` to `[x', y', w]`, then divide by `w`), for a stage whose
/// corners land on `corners` (top left, top right, bottom right, bottom
/// left, as fractions of the output). `None` when the corners are folded
/// over or in a line, and no picture can be made of them.
pub fn inverse_homography(corners: [[f32; 2]; 4]) -> Option<[[f32; 3]; 3]> {
    forward(corners).and_then(invert)
}

/// The matrix that takes a point of the stage (a unit square) to the output.
fn forward(corners: [[f32; 2]; 4]) -> Option<[[f32; 3]; 3]> {
    let [[x0, y0], [x1, y1], [x2, y2], [x3, y3]] = corners.map(|corner| corner.map(f64::from));
    let (dx1, dx2, dx3) = (x1 - x2, x3 - x2, x0 - x1 + x2 - x3);
    let (dy1, dy2, dy3) = (y1 - y2, y3 - y2, y0 - y1 + y2 - y3);
    let (g, h) = if dx3.abs() < 1e-12 && dy3.abs() < 1e-12 {
        (0.0, 0.0)
    } else {
        let determinant = dx1 * dy2 - dx2 * dy1;
        if determinant.abs() < 1e-12 {
            return None;
        }
        (
            (dx3 * dy2 - dx2 * dy3) / determinant,
            (dx1 * dy3 - dx3 * dy1) / determinant,
        )
    };
    let matrix = [
        [x1 - x0 + g * x1, x3 - x0 + h * x3, x0],
        [y1 - y0 + g * y1, y3 - y0 + h * y3, y0],
        [g, h, 1.0],
    ];
    // A quad folded over itself has a matrix that is not worth using.
    (determinant(&matrix).abs() > 1e-9).then(|| matrix.map(|row| row.map(|value| value as f32)))
}

fn determinant(m: &[[f64; 3]; 3]) -> f64 {
    m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
        - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
}

fn invert(matrix: [[f32; 3]; 3]) -> Option<[[f32; 3]; 3]> {
    let m = matrix.map(|row| row.map(f64::from));
    let det = determinant(&m);
    if det.abs() < 1e-12 {
        return None;
    }
    let cofactor = |r: usize, c: usize| {
        let (r1, r2) = ((r + 1) % 3, (r + 2) % 3);
        let (c1, c2) = ((c + 1) % 3, (c + 2) % 3);
        m[r1][c1] * m[r2][c2] - m[r1][c2] * m[r2][c1]
    };
    // The inverse is the transposed cofactors over the determinant.
    let mut inverse = [[0.0_f32; 3]; 3];
    for (r, row) in inverse.iter_mut().enumerate() {
        for (c, value) in row.iter_mut().enumerate() {
            *value = (cofactor(c, r) / det) as f32;
        }
    }
    Some(inverse)
}

/// How much of the picture shows at `t` (0 at the edge to 1 from `width`
/// in), for an edge faded over `width` of the picture, with a display of
/// `gamma`: a curve that is even in the light that two projectors add up.
pub fn edge_weight(t: f32, width: f32, gamma: f32) -> f32 {
    if width <= 0.0 {
        return 1.0;
    }
    let x = (t / width).clamp(0.0, 1.0);
    let curve = if x < 0.5 {
        0.5 * (2.0 * x).powi(2)
    } else {
        1.0 - 0.5 * (2.0 * (1.0 - x)).powi(2)
    };
    curve.powf(1.0 / gamma.max(1.0))
}

/// How much of the picture shows at a point of the stage (fractions of its
/// width and height), all four edges together.
pub fn blend_weight(point: [f32; 2], blend: &EdgeBlend) -> f32 {
    let gamma = f32::from(blend.gamma) / 100.0;
    let width = |thousandths: u16| f32::from(thousandths) / 1000.0;
    edge_weight(point[0], width(blend.left), gamma)
        * edge_weight(1.0 - point[0], width(blend.right), gamma)
        * edge_weight(point[1], width(blend.top), gamma)
        * edge_weight(1.0 - point[1], width(blend.bottom), gamma)
}

/// What the presenting shader is given.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct Uniform {
    /// The inverse homography, a row each (the fourth value is padding).
    inverse: [[f32; 4]; 3],
    /// The blend widths: left, right, top, bottom, as fractions.
    blend: [f32; 4],
    /// The gamma, whether to show the grid, and two spare.
    params: [f32; 4],
}

impl Uniform {
    pub(crate) fn new(projection: &Projection) -> Self {
        let projection = projection.sanitized();
        let corners = projection
            .corners
            .map(|corner| corner.map(|thousandths| thousandths as f32 / 1000.0));
        // Corners that make no picture leave a black output, not a crash.
        let inverse = inverse_homography(corners).unwrap_or([[0.0; 3]; 3]);
        let width = |thousandths: u16| f32::from(thousandths) / 1000.0;
        Self {
            inverse: inverse.map(|[a, b, c]| [a, b, c, 0.0]),
            blend: [
                width(projection.blend.left),
                width(projection.blend.right),
                width(projection.blend.top),
                width(projection.blend.bottom),
            ],
            params: [
                f32::from(projection.blend.gamma) / 100.0,
                if projection.grid { 1.0 } else { 0.0 },
                0.0,
                0.0,
            ],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(matrix: &[[f32; 3]; 3], point: [f32; 2]) -> [f32; 2] {
        let v = [point[0], point[1], 1.0];
        let row = |r: usize| matrix[r][0] * v[0] + matrix[r][1] * v[1] + matrix[r][2] * v[2];
        [row(0) / row(2), row(1) / row(2)]
    }

    fn close(a: [f32; 2], b: [f32; 2]) -> bool {
        (a[0] - b[0]).abs() < 1e-4 && (a[1] - b[1]).abs() < 1e-4
    }

    #[test]
    fn a_picture_that_fills_the_output_maps_to_itself() {
        let fill = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        let inverse = inverse_homography(fill).unwrap();
        for point in [[0.0, 0.0], [0.3, 0.8], [1.0, 1.0]] {
            assert!(close(apply(&inverse, point), point));
        }
    }

    #[test]
    fn the_corners_of_the_stage_land_where_they_are_put_and_come_back() {
        let corners = [[0.1, 0.05], [0.95, 0.0], [0.9, 0.9], [0.0, 1.0]];
        let inverse = inverse_homography(corners).unwrap();
        let unit = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        for (corner, stage) in corners.iter().zip(unit) {
            assert!(
                close(apply(&inverse, *corner), stage),
                "{corner:?} should be {stage:?}, is {:?}",
                apply(&inverse, *corner)
            );
        }
        // The middle of the stage is inside the quad, and maps back to the middle.
        let [x, y] = [0.5_f32, 0.5];
        let inside = apply(&forward(corners).unwrap(), [x, y]);
        assert!(close(apply(&inverse, inside), [x, y]));
    }

    #[test]
    fn corners_that_make_no_picture_are_refused() {
        // All in a line.
        assert!(inverse_homography([[0.0, 0.0], [0.5, 0.5], [1.0, 1.0], [0.2, 0.2]]).is_none());
        // All in one place.
        assert!(inverse_homography([[0.3, 0.3]; 4]).is_none());
    }

    #[test]
    fn an_edge_fades_from_nothing_to_all_and_evenly_in_the_light() {
        assert_eq!(edge_weight(0.0, 0.2, 2.2), 0.0);
        assert_eq!(edge_weight(0.2, 0.2, 2.2), 1.0);
        assert_eq!(edge_weight(0.9, 0.2, 2.2), 1.0);
        // No blend: nothing taken.
        assert_eq!(edge_weight(0.0, 0.0, 2.2), 1.0);
        // Half way through it, the light (the signal to the power of the
        // gamma) is half: what two overlapping projectors need.
        let half = edge_weight(0.1, 0.2, 2.2);
        assert!((half.powf(2.2) - 0.5).abs() < 1e-4, "{half}");
        // And the two projectors' fades add up to one in the light.
        for t in [0.02_f32, 0.05, 0.1, 0.15, 0.19] {
            let mine = edge_weight(t, 0.2, 2.2).powf(2.2);
            let theirs = edge_weight(0.2 - t, 0.2, 2.2).powf(2.2);
            assert!(
                (mine + theirs - 1.0).abs() < 1e-4,
                "at {t}: {}",
                mine + theirs
            );
        }
    }

    #[test]
    fn the_blend_takes_all_four_edges() {
        let blend = EdgeBlend {
            left: 100,
            right: 0,
            top: 100,
            bottom: 0,
            gamma: 220,
        };
        assert_eq!(blend_weight([0.5, 0.5], &blend), 1.0);
        assert_eq!(blend_weight([0.0, 0.5], &blend), 0.0);
        assert!(blend_weight([0.05, 0.05], &blend) < blend_weight([0.05, 0.5], &blend));
        assert_eq!(blend_weight([1.0, 0.5], &blend), 1.0);
    }
}
