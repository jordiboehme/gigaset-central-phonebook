//! Encrypts the Gigaset password in settings.json, compatible with version 1.
//!
//! This only prevents that somebody reads the password by accident: the key is
//! in the same directory.

use aes_gcm::aead::{Aead, KeyInit, consts::U16};
use aes_gcm::{AesGcm, Nonce, aes::Aes256};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use uuid::Uuid;

type Cipher = AesGcm<Aes256, U16>;
const TAG_LENGTH: usize = 16;

fn cipher(key_file: &str) -> Cipher {
    let params = scrypt::Params::new(14, 8, 1).expect("the parameters are valid");
    let mut key = [0; 32];
    scrypt::scrypt(key_file.as_bytes(), b"gigaset-phonebook", &params, &mut key)
        .expect("the length is valid");
    Cipher::new(&key.into())
}

/// The content for a new key file.
pub fn new_key() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}

/// Returns `iv:tag:ciphertext`, each in base64.
pub fn encrypt(key_file: &str, password: &str) -> String {
    let iv = Uuid::new_v4().into_bytes();
    let mut text = cipher(key_file)
        .encrypt(&Nonce::<U16>::from(iv), password.as_bytes())
        .expect("a password is not too long");
    let tag = text.split_off(text.len() - TAG_LENGTH);
    [&iv[..], &tag, &text]
        .map(|part| STANDARD.encode(part))
        .join(":")
}

pub fn decrypt(key_file: &str, encrypted: &str) -> Option<String> {
    let mut parts = encrypted.split(':').map(|part| STANDARD.decode(part).ok());
    let (iv, tag, mut text) = (parts.next()??, parts.next()??, parts.next()??);
    if parts.next().is_some() || tag.len() != TAG_LENGTH {
        return None;
    }
    let iv: [u8; 16] = iv.try_into().ok()?;
    text.extend(tag);
    let password = cipher(key_file)
        .decrypt(&Nonce::<U16>::from(iv), text.as_slice())
        .ok()?;
    String::from_utf8(password)
        .ok()
        .filter(|password| !password.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encrypts_and_decrypts() {
        let key = new_key();
        assert_eq!(key.len(), 64);
        let encrypted = encrypt(&key, "geheim: ü");
        assert_eq!(decrypt(&key, &encrypted).as_deref(), Some("geheim: ü"));
        assert_eq!(decrypt("other", &encrypted), None);
        assert_eq!(decrypt(&key, "broken"), None);
    }

    /// Written by version 1.3.2
    #[test]
    fn reads_passwords_of_version_1() {
        assert_eq!(
            decrypt(
                "0123456789abcdef",
                "W4f3nzG89Y/5FLOc+TqKzg==:Zj4KAM1yd/74dZcpvl1KSQ==:H0NhbuFhAWG/sQ=="
            )
            .as_deref(),
            Some("s3cr:et ü")
        );
    }
}
