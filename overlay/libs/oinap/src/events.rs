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
use crate::rid::{parse_rid, Uuid};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::Mutex,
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
    let base = program_data
        .map(|p| p.trim_end_matches('\\'))
        .filter(|p| !p.is_empty())
        .unwrap_or("C:\\ProgramData");
    PathBuf::from(format!("{base}\\Oinap\\remote"))
}

/// One writer at a time in this process: rotation and append must not interleave.
static WRITE_LOCK: Mutex<()> = Mutex::new(());

/// The journal in `dir`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventLog {
    dir: PathBuf,
}

impl EventLog {
    pub fn new(dir: impl Into<PathBuf>) -> EventLog {
        EventLog { dir: dir.into() }
    }

    /// The station's journal ([`default_dir`] for this OS and `%ProgramData%`).
    pub fn station() -> EventLog {
        let program_data = std::env::var("ProgramData").ok();
        EventLog::new(default_dir(cfg!(windows), program_data.as_deref()))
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

    /// Appends `ev` as one line and flushes it to disk. `Err` when the line is not on disk:
    /// the caller refuses the connection.
    pub fn append(&self, ev: &RemoteEvent) -> io::Result<()> {
        let mut line = ev.to_json();
        line.push('\n');
        let _guard = WRITE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        fs::create_dir_all(&self.dir)?;
        let path = self.path();
        if let Ok(meta) = fs::metadata(&path) {
            if meta.is_file() && meta.len() + line.len() as u64 > ROTATE_BYTES {
                // Best effort: a reader holding the file open can make the rename fail. The line
                // is still written below, and that is what the connection waits for.
                let _ = self.rotate();
            }
        }
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)?;
        file.write_all(line.as_bytes())?;
        file.sync_data()
    }

    /// `events.jsonl` → `events.1.jsonl`, replacing the older one.
    fn rotate(&self) -> io::Result<()> {
        match fs::remove_file(self.rotated_path()) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        fs::rename(self.path(), self.rotated_path())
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

    /// Writes `disconnected`. The error is for the caller's log only.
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
    fn drop(&mut self) {
        // Already logged by `end` when it was called; a connection that ended another way has no
        // logger here, and the line is best effort either way.
        let _ = self.finish();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
            TempDir(dir)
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
        let log = EventLog::new(dir.path().join("Oinap").join("remote"));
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
        assert!(log.append(&vector_connected()).is_err());
        assert!(Session::open(log.clone(), vector_connected()).is_err());
        assert!(!open_connections().iter().any(|e| e.conn_id == 7));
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
        assert!(log.append(&vector_connected()).is_err());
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
