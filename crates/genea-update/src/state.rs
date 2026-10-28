// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! `stan.txt` in the installation directory — the same key=value format as the earlier C# version (`InstallState` / the launcher):
//! current / previous / pending / confirmed / attempts / rejected. Zmiana formatu = popraw program startowy i instalator.

use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallState {
    pub current: String,
    pub previous: String,
    pub pending: String,
    /// The current version reached the main window.
    pub confirmed: bool,
    /// How many times the current version was started without confirmation.
    pub attempts: u32,
    /// Versions rolled back by the user — we do not propose them again.
    pub rejected: Vec<String>,
}

impl Default for InstallState {
    fn default() -> Self {
        InstallState {
            current: String::new(),
            previous: String::new(),
            pending: String::new(),
            confirmed: true,
            attempts: 0,
            rejected: Vec::new(),
        }
    }
}

pub const FILE: &str = "stan.txt";

impl InstallState {
    pub fn parse(text: &str) -> InstallState {
        let mut s = InstallState::default();
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let v = v.trim();
            match k.trim() {
                "current" => s.current = v.into(),
                "previous" => s.previous = v.into(),
                "pending" => s.pending = v.into(),
                "confirmed" => s.confirmed = v == "1",
                "attempts" => s.attempts = v.parse().unwrap_or(0),
                "rejected" => s.rejected = v.split(';').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect(),
                _ => {}
            }
        }
        s
    }

    pub fn to_text(&self) -> String {
        format!(
            "current={}\r\nprevious={}\r\npending={}\r\nconfirmed={}\r\nattempts={}\r\nrejected={}\r\n",
            self.current,
            self.previous,
            self.pending,
            if self.confirmed { "1" } else { "0" },
            self.attempts,
            self.rejected.join(";")
        )
    }

    pub fn load(root: &Path) -> InstallState {
        std::fs::read_to_string(root.join(FILE)).map(|t| InstallState::parse(&t)).unwrap_or_default()
    }

    /// Written through a temporary file and a rename — an interrupted write does not leave half a file.
    pub fn save(&self, root: &Path) -> std::io::Result<()> {
        let path = root.join(FILE);
        let tmp = root.join(format!("{FILE}.tmp"));
        std::fs::write(&tmp, self.to_text())?;
        std::fs::rename(&tmp, &path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zapis_i_odczyt_jak_w_wersji_csharp() {
        let t = "current=1.0.69\r\nprevious=1.0.68\r\npending=\r\nconfirmed=1\r\nattempts=0\r\nrejected=1.0.66;1.0.67\r\n";
        let s = InstallState::parse(t);
        assert_eq!((s.current.as_str(), s.previous.as_str(), s.confirmed, s.rejected.len()), ("1.0.69", "1.0.68", true, 2));
        assert_eq!(s.to_text(), t);
        let d = tempfile::tempdir().unwrap();
        s.save(d.path()).unwrap();
        s.save(d.path()).unwrap(); // overwriting an existing one
        assert_eq!(InstallState::load(d.path()), s);
        assert_eq!(InstallState::load(&d.path().join("brak")), InstallState::default());
    }
}
