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

/// ID/relay server and API endpoints, generated from `branding/server.toml`.
pub mod server {
    include!(concat!(env!("OUT_DIR"), "/server.rs"));
}

/// Oinap strings in ru, kk and en (identical key sets, checked by tests).
pub mod lang {
    pub const RU: &str = include_str!("../lang/ru.json");
    pub const KK: &str = include_str!("../lang/kk.json");
    pub const EN: &str = include_str!("../lang/en.json");
}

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
            if !k.starts_with("about_") {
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
        for section in ["id", "events", "apply", "uri", "manifest"] {
            assert!(v[section].is_array(), "section {section} must be an array");
        }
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
    }
}
