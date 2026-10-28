// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Pełny przebieg aktualizacji na lokalnym serwerze HTTP (127.0.0.1) z kluczem TESTOWYM wygenerowanym przez narzędzie
//! z wersji C# (`Publikator klucze`, hasło jawne w teście): odczyt klucza .NET → podpis → pobranie opisu i paczki →
//! przygotowanie wersji. Podrobiony podpis i podmieniona paczka muszą zostać odrzucone, zanim cokolwiek trafi na dysk.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use genea_update::install::{download, stage};
use genea_update::sig::{keys_from_json, signing};
use genea_update::{manifest, InstallState, Layout, Manifest, Program};
use sha2::{Digest, Sha256};

const PEM: &str = include_str!("fixtures/klucz_testowy_dotnet.pem");
const PUB: &str = include_str!("fixtures/klucz_testowy_dotnet.pub.json");
const PASSWORD: &str = "testowe-haslo-123456";

/// Minimalny serwer: ścieżka → treść (podmienialna w trakcie testu).
type SharedFiles = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

fn serve(files: SharedFiles) -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            let files = files.clone();
            std::thread::spawn(move || {
                let mut s = s;
                let mut buf = [0u8; 4096];
                let n = s.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                let body = files.lock().unwrap().iter().find(|(p, _)| *p == path).map(|(_, b)| b.clone());
                let resp = match body {
                    Some(b) => {
                        [format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", b.len()).into_bytes(), b].concat()
                    }
                    None => b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
                };
                let _ = s.write_all(&resp);
            });
        }
    });
    port
}

fn zip_bytes(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (n, d) in files {
        z.start_file(*n, zip::write::SimpleFileOptions::default()).unwrap();
        z.write_all(d).unwrap();
    }
    z.finish().unwrap().into_inner()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02X}")).collect()
}

#[test]
fn klucz_z_dotnet_podpis_pobranie_i_przygotowanie_wersji() {
    let key = signing::load_key(PEM, PASSWORD).expect("klucz zapisany przez .NET musi się otworzyć");
    assert!(signing::load_key(PEM, "zle-haslo").is_err());
    let keys = keys_from_json(PUB);
    assert_eq!(keys.len(), 1);
    assert_eq!(
        signing::public_spki_b64(&key),
        serde_json::from_str::<serde_json::Value>(PUB.trim_start_matches('\u{feff}')).unwrap()["klucze"][0]["publiczny"].as_str().unwrap()
    );

    let package = zip_bytes(&[
        ("wersja.txt", b"2.0.2"),
        (Program::Genea.exe(), b"GENEA"),
        (Program::Foto.exe(), b"FOTO"),
        ("models/sface.onnx", b"M"),
    ]);
    let files = Arc::new(Mutex::new(Vec::new()));
    let port = serve(files.clone());
    let base = format!("http://127.0.0.1:{port}");
    let m = Manifest {
        format: manifest::FORMAT,
        program: "Genea".into(),
        wersja: "2.0.2".into(),
        paczka: format!("{base}/Genea_2.0.2.zip"),
        rozmiar: package.len() as u64,
        sha256: hex(&Sha256::digest(&package)),
        zmiany: "- poprawki".into(),
        data: "2026-10-26".into(),
    };
    let json = serde_json::to_vec_pretty(&m).unwrap();
    let sig = signing::sign(&key, &json);
    {
        let mut f = files.lock().unwrap();
        f.push(("/genea.json".into(), json.clone()));
        f.push(("/genea.json.sig".into(), sig.clone().into_bytes()));
        f.push(("/Genea_2.0.2.zip".into(), package.clone()));
    }

    // podpis prawidłowy, ale kluczem spoza listy → odrzucony
    assert!(manifest::fetch(&format!("{base}/genea.json"), &genea_update::sig::embedded_keys()).is_err());
    let got = manifest::fetch(&format!("{base}/genea.json"), &keys).unwrap();
    assert_eq!(got, m);

    // podrobiony opis (inna treść, stary podpis) → odrzucony
    {
        let mut f = files.lock().unwrap();
        let mut forged = m.clone();
        forged.paczka = format!("{base}/zlosliwa.zip");
        f[0].1 = serde_json::to_vec_pretty(&forged).unwrap();
    }
    assert!(manifest::fetch(&format!("{base}/genea.json"), &keys).unwrap_err().contains("Podpis"));

    let dir = tempfile::tempdir().unwrap();
    let layout = Layout { root: dir.path().to_path_buf() };
    std::fs::create_dir_all(layout.version_dir("2.0.1")).unwrap();
    InstallState { current: "2.0.1".into(), ..Default::default() }.save(dir.path()).unwrap();
    let cancel = AtomicBool::new(false);
    let zip_path = dir.path().join("pobrane.zip");

    // podmieniona paczka (ten sam rozmiar, inna treść) → odrzucona po SHA-256, nic nie zostaje
    {
        let mut f = files.lock().unwrap();
        let mut evil = package.clone();
        let last = evil.len() - 1;
        evil[last] ^= 0xFF;
        f[2].1 = evil;
    }
    assert!(download(&m, &zip_path, &cancel, |_, _| {}).unwrap_err().contains("Suma"));
    assert!(!zip_path.exists() && !zip_path.with_extension("part").exists());

    // prawidłowa paczka
    files.lock().unwrap()[2].1 = package.clone();
    let mut last = 0;
    download(&m, &zip_path, &cancel, |g, _| last = g).unwrap();
    assert_eq!(last, package.len() as u64);
    stage(&layout, &m, &zip_path).unwrap();
    assert_eq!(std::fs::read(layout.exe_of("2.0.2", Program::Foto)).unwrap(), b"FOTO");
    assert_eq!(layout.state().pending, "2.0.2");
    assert_eq!(layout.state().current, "2.0.1");
}
