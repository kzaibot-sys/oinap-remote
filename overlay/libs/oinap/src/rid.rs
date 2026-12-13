//! Which release (staff action in the Oinap admin) a connection belongs to.
//!
//! The admin client sends `LoginRequest.my_name = "<staff name> · oinap:<releaseId>"`. The station
//! takes the release ID from the end of that name ([`parse_rid`], the pattern
//! `oinap:([0-9a-f-]{36})$` read strictly as a lowercase hyphenated UUID) and writes it to the
//! connection journal as `rid`. A name without it gives `rid: null`.

use std::fmt;

/// A UUID, kept as its 16 bytes and printed lowercase hyphenated (`8-4-4-4-12`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Uuid([u8; 16]);

/// Length of a hyphenated UUID.
const UUID_LEN: usize = 36;
const MARKER: &str = "oinap:";
/// Positions of the hyphens in `8-4-4-4-12`.
const HYPHENS: [usize; 4] = [8, 13, 18, 23];

impl Uuid {
    /// Parses exactly a lowercase hyphenated UUID (`5b0d7c1e-3f2a-4c55-9a51-2f7c0b1d9e44`).
    pub fn parse_lower_hyphenated(text: &str) -> Option<Uuid> {
        let bytes = text.as_bytes();
        if bytes.len() != UUID_LEN {
            return None;
        }
        let mut out = [0u8; 16];
        let mut nibbles = 0usize;
        for (i, &c) in bytes.iter().enumerate() {
            if HYPHENS.contains(&i) {
                if c != b'-' {
                    return None;
                }
                continue;
            }
            let value = match c {
                b'0'..=b'9' => c - b'0',
                b'a'..=b'f' => c - b'a' + 10,
                _ => return None,
            };
            out[nibbles / 2] |= value << if nibbles & 1 == 0 { 4 } else { 0 };
            nibbles += 1;
        }
        Some(Uuid(out))
    }

    pub fn as_bytes(&self) -> &[u8; 16] {
        &self.0
    }
}

impl fmt::Display for Uuid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, b) in self.0.iter().enumerate() {
            if matches!(i, 4 | 6 | 8 | 10) {
                f.write_str("-")?;
            }
            write!(f, "{b:02x}")?;
        }
        Ok(())
    }
}

/// The release ID at the end of the peer's `my_name` (`... · oinap:<uuid>`), if there is one.
pub fn parse_rid(my_name: &str) -> Option<Uuid> {
    let start = my_name.len().checked_sub(MARKER.len() + UUID_LEN)?;
    // Byte slicing: a suffix that starts inside a multi-byte character is not ours.
    let suffix = my_name.get(start..)?;
    Uuid::parse_lower_hyphenated(suffix.strip_prefix(MARKER)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RID: &str = "5b0d7c1e-3f2a-4c55-9a51-2f7c0b1d9e44";

    #[test]
    fn staff_name_carries_the_release_id() {
        let rid = parse_rid("Айбек · oinap:5b0d7c1e-3f2a-4c55-9a51-2f7c0b1d9e44").unwrap();
        assert_eq!(rid.to_string(), RID);
        assert_eq!(rid, Uuid::parse_lower_hyphenated(RID).unwrap());
        assert_eq!(rid.as_bytes()[0], 0x5b);
        assert_eq!(rid.as_bytes()[15], 0x44);
    }

    #[test]
    fn names_without_a_release_id() {
        for name in [
            "DESKTOP-1",
            "",
            "oinap:",
            RID,
            "Айбек · oinap:5B0D7C1E-3F2A-4C55-9A51-2F7C0B1D9E44",
            "Айбек · oinap:5b0d7c1e-3f2a-4c55-9a51-2f7c0b1d9e44 ",
            "Айбек · oinap:5b0d7c1e-3f2a-4c55-9a51-2f7c0b1d9e4",
            "Айбек · oinap:5b0d7c1e3f2a-4c55-9a51-2f7c0b1d9e44-",
            "Айбек · oinap:5b0d7c1e-3f2a-4c55-9a51-2f7c0b1d9e4g",
            "Айбек · oinap 5b0d7c1e-3f2a-4c55-9a51-2f7c0b1d9e44",
            "Айбек · oinap:5b0d7c1e-3f2a-4c55-9a51-2f7c0b1d9eä",
        ] {
            assert_eq!(parse_rid(name), None, "{name:?}");
        }
    }

    #[test]
    fn only_the_end_of_the_name_counts() {
        assert_eq!(
            parse_rid("oinap:5b0d7c1e-3f2a-4c55-9a51-2f7c0b1d9e44 · Айбек"),
            None
        );
        assert_eq!(
            parse_rid("oinap:5b0d7c1e-3f2a-4c55-9a51-2f7c0b1d9e44")
                .unwrap()
                .to_string(),
            RID
        );
        // A name made of multi-byte characters right up to the suffix.
        assert_eq!(
            parse_rid("ААААААААААААААААААААААААААААААААААААААААААА").map(|u| u.to_string()),
            None
        );
    }

    #[test]
    fn vectors() {
        let v: serde_json::Value =
            serde_json::from_str(include_str!("../tests/vectors/remote-v1.json")).unwrap();
        let section = v["rid"].as_object().expect("rid section");
        assert!(section.len() >= 2);
        for (name, case) in section {
            let expected = case["rid"].as_str().map(str::to_owned);
            let got = parse_rid(case["myName"].as_str().unwrap()).map(|u| u.to_string());
            assert_eq!(got, expected, "rid.{name}");
        }
    }
}
