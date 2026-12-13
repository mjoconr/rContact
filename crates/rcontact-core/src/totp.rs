//! RFC 6238 time-based one-time passwords (the 6-digit "2FA codes").
//!
//! Accepts either a raw Base32 secret (spaces, hyphens and case are ignored,
//! as printed by most sites) or a full `otpauth://totp/...` URI as encoded in
//! setup QR codes. Pure Rust: `hmac` + `sha1`/`sha2`, hand-written Base32.

use hmac::{Hmac, KeyInit, Mac};
use serde::Serialize;

use crate::{Error, Result};

/// Hash used by the HMAC (`algorithm=` in an `otpauth://` URI).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Algorithm {
    #[default]
    Sha1,
    Sha256,
    Sha512,
}

/// Parsed TOTP settings.
#[derive(Clone, PartialEq, Eq)]
pub struct TotpParams {
    pub secret: Vec<u8>,
    pub digits: u32,
    pub period: u64,
    pub algorithm: Algorithm,
}

impl std::fmt::Debug for TotpParams {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TotpParams")
            .field("secret", &"<redacted>")
            .field("digits", &self.digits)
            .field("period", &self.period)
            .field("algorithm", &self.algorithm)
            .finish()
    }
}

impl Drop for TotpParams {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.secret);
    }
}

/// A code ready to show in the UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TotpCode {
    pub code: String,
    pub seconds_remaining: u64,
    pub period: u64,
}

/// Decode RFC 4648 Base32, ignoring whitespace, hyphens, padding and case.
pub fn base32_decode(input: &str) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len() * 5 / 8);
    let (mut buf, mut bits) = (0u64, 0u32);
    for c in input.chars() {
        if c.is_whitespace() || c == '-' || c == '=' {
            continue;
        }
        let v = match c.to_ascii_uppercase() {
            ch @ 'A'..='Z' => ch as u64 - 'A' as u64,
            ch @ '2'..='7' => ch as u64 - '2' as u64 + 26,
            _ => {
                return Err(Error::Invalid(
                    "2FA secret must be Base32 (letters A–Z and digits 2–7)".into(),
                ))
            }
        };
        buf = (buf << 5) | v;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
    }
    if out.is_empty() {
        return Err(Error::Invalid("2FA secret is empty".into()));
    }
    Ok(out)
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Some(v) = std::str::from_utf8(&b[i + 1..i + 3])
                .ok()
                .and_then(|h| u8::from_str_radix(h, 16).ok())
            {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(if b[i] == b'+' { b' ' } else { b[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Parse a Base32 secret or an `otpauth://totp/...` URI.
pub fn parse(input: &str) -> Result<TotpParams> {
    let s = input.trim();
    if s.is_empty() {
        return Err(Error::Invalid("2FA secret is empty".into()));
    }
    if !s.to_ascii_lowercase().starts_with("otpauth://") {
        return Ok(TotpParams {
            secret: base32_decode(s)?,
            digits: 6,
            period: 30,
            algorithm: Algorithm::Sha1,
        });
    }
    let rest = &s["otpauth://".len()..];
    let (kind, rest) = rest
        .split_once('/')
        .ok_or_else(|| Error::Invalid("invalid otpauth:// link".into()))?;
    if !kind.eq_ignore_ascii_case("totp") {
        return Err(Error::Invalid(
            "only time-based (TOTP) 2FA codes are supported".into(),
        ));
    }
    let query = rest.split_once('?').map(|(_, q)| q).unwrap_or("");
    let mut p = TotpParams {
        secret: Vec::new(),
        digits: 6,
        period: 30,
        algorithm: Algorithm::Sha1,
    };
    let mut have_secret = false;
    for pair in query.split('&') {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let v = percent_decode(v);
        match k.to_ascii_lowercase().as_str() {
            "secret" => {
                p.secret = base32_decode(&v)?;
                have_secret = true;
            }
            "digits" => {
                p.digits = v
                    .parse()
                    .ok()
                    .filter(|d| (6..=8).contains(d))
                    .ok_or_else(|| Error::Invalid("digits must be 6–8".into()))?
            }
            "period" => {
                p.period = v
                    .parse()
                    .ok()
                    .filter(|d| (1..=600).contains(d))
                    .ok_or_else(|| Error::Invalid("invalid period".into()))?
            }
            "algorithm" => {
                p.algorithm = match v.to_ascii_uppercase().as_str() {
                    "SHA1" => Algorithm::Sha1,
                    "SHA256" => Algorithm::Sha256,
                    "SHA512" => Algorithm::Sha512,
                    _ => return Err(Error::Invalid("unsupported 2FA algorithm".into())),
                }
            }
            _ => {}
        }
    }
    if !have_secret {
        return Err(Error::Invalid("otpauth:// link has no secret".into()));
    }
    Ok(p)
}

fn hmac_digest(alg: Algorithm, key: &[u8], msg: &[u8]) -> Vec<u8> {
    macro_rules! run {
        ($h:ty) => {{
            let mut m =
                <Hmac<$h> as KeyInit>::new_from_slice(key).expect("HMAC accepts any key length");
            m.update(msg);
            m.finalize().into_bytes().to_vec()
        }};
    }
    match alg {
        Algorithm::Sha1 => run!(sha1::Sha1),
        Algorithm::Sha256 => run!(sha2::Sha256),
        Algorithm::Sha512 => run!(sha2::Sha512),
    }
}

/// The code for a given Unix time (seconds).
pub fn code_at(p: &TotpParams, unix_secs: u64) -> String {
    let counter = unix_secs / p.period;
    let h = hmac_digest(p.algorithm, &p.secret, &counter.to_be_bytes());
    let off = (h[h.len() - 1] & 0x0f) as usize;
    let bin = ((h[off] as u32 & 0x7f) << 24)
        | ((h[off + 1] as u32) << 16)
        | ((h[off + 2] as u32) << 8)
        | h[off + 3] as u32;
    let modulo = 10u32.pow(p.digits);
    format!("{:0width$}", bin % modulo, width = p.digits as usize)
}

/// Code plus countdown for `unix_secs`.
pub fn totp_at(input: &str, unix_secs: u64) -> Result<TotpCode> {
    let p = parse(input)?;
    Ok(TotpCode {
        code: code_at(&p, unix_secs),
        seconds_remaining: p.period - (unix_secs % p.period),
        period: p.period,
    })
}

/// Code for "now".
pub fn totp_now(input: &str) -> Result<TotpCode> {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    totp_at(input, now)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b32(bytes: &[u8]) -> String {
        const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
        let (mut out, mut buf, mut bits) = (String::new(), 0u64, 0u32);
        for &b in bytes {
            buf = (buf << 8) | b as u64;
            bits += 8;
            while bits >= 5 {
                bits -= 5;
                out.push(A[((buf >> bits) & 31) as usize] as char);
            }
        }
        if bits > 0 {
            out.push(A[((buf << (5 - bits)) & 31) as usize] as char);
        }
        out
    }

    /// RFC 6238 Appendix B (8 digits).
    #[test]
    fn rfc6238_vectors() {
        let k1 = b"12345678901234567890";
        let k256 = b"12345678901234567890123456789012";
        let k512 = b"1234567890123456789012345678901234567890123456789012345678901234";
        let cases: [(u64, &str, &str, &str); 6] = [
            (59, "94287082", "46119246", "90693936"),
            (1111111109, "07081804", "68084774", "25091201"),
            (1111111111, "14050471", "67062674", "99943326"),
            (1234567890, "89005924", "91819424", "93441116"),
            (2000000000, "69279037", "90698825", "38618901"),
            (20000000000, "65353130", "77737706", "47863826"),
        ];
        for (t, s1, s256, s512) in cases {
            for (key, alg, want) in [
                (&k1[..], "SHA1", s1),
                (&k256[..], "SHA256", s256),
                (&k512[..], "SHA512", s512),
            ] {
                let uri = format!(
                    "otpauth://totp/Test:me?secret={}&digits=8&algorithm={alg}&period=30",
                    b32(key)
                );
                assert_eq!(totp_at(&uri, t).unwrap().code, want, "{alg} t={t}");
            }
        }
    }

    #[test]
    fn raw_base32_secret_ignores_spaces_hyphens_case() {
        let secret = b32(b"12345678901234567890"); // GEZDGNBV...
        let messy = secret
            .to_lowercase()
            .chars()
            .collect::<Vec<_>>()
            .chunks(4)
            .map(|c| c.iter().collect::<String>())
            .collect::<Vec<_>>()
            .join(" - ");
        let a = totp_at(&secret, 59).unwrap();
        let b = totp_at(&messy, 59).unwrap();
        assert_eq!(a, b);
        assert_eq!(a.code, "287082"); // 6-digit tail of the RFC SHA1 vector
        assert_eq!(a.seconds_remaining, 1);
        assert_eq!(a.period, 30);
        assert_eq!(totp_at(&secret, 60).unwrap().seconds_remaining, 30);
    }

    #[test]
    fn otpauth_uri_parsing() {
        let p = parse(
            "otpauth://totp/Example%20Co:alice%40example.com?secret=JBSWY3DPEHPK3PXP&issuer=Example%20Co&period=60&digits=8",
        )
        .unwrap();
        assert_eq!(p.secret, b"Hello!\xde\xad\xbe\xef");
        assert_eq!(p.period, 60);
        assert_eq!(p.digits, 8);
        assert_eq!(p.algorithm, Algorithm::Sha1);
        let c = totp_at("OTPAUTH://TOTP/x?secret=jbswy3dpehpk3pxp", 0).unwrap();
        assert_eq!(c.code.len(), 6);
        assert!(parse("otpauth://hotp/x?secret=JBSWY3DPEHPK3PXP&counter=1").is_err());
        assert!(parse("otpauth://totp/x?issuer=nobody").is_err());
        assert!(parse("otpauth://totp/x?secret=JBSWY3DPEHPK3PXP&algorithm=MD5").is_err());
        assert!(parse("not base32 !!").is_err());
        assert!(parse("   ").is_err());
        assert!(format!("{p:?}").contains("redacted"));
    }
}
