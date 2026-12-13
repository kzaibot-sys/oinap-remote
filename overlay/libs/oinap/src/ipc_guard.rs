//! Who may change a station through its main IPC pipe.
//!
//! Upstream's Windows main pipe gives Everyone `CLIENT_ACCESS` and accepts any same-session
//! client that runs the same executable, so on a club PC the player could rewrite the ID, the
//! passwords, the proxy and every option. Patch `oinap-station-hardening` (`src/ipc.rs`) classifies
//! each request ([`IpcRequest`]), identifies the client from its process token ([`IpcPeer`],
//! never from anything the client sends), and drops the request unless [`ipc_request_allowed`].

use crate::Flavor;

/// The client of an IPC pipe, from its process token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IpcPeer {
    /// LocalSystem: the service, `--server`, the Oinap agent.
    System,
    /// An elevated member of Administrators (or root on Unix).
    Administrators,
    /// Anything else, including a token that could not be read.
    User,
}

/// A request on the main IPC pipe, as far as the guard cares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IpcRequest<'a> {
    /// `Data::Config((name, None))`.
    ConfigRead(&'a str),
    /// `Data::Config((name, Some(_)))`: id, passwords, salt, unlock PIN, ...
    ConfigWrite(&'a str),
    /// `Data::Options(None)`.
    OptionsRead,
    /// `Data::Options(Some(_))`, including `privacy-mode-impl-key`.
    OptionsWrite,
    /// `Data::Socks(Some(_))`: reroutes the rendezvous connection.
    SocksWrite,
    /// A status query that returns no secret and changes nothing (online state, mouse time, ...).
    Status,
    /// Everything else: other writes, `SyncConfig`, `Close`, key pair and proxy reads, ...
    Other,
}

/// Config names a [`IpcPeer::User`] may read on a station. Not here, so never answered:
/// `temporary-password`, `permanent-password-storage-and-salt` (the stored hash logs in by
/// itself), `salt`, `unlock-pin`.
pub const USER_READABLE_CONFIG: &[&str] = &[
    "id",
    "permanent-password-set",
    "permanent-password-is-preset",
    "rendezvous_server",
    "rendezvous_servers",
    "fingerprint",
    "hide_cm",
    "voice-call-input",
];

/// Whether `peer` may change settings and passwords over IPC.
/// On a station only SYSTEM and elevated administrators may; on the admin flavor everyone may
/// (it is the staff member's own PC, upstream rules apply).
pub fn ipc_write_allowed(f: Flavor, peer: IpcPeer) -> bool {
    match f {
        Flavor::Admin => true,
        Flavor::Station => matches!(peer, IpcPeer::System | IpcPeer::Administrators),
    }
}

/// Whether the main IPC server should handle `req` from `peer`.
///
/// On a station a [`IpcPeer::User`] gets only what the connection manager in the player's
/// session polls: status queries, the option list and the non-secret config names in
/// [`USER_READABLE_CONFIG`]. Everything else, writes first, is dropped.
pub fn ipc_request_allowed(f: Flavor, peer: IpcPeer, req: IpcRequest<'_>) -> bool {
    if ipc_write_allowed(f, peer) {
        return true;
    }
    match req {
        IpcRequest::Status | IpcRequest::OptionsRead => true,
        IpcRequest::ConfigRead(name) => USER_READABLE_CONFIG.contains(&name),
        IpcRequest::ConfigWrite(_)
        | IpcRequest::OptionsWrite
        | IpcRequest::SocksWrite
        | IpcRequest::Other => false,
    }
}

/// Whether the main IPC server handles one of the agent's requests (`Data::Oinap`: the status
/// report, closing every connection, setting the control password). Only on a station, only from
/// SYSTEM or an elevated administrator, identified from the client's process token. Setting the
/// control password this way is the one bypass of the pinned `disable-change-permanent-password`;
/// no other path (UI, `--password`, `Config(("permanent-password", …))`) gets it.
pub fn agent_request_allowed(f: Flavor, peer: IpcPeer) -> bool {
    f == Flavor::Station && matches!(peer, IpcPeer::System | IpcPeer::Administrators)
}

/// Whether the service's `_service` pipe (Windows) handles a client `peer` that upstream's
/// session check `session_scoped_ok` accepted. That pipe takes `Close` (stops the service), `SAS`
/// and `UserSid` (moves the server to another session); upstream lets any process in the active
/// session send them. On a station only SYSTEM (the server) and elevated administrators may.
pub fn service_pipe_allowed(f: Flavor, session_scoped_ok: bool, peer: IpcPeer) -> bool {
    session_scoped_ok && ipc_write_allowed(f, peer)
}

/// The peer from a Windows client process token. `None` (token unreadable) counts as no.
pub fn peer_from_token(is_system: Option<bool>, is_elevated_admin: Option<bool>) -> IpcPeer {
    if is_system == Some(true) {
        IpcPeer::System
    } else if is_elevated_admin == Some(true) {
        IpcPeer::Administrators
    } else {
        IpcPeer::User
    }
}

/// The peer from a Unix socket peer uid: root is [`IpcPeer::System`].
pub fn peer_from_uid(uid: Option<u32>) -> IpcPeer {
    if uid == Some(0) {
        IpcPeer::System
    } else {
        IpcPeer::User
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PEERS: [IpcPeer; 3] = [IpcPeer::System, IpcPeer::Administrators, IpcPeer::User];

    /// The writes the Task 3 review found open to the player.
    fn guest_writes() -> Vec<IpcRequest<'static>> {
        vec![
            IpcRequest::ConfigWrite("id"),
            IpcRequest::ConfigWrite("salt"),
            IpcRequest::ConfigWrite("unlock-pin"),
            IpcRequest::ConfigWrite("permanent-password"),
            IpcRequest::ConfigWrite("temporary-password"),
            IpcRequest::ConfigWrite(crate::grant::VIEW_PASSWORD_OPTION),
            IpcRequest::ConfigWrite("voice-call-input"),
            IpcRequest::SocksWrite,
            IpcRequest::OptionsWrite,
            IpcRequest::Other,
        ]
    }

    #[test]
    fn service_pipe_decision_table() {
        use IpcPeer::*;
        // (flavor, upstream session check passed, peer, allowed)
        let table = [
            (Flavor::Station, true, System, true),
            (Flavor::Station, true, Administrators, true),
            (Flavor::Station, true, User, false),
            (Flavor::Station, false, System, false),
            (Flavor::Station, false, Administrators, false),
            (Flavor::Station, false, User, false),
            (Flavor::Admin, true, System, true),
            (Flavor::Admin, true, Administrators, true),
            (Flavor::Admin, true, User, true),
            (Flavor::Admin, false, System, false),
            (Flavor::Admin, false, Administrators, false),
            (Flavor::Admin, false, User, false),
        ];
        for (f, upstream, peer, allowed) in table {
            assert_eq!(
                service_pipe_allowed(f, upstream, peer),
                allowed,
                "{f:?} {upstream} {peer:?}"
            );
        }
    }

    #[test]
    fn agent_requests_only_from_system_or_admins_on_a_station() {
        use IpcPeer::*;
        let table = [
            (Flavor::Station, System, true),
            (Flavor::Station, Administrators, true),
            (Flavor::Station, User, false),
            (Flavor::Admin, System, false),
            (Flavor::Admin, Administrators, false),
            (Flavor::Admin, User, false),
        ];
        for (f, peer, allowed) in table {
            assert_eq!(agent_request_allowed(f, peer), allowed, "{f:?} {peer:?}");
        }
        // The guard drops it for a station user before it gets that far, too.
        assert!(!ipc_request_allowed(
            Flavor::Station,
            User,
            IpcRequest::Other
        ));
    }

    #[test]
    fn write_allowed_table() {
        assert!(!ipc_write_allowed(Flavor::Station, IpcPeer::User));
        assert!(ipc_write_allowed(Flavor::Station, IpcPeer::System));
        assert!(ipc_write_allowed(Flavor::Station, IpcPeer::Administrators));
        for peer in PEERS {
            assert!(ipc_write_allowed(Flavor::Admin, peer), "{peer:?}");
        }
    }

    #[test]
    fn station_refuses_guest_writes() {
        for req in guest_writes() {
            assert!(
                !ipc_request_allowed(Flavor::Station, IpcPeer::User, req),
                "{req:?}"
            );
        }
    }

    #[test]
    fn station_accepts_writes_from_system_and_admins() {
        for peer in [IpcPeer::System, IpcPeer::Administrators] {
            for req in guest_writes() {
                assert!(
                    ipc_request_allowed(Flavor::Station, peer, req),
                    "{peer:?} {req:?}"
                );
            }
        }
    }

    #[test]
    fn admin_flavor_keeps_upstream_behaviour() {
        for peer in PEERS {
            for req in guest_writes() {
                assert!(
                    ipc_request_allowed(Flavor::Admin, peer, req),
                    "{peer:?} {req:?}"
                );
            }
        }
    }

    #[test]
    fn station_guest_keeps_the_reads_the_connection_manager_needs() {
        let user = |req| ipc_request_allowed(Flavor::Station, IpcPeer::User, req);
        assert!(user(IpcRequest::Status));
        assert!(user(IpcRequest::OptionsRead));
        for name in USER_READABLE_CONFIG {
            assert!(user(IpcRequest::ConfigRead(name)), "{name}");
        }
    }

    #[test]
    fn station_guest_cannot_read_secrets() {
        for name in [
            "temporary-password",
            "permanent-password-storage-and-salt",
            "salt",
            "unlock-pin",
            crate::grant::VIEW_PASSWORD_OPTION,
            "",
            "unknown",
        ] {
            assert!(
                !ipc_request_allowed(Flavor::Station, IpcPeer::User, IpcRequest::ConfigRead(name)),
                "{name}"
            );
            assert!(ipc_request_allowed(
                Flavor::Station,
                IpcPeer::System,
                IpcRequest::ConfigRead(name)
            ));
        }
    }

    #[test]
    fn peer_identity_fails_closed() {
        assert_eq!(peer_from_token(Some(true), None), IpcPeer::System);
        assert_eq!(peer_from_token(Some(true), Some(false)), IpcPeer::System);
        assert_eq!(
            peer_from_token(Some(false), Some(true)),
            IpcPeer::Administrators
        );
        assert_eq!(peer_from_token(None, Some(true)), IpcPeer::Administrators);
        assert_eq!(peer_from_token(Some(false), Some(false)), IpcPeer::User);
        assert_eq!(peer_from_token(None, None), IpcPeer::User);
        assert_eq!(peer_from_token(Some(false), None), IpcPeer::User);
        assert_eq!(peer_from_uid(Some(0)), IpcPeer::System);
        assert_eq!(peer_from_uid(Some(1000)), IpcPeer::User);
        assert_eq!(peer_from_uid(None), IpcPeer::User);
    }
}
