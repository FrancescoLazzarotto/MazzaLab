//! Where a picture lands on its stage, in stage pixels: the same arithmetic
//! as the browser stage (`pictureBox`, then translate, rotate, scale about
//! the centre, and the crop as an inset of the picture), so that a native
//! screen and a browser show the same thing.

use mazzalab_core::{Fit, Geometry};

/// A picture's corners on the stage, in pixels from its top left (y down),
/// and which part of the picture each shows, 0–1. Clockwise from the top
/// left: top left, top right, bottom right, bottom left.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    pub corners: [[f32; 2]; 4],
    pub uv: [[f32; 2]; 4],
}

/// The size of the picture's box before it is moved, scaled and turned.
/// Until the picture's size is known it covers the stage.
pub fn picture_box(fit: Fit, stage: (f64, f64), media: Option<(f64, f64)>) -> (f64, f64) {
    let Some((width, height)) = media.filter(|(w, h)| *w > 0.0 && *h > 0.0) else {
        return stage;
    };
    match fit {
        Fit::Stretch => stage,
        Fit::Native => (width, height),
        Fit::Fit | Fit::Fill => {
            let across = stage.0 / width;
            let down = stage.1 / height;
            let scale = if fit == Fit::Fill {
                across.max(down)
            } else {
                across.min(down)
            };
            (width * scale, height * scale)
        }
    }
}

/// Where a picture of `media` pixels goes on a stage of `stage` pixels.
pub fn place(geometry: &Geometry, stage: (f64, f64), media: Option<(f64, f64)>) -> Placement {
    let geometry = geometry.sanitized();
    let (width, height) = picture_box(geometry.fit, stage, media);
    // The picture's box has its centre in the stage's centre; the crop cuts
    // each side by a fraction of the box.
    let (left, right) = (geometry.crop_left, 1.0 - geometry.crop_right);
    let (top, bottom) = (geometry.crop_top, 1.0 - geometry.crop_bottom);
    let uv = [[left, top], [right, top], [right, bottom], [left, bottom]];
    let (sin, cos) = geometry.rotation.to_radians().sin_cos();
    let corners = uv.map(|[u, v]| {
        // Relative to the box's centre, then scaled, turned and moved.
        let x = (u - 0.5) * width * geometry.scale_x;
        let y = (v - 0.5) * height * geometry.scale_y;
        [
            (stage.0 / 2.0 + geometry.x + x * cos - y * sin) as f32,
            (stage.1 / 2.0 + geometry.y + x * sin + y * cos) as f32,
        ]
    });
    Placement {
        corners,
        uv: uv.map(|[u, v]| [u as f32, v as f32]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STAGE: (f64, f64) = (1920.0, 1080.0);

    fn near(a: [f32; 2], b: [f32; 2]) -> bool {
        (a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01
    }

    #[test]
    fn fit_fill_stretch_and_native_size_the_box() {
        let wide = Some((2000.0, 500.0));
        assert_eq!(picture_box(Fit::Fit, STAGE, wide), (1920.0, 480.0));
        assert_eq!(picture_box(Fit::Fill, STAGE, wide), (4320.0, 1080.0));
        assert_eq!(picture_box(Fit::Stretch, STAGE, wide), STAGE);
        assert_eq!(picture_box(Fit::Native, STAGE, wide), (2000.0, 500.0));
        // Not known yet: the whole stage.
        assert_eq!(picture_box(Fit::Fit, STAGE, None), STAGE);
        assert_eq!(picture_box(Fit::Fit, STAGE, Some((0.0, 10.0))), STAGE);
    }

    #[test]
    fn a_default_geometry_covers_the_stage() {
        let placement = place(&Geometry::default(), STAGE, Some((1920.0, 1080.0)));
        assert!(near(placement.corners[0], [0.0, 0.0]));
        assert!(near(placement.corners[2], [1920.0, 1080.0]));
        assert_eq!(placement.uv[0], [0.0, 0.0]);
        assert_eq!(placement.uv[2], [1.0, 1.0]);
    }

    #[test]
    fn it_moves_scales_and_turns_about_its_centre() {
        let geometry = Geometry {
            fit: Fit::Stretch,
            x: 100.0,
            y: -50.0,
            scale_x: 0.5,
            scale_y: 0.5,
            ..Geometry::default()
        };
        let moved = place(&geometry, STAGE, None);
        // Half size, centre moved by (100, -50).
        assert!(near(
            moved.corners[0],
            [960.0 + 100.0 - 480.0, 540.0 - 50.0 - 270.0]
        ));
        assert!(near(
            moved.corners[2],
            [960.0 + 100.0 + 480.0, 540.0 - 50.0 + 270.0]
        ));

        // A quarter turn clockwise: the top left goes to the top right.
        let turned = place(
            &Geometry {
                fit: Fit::Stretch,
                rotation: 90.0,
                ..Geometry::default()
            },
            (200.0, 100.0),
            None,
        );
        assert!(near(turned.corners[0], [150.0, -50.0]));
        assert!(near(turned.corners[2], [50.0, 150.0]));
    }

    #[test]
    fn a_crop_cuts_the_picture_and_its_corners_together() {
        let geometry = Geometry {
            fit: Fit::Stretch,
            crop_left: 0.25,
            crop_bottom: 0.4,
            ..Geometry::default()
        };
        let placement = place(&geometry, (200.0, 100.0), None);
        assert!(near(placement.corners[0], [50.0, 0.0]));
        assert!(near(placement.corners[2], [200.0, 60.0]));
        assert_eq!(placement.uv[0], [0.25, 0.0]);
        assert_eq!(placement.uv[2], [1.0, 0.6]);
    }
}
