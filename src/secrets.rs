//! Encrypting secrets at rest (people's calendar-server passwords).
//!
//! AES-256-GCM with a random nonce per value, stored as `v1:<base64 nonce+ciphertext>`.
//! Each value is bound to the row it belongs to (as associated data), so a
//! ciphertext copied onto another row won't decrypt. The key comes from the
//! configuration, never the database: a stolen database file alone reveals nothing.

use aes_gcm::{
    Aes256Gcm, KeyInit,
    aead::{Aead, Generate, Nonce, Payload},
};
use anyhow::{Context, bail};
use base64::{Engine, engine::general_purpose::STANDARD};

const PREFIX: &str = "v1:";
const NONCE_LEN: usize = 12;

#[derive(Clone)]
pub struct SecretBox {
    cipher: Aes256Gcm,
}

impl SecretBox {
    /// From a base64-encoded 32-byte key (`openssl rand -base64 32`).
    pub fn from_base64(key: &str) -> anyhow::Result<Self> {
        let bytes = STANDARD
            .decode(key.trim())
            .context("the encryption key must be base64 (generate one with `openssl rand -base64 32`)")?;
        let key: [u8; 32] = bytes
            .try_into()
            .map_err(|_| anyhow::anyhow!("the encryption key must be 32 bytes (`openssl rand -base64 32`)"))?;
        Ok(Self::from_bytes(key))
    }

    pub fn from_bytes(key: [u8; 32]) -> Self {
        Self { cipher: Aes256Gcm::new_from_slice(&key).expect("a 32-byte key fits AES-256") }
    }

    /// Encrypt `plaintext`, bound to `context` (the id of the row it goes in).
    pub fn seal(&self, plaintext: &str, context: &str) -> String {
        let nonce = Nonce::<Aes256Gcm>::generate();
        let ciphertext = self
            .cipher
            .encrypt(&nonce, Payload { msg: plaintext.as_bytes(), aad: context.as_bytes() })
            .expect("AES-GCM encryption of a small message doesn't fail");
        let mut out = nonce.to_vec();
        out.extend_from_slice(&ciphertext);
        format!("{PREFIX}{}", STANDARD.encode(out))
    }

    /// Decrypt a value made by [`Self::seal`] with the same `context`.
    pub fn open(&self, stored: &str, context: &str) -> anyhow::Result<String> {
        let Some(encoded) = stored.strip_prefix(PREFIX) else {
            bail!("the value isn't encrypted");
        };
        let raw = STANDARD.decode(encoded).context("the encrypted value is damaged")?;
        if raw.len() <= NONCE_LEN {
            bail!("the encrypted value is damaged");
        }
        let (nonce, ciphertext) = raw.split_at(NONCE_LEN);
        let nonce = Nonce::<Aes256Gcm>::try_from(nonce).map_err(|_| anyhow::anyhow!("the encrypted value is damaged"))?;
        let plain = self
            .cipher
            .decrypt(&nonce, Payload { msg: ciphertext, aad: context.as_bytes() })
            .map_err(|_| anyhow::anyhow!("couldn't decrypt the value (wrong encryption key, or it was moved)"))?;
        String::from_utf8(plain).context("the decrypted value isn't text")
    }

    /// Whether `stored` looks like something [`Self::seal`] made.
    pub fn is_sealed(stored: &str) -> bool {
        stored.starts_with(PREFIX)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(n: u8) -> SecretBox {
        SecretBox::from_bytes([n; 32])
    }

    #[test]
    fn round_trips_and_does_not_leak_the_plaintext() {
        let s = key(1);
        let sealed = s.seal("hunter2", "row-1");
        assert!(SecretBox::is_sealed(&sealed));
        assert!(!sealed.contains("hunter2"));
        assert_eq!(s.open(&sealed, "row-1").unwrap(), "hunter2");
        assert_ne!(s.seal("hunter2", "row-1"), sealed, "a fresh nonce every time");
    }

    #[test]
    fn wrong_key_or_wrong_row_fails() {
        let sealed = key(1).seal("pw", "row-1");
        assert!(key(2).open(&sealed, "row-1").is_err());
        assert!(key(1).open(&sealed, "row-2").is_err(), "bound to its row");
    }

    #[test]
    fn rejects_plaintext_and_damage() {
        let s = key(1);
        assert!(s.open("plain", "r").is_err());
        assert!(s.open("v1:!!!", "r").is_err());
        assert!(s.open("v1:AAAA", "r").is_err());
        let mut sealed = s.seal("pw", "r");
        sealed.push('A');
        assert!(s.open(&sealed, "r").is_err());
    }

    #[test]
    fn keys_are_validated() {
        assert!(SecretBox::from_base64("c2hvcnQ=").is_err(), "too short");
        assert!(SecretBox::from_base64("not base64!").is_err());
        let good = STANDARD.encode([7u8; 32]);
        assert!(SecretBox::from_base64(&good).is_ok());
        assert!(SecretBox::from_base64(&format!("  {good}\n")).is_ok());
    }
}
