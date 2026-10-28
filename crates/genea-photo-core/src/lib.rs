// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! The image processing core of Genea's photo application: pure Rust, no native libraries.
//! A port of the retouching pipeline from OpenCV (OpenCvSharp); the order of steps and the scale of the sliders are preserved.

// Loops over pixels and channels index several buffers at once (e.g. a source and a result row) - iterator versions would be less readable
// and harder to compare with the original (OpenCV) against which the algorithms are checked.
#![allow(clippy::needless_range_loop)]
// A division with an explicit > 0 condition next to it - checked_div would improve nothing here.
#![allow(clippy::manual_checked_ops)]

pub mod clahe;
pub mod color;
pub use genea_exif as exif;
pub mod faces;
pub mod filters;
pub mod imageio;
pub mod img;
pub mod inpaint;
pub mod nlm;
pub mod pipeline;
pub mod settings;
pub mod straighten;

pub use img::{Gray, Img};
