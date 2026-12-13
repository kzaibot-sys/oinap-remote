//! The station build on the club PC: what the program does when the player starts it, and how it
//! is installed. Used by patch `oinap-station-hardening` (`src/core_main.rs`,
//! `src/platform/windows.rs`).

use crate::ipc_guard::IpcPeer;

/// What a station process may be started as. Each command has one exact argument list
/// ([`launch_command`]); anything else, no arguments included, exits at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Launch {
    /// `--service`: the Windows service (LocalSystem).
    Service,
    /// `--server`: started by the service in the player's session, as LocalSystem.
    Server,
    /// `--check-hwcodec-config`: started by `--server` (so LocalSystem) to probe the encoders.
    CheckHwcodec,
    /// `--cm`: the connection manager window the server starts in the player's session.
    ConnectionManager,
    /// `--silent-install`: the agent installs the station.
    SilentInstall,
    /// `--uninstall`: the agent removes the station.
    Uninstall,
    /// `--get-id`: prints the station's ID.
    GetId,
    /// `--version`: prints the version.
    Version,
    /// `--oinap-apply`: the agent sets the ID and both passwords (stdin, [`crate::apply`]).
    OinapApply,
    /// `--oinap-status`: the agent reads the station's state ([`crate::status`]).
    OinapStatus,
    /// `--oinap-close-all`: the agent closes every connection.
    OinapCloseAll,
}

/// The exact argument lists (after the executable) a station runs with. There is no prefix
/// match: `--oinap-x` or `--oinap-apply --debug` is no command. `--silent-install` takes no
/// options on the station; the agent passes none.
pub const LAUNCH_SHAPES: &[(&[&str], Launch)] = &[
    (&["--service"], Launch::Service),
    (&["--server"], Launch::Server),
    (&["--check-hwcodec-config"], Launch::CheckHwcodec),
    (&["--cm"], Launch::ConnectionManager),
    (&["--silent-install"], Launch::SilentInstall),
    (&["--uninstall"], Launch::Uninstall),
    (&["--get-id"], Launch::GetId),
    (&["--version"], Launch::Version),
    (&["--oinap-apply"], Launch::OinapApply),
    (&["--oinap-status"], Launch::OinapStatus),
    (&["--oinap-close-all"], Launch::OinapCloseAll),
];

/// The command `args` (the arguments after the executable) start, if they are exactly one of
/// [`LAUNCH_SHAPES`]. An extra argument anywhere (`--server --connect X`, `--cm --file-transfer`)
/// is no command at all.
pub fn launch_command<S: AsRef<str>>(args: &[S]) -> Option<Launch> {
    LAUNCH_SHAPES.iter().find_map(|(shape, launch)| {
        (shape.len() == args.len() && shape.iter().zip(args).all(|(a, b)| *a == b.as_ref()))
            .then_some(*launch)
    })
}

impl Launch {
    /// Whether a process whose token is `token` may run this command. The service, the server
    /// and its encoder probe run only as LocalSystem (a player starting `--server` would get a
    /// second, unprivileged server); install and uninstall need an administrator. Of the agent's
    /// commands, `--oinap-apply` runs as LocalSystem or an elevated administrator (the plan's
    /// contract), `--oinap-status` and `--oinap-close-all` only as LocalSystem (the agent).
    pub fn token_allowed(self, token: IpcPeer) -> bool {
        match self {
            Launch::Service
            | Launch::Server
            | Launch::CheckHwcodec
            | Launch::OinapStatus
            | Launch::OinapCloseAll => token == IpcPeer::System,
            Launch::SilentInstall | Launch::Uninstall | Launch::OinapApply => {
                matches!(token, IpcPeer::System | IpcPeer::Administrators)
            }
            Launch::ConnectionManager | Launch::GetId | Launch::Version => true,
        }
    }

    /// One of the agent's commands (`--oinap-*`), which report a refused token as exit code 3.
    pub fn is_agent_command(self) -> bool {
        matches!(
            self,
            Launch::OinapApply | Launch::OinapStatus | Launch::OinapCloseAll
        )
    }
}

/// Whether a station process started with `args` (after the executable) by a process whose
/// token is `token` may run. `false`: it exits before any window or IPC, with
/// [`launch_refusal`]'s code.
pub fn launch_allowed<S: AsRef<str>>(args: &[S], token: IpcPeer) -> bool {
    launch_command(args).is_some_and(|launch| launch.token_allowed(token))
}

/// The exit code of a station process the launch gate stops, or `None` when it may run. An
/// agent command whose token may not run it exits with [`crate::cli::EXIT_FORBIDDEN`] (3) so the
/// agent can tell "no rights" from success; everything else exits silently with 0.
pub fn launch_refusal<S: AsRef<str>>(args: &[S], token: IpcPeer) -> Option<i32> {
    match launch_command(args) {
        Some(launch) if launch.token_allowed(token) => None,
        Some(launch) if launch.is_agent_command() => Some(crate::cli::EXIT_FORBIDDEN),
        _ => Some(0),
    }
}

/// Whether a station process that reaches the end of `core_main` without being dispatched may
/// open a window: only the connection manager. `args` as `core_main` collected them.
pub fn ui_allowed<S: AsRef<str>>(args: &[S]) -> bool {
    launch_command(args) == Some(Launch::ConnectionManager)
}

/// Whether `--service-control <operation> ...` may run. It is not a station launch shape: the
/// build without flutter handles it in `main.rs` before `core_main` (the install script calls it
/// to create or remove the service). On a station only an administrator or SYSTEM may run it.
pub fn service_control_allowed(token: IpcPeer) -> bool {
    matches!(token, IpcPeer::System | IpcPeer::Administrators)
}

/// Install directory under `program_files` (`%ProgramFiles%`): `<program_files>\Oinap\remote`.
pub fn install_dir(program_files: &str) -> String {
    format!("{}\\Oinap\\remote", program_files.trim_end_matches('\\'))
}

/// Appended to the inbound `netsh advfirewall firewall add rule` of the installer: only the
/// club's own subnet may connect directly. The outbound rule stays open (rendezvous, relay).
pub const INBOUND_FIREWALL_RULE_SUFFIX: &str = " remoteip=localsubnet";

#[cfg(test)]
mod tests {
    use super::*;

    const ALL_TOKENS: [IpcPeer; 3] = [IpcPeer::System, IpcPeer::Administrators, IpcPeer::User];

    fn allowed_for_any(args: &[&str]) -> bool {
        ALL_TOKENS.iter().any(|t| launch_allowed(args, *t))
    }

    #[test]
    fn player_cannot_open_the_program() {
        for args in [
            &[][..],
            &[""],
            &["--password", "x"],
            &["--set-id", "x"],
            &["--option", "k", "v"],
            &["--config", "x"],
            &["--tray"],
            &["--install"],
            &["--connect", "123"],
            &["--elevate"],
            &["--run-as-system"],
            &["--portable-service"],
            &["--import-config", "x"],
            &["--whiteboard"],
            &["--update"],
            &["--terminal-helper", "a", "b", "1", "1", "1"],
            &["oinap-remote://connect?id=x"],
            &["--SERVER"],
            &["--server2"],
        ] {
            assert!(!allowed_for_any(args), "{args:?}");
            assert!(!ui_allowed(args), "{args:?}");
        }
    }

    #[test]
    fn launch_gate_bypasses_are_refused() {
        for args in [
            // `--connect`, `--file-transfer`, ... are found anywhere in argv by core_main.
            &["--server", "--connect", "X"][..],
            &["--server", "--noinstall"],
            &["--cm", "--file-transfer", "X"],
            &["--cm", "--terminal-admin", "X"],
            &["--get-id", "--file-transfer", "X"],
            &["--version", "--terminal-admin", "X"],
            &["--cm", "--elevate"],
            &["--cm", "--run-as-system"],
            &["--cm", "--quick_support"],
            &["--server", "--no-server"],
            &["--silent-install", "--debug"],
            // No prefix match for agent commands, and service control is not a station command.
            &["--oinap-x"],
            &["--oinap-"],
            &["--oinap"],
            &["--oinap-apply", "--debug"],
            &["--oinap-apply", "{\"v\":1}"],
            &["--oinap-status", "--connect", "X"],
            &["--oinap-close-all", "now"],
            &["--oinap-apply", "--oinap-status"],
            &["--cm", "--oinap-apply"],
            &["--OINAP-APPLY"],
            &["--oinap-apply "],
            &["--oinap-apply="],
            &["--oinap-status2"],
            &["--service-control"],
            &["--service-control", "remove", "Oinap Remote"],
            &["\"--service-control\""],
            &["\"--cm\""],
            &[" --cm"],
            &["--cm "],
        ] {
            assert!(!allowed_for_any(args), "{args:?}");
            assert!(!ui_allowed(args), "{args:?}");
        }
    }

    #[test]
    fn launch_decision_table() {
        use IpcPeer::*;
        // (args, System, Administrators, User)
        let table: &[(&[&str], bool, bool, bool)] = &[
            (&["--service"], true, false, false),
            (&["--server"], true, false, false),
            (&["--check-hwcodec-config"], true, false, false),
            (&["--silent-install"], true, true, false),
            (&["--uninstall"], true, true, false),
            (&["--cm"], true, true, true),
            (&["--get-id"], true, true, true),
            (&["--version"], true, true, true),
            (&["--oinap-apply"], true, true, false),
            (&["--oinap-status"], true, false, false),
            (&["--oinap-close-all"], true, false, false),
        ];
        for (args, system, admins, user) in table {
            assert_eq!(launch_allowed(args, System), *system, "{args:?} System");
            assert_eq!(
                launch_allowed(args, Administrators),
                *admins,
                "{args:?} Admins"
            );
            assert_eq!(launch_allowed(args, User), *user, "{args:?} User");
        }
        assert_eq!(table.len(), LAUNCH_SHAPES.len());
    }

    #[test]
    fn refused_agent_commands_exit_3_everything_else_0() {
        use crate::cli::EXIT_FORBIDDEN;
        use IpcPeer::*;
        // (args, token, exit code; None = runs)
        let table: &[(&[&str], IpcPeer, Option<i32>)] = &[
            (&["--oinap-apply"], System, None),
            (&["--oinap-apply"], Administrators, None),
            (&["--oinap-apply"], User, Some(EXIT_FORBIDDEN)),
            (&["--oinap-status"], System, None),
            (&["--oinap-status"], Administrators, Some(EXIT_FORBIDDEN)),
            (&["--oinap-status"], User, Some(EXIT_FORBIDDEN)),
            (&["--oinap-close-all"], System, None),
            (&["--oinap-close-all"], Administrators, Some(EXIT_FORBIDDEN)),
            (&["--oinap-close-all"], User, Some(EXIT_FORBIDDEN)),
            (&["--server"], User, Some(0)),
            (&["--silent-install"], User, Some(0)),
            (&["--cm"], User, None),
            (&[], User, Some(0)),
            (&["--oinap-apply", "--debug"], System, Some(0)),
            (&["--oinap-x"], System, Some(0)),
            (&["--password", "x"], System, Some(0)),
        ];
        for (args, token, code) in table {
            assert_eq!(launch_refusal(args, *token), *code, "{args:?} {token:?}");
            assert_eq!(
                launch_allowed(args, *token),
                code.is_none(),
                "{args:?} {token:?}"
            );
        }
    }

    #[test]
    fn agent_commands_have_exact_shapes() {
        for (flag, launch) in [
            ("--oinap-apply", Launch::OinapApply),
            ("--oinap-status", Launch::OinapStatus),
            ("--oinap-close-all", Launch::OinapCloseAll),
        ] {
            assert_eq!(launch_command(&[flag]), Some(launch));
            assert!(launch.is_agent_command());
            assert_eq!(launch_command(&[flag, ""]), None);
            assert_eq!(launch_command(&["", flag]), None);
            assert!(!ui_allowed(&[flag]));
        }
        for (_, launch) in LAUNCH_SHAPES {
            let agent = matches!(
                launch,
                Launch::OinapApply | Launch::OinapStatus | Launch::OinapCloseAll
            );
            assert_eq!(launch.is_agent_command(), agent, "{launch:?}");
        }
    }

    #[test]
    fn service_control_needs_an_administrator() {
        assert!(service_control_allowed(IpcPeer::System));
        assert!(service_control_allowed(IpcPeer::Administrators));
        assert!(!service_control_allowed(IpcPeer::User));
    }

    #[test]
    fn only_the_connection_manager_opens_a_window() {
        assert!(ui_allowed(&["--cm"]));
        for (shape, launch) in LAUNCH_SHAPES {
            assert_eq!(ui_allowed(shape), *launch == Launch::ConnectionManager);
        }
        assert!(ui_allowed(&["--cm".to_owned()]));
    }

    #[test]
    fn inbound_firewall_rule_is_local_subnet_only() {
        assert_eq!(INBOUND_FIREWALL_RULE_SUFFIX, " remoteip=localsubnet");
    }

    #[test]
    fn install_dir_is_oinap_remote() {
        assert_eq!(
            install_dir("C:\\Program Files"),
            "C:\\Program Files\\Oinap\\remote"
        );
        assert_eq!(install_dir("D:\\PF\\"), "D:\\PF\\Oinap\\remote");
    }
}
