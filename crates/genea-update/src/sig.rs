// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 The authors of this project
//! Podpis opisu wydania: ECDSA P-256 + SHA-256, podpis w formacie IEEE P1363 (64 bajty r‖s), zapisany base64.
//! Ten sam format i te same klucze, co w wersji C# (narzędzie `tools\Publikator`), więc klucze właściciela służą obu wersjom.

use base64::Engine;
use p256::ecdsa::signature::Verifier;
use p256::ecdsa::{Signature, VerifyingKey};
use p256::pkcs8::DecodePublicKey;

/// Klucze PUBLICZNE (główny + zapasowy trzymany offline). Kopia `Resources\klucze_aktualizacji.json` z wersji C#.
const EMBEDDED: &str = include_str!("../klucze_aktualizacji.json");

pub struct PublicKey {
    pub id: String,
    key: VerifyingKey,
}

impl PublicKey {
    /// Klucz z base64 SubjectPublicKeyInfo (DER).
    pub fn from_spki_b64(id: &str, b64: &str) -> Result<PublicKey, String> {
        let der = base64::engine::general_purpose::STANDARD.decode(b64.trim()).map_err(|e| format!("klucz {id}: {e}"))?;
        let key = VerifyingKey::from_public_key_der(&der).map_err(|e| format!("klucz {id}: {e}"))?;
        Ok(PublicKey { id: id.to_string(), key })
    }
}

/// Klucze wbudowane w program. Pusty wynik = aktualizacje wyłączone (nic nie przejdzie kontroli).
pub fn embedded_keys() -> Vec<PublicKey> {
    keys_from_json(EMBEDDED)
}

pub fn keys_from_json(text: &str) -> Vec<PublicKey> {
    // plik z wersji C# ma znacznik BOM na początku
    let v: serde_json::Value = serde_json::from_str(text.trim_start_matches('\u{feff}')).unwrap_or_default();
    v["klucze"]
        .as_array()
        .map(|a| {
            a.iter().filter_map(|k| PublicKey::from_spki_b64(k["id"].as_str().unwrap_or("?"), k["publiczny"].as_str()?).ok()).collect()
        })
        .unwrap_or_default()
}

/// Sprawdza podpis `data`; zwraca identyfikator klucza, który go potwierdził.
pub fn verify(data: &[u8], sig_text: &str, keys: &[PublicKey]) -> Option<String> {
    let raw = base64::engine::general_purpose::STANDARD.decode(sig_text.trim()).ok()?;
    let sig = if raw.len() == 64 { Signature::from_slice(&raw).ok()? } else { Signature::from_der(&raw).ok()? };
    keys.iter().find(|k| k.key.verify(data, &sig).is_ok()).map(|k| k.id.clone())
}

/// Podpisywanie (narzędzie publikacji): klucz prywatny jako PKCS#8 zaszyfrowany hasłem (PBES2: PBKDF2-SHA256 + AES-256-CBC,
/// dokładnie to, co zapisuje `Publikator klucze`).
#[cfg(feature = "sign")]
pub mod signing {
    use base64::Engine;
    use p256::ecdsa::signature::Signer;
    use p256::ecdsa::Signature;
    pub use p256::ecdsa::SigningKey;
    use p256::pkcs8::DecodePrivateKey;

    pub fn load_key(pem: &str, password: &str) -> Result<SigningKey, String> {
        SigningKey::from_pkcs8_encrypted_pem(pem, password.as_bytes())
            .map_err(|_| "Hasło nie pasuje do klucza (albo plik klucza jest uszkodzony).".to_string())
    }

    /// Podpis base64 (64 bajty r‖s).
    pub fn sign(key: &SigningKey, data: &[u8]) -> String {
        let s: Signature = key.sign(data);
        base64::engine::general_purpose::STANDARD.encode(s.to_bytes())
    }

    /// Klucz publiczny w formie, jaką zapisujemy w `klucze_aktualizacji.json`.
    pub fn public_spki_b64(key: &SigningKey) -> String {
        use p256::pkcs8::EncodePublicKey;
        base64::engine::general_purpose::STANDARD
            .encode(key.verifying_key().to_public_key_der().map(|d| d.as_bytes().to_vec()).unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wbudowane_klucze_wlasciciela_wczytuja_sie() {
        let k = embedded_keys();
        assert_eq!(k.iter().map(|k| k.id.as_str()).collect::<Vec<_>>(), vec!["glowny", "zapasowy"]);
    }

    /// Prawdziwy opis wydania wersji 1 podpisany przez .NET kluczem właściciela: ten sam format podpisu musi przejść kontrolę,
    /// a każda zmiana jednego bajtu — nie.
    #[test]
    fn podpis_z_wersji_csharp_przechodzi_a_zmieniony_tekst_nie() {
        let data = include_bytes!("../tests/fixtures/v1_aktualizacja.json");
        let sig = include_str!("../tests/fixtures/v1_aktualizacja.json.sig");
        assert_eq!(verify(data, sig, &embedded_keys()).as_deref(), Some("glowny"));
        let mut bad = data.to_vec();
        bad[20] ^= 1;
        assert!(verify(&bad, sig, &embedded_keys()).is_none());
        assert!(verify(data, "AAAA", &embedded_keys()).is_none());
        assert!(verify(data, sig, &[]).is_none());
    }
}
