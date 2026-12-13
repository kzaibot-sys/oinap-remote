//! The station's connection journal: `C:\ProgramData\Oinap\remote\events.jsonl`.
//!
//! JSON Lines in UTF-8, one [`RemoteEvent`] per line:
//! `{"v":1,"ev":"connected"|"disconnected","connId":int,"peerId":string,"peerName":string,
//! "rid":uuid|null,"mode":"view"|"control","kind":"desktop"|"files"|"terminal",
//! "at":"yyyy-MM-ddTHH:mm:ss.fffZ"}`. Every line is flushed to disk (`sync_data`) before
//! [`EventLog::append`] returns. Before a line would take the file past [`ROTATE_BYTES`] it is
//! renamed to `events.1.jsonl` (the older `.1` is replaced).
//!
//! **Fail closed.** Patch `oinap-station-cli-and-events` (`src/server/connection.rs`) appends
//! `connected` after the password check and before the connection is authorised; when
//! [`EventLog::append`] returns `Err` the login is refused (`oinap.err.auditUnavailable`). A
//! connection nobody can see in the journal is never let in. `disconnected` is written when an
//! authorised connection ends ([`Session`]); that write can only be logged when it fails.

use crate::grant::{ConnKind, Tier};
use crate::journal_fs;
use crate::journal_guard::{checked_chain, Health, Refusal};
use crate::rid::{parse_rid, Uuid};
use std::{
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{mpsc, Mutex, OnceLock},
    time::{SystemTime, UNIX_EPOCH},
};

/// Translation key of the login error a peer gets when the journal cannot be written
/// (`lang/*.json`).
pub const AUDIT_UNAVAILABLE_KEY: &str = "oinap.err.auditUnavailable";

/// File name of the journal.
pub const FILE_NAME: &str = "events.jsonl";
/// File name the journal is rotated to.
pub const ROTATED_FILE_NAME: &str = "events.1.jsonl";
/// The journal is rotated before it would grow past 1 MiB.
pub const ROTATE_BYTES: u64 = 1024 * 1024;
/// `peerId` and `peerName` come from the client; longer values are cut to this many characters
/// so a line stays small.
pub const MAX_PEER_FIELD_CHARS: usize = 256;

/// Which password the connection presented.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    View,
    Control,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::View => "view",
            Mode::Control => "control",
        }
    }
}

impl From<Tier> for Mode {
    fn from(tier: Tier) -> Self {
        match tier {
            Tier::View => Mode::View,
            Tier::Control => Mode::Control,
        }
    }
}

/// What the connection is, as the journal and the agent know it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Desktop,
    Files,
    Terminal,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Desktop => "desktop",
            Kind::Files => "files",
            Kind::Terminal => "terminal",
        }
    }

    /// The journal kind of a login. `None` for kinds the station never lets in (port forward,
    /// camera, RDP): such a login is refused rather than journalled under a wrong kind.
    pub fn from_conn_kind(kind: ConnKind) -> Option<Kind> {
        match kind {
            ConnKind::Desktop => Some(Kind::Desktop),
            ConnKind::FileTransfer => Some(Kind::Files),
            ConnKind::Terminal | ConnKind::TerminalAdmin => Some(Kind::Terminal),
            ConnKind::PortForward | ConnKind::ViewCamera | ConnKind::Rdp => None,
        }
    }
}

/// `connected` or `disconnected`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ev {
    Connected,
    Disconnected,
}

impl Ev {
    pub fn as_str(self) -> &'static str {
        match self {
            Ev::Connected => "connected",
            Ev::Disconnected => "disconnected",
        }
    }
}

/// One line of the journal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteEvent {
    pub ev: Ev,
    pub conn_id: i32,
    pub peer_id: String,
    pub peer_name: String,
    pub rid: Option<Uuid>,
    pub mode: Mode,
    pub kind: Kind,
    /// Milliseconds since the Unix epoch, UTC.
    pub at_ms: u64,
}

impl RemoteEvent {
    /// A `connected` event for a login: `rid` from the full `peer_name` (before it is cut),
    /// `peer_id` and `peer_name` cut to [`MAX_PEER_FIELD_CHARS`], `at` now.
    pub fn connected(
        conn_id: i32,
        peer_id: &str,
        peer_name: &str,
        mode: Mode,
        kind: Kind,
    ) -> RemoteEvent {
        RemoteEvent {
            ev: Ev::Connected,
            conn_id,
            peer_id: cut(peer_id, MAX_PEER_FIELD_CHARS),
            peer_name: cut(peer_name, MAX_PEER_FIELD_CHARS),
            rid: parse_rid(peer_name),
            mode,
            kind,
            at_ms: now_ms(),
        }
    }

    /// The `disconnected` event of this connection, at now.
    pub fn disconnected(&self) -> RemoteEvent {
        RemoteEvent {
            ev: Ev::Disconnected,
            at_ms: now_ms().max(self.at_ms),
            ..self.clone()
        }
    }

    /// The JSON line, without the newline. Field order is fixed (`v`, `ev`, `connId`, ...).
    pub fn to_json(&self) -> String {
        let rid = match &self.rid {
            Some(rid) => format!("\"{rid}\""),
            None => "null".to_owned(),
        };
        format!(
            r#"{{"v":1,"ev":"{}","connId":{},"peerId":{},"peerName":{},"rid":{},"mode":"{}","kind":"{}","at":"{}"}}"#,
            self.ev.as_str(),
            self.conn_id,
            json_string(&self.peer_id),
            json_string(&self.peer_name),
            rid,
            self.mode.as_str(),
            self.kind.as_str(),
            format_at(self.at_ms)
        )
    }
}

/// `yyyy-MM-ddTHH:mm:ss.fffZ` (UTC) for milliseconds since the Unix epoch.
pub fn format_at(at_ms: u64) -> String {
    let (secs, millis) = (at_ms / 1000, at_ms % 1000);
    let (days, rem) = (secs / 86_400, secs % 86_400);
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{millis:03}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

/// The proleptic Gregorian date of `days` after 1970-01-01 (Howard Hinnant's `civil_from_days`).
fn civil_from_days(days: u64) -> (u64, u64, u64) {
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    (year, month, day)
}

/// Milliseconds since the Unix epoch now (0 if the clock is before 1970).
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// A JSON string literal for `s` (quotes and escapes included).
pub(crate) fn json_string(s: &str) -> String {
    serde_json::Value::from(s).to_string()
}

/// The first `max` characters of `s`.
fn cut(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

/// The journal directory: `%ProgramData%\Oinap\remote` on Windows (`program_data` is the value of
/// `%ProgramData%`, `C:\ProgramData` when unset), `/var/lib/oinap/remote` elsewhere.
pub fn default_dir(windows: bool, program_data: Option<&str>) -> PathBuf {
    if !windows {
        return PathBuf::from("/var/lib/oinap/remote");
    }
    let root = default_root(true, program_data);
    PathBuf::from(format!("{}\\Oinap\\remote", root.display()))
}

/// The directory the journal's checks start below ([`crate::journal_guard::checked_chain`]):
/// `%ProgramData%` (users may create folders in it, so it is not checked itself; `Oinap` and
/// `Oinap\remote` are), `/var/lib` elsewhere.
pub fn default_root(windows: bool, program_data: Option<&str>) -> PathBuf {
    if !windows {
        return PathBuf::from("/var/lib");
    }
    let base = program_data
        .map(|p| p.trim_end_matches('\\'))
        .filter(|p| !p.is_empty())
        .unwrap_or("C:\\ProgramData");
    PathBuf::from(base)
}

/// One writer at a time in this process: rotation and append must not interleave.
static WRITE_LOCK: Mutex<()> = Mutex::new(());

/// The first location refusal an append hit in this process. Never cleared but by a restart: the
/// guest can undo a junction before the agent polls, and the live check would then look clean.
static RECORDED: Mutex<Option<Refusal>> = Mutex::new(None);

/// The first refusal [`EventLog::append`] (and so `Session::open`, `Session::end`) hit since the
/// process started, for `--oinap-status` (`"tamperSource":"recorded"`).
pub fn recorded_tamper() -> Option<Refusal> {
    *RECORDED.lock().unwrap_or_else(|e| e.into_inner())
}

/// The journal in `dir`. Every directory strictly below `root` down to `dir` is created when
/// missing and checked before every append ([`crate::journal_guard`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventLog {
    root: PathBuf,
    dir: PathBuf,
}

impl EventLog {
    /// The journal in `dir`; only `dir` itself is created and checked.
    pub fn new(dir: impl Into<PathBuf>) -> EventLog {
        let dir = dir.into();
        let root = dir.parent().map(Path::to_path_buf).unwrap_or_default();
        EventLog { root, dir }
    }

    /// The journal in `dir`, checking every directory strictly below `root`.
    pub fn with_root(root: impl Into<PathBuf>, dir: impl Into<PathBuf>) -> EventLog {
        EventLog {
            root: root.into(),
            dir: dir.into(),
        }
    }

    /// The station's journal ([`default_dir`] for this OS and `%ProgramData%`), checked from
    /// `%ProgramData%\Oinap` down.
    pub fn station() -> EventLog {
        let program_data = std::env::var("ProgramData").ok();
        EventLog::with_root(
            default_root(cfg!(windows), program_data.as_deref()),
            default_dir(cfg!(windows), program_data.as_deref()),
        )
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn path(&self) -> PathBuf {
        self.dir.join(FILE_NAME)
    }

    pub fn rotated_path(&self) -> PathBuf {
        self.dir.join(ROTATED_FILE_NAME)
    }

    /// Appends `ev` as one line and flushes it to disk. `Err` when the line is not on disk, or
    /// the location was refused ([`journal_fs::refusal_of`]): the caller refuses the connection.
    /// Blocking file I/O: async callers run it on a blocking thread.
    pub fn append(&self, ev: &RemoteEvent) -> io::Result<()> {
        let mut line = ev.to_json();
        line.push('\n');
        let _guard = WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let result = self.append_locked(&line);
        if let Some(refusal) = result.as_ref().err().and_then(journal_fs::refusal_of) {
            let mut recorded = RECORDED.lock().unwrap_or_else(|e| e.into_inner());
            if recorded.is_none() {
                *recorded = Some(refusal);
            }
        }
        result
    }

    /// The location checked afresh, writing and creating nothing (`--oinap-status`).
    pub fn health(&self) -> Health {
        journal_fs::inspect(&self.root, &self.dir, &self.path())
    }

    fn append_locked(&self, line: &str) -> io::Result<()> {
        let chain = checked_chain(&self.root, &self.dir).map_err(journal_fs::refused)?;
        journal_fs::prepare_dirs(&chain).map_err(journal_fs::denied_is_tamper)?;
        let path = self.path();
        let mut opened = journal_fs::open_journal(&path).map_err(journal_fs::denied_is_tamper)?;
        if opened.len + line.len() as u64 > ROTATE_BYTES {
            // Only the handle just checked is renamed. Best effort: a reader holding the file
            // open can make the rename fail; the line is still written, and that is what the
            // connection waits for.
            if journal_fs::rotate(&opened, &path, &self.rotated_path()).is_ok() {
                drop(opened);
                opened = journal_fs::open_journal(&path).map_err(journal_fs::denied_is_tamper)?;
            }
        }
        opened.file.write_all(line.as_bytes())?;
        opened.file.sync_data()
    }
}

/// Connections the journal holds as open, for `--oinap-status`. A [`Session`] is here from its
/// `connected` line until its `disconnected` line.
static OPEN: Mutex<Vec<RemoteEvent>> = Mutex::new(Vec::new());

/// The `connected` events of the connections open now, oldest first.
pub fn open_connections() -> Vec<RemoteEvent> {
    OPEN.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// An authorised connection that has its `connected` line in the journal. Ending it
/// ([`Session::end`], or dropping it) writes `disconnected` once.
#[derive(Debug)]
pub struct Session {
    log: EventLog,
    connected: RemoteEvent,
    ended: bool,
}

impl Session {
    /// Writes `connected` to `log`. `Err`: nothing was journalled, refuse the connection.
    /// Blocking file I/O: async callers run it on a blocking thread (`spawn_blocking`).
    pub fn open(log: EventLog, connected: RemoteEvent) -> io::Result<Session> {
        log.append(&connected)?;
        OPEN.lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(connected.clone());
        Ok(Session {
            log,
            connected,
            ended: false,
        })
    }

    pub fn connected(&self) -> &RemoteEvent {
        &self.connected
    }

    /// Writes `disconnected`. The error is for the caller's log only. Blocking file I/O, like
    /// [`Session::open`].
    pub fn end(mut self) -> io::Result<()> {
        self.finish()
    }

    fn finish(&mut self) -> io::Result<()> {
        if self.ended {
            return Ok(());
        }
        self.ended = true;
        OPEN.lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|e| e != &self.connected);
        self.log.append(&self.connected.disconnected())
    }
}

impl Drop for Session {
    /// A session dropped without [`Session::end`] (the connection went away another way) leaves
    /// the open list at once and hands its `disconnected` line to [`dropped_writer`]: a drop runs
    /// on an async runtime thread and must not wait for the disk or the journal lock.
    fn drop(&mut self) {
        if self.ended {
            return;
        }
        self.ended = true;
        OPEN.lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|e| e != &self.connected);
        let line = (self.log.clone(), self.connected.disconnected());
        let sent = dropped_writer()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .send(line);
        if let Err(mpsc::SendError((log, ev))) = sent {
            // The writer thread could not be started: best effort on this thread.
            let _ = log.append(&ev);
        }
    }
}

/// The thread that writes the `disconnected` lines of dropped sessions, started on first use.
/// A failed write is lost (the line is best effort; `Session::end` reports its own errors).
fn dropped_writer() -> &'static Mutex<mpsc::Sender<(EventLog, RemoteEvent)>> {
    static WRITER: OnceLock<Mutex<mpsc::Sender<(EventLog, RemoteEvent)>>> = OnceLock::new();
    WRITER.get_or_init(|| {
        let (sender, receiver) = mpsc::channel::<(EventLog, RemoteEvent)>();
        // If the thread cannot start, the receiver is dropped and `send` fails: see `drop`.
        let _ = std::thread::Builder::new()
            .name("oinap-journal".into())
            .spawn(move || {
                for (log, ev) in receiver {
                    let _ = log.append(&ev);
                }
            });
        Mutex::new(sender)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A fresh empty directory under the system temp dir, removed on drop.
    pub(crate) struct TempDir(PathBuf);

    impl TempDir {
        pub(crate) fn new(tag: &str) -> TempDir {
            static N: AtomicUsize = AtomicUsize::new(0);
            let dir = std::env::temp_dir().join(format!(
                "oinap-test-{tag}-{}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::SeqCst)
            ));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            #[cfg(windows)]
            Self::own_like_the_station(&dir);
            TempDir(dir)
        }

        /// On Windows the journal checks accept only SYSTEM and Administrators as owner and writers,
        /// but a directory a test creates is owned by, and writable for, the user who runs the tests
        /// (the station's own directories are created by `journal_fs` with the right owner). Give the
        /// test directory the shape the station gives its own.
        #[cfg(windows)]
        fn own_like_the_station(dir: &Path) {
            // `/inheritance:r` turns the inherited entries (the user running the tests among them)
            // into explicit ones, so those are removed by name afterwards.
            let user = std::env::var("USERNAME").unwrap_or_default();
            let mut steps: Vec<Vec<String>> = vec![
                vec!["/setowner".into(), "*S-1-5-32-544".into()],
                vec!["/inheritance:r".into()],
                vec![
                    "/grant:r".into(),
                    "*S-1-5-18:(OI)(CI)F".into(),
                    "*S-1-5-32-544:(OI)(CI)F".into(),
                ],
            ];
            if !user.is_empty() {
                steps.push(vec!["/remove:g".into(), user.clone()]);
            }
            for args in steps {
                let out = std::process::Command::new("icacls")
                    .arg(dir)
                    .args(&args)
                    .output()
                    .unwrap();
                assert!(out.status.success(), "icacls {args:?}: {out:?}");
            }
            let shown = std::process::Command::new("icacls")
                .arg(dir)
                .output()
                .unwrap();
            let shown = String::from_utf8_lossy(&shown.stdout).to_string();
            assert!(
                !shown.contains("BUILTIN\\Users")
                    && !shown.contains("Everyone")
                    && (user.is_empty() || !shown.contains(&user)),
                "test directory ACL: {shown}"
            );
        }

        pub(crate) fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o755));
            }
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn vectors() -> serde_json::Value {
        serde_json::from_str(include_str!("../tests/vectors/remote-v1.json")).unwrap()
    }

    /// The event the `event.connected` vector describes.
    fn vector_connected() -> RemoteEvent {
        RemoteEvent {
            ev: Ev::Connected,
            conn_id: 7,
            peer_id: "oadmin0001".into(),
            peer_name: "Айбек · oinap:5b0d7c1e-3f2a-4c55-9a51-2f7c0b1d9e44".into(),
            rid: Uuid::parse_lower_hyphenated("5b0d7c1e-3f2a-4c55-9a51-2f7c0b1d9e44"),
            mode: Mode::Control,
            kind: Kind::Desktop,
            // 2026-12-13T10:15:30.123Z
            at_ms: 1_797_156_930_123,
        }
    }

    fn read_lines(path: &Path) -> Vec<String> {
        fs::read_to_string(path)
            .unwrap()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    #[test]
    fn time_format() {
        assert_eq!(format_at(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(format_at(1_797_156_930_123), "2026-12-13T10:15:30.123Z");
        assert_eq!(format_at(951_782_400_000), "2000-02-29T00:00:00.000Z");
        assert_eq!(format_at(4_107_542_399_999), "2100-02-28T23:59:59.999Z");
        assert_eq!(format_at(1_709_208_000_007), "2024-02-29T12:00:00.007Z");
        let now = format_at(now_ms());
        assert_eq!(now.len(), "yyyy-MM-ddTHH:mm:ss.fffZ".len());
    }

    #[test]
    fn event_lines_match_the_vectors() {
        let v = vectors();
        let connected = vector_connected();
        assert_eq!(
            connected.to_json(),
            v["event"]["connected"]["line"].as_str().unwrap()
        );
        let disconnected = RemoteEvent {
            ev: Ev::Disconnected,
            peer_id: "1508372649".into(),
            peer_name: "DESKTOP-1".into(),
            rid: None,
            mode: Mode::View,
            kind: Kind::Files,
            conn_id: 8,
            at_ms: 1_797_156_990_456,
        };
        assert_eq!(
            disconnected.to_json(),
            v["event"]["disconnected"]["line"].as_str().unwrap()
        );
        // Every vector line parses to the documented fields.
        for name in ["connected", "disconnected"] {
            let line: serde_json::Value =
                serde_json::from_str(v["event"][name]["line"].as_str().unwrap()).unwrap();
            let keys: Vec<_> = line.as_object().unwrap().keys().cloned().collect();
            let mut expected = vec![
                "v", "ev", "connId", "peerId", "peerName", "rid", "mode", "kind", "at",
            ];
            expected.sort_unstable();
            assert_eq!(keys, expected, "event.{name}");
            assert_eq!(line["ev"], name);
        }
    }

    #[test]
    fn client_strings_are_escaped_and_cut() {
        let ev = RemoteEvent::connected(
            3,
            &"9".repeat(1000),
            &format!(
                "{}\n{{\"v\":2}}\u{0}\" · oinap:5b0d7c1e-3f2a-4c55-9a51-2f7c0b1d9e44",
                "я".repeat(300)
            ),
            Mode::View,
            Kind::Terminal,
        );
        assert_eq!(ev.peer_id.chars().count(), MAX_PEER_FIELD_CHARS);
        assert_eq!(ev.peer_name.chars().count(), MAX_PEER_FIELD_CHARS);
        // The release ID was read before the name was cut.
        assert_eq!(
            ev.rid.unwrap().to_string(),
            "5b0d7c1e-3f2a-4c55-9a51-2f7c0b1d9e44"
        );
        let line = ev.to_json();
        assert!(!line.contains('\n'));
        let parsed: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(parsed["v"], 1);
        assert_eq!(parsed["peerName"].as_str().unwrap(), ev.peer_name);

        let ev = RemoteEvent::connected(4, "x", "a\n\"b\u{1}", Mode::Control, Kind::Desktop);
        let parsed: serde_json::Value = serde_json::from_str(&ev.to_json()).unwrap();
        assert_eq!(parsed["peerName"], "a\n\"b\u{1}");
        assert_eq!(parsed["rid"], serde_json::Value::Null);
        let disc = ev.disconnected();
        assert_eq!(disc.ev, Ev::Disconnected);
        assert_eq!(
            (disc.conn_id, disc.mode, disc.kind),
            (4, Mode::Control, Kind::Desktop)
        );
        assert!(disc.at_ms >= ev.at_ms);
    }

    #[test]
    fn journal_kinds() {
        assert_eq!(Kind::from_conn_kind(ConnKind::Desktop), Some(Kind::Desktop));
        assert_eq!(
            Kind::from_conn_kind(ConnKind::FileTransfer),
            Some(Kind::Files)
        );
        assert_eq!(
            Kind::from_conn_kind(ConnKind::TerminalAdmin),
            Some(Kind::Terminal)
        );
        assert_eq!(
            Kind::from_conn_kind(ConnKind::Terminal),
            Some(Kind::Terminal)
        );
        for kind in [ConnKind::PortForward, ConnKind::ViewCamera, ConnKind::Rdp] {
            assert_eq!(Kind::from_conn_kind(kind), None, "{kind:?}");
        }
        assert_eq!(Mode::from(Tier::View), Mode::View);
        assert_eq!(Mode::from(Tier::Control), Mode::Control);
    }

    #[test]
    fn two_appends_give_two_vector_lines() {
        let dir = TempDir::new("two");
        let log = EventLog::new(dir.path());
        let ev = vector_connected();
        log.append(&ev).unwrap();
        log.append(&ev).unwrap();
        let expected = vectors()["event"]["connected"]["line"]
            .as_str()
            .unwrap()
            .to_owned();
        assert_eq!(read_lines(&log.path()), vec![expected.clone(), expected]);
        let raw = fs::read_to_string(log.path()).unwrap();
        assert!(raw.ends_with('\n') && !raw.contains('\r'));
        assert!(!log.rotated_path().exists());
    }

    #[test]
    fn append_creates_the_directory() {
        let dir = TempDir::new("mkdir");
        let log = EventLog::with_root(dir.path(), dir.path().join("Oinap").join("remote"));
        log.append(&vector_connected()).unwrap();
        assert_eq!(read_lines(&log.path()).len(), 1);
    }

    #[test]
    fn rotates_before_one_mib() {
        let dir = TempDir::new("rotate");
        let log = EventLog::new(dir.path());
        // An older rotated file is replaced.
        fs::write(log.rotated_path(), "old\n").unwrap();
        let filler = "x".repeat(ROTATE_BYTES as usize + 10);
        fs::write(log.path(), &filler).unwrap();
        let ev = vector_connected();
        log.append(&ev).unwrap();
        assert_eq!(fs::read_to_string(log.rotated_path()).unwrap(), filler);
        assert_eq!(read_lines(&log.path()), vec![ev.to_json()]);

        // A file just under the limit rotates when the next line would cross it.
        let line_len = ev.to_json().len() as u64 + 1;
        let near = "y".repeat((ROTATE_BYTES - line_len + 1) as usize);
        fs::write(log.path(), &near).unwrap();
        log.append(&ev).unwrap();
        assert_eq!(fs::read_to_string(log.rotated_path()).unwrap(), near);
        assert_eq!(read_lines(&log.path()).len(), 1);

        // Exactly at the limit after the line: no rotation.
        let fits = "z\n".repeat(((ROTATE_BYTES - line_len) / 2) as usize);
        let pad = (ROTATE_BYTES - line_len) as usize - fits.len();
        let fits = fits + &"w".repeat(pad);
        fs::write(log.path(), &fits).unwrap();
        log.append(&ev).unwrap();
        assert_eq!(fs::metadata(log.path()).unwrap().len(), ROTATE_BYTES);
        assert_eq!(fs::read_to_string(log.rotated_path()).unwrap(), near);
    }

    #[test]
    fn unwritable_journal_is_an_error() {
        let ev = vector_connected();
        // The directory path is a file.
        let dir = TempDir::new("notdir");
        let file = dir.path().join("file");
        fs::write(&file, "").unwrap();
        assert!(EventLog::new(&file).append(&ev).is_err());
        // The journal path is a directory.
        let dir = TempDir::new("isdir");
        fs::create_dir(dir.path().join(FILE_NAME)).unwrap();
        assert!(EventLog::new(dir.path()).append(&ev).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn read_only_directory_is_an_error() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new("readonly");
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o555)).unwrap();
        // root ignores directory permissions; the CI runner is not root.
        let probe = dir.path().join("probe");
        if fs::write(&probe, "").is_ok() {
            let _ = fs::remove_file(&probe);
            eprintln!("read_only_directory_is_an_error: running as root, permission not enforced");
            return;
        }
        let log = EventLog::new(dir.path());
        assert_refused(log.append(&vector_connected()), Refusal::Unreadable);
        assert!(Session::open(log.clone(), vector_connected()).is_err());
        assert!(!open_connections().iter().any(|e| e.conn_id == 7));
        assert!(recorded_tamper().is_some());
    }

    #[cfg(unix)]
    #[test]
    fn read_only_journal_file_is_an_error() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new("readonly-file");
        let log = EventLog::new(dir.path());
        fs::write(log.path(), "").unwrap();
        fs::set_permissions(log.path(), fs::Permissions::from_mode(0o444)).unwrap();
        if fs::OpenOptions::new().append(true).open(log.path()).is_ok() {
            eprintln!(
                "read_only_journal_file_is_an_error: running as root, permission not enforced"
            );
            return;
        }
        assert_refused(log.append(&vector_connected()), Refusal::Unreadable);
        assert_eq!(log.health(), Health::Clean);
    }

    #[test]
    fn access_denied_while_writing_is_recorded_as_tamper() {
        let denied = io::Error::new(io::ErrorKind::PermissionDenied, "denied");
        let mapped = journal_fs::denied_is_tamper(denied);
        assert_eq!(journal_fs::refusal_of(&mapped), Some(Refusal::Unreadable));
        // Other errors and refusals pass through unchanged.
        let other = journal_fs::denied_is_tamper(io::Error::other("full"));
        assert_eq!(journal_fs::refusal_of(&other), None);
        let links = journal_fs::denied_is_tamper(journal_fs::refused(Refusal::Links));
        assert_eq!(journal_fs::refusal_of(&links), Some(Refusal::Links));
    }

    /// The error is a location refusal, and `--oinap-status` will report it.
    fn assert_refused(result: io::Result<()>, want: Refusal) {
        let e = result.expect_err("the location must be refused");
        assert_eq!(journal_fs::refusal_of(&e), Some(want), "{e}");
        assert_eq!(e.kind(), io::ErrorKind::PermissionDenied);
    }

    #[test]
    fn placement_outside_the_root_is_refused() {
        let dir = TempDir::new("placement");
        let log = EventLog::with_root(dir.path().join("a"), dir.path().join("b"));
        assert_refused(log.append(&vector_connected()), Refusal::Placement);
        let log = EventLog::with_root(dir.path(), dir.path());
        assert_refused(log.append(&vector_connected()), Refusal::Placement);
    }

    #[test]
    fn the_journal_path_being_a_directory_is_refused() {
        let dir = TempDir::new("isdir-refused");
        fs::create_dir(dir.path().join(FILE_NAME)).unwrap();
        let result = EventLog::new(dir.path()).append(&vector_connected());
        // Unix opens a directory for append with EISDIR; Windows reads the attributes.
        assert!(result.is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_hard_linked_journal_is_refused_and_untouched() {
        let dir = TempDir::new("hardlink");
        let log = EventLog::new(dir.path().join("remote"));
        fs::create_dir(log.dir()).unwrap();
        // The guest's target elsewhere, linked in as the journal.
        let target = dir.path().join("system-file");
        fs::write(&target, "precious").unwrap();
        fs::hard_link(&target, log.path()).unwrap();
        assert_refused(log.append(&vector_connected()), Refusal::Links);
        assert_eq!(fs::read_to_string(&target).unwrap(), "precious");
    }

    #[cfg(unix)]
    #[test]
    fn a_hard_link_is_not_rotated_either() {
        let dir = TempDir::new("hardlink-rotate");
        let log = EventLog::new(dir.path().join("remote"));
        fs::create_dir(log.dir()).unwrap();
        let target = dir.path().join("big-file");
        fs::write(&target, "x".repeat(ROTATE_BYTES as usize + 1)).unwrap();
        fs::hard_link(&target, log.path()).unwrap();
        assert_refused(log.append(&vector_connected()), Refusal::Links);
        assert!(!log.rotated_path().exists());
        assert!(log.path().exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_journal_is_refused() {
        let dir = TempDir::new("symlink-file");
        let log = EventLog::new(dir.path().join("remote"));
        fs::create_dir(log.dir()).unwrap();
        let target = dir.path().join("elsewhere");
        fs::write(&target, "precious").unwrap();
        std::os::unix::fs::symlink(&target, log.path()).unwrap();
        assert_refused(log.append(&vector_connected()), Refusal::ReparsePoint);
        assert_eq!(fs::read_to_string(&target).unwrap(), "precious");
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_directory_is_refused() {
        let dir = TempDir::new("symlink-dir");
        let elsewhere = dir.path().join("elsewhere");
        fs::create_dir(&elsewhere).unwrap();
        let root = dir.path().join("root");
        fs::create_dir(&root).unwrap();
        // `root/Oinap` is the guest's link; `root/Oinap/remote` would land in `elsewhere`.
        std::os::unix::fs::symlink(&elsewhere, root.join("Oinap")).unwrap();
        let log = EventLog::with_root(&root, root.join("Oinap").join("remote"));
        assert_refused(log.append(&vector_connected()), Refusal::ReparsePoint);
        assert!(!elsewhere.join("remote").exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_directory_others_may_write_is_refused() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new("world-writable");
        let remote = dir.path().join("remote");
        fs::create_dir(&remote).unwrap();
        fs::set_permissions(&remote, fs::Permissions::from_mode(0o777)).unwrap();
        let log = EventLog::new(&remote);
        assert_refused(log.append(&vector_connected()), Refusal::ForeignWrite);
        assert!(!log.path().exists());
        // A refused journal refuses the session too.
        assert!(Session::open(log, vector_connected()).is_err());
    }

    #[test]
    fn the_station_journal_is_checked_from_program_data_down() {
        let root = default_root(true, Some("C:\\ProgramData"));
        let dir = default_dir(true, Some("C:\\ProgramData"));
        assert_eq!(root, PathBuf::from("C:\\ProgramData"));
        assert!(dir.to_string_lossy().starts_with("C:\\ProgramData\\"));
        assert_eq!(default_root(false, None), PathBuf::from("/var/lib"));
        assert_eq!(
            checked_chain(&default_root(false, None), &default_dir(false, None)),
            Ok(vec![
                PathBuf::from("/var/lib/oinap"),
                PathBuf::from("/var/lib/oinap/remote")
            ])
        );
    }

    #[test]
    fn health_of_a_clean_location_writes_nothing() {
        let dir = TempDir::new("health-clean");
        let log = EventLog::with_root(dir.path(), dir.path().join("Oinap").join("remote"));
        assert_eq!(log.health(), Health::Clean);
        assert!(!dir.path().join("Oinap").exists());
        log.append(&vector_connected()).unwrap();
        assert_eq!(log.health(), Health::Clean);
    }

    #[cfg(unix)]
    #[test]
    fn health_sees_a_location_spoiled_after_the_last_write() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new("health-spoiled");
        let log = EventLog::new(dir.path().join("remote"));
        log.append(&vector_connected()).unwrap();
        fs::set_permissions(log.dir(), fs::Permissions::from_mode(0o777)).unwrap();
        assert_eq!(log.health(), Health::Tamper(Refusal::ForeignWrite));
        // Live: fixed again, clean again.
        fs::set_permissions(log.dir(), fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(log.health(), Health::Clean);
        fs::remove_file(log.path()).unwrap();
        let target = dir.path().join("target");
        fs::write(&target, "").unwrap();
        fs::hard_link(&target, log.path()).unwrap();
        assert_eq!(log.health(), Health::Tamper(Refusal::Links));
    }

    #[test]
    fn health_reports_a_directory_that_is_a_file() {
        let dir = TempDir::new("health-notdir");
        let file = dir.path().join("remote");
        fs::write(&file, "").unwrap();
        assert_eq!(
            EventLog::new(&file).health(),
            Health::Tamper(Refusal::NotADirectory)
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_refused_append_stays_recorded_after_the_location_is_fixed() {
        use std::os::unix::fs::PermissionsExt;
        let dir = TempDir::new("recorded");
        let remote = dir.path().join("remote");
        fs::create_dir(&remote).unwrap();
        fs::set_permissions(&remote, fs::Permissions::from_mode(0o777)).unwrap();
        let log = EventLog::new(&remote);
        assert!(log.append(&vector_connected()).is_err());
        // The attacker puts things back before the agent polls.
        fs::set_permissions(&remote, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(log.health(), Health::Clean);
        // The first refusal of the process is kept (another test may have been first).
        let recorded = recorded_tamper().expect("a refusal is recorded");
        let fields = crate::status::journal_fields(Some(recorded), &log.health());
        assert_eq!(fields.tamper_source, Some("recorded"));
        assert!(fields.tamper.is_some());
        // A later clean append does not clear it.
        log.append(&vector_connected()).unwrap();
        assert_eq!(recorded_tamper(), Some(recorded));
    }

    #[test]
    fn dropping_a_session_never_blocks_on_the_journal() {
        let dir = TempDir::new("drop-nonblocking");
        let log = EventLog::new(dir.path());
        let ev = RemoteEvent::connected(1_000_003, "peer", "name", Mode::View, Kind::Desktop);
        let session = Session::open(log.clone(), ev).unwrap();
        // Another writer holds the journal: the drop must still return at once.
        let held = WRITE_LOCK.lock().unwrap();
        let started = std::time::Instant::now();
        drop(session);
        assert!(started.elapsed() < std::time::Duration::from_millis(500));
        assert!(!open_connections().iter().any(|e| e.conn_id == 1_000_003));
        drop(held);
        // The line still arrives, written off the caller's thread.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while read_lines(&log.path()).len() < 2 && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let lines = read_lines(&log.path());
        assert_eq!(lines.len(), 2);
        assert!(lines[1].contains(r#""ev":"disconnected""#));
    }

    #[test]
    fn session_writes_connected_then_disconnected_once() {
        let dir = TempDir::new("session");
        let log = EventLog::new(dir.path());
        let ev = RemoteEvent::connected(1_000_001, "peer", "name", Mode::View, Kind::Desktop);
        let session = Session::open(log.clone(), ev.clone()).unwrap();
        assert!(open_connections().iter().any(|e| e == &ev));
        session.end().unwrap();
        assert!(!open_connections().iter().any(|e| e.conn_id == 1_000_001));
        let lines = read_lines(&log.path());
        assert_eq!(lines.len(), 2);
        let first: serde_json::Value = serde_json::from_str(&lines[0]).unwrap();
        let second: serde_json::Value = serde_json::from_str(&lines[1]).unwrap();
        assert_eq!(first["ev"], "connected");
        assert_eq!(second["ev"], "disconnected");
        assert_eq!(second["connId"], 1_000_001);

        // Dropped without `end`: still one disconnected line.
        let ev = RemoteEvent::connected(1_000_002, "peer", "name", Mode::Control, Kind::Files);
        drop(Session::open(log.clone(), ev).unwrap());
        assert!(!open_connections().iter().any(|e| e.conn_id == 1_000_002));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while read_lines(&log.path()).len() < 4 && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(read_lines(&log.path()).len(), 4);
    }

    #[test]
    fn audit_unavailable_is_translated() {
        for (lang, json) in [
            ("ru", crate::lang::RU),
            ("kk", crate::lang::KK),
            ("en", crate::lang::EN),
        ] {
            let v: serde_json::Value = serde_json::from_str(json).unwrap();
            assert!(v[AUDIT_UNAVAILABLE_KEY].is_string(), "{lang}");
        }
    }

    #[test]
    fn default_dirs() {
        assert_eq!(
            default_dir(true, Some("C:\\ProgramData")),
            PathBuf::from("C:\\ProgramData\\Oinap\\remote")
        );
        assert_eq!(
            default_dir(true, Some("D:\\Data\\")),
            PathBuf::from("D:\\Data\\Oinap\\remote")
        );
        assert_eq!(
            default_dir(true, None),
            PathBuf::from("C:\\ProgramData\\Oinap\\remote")
        );
        assert_eq!(
            default_dir(true, Some("")),
            PathBuf::from("C:\\ProgramData\\Oinap\\remote")
        );
        assert_eq!(
            default_dir(false, Some("C:\\ProgramData")),
            PathBuf::from("/var/lib/oinap/remote")
        );
    }
}
