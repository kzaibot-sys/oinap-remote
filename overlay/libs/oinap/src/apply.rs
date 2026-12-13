//! `OinapRemote.exe --oinap-apply`: what the agent sends on stdin, and its checks.
//!
//! stdin is one JSON object `{"v":1,"id":"<id>","viewPassword":"…","controlPassword":"…"}`
//! (at most [`MAX_STDIN_BYTES`]). Passwords are never passed on the command line. A request that
//! does not pass [`parse_apply`] exits with code 2 ([`crate::cli::EXIT_BAD_REQUEST`]) before the
//! station's IPC is touched. Unknown fields are ignored (the protocol only grows).

use std::{fmt, io::Read};

/// Largest stdin `--oinap-apply` reads; anything longer is refused.
pub const MAX_STDIN_BYTES: usize = 4096;
/// Shortest and longest password the station accepts (the agent makes 24 characters).
pub const PASSWORD_MIN_CHARS: usize = 16;
pub const PASSWORD_MAX_CHARS: usize = 64;

/// What the agent asks the station to apply.
#[derive(Clone, PartialEq, Eq)]
pub struct ApplyRequest {
    pub id: String,
    pub view_password: String,
    pub control_password: String,
}

/// Never prints the passwords.
impl fmt::Debug for ApplyRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ApplyRequest")
            .field("id", &self.id)
            .field("view_password", &"<redacted>")
            .field("control_password", &"<redacted>")
            .finish()
    }
}

/// Why a request was refused. Every variant exits with code 2.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplyError {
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
    /// `viewPassword` is missing or not 16 to 64 printable ASCII characters.
    ViewPassword,
    /// `controlPassword` is missing or not 16 to 64 printable ASCII characters.
    ControlPassword,
    /// The two passwords are the same.
    SamePasswords,
}

impl ApplyError {
    /// A short English reason for stderr (no secrets).
    pub fn reason(self) -> &'static str {
        match self {
            ApplyError::TooLarge => "stdin is larger than 4 KiB",
            ApplyError::Unreadable => "stdin is not readable UTF-8",
            ApplyError::NotJson => "stdin is not a JSON object",
            ApplyError::Version => "v must be 1",
            ApplyError::Id => "id must match ^[a-z][a-z0-9_-]{5,15}$",
            ApplyError::ViewPassword => "viewPassword must be 16-64 printable ASCII characters",
            ApplyError::ControlPassword => {
                "controlPassword must be 16-64 printable ASCII characters"
            }
            ApplyError::SamePasswords => "viewPassword and controlPassword must differ",
        }
    }
}

/// `^[a-z][a-z0-9_-]{5,15}$`: our IDs (`o` + 9 base32 characters) and their fallbacks
/// (`<id>-<n>`). Stricter than upstream's `--set-id` check (`^[a-zA-Z][\w-]{5,15}$`).
pub fn id_acceptable(id: &str) -> bool {
    let bytes = id.as_bytes();
    (6..=16).contains(&bytes.len())
        && bytes[0].is_ascii_lowercase()
        && bytes[1..]
            .iter()
            .all(|&b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

/// 16 to 64 printable ASCII characters (space included).
pub fn password_acceptable(password: &str) -> bool {
    (PASSWORD_MIN_CHARS..=PASSWORD_MAX_CHARS).contains(&password.len())
        && password.bytes().all(|b| (0x20..=0x7e).contains(&b))
}

/// Parses and checks the request.
pub fn parse_apply(json: &str) -> Result<ApplyRequest, ApplyError> {
    let value: serde_json::Value = serde_json::from_str(json).map_err(|_| ApplyError::NotJson)?;
    let object = value.as_object().ok_or(ApplyError::NotJson)?;
    if object.get("v").and_then(serde_json::Value::as_u64) != Some(1) {
        return Err(ApplyError::Version);
    }
    let text = |key: &str| object.get(key).and_then(serde_json::Value::as_str);
    let id = text("id")
        .filter(|id| id_acceptable(id))
        .ok_or(ApplyError::Id)?;
    let view = text("viewPassword")
        .filter(|p| password_acceptable(p))
        .ok_or(ApplyError::ViewPassword)?;
    let control = text("controlPassword")
        .filter(|p| password_acceptable(p))
        .ok_or(ApplyError::ControlPassword)?;
    if view == control {
        return Err(ApplyError::SamePasswords);
    }
    Ok(ApplyRequest {
        id: id.to_owned(),
        view_password: view.to_owned(),
        control_password: control.to_owned(),
    })
}

/// Reads all of stdin, refusing more than [`MAX_STDIN_BYTES`].
pub fn read_request<R: Read>(reader: R) -> Result<String, ApplyError> {
    let mut bytes = Vec::with_capacity(MAX_STDIN_BYTES);
    // One byte past the limit tells "exactly 4 KiB" from "more".
    reader
        .take(MAX_STDIN_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| ApplyError::Unreadable)?;
    if bytes.len() > MAX_STDIN_BYTES {
        return Err(ApplyError::TooLarge);
    }
    String::from_utf8(bytes).map_err(|_| ApplyError::Unreadable)
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIEW: &str = "Vw7#kQ2&pL9+xZ4%";
    const CONTROL: &str = "Ct3/mN8=rT1 yB6#u";

    fn request(id: &str, view: &str, control: &str) -> String {
        serde_json::json!({"v": 1, "id": id, "viewPassword": view, "controlPassword": control})
            .to_string()
    }

    #[test]
    fn valid_request_passes() {
        let r = parse_apply(&request("oq37kpgczt", VIEW, CONTROL)).unwrap();
        assert_eq!(r.id, "oq37kpgczt");
        assert_eq!(r.view_password, VIEW);
        assert_eq!(r.control_password, CONTROL);
        // The fallback ID and unknown fields.
        let mut v: serde_json::Value =
            serde_json::from_str(&request("oq37kpgczt-2", VIEW, CONTROL)).unwrap();
        v["future"] = serde_json::json!({"x": 1});
        assert_eq!(parse_apply(&v.to_string()).unwrap().id, "oq37kpgczt-2");
    }

    #[test]
    fn debug_hides_the_passwords() {
        let r = parse_apply(&request("oq37kpgczt", VIEW, CONTROL)).unwrap();
        let text = format!("{r:?}");
        assert!(!text.contains(VIEW) && !text.contains(CONTROL), "{text}");
        assert!(text.contains("oq37kpgczt"));
    }

    #[test]
    fn bad_requests_are_refused() {
        let cases: Vec<(String, ApplyError)> = vec![
            (request("1abc", VIEW, CONTROL), ApplyError::Id),
            (request("1abcdefg", VIEW, CONTROL), ApplyError::Id),
            (request("oq37k", VIEW, CONTROL), ApplyError::Id),
            (request("oq37kpgczt0123456", VIEW, CONTROL), ApplyError::Id),
            (request("Oq37kpgczt", VIEW, CONTROL), ApplyError::Id),
            (request("oq37kpg czt", VIEW, CONTROL), ApplyError::Id),
            (request("oq37kpgczt\n", VIEW, CONTROL), ApplyError::Id),
            (request("oq37kpgczт", VIEW, CONTROL), ApplyError::Id),
            (
                request("oq37kpgczt", "0123456789abcde", CONTROL),
                ApplyError::ViewPassword,
            ),
            (
                request("oq37kpgczt", VIEW, "0123456789abcde"),
                ApplyError::ControlPassword,
            ),
            (
                request("oq37kpgczt", &"x".repeat(65), CONTROL),
                ApplyError::ViewPassword,
            ),
            (
                request("oq37kpgczt", "пароль-пароль-пароль", CONTROL),
                ApplyError::ViewPassword,
            ),
            (
                request("oq37kpgczt", VIEW, "0123456789abcdef\t"),
                ApplyError::ControlPassword,
            ),
            (
                request("oq37kpgczt", VIEW, "0123456789abcdef\u{7f}"),
                ApplyError::ControlPassword,
            ),
            (request("oq37kpgczt", VIEW, VIEW), ApplyError::SamePasswords),
            (
                r#"{"v":2,"id":"oq37kpgczt","viewPassword":"Vw7#kQ2&pL9+xZ4%","controlPassword":"Ct3/mN8=rT1 yB6#u"}"#.into(),
                ApplyError::Version,
            ),
            (
                r#"{"v":"1","id":"oq37kpgczt","viewPassword":"Vw7#kQ2&pL9+xZ4%","controlPassword":"Ct3/mN8=rT1 yB6#u"}"#.into(),
                ApplyError::Version,
            ),
            (
                r#"{"v":1.0,"id":"oq37kpgczt","viewPassword":"Vw7#kQ2&pL9+xZ4%","controlPassword":"Ct3/mN8=rT1 yB6#u"}"#.into(),
                ApplyError::Version,
            ),
            (
                r#"{"id":"oq37kpgczt","viewPassword":"Vw7#kQ2&pL9+xZ4%","controlPassword":"Ct3/mN8=rT1 yB6#u"}"#.into(),
                ApplyError::Version,
            ),
            (
                r#"{"v":1,"viewPassword":"Vw7#kQ2&pL9+xZ4%","controlPassword":"Ct3/mN8=rT1 yB6#u"}"#.into(),
                ApplyError::Id,
            ),
            (
                r#"{"v":1,"id":"oq37kpgczt","viewPassword":1234567890123456,"controlPassword":"Ct3/mN8=rT1 yB6#u"}"#.into(),
                ApplyError::ViewPassword,
            ),
            (
                r#"{"v":1,"id":"oq37kpgczt","viewPassword":"Vw7#kQ2&pL9+xZ4%"}"#.into(),
                ApplyError::ControlPassword,
            ),
            ("".into(), ApplyError::NotJson),
            ("[1]".into(), ApplyError::NotJson),
            ("{\"v\":1".into(), ApplyError::NotJson),
            ("null".into(), ApplyError::NotJson),
        ];
        for (json, err) in cases {
            assert_eq!(parse_apply(&json), Err(err), "{json}");
        }
    }

    #[test]
    fn password_rules() {
        assert!(password_acceptable(&"a".repeat(16)));
        assert!(password_acceptable(&"~".repeat(64)));
        assert!(password_acceptable("a&b#c+d%e/f=g h!"));
        assert!(!password_acceptable(&"a".repeat(15)));
        assert!(!password_acceptable(&"a".repeat(65)));
        assert!(!password_acceptable(""));
        // 16 characters but more bytes: not ASCII.
        assert!(!password_acceptable("ааааааааааааааа1"));
    }

    #[test]
    fn id_rules() {
        for id in [
            "oq37kpgczt",
            "oxsmj66ebd",
            "oq37kpgczt-9",
            "a_b-c1",
            "abcdefghijklmnop",
        ] {
            assert!(id_acceptable(id), "{id}");
        }
        for id in [
            "",
            "abcde",
            "abcdefghijklmnopq",
            "-abcdef",
            "_abcdef",
            "9abcdef",
            "abc.def",
        ] {
            assert!(!id_acceptable(id), "{id}");
        }
    }

    #[test]
    fn station_ids_from_the_vectors_are_accepted() {
        let v: serde_json::Value =
            serde_json::from_str(include_str!("../tests/vectors/remote-v1.json")).unwrap();
        let ids = v["remoteId"].as_object().expect("remoteId section");
        assert!(ids.len() >= 3);
        for (name, case) in ids {
            let id = case["remoteId"].as_str().unwrap();
            assert!(id_acceptable(id), "remoteId.{name}: {id}");
        }
        let fallback = &ids["fallback"];
        assert_eq!(
            format!("{}-{}", fallback["id"].as_str().unwrap(), fallback["n"]),
            fallback["remoteId"].as_str().unwrap()
        );
    }

    #[test]
    fn stdin_is_limited_to_4_kib() {
        let ok = "x".repeat(MAX_STDIN_BYTES);
        assert_eq!(read_request(ok.as_bytes()).unwrap().len(), MAX_STDIN_BYTES);
        let big = "x".repeat(MAX_STDIN_BYTES + 1);
        assert_eq!(read_request(big.as_bytes()), Err(ApplyError::TooLarge));
        assert_eq!(read_request(&[0xff, 0xfe][..]), Err(ApplyError::Unreadable));
        assert_eq!(read_request(&b""[..]).unwrap(), "");
    }

    #[test]
    fn vectors() {
        let v: serde_json::Value =
            serde_json::from_str(include_str!("../tests/vectors/remote-v1.json")).unwrap();
        let section = v["apply"].as_object().expect("apply section");
        for name in [
            "valid",
            "idStartsWithDigit",
            "shortPassword",
            "samePasswords",
            "version2",
        ] {
            assert!(section.contains_key(name), "apply.{name}");
        }
        for (name, case) in section {
            let stdin = case["stdin"].as_str().unwrap();
            let result = parse_apply(stdin);
            match case["error"].as_str() {
                None => {
                    let r = result.unwrap_or_else(|e| panic!("apply.{name}: {e:?}"));
                    assert_eq!(r.id, case["id"].as_str().unwrap(), "apply.{name}");
                    assert_eq!(case["exitCode"], 0, "apply.{name}");
                }
                Some(error) => {
                    let e = result.expect_err(name);
                    assert_eq!(format!("{e:?}"), error, "apply.{name}");
                    assert_eq!(case["exitCode"], 2, "apply.{name}");
                }
            }
        }
        // `apply.valid` is exactly the shape the agent writes.
        let valid = section["valid"]["stdin"].as_str().unwrap();
        let keys: Vec<_> = serde_json::from_str::<serde_json::Value>(valid)
            .unwrap()
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect();
        assert_eq!(keys.len(), 4);
    }
}
