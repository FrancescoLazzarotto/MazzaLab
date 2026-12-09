//! mazzalab-render
//!
//! The native video compositor: pictures placed on a stage the way the
//! browser stage places them ([`layout`]) and blended on the GPU with
//! `wgpu` ([`Compositor`]), on Vulkan, Metal or DirectX 12. A stage's frame
//! is drawn to a texture of the stage's size; showing it on a display, and
//! decoding video into pictures, are the callers' business.

mod compositor;
pub mod layout;
pub mod projection;

pub use compositor::{Compositor, Layer, Picture, RenderError, WindowTarget};
pub use layout::{Placement, picture_box, place};
pub use mazzalab_core::ColorTransform;

use mazzalab_core::{Fit, blur_radius, color_transform};
use mazzalab_video::{Content, StageItem, StageState};

/// The layers of the stage called `stage` at `now`, lowest first: each item
/// that is up on it and has a picture, at the opacity and geometry it has
/// part way through its fades. `picture` gives an item's current picture (a
/// decoded video frame, a rendered text), or `None` while it has none.
pub fn stage_layers<'a>(
    state: &StageState,
    stage: &str,
    now: f64,
    mut picture: impl FnMut(&StageItem) -> Option<&'a Picture>,
) -> Vec<Layer<'a>> {
    let Some(size) = state
        .stages
        .iter()
        .find(|candidate| candidate.name == stage)
        .map(|found| (f64::from(found.width), f64::from(found.height)))
    else {
        return Vec::new();
    };
    state
        .items
        .iter()
        .filter(|item| item.stage == stage)
        .filter_map(|item| {
            let picture = picture(item)?;
            let media = Some((f64::from(picture.width), f64::from(picture.height)));
            let mut geometry = item.geometry_at(now);
            // A text is as large as it was drawn, wherever it is moved to;
            // how a picture fits the stage is not for it.
            if matches!(item.content, Content::Text { .. }) {
                geometry.fit = Fit::Native;
            }
            let (color, blur) = match &item.content {
                Content::Video { effects, .. } => {
                    (color_transform(effects), blur_radius(effects) as f32)
                }
                Content::Text { .. } => (ColorTransform::NONE, 0.0),
            };
            Some(Layer {
                picture,
                placement: place(&geometry, size, media),
                opacity: item.opacity_at(now).clamp(0.0, 1.0) as f32,
                color,
                blur,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use mazzalab_core::{CueId, Fit, Geometry, Projection, Stage};
    use mazzalab_video::Content;

    fn item(stage: &str, layer: i32, opacity: f64) -> StageItem {
        StageItem {
            cue: CueId::new(),
            stage: stage.to_owned(),
            layer,
            opacity,
            geometry: Geometry {
                fit: Fit::Stretch,
                ..Geometry::default()
            },
            fade: None,
            content: Content::Video {
                start_time: 0.0,
                end_time: None,
                looped: false,
                hold: false,
                rate: 1.0,
                effects: Vec::new(),
            },
            started: 0.0,
            offset: 0.0,
            paused: false,
        }
    }

    #[test]
    fn a_stage_takes_its_own_items_that_have_a_picture() {
        let stage = |name: &str| Stage {
            name: name.to_owned(),
            width: 200,
            height: 100,
            screen: None,
            projection: Projection::default(),
        };
        let state = StageState {
            now: 0.0,
            stages: vec![stage("Main"), stage("Side")],
            items: vec![
                item("Main", 0, 1.0),
                item("Side", 0, 1.0),
                item("Main", 1, 0.5),
            ],
        };
        let picture = Picture::solid(2, 2, [255; 4]);
        let layers = stage_layers(&state, "Main", 0.0, |_| Some(&picture));
        assert_eq!(layers.len(), 2);
        assert_eq!(layers[1].opacity, 0.5);
        assert_eq!(layers[0].placement.corners[2], [200.0, 100.0]);
        // Nothing to show until a picture has arrived; an unknown stage has none.
        assert!(stage_layers(&state, "Main", 0.0, |_| None).is_empty());
        assert!(stage_layers(&state, "Back", 0.0, |_| Some(&picture)).is_empty());
    }
}
