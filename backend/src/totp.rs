//! TOTP (RFC 6238: HMAC-SHA1, 6 số, bước 30 giây) và mã khôi phục. Xem design/plans/totp.md.
//! Toàn hàm thuần, có unit test theo vector chuẩn của RFC.
use hmac::{Hmac, KeyInit, Mac};
use sha1::Sha1;
use uuid::Uuid;

/// Độ dài một bước (giây).
pub const STEP_SECONDS: i64 = 30;
/// Chấp nhận lệch chừng này bước mỗi phía (đồng hồ điện thoại lệch).
const SKEW_STEPS: i64 = 1;
const DIGITS: u32 = 6;
/// Secret 160 bit như khuyến nghị của RFC 4226.
const SECRET_BYTES: usize = 20;
pub const ISSUER: &str = "Alert Aggregation";
pub const RECOVERY_CODE_COUNT: usize = 10;
/// Bỏ ký tự dễ nhầm (0/o, 1/l/i).
const RECOVERY_ALPHABET: &[u8] = b"abcdefghjkmnpqrstuvwxyz23456789";
const BASE32_ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

/// Byte ngẫu nhiên lấy từ UUID v4 (bỏ byte phiên bản / biến thể), như mật khẩu tạm.
fn random_bytes(n: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(n);
    while out.len() < n {
        let u = Uuid::new_v4();
        out.extend(
            u.as_bytes()
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != 6 && *i != 8)
                .map(|(_, b)| *b),
        );
    }
    out.truncate(n);
    out
}

/// Secret mới dạng base32 (32 ký tự, không padding) để nhập vào app.
pub fn generate_secret() -> String {
    base32_encode(&random_bytes(SECRET_BYTES))
}

pub fn base32_encode(data: &[u8]) -> String {
    let mut out = String::new();
    let (mut buffer, mut bits) = (0u32, 0u32);
    for &byte in data {
        buffer = (buffer << 8) | u32::from(byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(BASE32_ALPHABET[((buffer >> bits) & 31) as usize] as char);
        }
    }
    if bits > 0 {
        out.push(BASE32_ALPHABET[((buffer << (5 - bits)) & 31) as usize] as char);
    }
    out
}

/// Giải base32 (bỏ qua khoảng trắng, `=`, không phân biệt hoa thường). `None` nếu có ký tự lạ.
pub fn base32_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut buffer, mut bits) = (0u32, 0u32);
    for c in text.chars().filter(|c| !c.is_whitespace() && *c != '=') {
        let value = BASE32_ALPHABET
            .iter()
            .position(|&a| a as char == c.to_ascii_uppercase())? as u32;
        buffer = (buffer << 5) | value;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
            buffer &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// Mã của bước `step` với khoá `key`, `digits` chữ số (RFC 4226 mục 5.3).
fn code_at(key: &[u8], step: i64, digits: u32) -> u32 {
    let mut mac = Hmac::<Sha1>::new_from_slice(key).expect("HMAC nhận khoá mọi độ dài");
    mac.update(&step.to_be_bytes());
    let hash = mac.finalize().into_bytes();
    let offset = (hash[hash.len() - 1] & 0x0f) as usize;
    let binary = u32::from_be_bytes([
        hash[offset] & 0x7f,
        hash[offset + 1],
        hash[offset + 2],
        hash[offset + 3],
    ]);
    binary % 10u32.pow(digits)
}

pub fn step_of(unix_seconds: i64) -> i64 {
    unix_seconds.div_euclid(STEP_SECONDS)
}

/// Kiểm mã người dùng nhập. Trả bước khớp nếu đúng (lệch tối đa ±1 bước) và **mới hơn** `last_step`
/// (mỗi mã chỉ dùng được một lần). Bỏ khoảng trắng trong mã.
pub fn verify(secret: &str, input: &str, unix_seconds: i64, last_step: Option<i64>) -> Option<i64> {
    let input: String = input.chars().filter(|c| !c.is_whitespace()).collect();
    if input.len() != DIGITS as usize || !input.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let wanted: u32 = input.parse().ok()?;
    let key = base32_decode(secret)?;
    let now = step_of(unix_seconds);
    (now - SKEW_STEPS..=now + SKEW_STEPS)
        .filter(|step| last_step.is_none_or(|last| *step > last))
        .find(|step| code_at(&key, *step, DIGITS) == wanted)
}

fn percent_encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'@' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// URI cho app Authenticator (định dạng Key Uri của Google Authenticator).
pub fn otpauth_uri(secret: &str, account: &str) -> String {
    format!(
        "otpauth://totp/{issuer}:{account}?secret={secret}&issuer={issuer}&algorithm=SHA1&digits={DIGITS}&period={STEP_SECONDS}",
        issuer = percent_encode(ISSUER),
        account = percent_encode(account),
    )
}

/// QR của `uri` dạng SVG (frontend chèn thẳng, không cần thư viện QR).
pub fn qr_svg(uri: &str) -> anyhow::Result<String> {
    let code = qrcode::QrCode::new(uri.as_bytes()).map_err(|e| anyhow::anyhow!("không vẽ được QR: {e:?}"))?;
    Ok(code
        .render::<qrcode::render::svg::Color>()
        .min_dimensions(200, 200)
        .quiet_zone(true)
        .build())
}

/// 10 mã khôi phục dạng `xxxxx-xxxxx` (~49 bit mỗi mã).
pub fn generate_recovery_codes() -> Vec<String> {
    (0..RECOVERY_CODE_COUNT)
        .map(|_| {
            let chars: String = random_bytes(10)
                .iter()
                .map(|b| RECOVERY_ALPHABET[*b as usize % RECOVERY_ALPHABET.len()] as char)
                .collect();
            format!("{}-{}", &chars[..5], &chars[5..])
        })
        .collect()
}

/// Chuẩn hoá mã khôi phục người dùng nhập: chữ thường, bỏ khoảng trắng và `-`.
pub fn normalize_recovery_code(input: &str) -> String {
    input
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .flat_map(char::to_lowercase)
        .collect()
}

/// Hash lưu DB của một mã khôi phục (mã đủ ngẫu nhiên nên SHA-256 là đủ, như token Integration).
pub fn hash_recovery_code(input: &str) -> String {
    crate::auth::hash_token(&normalize_recovery_code(input))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn current_code(secret: &str, unix_seconds: i64) -> Option<String> {
        let key = base32_decode(secret)?;
        Some(format!("{:06}", code_at(&key, step_of(unix_seconds), DIGITS)))
    }

    // Khoá thử của RFC 6238 phụ lục B (SHA-1): "12345678901234567890".
    const RFC_KEY: &[u8] = b"12345678901234567890";

    #[test]
    fn rfc6238_sha1_vectors() {
        // (thời điểm, mã 8 số trong RFC)
        for (t, expected) in [
            (59, 94287082),
            (1111111109, 7081804),
            (1111111111, 14050471),
            (1234567890, 89005924),
            (2000000000, 69279037),
            (20000000000, 65353130),
        ] {
            assert_eq!(code_at(RFC_KEY, step_of(t), 8), expected, "t={t}");
            // 6 số = 6 chữ số cuối.
            assert_eq!(code_at(RFC_KEY, step_of(t), 6), expected % 1_000_000, "t={t}");
        }
    }

    #[test]
    fn base32_roundtrip_and_rfc4648_vectors() {
        assert_eq!(base32_encode(b"foobar"), "MZXW6YTBOI");
        assert_eq!(base32_decode("MZXW6YTBOI======"), Some(b"foobar".to_vec()));
        assert_eq!(base32_decode("mzxw 6ytb oi"), Some(b"foobar".to_vec()));
        assert_eq!(base32_decode("MZ1W"), None);
        let secret = generate_secret();
        assert_eq!(secret.len(), 32);
        assert_eq!(base32_decode(&secret).unwrap().len(), SECRET_BYTES);
        assert_ne!(secret, generate_secret());
    }

    #[test]
    fn verify_window_and_replay() {
        let secret = base32_encode(RFC_KEY);
        let t = 1111111109;
        let code = current_code(&secret, t).unwrap();
        assert_eq!(code, "081804");
        let step = step_of(t);
        assert_eq!(verify(&secret, &code, t, None), Some(step));
        assert_eq!(verify(&secret, "081 804", t, None), Some(step));
        // Lệch ±1 bước vẫn nhận, lệch 2 bước thì không.
        assert_eq!(verify(&secret, &code, t + 30, None), Some(step));
        assert_eq!(verify(&secret, &code, t - 30, None), Some(step));
        assert_eq!(verify(&secret, &code, t + 60, None), None);
        // Đã dùng bước này (hoặc mới hơn): không dùng lại được.
        assert_eq!(verify(&secret, &code, t, Some(step)), None);
        assert_eq!(verify(&secret, &code, t, Some(step - 1)), Some(step));
        // Sai định dạng.
        for bad in ["", "12345", "1234567", "12a456"] {
            assert_eq!(verify(&secret, bad, t, None), None, "{bad}");
        }
    }

    #[test]
    fn otpauth_uri_shape() {
        assert_eq!(
            otpauth_uri("ABC", "an+1@x.vn"),
            "otpauth://totp/Alert%20Aggregation:an%2B1@x.vn?secret=ABC&issuer=Alert%20Aggregation&algorithm=SHA1&digits=6&period=30"
        );
        assert!(qr_svg("otpauth://totp/x?secret=ABC").unwrap().starts_with("<?xml"));
    }

    #[test]
    fn recovery_codes() {
        let codes = generate_recovery_codes();
        assert_eq!(codes.len(), RECOVERY_CODE_COUNT);
        for c in &codes {
            assert_eq!(c.len(), 11);
            assert_eq!(&c[5..6], "-");
            assert!(c
                .chars()
                .filter(|c| *c != '-')
                .all(|c| RECOVERY_ALPHABET.contains(&(c as u8))));
        }
        let mut unique = codes.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), RECOVERY_CODE_COUNT);
        assert_eq!(hash_recovery_code("ABCDE-fghjk"), hash_recovery_code(" abcde fghjk "));
        assert_ne!(hash_recovery_code("abcde-fghjk"), hash_recovery_code("abcde-fghjm"));
    }
}
