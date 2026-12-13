//! The station build on the club PC: what the program does when the player starts it, and how it
//! is installed. Used by patch `oinap-station-hardening` (`src/core_main.rs`,
//! `src/platform/windows.rs`).

/// First arguments the station process runs with: the service and what it starts in the
/// player's session (`--server`, `--cm`, `--terminal-helper`, `--check-hwcodec-config`), the
/// agent's commands, and install/uninstall. Anything else, no arguments included, exits at once.
pub const LAUNCH_ARGS: &[&str] = &[
    "--service",
    "--server",
    "--cm",
    "--terminal-helper",
    "--check-hwcodec-config",
    "--service-control",
    "--silent-install",
    "--uninstall",
    "--get-id",
    "--version",
];

/// Prefix of the agent's commands (`--oinap-apply`, `--oinap-status`, ...; Task 5).
pub const OINAP_ARG_PREFIX: &str = "--oinap-";

/// Whether a station process started with first argument `first` may run.
/// `false`: the process exits with code 0 before any window opens.
pub fn launch_allowed(first: Option<&str>) -> bool {
    let Some(first) = first else {
        return false;
    };
    LAUNCH_ARGS.contains(&first)
        || first
            .strip_prefix(OINAP_ARG_PREFIX)
            .is_some_and(|rest| !rest.is_empty())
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

    #[test]
    fn player_cannot_open_the_program() {
        for first in [
            None,
            Some(""),
            Some("--password"),
            Some("--set-id"),
            Some("--option"),
            Some("--config"),
            Some("--tray"),
            Some("--install"),
            Some("--connect"),
            Some("--elevate"),
            Some("--run-as-system"),
            Some("--portable-service"),
            Some("--import-config"),
            Some("--whiteboard"),
            Some("--update"),
            Some("oinap-remote://connect?id=x"),
            Some("--SERVER"),
            Some("--server2"),
            Some("--oinap-"),
            Some("-oinap-apply"),
        ] {
            assert!(!launch_allowed(first), "{first:?}");
        }
    }

    #[test]
    fn service_and_agent_commands_run() {
        for arg in LAUNCH_ARGS {
            assert!(launch_allowed(Some(arg)), "{arg}");
        }
        for arg in ["--oinap-apply", "--oinap-status", "--oinap-close-all"] {
            assert!(launch_allowed(Some(arg)), "{arg}");
        }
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
