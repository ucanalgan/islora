//! Whether a downloaded update really comes from the release key: SHA-256 and
//! ECDSA P-256 through Windows CNG. Everything checked here comes off the
//! network, so any doubt is a `false`.

use island_core::update::der_to_raw_signature;
use windows::Win32::Security::Cryptography::{
    BCRYPT_ECCPUBLIC_BLOB, BCRYPT_ECDSA_P256_ALG_HANDLE, BCRYPT_ECDSA_PUBLIC_P256_MAGIC,
    BCRYPT_FLAGS, BCRYPT_KEY_HANDLE, BCRYPT_SHA256_ALG_HANDLE, BCryptDestroyKey, BCryptHash,
    BCryptImportKeyPair, BCryptVerifySignature,
};

/// The public half of the release signing key, X then Y in hex.
/// `scripts/sign-update.ps1` reads this line to check what it signed.
pub const RELEASE_PUBLIC_KEY: &str = "1be9d3fa37be4234ce5854881a96b0656b7f06b341649febae160ee372e110fab54eb1e2401b6c699481a45e8ff73a897550f55327b1171a4c09ef7a0335477d";

pub fn sha256(bytes: &[u8]) -> Option<[u8; 32]> {
    // CNG counts the input in 32 bits.
    u32::try_from(bytes.len()).ok()?;
    let mut hash = [0; 32];
    // SAFETY: a pseudo-handle that is never closed, and slices that carry their
    // own lengths.
    let status = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, bytes, &mut hash) };
    status.is_ok().then_some(hash)
}

/// Whether `der_signature`, as `openssl dgst -sha256 -sign` writes it, is the
/// signature of `message` by the private half of `public_key`.
pub fn verify(public_key: &[u8; 64], message: &[u8], der_signature: &[u8]) -> bool {
    let Some(signature) = der_to_raw_signature(der_signature) else {
        return false;
    };
    let (Some(hash), Some(key)) = (sha256(message), PublicKey::import(public_key)) else {
        return false;
    };
    // SAFETY: the key is alive until `key` drops, and an ECDSA signature takes
    // no padding information.
    let status =
        unsafe { BCryptVerifySignature(key.0, None, &hash, &signature, BCRYPT_FLAGS::default()) };
    status.is_ok()
}

/// A CNG key handle, destroyed on drop.
struct PublicKey(BCRYPT_KEY_HANDLE);

impl PublicKey {
    /// Fails when the 64 bytes are not a point on P-256.
    fn import(xy: &[u8; 64]) -> Option<PublicKey> {
        // BCRYPT_ECCKEY_BLOB: the magic, the length of one coordinate, X, Y.
        let mut blob = [0; 72];
        blob[..4].copy_from_slice(&BCRYPT_ECDSA_PUBLIC_P256_MAGIC.to_le_bytes());
        blob[4..8].copy_from_slice(&32u32.to_le_bytes());
        blob[8..].copy_from_slice(xy);
        let mut handle = BCRYPT_KEY_HANDLE::default();
        // SAFETY: a pseudo-handle for the algorithm, a complete public blob and
        // a handle to write to.
        let status = unsafe {
            BCryptImportKeyPair(
                BCRYPT_ECDSA_P256_ALG_HANDLE,
                None,
                BCRYPT_ECCPUBLIC_BLOB,
                &mut handle,
                &blob,
                0,
            )
        };
        status.is_ok().then(|| PublicKey(handle))
    }
}

impl Drop for PublicKey {
    fn drop(&mut self) {
        // SAFETY: `import` made the handle and nothing else destroys it.
        let _ = unsafe { BCryptDestroyKey(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use island_core::update::parse_public_key;

    // Made once with `openssl` and a throwaway P-256 key that was then deleted.
    const KEY: &str = "ed37f4510c4cef3b58468878a2297cb070cb241448eb2e272b1d83917e305268\
                       c3fd88e807e7c73ba35a041840d931901f63babc2eccb0d6a984dfc3ecdf5c7d";
    const OTHER_KEY: &str = "ba8c1ed12c24fbdef05c8a67610dadd684961ce637d721e1bbf8a926cca5bab2\
                             601a79f0e2252b04a8721a0aea17f6f6b9466ef0ad5746d986095d1b5e8ff972";
    const MESSAGE: &[u8] = b"version=1.1.0\nsize=4599296\n\
                             sha256=00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff\n";
    const SIGNATURE: &str = "3045022020d44ee7950619447943ba3b241e372491fb2d53c03fd26e110b9e40407ff2f4\
                             022100fb6da52723c8bc05fdc45729a54b2cbc4e6490134c8f8239cb8478346483417a";

    fn bytes(hex: &str) -> Vec<u8> {
        (0..hex.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
            .collect()
    }

    fn key(hex: &str) -> [u8; 64] {
        parse_public_key(hex).unwrap()
    }

    #[test]
    fn a_good_signature_verifies() {
        assert!(verify(&key(KEY), MESSAGE, &bytes(SIGNATURE)));
    }

    #[test]
    fn a_changed_message_does_not_verify() {
        for at in [0, MESSAGE.len() - 1] {
            let mut message = MESSAGE.to_vec();
            message[at] ^= 1;
            assert!(!verify(&key(KEY), &message, &bytes(SIGNATURE)), "{at}");
        }
        assert!(!verify(&key(KEY), b"", &bytes(SIGNATURE)));
    }

    #[test]
    fn a_changed_signature_does_not_verify() {
        let good = bytes(SIGNATURE);
        // Every byte: the DER framing as well as r and s.
        for at in 0..good.len() {
            let mut signature = good.clone();
            signature[at] ^= 1;
            assert!(!verify(&key(KEY), MESSAGE, &signature), "{at}");
        }
        assert!(!verify(&key(KEY), MESSAGE, &[]));
    }

    #[test]
    fn another_key_does_not_verify() {
        assert!(!verify(&key(OTHER_KEY), MESSAGE, &bytes(SIGNATURE)));
        // The placeholder until a release key exists.
        assert!(!verify(&[0; 64], MESSAGE, &bytes(SIGNATURE)));
    }

    #[test]
    fn the_built_in_key_is_well_formed() {
        assert!(parse_public_key(RELEASE_PUBLIC_KEY).is_some());
    }

    #[test]
    fn sha256_matches_the_published_examples() {
        assert_eq!(
            sha256(b"abc").unwrap().to_vec(),
            bytes("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
        );
        assert_eq!(
            sha256(b"").unwrap().to_vec(),
            bytes("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855")
        );
    }
}
