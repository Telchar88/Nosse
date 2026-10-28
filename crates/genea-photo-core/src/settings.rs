// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Komplet ustawień retuszu (jedna „kombinacja suwaków”) i presety wbudowane. Serializowane do JSON.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RetouchSettings {
    /// Nazwa presetu (tylko dla listy, nie wpływa na obraz).
    pub name: String,
    /// Auto-poziomy: rozciągnięcie histogramu (odzyskuje kontrast wyblakłych skanów).
    pub auto_levels: bool,
    /// Balans bieli „szary świat” — usuwa żółty/różowy odcień starych odbitek.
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
    /// Usuwanie plamek, kurzu i zabrudzeń 0..100
    pub despeckle: i32,
    /// Usuwanie zagięć i rys 0..100
    pub crease: i32,
    /// Wyostrzanie 0..100
    pub sharpen: i32,
    /// Promień wyostrzania 1..20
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
    /// Czy cokolwiek zmienia obraz (jeśli nie — pomijamy przetwarzanie).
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

    /// Presety wbudowane (wartości przeliczone po zmianie siły suwaków w wersji C# 1.0.21).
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

/// Tryby pędzla (każdy ma własną maskę).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BrushMode {
    /// Usuń plamę/rysę (inpaint)
    Heal,
    /// Wygładź (filtr dwustronny)
    Smooth,
    Lighten,
    Darken,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BrushSettings {
    pub size: i32,
    /// Miękkość krawędzi 0..100
    pub softness: i32,
    /// Siła 0..100
    pub strength: i32,
}

impl Default for BrushSettings {
    fn default() -> Self {
        BrushSettings { size: 14, softness: 40, strength: 100 }
    }
}
