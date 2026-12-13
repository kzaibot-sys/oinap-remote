//! `OinapRemote.exe --oinap-status`: one JSON line on stdout.
//!
//! `{"v":1,"version":"…","id":"…","registered":true|false,"connections":[{"connId":1,
//! "mode":"view|control","kind":"desktop|files|terminal","peerId":"…","since":"ISO"}],
//! "viewPasswordSet":true|false}`. `viewPasswordSet` is an addition to the plan's contract: when it
//! is `false` (the station lost the view password, e.g. after a salt change) the agent runs
//! `--oinap-apply` again. Also additions, present only when they apply, from a fresh write-free
//! check of the journal location on every call ([`crate::journal_guard::assess`]):
//! `"tamper":"journal_…","tamperSource":"recorded"|"live"` (an append was refused since the server
//! started, kept until it restarts, or this call's check refuses the location; the CLI exits 6 and
//! the agent sends a `tamper` event) and `"journalError":"…"` (this call's check could not read the
//! location; exit 0, the agent reports it).
//!
//! The station's server process builds the report (patch `oinap-station-cli-and-events`,
//! `src/oinap_cli.rs`): `registered` from its link to hbbs ([`registered`]), connections from the
//! journal's open sessions that are still authorised ([`connections`]).

use crate::events::{format_at, json_string, Kind, Mode, RemoteEvent};
use crate::journal_guard::{Health, Refusal};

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
    /// The journal location's fields ([`journal_fields`]).
    pub journal: JournalFields,
}

/// What `--oinap-status` says about the journal location.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JournalFields {
    /// `"tamper"`: [`Refusal::as_str`].
    pub tamper: Option<&'static str>,
    /// `"tamperSource"`: `"recorded"` (an append was refused since the server started) or
    /// `"live"` (only this call's check refuses the location).
    pub tamper_source: Option<&'static str>,
    /// `"journalError"`: this call's check could not read the location.
    pub error: Option<String>,
}

/// The journal fields from the refusal recorded since the server started
/// ([`crate::events::recorded_tamper`]) and this call's write-free check. A recorded refusal is
/// reported even when the location looks clean now (the junction can be gone before the agent
/// polls) and wins over a live one; `journalError` is live only.
pub fn journal_fields(recorded: Option<Refusal>, live: &Health) -> JournalFields {
    let live_refusal = match live {
        Health::Tamper(refusal) => Some(*refusal),
        _ => None,
    };
    let (tamper, tamper_source) = match (recorded, live_refusal) {
        (Some(refusal), _) => (Some(refusal.as_str()), Some("recorded")),
        (None, Some(refusal)) => (Some(refusal.as_str()), Some("live")),
        (None, None) => (None, None),
    };
    JournalFields {
        tamper,
        tamper_source,
        error: match live {
            Health::Error(text) => Some(text.clone()),
            _ => None,
        },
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
    let tamper = match (report.journal.tamper, report.journal.tamper_source) {
        (Some(reason), Some(source)) => format!(
            r#","tamper":{},"tamperSource":{}"#,
            json_string(reason),
            json_string(source)
        ),
        (Some(reason), None) => format!(r#","tamper":{}"#, json_string(reason)),
        _ => String::new(),
    };
    let error = report
        .journal
        .error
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
            journal: JournalFields::default(),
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
            journal: JournalFields::default(),
        };
        assert_eq!(
            to_json(&report),
            r#"{"v":1,"version":"1.5.5-oinap.1","id":"","registered":false,"connections":[],"viewPasswordSet":false}"#
        );
    }

    #[test]
    fn journal_health_fields() {
        use crate::journal_guard::{Health, Refusal};
        let none = JournalFields {
            tamper: None,
            tamper_source: None,
            error: None,
        };
        assert_eq!(journal_fields(None, &Health::Clean), none);
        // Found only by the live check.
        assert_eq!(
            journal_fields(None, &Health::Tamper(Refusal::Owner)),
            JournalFields {
                tamper: Some("journal_owner"),
                tamper_source: Some("live"),
                error: None,
            }
        );
        // An append was refused, the junction is gone again: still reported, as recorded.
        assert_eq!(
            journal_fields(Some(Refusal::ReparsePoint), &Health::Clean),
            JournalFields {
                tamper: Some("journal_reparse_point"),
                tamper_source: Some("recorded"),
                error: None,
            }
        );
        // Both: the recorded refusal wins.
        assert_eq!(
            journal_fields(Some(Refusal::ReparsePoint), &Health::Tamper(Refusal::Links)),
            JournalFields {
                tamper: Some("journal_reparse_point"),
                tamper_source: Some("recorded"),
                error: None,
            }
        );
        // journalError is live only, and stands beside a recorded tamper.
        assert_eq!(
            journal_fields(None, &Health::Error("Access is denied".into())),
            JournalFields {
                tamper: None,
                tamper_source: None,
                error: Some("Access is denied".to_owned()),
            }
        );
        assert_eq!(
            journal_fields(Some(Refusal::Links), &Health::Error("gone".into())),
            JournalFields {
                tamper: Some("journal_hard_link"),
                tamper_source: Some("recorded"),
                error: Some("gone".to_owned()),
            }
        );
    }

    #[test]
    fn journal_tamper_and_error_are_reported_only_when_present() {
        let mut report = sample();
        assert!(!to_json(&report).contains("tamper"));
        assert!(!to_json(&report).contains("journalError"));
        report.journal.tamper = Some(crate::journal_guard::Refusal::Links.as_str());
        report.journal.tamper_source = Some("recorded");
        let json = to_json(&report);
        assert!(json.ends_with(
            r#""viewPasswordSet":true,"tamper":"journal_hard_link","tamperSource":"recorded"}"#
        ));
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed["tamper"], "journal_hard_link");
        assert_eq!(parsed["tamperSource"], "recorded");

        let mut report = sample();
        report.journal.error = Some("disk \"C:\" gone".into());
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
