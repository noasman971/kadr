//! The link's key: a secret the app proves it knows (decision record 0071).
//!
//! The app creates the key file once, in the user's own data folder
//! ([`crate::endpoint::link_key_file`]), where other users cannot read it.
//! `kadr-mcp` sends a random challenge and the app answers with the challenge
//! signed with the key (HMAC-SHA-256): a program that took the app's pipe name
//! cannot answer, so `kadr-mcp` sends it nothing.

use std::fs;
use std::io::{self, Write};
use std::path::Path;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use sha2::{Digest, Sha256};

/// Length of the key, of a challenge and of a proof, in bytes.
pub const SECRET_LENGTH: usize = 32;

/// What a proof signs besides the challenge, so that a proof is never valid
/// for another use of the same key.
const PROOF_CONTEXT: &[u8] = b"kadr-app-link: the Kadr app proves itself\n";

/// SHA-256's block length, in bytes (HMAC pads the key to it).
const SHA256_BLOCK_LENGTH: usize = 64;

/// The secret the app proves it knows. Never printed.
#[derive(Clone, PartialEq, Eq)]
pub struct LinkKey([u8; SECRET_LENGTH]);

impl std::fmt::Debug for LinkKey {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("LinkKey(hidden)")
    }
}

impl LinkKey {
    /// Reads the key in `path`.
    ///
    /// # Errors
    ///
    /// [`io::ErrorKind::NotFound`] when there is no key file (the app never
    /// ran), [`io::ErrorKind::InvalidData`] when it holds no key, and on Unix
    /// [`io::ErrorKind::PermissionDenied`] when other users may read it.
    pub fn read_from(path: &Path) -> io::Result<Self> {
        let text = fs::read_to_string(path)?;
        refuse_a_file_others_can_read(path)?;
        let bytes = BASE64
            .decode(text.trim())
            .ok()
            .and_then(|bytes| <[u8; SECRET_LENGTH]>::try_from(bytes).ok())
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "the file holds no link key")
            })?;
        Ok(Self(bytes))
    }

    /// Reads the key in `path`, or writes a new one there when there is none
    /// or it cannot be used (damaged, or readable by other users). The app does
    /// it when it starts listening.
    ///
    /// # Errors
    ///
    /// When the file can be neither read nor written.
    pub fn read_or_create(path: &Path) -> io::Result<Self> {
        match Self::read_from(path) {
            Ok(key) => Ok(key),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound
                        | io::ErrorKind::InvalidData
                        | io::ErrorKind::PermissionDenied
                ) =>
            {
                Self::create_at(path)
            }
            Err(error) => Err(error),
        }
    }

    /// Writes a new random key to `path`, replacing any other at once (a
    /// reader sees the old key or the new one, never half of one).
    fn create_at(path: &Path) -> io::Result<Self> {
        let key = Self(random_secret()?);
        let folder = path.parent().ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "the key file has no folder")
        })?;
        fs::create_dir_all(folder)?;
        let mut temporary_name = path.file_name().unwrap_or_default().to_os_string();
        temporary_name.push(format!(".{}.new", std::process::id()));
        let temporary = folder.join(temporary_name);
        let written = write_private_file(&temporary, BASE64.encode(key.0).as_bytes())
            .and_then(|()| fs::rename(&temporary, path));
        if written.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        written.map(|()| key)
    }

    /// The proof for `challenge`: the challenge signed with the key.
    pub fn proof_for(&self, challenge: &[u8]) -> [u8; SECRET_LENGTH] {
        hmac_sha256(&self.0, &[PROOF_CONTEXT, challenge])
    }

    /// Whether `proof` is the proof for `challenge`, compared in a time that
    /// does not depend on where they differ.
    pub fn accepts_proof(&self, challenge: &[u8], proof: &[u8]) -> bool {
        let expected = self.proof_for(challenge);
        proof.len() == expected.len()
            && expected
                .iter()
                .zip(proof)
                .fold(0_u8, |difference, (left, right)| {
                    difference | (left ^ right)
                })
                == 0
    }
}

/// A new random challenge (or key), from the operating system's generator.
///
/// # Errors
///
/// When the operating system gives no random bytes.
pub fn random_secret() -> io::Result<[u8; SECRET_LENGTH]> {
    let mut secret = [0_u8; SECRET_LENGTH];
    getrandom::fill(&mut secret)
        .map_err(|error| io::Error::other(format!("no random bytes: {error}")))?;
    Ok(secret)
}

/// Writes a new file that only the current user may read where the system
/// allows it: mode `0600` on Unix; on Windows, the file takes the access of
/// the user's own data folder, which other users cannot open.
fn write_private_file(path: &Path, contents: &[u8]) -> io::Result<()> {
    // A file left by an attempt that crashed.
    let _ = fs::remove_file(path);
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(contents)?;
    file.sync_all()
}

/// On Unix, refuses a key file that other users may read: they could prove
/// themselves with it.
#[cfg(unix)]
fn refuse_a_file_others_can_read(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    const OTHERS_PERMISSIONS: u32 = 0o077;
    if fs::metadata(path)?.permissions().mode() & OTHERS_PERMISSIONS != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "other users may read the link key file",
        ));
    }
    Ok(())
}

/// On Windows, the user's data folder already keeps other users out.
#[cfg(not(unix))]
fn refuse_a_file_others_can_read(_path: &Path) -> io::Result<()> {
    Ok(())
}

/// HMAC-SHA-256 (RFC 2104) of the concatenated `message_parts` with `key`.
fn hmac_sha256(key: &[u8], message_parts: &[&[u8]]) -> [u8; SECRET_LENGTH] {
    let mut padded_key = [0_u8; SHA256_BLOCK_LENGTH];
    if key.len() > SHA256_BLOCK_LENGTH {
        padded_key[..SECRET_LENGTH].copy_from_slice(&Sha256::digest(key));
    } else {
        padded_key[..key.len()].copy_from_slice(key);
    }
    let mut inner = Sha256::new();
    inner.update(padded_key.map(|byte| byte ^ 0x36));
    for part in message_parts {
        inner.update(part);
    }
    let mut outer = Sha256::new();
    outer.update(padded_key.map(|byte| byte ^ 0x5c));
    outer.update(inner.finalize());
    let mut signature = [0_u8; SECRET_LENGTH];
    signature.copy_from_slice(&outer.finalize());
    signature
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    #[test]
    fn the_signature_is_hmac_sha256() {
        // RFC 4231, test cases 1, 2 and 6 (a key longer than a block).
        assert_eq!(
            hex(&hmac_sha256(&[0x0b; 20], &[b"Hi There"])),
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        );
        assert_eq!(
            hex(&hmac_sha256(
                b"Jefe",
                &[b"what do ya want ", b"for nothing?"]
            )),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        assert_eq!(
            hex(&hmac_sha256(
                &[0xaa; 131],
                &[b"Test Using Larger Than Block-Size Key - Hash Key First"]
            )),
            "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54"
        );
    }

    #[test]
    fn only_the_key_gives_the_proof() {
        let key = LinkKey(random_secret().unwrap());
        let other_key = LinkKey(random_secret().unwrap());
        let challenge = random_secret().unwrap();
        let proof = key.proof_for(&challenge);
        assert!(key.accepts_proof(&challenge, &proof));
        assert!(!other_key.accepts_proof(&challenge, &proof));
        assert!(!key.accepts_proof(&random_secret().unwrap(), &proof));
        assert!(!key.accepts_proof(&challenge, &proof[..SECRET_LENGTH - 1]));
        assert_eq!(format!("{key:?}"), "LinkKey(hidden)");
    }

    #[test]
    fn the_app_creates_the_key_once_and_replaces_a_damaged_one() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder
            .path()
            .join("org.kadr.desktop")
            .join("claude-link.key");
        assert_eq!(
            LinkKey::read_from(&path).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );

        let created = LinkKey::read_or_create(&path).unwrap();
        assert_eq!(LinkKey::read_from(&path).unwrap(), created);
        assert_eq!(LinkKey::read_or_create(&path).unwrap(), created);
        // Only the key file is left in the folder.
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);

        fs::write(&path, "not a key").unwrap();
        assert_eq!(
            LinkKey::read_from(&path).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        let replaced = LinkKey::read_or_create(&path).unwrap();
        assert_ne!(replaced, created);
        assert_eq!(LinkKey::read_from(&path).unwrap(), replaced);
    }

    #[cfg(unix)]
    #[test]
    fn the_key_file_is_for_the_user_only() {
        use std::os::unix::fs::PermissionsExt;

        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("claude-link.key");
        let created = LinkKey::read_or_create(&path).unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);

        // A key others may read is not used, and the app makes a new one.
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(
            LinkKey::read_from(&path).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        assert_ne!(LinkKey::read_or_create(&path).unwrap(), created);
        let mode = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
