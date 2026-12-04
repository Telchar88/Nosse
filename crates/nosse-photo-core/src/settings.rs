// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! The full set of retouch settings (one "slider combination") and built-in presets. Serialized to JSON.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RetouchSettings {
    /// The preset name (only for the list, does not affect the image).
    pub name: String,
    /// Auto levels: histogram stretch (restores the contrast of faded scans).
    pub auto_levels: bool,
    /// "Gray world" white balance — removes the yellow/pink cast of old prints.
    pub white_balance: bool,
    pub grayscale: bool,
    /// −100..100
    pub brightness: i32,
    /// −100..100
    pub contrast: i32,
    /// Mikrokontrast (CLAHE) 0..100
    pub clarity: i32,
    /// −100..100
    pub saturation: i32,
    /// Odszumianie 0..100
    pub denoise: i32,
    /// Removing spots, dust and dirt 0..100
    pub despeckle: i32,
    /// Removing creases and scratches 0..100
    pub crease: i32,
    /// Wyostrzanie 0..100
    pub sharpen: i32,
    /// Sharpening radius 1..20
    pub sharpen_radius: i32,
}

impl Default for RetouchSettings {
    fn default() -> Self {
        RetouchSettings {
            name: "Własne".into(),
            auto_levels: false,
            white_balance: false,
            grayscale: false,
            brightness: 0,
            contrast: 0,
            clarity: 0,
            saturation: 0,
            denoise: 0,
            despeckle: 0,
            crease: 0,
            sharpen: 0,
            sharpen_radius: 5,
        }
    }
}

impl RetouchSettings {
    /// Whether anything changes the image at all (if not — we skip processing).
    pub fn is_neutral(&self) -> bool {
        !self.auto_levels
            && !self.white_balance
            && !self.grayscale
            && self.brightness == 0
            && self.contrast == 0
            && self.clarity == 0
            && self.saturation == 0
            && self.denoise == 0
            && self.despeckle == 0
            && self.crease == 0
            && self.sharpen == 0
    }

    /// Built-in presets (values recalculated after the slider strength change).
    pub fn built_in() -> Vec<RetouchSettings> {
        let d = RetouchSettings::default;
        vec![
            RetouchSettings { name: "Bez zmian".into(), ..d() },
            RetouchSettings { name: "Delikatny".into(), denoise: 20, despeckle: 50, sharpen: 25, clarity: 50, ..d() },
            RetouchSettings {
                name: "Stare zdjęcie".into(),
                auto_levels: true,
                denoise: 45,
                despeckle: 100,
                crease: 50,
                clarity: 100,
                sharpen: 35,
                sharpen_radius: 6,
                ..d()
            },
            RetouchSettings {
                name: "Mocne czyszczenie".into(),
                auto_levels: true,
                denoise: 70,
                despeckle: 100,
                crease: 100,
                clarity: 83,
                sharpen: 40,
                sharpen_radius: 6,
                ..d()
            },
            RetouchSettings {
                name: "Sepia -> czerń i biel".into(),
                auto_levels: true,
                grayscale: true,
                denoise: 35,
                despeckle: 90,
                clarity: 83,
                sharpen: 30,
                ..d()
            },
            RetouchSettings {
                name: "Skan dokumentu".into(),
                auto_levels: true,
                grayscale: true,
                contrast: 100,
                despeckle: 80,
                sharpen: 50,
                sharpen_radius: 3,
                ..d()
            },
        ]
    }
}

/// Brush modes (each has its own mask).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BrushMode {
    /// Remove a spot/scratch (inpaint)
    Heal,
    /// Smooth (bilateral filter)
    Smooth,
    Lighten,
    Darken,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BrushSettings {
    pub size: i32,
    /// Edge softness 0..100
    pub softness: i32,
    /// Strength 0..100
    pub strength: i32,
}

impl Default for BrushSettings {
    fn default() -> Self {
        BrushSettings { size: 14, softness: 40, strength: 100 }
    }
}
