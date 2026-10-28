// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Sprawdza, czy podgląd TIFF działa na prawdziwych plikach: cargo run -p genea-app --example tiff_check -- <plik.tif>...
#[path = "../src/preview.rs"]
mod preview;

fn main() {
    for p in std::env::args().skip(1) {
        let t = std::time::Instant::now();
        match preview::tiff_data_url(std::path::Path::new(&p)) {
            Ok(url) => println!("OK   {:>6} KB w {:>5} ms  {p}", url.len() / 1024, t.elapsed().as_millis()),
            Err(e) => println!("BŁĄD {p}: {e}"),
        }
    }
}
