//! `OinapRemote.exe --oinap-status`: one JSON line on stdout.
//!
//! `{"v":1,"version":"…","id":"…","registered":true|false,"connections":[{"connId":1,
//! "mode":"view|control","kind":"desktop|files|terminal","peerId":"…","since":"ISO"}],
//! "viewPasswordSet":true|false}`. `viewPasswordSet` is an addition to the plan's contract: when it
//! is `false` (the station lost the view password, e.g. after a salt change) the agent runs
//! `--oinap-apply` again. Also additions, present only when they apply, from a fresh write-free
//! check of the journal location on every call ([`crate::journal_guard::assess`]):
//! `"tamper":"journal_…"` (the location would be refused; the CLI exits 6 and the agent sends a
//! `tamper` event) and `"journalError":"…"` (the location could not be read; exit 0, the agent
//! reports it).
//!
//! The station's server process builds the report (patch `oinap-station-cli-and-events`,
//! `src/oinap_cli.rs`): `registered` from its link to hbbs ([`registered`]), connections from the
//! journal's open sessions that are still authorised ([`connections`]).

use crate::events::{format_at, json_string, Kind, Mode, RemoteEvent};
use crate::journal_guard::Health;

/// One authorised connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusConnection {
    pub conn_id: i32,
    pub mode: Mode,
    pub kind: Kind,
    pub peer_id: String,
    /// When it was let in, milliseconds since the Unix epoch.
    pub since_ms: u64,
}

/// The report `--oinap-status` prints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusReport {
    pub version: String,
    pub id: String,
    pub registered: bool,
    pub connections: Vec<StatusConnection>,
    pub view_password_set: bool,
    /// [`crate::journal_guard::Refusal::as_str`] of the journal's last refusal, if any.
    pub journal_tamper: Option<&'static str>,
    /// Why the journal location could not be read, if it could not.
    pub journal_error: Option<String>,
}

/// `(journal_tamper, journal_error)` for a fresh [`Health`] of the journal location.
pub fn journal_fields(health: &Health) -> (Option<&'static str>, Option<String>) {
    match health {
        Health::Clean => (None, None),
        Health::Tamper(refusal) => (Some(refusal.as_str()), None),
        Health::Error(text) => (None, Some(text.clone())),
    }
}

/// Whether the station is registered with hbbs: the rendezvous link is up (upstream's online
/// state, a latency above 0) and hbbs confirmed this ID's key.
pub fn registered(online_state: i64, key_confirmed: bool) -> bool {
    online_state > 0 && key_confirmed
}

/// The status connections: the journal's open sessions whose connection is still authorised
/// (`authorised` holds upstream's authorised connection IDs), oldest first.
pub fn connections(open: &[RemoteEvent], authorised: &[i32]) -> Vec<StatusConnection> {
    open.iter()
        .filter(|ev| authorised.contains(&ev.conn_id))
        .map(|ev| StatusConnection {
            conn_id: ev.conn_id,
            mode: ev.mode,
            kind: ev.kind,
            peer_id: ev.peer_id.clone(),
            since_ms: ev.at_ms,
        })
        .collect()
}

/// The report as one JSON line (no newline). Field order is fixed.
pub fn to_json(report: &StatusReport) -> String {
    let connections: Vec<String> = report
        .connections
        .iter()
        .map(|c| {
            format!(
                r#"{{"connId":{},"mode":"{}","kind":"{}","peerId":{},"since":"{}"}}"#,
                c.conn_id,
                c.mode.as_str(),
                c.kind.as_str(),
                json_string(&c.peer_id),
                format_at(c.since_ms)
            )
        })
        .collect();
    let tamper = report
        .journal_tamper
        .map(|reason| format!(r#","tamper":{}"#, json_string(reason)))
        .unwrap_or_default();
    let error = report
        .journal_error
        .as_deref()
        .map(|text| format!(r#","journalError":{}"#, json_string(text)))
        .unwrap_or_default();
    format!(
        r#"{{"v":1,"version":{},"id":{},"registered":{},"connections":[{}],"viewPasswordSet":{}{}{}}}"#,
        json_string(&report.version),
        json_string(&report.id),
        report.registered,
        connections.join(","),
        report.view_password_set,
        tamper,
        error
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::events::Ev;

    fn sample() -> StatusReport {
        StatusReport {
            version: "1.5.5-oinap.1".into(),
            id: "oq37kpgczt".into(),
            registered: true,
            connections: vec![
                StatusConnection {
                    conn_id: 7,
                    mode: Mode::Control,
                    kind: Kind::Desktop,
                    peer_id: "oadmin0001".into(),
                    since_ms: 1_797_156_930_123,
                },
                StatusConnection {
                    conn_id: 8,
                    mode: Mode::View,
                    kind: Kind::Files,
                    peer_id: "1508372649".into(),
                    since_ms: 1_797_156_990_456,
                },
            ],
            view_password_set: true,
            journal_tamper: None,
            journal_error: None,
        }
    }

    #[test]
    fn sample_matches_the_vector() {
        let v: serde_json::Value =
            serde_json::from_str(include_str!("../tests/vectors/remote-v1.json")).unwrap();
        assert_eq!(
            to_json(&sample()),
            v["status"]["sample"]["json"].as_str().unwrap()
        );
    }

    #[test]
    fn empty_report() {
        let report = StatusReport {
            version: "1.5.5-oinap.1".into(),
            id: "".into(),
            registered: false,
            connections: vec![],
            view_password_set: false,
            journal_tamper: None,
            journal_error: None,
        };
        assert_eq!(
            to_json(&report),
            r#"{"v":1,"version":"1.5.5-oinap.1","id":"","registered":false,"connections":[],"viewPasswordSet":false}"#
        );
    }

    #[test]
    fn journal_health_fields() {
        use crate::journal_guard::{Health, Refusal};
        assert_eq!(journal_fields(&Health::Clean), (None, None));
        assert_eq!(
            journal_fields(&Health::Tamper(Refusal::Owner)),
            (Some("journal_owner"), None)
        );
        assert_eq!(
            journal_fields(&Health::Error("Access is denied".into())),
            (None, Some("Access is denied".to_owned()))
        );
    }

    #[test]
    fn journal_tamper_and_error_are_reported_only_when_present() {
        let mut report = sample();
        assert!(!to_json(&report).contains("tamper"));
        assert!(!to_json(&report).contains("journalError"));
        report.journal_tamper = Some(crate::journal_guard::Refusal::Links.as_str());
        let json = to_json(&report);
        assert!(json.ends_with(r#""viewPasswordSet":true,"tamper":"journal_hard_link"}"#));
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed["tamper"], "journal_hard_link");

        let mut report = sample();
        report.journal_error = Some("disk \"C:\" gone".into());
        let parsed: serde_json::Value = serde_json::from_str(&to_json(&report)).unwrap();
        assert_eq!(parsed["journalError"], "disk \"C:\" gone");
        assert!(parsed.get("tamper").is_none());
    }

    #[test]
    fn strings_are_escaped() {
        let mut report = sample();
        report.connections[0].peer_id = "a\"b\n".into();
        let parsed: serde_json::Value = serde_json::from_str(&to_json(&report)).unwrap();
        assert_eq!(parsed["connections"][0]["peerId"], "a\"b\n");
    }

    #[test]
    fn registered_needs_the_link_and_a_confirmed_key() {
        assert!(registered(35, true));
        assert!(registered(1, true));
        assert!(!registered(35, false));
        assert!(!registered(0, true));
        assert!(!registered(-1, true));
        assert!(!registered(0, false));
    }

    #[test]
    fn only_authorised_sessions_are_listed() {
        let ev = |id: i32| RemoteEvent {
            ev: Ev::Connected,
            conn_id: id,
            peer_id: format!("p{id}"),
            peer_name: "n".into(),
            rid: None,
            mode: Mode::View,
            kind: Kind::Terminal,
            at_ms: id as u64,
        };
        let open = [ev(3), ev(1), ev(2)];
        let listed = connections(&open, &[2, 3, 9]);
        assert_eq!(
            listed,
            vec![
                StatusConnection {
                    conn_id: 3,
                    mode: Mode::View,
                    kind: Kind::Terminal,
                    peer_id: "p3".into(),
                    since_ms: 3,
                },
                StatusConnection {
                    conn_id: 2,
                    mode: Mode::View,
                    kind: Kind::Terminal,
                    peer_id: "p2".into(),
                    since_ms: 2,
                },
            ]
        );
        assert!(connections(&open, &[]).is_empty());
    }
}
