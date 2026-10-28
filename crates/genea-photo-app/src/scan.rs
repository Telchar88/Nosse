// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Skanowanie przez WIA (Windows Image Acquisition) — mechanizm wbudowany w Windows, bez sterowników i bibliotek. Port `ScanService` z wersji C#.
//! WIA udostępnia obiekty automatyzacji COM („WIA.DeviceManager”, „WIA.CommonDialog”), więc wołamy je przez `IDispatch`
//! po nazwach (late binding): brak WIA daje czytelny komunikat, a nie błąd budowania.
//!
//! WĄTEK: COM wymaga apartamentu STA, a obiekt COM nie może przechodzić między wątkami — dlatego KAŻDE polecenie tworzy obiekty od nowa we
//! własnym wątku roboczym (`on_sta`). Kolejność ustawień: najpierw DPI, potem obszar (obszar jest w PIKSELACH przy bieżącej rozdzielczości).
//! Transfer zawsze do BMP (obsługują go wszystkie sterowniki); docelowy plik zapisujemy sami (jakość JPG, polskie znaki w ścieżce).
//! UWAGA: ten kod nie był sprawdzony na prawdziwym skanerze (w tym środowisku nie ma urządzenia) — sprawdzony jest tylko dostęp do WIA.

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
    /// 3 = kolor, 2 = skala szarości, 0 = czarno-biały (wartość WIA „Data Type”)
    pub color: i32,
    /// szerokość i wysokość obszaru w cm; 0 = cała szyba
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

/// Domyślny prefiks serii: „skan_2026-07-28” (data ISO — nazwy układają się chronologicznie). Nie jest zapamiętywany.
pub fn default_prefix(today: &str) -> String {
    format!("skan_{today}")
}

/// Kolejna wolna nazwa `prefiks_00001.ext` — licznik szuka pierwszego WOLNEGO numeru, więc numeracja jest kontynuowana po restarcie programu.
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

    /// Obiekt automatyzacji COM wołany po nazwach.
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
                // argumenty w DISPPARAMS idą w KOLEJNOŚCI ODWROTNEJ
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
            // wywołanie metody; właściwości indeksowane (np. Item) też przechodzą przez DISPATCH_METHOD|PROPERTYGET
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

    /// Wykonuje `f` w nowym wątku z apartamentem STA (COM zainicjowany i sprzątnięty na końcu).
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

    /// Ustawia właściwość, ale nie przerywa skanowania, gdy sterownik jej nie obsługuje.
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

    /// Skanuje do pliku BMP w `temp_bmp`.
    pub fn scan_to_bmp(o: &ScanOptions, temp_bmp: &str) -> Result<(), String> {
        let item = connect_item(&o.device_id)?;
        let props = item.obj("Properties")?;
        try_set(&props, PROP_DATA_TYPE, o.color);
        try_set(&props, PROP_X_RES, o.dpi);
        try_set(&props, PROP_Y_RES, o.dpi);
        try_set(&props, PROP_X_POS, 0);
        try_set(&props, PROP_Y_POS, 0);
        // obszar PO zmianie DPI; maksima sterownik przelicza sam — stąd odczyt SubTypeMax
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
        Ok(())
    }

    /// Skanowanie przez standardowe okno Windows (użytkownik sam wybiera ustawienia i widzi podgląd). `None` = rezygnacja.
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
            Err(_) => Ok(false), // anulowanie zwraca pustą wartość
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
    pub fn scan_to_bmp(_: &ScanOptions, _: &str) -> Result<(), String> {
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

    /// Połączenie z prawdziwym skanerem (jeśli jest): odczyt maksymalnej rozdzielczości — bez skanowania, głowica się nie rusza.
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

    /// PRAWDZIWY skan próbny (tylko gdy ustawiono GENEA_SCAN_TEST=1): 75 DPI, obszar 4×4 cm — kilka sekund, głowica robi krótki ruch.
    #[test]
    fn skan_probny_gdy_wlaczony() {
        if std::env::var("GENEA_SCAN_TEST").ok().as_deref() != Some("1") {
            return;
        }
        let list = on_sta(list_scanners).unwrap();
        let s = list.first().expect("brak skanera");
        let o = ScanOptions { device_id: s.id.clone(), dpi: 75, width_cm: 4.0, height_cm: 4.0, ..Default::default() };
        let tmp = std::env::temp_dir().join("genea_skan_probny.bmp").to_string_lossy().to_string();
        let (o2, t2) = (o.clone(), tmp.clone());
        let t0 = std::time::Instant::now();
        on_sta(move || scan_to_bmp(&o2, &t2)).unwrap();
        let meta = std::fs::metadata(&tmp).unwrap();
        eprintln!("skan próbny: {} B w {:?}", meta.len(), t0.elapsed());
        let img = image::open(&tmp).unwrap();
        eprintln!("wymiary {}×{}", img.width(), img.height());
        let _ = std::fs::remove_file(&tmp);
        assert!(img.width() >= 100 && img.height() >= 100);
    }

    /// Dostęp do WIA: lista skanerów (zwykle pusta) albo czytelny błąd; nigdy panika.
    #[test]
    fn lista_skanerow_nie_panikuje() {
        let r = on_sta(list_scanners);
        match r {
            Ok(list) => eprintln!("skanery: {list:?}"),
            Err(e) => eprintln!("WIA niedostępne: {e}"),
        }
    }
}
