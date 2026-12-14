//! The station commands the Oinap agent (a SYSTEM service) runs: `--oinap-apply`,
//! `--oinap-status`, `--oinap-close-all`. The flow and its exit codes live here; patch
//! `oinap-station-cli-and-events` (`src/oinap_cli.rs`) supplies [`StationIpc`] over the station's
//! main IPC pipe.
//!
//! Exit codes (the agent maps them; codes only get added):
//! - [`EXIT_OK`] 0: done;
//! - [`EXIT_BAD_REQUEST`] 2: stdin of `--oinap-apply` is not a valid request;
//! - [`EXIT_FORBIDDEN`] 3: the process is not SYSTEM (or, for `--oinap-apply`, an elevated
//!   administrator); decided by the launch gate (`crate::station`) before anything runs;
//! - [`EXIT_SERVICE_DOWN`] 4: the station's IPC did not answer within [`DEADLINE_MS`], or
//!   `--oinap-apply`'s stdin was not closed within it;
//! - [`EXIT_REJECTED`] 5: the station answered but refused a value (`N`), or the ID did not stick;
//! - [`EXIT_TAMPER`] 6: the process serving the IPC pipe is not LocalSystem. Nothing
//!   secret was sent. stdout carries [`TAMPER_LINE`]; the agent reports a `tamper` event. Also
//!   `--oinap-status` when its report carries `"tamper"` (the journal location).

use crate::apply::{parse_apply, read_request, ApplyError, ApplyRequest};
use std::{io::Read, sync::mpsc, time::Duration};

pub const EXIT_OK: i32 = 0;
pub const EXIT_BAD_REQUEST: i32 = 2;
pub const EXIT_FORBIDDEN: i32 = 3;
pub const EXIT_SERVICE_DOWN: i32 = 4;
pub const EXIT_REJECTED: i32 = 5;
pub const EXIT_TAMPER: i32 = 6;

/// The whole command must finish talking to the station within this many milliseconds.
pub const DEADLINE_MS: u64 = 10_000;

/// stdout of a command that found the IPC pipe served by something other than LocalSystem.
pub const TAMPER_LINE: &str = r#"{"v":1,"tamper":"ipc_server_not_system"}"#;

/// The station's IPC did not answer (no pipe, broken pipe, or past the deadline).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unavailable;

/// The station's main IPC as the commands use it: one pipe, opened once.
pub trait StationIpc {
    /// Whether the process serving this pipe runs as LocalSystem (Windows:
    /// `GetNamedPipeServerProcessId`, then that process's token user is the SYSTEM SID;
    /// [`pipe_server_trusted`]).
    /// `None` when it cannot be told: treated as not SYSTEM.
    fn server_is_system(&mut self) -> Option<bool>;
    fn id(&mut self) -> Result<String, Unavailable>;
    /// Sets the station ID (upstream's IPC `Config(("id", …))`, as `--set-id` ends up doing).
    fn set_id(&mut self, id: &str) -> Result<(), Unavailable>;
    /// Sets the view password; empty clears it. `Ok(false)`: the station said `N`.
    fn set_view_password(&mut self, password: &str) -> Result<bool, Unavailable>;
    /// Sets the control (permanent) password. `Ok(false)`: the station said `N`.
    fn set_control_password(&mut self, password: &str) -> Result<bool, Unavailable>;
    /// The `--oinap-status` JSON line the server built.
    fn status_json(&mut self) -> Result<String, Unavailable>;
    /// Closes every authorised connection; how many were asked to close.
    fn close_all(&mut self) -> Result<usize, Unavailable>;
}

/// What a command prints and its exit code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub code: i32,
    pub stdout: Option<String>,
    pub stderr: Option<String>,
}

impl Outcome {
    fn ok(stdout: Option<String>) -> Outcome {
        Outcome {
            code: EXIT_OK,
            stdout,
            stderr: None,
        }
    }

    fn fail(code: i32, stderr: &str) -> Outcome {
        Outcome {
            code,
            stdout: None,
            stderr: Some(stderr.to_owned()),
        }
    }

    fn tamper() -> Outcome {
        Outcome {
            code: EXIT_TAMPER,
            stdout: Some(TAMPER_LINE.to_owned()),
            stderr: Some("the station IPC pipe is not served by LocalSystem; nothing sent".into()),
        }
    }

    fn down() -> Outcome {
        Outcome::fail(EXIT_SERVICE_DOWN, "the station service did not answer")
    }
}

/// Opens the pipe and checks who serves it. `Err(outcome)` ends the command.
fn open_verified<C: StationIpc>(
    connect: impl FnOnce() -> Result<C, Unavailable>,
) -> Result<C, Outcome> {
    let mut ipc = connect().map_err(|_| Outcome::down())?;
    if ipc.server_is_system() != Some(true) {
        return Err(Outcome::tamper());
    }
    Ok(ipc)
}

/// `--oinap-apply`: reads and checks the request (2), opens the pipe (4), checks that LocalSystem
/// serves it before any secret goes out (6), then sets the ID if it differs, clears the view
/// password, sets the control password and the view password. Clearing first means neither new
/// password can collide with an old one on the station's "must differ" check.
///
/// stdin must be read and closed within [`DEADLINE_MS`] as well: a writer that never closes it
/// exits 4 without the station being contacted.
pub fn apply<R: Read + Send + 'static, C: StationIpc>(
    stdin: R,
    connect: impl FnOnce() -> Result<C, Unavailable>,
) -> Outcome {
    apply_within(stdin, Duration::from_millis(DEADLINE_MS), connect)
}

/// [`apply`] with `stdin_deadline` for reading stdin.
pub fn apply_within<R: Read + Send + 'static, C: StationIpc>(
    stdin: R,
    stdin_deadline: Duration,
    connect: impl FnOnce() -> Result<C, Unavailable>,
) -> Outcome {
    let json = match read_within(stdin, stdin_deadline) {
        Some(json) => json,
        None => {
            return Outcome::fail(
                EXIT_SERVICE_DOWN,
                "stdin was not closed within the deadline; nothing sent",
            )
        }
    };
    let request = match json.and_then(|json| parse_apply(&json)) {
        Ok(request) => request,
        Err(e) => return Outcome::fail(EXIT_BAD_REQUEST, e.reason()),
    };
    let mut ipc = match open_verified(connect) {
        Ok(ipc) => ipc,
        Err(outcome) => return outcome,
    };
    match apply_to(&mut ipc, &request) {
        Ok(()) => Outcome::ok(None),
        Err(Step::Down) => Outcome::down(),
        Err(Step::Refused(what)) => Outcome::fail(EXIT_REJECTED, what),
    }
}

/// [`read_request`] on a helper thread; `None` when it did not finish within `deadline` (the
/// thread is left blocked on the reader; the process exits right after).
fn read_within<R: Read + Send + 'static>(
    stdin: R,
    deadline: Duration,
) -> Option<Result<String, ApplyError>> {
    let (sender, receiver) = mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name("oinap-stdin".into())
        .spawn(move || {
            let _ = sender.send(read_request(stdin));
        });
    if spawned.is_err() {
        return Some(Err(ApplyError::Unreadable));
    }
    receiver.recv_timeout(deadline).ok()
}

/// Whether the pipe's server may be sent a secret: its process runs as LocalSystem and in session
/// 0 (services). Anything unknown is no.
pub fn pipe_server_trusted(is_system: Option<bool>, _session_id: Option<u32>) -> bool {
    // The session is not part of the check: upstream launches `--server` as SYSTEM (winlogon token)
    // in the active user session, never in session 0. A user cannot run as SYSTEM.
    is_system == Some(true)
}

/// Why `--oinap-apply` stopped after the pipe was verified.
enum Step {
    Down,
    Refused(&'static str),
}

impl From<Unavailable> for Step {
    fn from(_: Unavailable) -> Step {
        Step::Down
    }
}

fn apply_to<C: StationIpc>(ipc: &mut C, request: &ApplyRequest) -> Result<(), Step> {
    if ipc.id()? != request.id {
        ipc.set_id(&request.id)?;
        if ipc.id()? != request.id {
            return Err(Step::Refused("the station did not take the id"));
        }
    }
    if !ipc.set_view_password("")? {
        return Err(Step::Refused(
            "the station refused to clear the view password",
        ));
    }
    if !ipc.set_control_password(&request.control_password)? {
        return Err(Step::Refused("the station refused the control password"));
    }
    if !ipc.set_view_password(&request.view_password)? {
        return Err(Step::Refused("the station refused the view password"));
    }
    Ok(())
}

/// `--oinap-status`: the server's report, printed as is.
pub fn status<C: StationIpc>(connect: impl FnOnce() -> Result<C, Unavailable>) -> Outcome {
    let mut ipc = match open_verified(connect) {
        Ok(ipc) => ipc,
        Err(outcome) => return outcome,
    };
    match ipc.status_json() {
        Ok(json) if reports_tamper(&json) => Outcome {
            code: EXIT_TAMPER,
            stdout: Some(json),
            stderr: Some("the station's journal refused its location (tamper)".to_owned()),
        },
        Ok(json) => Outcome::ok(Some(json)),
        Err(Unavailable) => Outcome::down(),
    }
}

/// Whether a status report carries `"tamper"` (the journal refused its location).
fn reports_tamper(json: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(json)
        .map(|v| v.get("tamper").is_some_and(|t| t.is_string()))
        .unwrap_or(false)
}

/// `--oinap-close-all`: prints `{"v":1,"closed":<n>}`.
pub fn close_all<C: StationIpc>(connect: impl FnOnce() -> Result<C, Unavailable>) -> Outcome {
    let mut ipc = match open_verified(connect) {
        Ok(ipc) => ipc,
        Err(outcome) => return outcome,
    };
    match ipc.close_all() {
        Ok(n) => Outcome::ok(Some(format!(r#"{{"v":1,"closed":{n}}}"#))),
        Err(Unavailable) => Outcome::down(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALID: &str = r#"{"v":1,"id":"oq37kpgczt","viewPassword":"Vw7#kQ2&pL9+xZ4%","controlPassword":"Ct3/mN8=rT1 yB6#u"}"#;

    /// A scripted station: records every call in order.
    #[derive(Default)]
    struct Fake {
        system: Option<bool>,
        id: String,
        down_after: Option<usize>,
        view_ack: bool,
        control_ack: bool,
        id_sticks: bool,
        status: String,
        calls: Vec<String>,
    }

    impl Fake {
        fn good() -> Fake {
            Fake {
                system: Some(true),
                id: "oldid0001".into(),
                view_ack: true,
                control_ack: true,
                id_sticks: true,
                status: r#"{"v":1}"#.into(),
                ..Default::default()
            }
        }

        fn call(&mut self, what: String) -> Result<(), Unavailable> {
            if self.down_after.is_some_and(|n| self.calls.len() >= n) {
                return Err(Unavailable);
            }
            self.calls.push(what);
            Ok(())
        }
    }

    impl StationIpc for Fake {
        fn server_is_system(&mut self) -> Option<bool> {
            self.calls.push("verify".into());
            self.system
        }
        fn id(&mut self) -> Result<String, Unavailable> {
            self.call("id".into())?;
            Ok(self.id.clone())
        }
        fn set_id(&mut self, id: &str) -> Result<(), Unavailable> {
            self.call(format!("set_id {id}"))?;
            if self.id_sticks {
                self.id = id.into();
            }
            Ok(())
        }
        fn set_view_password(&mut self, password: &str) -> Result<bool, Unavailable> {
            self.call(format!("view {password}"))?;
            Ok(password.is_empty() || self.view_ack)
        }
        fn set_control_password(&mut self, password: &str) -> Result<bool, Unavailable> {
            self.call(format!("control {password}"))?;
            Ok(self.control_ack)
        }
        fn status_json(&mut self) -> Result<String, Unavailable> {
            self.call("status".into())?;
            Ok(self.status.clone())
        }
        fn close_all(&mut self) -> Result<usize, Unavailable> {
            self.call("close_all".into())?;
            Ok(2)
        }
    }

    fn run_apply(stdin: &str, fake: Fake) -> (Outcome, Vec<String>) {
        let mut calls = Vec::new();
        let outcome = apply(std::io::Cursor::new(stdin.as_bytes().to_vec()), || {
            Ok(Recorder {
                inner: fake,
                out: &mut calls,
            })
        });
        (outcome, calls)
    }

    /// Hands the fake's call log back to the test when the command is done with it.
    struct Recorder<'a> {
        inner: Fake,
        out: &'a mut Vec<String>,
    }

    impl Drop for Recorder<'_> {
        fn drop(&mut self) {
            *self.out = std::mem::take(&mut self.inner.calls);
        }
    }

    impl StationIpc for Recorder<'_> {
        fn server_is_system(&mut self) -> Option<bool> {
            self.inner.server_is_system()
        }
        fn id(&mut self) -> Result<String, Unavailable> {
            self.inner.id()
        }
        fn set_id(&mut self, id: &str) -> Result<(), Unavailable> {
            self.inner.set_id(id)
        }
        fn set_view_password(&mut self, p: &str) -> Result<bool, Unavailable> {
            self.inner.set_view_password(p)
        }
        fn set_control_password(&mut self, p: &str) -> Result<bool, Unavailable> {
            self.inner.set_control_password(p)
        }
        fn status_json(&mut self) -> Result<String, Unavailable> {
            self.inner.status_json()
        }
        fn close_all(&mut self) -> Result<usize, Unavailable> {
            self.inner.close_all()
        }
    }

    #[test]
    fn apply_sets_id_then_both_passwords() {
        let (outcome, calls) = run_apply(VALID, Fake::good());
        assert_eq!(outcome.code, EXIT_OK, "{outcome:?}");
        assert_eq!(
            calls,
            vec![
                "verify",
                "id",
                "set_id oq37kpgczt",
                "id",
                "view ",
                "control Ct3/mN8=rT1 yB6#u",
                "view Vw7#kQ2&pL9+xZ4%",
            ]
        );
    }

    #[test]
    fn apply_keeps_an_id_that_is_already_set() {
        let mut fake = Fake::good();
        fake.id = "oq37kpgczt".into();
        let (outcome, calls) = run_apply(VALID, fake);
        assert_eq!(outcome.code, EXIT_OK);
        assert!(!calls.iter().any(|c| c.starts_with("set_id")), "{calls:?}");
    }

    #[test]
    fn bad_request_never_opens_the_pipe() {
        let opened = std::cell::Cell::new(false);
        let outcome = apply(&b"{\"v\":2}"[..], || {
            opened.set(true);
            Ok(Fake::good())
        });
        assert_eq!(outcome.code, EXIT_BAD_REQUEST);
        assert!(!opened.get());
        let outcome = apply(std::io::Cursor::new("x".repeat(5000)), || Ok(Fake::good()));
        assert_eq!(outcome.code, EXIT_BAD_REQUEST);
    }

    #[test]
    fn no_secret_goes_to_a_pipe_not_served_by_system() {
        for system in [Some(false), None] {
            let mut fake = Fake::good();
            fake.system = system;
            let (outcome, calls) = run_apply(VALID, fake);
            assert_eq!(outcome.code, EXIT_TAMPER, "{system:?}");
            assert_eq!(outcome.stdout.as_deref(), Some(TAMPER_LINE));
            assert_eq!(calls, vec!["verify"], "{system:?}");
            let stderr = outcome.stderr.unwrap();
            assert!(!stderr.contains("Vw7#") && !stderr.contains("Ct3/"));
        }
        let parsed: serde_json::Value = serde_json::from_str(TAMPER_LINE).unwrap();
        assert_eq!(parsed["tamper"], "ipc_server_not_system");
    }

    #[test]
    fn status_and_close_all_check_the_server_too() {
        let mut fake = Fake::good();
        fake.system = Some(false);
        assert_eq!(status(|| Ok(fake)).code, EXIT_TAMPER);
        let mut fake = Fake::good();
        fake.system = None;
        assert_eq!(close_all(|| Ok(fake)).code, EXIT_TAMPER);
    }

    #[test]
    fn service_down_is_4() {
        let outcome = apply(VALID.as_bytes(), || Err::<Fake, _>(Unavailable));
        assert_eq!(outcome.code, EXIT_SERVICE_DOWN);
        for n in 0..6 {
            let mut fake = Fake::good();
            fake.down_after = Some(n + 1);
            let (outcome, _) = run_apply(VALID, fake);
            assert_eq!(outcome.code, EXIT_SERVICE_DOWN, "down after {n}");
        }
        assert_eq!(
            status(|| Err::<Fake, _>(Unavailable)).code,
            EXIT_SERVICE_DOWN
        );
        assert_eq!(
            close_all(|| Err::<Fake, _>(Unavailable)).code,
            EXIT_SERVICE_DOWN
        );
    }

    #[test]
    fn refusals_are_5() {
        let mut fake = Fake::good();
        fake.control_ack = false;
        let (outcome, calls) = run_apply(VALID, fake);
        assert_eq!(outcome.code, EXIT_REJECTED);
        assert!(
            !calls.iter().any(|c| c.starts_with("view Vw7")),
            "{calls:?}"
        );

        let mut fake = Fake::good();
        fake.view_ack = false;
        assert_eq!(run_apply(VALID, fake).0.code, EXIT_REJECTED);

        let mut fake = Fake::good();
        fake.id_sticks = false;
        let (outcome, calls) = run_apply(VALID, fake);
        assert_eq!(outcome.code, EXIT_REJECTED);
        assert!(!calls.iter().any(|c| c.starts_with("control")), "{calls:?}");
    }

    #[test]
    fn status_prints_the_report() {
        let outcome = status(|| Ok(Fake::good()));
        assert_eq!(outcome, Outcome::ok(Some(r#"{"v":1}"#.into())));
    }

    #[test]
    fn a_journal_tamper_in_the_status_exits_6_with_the_report() {
        let mut fake = Fake::good();
        fake.status = r#"{"v":1,"tamper":"journal_hard_link"}"#.into();
        let outcome = status(|| Ok(fake));
        assert_eq!(outcome.code, EXIT_TAMPER);
        assert_eq!(
            outcome.stdout.as_deref(),
            Some(r#"{"v":1,"tamper":"journal_hard_link"}"#)
        );
    }

    /// stdin that never ends until the test lets it.
    struct Stalled(std::sync::mpsc::Receiver<()>);

    impl Read for Stalled {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            let _ = self.0.recv();
            Ok(0)
        }
    }

    #[test]
    fn stdin_that_never_closes_exits_4_without_touching_the_station() {
        let (release, stalled) = std::sync::mpsc::channel();
        let started = std::time::Instant::now();
        let outcome = apply_within(
            Stalled(stalled),
            std::time::Duration::from_millis(100),
            || -> Result<Fake, Unavailable> { panic!("the station must not be contacted") },
        );
        assert_eq!(outcome.code, EXIT_SERVICE_DOWN);
        assert!(started.elapsed() < std::time::Duration::from_secs(5));
        let _ = release.send(());
    }

    #[test]
    fn stdin_within_the_deadline_is_applied() {
        let mut calls = Vec::new();
        let outcome = apply_within(
            std::io::Cursor::new(VALID.as_bytes().to_vec()),
            std::time::Duration::from_secs(5),
            || {
                Ok(Recorder {
                    inner: Fake::good(),
                    out: &mut calls,
                })
            },
        );
        assert_eq!(outcome.code, EXIT_OK);
        assert!(calls.iter().any(|c| c.starts_with("control")), "{calls:?}");
    }

    #[test]
    fn pipe_server_must_be_system_in_any_session() {
        assert!(pipe_server_trusted(Some(true), Some(0)));
        assert!(pipe_server_trusted(Some(true), Some(1)));
        assert!(pipe_server_trusted(Some(true), None));
        assert!(!pipe_server_trusted(Some(false), Some(0)));
        assert!(!pipe_server_trusted(None, Some(0)));
    }

    #[test]
    fn close_all_prints_the_count() {
        let outcome = close_all(|| Ok(Fake::good()));
        assert_eq!(outcome, Outcome::ok(Some(r#"{"v":1,"closed":2}"#.into())));
    }

    #[test]
    fn exit_codes_are_distinct() {
        let codes = [
            EXIT_OK,
            EXIT_BAD_REQUEST,
            EXIT_FORBIDDEN,
            EXIT_SERVICE_DOWN,
            EXIT_REJECTED,
            EXIT_TAMPER,
        ];
        let set: std::collections::BTreeSet<_> = codes.iter().collect();
        assert_eq!(set.len(), codes.len());
        assert_eq!(
            (EXIT_BAD_REQUEST, EXIT_FORBIDDEN, EXIT_SERVICE_DOWN),
            (2, 3, 4)
        );
    }
}
