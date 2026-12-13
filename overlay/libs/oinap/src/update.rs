//! Self-update of the admin client from a manifest signed by Oinap.
//!
//! The station is updated by the Oinap agent; the admin client updates itself (R9), so that an
//! update works with only a browser. The flow, every step failing closed:
//!
//! 1. the release endpoint answers `{payload, sig, keyId}` (or 204: nothing newer);
//! 2. [`parse_admin_manifest`] verifies the signature over `"oinap-remote_release-v1\n" + payload`
//!    with a key pinned in this build ([`TrustedKeys::pinned`]) **before** it parses a byte of the
//!    payload, then checks flavor, channel and that the version is newer than the running one
//!    (no downgrade);
//! 3. the installer is downloaded to a `.part` file and renamed only when [`check_file`] finds the
//!    signed size and SHA-256;
//! 4. [`may_install`] repeats the version check and the hash check right before `msiexec`.
//!
//! Anything else (bad signature, unknown key, wrong purpose, wrong flavor or channel, same or older
//! version, malformed text, wrong size or hash) is an error, the log gets the reason and the user
//! sees nothing. Public keys come from `branding/trusted-keys.json` at build time; the `test` key
//! is only trusted by test builds ([`crate::trusted_keys`]).

use ed25519_dalek::{Signature, VerifyingKey};
use sha2::{Digest, Sha256};
use std::{fmt, fs::File, io::Read, path::Path};

/// Purpose of the release manifests in the signed bytes (`oinap-<purpose>-v1\n<payload>`).
pub const PURPOSE_RELEASE: &str = "remote_release";
/// The admin client's flavor in the manifest.
pub const FLAVOR_ADMIN: &str = "admin";
/// Largest signed payload read; anything longer is refused before it is verified.
pub const MAX_PAYLOAD_BYTES: usize = 16 * 1024;
/// Largest installer accepted (the signed size must not exceed it).
pub const MAX_MSI_BYTES: u64 = 512 * 1024 * 1024;
/// How often the check runs, in seconds (at start and then every 6 hours).
pub const CHECK_INTERVAL_SECS: u64 = 6 * 60 * 60;
/// The channel used when the local option `oinap-channel` is empty.
pub const DEFAULT_CHANNEL: &str = "stable";

/// The version of this build, `X.Y.Z-oinap.N`: `OINAP_VERSION` at build time (the same value the
/// release pipeline gives Flutter as `--dart-define=OINAP_VERSION`), else the first release.
pub const RUNNING_VERSION: &str = match option_env!("OINAP_VERSION") {
    Some(version) => version,
    None => "1.5.5-oinap.1",
};

/// The version the About window reports as just installed: the one the updater wrote before it ran
/// the installer (`marker`), if it is the version running now.
pub fn installed_note(marker: &str, running: &str) -> Option<String> {
    let marker = marker.trim();
    (parse_version(marker).is_some() && marker == running).then(|| marker.to_owned())
}

/// Why an update was refused. The message goes to the log, never to the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateError {
    /// The signature does not verify (also: unknown key, wrong purpose, bad encoding).
    BadSignature,
    /// The signed payload is longer than [`MAX_PAYLOAD_BYTES`].
    TooLarge,
    /// The manifest is for another flavor.
    WrongFlavor,
    /// The manifest is for another channel than the one asked for.
    WrongChannel,
    /// The version is not newer than the running one (also: a downgrade, or an unreadable version).
    NotNewer,
    /// The payload is not a manifest this client understands.
    Malformed,
    /// The installer file has not the signed size.
    SizeMismatch,
    /// The installer file has not the signed SHA-256.
    HashMismatch,
    /// The installer file cannot be read.
    Unreadable,
}

impl fmt::Display for UpdateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            UpdateError::BadSignature => "manifest signature does not verify",
            UpdateError::TooLarge => "manifest is too large",
            UpdateError::WrongFlavor => "manifest is for another flavor",
            UpdateError::WrongChannel => "manifest is for another channel",
            UpdateError::NotNewer => "manifest version is not newer than the running one",
            UpdateError::Malformed => "manifest is malformed",
            UpdateError::SizeMismatch => "installer size differs from the signed size",
            UpdateError::HashMismatch => "installer hash differs from the signed hash",
            UpdateError::Unreadable => "installer cannot be read",
        })
    }
}

/// The public keys a signature may come from: `keyId` to base64url key.
#[derive(Debug, Clone)]
pub struct TrustedKeys {
    keys: Vec<(String, String)>,
}

impl TrustedKeys {
    /// The keys pinned in this build (`branding/trusted-keys.json`): the production keys, and the
    /// `test` key only in test builds.
    pub fn pinned() -> Self {
        let mut keys: Vec<(String, String)> = crate::trusted_keys::PRODUCTION
            .iter()
            .map(|(id, key)| ((*id).to_owned(), (*key).to_owned()))
            .collect();
        if let Some(key) = crate::trusted_keys::public_key("test") {
            keys.push(("test".to_owned(), key.to_owned()));
        }
        TrustedKeys { keys }
    }

    /// An explicit set (tests).
    pub fn new(pairs: &[(&str, &str)]) -> Self {
        TrustedKeys {
            keys: pairs
                .iter()
                .map(|(id, key)| ((*id).to_owned(), (*key).to_owned()))
                .collect(),
        }
    }

    fn get(&self, key_id: &str) -> Option<&str> {
        self.keys
            .iter()
            .find(|(id, _)| id == key_id)
            .map(|(_, key)| key.as_str())
    }
}

/// What the release endpoint answers with 200: the payload as signed (a JSON text), the signature
/// and the id of the signing key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedPayload {
    pub payload: String,
    pub sig: String,
    pub key_id: String,
}

impl SignedPayload {
    /// Reads `{"payload":"...","sig":"...","keyId":"..."}`. Nothing in `payload` is parsed.
    pub fn from_response(body: &str) -> Result<SignedPayload, UpdateError> {
        if body.len() > MAX_PAYLOAD_BYTES * 2 {
            return Err(UpdateError::TooLarge);
        }
        let value: serde_json::Value =
            serde_json::from_str(body).map_err(|_| UpdateError::Malformed)?;
        let text = |key: &str| value.get(key).and_then(serde_json::Value::as_str);
        match (text("payload"), text("sig"), text("keyId")) {
            (Some(payload), Some(sig), Some(key_id)) => Ok(SignedPayload {
                payload: payload.to_owned(),
                sig: sig.to_owned(),
                key_id: key_id.to_owned(),
            }),
            _ => Err(UpdateError::Malformed),
        }
    }
}

/// Strict unpadded base64url: only `A-Z a-z 0-9 - _`, no padding, no whitespace, and the unused
/// bits of the last character are zero (one text has one decoding).
fn base64url_decode(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    if bytes.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(bytes.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for &c in bytes {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'-' => 62,
            b'_' => 63,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    (acc == 0).then_some(out)
}

/// Whether `sig_b64url` is the Ed25519 signature of `"oinap-" + purpose + "-v1\n" + payload` by
/// the key `key_id`, which must be one of `keys`. Every failure (unknown key, a key or signature
/// that does not decode, a weak or non-canonical key or signature, a wrong purpose, a changed
/// byte) is `false`.
pub fn verify_signed(
    payload: &str,
    sig_b64url: &str,
    key_id: &str,
    purpose: &str,
    keys: &TrustedKeys,
) -> bool {
    if payload.len() > MAX_PAYLOAD_BYTES {
        return false;
    }
    let Some(key) = keys
        .get(key_id)
        .and_then(base64url_decode)
        .and_then(|k| <[u8; 32]>::try_from(k).ok())
        .and_then(|k| VerifyingKey::from_bytes(&k).ok())
    else {
        return false;
    };
    let Some(sig) = base64url_decode(sig_b64url)
        .and_then(|s| <[u8; 64]>::try_from(s).ok())
        .map(|s| Signature::from_bytes(&s))
    else {
        return false;
    };
    let message = format!("oinap-{purpose}-v1\n{payload}");
    key.verify_strict(message.as_bytes(), &sig).is_ok()
}

/// `MAJOR.MINOR.PATCH` with an optional `-oinap.N` pre-release.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Version {
    core: (u64, u64, u64),
    /// `None` (a plain release) is newer than any `oinap.N` of the same core.
    pre: Option<u64>,
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        let rank = |v: &Version| v.pre.unwrap_or(u64::MAX);
        (self.core, rank(self)).cmp(&(other.core, rank(other)))
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

fn number(text: &str) -> Option<u64> {
    let ok = !text.is_empty()
        && text.len() <= 9
        && text.bytes().all(|b| b.is_ascii_digit())
        && (text == "0" || !text.starts_with('0'));
    ok.then(|| text.parse().ok()).flatten()
}

fn parse_version(text: &str) -> Option<Version> {
    let (core, pre) = match text.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (text, None),
    };
    let mut parts = core.split('.');
    let core = (
        number(parts.next()?)?,
        number(parts.next()?)?,
        number(parts.next()?)?,
    );
    if parts.next().is_some() {
        return None;
    }
    let pre = match pre {
        Some(pre) => Some(number(pre.strip_prefix("oinap.")?)?),
        None => None,
    };
    Some(Version { core, pre })
}

/// Whether `candidate` is strictly newer than `current`: `1.5.5-oinap.2` over `1.5.5-oinap.1`,
/// `1.5.6-oinap.1` over `1.5.5-oinap.9`. A version that is not `X.Y.Z[-oinap.N]` is never newer,
/// and nothing is newer than an unreadable current version.
pub fn is_newer(candidate: &str, current: &str) -> bool {
    match (parse_version(candidate), parse_version(current)) {
        (Some(candidate), Some(current)) => candidate > current,
        _ => false,
    }
}

/// The installer named by a manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MsiInfo {
    /// Lowercase hex SHA-256.
    pub sha256: String,
    pub size: u64,
}

/// Release notes in the three languages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notes {
    pub ru: String,
    pub kk: String,
    pub en: String,
}

/// A verified manifest of the admin client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminManifest {
    pub v: u32,
    pub flavor: String,
    pub version: String,
    pub channel: String,
    pub created_at: String,
    pub upstream: String,
    pub msi: MsiInfo,
    pub notes: Notes,
}

fn plain(text: &str, max: usize, allowed: impl Fn(u8) -> bool) -> Option<String> {
    (!text.is_empty() && text.len() <= max && text.bytes().all(allowed)).then(|| text.to_owned())
}

/// A channel name: `stable`, `beta`, ...
pub fn channel_acceptable(channel: &str) -> bool {
    plain(channel, 16, |b| {
        b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'
    })
    .is_some()
}

/// Verifies `signed` and only then reads it: the signature first, then `v == 1`, the flavor
/// `admin`, a version newer than `current`, and a well-formed installer description.
/// [`UpdateError::BadSignature`] for anything the signature does not cover, so a forged manifest
/// never reaches the parser.
pub fn parse_admin_manifest(
    signed: &SignedPayload,
    keys: &TrustedKeys,
    current: &str,
) -> Result<AdminManifest, UpdateError> {
    if signed.payload.len() > MAX_PAYLOAD_BYTES {
        return Err(UpdateError::TooLarge);
    }
    if !verify_signed(
        &signed.payload,
        &signed.sig,
        &signed.key_id,
        PURPOSE_RELEASE,
        keys,
    ) {
        return Err(UpdateError::BadSignature);
    }
    let value: serde_json::Value =
        serde_json::from_str(&signed.payload).map_err(|_| UpdateError::Malformed)?;
    if value.get("v").and_then(serde_json::Value::as_u64) != Some(1) {
        return Err(UpdateError::Malformed);
    }
    let text = |v: &serde_json::Value, key: &str| {
        v.get(key)
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned)
    };
    let flavor = text(&value, "flavor").ok_or(UpdateError::Malformed)?;
    if flavor != FLAVOR_ADMIN {
        return Err(UpdateError::WrongFlavor);
    }
    let version = text(&value, "version").ok_or(UpdateError::Malformed)?;
    // Our releases are always `X.Y.Z-oinap.N`.
    if !parse_version(&version).is_some_and(|v| v.pre.is_some()) {
        return Err(UpdateError::Malformed);
    }
    let channel = text(&value, "channel")
        .filter(|c| channel_acceptable(c))
        .ok_or(UpdateError::Malformed)?;
    let created_at = text(&value, "createdAt")
        .filter(|t| !t.is_empty() && t.len() <= 40)
        .ok_or(UpdateError::Malformed)?;
    let upstream = text(&value, "upstream")
        .and_then(|u| plain(&u, 16, |b| b.is_ascii_digit() || b == b'.'))
        .ok_or(UpdateError::Malformed)?;
    let msi = value.get("msi").ok_or(UpdateError::Malformed)?;
    let sha256 = text(msi, "sha256")
        .filter(|h| h.len() == 64 && h.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
        .ok_or(UpdateError::Malformed)?;
    let size = msi
        .get("size")
        .and_then(serde_json::Value::as_u64)
        .filter(|s| (1..=MAX_MSI_BYTES).contains(s))
        .ok_or(UpdateError::Malformed)?;
    let notes = value.get("notes").ok_or(UpdateError::Malformed)?;
    let note = |lang: &str| {
        text(notes, lang)
            .filter(|n| !n.is_empty() && n.len() <= 2048)
            .ok_or(UpdateError::Malformed)
    };
    let notes = Notes {
        ru: note("ru")?,
        kk: note("kk")?,
        en: note("en")?,
    };
    // After the shape: an unreadable current version is never an update target either.
    if !is_newer(&version, current) {
        return Err(UpdateError::NotNewer);
    }
    Ok(AdminManifest {
        v: 1,
        flavor,
        version,
        channel,
        created_at,
        upstream,
        msi: MsiInfo { sha256, size },
        notes,
    })
}

/// The manifest must be for the channel this client follows (a signed manifest of another channel
/// must not be replayed into this one).
pub fn check_channel(manifest: &AdminManifest, wanted: &str) -> Result<(), UpdateError> {
    if manifest.channel == wanted {
        Ok(())
    } else {
        Err(UpdateError::WrongChannel)
    }
}

/// `OinapRemote-<version>.msi`: the version was checked to be `X.Y.Z-oinap.N`, so the name cannot
/// leave the directory.
pub fn msi_file_name(manifest: &AdminManifest) -> String {
    format!("OinapRemote-{}.msi", manifest.version)
}

/// `GET {api_base}/v1/remote/release?flavor=admin&channel=<c>&current=<v>`. `None` when the channel
/// or the running version is not acceptable.
pub fn release_url(api_base: &str, channel: &str, current: &str) -> Option<String> {
    if !channel_acceptable(channel) || parse_version(current).is_none() {
        return None;
    }
    Some(format!(
        "{}/v1/remote/release?flavor={FLAVOR_ADMIN}&channel={channel}&current={current}",
        api_base.trim_end_matches('/')
    ))
}

/// `GET {api_base}/v1/remote/files/<sha256>`; `None` unless `sha256` is 64 lowercase hex digits.
pub fn file_url(api_base: &str, sha256: &str) -> Option<String> {
    let ok = sha256.len() == 64
        && sha256
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    ok.then(|| {
        format!(
            "{}/v1/remote/files/{sha256}",
            api_base.trim_end_matches('/')
        )
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Checks the file against the signed size and SHA-256. The size is compared first and the file is
/// read no further than that size.
pub fn check_file(path: &Path, msi: &MsiInfo) -> Result<(), UpdateError> {
    let file = File::open(path).map_err(|_| UpdateError::Unreadable)?;
    let meta = file.metadata().map_err(|_| UpdateError::Unreadable)?;
    if !meta.is_file() {
        return Err(UpdateError::Unreadable);
    }
    if meta.len() != msi.size {
        return Err(UpdateError::SizeMismatch);
    }
    let mut hasher = Sha256::new();
    let mut limited = file.take(msi.size + 1);
    let mut buf = [0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let n = limited
            .read(&mut buf)
            .map_err(|_| UpdateError::Unreadable)?;
        if n == 0 {
            break;
        }
        total += n as u64;
        hasher.update(&buf[..n]);
    }
    if total != msi.size {
        return Err(UpdateError::SizeMismatch);
    }
    if hex(&hasher.finalize()) != msi.sha256 {
        return Err(UpdateError::HashMismatch);
    }
    Ok(())
}

/// The last gate before `msiexec`: the manifest is still newer than the running version (the
/// client may have been updated since the download) and the file on disk is the signed one.
pub fn may_install(
    manifest: &AdminManifest,
    current: &str,
    file: &Path,
) -> Result<(), UpdateError> {
    if !is_newer(&manifest.version, current) {
        return Err(UpdateError::NotNewer);
    }
    check_file(file, &manifest.msi)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};
    use serde_json::{json, Value};

    const TEST_KEY: &str = "6kpsY-KcUgq-9VB7Ey7F-ZVHdq6-vnuSQh7qaRRG0iw";
    const ZEROS: &str = "0000000000000000000000000000000000000000000000000000000000000000";

    fn vector() -> Value {
        let v: Value =
            serde_json::from_str(include_str!("../tests/vectors/remote-v1.json")).unwrap();
        v["manifest"]["admin"].clone()
    }

    fn signed_vector() -> SignedPayload {
        let v = vector();
        SignedPayload {
            payload: v["payload"].as_str().unwrap().to_owned(),
            sig: v["sig"].as_str().unwrap().to_owned(),
            key_id: v["keyId"].as_str().unwrap().to_owned(),
        }
    }

    fn b64(bytes: &[u8]) -> String {
        const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let mut out = String::new();
        for chunk in bytes.chunks(3) {
            let n =
                chunk.iter().fold(0u32, |a, b| (a << 8) | u32::from(*b)) << (8 * (3 - chunk.len()));
            for i in 0..=chunk.len() {
                out.push(T[((n >> (18 - 6 * i)) & 63) as usize] as char);
            }
        }
        out
    }

    /// A key pair of this test and the signed payload for `body`.
    fn signer(seed: u8) -> (SigningKey, String) {
        let key = SigningKey::from_bytes(&[seed; 32]);
        let public = b64(key.verifying_key().as_bytes());
        (key, public)
    }

    fn sign(key: &SigningKey, key_id: &str, purpose: &str, body: &Value) -> SignedPayload {
        let payload = body.to_string();
        let sig = key.sign(format!("oinap-{purpose}-v1\n{payload}").as_bytes());
        SignedPayload {
            payload,
            sig: b64(&sig.to_bytes()),
            key_id: key_id.to_owned(),
        }
    }

    fn manifest_body() -> Value {
        json!({
            "v": 1, "flavor": "admin", "version": "1.5.5-oinap.2", "channel": "stable",
            "createdAt": "2026-12-13T10:00:00.000Z", "upstream": "1.5.5",
            "msi": {"sha256": ZEROS, "size": 1024},
            "notes": {"ru": "р", "kk": "қ", "en": "e"}
        })
    }

    fn keys_for(seed: u8) -> (SigningKey, TrustedKeys) {
        let (key, public) = signer(seed);
        (key, TrustedKeys::new(&[("k1", &public)]))
    }

    // --- signature ---

    #[test]
    fn the_shared_vector_verifies_with_the_test_key() {
        let s = signed_vector();
        let keys = TrustedKeys::new(&[("test", TEST_KEY)]);
        assert!(verify_signed(
            &s.payload,
            &s.sig,
            "test",
            "remote_release",
            &keys
        ));
        assert!(verify_signed(
            &s.payload,
            &s.sig,
            "test",
            "remote_release",
            &TrustedKeys::pinned()
        ));
    }

    #[test]
    fn a_changed_byte_of_the_payload_does_not_verify() {
        let s = signed_vector();
        let keys = TrustedKeys::new(&[("test", TEST_KEY)]);
        let mut bytes = s.payload.clone().into_bytes();
        let at = bytes.iter().position(|b| *b == b'1').unwrap();
        bytes[at] = b'2';
        let changed = String::from_utf8(bytes).unwrap();
        assert!(!verify_signed(
            &changed,
            &s.sig,
            "test",
            "remote_release",
            &keys
        ));
    }

    #[test]
    fn another_purpose_does_not_verify() {
        let s = signed_vector();
        let keys = TrustedKeys::new(&[("test", TEST_KEY)]);
        assert!(!verify_signed(&s.payload, &s.sig, "test", "release", &keys));
        assert!(!verify_signed(&s.payload, &s.sig, "test", "", &keys));
    }

    #[test]
    fn an_unknown_key_id_does_not_verify() {
        let s = signed_vector();
        let keys = TrustedKeys::new(&[("test", TEST_KEY)]);
        assert!(!verify_signed(
            &s.payload,
            &s.sig,
            "oinap-2026-1",
            "remote_release",
            &keys
        ));
        assert!(!verify_signed(
            &s.payload,
            &s.sig,
            "",
            "remote_release",
            &keys
        ));
    }

    #[test]
    fn the_right_signature_by_another_key_does_not_verify() {
        let s = signed_vector();
        // Seed 7 is the shared `test` key; any other seed is another key.
        let (_, other) = signer(9);
        let keys = TrustedKeys::new(&[("test", &other)]);
        assert!(!verify_signed(
            &s.payload,
            &s.sig,
            "test",
            "remote_release",
            &keys
        ));
    }

    #[test]
    fn broken_encodings_do_not_verify() {
        let s = signed_vector();
        let keys = TrustedKeys::new(&[("test", TEST_KEY)]);
        let check = |sig: &str| verify_signed(&s.payload, sig, "test", "remote_release", &keys);
        assert!(check(&s.sig));
        assert!(!check(""));
        assert!(!check(&s.sig[..s.sig.len() - 1]));
        assert!(!check(&format!("{}=", s.sig)));
        assert!(!check(&s.sig.replace('-', "+")));
        assert!(!check(&format!("{} ", s.sig)));
        // The last character's unused bits differ: another text for the same bytes.
        let mut last = s.sig.clone();
        last.pop();
        last.push('B');
        assert!(!check(&last));
        // A key that is not 32 bytes.
        let bad = TrustedKeys::new(&[("test", "AAAA")]);
        assert!(!verify_signed(
            &s.payload,
            &s.sig,
            "test",
            "remote_release",
            &bad
        ));
    }

    #[test]
    fn the_production_key_placeholder_verifies_nothing() {
        // trusted-keys.json holds a placeholder for `oinap-2026-1` until the real key is made.
        let keys = TrustedKeys::pinned();
        let s = signed_vector();
        assert!(!verify_signed(
            &s.payload,
            &s.sig,
            "oinap-2026-1",
            "remote_release",
            &keys
        ));
    }

    #[test]
    fn an_oversized_payload_does_not_verify() {
        let (key, keys) = keys_for(1);
        let big = "x".repeat(MAX_PAYLOAD_BYTES + 1);
        let sig = key.sign(format!("oinap-remote_release-v1\n{big}").as_bytes());
        assert!(!verify_signed(
            &big,
            &b64(&sig.to_bytes()),
            "k1",
            "remote_release",
            &keys
        ));
    }

    // --- manifest ---

    #[test]
    fn a_signed_newer_manifest_is_accepted() {
        let keys = TrustedKeys::new(&[("test", TEST_KEY)]);
        let m = parse_admin_manifest(&signed_vector(), &keys, "1.5.5-oinap.0").unwrap();
        assert_eq!(m.version, "1.5.5-oinap.1");
        assert_eq!(m.flavor, "admin");
        assert_eq!(
            m.msi,
            MsiInfo {
                sha256: ZEROS.into(),
                size: 1024
            }
        );
        assert_eq!(m.notes.kk, "Алғашқы шығарылым");
        assert_eq!(msi_file_name(&m), "OinapRemote-1.5.5-oinap.1.msi");
    }

    #[test]
    fn the_signature_is_checked_before_the_payload_is_read() {
        // Not JSON at all, but not signed either: the answer is a bad signature, not "malformed".
        let (_, keys) = keys_for(1);
        let forged = SignedPayload {
            payload: "not json".into(),
            sig: signed_vector().sig,
            key_id: "k1".into(),
        };
        assert_eq!(
            parse_admin_manifest(&forged, &keys, "1.0.0-oinap.1"),
            Err(UpdateError::BadSignature)
        );
        // A well-formed forged manifest with a good shape is refused the same way.
        let mut changed = signed_vector();
        changed.payload = changed.payload.replace("oinap.1", "oinap.9");
        let keys = TrustedKeys::new(&[("test", TEST_KEY)]);
        assert_eq!(
            parse_admin_manifest(&changed, &keys, "1.0.0-oinap.1"),
            Err(UpdateError::BadSignature)
        );
    }

    #[test]
    fn a_manifest_signed_for_another_purpose_is_refused() {
        let (key, keys) = keys_for(1);
        let s = sign(&key, "k1", "release", &manifest_body());
        assert_eq!(
            parse_admin_manifest(&s, &keys, "1.5.5-oinap.1"),
            Err(UpdateError::BadSignature)
        );
    }

    #[test]
    fn an_unknown_key_is_refused() {
        let (key, _) = keys_for(1);
        let (_, other) = keys_for(2);
        let s = sign(&key, "k1", PURPOSE_RELEASE, &manifest_body());
        assert_eq!(
            parse_admin_manifest(&s, &other, "1.5.5-oinap.1"),
            Err(UpdateError::BadSignature)
        );
    }

    #[test]
    fn the_station_flavor_is_refused() {
        let (key, keys) = keys_for(1);
        let mut body = manifest_body();
        body["flavor"] = json!("station");
        let s = sign(&key, "k1", PURPOSE_RELEASE, &body);
        assert_eq!(
            parse_admin_manifest(&s, &keys, "1.5.5-oinap.1"),
            Err(UpdateError::WrongFlavor)
        );
    }

    #[test]
    fn the_same_or_an_older_version_is_refused() {
        let (key, keys) = keys_for(1);
        let s = sign(&key, "k1", PURPOSE_RELEASE, &manifest_body());
        assert!(parse_admin_manifest(&s, &keys, "1.5.5-oinap.1").is_ok());
        assert_eq!(
            parse_admin_manifest(&s, &keys, "1.5.5-oinap.2"),
            Err(UpdateError::NotNewer)
        );
        assert_eq!(
            parse_admin_manifest(&s, &keys, "1.5.5-oinap.3"),
            Err(UpdateError::NotNewer)
        );
        assert_eq!(
            parse_admin_manifest(&s, &keys, "1.5.6-oinap.1"),
            Err(UpdateError::NotNewer)
        );
        assert_eq!(
            parse_admin_manifest(&s, &keys, "garbage"),
            Err(UpdateError::NotNewer)
        );
    }

    #[test]
    fn a_manifest_of_another_channel_is_refused() {
        let (key, keys) = keys_for(1);
        let mut body = manifest_body();
        body["channel"] = json!("beta");
        let s = sign(&key, "k1", PURPOSE_RELEASE, &body);
        let m = parse_admin_manifest(&s, &keys, "1.5.5-oinap.1").unwrap();
        assert_eq!(check_channel(&m, "stable"), Err(UpdateError::WrongChannel));
        assert_eq!(check_channel(&m, "beta"), Ok(()));
    }

    #[test]
    fn a_malformed_signed_manifest_is_refused() {
        let (key, keys) = keys_for(1);
        let cases: Vec<(&str, Value)> = vec![
            ("v", json!(2)),
            ("version", json!("1.5.5")),
            ("version", json!("../../x")),
            ("version", json!("1.5.5-oinap.01")),
            ("channel", json!("St able")),
            ("createdAt", json!("")),
            ("upstream", json!("1.5.5; calc")),
            ("msi", json!({"sha256": "ABC", "size": 1})),
            ("msi", json!({"sha256": "A".repeat(64), "size": 1})),
            ("msi", json!({"sha256": ZEROS, "size": 0})),
            ("msi", json!({"sha256": ZEROS, "size": MAX_MSI_BYTES + 1})),
            ("msi", json!({"sha256": ZEROS})),
            ("notes", json!({"ru": "р", "en": "e"})),
            ("notes", json!({"ru": "", "kk": "қ", "en": "e"})),
        ];
        for (field, value) in cases {
            let mut body = manifest_body();
            body[field] = value.clone();
            let s = sign(&key, "k1", PURPOSE_RELEASE, &body);
            assert_eq!(
                parse_admin_manifest(&s, &keys, "1.5.5-oinap.1"),
                Err(UpdateError::Malformed),
                "{field} = {value}"
            );
        }
        let body = json!([1, 2]);
        let s = sign(&key, "k1", PURPOSE_RELEASE, &body);
        assert_eq!(
            parse_admin_manifest(&s, &keys, "1.5.5-oinap.1"),
            Err(UpdateError::Malformed)
        );
    }

    #[test]
    fn an_oversized_payload_is_refused_unread() {
        let (key, keys) = keys_for(1);
        let mut body = manifest_body();
        body["pad"] = json!("x".repeat(MAX_PAYLOAD_BYTES));
        let s = sign(&key, "k1", PURPOSE_RELEASE, &body);
        assert_eq!(
            parse_admin_manifest(&s, &keys, "1.5.5-oinap.1"),
            Err(UpdateError::TooLarge)
        );
    }

    #[test]
    fn the_response_is_read_without_reading_the_payload() {
        let body = json!({"payload": "{not json", "sig": "s", "keyId": "k"}).to_string();
        let s = SignedPayload::from_response(&body).unwrap();
        assert_eq!(s.payload, "{not json");
        for bad in [
            "",
            "[]",
            r#"{"payload":"p"}"#,
            r#"{"payload":1,"sig":"s","keyId":"k"}"#,
        ] {
            assert_eq!(
                SignedPayload::from_response(bad),
                Err(UpdateError::Malformed),
                "{bad}"
            );
        }
        let huge = format!(
            r#"{{"payload":"{}","sig":"s","keyId":"k"}}"#,
            "x".repeat(MAX_PAYLOAD_BYTES * 2)
        );
        assert_eq!(
            SignedPayload::from_response(&huge),
            Err(UpdateError::TooLarge)
        );
    }

    // --- versions ---

    #[test]
    fn newer_versions() {
        assert!(is_newer("1.5.5-oinap.2", "1.5.5-oinap.1"));
        assert!(is_newer("1.5.6-oinap.1", "1.5.5-oinap.9"));
        assert!(is_newer("1.6.0-oinap.1", "1.5.99-oinap.9"));
        assert!(is_newer("2.0.0-oinap.1", "1.99.99-oinap.99"));
        assert!(is_newer("1.5.5-oinap.10", "1.5.5-oinap.9"));
        assert!(is_newer("1.5.5", "1.5.5-oinap.9"));
    }

    #[test]
    fn not_newer_versions() {
        assert!(!is_newer("1.5.5-oinap.1", "1.5.5-oinap.1"));
        assert!(!is_newer("1.5.5-oinap.1", "1.5.5-oinap.2"));
        assert!(!is_newer("1.5.4-oinap.9", "1.5.5-oinap.1"));
        assert!(!is_newer("1.5.5-oinap.9", "1.5.5"));
    }

    #[test]
    fn unreadable_versions_are_never_newer() {
        for bad in [
            "",
            "1.5",
            "1.5.5.1",
            "1.5.5-rc.1",
            "1.5.5-oinap.",
            "01.5.5",
            "1.5.5-oinap.x",
            "v1.5.5",
            "1.5.5-oinap.1+b",
            "1.5.5-oinap.1234567890",
        ] {
            assert!(!is_newer(bad, "1.0.0-oinap.1"), "{bad} as candidate");
            assert!(!is_newer("9.9.9-oinap.9", bad), "{bad} as current");
        }
    }

    // --- installer file ---

    fn temp_file(name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("oinap-update-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    fn msi_of(bytes: &[u8]) -> MsiInfo {
        MsiInfo {
            sha256: hex(&Sha256::digest(bytes)),
            size: bytes.len() as u64,
        }
    }

    #[test]
    fn the_signed_file_passes() {
        let bytes = b"MSI payload";
        let path = temp_file("ok.msi", bytes);
        assert_eq!(check_file(&path, &msi_of(bytes)), Ok(()));
    }

    #[test]
    fn a_file_with_another_hash_is_refused() {
        let path = temp_file("hash.msi", b"MSI payload");
        let mut msi = msi_of(b"MSI payload");
        msi.sha256 = msi_of(b"MSI payloae").sha256;
        assert_eq!(check_file(&path, &msi), Err(UpdateError::HashMismatch));
        // Same size, one byte differs.
        let path = temp_file("hash2.msi", b"MSI payloae");
        assert_eq!(
            check_file(&path, &msi_of(b"MSI payload")),
            Err(UpdateError::HashMismatch)
        );
    }

    #[test]
    fn a_file_with_another_size_is_refused() {
        let path = temp_file("size.msi", b"MSI payload plus");
        assert_eq!(
            check_file(&path, &msi_of(b"MSI payload")),
            Err(UpdateError::SizeMismatch)
        );
        let path = temp_file("short.msi", b"MSI");
        assert_eq!(
            check_file(&path, &msi_of(b"MSI payload")),
            Err(UpdateError::SizeMismatch)
        );
    }

    #[test]
    fn a_missing_file_or_a_directory_is_refused() {
        let dir = std::env::temp_dir();
        assert_eq!(
            check_file(&dir, &msi_of(b"x")),
            Err(UpdateError::Unreadable)
        );
        assert_eq!(
            check_file(&dir.join("oinap-no-such.msi"), &msi_of(b"x")),
            Err(UpdateError::Unreadable)
        );
    }

    #[test]
    fn install_is_gated_on_version_and_hash() {
        let (key, keys) = keys_for(1);
        let bytes = b"MSI payload";
        let mut body = manifest_body();
        body["msi"] = json!({"sha256": msi_of(bytes).sha256, "size": bytes.len()});
        let m = parse_admin_manifest(
            &sign(&key, "k1", PURPOSE_RELEASE, &body),
            &keys,
            "1.5.5-oinap.1",
        )
        .unwrap();
        let good = temp_file("gate-good.msi", bytes);
        assert_eq!(may_install(&m, "1.5.5-oinap.1", &good), Ok(()));
        // The client was updated meanwhile: no downgrade at install time.
        assert_eq!(
            may_install(&m, "1.5.5-oinap.2", &good),
            Err(UpdateError::NotNewer)
        );
        let swapped = temp_file("gate-bad.msi", b"MSI payloae");
        assert_eq!(
            may_install(&m, "1.5.5-oinap.1", &swapped),
            Err(UpdateError::HashMismatch)
        );
    }

    // --- running version ---

    #[test]
    fn the_running_version_is_one_of_ours() {
        assert!(parse_version(RUNNING_VERSION).is_some_and(|v| v.pre.is_some()));
    }

    #[test]
    fn the_about_note_needs_the_marker_to_match_the_running_version() {
        assert_eq!(
            installed_note("1.5.5-oinap.2\n", "1.5.5-oinap.2").as_deref(),
            Some("1.5.5-oinap.2")
        );
        assert_eq!(installed_note("1.5.5-oinap.2", "1.5.5-oinap.1"), None);
        assert_eq!(installed_note("", ""), None);
        assert_eq!(installed_note("junk", "junk"), None);
    }

    // --- urls ---

    #[test]
    fn urls_are_built_only_from_checked_parts() {
        assert_eq!(
            release_url("https://api.example/", "stable", "1.5.5-oinap.1").unwrap(),
            "https://api.example/v1/remote/release?flavor=admin&channel=stable&current=1.5.5-oinap.1"
        );
        assert_eq!(release_url("https://a", "st&able", "1.5.5-oinap.1"), None);
        assert_eq!(release_url("https://a", "stable", "1.5.5&x"), None);
        assert_eq!(
            file_url("https://a", ZEROS).unwrap(),
            format!("https://a/v1/remote/files/{ZEROS}")
        );
        assert_eq!(file_url("https://a", "../x"), None);
        assert_eq!(file_url("https://a", &"A".repeat(64)), None);
    }

    #[test]
    fn the_base64_decoder_agrees_with_the_encoder() {
        for len in 0..40usize {
            let bytes: Vec<u8> = (0..len).map(|i| (i * 37 + 11) as u8).collect();
            assert_eq!(base64url_decode(&b64(&bytes)).unwrap(), bytes, "{len}");
        }
    }
}
