//! mazzalab-screen
//!
//! One stage of a show on a screen, drawn natively: it follows a MazzaLab
//! server like the browser's stage does, plays the videos by decoding them
//! with FFmpeg, draws the texts with the machine's fonts and composes it all
//! on the GPU the way the show lays it out. The program that puts the result
//! on a window is `mazzalab-screen`.
//!
//! Sound is not played here: that is the audio output's job, and the
//! browser stage is where a video's own sound comes out.

pub mod link;
pub mod scene;
pub mod text;
