//! The rules of the one-click update: which version is newer, what the release's
//! manifest says, the formats of the signature and public key, and when to look
//! again. Downloading, verifying and replacing the exe is the app's job.
//! The manifest and the signature come off the network, so reading them never
//! panics.

use std::fmt;
use std::str::FromStr;

/// The largest exe a manifest may announce.
pub const MAX_EXE_BYTES: u64 = 50 * 1024 * 1024;

const CHECK_EVERY_SECONDS: u64 = 24 * 60 * 60;

/// A release number. The field order makes the derived ordering numeric.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl Version {
    /// Reads `1.2.3`: exactly three parts of digits, with nothing around them.
    pub fn parse(text: &str) -> Option<Version> {
        let mut parts = text.split('.');
        let version = Version {
            major: number(parts.next()?)?,
            minor: number(parts.next()?)?,
            patch: number(parts.next()?)?,
        };
        parts.next().is_none().then_some(version)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// What a release says about its exe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub version: Version,
    pub size: u64,
    pub sha256: [u8; 32],
}

/// Where the update stands, as the settings show it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateStatus {
    Idle,
    Checking,
    UpToDate,
    Available(Version),
    Downloading(Version),
    Failed,
    /// A newer version exists, but the exe's folder cannot be written to.
    NotWritable(Version),
}

/// Reads `update.txt`: the keys `version`, `size` and `sha256`, each once, one
/// per line, and nothing else.
pub fn parse_manifest(text: &str) -> Option<Manifest> {
    let (mut version, mut size, mut sha256) = (None, None, None);
    for line in text.lines() {
        let (key, value) = line.split_once('=')?;
        let repeated = match key {
            "version" => version.replace(Version::parse(value)?).is_some(),
            "size" => size.replace(number::<u64>(value)?).is_some(),
            "sha256" => sha256.replace(hex_bytes::<32>(value)?).is_some(),
            _ => return None,
        };
        if repeated {
            return None;
        }
    }
    Some(Manifest {
        version: version?,
        size: size.filter(|size| (1..=MAX_EXE_BYTES).contains(size))?,
        sha256: sha256?,
    })
}

/// Turns the DER signature `openssl` writes for a P-256 key into the 64 bytes
/// Windows verifies: r then s, each 32 bytes, big endian.
pub fn der_to_raw_signature(der: &[u8]) -> Option<[u8; 64]> {
    // A SEQUENCE of two INTEGERs. At this size every length fits in one byte.
    let [0x30, length, body @ ..] = der else {
        return None;
    };
    if usize::from(*length) != body.len() {
        return None;
    }
    let (r, rest) = der_integer(body)?;
    let (s, rest) = der_integer(rest)?;
    if !rest.is_empty() {
        return None;
    }
    let mut raw = [0; 64];
    raw[..32].copy_from_slice(&r);
    raw[32..].copy_from_slice(&s);
    Some(raw)
}

/// Reads the public key built into the app: X then Y as 128 hex characters.
pub fn parse_public_key(hex: &str) -> Option<[u8; 64]> {
    hex_bytes(hex)
}

/// Whether the daily look for a new version is due. A last check in the future
/// means the clock moved back, so it does not count.
pub fn check_due(now_unix: u64, last_unix: Option<u64>) -> bool {
    last_unix.is_none_or(|last| {
        now_unix
            .checked_sub(last)
            .is_none_or(|since| since >= CHECK_EVERY_SECONDS)
    })
}

/// A number written in digits only; `str::parse` alone would also take `+1`.
fn number<T: FromStr>(text: &str) -> Option<T> {
    if !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// Exactly `N` bytes written as `2 * N` hex characters.
fn hex_bytes<const N: usize>(text: &str) -> Option<[u8; N]> {
    let text = text.as_bytes();
    if text.len() != 2 * N {
        return None;
    }
    let mut out = [0; N];
    for (byte, &[high, low]) in out.iter_mut().zip(text.as_chunks::<2>().0) {
        let high = char::from(high).to_digit(16)?;
        let low = char::from(low).to_digit(16)?;
        *byte = (high * 16 + low) as u8;
    }
    Some(out)
}

/// Takes one DER INTEGER off the front: its value padded to 32 bytes, and what
/// follows it. Negative, oversized and non-minimal encodings are refused.
fn der_integer(input: &[u8]) -> Option<([u8; 32], &[u8])> {
    let [0x02, length, rest @ ..] = input else {
        return None;
    };
    let (value, rest) = rest.split_at_checked(usize::from(*length))?;
    let magnitude = match value {
        [] => return None,
        [first, ..] if *first >= 0x80 => return None,
        // A leading zero is only there to keep a set top bit from reading as a sign.
        [0, next, ..] if *next < 0x80 => return None,
        [0, tail @ ..] => tail,
        _ => value,
    };
    let mut out = [0; 32];
    let start = out.len().checked_sub(magnitude.len())?;
    out[start..].copy_from_slice(magnitude);
    Some((out, rest))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HASH: &str = "00112233445566778899aabbccddeeff00112233445566778899AABBCCDDEEFF";
    const HASH_BYTES: [u8; 32] = [
        0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee,
        0xff, 0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd,
        0xee, 0xff,
    ];

    /// Made by `openssl dgst -sha256 -sign` with a throwaway P-256 key: r needs
    /// a leading 0x00 (33 bytes) and s is short (31 bytes).
    const DER: &str = "3044022100f8e1effe8968287fa89737634f4602814771530367985e1539e2008e5c67bb43\
                       021f6fb316843c20994dba09a0d044b4dd5e32c8002de70e15bc6ead6bb1a38827";
    const RAW: &str = "f8e1effe8968287fa89737634f4602814771530367985e1539e2008e5c67bb43\
                       006fb316843c20994dba09a0d044b4dd5e32c8002de70e15bc6ead6bb1a38827";

    fn bytes(hex: &str) -> Vec<u8> {
        (0..hex.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
            .collect()
    }

    fn manifest(version: &str, size: &str, sha256: &str) -> String {
        format!("version={version}\nsize={size}\nsha256={sha256}\n")
    }

    /// A DER SEQUENCE of two INTEGERs with the given contents.
    fn der(r: &[u8], s: &[u8]) -> Vec<u8> {
        let mut out = vec![0x30, (r.len() + s.len() + 4) as u8];
        for part in [r, s] {
            out.extend([0x02, part.len() as u8]);
            out.extend(part);
        }
        out
    }

    #[test]
    fn versions_compare_by_number() {
        assert_eq!(
            Version::parse("1.10.0"),
            Some(Version {
                major: 1,
                minor: 10,
                patch: 0
            })
        );
        assert!(Version::parse("1.10.0") > Version::parse("1.9.9"));
        assert!(Version::parse("2.0.0") > Version::parse("1.99.99"));
        assert!(Version::parse("1.0.10") > Version::parse("1.0.9"));
        assert_eq!(Version::parse("1.2.3").unwrap().to_string(), "1.2.3");
    }

    #[test]
    fn versions_are_three_runs_of_digits() {
        for bad in [
            "1.1",
            "v1.1.0",
            "1.1.0-beta",
            "",
            "1.1.0.1",
            "+1.1.0",
            "1.+1.0",
            " 1.1.0",
            "1.1.0 ",
            "1..0",
            "1.1.",
            "-1.1.0",
            "1.1.4294967296",
            "\u{661}.1.0",
        ] {
            assert_eq!(Version::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn manifest_reads_with_either_line_ending() {
        let expected = Some(Manifest {
            version: Version::parse("1.1.0").unwrap(),
            size: 4_599_296,
            sha256: HASH_BYTES,
        });
        let text = manifest("1.1.0", "4599296", HASH);
        assert_eq!(parse_manifest(&text), expected);
        assert_eq!(parse_manifest(&text.replace('\n', "\r\n")), expected);
        assert_eq!(parse_manifest(text.trim_end()), expected);
    }

    #[test]
    fn manifest_allows_the_largest_exe_and_no_larger() {
        let largest = manifest("1.1.0", &MAX_EXE_BYTES.to_string(), HASH);
        assert_eq!(parse_manifest(&largest).unwrap().size, MAX_EXE_BYTES);
        let larger = manifest("1.1.0", &(MAX_EXE_BYTES + 1).to_string(), HASH);
        assert_eq!(parse_manifest(&larger), None);
    }

    #[test]
    fn manifest_refuses_anything_else() {
        let good = manifest("1.1.0", "10", HASH);
        let non_ascii = "\u{e9}".repeat(32);
        let bad = [
            String::new(),
            "<!DOCTYPE html>".to_string(),
            format!("size=10\nsha256={HASH}\n"),
            format!("version=1.1.0\nsha256={HASH}\n"),
            "version=1.1.0\nsize=10\n".to_string(),
            format!("{good}size=10\n"),
            format!("version=1.1.0\nversion=1.1.0\nsha256={HASH}\n"),
            format!("{good}url=https://example.com\n"),
            format!("{good}\n"),
            format!("{good}junk\n"),
            manifest("1.1", "10", HASH),
            manifest("1.1.0", "0", HASH),
            manifest("1.1.0", "", HASH),
            manifest("1.1.0", "+10", HASH),
            manifest("1.1.0", " 10", HASH),
            manifest("1.1.0", "99999999999999999999", HASH),
            manifest("1.1.0", "10", &HASH[1..]),
            manifest("1.1.0", "10", &format!("{HASH}0")),
            manifest("1.1.0", "10", &format!("+f{}", &HASH[2..])),
            manifest("1.1.0", "10", &format!("g{}", &HASH[1..])),
            manifest("1.1.0", "10", &non_ascii),
        ];
        for text in bad {
            assert_eq!(parse_manifest(&text), None, "{text:?}");
        }
    }

    #[test]
    fn signature_becomes_r_then_s_at_full_width() {
        assert_eq!(
            der_to_raw_signature(&bytes(DER)).unwrap().to_vec(),
            bytes(RAW)
        );
    }

    #[test]
    fn signature_refuses_truncated_and_trailing_bytes() {
        let good = bytes(DER);
        for length in 0..good.len() {
            assert_eq!(der_to_raw_signature(&good[..length]), None, "{length}");
        }
        let mut trailing = good.clone();
        trailing.push(0);
        assert_eq!(der_to_raw_signature(&trailing), None);
        // Extra bytes counted into the sequence are no better.
        trailing[1] += 1;
        assert_eq!(der_to_raw_signature(&trailing), None);
    }

    #[test]
    fn signature_refuses_malformed_integers() {
        assert!(der_to_raw_signature(&der(&[1], &[1])).is_some());
        let mut wide = [0xff; 34];
        wide[0] = 0;
        for (name, part) in [
            ("empty", &[][..]),
            ("negative", &[0x80][..]),
            ("needless zero", &[0x00, 0x01][..]),
            ("33 bytes", &[0x01; 33][..]),
            ("34 bytes", &wide[..]),
        ] {
            assert_eq!(der_to_raw_signature(&der(part, &[1])), None, "r {name}");
            assert_eq!(der_to_raw_signature(&der(&[1], part)), None, "s {name}");
        }
        // Wrong tags and lengths that point past the end.
        for bad in [
            &[0x31, 0x06, 0x02, 0x01, 0x01, 0x02, 0x01, 0x01][..],
            &[0x30, 0x06, 0x03, 0x01, 0x01, 0x02, 0x01, 0x01][..],
            &[0x30, 0x06, 0x02, 0x7f, 0x01, 0x02, 0x01, 0x01][..],
            &[0x30, 0x06, 0x02, 0xff, 0x01, 0x02, 0x01, 0x01][..],
            &[0x30, 0x81, 0x06, 0x02, 0x01, 0x01, 0x02, 0x01, 0x01][..],
        ] {
            assert_eq!(der_to_raw_signature(bad), None, "{bad:02x?}");
        }
    }

    #[test]
    fn public_key_is_128_hex_characters() {
        let hex = format!("{HASH}{HASH}");
        let key = parse_public_key(&hex).unwrap();
        assert_eq!(key[..32], HASH_BYTES);
        assert_eq!(key[32..], HASH_BYTES);
        for bad in [
            String::new(),
            hex[1..].to_string(),
            format!("{hex}0"),
            format!("{hex}00"),
            format!("+f{}", &hex[2..]),
            "\u{e9}".repeat(64),
        ] {
            assert_eq!(parse_public_key(&bad), None, "{bad:?}");
        }
    }

    #[test]
    fn a_check_is_due_once_a_day() {
        assert!(check_due(100, None));
        assert!(!check_due(100, Some(100)));
        assert!(!check_due(86_399 + 100, Some(100)));
        assert!(check_due(86_400 + 100, Some(100)));
        // The clock moved back.
        assert!(check_due(50, Some(100)));
        assert!(check_due(0, Some(u64::MAX)));
    }
}
