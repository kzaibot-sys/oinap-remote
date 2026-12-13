//! Oinap Remote additions to RustDesk.
//!
//! This crate does not depend on `librustdesk` or `hbb_common`; patches in the
//! series call into it. Later tasks add their modules here.

/// Which build of Oinap Remote this is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flavor {
    /// Club PC: incoming connections only, runs as a Windows service.
    Station,
    /// Staff PC: outgoing connections only.
    Admin,
}

/// The flavor selected by cargo features: `station` gives [`Flavor::Station`],
/// anything else (including `admin` alone) gives [`Flavor::Admin`].
pub const fn flavor() -> Flavor {
    if cfg!(feature = "station") {
        Flavor::Station
    } else {
        Flavor::Admin
    }
}

/// Identity and built-in settings (Task 3).
pub mod options;

/// View and control passwords: what each lets a connection do (Task 4).
pub mod grant;

/// Who may change a station over IPC (Task 4).
pub mod ipc_guard;

/// Station process and install policy (Task 4).
pub mod station;

/// `--oinap-apply` request (Task 5).
pub mod apply;

/// Self-update of the admin client from a signed manifest (Task 8).
pub mod update;

/// `--oinap-connect` request and the admin client's connect link (Task 7).
pub mod connect;

/// The agent's station commands and their exit codes (Task 5).
pub mod cli;

/// The connection journal, fail closed (Task 5).
pub mod events;

/// Where the journal may be written: the decisions (Task 5).
pub mod journal_guard;

/// The journal's file system work, Win32 behind `cfg(windows)` (Task 5).
pub mod journal_fs;

/// Release ID in the admin client's peer name (Task 5).
pub mod rid;

/// `--oinap-status` report (Task 5).
pub mod status;

/// ID/relay server and API endpoints, generated from `branding/server.toml`.
pub mod server {
    include!(concat!(env!("OUT_DIR"), "/server.rs"));
}

/// Public keys that may sign `remote_release` manifests, from `branding/trusted-keys.json`.
///
/// The `test` key is accepted only in `#[cfg(test)]` builds and in builds made with
/// `OINAP_TEST_KEYS=1`; production builds know only the production keys.
pub mod trusted_keys {
    mod generated {
        include!(concat!(env!("OUT_DIR"), "/trusted_keys.rs"));
    }
    pub use generated::PRODUCTION;

    /// Whether this build accepts the `test` key.
    pub const fn test_keys_allowed() -> bool {
        cfg!(any(test, oinap_test_keys))
    }

    /// The base64url public key for `key_id`, if this build trusts it.
    ///
    /// Outside `#[cfg(test)]` the `test` key is refused unless built with `OINAP_TEST_KEYS=1`:
    ///
    /// ```
    /// let built_with_test_keys = option_env!("OINAP_TEST_KEYS") == Some("1");
    /// assert_eq!(oinap::trusted_keys::test_keys_allowed(), built_with_test_keys);
    /// assert_eq!(oinap::trusted_keys::public_key("test").is_some(), built_with_test_keys);
    /// ```
    pub fn public_key(key_id: &str) -> Option<&'static str> {
        lookup(key_id, test_keys_allowed())
    }

    pub(crate) fn lookup(key_id: &str, allow_test: bool) -> Option<&'static str> {
        if key_id == generated::TEST.0 {
            return allow_test.then_some(generated::TEST.1);
        }
        PRODUCTION
            .iter()
            .find(|(id, _)| *id == key_id)
            .map(|(_, key)| *key)
    }
}

/// Oinap strings in ru, kk and en, and the lookup that puts them in front of upstream (`lang.rs`).
pub mod lang;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use std::collections::BTreeSet;

    #[test]
    fn server_constants_come_from_branding() {
        assert_eq!(server::ID_SERVER, "oinap-remote.threndy.io:21126");
        assert_eq!(server::RELAY_SERVER, "oinap-remote.threndy.io:21127");
        assert!(!server::KEY.is_empty());
        assert!(server::API_BASE.starts_with("https://"));
    }

    #[test]
    fn flavor_follows_features() {
        let expected = if cfg!(feature = "station") {
            Flavor::Station
        } else {
            Flavor::Admin
        };
        assert_eq!(flavor(), expected);
        const _: Flavor = flavor();
    }

    fn keys(json: &str) -> BTreeSet<String> {
        let v: Value = serde_json::from_str(json).expect("lang file is valid JSON");
        let obj = v.as_object().expect("lang file is a JSON object");
        for (k, s) in obj {
            let s = s
                .as_str()
                .unwrap_or_else(|| panic!("{k}: value must be a string"));
            assert!(!s.trim().is_empty(), "{k}: empty string");
            assert!(!s.contains('!'), "{k}: no exclamation marks in UI copy");
            // The About window is the only place allowed to name upstream.
            if k != "oinap.about.basedOn" {
                assert!(!s.contains("RustDesk"), "{k}: no RustDesk in UI copy");
            }
        }
        obj.keys().cloned().collect()
    }

    #[test]
    fn lang_files_have_identical_keys() {
        let ru = keys(lang::RU);
        assert!(!ru.is_empty());
        assert_eq!(ru, keys(lang::KK), "ru and kk keys differ");
        assert_eq!(ru, keys(lang::EN), "ru and en keys differ");
    }

    #[test]
    fn test_vectors_file_is_versioned_json() {
        let v: Value =
            serde_json::from_str(include_str!("../tests/vectors/remote-v1.json")).unwrap();
        assert_eq!(v["v"], 1);
        // Sections are objects of named vectors, referred to as `<section>.<name>`
        // (`apply.valid`, `event.connected`, `uri.specialChars`, ...).
        for section in [
            "remoteId", "apply", "event", "status", "rid", "uri", "manifest",
        ] {
            assert!(
                v[section].is_object(),
                "section {section} must be an object"
            );
        }
        assert_eq!(v.as_object().unwrap().len(), 8, "v and seven sections");
    }

    #[test]
    fn trusted_keys_include_test_key() {
        let v: Value = serde_json::from_str(include_str!(concat!(
            env!("OINAP_BRANDING_DIR"),
            "/trusted-keys.json"
        )))
        .unwrap();
        assert_eq!(v["test"], "6kpsY-KcUgq-9VB7Ey7F-ZVHdq6-vnuSQh7qaRRG0iw");
        assert!(v["oinap-2026-1"].is_string());
        // Every non-test key in the file is a production key, and only those.
        let obj = v.as_object().unwrap();
        let production: Vec<_> = obj.keys().filter(|k| *k != "test").collect();
        assert_eq!(production.len(), trusted_keys::PRODUCTION.len());
        for id in production {
            assert_eq!(trusted_keys::public_key(id), obj[id].as_str());
        }
    }

    #[test]
    fn test_key_is_gated() {
        const TEST_KEY: &str = "6kpsY-KcUgq-9VB7Ey7F-ZVHdq6-vnuSQh7qaRRG0iw";
        assert!(
            trusted_keys::test_keys_allowed(),
            "cfg(test) accepts the test key"
        );
        assert_eq!(trusted_keys::public_key("test"), Some(TEST_KEY));
        assert_eq!(trusted_keys::lookup("test", true), Some(TEST_KEY));
        assert_eq!(trusted_keys::lookup("test", false), None);
        assert!(trusted_keys::PRODUCTION.iter().all(|(id, _)| *id != "test"));
        assert!(trusted_keys::lookup("oinap-2026-1", false).is_some());
        assert_eq!(trusted_keys::lookup("unknown", true), None);
    }
}
