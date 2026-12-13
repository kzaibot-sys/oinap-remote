//! Identity and built-in settings of Oinap Remote builds.
//!
//! Patch `0002-oinap-identity-and-builtin-options` reads these at start-up instead of upstream's
//! signed `custom.txt`: `APP_NAME`/`ORG`, the URI scheme, and the option values in
//! [`builtin`], which go to upstream's `OVERWRITE_*`/`BUILTIN_SETTINGS` maps (so the UI and IPC
//! cannot change them), or to `HARD_SETTINGS` for the keys in [`HARD_KEYS`].

use crate::{server, Flavor};

/// Internal name: IPC channels, config and install paths, registry keys. No spaces
/// (upstream's `lang.rs` substitutes it into strings and assumes letters, digits and `-`).
pub const APP_NAME: &str = "OinapRemote";
/// Name shown to people (window titles, shortcuts, About). Kept apart from [`APP_NAME`].
pub const DISPLAY_NAME: &str = "Oinap Remote";
/// Reverse-DNS organisation (macOS bundle id prefix upstream).
pub const ORG: &str = "kz.oinap";
/// URI scheme. A constant: upstream derives it from the lowercased app name.
pub const URI_SCHEME: &str = "oinap-remote";
/// `URI_SCHEME` followed by `://`.
pub const URI_PREFIX: &str = "oinap-remote://";
/// Where the source of this AGPL build is published; replaces upstream's documentation links.
pub const SOURCE_URL: &str = "https://github.com/kzaibot-sys/oinap-remote";

pub fn app_name() -> &'static str {
    APP_NAME
}

pub fn display_name() -> &'static str {
    DISPLAY_NAME
}

pub fn org() -> &'static str {
    ORG
}

pub fn uri_scheme() -> &'static str {
    URI_SCHEME
}

/// `oinap-remote://`, the prefix of deep links (`get_uri_prefix()` upstream).
pub fn uri_prefix() -> &'static str {
    URI_PREFIX
}

/// Keys upstream reads from `HARD_SETTINGS` (top-level keys of a custom client config):
/// `conn-type` (`is_incoming_only`/`is_outgoing_only`) and `disable-settings`.
pub const HARD_KEYS: &[&str] = &["conn-type", "disable-settings"];

/// Whether `key` belongs in upstream's `HARD_SETTINGS` rather than an overwrite map.
pub fn is_hard(key: &str) -> bool {
    HARD_KEYS.contains(&key)
}

/// The options both flavors share, followed by the flavor's own.
macro_rules! with_common {
    ($(($k:expr, $v:expr)),* $(,)?) => {
        &[
            ("custom-rendezvous-server", server::ID_SERVER),
            ("relay-server", server::RELAY_SERVER),
            ("key", server::KEY),
            ("enable-check-update", "N"),
            ("allow-auto-update", "N"),
            ("enable-lan-discovery", "N"),
            ("direct-server", "N"),
            ("allow-remote-config-modification", "N"),
            ("enable-tunnel", "N"),
            ("enable-camera", "N"),
            ("enable-remote-printer", "N"),
            $(($k, $v)),*
        ]
    };
}

const STATION: &[(&str, &str)] = with_common![
    ("conn-type", "incoming"),
    ("approve-mode", "password"),
    ("verification-method", "use-permanent-password"),
    ("allow-hide-cm", "Y"),
    ("hide-tray", "Y"),
    ("disable-settings", "Y"),
    ("disable-change-permanent-password", "Y"),
    ("disable-change-id", "Y"),
    ("enable-block-input", "N"),
    ("enable-privacy-mode", "N"),
    ("enable-record-session", "N"),
    ("enable-terminal", "Y"),
    ("enable-file-transfer", "Y"),
];

const ADMIN: &[(&str, &str)] = with_common![("conn-type", "outgoing")];

/// Option values fixed in every build of flavor `f`.
pub fn builtin(f: Flavor) -> &'static [(&'static str, &'static str)] {
    match f {
        Flavor::Station => STATION,
        Flavor::Admin => ADMIN,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    const FLAVORS: [Flavor; 2] = [Flavor::Station, Flavor::Admin];

    fn has(f: Flavor, k: &str, v: &str) -> bool {
        builtin(f).contains(&(k, v))
    }

    #[test]
    fn station_options() {
        assert!(has(
            Flavor::Station,
            "verification-method",
            "use-permanent-password"
        ));
        assert!(has(Flavor::Station, "approve-mode", "password"));
        assert!(has(Flavor::Station, "enable-tunnel", "N"));
        assert!(has(Flavor::Station, "conn-type", "incoming"));
        assert!(has(Flavor::Station, "disable-settings", "Y"));
    }

    #[test]
    fn admin_options() {
        assert!(has(Flavor::Admin, "conn-type", "outgoing"));
        assert!(!has(Flavor::Admin, "hide-tray", "Y"));
    }

    #[test]
    fn both_flavors_use_our_server_and_no_updater() {
        for f in FLAVORS {
            assert!(has(f, "custom-rendezvous-server", server::ID_SERVER));
            assert!(has(f, "relay-server", server::RELAY_SERVER));
            assert!(has(f, "key", server::KEY));
            assert!(has(f, "enable-check-update", "N"));
            assert!(has(f, "allow-auto-update", "N"));
        }
    }

    #[test]
    fn no_empty_values_and_no_duplicate_keys() {
        for f in FLAVORS {
            let mut seen = BTreeSet::new();
            for (k, v) in builtin(f) {
                assert!(!k.is_empty() && !v.is_empty(), "{f:?}: {k}={v}");
                assert!(seen.insert(*k), "{f:?}: duplicate key {k}");
            }
        }
    }

    #[test]
    fn no_upstream_hosts() {
        for f in FLAVORS {
            for (k, v) in builtin(f) {
                assert!(!v.to_lowercase().contains("rustdesk"), "{f:?}: {k}={v}");
            }
        }
        assert!(!SOURCE_URL.contains("rustdesk"));
    }

    #[test]
    fn hard_keys_are_set_by_some_flavor() {
        for k in HARD_KEYS {
            assert!(is_hard(k));
            assert!(FLAVORS
                .iter()
                .any(|f| builtin(*f).iter().any(|(bk, _)| bk == k)));
        }
        assert!(!is_hard("key"));
    }

    #[test]
    fn identity() {
        assert_eq!(uri_prefix(), "oinap-remote://");
        assert_eq!(uri_prefix(), format!("{}://", uri_scheme()));
        assert_eq!(app_name(), "OinapRemote");
        assert_eq!(display_name(), "Oinap Remote");
        assert_eq!(org(), "kz.oinap");
        // The scheme is not derived from the app name (upstream lowercases APP_NAME).
        assert_ne!(uri_scheme(), app_name().to_lowercase());
        assert!(app_name()
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-'));
    }
}
