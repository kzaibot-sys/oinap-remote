//! Oinap Remote station: the commands the Oinap agent (a SYSTEM service) runs, both ends.
//!
//! - In the command's process (`OinapRemote.exe --oinap-apply | --oinap-status |
//!   --oinap-close-all`, dispatched from `core_main` after the launch gate checked the exact
//!   argument list and the token): [`run`] drives `oinap::cli` over the station's main IPC pipe
//!   ([`PipeClient`]). Before anything is sent, the process serving the pipe must be LocalSystem
//!   (`GetNamedPipeServerProcessId`, then that process's token user;
//!   the session is not checked); otherwise the command exits with `oinap::cli::EXIT_TAMPER`
//!   and sends nothing.
//! - In the server process (the main IPC server, `ipc.rs` `oinap_agent_request`): [`status_json`]
//!   and [`close_all_connections`].
//!
//! The decisions (exit codes, order of the steps, what is sent when) are in `libs/oinap` and tested
//! there; this file only moves data. Passwords never reach a log line.

use crate::ipc::{self, Data, OinapIpc};
use hbb_common::{
    config::{self, Config},
    log,
    tokio::{runtime::Runtime, time::timeout},
};
use oinap::{
    cli::{Outcome, StationIpc, Unavailable},
    station::Launch,
};
use std::{
    io::Write,
    time::{Duration, Instant},
};

/// Runs the agent command `args` is (exactly `--oinap-apply`, `--oinap-status` or
/// `--oinap-close-all`); its exit code. `None`: not an agent command. Called on the station only.
pub fn run(args: &[String]) -> Option<i32> {
    let outcome = match oinap::station::launch_command(args)? {
        Launch::OinapApply => oinap::cli::apply(std::io::stdin(), PipeClient::connect),
        Launch::OinapStatus => oinap::cli::status(PipeClient::connect),
        Launch::OinapCloseAll => oinap::cli::close_all(PipeClient::connect),
        _ => return None,
    };
    report(&args[0], &outcome);
    Some(outcome.code)
}

/// Prints the outcome (stdout for the agent, stderr and the log for people).
fn report(command: &str, outcome: &Outcome) {
    if let Some(line) = &outcome.stdout {
        let mut out = std::io::stdout().lock();
        let _ = writeln!(out, "{line}");
        let _ = out.flush();
    }
    match &outcome.stderr {
        Some(reason) => {
            let _ = writeln!(std::io::stderr(), "{reason}");
            log::warn!("{} exit {}: {}", command, outcome.code, reason);
        }
        None => log::info!("{} exit {}", command, outcome.code),
    }
}

/// The station's main IPC pipe, opened once for the whole command, which must finish within
/// `oinap::cli::DEADLINE_MS`.
struct PipeClient {
    runtime: Runtime,
    conn: ipc::ConnectionTmpl<parity_tokio_ipc::ConnectionClient>,
    deadline: Instant,
}

impl PipeClient {
    fn connect() -> Result<PipeClient, Unavailable> {
        let deadline = Instant::now() + Duration::from_millis(oinap::cli::DEADLINE_MS);
        let runtime = hbb_common::tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|err| {
                log::error!("Oinap command: no async runtime: {}", err);
                Unavailable
            })?;
        let conn = runtime
            .block_on(ipc::connect(oinap::cli::DEADLINE_MS, ""))
            .map_err(|err| {
                log::warn!("Oinap command: station IPC unavailable: {}", err);
                Unavailable
            })?;
        Ok(PipeClient {
            runtime,
            conn,
            deadline,
        })
    }

    fn remaining(&self) -> Result<Duration, Unavailable> {
        let left = self.deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            Err(Unavailable)
        } else {
            Ok(left)
        }
    }

    /// Sends `data` and waits for the first message `pick` accepts. Other messages are skipped.
    fn request<T>(
        &mut self,
        data: &Data,
        mut pick: impl FnMut(Data) -> Option<T>,
    ) -> Result<T, Unavailable> {
        let left = self.remaining()?;
        let PipeClient { runtime, conn, .. } = self;
        runtime.block_on(async {
            // No `?` inside the async blocks: their result type comes from the returns.
            let exchange = async {
                if conn.send(data).await.is_err() {
                    return Err(Unavailable);
                }
                loop {
                    match conn.next().await {
                        Ok(Some(reply)) => {
                            if let Some(value) = pick(reply) {
                                return Ok(value);
                            }
                        }
                        Ok(None) => {}
                        Err(_) => return Err(Unavailable),
                    }
                }
            };
            match timeout(left, exchange).await {
                Ok(result) => result,
                Err(_) => Err(Unavailable),
            }
        })
    }

    /// Sends `data`, which gets no answer.
    fn send(&mut self, data: &Data) -> Result<(), Unavailable> {
        let left = self.remaining()?;
        let PipeClient { runtime, conn, .. } = self;
        runtime.block_on(async {
            match timeout(left, conn.send(data)).await {
                Ok(Ok(())) => Ok(()),
                _ => Err(Unavailable),
            }
        })
    }

    /// A `Config((name, Some(value)))` write answered with `Config((name, Some("Y" | "N")))`.
    fn acked_config_write(&mut self, name: &str, value: &str) -> Result<bool, Unavailable> {
        self.request(
            &Data::Config((name.to_owned(), Some(value.to_owned()))),
            |reply| match reply {
                Data::Config((n, Some(ack))) if n == name => Some(ack == "Y"),
                _ => None,
            },
        )
    }
}

impl StationIpc for PipeClient {
    fn server_is_system(&mut self) -> Option<bool> {
        #[cfg(windows)]
        {
            let pid = self.conn.oinap_server_pid()?;
            let system = crate::platform::windows::is_process_running_as_system(pid).ok();
            let session = self.conn.oinap_server_session_id();
            log::info!("oinap: pipe server pid={pid} system={system:?} session={session:?}");
            Some(oinap::cli::pipe_server_trusted(system, session))
        }
        #[cfg(not(windows))]
        {
            // The station is a Windows build; elsewhere the pipe server cannot be vouched for.
            None
        }
    }

    fn id(&mut self) -> Result<String, Unavailable> {
        self.request(
            &Data::Config(("id".to_owned(), None)),
            |reply| match reply {
                Data::Config((name, Some(id))) if name == "id" => Some(id),
                _ => None,
            },
        )
    }

    fn set_id(&mut self, id: &str) -> Result<(), Unavailable> {
        self.send(&Data::Config(("id".to_owned(), Some(id.to_owned()))))
    }

    fn set_view_password(&mut self, password: &str) -> Result<bool, Unavailable> {
        self.acked_config_write(oinap::grant::VIEW_PASSWORD_OPTION, password)
    }

    fn set_control_password(&mut self, password: &str) -> Result<bool, Unavailable> {
        self.request(
            &Data::Oinap(OinapIpc::ControlPassword(password.to_owned())),
            |reply| match reply {
                Data::Oinap(OinapIpc::Ack(ok)) => Some(ok),
                _ => None,
            },
        )
    }

    fn status_json(&mut self) -> Result<String, Unavailable> {
        self.request(&Data::Oinap(OinapIpc::Status(None)), |reply| match reply {
            Data::Oinap(OinapIpc::Status(Some(json))) => Some(json),
            _ => None,
        })
    }

    fn close_all(&mut self) -> Result<usize, Unavailable> {
        self.request(
            &Data::Oinap(OinapIpc::CloseAll(None)),
            |reply| match reply {
                Data::Oinap(OinapIpc::CloseAll(Some(n))) => Some(n),
                _ => None,
            },
        )
    }
}

/// Server side of `--oinap-status`: the report as one JSON line.
pub(crate) fn status_json() -> String {
    let authorised: Vec<i32> = crate::server::AUTHED_CONNS
        .lock()
        .unwrap()
        .iter()
        .map(|c| c.conn_id)
        .collect();
    // Checked afresh on every call, reading only (a few metadata reads on the IPC task).
    let journal = oinap::status::journal_fields(
        oinap::events::recorded_tamper(),
        &oinap::events::EventLog::station().health(),
    );
    oinap::status::to_json(&oinap::status::StatusReport {
        version: oinap::update::RUNNING_VERSION.to_owned(),
        id: Config::get_id(),
        registered: oinap::status::registered(
            config::get_online_state(),
            Config::get_key_confirmed(),
        ),
        connections: oinap::status::connections(&oinap::events::open_connections(), &authorised),
        view_password_set: Config::has_oinap_view_password(),
        journal,
    })
}

/// Server side of `--oinap-close-all`: asks every authorised connection to close; how many were
/// asked.
pub(crate) fn close_all_connections() -> usize {
    let conns = crate::server::AUTHED_CONNS.lock().unwrap();
    let asked = conns
        .iter()
        .filter(|c| c.sender.send(Data::Oinap(OinapIpc::CloseAll(None))).is_ok())
        .count();
    log::info!("Oinap agent closes {} connection(s)", asked);
    asked
}
