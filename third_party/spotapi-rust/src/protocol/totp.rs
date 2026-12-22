//! Spotify Web Player TOTP extraction, secret decoding, and RFC 6238 SHA-1 code generation.
//!
//! Pure-Rust RFC 3174 SHA-1 + RFC 2104 HMAC-SHA1 avoids any extra crypto dependencies.

use crate::errors::{Result, SpotApiError};
use regex::Regex;
use std::collections::HashMap;
use std::sync::LazyLock;
use std::time::{SystemTime, UNIX_EPOCH};

const TOTP_STEP_SECS: u64 = 30;
const TOTP_DIGITS: u32 = 6;

static SECRET_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"secret\s*:\s*(?:"([^"]*)"|'([^']*)')\s*,?\s*version\s*:\s*(\d+)"#).unwrap()
});

/// Minimal, audited RFC 3174 SHA-1 digest.
pub fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h0: u32 = 0x6745_2301;
    let mut h1: u32 = 0xEFCD_AB89;
    let mut h2: u32 = 0x98BA_DCFE;
    let mut h3: u32 = 0x1032_5476;
    let mut h4: u32 = 0xC3D2_E1F0;

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = Vec::with_capacity(data.len() + 72);
    msg.extend_from_slice(data);
    msg.push(0x80);
    while (msg.len() % 64) != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    let mut w = [0u32; 80];
    for chunk in msg.as_chunks::<64>().0 {
        for (i, word) in chunk.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(*word);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }

        let (mut a, mut b, mut c, mut d, mut e) = (h0, h1, h2, h3, h4);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A82_7999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC_u32),
                _ => (b ^ c ^ d, 0xCA62_C1D6u32),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }

        h0 = h0.wrapping_add(a);
        h1 = h1.wrapping_add(b);
        h2 = h2.wrapping_add(c);
        h3 = h3.wrapping_add(d);
        h4 = h4.wrapping_add(e);
    }

    let mut out = [0u8; 20];
    out[0..4].copy_from_slice(&h0.to_be_bytes());
    out[4..8].copy_from_slice(&h1.to_be_bytes());
    out[8..12].copy_from_slice(&h2.to_be_bytes());
    out[12..16].copy_from_slice(&h3.to_be_bytes());
    out[16..20].copy_from_slice(&h4.to_be_bytes());
    out
}

/// RFC 2104 HMAC-SHA1.
pub fn hmac_sha1(key: &[u8], message: &[u8]) -> [u8; 20] {
    let mut key_block = [0u8; 64];
    if key.len() > 64 {
        let digest = sha1(key);
        key_block[..20].copy_from_slice(&digest);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }

    let mut o_key_pad = [0x5Cu8; 64];
    let mut i_key_pad = [0x36u8; 64];
    for i in 0..64 {
        o_key_pad[i] ^= key_block[i];
        i_key_pad[i] ^= key_block[i];
    }

    let mut inner = Vec::with_capacity(64 + message.len());
    inner.extend_from_slice(&i_key_pad);
    inner.extend_from_slice(message);
    let inner_hash = sha1(&inner);

    let mut outer = Vec::with_capacity(64 + 20);
    outer.extend_from_slice(&o_key_pad);
    outer.extend_from_slice(&inner_hash);
    sha1(&outer)
}

/// Decode a Spotify Web Player obfuscated TOTP secret string into ASCII digits bytes.
/// Matches upstream `_protocol/totp.py`: `"".join(str(ord(c) ^ (i % 33 + 9)) for i, c in enumerate(secret))`.
pub fn decode_secret(raw: &str) -> Vec<u8> {
    let mut digits = String::with_capacity(raw.len() * 3);
    for (idx, ch) in raw.chars().enumerate() {
        let val = (ch as u32) ^ ((idx as u32 % 33) + 9);
        digits.push_str(&val.to_string());
    }
    digits.into_bytes()
}

/// Extract `{ version -> raw_secret }` pairs from a Spotify `web-player.*.js` bundle.
pub fn extract_secrets(bundle_js: &str) -> HashMap<u32, String> {
    let mut out = HashMap::new();
    for caps in SECRET_RE.captures_iter(bundle_js) {
        let raw = caps
            .get(1)
            .or_else(|| caps.get(2))
            .map(|m| m.as_str())
            .unwrap_or("");
        if let Some(ver_str) = caps.get(3).map(|m| m.as_str()) {
            if let Ok(ver) = ver_str.parse::<u32>() {
                out.insert(ver, raw.to_string());
            }
        }
    }
    out
}

/// Generates 6-digit SHA-1 TOTP codes compatible with Spotify's `/api/token` handshake.
#[derive(Clone, Debug)]
pub struct TotpGenerator {
    pub version: u32,
    key: Vec<u8>,
}

impl TotpGenerator {
    /// Construct from a raw obfuscated Spotify bundle secret and its version number.
    pub fn from_raw_secret(version: u32, raw_secret: &str) -> Self {
        Self {
            version,
            key: decode_secret(raw_secret),
        }
    }

    /// Construct directly from already-decoded key bytes (useful for RFC 6238 test vectors).
    pub fn from_key_bytes(version: u32, key: Vec<u8>) -> Self {
        Self { version, key }
    }

    /// Pick the highest version secret from a map extracted from Spotify's web-player JS bundle.
    pub fn from_bundle_secrets(secrets: &HashMap<u32, String>) -> Result<Self> {
        let (&version, raw) = secrets
            .iter()
            .max_by_key(|(v, _)| *v)
            .ok_or_else(|| SpotApiError::base("No TOTP secret found in Spotify web-player bundle"))?;
        Ok(Self::from_raw_secret(version, raw))
    }

    /// Generate the 6-digit TOTP code for a specific UNIX timestamp (seconds).
    pub fn generate_at(&self, unix_secs: u64) -> String {
        let counter = unix_secs / TOTP_STEP_SECS;
        let mac = hmac_sha1(&self.key, &counter.to_be_bytes());
        let offset = (mac[19] & 0x0F) as usize;
        let bin_code = (((mac[offset] & 0x7F) as u32) << 24)
            | ((mac[offset + 1] as u32) << 16)
            | ((mac[offset + 2] as u32) << 8)
            | (mac[offset + 3] as u32);
        let modulo = 10u32.pow(TOTP_DIGITS);
        format!("{:0width$}", bin_code % modulo, width = TOTP_DIGITS as usize)
    }

    /// Generate the current 6-digit TOTP code using wall-clock UTC time.
    pub fn generate_now(&self) -> String {
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        self.generate_at(secs)
    }
}
