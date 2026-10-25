//! Rdzeń przetwarzania obrazu aplikacji do zdjęć Genei: czysty Rust, bez bibliotek natywnych.
//! Port potoku retuszu z wersji C# (OpenCvSharp); kolejność kroków i skala suwaków są zachowane.

pub mod clahe;
pub mod color;
pub use genea_exif as exif;
pub mod faces;
pub mod filters;
pub mod img;
pub mod imageio;
pub mod inpaint;
pub mod nlm;
pub mod pipeline;
pub mod settings;
pub mod straighten;

pub use img::{Gray, Img};
