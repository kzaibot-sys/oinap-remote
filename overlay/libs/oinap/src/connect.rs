//! `OinapRemote.exe --oinap-connect`: the admin client opens a PC from the Oinap admin.
//!
//! The Oinap admin app starts the client with no secrets on the command line and writes one JSON
//! object to stdin: `{"v":1,"id","pw","kind","label","rid","staff"}` (at most [`MAX_STDIN_BYTES`]).
//! [`parse_connect_json`] checks it, [`to_uri`] makes the `oinap-remote://connect?...` link that
//! upstream's URL-scheme path already carries to a running instance (or starts a new one). Every
//! value is percent-encoded per RFC 3986 (unreserved characters stay as they are).
//!
//! The password of such a link is used once: it is never written to the partner's config, even if
//! "remember" is ticked ([`may_save_password`]). Unknown JSON fields are ignored, an unknown `kind`
//! means `desktop` (as in the link parser in `flutter/lib/oinap/oinap_uri.dart`).

use crate::{apply::id_acceptable, rid::Uuid};
use std::{
    collections::HashMap,
    fmt,
    io::Read,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

/// Largest stdin `--oinap-connect` reads; anything longer is refused.
pub const MAX_STDIN_BYTES: usize = 4096;
/// Longest password taken from a link (characters).
pub const PASSWORD_MAX_CHARS: usize = 256;
/// Longest tab label and staff name; longer text is cut (characters).
pub const LABEL_MAX_CHARS: usize = 64;
pub const STAFF_MAX_CHARS: usize = 48;

/// What kind of connection the link asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Desktop,
    Files,
    Terminal,
}

impl Kind {
    /// `desktop`, `files`, `terminal` (case does not matter); anything else is `desktop`.
    pub fn parse_lenient(text: &str) -> Kind {
        match text.to_ascii_lowercase().as_str() {
            "files" => Kind::Files,
            "terminal" => Kind::Terminal,
            _ => Kind::Desktop,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Desktop => "desktop",
            Kind::Files => "files",
            Kind::Terminal => "terminal",
        }
    }
}

/// A checked `--oinap-connect` request.
#[derive(Clone, PartialEq, Eq)]
pub struct ConnectJson {
    pub id: String,
    pub pw: String,
    pub kind: Kind,
    pub label: Option<String>,
    pub rid: Option<Uuid>,
    pub staff: Option<String>,
}

/// Never prints the password.
impl fmt::Debug for ConnectJson {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConnectJson")
            .field("id", &self.id)
            .field("pw", &"<redacted>")
            .field("kind", &self.kind)
            .field("label", &self.label)
            .field("rid", &self.rid)
            .field("staff", &self.staff)
            .finish()
    }
}

/// Why a request was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectError {
    /// stdin is longer than [`MAX_STDIN_BYTES`].
    TooLarge,
    /// stdin could not be read, or is not UTF-8.
    Unreadable,
    /// Not a JSON object.
    NotJson,
    /// `v` is missing or not the integer 1.
    Version,
    /// `id` is missing or does not match `^[a-z][a-z0-9_-]{5,15}$`.
    Id,
    /// `pw` is missing, empty, too long or has control characters.
    Password,
}

impl ConnectError {
    /// A short English reason for stderr (no secrets).
    pub fn reason(self) -> &'static str {
        match self {
            ConnectError::TooLarge => "stdin is larger than 4 KiB",
            ConnectError::Unreadable => "stdin is not readable UTF-8",
            ConnectError::NotJson => "stdin is not a JSON object",
            ConnectError::Version => "v must be 1",
            ConnectError::Id => "id must match ^[a-z][a-z0-9_-]{5,15}$",
            ConnectError::Password => "pw must be 1-256 characters without control characters",
        }
    }
}

/// Reads all of stdin, refusing more than [`MAX_STDIN_BYTES`].
pub fn read_request<R: Read>(reader: R) -> Result<String, ConnectError> {
    let mut bytes = Vec::with_capacity(MAX_STDIN_BYTES);
    // One byte past the limit tells "exactly 4 KiB" from "more".
    reader
        .take(MAX_STDIN_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| ConnectError::Unreadable)?;
    if bytes.len() > MAX_STDIN_BYTES {
        return Err(ConnectError::TooLarge);
    }
    String::from_utf8(bytes).map_err(|_| ConnectError::Unreadable)
}

/// Text for the UI: control characters dropped, cut to `max` characters, `None` when nothing is left.
fn display_text(text: &str, max: usize) -> Option<String> {
    let cleaned: String = text.chars().filter(|c| !c.is_control()).take(max).collect();
    let cleaned = cleaned.trim().to_owned();
    (!cleaned.is_empty()).then_some(cleaned)
}

/// Parses and checks the request.
pub fn parse_connect_json(json: &str) -> Result<ConnectJson, ConnectError> {
    let value: serde_json::Value = serde_json::from_str(json).map_err(|_| ConnectError::NotJson)?;
    let object = value.as_object().ok_or(ConnectError::NotJson)?;
    if object.get("v").and_then(serde_json::Value::as_u64) != Some(1) {
        return Err(ConnectError::Version);
    }
    let text = |key: &str| object.get(key).and_then(serde_json::Value::as_str);
    let id = text("id")
        .filter(|id| id_acceptable(id))
        .ok_or(ConnectError::Id)?;
    let pw = text("pw")
        .filter(|p| {
            !p.is_empty()
                && p.chars().count() <= PASSWORD_MAX_CHARS
                && !p.chars().any(char::is_control)
        })
        .ok_or(ConnectError::Password)?;
    Ok(ConnectJson {
        id: id.to_owned(),
        pw: pw.to_owned(),
        kind: text("kind").map_or(Kind::Desktop, Kind::parse_lenient),
        label: text("label").and_then(|t| display_text(t, LABEL_MAX_CHARS)),
        rid: text("rid").and_then(|t| Uuid::parse_lower_hyphenated(&t.to_ascii_lowercase())),
        staff: text("staff").and_then(|t| display_text(t, STAFF_MAX_CHARS)),
    })
}

/// RFC 3986 percent-encoding of a query value: only unreserved characters
/// (`A-Z a-z 0-9 - . _ ~`) stay, every other byte of the UTF-8 text becomes `%XX`.
pub fn percent_encode(value: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(value.len());
    for &b in value.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(HEX[(b >> 4) as usize] as char);
            out.push(HEX[(b & 15) as usize] as char);
        }
    }
    out
}

/// The link for a checked request: `oinap-remote://connect?id=..&pw=..[&kind=..][&label=..][&rid=..][&staff=..]`.
pub fn to_uri(c: &ConnectJson) -> String {
    let mut uri = format!(
        "{}connect?id={}&pw={}",
        crate::options::uri_prefix(),
        percent_encode(&c.id),
        percent_encode(&c.pw)
    );
    if c.kind != Kind::Desktop {
        uri.push_str("&kind=");
        uri.push_str(c.kind.as_str());
    }
    if let Some(label) = &c.label {
        uri.push_str("&label=");
        uri.push_str(&percent_encode(label));
    }
    if let Some(rid) = &c.rid {
        uri.push_str("&rid=");
        uri.push_str(&rid.to_string());
    }
    if let Some(staff) = &c.staff {
        uri.push_str("&staff=");
        uri.push_str(&percent_encode(staff));
    }
    uri
}

/// What happened to the link when the running client was asked to take it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Handoff {
    /// A running instance took the link.
    Delivered,
    /// No instance is running (or it did not answer).
    NoInstance,
}

/// What `--oinap-connect` does next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Next {
    /// A running instance has the link; this process exits.
    Done,
    /// This process becomes the client and opens `uri` ([`BOOT_URI_ENV`]).
    OpenHere { uri: String },
}

/// Environment variable carrying the link to the client started by `--oinap-connect`. The password
/// is never put on a command line.
pub const BOOT_URI_ENV: &str = "OINAP_CONNECT_URI";

/// `--oinap-connect`: reads and checks stdin, builds the link with this user's link secret `token` and offers it to the running
/// instance through `hand_over`. A request that does not pass is refused before `hand_over` is
/// called.
pub fn plan<R: Read>(
    stdin: R,
    token: &str,
    hand_over: impl FnOnce(&str) -> Handoff,
) -> Result<Next, ConnectError> {
    let request = parse_connect_json(&read_request(stdin)?)?;
    let mut uri = to_uri(&request);
    uri.push_str("&tok=");
    uri.push_str(&percent_encode(token));
    Ok(match hand_over(&uri) {
        Handoff::Delivered => Next::Done,
        Handoff::NoInstance => Next::OpenHere { uri },
    })
}

/// Whether the password of this session may be written to the partner's config. A password that
/// came from a link or `--oinap-connect` is one-shot: never, whatever "remember" says.
pub fn may_save_password(one_shot: bool) -> bool {
    !one_shot
}

/// The name for `LoginRequest.my_name`: the one the link prepared (`<staff> · oinap:<rid>`), else
/// the machine's own.
pub fn login_name(prepared: Option<String>, own: String) -> String {
    prepared.filter(|n| !n.trim().is_empty()).unwrap_or(own)
}

/// What a link prepared for one partner ID, kept in the memory of this process only (no local
/// option, no file): nothing is persisted and nothing is shared with other processes.
#[derive(Debug, Clone)]
struct Prepared {
    created: Instant,
    my_name: Option<String>,
    label: Option<String>,
}

/// What the session of a partner takes when it is created.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Taken {
    /// The password of this session is used once and never saved.
    pub one_shot: bool,
    /// `<staff> · oinap:<rid>` for `LoginRequest.my_name`.
    pub my_name: Option<String>,
    /// The tab label; the session keeps it, the registry does not.
    pub label: Option<String>,
}

/// Most partner IDs prepared at once; when full, the oldest is evicted for the new one.
pub const MAX_PREPARED: usize = 64;
/// A prepared entry that no session took within this time is stale: a session created later
/// still has a one-shot password, but takes no name and no label.
pub const PREPARED_TTL: Duration = Duration::from_secs(120);
/// Shortest link secret accepted.
pub const MIN_TOKEN_CHARS: usize = 32;

/// The prepared entries, by partner ID.
#[derive(Debug, Default)]
pub struct Prepare {
    map: HashMap<String, Prepared>,
}

impl Prepare {
    /// Prepares the session of partner `id`; `label` is kept only when
    /// `trusted_link` (`my_name` is kept for every link). A full registry drops its oldest entry; it never refuses.
    pub fn prepare(
        &mut self,
        now: Instant,
        id: &str,
        trusted_link: bool,
        my_name: Option<String>,
        label: Option<String>,
    ) {
        if !self.map.contains_key(id) && self.map.len() >= MAX_PREPARED {
            let oldest = self
                .map
                .iter()
                .min_by_key(|(_, p)| p.created)
                .map(|(k, _)| k.clone());
            if let Some(oldest) = oldest {
                self.map.remove(&oldest);
            }
        }
        // `my_name` (staff and release id) is a claim anyone with the station password can make
        // anyway, so every link keeps it; only the tab label needs the user's own secret.
        let label = if trusted_link { label } else { None };
        self.map.insert(
            id.to_owned(),
            Prepared {
                created: now,
                my_name,
                label,
            },
        );
    }

    /// Takes (removes) the entry of `id` when its session is created.
    pub fn take(&mut self, now: Instant, id: &str) -> Taken {
        match self.map.remove(id) {
            None => Taken::default(),
            Some(p) if now.saturating_duration_since(p.created) > PREPARED_TTL => Taken {
                one_shot: true,
                ..Taken::default()
            },
            Some(p) => Taken {
                one_shot: true,
                my_name: p.my_name,
                label: p.label,
            },
        }
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

fn registry() -> &'static Mutex<Prepare> {
    static REGISTRY: OnceLock<Mutex<Prepare>> = OnceLock::new();
    REGISTRY.get_or_init(Default::default)
}

/// Whether the link carried the secret of this user's client (`expected`, a file only the user
/// reads). A link from a browser page cannot know it, so its label, staff name and release id are
/// not trusted.
pub fn trusted(link_token: &str, expected: &str) -> bool {
    let (a, b) = (link_token.as_bytes(), expected.as_bytes());
    if expected.len() < MIN_TOKEN_CHARS || a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// A session made from another session of the same partner through its connection token
/// (Transfer file, Terminal, TCP tunnel) keeps the source's one-shot mark, `my_name` and label, so
/// the link's password is still never saved and the station still sees the release id.
pub fn inherit(own: Taken, source: Taken) -> Taken {
    Taken {
        one_shot: own.one_shot || source.one_shot,
        my_name: source.my_name.or(own.my_name),
        label: source.label.or(own.label),
    }
}

/// Prepares the session of partner `id` before it is created. `false`: nothing was prepared
/// (the registry is unusable), and the connection must not be made.
pub fn prepare(
    id: &str,
    trusted_link: bool,
    my_name: Option<String>,
    label: Option<String>,
) -> bool {
    let Ok(mut map) = registry().lock() else {
        return false;
    };
    map.prepare(Instant::now(), id, trusted_link, my_name, label);
    true
}

/// Called once when the session of `id` is created: removes and returns what was prepared. When the
/// registry is unusable the password is still one-shot (fail closed).
pub fn take_session(id: &str) -> Taken {
    match registry().lock() {
        Ok(mut map) => map.take(Instant::now(), id),
        Err(_) => Taken {
            one_shot: true,
            ..Taken::default()
        },
    }
}

/// A link as it may be logged: for the `oinap-remote://` scheme everything after `?` (the
/// password, the link secret, the names) is replaced by `<redacted>`; any other text is returned
/// unchanged. Every place that logs a link goes through this.
pub fn redact_uri(text: &str) -> String {
    let prefix = crate::options::uri_prefix();
    let ours = text
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix));
    if !ours {
        return text.to_owned();
    }
    match text.split_once('?') {
        Some((head, _)) => format!("{head}?<redacted>"),
        None => text.to_owned(),
    }
}

/// `<label> · <id>`: the label never replaces the ID.
pub fn tab_label(id: &str, label: Option<&str>) -> String {
    match label.map(str::trim).filter(|l| !l.is_empty()) {
        Some(l) => format!("{l} · {id}"),
        None => id.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    const RID: &str = "5b0d7c1e-3f2a-4c55-9a51-2f7c0b1d9e44";
    const SPECIAL: &str = "a&b#c+d%e/f=g h";
    const TOKEN: &str = "0123456789abcdef0123456789abcdef";

    fn linked_uri() -> String {
        format!("{}&tok={TOKEN}", vector()["uri"].as_str().unwrap())
    }

    fn vector() -> Value {
        let v: Value =
            serde_json::from_str(include_str!("../tests/vectors/remote-v1.json")).unwrap();
        v["uri"]["specialChars"].clone()
    }

    fn request(extra: Value) -> String {
        let mut v = json!({"v": 1, "id": "oq37kpgczt", "pw": SPECIAL});
        for (k, val) in extra.as_object().unwrap() {
            v[k] = val.clone();
        }
        v.to_string()
    }

    #[test]
    fn special_characters_vector_round_trips() {
        let v = vector();
        let c = parse_connect_json(v["json"].as_str().unwrap()).unwrap();
        assert_eq!(c.pw, SPECIAL);
        assert_eq!(c.id, v["id"]);
        assert_eq!(to_uri(&c), v["uri"].as_str().unwrap());
    }

    #[test]
    fn password_is_percent_encoded_by_rfc_3986() {
        let c = parse_connect_json(&request(json!({}))).unwrap();
        assert_eq!(
            to_uri(&c),
            "oinap-remote://connect?id=oq37kpgczt&pw=a%26b%23c%2Bd%25e%2Ff%3Dg%20h"
        );
        // Unreserved characters stay, a space is %20 and never +, UTF-8 is encoded per byte.
        assert_eq!(percent_encode("AZaz09-._~"), "AZaz09-._~");
        assert_eq!(percent_encode(" +"), "%20%2B");
        assert_eq!(percent_encode("ПК"), "%D0%9F%D0%9A");
    }

    #[test]
    fn full_request_makes_every_parameter() {
        let c = parse_connect_json(&request(json!({
            "kind": "terminal", "label": "ПК 07 · Neo", "rid": RID, "staff": "Айбек"
        })))
        .unwrap();
        assert_eq!(c.kind, Kind::Terminal);
        assert_eq!(
            to_uri(&c),
            format!(
                "oinap-remote://connect?id=oq37kpgczt&pw=a%26b%23c%2Bd%25e%2Ff%3Dg%20h&kind=terminal&label=%D0%9F%D0%9A%2007%20%C2%B7%20Neo&rid={RID}&staff=%D0%90%D0%B9%D0%B1%D0%B5%D0%BA"
            )
        );
    }

    #[test]
    fn kind_defaults_to_desktop_and_unknown_is_desktop() {
        assert_eq!(
            parse_connect_json(&request(json!({}))).unwrap().kind,
            Kind::Desktop
        );
        assert_eq!(
            parse_connect_json(&request(json!({"kind": "rdp"})))
                .unwrap()
                .kind,
            Kind::Desktop
        );
        assert_eq!(
            parse_connect_json(&request(json!({"kind": "FILES"})))
                .unwrap()
                .kind,
            Kind::Files
        );
    }

    #[test]
    fn a_bad_rid_is_dropped_and_text_is_cut() {
        let c = parse_connect_json(&request(json!({
            "rid": "not-a-uuid", "label": "x".repeat(100), "staff": "y".repeat(100)
        })))
        .unwrap();
        assert_eq!(c.rid, None);
        assert_eq!(c.label.unwrap().chars().count(), LABEL_MAX_CHARS);
        assert_eq!(c.staff.unwrap().chars().count(), STAFF_MAX_CHARS);
        assert!(!to_uri(
            &parse_connect_json(&request(json!({"rid": RID.to_uppercase()}))).unwrap()
        )
        .contains("rid=5B0D"));
    }

    #[test]
    fn control_characters_never_reach_the_ui_text() {
        let c = parse_connect_json(&request(json!({"label": "a\nb\u{7}", "staff": "\n"}))).unwrap();
        assert_eq!(c.label.as_deref(), Some("ab"));
        assert_eq!(c.staff, None);
    }

    #[test]
    fn bad_requests_are_refused() {
        let cases: Vec<(String, ConnectError)> = vec![
            ("not json".into(), ConnectError::NotJson),
            ("[1]".into(), ConnectError::NotJson),
            (
                json!({"id": "oq37kpgczt", "pw": "x"}).to_string(),
                ConnectError::Version,
            ),
            (
                json!({"v": 2, "id": "oq37kpgczt", "pw": "x"}).to_string(),
                ConnectError::Version,
            ),
            (request(json!({"id": "1abc"})), ConnectError::Id),
            (request(json!({"id": "oq37kpgczt\n"})), ConnectError::Id),
            (request(json!({"id": "Oq37kpgczt"})), ConnectError::Id),
            (request(json!({"pw": ""})), ConnectError::Password),
            (request(json!({"pw": "a\nb"})), ConnectError::Password),
            (
                request(json!({"pw": "p".repeat(PASSWORD_MAX_CHARS + 1)})),
                ConnectError::Password,
            ),
            (
                json!({"v": 1, "id": "oq37kpgczt"}).to_string(),
                ConnectError::Password,
            ),
        ];
        for (input, expected) in cases {
            assert_eq!(parse_connect_json(&input), Err(expected), "{input}");
        }
    }

    #[test]
    fn stdin_is_bounded() {
        assert_eq!(read_request("{}".as_bytes()).unwrap(), "{}");
        let exactly = vec![b' '; MAX_STDIN_BYTES];
        assert!(read_request(&exactly[..]).is_ok());
        let more = vec![b' '; MAX_STDIN_BYTES + 1];
        assert_eq!(read_request(&more[..]), Err(ConnectError::TooLarge));
        assert_eq!(
            read_request(&[0xff, 0xfe][..]),
            Err(ConnectError::Unreadable)
        );
    }

    #[test]
    fn debug_hides_the_password() {
        let c = parse_connect_json(&request(json!({}))).unwrap();
        assert!(!format!("{c:?}").contains(SPECIAL));
    }

    #[test]
    fn a_one_shot_password_is_never_saved() {
        assert!(!may_save_password(true));
        assert!(may_save_password(false));
    }

    #[test]
    fn login_name_prefers_the_prepared_one() {
        let name = format!("Айбек · oinap:{RID}");
        assert_eq!(login_name(Some(name.clone()), "PC".into()), name);
        assert_eq!(login_name(None, "PC".into()), "PC");
        assert_eq!(login_name(Some("  ".into()), "PC".into()), "PC");
    }

    #[test]
    fn the_rid_of_a_prepared_name_is_read_by_the_station() {
        let name = format!("Айбек · oinap:{RID}");
        assert_eq!(
            crate::rid::parse_rid(&name).map(|u| u.to_string()),
            Some(RID.to_owned())
        );
    }

    #[test]
    fn plan_hands_the_link_to_a_running_instance() {
        let mut offered = None;
        let next = plan(request(json!({})).as_bytes(), TOKEN, |uri| {
            offered = Some(uri.to_owned());
            Handoff::Delivered
        });
        assert_eq!(next, Ok(Next::Done));
        assert_eq!(offered.unwrap(), linked_uri());
    }

    #[test]
    fn plan_opens_here_when_no_instance_runs() {
        let next = plan(request(json!({})).as_bytes(), TOKEN, |_| {
            Handoff::NoInstance
        });
        assert_eq!(next, Ok(Next::OpenHere { uri: linked_uri() }));
    }

    #[test]
    fn plan_refuses_before_anything_is_handed_over() {
        let refused = |input: &[u8], expected: ConnectError| {
            let mut called = false;
            let next = plan(input, TOKEN, |_| {
                called = true;
                Handoff::Delivered
            });
            assert_eq!(next, Err(expected));
            assert!(!called, "a refused request must not reach the instance");
        };
        refused(b"not json", ConnectError::NotJson);
        refused(&[0xff], ConnectError::Unreadable);
        refused(
            json!({"v": 1, "id": "oq37kpgczt"}).to_string().as_bytes(),
            ConnectError::Password,
        );
        refused(&vec![b' '; MAX_STDIN_BYTES + 1], ConnectError::TooLarge);
    }

    #[test]
    fn only_the_users_own_secret_is_trusted() {
        assert!(trusted(TOKEN, TOKEN));
        assert!(!trusted("", ""));
        assert!(!trusted("short", "short"));
        assert!(!trusted(TOKEN, "fedcba9876543210fedcba9876543210"));
        assert!(!trusted(&TOKEN[1..], TOKEN));
        assert!(!trusted("", TOKEN));
    }

    #[test]
    fn a_session_takes_its_entry_once() {
        let mut r = Prepare::default();
        let t0 = Instant::now();
        r.prepare(
            t0,
            "o1",
            true,
            Some("A · oinap:x".into()),
            Some("ПК 07".into()),
        );
        let taken = r.take(t0, "o1");
        assert_eq!(
            taken,
            Taken {
                one_shot: true,
                my_name: Some("A · oinap:x".into()),
                label: Some("ПК 07".into())
            }
        );
        assert!(r.is_empty(), "taking removes the entry");
        assert_eq!(r.take(t0, "o1"), Taken::default());
    }

    #[test]
    fn an_untrusted_link_keeps_its_name_but_no_label_and_its_password_is_one_shot() {
        let mut r = Prepare::default();
        let t0 = Instant::now();
        r.prepare(
            t0,
            "o2",
            false,
            Some("A · oinap:x".into()),
            Some("Spoof".into()),
        );
        assert_eq!(
            r.take(t0, "o2"),
            Taken {
                one_shot: true,
                my_name: Some("A · oinap:x".into()),
                label: None
            }
        );
    }

    #[test]
    fn a_derived_session_inherits_one_shot_name_and_label_of_its_source() {
        let source = Taken {
            one_shot: true,
            my_name: Some("A · oinap:x".into()),
            label: Some("ПК 07".into()),
        };
        // Transfer file, Terminal, TCP tunnel: a new session of the same partner, nothing prepared.
        let derived = inherit(Taken::default(), source.clone());
        assert_eq!(derived, source);
        assert!(!may_save_password(derived.one_shot));
    }

    #[test]
    fn inheriting_never_clears_one_shot_and_prefers_the_sources_names() {
        let own = Taken {
            one_shot: true,
            my_name: Some("own".into()),
            label: None,
        };
        let d = inherit(own, Taken::default());
        assert!(d.one_shot, "one-shot stays when the source had none");
        assert_eq!(d.my_name.as_deref(), Some("own"));
        let d = inherit(
            Taken {
                my_name: Some("own".into()),
                ..Taken::default()
            },
            Taken {
                my_name: Some("src".into()),
                ..Taken::default()
            },
        );
        assert_eq!(d.my_name.as_deref(), Some("src"));
        assert!(!d.one_shot);
    }

    #[test]
    fn an_unprepared_partner_is_not_one_shot() {
        assert_eq!(
            Prepare::default().take(Instant::now(), "o3"),
            Taken::default()
        );
    }

    #[test]
    fn an_entry_expires_after_two_minutes_but_stays_one_shot() {
        let mut r = Prepare::default();
        let t0 = Instant::now();
        r.prepare(t0, "o4", true, Some("A".into()), Some("L".into()));
        let fresh = r.take(t0 + PREPARED_TTL, "o4");
        assert_eq!(
            fresh.label.as_deref(),
            Some("L"),
            "exactly at the limit is fresh"
        );
        r.prepare(t0, "o4", true, Some("A".into()), Some("L".into()));
        let stale = r.take(t0 + PREPARED_TTL + Duration::from_secs(1), "o4");
        assert_eq!(
            stale,
            Taken {
                one_shot: true,
                my_name: None,
                label: None
            }
        );
        assert!(r.is_empty());
    }

    #[test]
    fn a_full_registry_evicts_the_oldest_and_never_refuses() {
        let mut r = Prepare::default();
        let t0 = Instant::now();
        for i in 0..MAX_PREPARED {
            r.prepare(
                t0 + Duration::from_secs(i as u64),
                &format!("o{i}"),
                true,
                None,
                None,
            );
        }
        assert_eq!(r.len(), MAX_PREPARED);
        r.prepare(t0 + Duration::from_secs(1000), "new", true, None, None);
        assert_eq!(r.len(), MAX_PREPARED, "bounded");
        assert!(!r.take(t0, "o0").one_shot, "the oldest was evicted");
        assert!(r.take(t0, "o1").one_shot, "the next oldest stays");
        assert!(r.take(t0, "new").one_shot, "the new one is there");
        // Replacing a known id does not evict anything.
        let mut r = Prepare::default();
        for i in 0..MAX_PREPARED {
            r.prepare(t0, &format!("o{i}"), true, None, None);
        }
        r.prepare(t0, "o5", true, Some("N".into()), None);
        assert_eq!(r.len(), MAX_PREPARED);
        assert!(r.take(t0, "o0").one_shot);
    }

    #[test]
    fn the_global_registry_prepares_and_hands_over() {
        assert!(prepare(
            "oglobal001",
            true,
            Some("A".into()),
            Some("L".into())
        ));
        let taken = take_session("oglobal001");
        assert_eq!(taken.label.as_deref(), Some("L"));
        assert_eq!(take_session("oglobal001"), Taken::default());
    }

    #[test]
    fn the_label_never_replaces_the_id() {
        assert_eq!(tab_label("oq37kpgczt", Some("ПК 07")), "ПК 07 · oq37kpgczt");
        assert_eq!(tab_label("oq37kpgczt", Some("  ")), "oq37kpgczt");
        assert_eq!(tab_label("oq37kpgczt", None), "oq37kpgczt");
        assert!(tab_label("oq37kpgczt", Some("1508372649")).ends_with("oq37kpgczt"));
    }

    #[test]
    fn a_logged_link_never_shows_its_query() {
        let uri = format!("{}&tok={TOKEN}", vector()["uri"].as_str().unwrap());
        let shown = redact_uri(&uri);
        assert_eq!(shown, "oinap-remote://connect?<redacted>");
        for secret in [SPECIAL, TOKEN, "a%26b", "oq37kpgczt"] {
            assert!(!shown.contains(secret), "{secret}");
        }
        assert_eq!(
            redact_uri("OINAP-REMOTE://connect?pw=x"),
            "OINAP-REMOTE://connect?<redacted>"
        );
        assert_eq!(
            redact_uri("oinap-remote://connect"),
            "oinap-remote://connect"
        );
        assert_eq!(
            redact_uri("rustdesk://connection/new/123"),
            "rustdesk://connection/new/123"
        );
        assert_eq!(redact_uri("é"), "é");
        assert_eq!(redact_uri(""), "");
    }

    #[test]
    fn the_prepare_path_never_fills_up() {
        // The path of `main_oinap_prepare_connect`: more links than the registry holds, none taken.
        for i in 0..MAX_PREPARED * 3 {
            assert!(
                prepare(&format!("ostorm{i:05}"), true, None, None),
                "link {i}"
            );
        }
        assert!(prepare("ostormlast", true, None, None));
        assert!(take_session("ostormlast").one_shot);
    }
}
