// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Scanning through WIA (Windows Image Acquisition) — a mechanism built into Windows, without drivers and libraries.
//! WIA exposes COM automation objects ("WIA.DeviceManager", "WIA.CommonDialog"), so we call them through `IDispatch`
//! by name (late binding): a missing WIA gives a readable message, not a build error.
//!
//! THREADS: COM needs an STA apartment, and a COM object cannot cross threads — so EVERY command creates the objects anew in its
//! own worker thread (`on_sta`). The order of settings: first DPI, then the area (the area is in PIXELS at the current resolution).
//! The transfer is always to BMP (all drivers support it); we write the target file ourselves (JPG quality, Polish characters in the path).
//! NOTE: this code has not been checked on a real scanner (there is no device in this environment) — only access to WIA has been checked.

use serde::{Deserialize, Serialize};

#[derive(Serialize, Clone, Debug)]
pub struct ScannerInfo {
    pub id: String,
    pub name: String,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(default)]
pub struct ScanOptions {
    pub device_id: String,
    pub dpi: i32,
    /// 3 = color, 2 = grayscale, 0 = black and white (the WIA "Data Type" value)
    pub color: i32,
    /// the area's width and height in cm; 0 = the whole glass
    pub width_cm: f64,
    pub height_cm: f64,
    /// "jpg" | "tif" | "png"
    pub format: String,
    pub jpeg_quality: u8,
    pub tiff_lzw: bool,
    /// katalog docelowy i prefiks nazwy (kolejny wolny numer dobierany automatycznie)
    pub dir: String,
    pub prefix: String,
}

impl Default for ScanOptions {
    fn default() -> Self {
        ScanOptions {
            device_id: String::new(),
            dpi: 300,
            color: 3,
            width_cm: 0.0,
            height_cm: 0.0,
            format: "jpg".into(),
            jpeg_quality: 95,
            tiff_lzw: true,
            dir: String::new(),
            prefix: String::new(),
        }
    }
}

/// The default series prefix: "skan_2026-07-28" (an ISO date — names sort chronologically). Not remembered.
pub fn default_prefix(today: &str) -> String {
    format!("skan_{today}")
}

/// The next free name `prefix_00001.ext` — the counter looks for the first FREE number, so numbering continues after the program restarts.
pub fn next_file_path(dir: &std::path::Path, prefix: &str, ext: &str, fallback_stamp: &str) -> std::path::PathBuf {
    let clean: String = prefix.chars().map(|c| if "\\/:*?\"<>|".contains(c) { '_' } else { c }).collect();
    for n in 1..=99999 {
        let c = dir.join(format!("{clean}_{n:05}.{ext}"));
        if !c.exists() {
            return c;
        }
    }
    dir.join(format!("{clean}_{fallback_stamp}.{ext}"))
}

pub fn extension_of(format: &str) -> &'static str {
    match format {
        "tif" | "tiff" => "tif",
        "png" => "png",
        _ => "jpg",
    }
}

/// The resolution WIA wrote into the BMP header (BITMAPINFOHEADER biXPelsPerMeter), in dots per inch; `None` when it is absent.
pub fn bmp_dpi(bmp: &[u8]) -> Option<i32> {
    if bmp.len() < 46 || &bmp[0..2] != b"BM" || u32::from_le_bytes(bmp[14..18].try_into().ok()?) < 40 {
        return None;
    }
    let ppm = i32::from_le_bytes(bmp[38..42].try_into().ok()?);
    let dpi = (ppm as f64 * 0.0254).round() as i32;
    (10..=100_000).contains(&dpi).then_some(dpi)
}

#[cfg(windows)]
mod com {
    use super::*;
    use windows::core::{BSTR, GUID, PCWSTR};
    use windows::Win32::System::Com::{
        CLSIDFromProgID, CoCreateInstance, CoInitializeEx, CoUninitialize, IDispatch, CLSCTX_ALL, COINIT_APARTMENTTHREADED, DISPATCH_FLAGS,
        DISPATCH_METHOD, DISPATCH_PROPERTYGET, DISPATCH_PROPERTYPUT, DISPPARAMS,
    };
    use windows::Win32::System::Ole::DISPID_PROPERTYPUT;
    use windows::Win32::System::Variant::VARIANT;

    const PROP_DATA_TYPE: i32 = 4103;
    const PROP_X_RES: i32 = 6147;
    const PROP_Y_RES: i32 = 6148;
    const PROP_X_POS: i32 = 6149;
    const PROP_Y_POS: i32 = 6150;
    const PROP_X_EXTENT: i32 = 6151;
    const PROP_Y_EXTENT: i32 = 6152;
    const SCANNER_DEVICE_TYPE: i32 = 1;
    const FORMAT_BMP: &str = "{B96B3CAB-0728-11D3-9D7B-0000F81EF32E}";

    const NO_WIA: &str = "W tym systemie nie ma obsługi skanowania WIA (Windows Image Acquisition). Sprawdź, czy usługa „Pozyskiwanie obrazów systemu Windows (WIA)” jest uruchomiona.";

    /// A COM automation object called by name.
    struct Disp(IDispatch);

    impl Disp {
        fn create(prog_id: &str) -> Result<Disp, String> {
            unsafe {
                let w: Vec<u16> = prog_id.encode_utf16().chain(std::iter::once(0)).collect();
                let clsid = CLSIDFromProgID(PCWSTR(w.as_ptr())).map_err(|_| NO_WIA.to_string())?;
                let d: IDispatch = CoCreateInstance(&clsid, None, CLSCTX_ALL).map_err(|_| NO_WIA.to_string())?;
                Ok(Disp(d))
            }
        }

        fn invoke(&self, name: &str, flags: DISPATCH_FLAGS, args: &[VARIANT]) -> Result<VARIANT, String> {
            unsafe {
                let w: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
                let names = [PCWSTR(w.as_ptr())];
                let mut id = 0i32;
                self.0
                    .GetIDsOfNames(&GUID::zeroed(), names.as_ptr(), 1, 0x0409, &mut id)
                    .map_err(|e| format!("WIA: brak „{name}”: {e}"))?;
                // arguments in DISPPARAMS go in REVERSE ORDER
                let mut rev: Vec<VARIANT> = args.iter().rev().cloned().collect();
                let mut put_id = DISPID_PROPERTYPUT;
                let mut dp = DISPPARAMS {
                    rgvarg: rev.as_mut_ptr(),
                    rgdispidNamedArgs: std::ptr::null_mut(),
                    cArgs: rev.len() as u32,
                    cNamedArgs: 0,
                };
                if flags == DISPATCH_PROPERTYPUT {
                    dp.rgdispidNamedArgs = &mut put_id;
                    dp.cNamedArgs = 1;
                }
                let mut result = VARIANT::default();
                self.0
                    .Invoke(id, &GUID::zeroed(), 0x0409, flags, &dp, Some(&mut result), None, None)
                    .map_err(|e| format!("WIA: błąd wywołania „{name}”: {e}"))?;
                Ok(result)
            }
        }

        fn get(&self, name: &str) -> Result<VARIANT, String> {
            self.invoke(name, DISPATCH_PROPERTYGET, &[])
        }
        fn call(&self, name: &str, args: &[VARIANT]) -> Result<VARIANT, String> {
            // a method call; indexed properties (e.g. Item) also go through DISPATCH_METHOD|PROPERTYGET
            self.invoke(name, DISPATCH_FLAGS(DISPATCH_METHOD.0 | DISPATCH_PROPERTYGET.0), args)
        }
        fn put(&self, name: &str, value: VARIANT) -> Result<(), String> {
            self.invoke(name, DISPATCH_PROPERTYPUT, &[value]).map(|_| ())
        }
        fn obj(&self, name: &str) -> Result<Disp, String> {
            to_disp(self.get(name)?)
        }
        fn item(&self, index: i32) -> Result<Disp, String> {
            to_disp(self.call("Item", &[VARIANT::from(index)])?)
        }
        fn count(&self) -> i32 {
            self.get("Count").ok().and_then(|v| i32::try_from(&v).ok()).unwrap_or(0)
        }
    }

    fn to_disp(v: VARIANT) -> Result<Disp, String> {
        Ok(Disp(IDispatch::try_from(&v).map_err(|_| "WIA: oczekiwano obiektu".to_string())?))
    }

    fn to_string(v: &VARIANT) -> String {
        BSTR::try_from(v).map(|b| b.to_string()).unwrap_or_default()
    }

    /// Runs `f` in a new thread with an STA apartment (COM initialized and cleaned up at the end).
    pub fn on_sta<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
        std::thread::spawn(move || unsafe {
            let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let r = f();
            if hr.is_ok() {
                CoUninitialize();
            }
            r
        })
        .join()
        .map_err(|_| "Wątek skanowania zakończył się błędem.".to_string())?
    }

    fn prop_by_name(props: &Disp, name: &str) -> Option<VARIANT> {
        (1..=props.count()).find_map(|i| {
            let p = props.item(i).ok()?;
            (to_string(&p.get("Name").ok()?).eq_ignore_ascii_case(name)).then(|| p.get("Value").ok()).flatten()
        })
    }

    pub fn list_scanners() -> Result<Vec<ScannerInfo>, String> {
        let dm = Disp::create("WIA.DeviceManager")?;
        let infos = dm.obj("DeviceInfos")?;
        let mut out = Vec::new();
        for i in 1..=infos.count() {
            let info = infos.item(i)?;
            if info.get("Type").ok().and_then(|v| i32::try_from(&v).ok()) != Some(SCANNER_DEVICE_TYPE) {
                continue;
            }
            let name = info
                .obj("Properties")
                .ok()
                .and_then(|p| prop_by_name(&p, "Name"))
                .map(|v| to_string(&v))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "Skaner".into());
            out.push(ScannerInfo { id: to_string(&info.get("DeviceID")?), name });
        }
        Ok(out)
    }

    fn connect_item(device_id: &str) -> Result<Disp, String> {
        let dm = Disp::create("WIA.DeviceManager")?;
        let infos = dm.obj("DeviceInfos")?;
        for i in 1..=infos.count() {
            let info = infos.item(i)?;
            if to_string(&info.get("DeviceID")?) != device_id {
                continue;
            }
            let device = to_disp(info.call("Connect", &[])?)?;
            return device.obj("Items")?.item(1);
        }
        Err("Nie znaleziono wybranego skanera. Sprawdź, czy jest włączony i podłączony, a potem odśwież listę.".into())
    }

    /// Sets a property, but does not abort scanning when the driver does not support it.
    fn try_set(props: &Disp, id: i32, value: i32) {
        for i in 1..=props.count() {
            let Ok(p) = props.item(i) else { continue };
            if p.get("PropertyID").ok().and_then(|v| i32::try_from(&v).ok()) != Some(id) {
                continue;
            }
            let _ = p.put("Value", VARIANT::from(value));
            return;
        }
    }

    /// The current value of a property — after `try_set` this is what the driver ACCEPTED (it may silently refuse a value).
    fn prop_value(props: &Disp, id: i32) -> Option<i32> {
        for i in 1..=props.count() {
            let Ok(p) = props.item(i) else { continue };
            if p.get("PropertyID").ok().and_then(|v| i32::try_from(&v).ok()) != Some(id) {
                continue;
            }
            return p.get("Value").ok().and_then(|v| i32::try_from(&v).ok());
        }
        None
    }

    fn sub_type_max(props: &Disp, id: i32) -> Option<i32> {
        for i in 1..=props.count() {
            let Ok(p) = props.item(i) else { continue };
            if p.get("PropertyID").ok().and_then(|v| i32::try_from(&v).ok()) != Some(id) {
                continue;
            }
            return p.get("SubTypeMax").ok().and_then(|v| i32::try_from(&v).ok());
        }
        None
    }

    pub fn max_dpi(device_id: &str) -> Result<i32, String> {
        let item = connect_item(device_id)?;
        Ok(sub_type_max(&item.obj("Properties")?, PROP_X_RES).unwrap_or(600))
    }

    /// Scans to a BMP file at `temp_bmp`; returns the resolution the driver actually used (it may differ from the requested one).
    pub fn scan_to_bmp(o: &ScanOptions, temp_bmp: &str) -> Result<Option<i32>, String> {
        let item = connect_item(&o.device_id)?;
        let props = item.obj("Properties")?;
        try_set(&props, PROP_DATA_TYPE, o.color);
        try_set(&props, PROP_X_RES, o.dpi);
        try_set(&props, PROP_Y_RES, o.dpi);
        let used_dpi = prop_value(&props, PROP_X_RES).filter(|&d| d > 0);
        try_set(&props, PROP_X_POS, 0);
        try_set(&props, PROP_Y_POS, 0);
        // the area AFTER the DPI change; the driver recomputes the maxima itself — hence reading SubTypeMax
        let max_x = sub_type_max(&props, PROP_X_EXTENT).unwrap_or(0);
        let max_y = sub_type_max(&props, PROP_Y_EXTENT).unwrap_or(0);
        let want_x = if o.width_cm > 0.0 { (o.width_cm / 2.54 * o.dpi as f64).round() as i32 } else { max_x };
        let want_y = if o.height_cm > 0.0 { (o.height_cm / 2.54 * o.dpi as f64).round() as i32 } else { max_y };
        if max_x > 0 {
            try_set(&props, PROP_X_EXTENT, want_x.clamp(1, max_x));
        }
        if max_y > 0 {
            try_set(&props, PROP_Y_EXTENT, want_y.clamp(1, max_y));
        }
        let image = to_disp(item.call("Transfer", &[VARIANT::from(BSTR::from(FORMAT_BMP))])?)?;
        image.call("SaveFile", &[VARIANT::from(BSTR::from(temp_bmp))])?;
        Ok(used_dpi)
    }

    /// Scanning through the standard Windows dialog (the user picks the settings and sees a preview). `None` = cancelled.
    pub fn scan_with_windows_dialog(temp_bmp: &str) -> Result<bool, String> {
        let dialog = Disp::create("WIA.CommonDialog")?;
        let args = [
            VARIANT::from(SCANNER_DEVICE_TYPE),
            VARIANT::from(0i32),
            VARIANT::from(0i32),
            VARIANT::from(BSTR::from(FORMAT_BMP)),
            VARIANT::from(false),
            VARIANT::from(true),
            VARIANT::from(false),
        ];
        let v = dialog.call("ShowAcquireImage", &args)?;
        match to_disp(v) {
            Ok(image) => {
                image.call("SaveFile", &[VARIANT::from(BSTR::from(temp_bmp))])?;
                Ok(true)
            }
            Err(_) => Ok(false), // cancelling returns an empty value
        }
    }
}

#[cfg(not(windows))]
mod com {
    use super::*;
    const NO: &str = "Skanowanie przez WIA działa tylko w Windows.";
    pub fn on_sta<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
        f()
    }
    pub fn list_scanners() -> Result<Vec<ScannerInfo>, String> {
        Err(NO.into())
    }
    pub fn max_dpi(_: &str) -> Result<i32, String> {
        Err(NO.into())
    }
    pub fn scan_to_bmp(_: &ScanOptions, _: &str) -> Result<Option<i32>, String> {
        Err(NO.into())
    }
    pub fn scan_with_windows_dialog(_: &str) -> Result<bool, String> {
        Err(NO.into())
    }
}

pub use com::{list_scanners, max_dpi, on_sta, scan_to_bmp, scan_with_windows_dialog};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nazwy_plikow_skanow_kontynuuja_numeracje_i_czyszcza_prefiks() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(next_file_path(dir.path(), "skan_2026-10-25", "jpg", "x").file_name().unwrap(), "skan_2026-10-25_00001.jpg");
        std::fs::write(dir.path().join("skan_2026-10-25_00001.jpg"), b"x").unwrap();
        std::fs::write(dir.path().join("skan_2026-10-25_00002.jpg"), b"x").unwrap();
        assert_eq!(next_file_path(dir.path(), "skan_2026-10-25", "jpg", "x").file_name().unwrap(), "skan_2026-10-25_00003.jpg");
        assert_eq!(next_file_path(dir.path(), "a/b:c", "tif", "x").file_name().unwrap(), "a_b_c_00001.tif");
        assert_eq!(extension_of("tif"), "tif");
        assert_eq!(extension_of("coś"), "jpg");
        assert_eq!(default_prefix("2026-10-25"), "skan_2026-10-25");
    }

    #[test]
    fn rozdzielczosc_z_naglowka_bmp() {
        let mut b = vec![0u8; 54];
        b[0..2].copy_from_slice(b"BM");
        b[14..18].copy_from_slice(&40u32.to_le_bytes());
        b[38..42].copy_from_slice(&23622i32.to_le_bytes()); // 600 DPI
        assert_eq!(bmp_dpi(&b), Some(600));
        b[38..42].copy_from_slice(&0i32.to_le_bytes());
        assert_eq!(bmp_dpi(&b), None);
        assert_eq!(bmp_dpi(b"xx"), None);
    }

    /// A connection to a real scanner (if present): reading the maximum resolution — without scanning, the head does not move.
    #[test]
    fn maksymalna_rozdzielczosc_pierwszego_skanera() {
        if let Ok(list) = on_sta(list_scanners) {
            if let Some(s) = list.first() {
                let id = s.id.clone();
                let r = on_sta(move || max_dpi(&id));
                eprintln!("{}: maks. DPI = {r:?}", s.name);
            }
        }
    }

    /// A REAL trial scan (only when NOSSE_SCAN_TEST=1 is set): 75 DPI, a 4×4 cm area — a few seconds, the head makes a short movement.
    #[test]
    fn skan_probny_gdy_wlaczony() {
        if std::env::var("NOSSE_SCAN_TEST").ok().as_deref() != Some("1") {
            return;
        }
        let list = on_sta(list_scanners).unwrap();
        let s = list.first().expect("brak skanera");
        let o = ScanOptions { device_id: s.id.clone(), dpi: 75, width_cm: 4.0, height_cm: 4.0, ..Default::default() };
        let tmp = std::env::temp_dir().join("nosse_skan_probny.bmp").to_string_lossy().to_string();
        let (o2, t2) = (o.clone(), tmp.clone());
        let t0 = std::time::Instant::now();
        let used = on_sta(move || scan_to_bmp(&o2, &t2)).unwrap();
        eprintln!("sterownik przyjął DPI: {used:?}, nagłówek BMP: {:?}", bmp_dpi(&std::fs::read(&tmp).unwrap()));
        let meta = std::fs::metadata(&tmp).unwrap();
        eprintln!("skan próbny: {} B w {:?}", meta.len(), t0.elapsed());
        let img = image::open(&tmp).unwrap();
        eprintln!("wymiary {}×{}", img.width(), img.height());
        let _ = std::fs::remove_file(&tmp);
        assert!(img.width() >= 100 && img.height() >= 100);
    }

    /// Access to WIA: the list of scanners (usually empty) or a readable error; never a panic.
    #[test]
    fn lista_skanerow_nie_panikuje() {
        let r = on_sta(list_scanners);
        match r {
            Ok(list) => eprintln!("skanery: {list:?}"),
            Err(e) => eprintln!("WIA niedostępne: {e}"),
        }
    }
}
