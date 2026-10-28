// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Rdzeń przetwarzania obrazu aplikacji do zdjęć Genei: czysty Rust, bez bibliotek natywnych.
//! Port potoku retuszu z wersji C# (OpenCvSharp); kolejność kroków i skala suwaków są zachowane.

// Pętle po pikselach i kanałach indeksują kilka buforów naraz (np. wiersz źródłowy i wynikowy) - wersje z iteratorami byłyby mniej czytelne
// i trudniejsze do porównania z oryginałem (OpenCV), z którym algorytmy są sprawdzane.
#![allow(clippy::needless_range_loop)]
// Dzielenie z wyraźnym warunkiem > 0 obok - checked_div nic by tu nie poprawiło.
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
