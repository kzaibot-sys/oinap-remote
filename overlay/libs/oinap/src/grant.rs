//! What a station connection may do, decided by which password it presented.
//!
//! A station has two permanent passwords. Upstream's permanent password is the **control**
//! password; the **view** password is stored next to it in option [`VIEW_PASSWORD_OPTION`], hashed
//! the same way (`h1 = SHA-256(password + salt)`, encrypted), never in plain text.
//!
//! Patch `oinap-view-and-control-passwords` (`src/server/connection.rs`) checks the login hash
//! against both, takes the [`Tier`] from [`tier_for`], the [`ConnKind`] from the login request, and
//! calls [`login_grant`]. On `Err` the login fails with [`Deny::message_key`]; on `Ok` the
//! connection's permission flags are capped by the [`Grant`], and the connection manager cannot
//! raise them again ([`switch_allowed`]). The station decides; the client has no say.

/// Option (local config of the station service) holding the view password's hashed storage.
pub const VIEW_PASSWORD_OPTION: &str = "oinap-view-password";

/// Which station password the peer presented.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tier {
    /// `remote_view`: the screen only.
    View,
    /// `remote_control`: input, clipboard, sound, files, admin terminal, restart.
    Control,
}

/// What the peer asked for in its login request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnKind {
    Desktop,
    FileTransfer,
    /// Terminal in the player's session.
    Terminal,
    /// `--terminal-admin`: terminal as the service (SYSTEM), authorised by the control password.
    TerminalAdmin,
    PortForward,
    ViewCamera,
    Rdp,
}

impl ConnKind {
    /// A terminal login: admin when the request names an OS login (upstream's `--terminal-admin`).
    pub fn terminal(admin: bool) -> Self {
        if admin {
            ConnKind::TerminalAdmin
        } else {
            ConnKind::Terminal
        }
    }
}

/// Permission flags of an authorised connection. Each caps the upstream flag of the same name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Grant {
    pub keyboard: bool,
    pub clipboard: bool,
    pub audio: bool,
    pub file: bool,
    pub restart: bool,
    pub recording: bool,
    pub block_input: bool,
    pub privacy_mode: bool,
    pub terminal: bool,
    /// Printing from the station to the peer's printer (pinned off by `enable-remote-printer`).
    pub remote_printer: bool,
}

/// Why a login is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Deny {
    /// The view password cannot open files or a terminal.
    ViewOnly,
    /// Turned off on club PCs, whatever the password.
    Disabled,
}

impl Deny {
    /// Translation key of the login error the peer sees (`lang/*.json`).
    pub fn message_key(self) -> &'static str {
        match self {
            Deny::ViewOnly => "oinap.err.viewOnly",
            Deny::Disabled => "oinap.err.disabled",
        }
    }
}

const CONTROL_DESKTOP: Grant = Grant {
    keyboard: true,
    clipboard: true,
    audio: true,
    file: true,
    restart: true,
    recording: false,
    block_input: false,
    privacy_mode: false,
    terminal: false,
    remote_printer: false,
};

const CONTROL_TERMINAL_ADMIN: Grant = Grant {
    keyboard: false,
    clipboard: false,
    audio: false,
    file: false,
    restart: false,
    recording: false,
    block_input: false,
    privacy_mode: false,
    terminal: true,
    remote_printer: false,
};

/// The permissions of `kind` under `tier` (table "Что даёт каждый пароль" of the plan).
///
/// Block input, privacy mode, recording, port forwarding, RDP and the camera are never granted.
/// A plain terminal is refused even with the control password: it would run as the player and
/// be killed by the club's process guard; the admin terminal is the way in.
pub fn grant(tier: Tier, kind: ConnKind) -> Result<Grant, Deny> {
    match (tier, kind) {
        (_, ConnKind::PortForward | ConnKind::ViewCamera | ConnKind::Rdp) => Err(Deny::Disabled),
        (Tier::View, ConnKind::Desktop) => Ok(Grant::default()),
        (Tier::View, ConnKind::FileTransfer | ConnKind::Terminal | ConnKind::TerminalAdmin) => {
            Err(Deny::ViewOnly)
        }
        (Tier::Control, ConnKind::Desktop) => Ok(CONTROL_DESKTOP),
        (Tier::Control, ConnKind::FileTransfer) => Ok(Grant {
            file: true,
            ..Grant::default()
        }),
        (Tier::Control, ConnKind::Terminal) => Err(Deny::Disabled),
        (Tier::Control, ConnKind::TerminalAdmin) => Ok(CONTROL_TERMINAL_ADMIN),
    }
}

/// The tier of a login whose hash matched the control and/or the view password.
/// Control wins when both match (the agent never sets them equal, but this must not downgrade).
pub fn tier_for(matches_control: bool, matches_view: bool) -> Option<Tier> {
    if matches_control {
        Some(Tier::Control)
    } else if matches_view {
        Some(Tier::View)
    } else {
        None
    }
}

/// [`tier_for`] behind upstream's permanent-password gate.
///
/// `permanent_allowed` is upstream's condition for checking the permanent password on this login
/// (`password::permanent_enabled() || allow_permanent_password`). The view password is a
/// permanent password, so it counts only when that holds. `matches_control` is the result of
/// upstream's `validate_password`, which applies the gate itself.
pub fn tier_for_login(
    permanent_allowed: bool,
    matches_control: bool,
    matches_view: bool,
) -> Option<Tier> {
    tier_for(matches_control, permanent_allowed && matches_view)
}

/// [`grant`] for a login that may not have presented a station password at all.
///
/// Upstream can authorise without one (click approval in the connection manager, a recent
/// session, switch sides, Windows credentials for the terminal). On a station none of these
/// counts: no tier means [`Deny::Disabled`].
pub fn login_grant(tier: Option<Tier>, kind: ConnKind) -> Result<Grant, Deny> {
    match tier {
        Some(tier) => grant(tier, kind),
        None => Err(Deny::Disabled),
    }
}

impl Grant {
    /// Whether the permission named as in the connection manager's `SwitchPermission` is granted.
    /// Unknown names are not.
    pub fn allows(&self, name: &str) -> bool {
        match name {
            "keyboard" => self.keyboard,
            "clipboard" => self.clipboard,
            "audio" => self.audio,
            "file" => self.file,
            "restart" => self.restart,
            "recording" => self.recording,
            "block_input" => self.block_input,
            "privacy_mode" => self.privacy_mode,
            "terminal" => self.terminal,
            "remote_printer" => self.remote_printer,
            _ => false,
        }
    }
}

/// Whether a feature that upstream gates with an `enable-*` option (`Connection::permission`,
/// control permissions) is open to a connection with `grant`. Checked in addition to upstream's
/// gate, where the gate runs after login (remote printer, tunnel channels). Unknown options, the
/// camera and tunnels (refused at login, [`grant`]), and an unauthorised connection: no.
pub fn option_allowed(grant: Option<&Grant>, option: &str) -> bool {
    let Some(g) = grant else {
        return false;
    };
    match option {
        "enable-keyboard" => g.keyboard,
        "enable-clipboard" => g.clipboard,
        "enable-audio" => g.audio,
        "enable-file-transfer" => g.file,
        "enable-remote-restart" => g.restart,
        "enable-record-session" => g.recording,
        "enable-block-input" => g.block_input,
        "enable-privacy-mode" => g.privacy_mode,
        "enable-terminal" => g.terminal,
        "enable-remote-printer" => g.remote_printer,
        _ => false,
    }
}

/// Whether the connection manager may switch permission `name` to `enabled`.
///
/// The connection manager runs in the player's session, so it may only lower a permission, or
/// raise it back up to what the connection's grant allows. With no grant yet (not authorised)
/// nothing can be raised.
pub fn switch_allowed(grant: Option<&Grant>, name: &str, enabled: bool) -> bool {
    !enabled || grant.is_some_and(|g| g.allows(name))
}

/// Whether the controller's microphone may play on the station (`Misc::AudioFormat`,
/// `Message::AudioFrame` from the peer): the grant's audio flag. A view login cannot make sound
/// in the club.
pub fn inbound_audio_allowed(grant: Option<&Grant>) -> bool {
    grant.is_some_and(|g| g.audio)
}

/// Whether a station password with hash `new_h1` may be stored next to the other station password
/// `other_h1` (same salt). The view and control passwords must differ, or the view password would
/// log in with control.
pub fn password_distinct(new_h1: &[u8; 32], other_h1: Option<&[u8; 32]>) -> bool {
    other_h1 != Some(new_h1)
}

/// The value stored in [`VIEW_PASSWORD_OPTION`]: the fingerprint of the salt the hash was made
/// with, a `.`, and the hashed storage. The fingerprint is hex, the storage never starts empty.
pub fn view_password_record(salt_fingerprint: &str, storage: &str) -> String {
    format!("{salt_fingerprint}.{storage}")
}

/// The hashed storage in `record`, if it was made with the salt whose fingerprint is
/// `salt_fingerprint`. A record made with another salt cannot match any login: it reads as unset,
/// so the agent sees `oinap-view-password-set = N` and sets the password again.
pub fn view_password_storage<'a>(record: &'a str, salt_fingerprint: &str) -> Option<&'a str> {
    let (fingerprint, storage) = record.split_once('.')?;
    (!fingerprint.is_empty() && fingerprint == salt_fingerprint && !storage.is_empty())
        .then_some(storage)
}

#[cfg(test)]
mod tests {
    use super::*;

    const KINDS: [ConnKind; 7] = [
        ConnKind::Desktop,
        ConnKind::FileTransfer,
        ConnKind::Terminal,
        ConnKind::TerminalAdmin,
        ConnKind::PortForward,
        ConnKind::ViewCamera,
        ConnKind::Rdp,
    ];

    #[test]
    fn view_password_record_is_bound_to_the_salt() {
        let record = view_password_record("0123456789abcdef", "01STORAGE+/=");
        assert_eq!(
            view_password_storage(&record, "0123456789abcdef"),
            Some("01STORAGE+/=")
        );
        // The salt changed: the stored hash can no longer match a login, report it unset.
        assert_eq!(view_password_storage(&record, "fedcba9876543210"), None);
        assert_eq!(view_password_storage(&record, ""), None);
        assert_eq!(view_password_storage("", "0123456789abcdef"), None);
        // A record without a fingerprint (or with an empty storage) is no password.
        assert_eq!(view_password_storage("01STORAGE", "0123456789abcdef"), None);
        assert_eq!(
            view_password_storage("0123456789abcdef.", "0123456789abcdef"),
            None
        );
        assert_eq!(view_password_storage(".01STORAGE", ""), None);
    }

    #[test]
    fn view_and_control_passwords_must_differ() {
        let a = [1u8; 32];
        let b = [2u8; 32];
        assert!(!password_distinct(&a, Some(&a)));
        assert!(password_distinct(&a, Some(&b)));
        assert!(password_distinct(&a, None));
    }

    #[test]
    fn view_cannot_play_sound_on_the_station() {
        let view = grant(Tier::View, ConnKind::Desktop).unwrap();
        let control = grant(Tier::Control, ConnKind::Desktop).unwrap();
        assert!(!inbound_audio_allowed(Some(&view)));
        assert!(inbound_audio_allowed(Some(&control)));
        assert!(!inbound_audio_allowed(None));
    }

    #[test]
    fn view_desktop_is_video_only() {
        let g = grant(Tier::View, ConnKind::Desktop).unwrap();
        assert_eq!(g, Grant::default());
        for name in [
            "keyboard",
            "clipboard",
            "audio",
            "file",
            "restart",
            "recording",
            "block_input",
            "privacy_mode",
            "terminal",
        ] {
            assert!(!g.allows(name), "{name}");
        }
    }

    #[test]
    fn view_cannot_open_files_or_terminal() {
        assert_eq!(
            grant(Tier::View, ConnKind::FileTransfer),
            Err(Deny::ViewOnly)
        );
        assert_eq!(grant(Tier::View, ConnKind::Terminal), Err(Deny::ViewOnly));
        assert_eq!(
            grant(Tier::View, ConnKind::TerminalAdmin),
            Err(Deny::ViewOnly)
        );
    }

    #[test]
    fn tunnels_camera_and_rdp_are_disabled_for_both() {
        for tier in [Tier::View, Tier::Control] {
            for kind in [ConnKind::PortForward, ConnKind::ViewCamera, ConnKind::Rdp] {
                assert_eq!(grant(tier, kind), Err(Deny::Disabled), "{tier:?} {kind:?}");
            }
        }
    }

    #[test]
    fn control_desktop() {
        let g = grant(Tier::Control, ConnKind::Desktop).unwrap();
        assert!(g.keyboard && g.clipboard && g.audio && g.file && g.restart);
        assert!(!g.block_input && !g.privacy_mode && !g.recording && !g.terminal);
    }

    #[test]
    fn control_terminal_only_as_admin() {
        assert_eq!(
            grant(Tier::Control, ConnKind::Terminal),
            Err(Deny::Disabled)
        );
        let g = grant(Tier::Control, ConnKind::TerminalAdmin).unwrap();
        assert!(g.terminal);
        assert!(!g.keyboard && !g.file && !g.block_input && !g.privacy_mode);
    }

    #[test]
    fn control_file_transfer_is_files_only() {
        let g = grant(Tier::Control, ConnKind::FileTransfer).unwrap();
        assert!(g.file);
        assert!(!g.keyboard && !g.terminal && !g.block_input && !g.privacy_mode);
    }

    #[test]
    fn never_block_input_privacy_or_recording() {
        for tier in [Tier::View, Tier::Control] {
            for kind in KINDS {
                if let Ok(g) = grant(tier, kind) {
                    assert!(!g.block_input && !g.privacy_mode && !g.recording);
                }
            }
        }
    }

    #[test]
    fn tiers() {
        assert_eq!(tier_for(true, true), Some(Tier::Control));
        assert_eq!(tier_for(true, false), Some(Tier::Control));
        assert_eq!(tier_for(false, true), Some(Tier::View));
        assert_eq!(tier_for(false, false), None);
    }

    #[test]
    fn login_without_a_station_password_is_refused() {
        for kind in KINDS {
            assert_eq!(login_grant(None, kind), Err(Deny::Disabled), "{kind:?}");
            assert_eq!(
                login_grant(Some(Tier::Control), kind),
                grant(Tier::Control, kind)
            );
        }
    }

    #[test]
    fn view_password_passes_the_permanent_password_gate() {
        // Permanent passwords allowed: as `tier_for`.
        assert_eq!(tier_for_login(true, true, true), Some(Tier::Control));
        assert_eq!(tier_for_login(true, false, true), Some(Tier::View));
        assert_eq!(tier_for_login(true, false, false), None);
        // Not allowed for this login: the view password counts for nothing. A control match
        // can then only come from upstream's own checks (temporary password), which already
        // applied the gate.
        assert_eq!(tier_for_login(false, false, true), None);
        assert_eq!(tier_for_login(false, true, true), Some(Tier::Control));
        assert_eq!(tier_for_login(false, true, false), Some(Tier::Control));
    }

    #[test]
    fn remote_printer_is_never_granted() {
        for tier in [Tier::View, Tier::Control] {
            for kind in KINDS {
                if let Ok(g) = grant(tier, kind) {
                    assert!(!g.remote_printer, "{tier:?} {kind:?}");
                    assert!(!g.allows("remote_printer"));
                }
            }
        }
    }

    /// Every feature upstream gates with `Connection::permission(option, ..)` / control
    /// permissions, and what each tier gets on a desktop login.
    #[test]
    fn option_gate_decision_table() {
        let view = grant(Tier::View, ConnKind::Desktop).unwrap();
        let control = grant(Tier::Control, ConnKind::Desktop).unwrap();
        let admin_terminal = grant(Tier::Control, ConnKind::TerminalAdmin).unwrap();
        let control_files = grant(Tier::Control, ConnKind::FileTransfer).unwrap();
        //  option                    view   control  terminal-admin  control file transfer
        let table: [(&str, bool, bool, bool, bool); 12] = [
            ("enable-keyboard", false, true, false, false),
            ("enable-clipboard", false, true, false, false),
            ("enable-audio", false, true, false, false),
            ("enable-file-transfer", false, true, false, true),
            ("enable-remote-restart", false, true, false, false),
            ("enable-record-session", false, false, false, false),
            ("enable-block-input", false, false, false, false),
            ("enable-privacy-mode", false, false, false, false),
            ("enable-terminal", false, false, true, false),
            ("enable-remote-printer", false, false, false, false),
            ("enable-camera", false, false, false, false),
            ("enable-tunnel", false, false, false, false),
        ];
        for (option, v, c, t, f) in table {
            assert_eq!(option_allowed(Some(&view), option), v, "view {option}");
            assert_eq!(
                option_allowed(Some(&control), option),
                c,
                "control {option}"
            );
            assert_eq!(
                option_allowed(Some(&admin_terminal), option),
                t,
                "terminal {option}"
            );
            assert_eq!(
                option_allowed(Some(&control_files), option),
                f,
                "files {option}"
            );
            assert!(!option_allowed(None, option), "unauthorised {option}");
        }
        assert!(!option_allowed(Some(&control), "enable-unknown"));
        assert!(!option_allowed(Some(&control), ""));
    }

    #[test]
    fn terminal_kind() {
        assert_eq!(ConnKind::terminal(true), ConnKind::TerminalAdmin);
        assert_eq!(ConnKind::terminal(false), ConnKind::Terminal);
    }

    #[test]
    fn deny_keys_exist_in_every_language() {
        for deny in [Deny::ViewOnly, Deny::Disabled] {
            let key = deny.message_key();
            for (lang, json) in [
                ("ru", crate::lang::RU),
                ("kk", crate::lang::KK),
                ("en", crate::lang::EN),
            ] {
                assert!(json.contains(&format!("\"{key}\"")), "{lang}: {key}");
            }
        }
    }

    #[test]
    fn connection_manager_can_lower_but_not_raise_past_the_grant() {
        let view = grant(Tier::View, ConnKind::Desktop).unwrap();
        let control = grant(Tier::Control, ConnKind::Desktop).unwrap();
        // Lowering is always allowed, even before authorisation.
        assert!(switch_allowed(None, "keyboard", false));
        assert!(switch_allowed(Some(&view), "keyboard", false));
        // Raising needs the grant.
        assert!(!switch_allowed(None, "keyboard", true));
        assert!(!switch_allowed(Some(&view), "keyboard", true));
        assert!(!switch_allowed(Some(&view), "file", true));
        assert!(switch_allowed(Some(&control), "keyboard", true));
        assert!(switch_allowed(Some(&control), "file", true));
        assert!(!switch_allowed(Some(&control), "block_input", true));
        assert!(!switch_allowed(Some(&control), "privacy_mode", true));
        assert!(!switch_allowed(Some(&control), "recording", true));
        assert!(!switch_allowed(Some(&control), "unknown", true));
    }
}
