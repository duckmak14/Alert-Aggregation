//! Mã hoá secret của kênh (chữ ký HMAC webhook) bằng AES-256-GCM. Khoá lấy từ SHA-256 của `Channels:Secret`.
//! Định dạng lưu: `nonce (12 byte) || ciphertext+tag`. Nonce lấy từ UUID v4 ngẫu nhiên, không tái dùng trong thực tế.
use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use anyhow::{anyhow, bail, Result};
use sha2::{Digest, Sha256};
use uuid::Uuid;

const NONCE_LEN: usize = 12;

pub fn key_from(secret: &str) -> [u8; 32] {
    let digest = Sha256::digest(secret.as_bytes());
    let mut key = [0u8; 32];
    key.copy_from_slice(&digest);
    key
}

pub fn encrypt(key: &[u8; 32], plain: &[u8]) -> Result<Vec<u8>> {
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| anyhow!("khoá mã hoá sai độ dài"))?;
    let nonce_uuid = Uuid::new_v4();
    let nonce_bytes = &nonce_uuid.as_bytes()[..NONCE_LEN];
    let cipher_text = cipher
        .encrypt(Nonce::from_slice(nonce_bytes), plain)
        .map_err(|_| anyhow!("mã hoá thất bại"))?;
    let mut out = Vec::with_capacity(NONCE_LEN + cipher_text.len());
    out.extend_from_slice(nonce_bytes);
    out.extend_from_slice(&cipher_text);
    Ok(out)
}

pub fn decrypt(key: &[u8; 32], blob: &[u8]) -> Result<Vec<u8>> {
    if blob.len() <= NONCE_LEN {
        bail!("secret đã lưu bị hỏng");
    }
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|_| anyhow!("khoá mã hoá sai độ dài"))?;
    let (nonce, cipher_text) = blob.split_at(NONCE_LEN);
    cipher
        .decrypt(Nonce::from_slice(nonce), cipher_text)
        .map_err(|_| anyhow!("không giải mã được secret: Channels:Secret có đổi không?"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_wrong_key() {
        let key = key_from("0123456789abcdef0123456789abcdef");
        let blob = encrypt(&key, b"hmac-secret").unwrap();
        assert_ne!(&blob[NONCE_LEN..], b"hmac-secret");
        assert_eq!(decrypt(&key, &blob).unwrap(), b"hmac-secret");
        let other = key_from("fedcba9876543210fedcba9876543210");
        assert!(decrypt(&other, &blob).is_err());
        assert!(decrypt(&key, &blob[..NONCE_LEN]).is_err());
    }
}
