//! Whether the station may write its journal where it is about to: the pure decisions.
//!
//! The journal is written by the station's server process, which runs as LocalSystem, under
//! `%ProgramData%`, where a normal user (the guest) may create folders. Without checks a guest
//! could pre-create `Oinap\remote`, or put a junction or a hard link in it, and have SYSTEM append
//! to, or rename over, a file the guest chose. So before every append and rotation
//! ([`crate::journal_fs`]):
//!
//! - every directory from `%ProgramData%\Oinap` down to the journal directory is created with a
//!   protected DACL (SYSTEM and Administrators full control, inheritance off, nobody else) when it
//!   is missing, and otherwise must pass [`check_dir`]: a real directory, not a reparse point,
//!   owned by SYSTEM or Administrators, no write right for anyone else;
//! - the journal file is opened without following reparse points, and the handle must pass
//!   [`check_file`]: a regular file, not a reparse point, exactly one link. Only a handle that
//!   passed is written to or renamed (rotation).
//!
//! A failed check is a [`Refusal`]: the append fails (the login is refused,
//! `oinap.err.auditUnavailable`). `--oinap-status` runs the same checks afresh without writing
//! ([`assess`]) and reports a refusal as `"tamper"` (exit 6, the agent sends a `tamper` event) and
//! an unreadable location as `"journalError"`.
//!
//! The Win32 side (reading owners, DACLs, attributes and link counts, creating directories) is in
//! [`crate::journal_fs`] behind `cfg(windows)`; this module only decides.

use std::path::{Path, PathBuf};

/// Who an owner SID or an ACE names, as far as the journal cares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trustee {
    /// `S-1-5-18`.
    System,
    /// `S-1-5-32-544`.
    Administrators,
    /// Anybody else, including the owner placeholder `CREATOR OWNER`.
    Other,
}

impl Trustee {
    pub fn trusted(self) -> bool {
        matches!(self, Trustee::System | Trustee::Administrators)
    }
}

/// The kind of an ACE in a DACL.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AceKind {
    /// `ACCESS_ALLOWED_ACE_TYPE`.
    Allow,
    /// `ACCESS_DENIED_ACE_TYPE` and the other deny types: they never grant anything.
    Deny,
    /// Any other type (object, callback, conditional ACEs): its grant cannot be read here, so it
    /// is treated as an allow of everything to anybody.
    Unknown,
}

/// One ACE.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ace {
    pub kind: AceKind,
    pub trustee: Trustee,
    pub mask: u32,
}

/// `FILE_WRITE_DATA` / `FILE_ADD_FILE`.
pub const FILE_WRITE_DATA: u32 = 0x0002;
/// `FILE_APPEND_DATA` / `FILE_ADD_SUBDIRECTORY`.
pub const FILE_APPEND_DATA: u32 = 0x0004;
pub const FILE_WRITE_EA: u32 = 0x0010;
pub const FILE_DELETE_CHILD: u32 = 0x0040;
pub const FILE_WRITE_ATTRIBUTES: u32 = 0x0100;
pub const DELETE: u32 = 0x0001_0000;
pub const WRITE_DAC: u32 = 0x0004_0000;
pub const WRITE_OWNER: u32 = 0x0008_0000;
pub const MAXIMUM_ALLOWED: u32 = 0x0200_0000;
pub const GENERIC_ALL: u32 = 0x1000_0000;
pub const GENERIC_WRITE: u32 = 0x4000_0000;

/// Every right that lets a holder change a directory's contents, its metadata or its DACL.
pub const WRITE_RIGHTS: u32 = FILE_WRITE_DATA
    | FILE_APPEND_DATA
    | FILE_WRITE_EA
    | FILE_DELETE_CHILD
    | FILE_WRITE_ATTRIBUTES
    | DELETE
    | WRITE_DAC
    | WRITE_OWNER
    | MAXIMUM_ALLOWED
    | GENERIC_ALL
    | GENERIC_WRITE;

/// `FILE_ATTRIBUTE_DIRECTORY`.
pub const ATTRIBUTE_DIRECTORY: u32 = 0x0010;
/// `FILE_ATTRIBUTE_REPARSE_POINT` (junctions, symbolic links, mount points).
pub const ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;

/// The protected DACL the journal directories are created with (SDDL): owner SYSTEM, `P` =
/// inheritance from the parent off, full control for SYSTEM and Administrators inherited by
/// everything inside, nobody else.
pub const DIRECTORY_SDDL: &str = "O:SYG:SYD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)";

/// What the station read from a directory handle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirFacts {
    /// `FILE_ATTRIBUTE_*` of the handle (opened without following reparse points).
    pub attributes: u32,
    pub owner: Trustee,
    /// `None` is a NULL DACL: everybody has full control.
    pub dacl: Option<Vec<Ace>>,
}

/// What the station read from the journal file's handle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileFacts {
    pub attributes: u32,
    /// `nNumberOfLinks`.
    pub links: u32,
}

/// Why the station will not write the journal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// A journal directory is not a directory.
    NotADirectory,
    /// A journal directory, or the journal file, is a reparse point (junction, symbolic link).
    ReparsePoint,
    /// A journal directory is owned by someone other than SYSTEM or Administrators.
    Owner,
    /// A journal directory grants a write right to someone other than SYSTEM or Administrators.
    ForeignWrite,
    /// The journal file is not a regular file.
    NotAFile,
    /// The journal file has more than one link (a hard link to a file elsewhere).
    Links,
    /// The journal directory is not below the trusted root, or is the root itself.
    Placement,
    /// Access to a journal directory or the journal file was denied. The location the station
    /// creates always lets SYSTEM in, so a denial means someone changed it.
    Unreadable,
}

impl Refusal {
    /// The `tamper` reason the agent receives.
    pub fn as_str(self) -> &'static str {
        match self {
            Refusal::NotADirectory => "journal_not_a_directory",
            Refusal::ReparsePoint => "journal_reparse_point",
            Refusal::Owner => "journal_owner",
            Refusal::ForeignWrite => "journal_foreign_write",
            Refusal::NotAFile => "journal_not_a_file",
            Refusal::Links => "journal_hard_link",
            Refusal::Placement => "journal_placement",
            Refusal::Unreadable => "journal_unreadable",
        }
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "journal location refused: {}", self.as_str())
    }
}

impl std::error::Error for Refusal {}

/// Whether `ace` lets someone other than SYSTEM or Administrators write.
pub fn ace_grants_foreign_write(ace: &Ace) -> bool {
    match ace.kind {
        AceKind::Deny => false,
        AceKind::Unknown => true,
        AceKind::Allow => !ace.trustee.trusted() && ace.mask & WRITE_RIGHTS != 0,
    }
}

/// Whether a DACL lets someone other than SYSTEM or Administrators write. A NULL DACL does.
/// Deny ACEs are not credited: a deny can be ordered after the allow it should cancel, and the
/// station's own DACL has none.
pub fn dacl_grants_foreign_write(dacl: Option<&[Ace]>) -> bool {
    match dacl {
        None => true,
        Some(aces) => aces.iter().any(ace_grants_foreign_write),
    }
}

/// The verdict on one journal directory.
pub fn check_dir(facts: &DirFacts) -> Result<(), Refusal> {
    if facts.attributes & ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(Refusal::ReparsePoint);
    }
    if facts.attributes & ATTRIBUTE_DIRECTORY == 0 {
        return Err(Refusal::NotADirectory);
    }
    if !facts.owner.trusted() {
        return Err(Refusal::Owner);
    }
    if dacl_grants_foreign_write(facts.dacl.as_deref()) {
        return Err(Refusal::ForeignWrite);
    }
    Ok(())
}

/// The verdict on the journal file's handle.
pub fn check_file(facts: &FileFacts) -> Result<(), Refusal> {
    if facts.attributes & ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(Refusal::ReparsePoint);
    }
    if facts.attributes & ATTRIBUTE_DIRECTORY != 0 {
        return Err(Refusal::NotAFile);
    }
    if facts.links != 1 {
        return Err(Refusal::Links);
    }
    Ok(())
}

/// The directories the station checks (and creates when missing), outermost first: every one
/// strictly below `root` down to and including `dir`. `root` itself (`%ProgramData%`) is not
/// checked: users may create folders there by design. `Err(Placement)` when `dir` is not strictly
/// below `root` or the path has `..` in it.
pub fn checked_chain(root: &Path, dir: &Path) -> Result<Vec<PathBuf>, Refusal> {
    let rest = dir.strip_prefix(root).map_err(|_| Refusal::Placement)?;
    let mut chain = Vec::new();
    let mut at = root.to_path_buf();
    for part in rest.components() {
        match part {
            std::path::Component::Normal(name) => {
                at.push(name);
                chain.push(at.clone());
            }
            _ => return Err(Refusal::Placement),
        }
    }
    if chain.is_empty() {
        return Err(Refusal::Placement);
    }
    Ok(chain)
}

/// What `--oinap-status` reports about the journal's location, read fresh on every call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Health {
    /// Nothing to refuse (a directory or the file not created yet counts as clean).
    Clean,
    /// The location would be refused: `"tamper"`.
    Tamper(Refusal),
    /// The facts could not be read: `"journalError"`.
    Error(String),
}

/// Whether an error reading or opening the journal location is a [`Refusal::Unreadable`]: access
/// denied (`ERROR_ACCESS_DENIED`, `EACCES`).
pub fn denied_is_refusal(e: &std::io::Error) -> bool {
    e.kind() == std::io::ErrorKind::PermissionDenied
}

/// The write-free check of the journal location: [`checked_chain`], [`check_dir`] on every
/// directory that exists, then [`check_file`] on `file` if it exists. A missing directory ends the
/// walk (nothing below it can exist). `dir_facts` and `file_facts` read without creating or
/// following anything ([`crate::journal_fs::inspect`]).
pub fn assess(
    root: &Path,
    dir: &Path,
    file: &Path,
    mut dir_facts: impl FnMut(&Path) -> std::io::Result<DirFacts>,
    mut file_facts: impl FnMut(&Path) -> std::io::Result<FileFacts>,
) -> Health {
    let chain = match checked_chain(root, dir) {
        Ok(chain) => chain,
        Err(refusal) => return Health::Tamper(refusal),
    };
    for each in &chain {
        match dir_facts(each) {
            Ok(facts) => {
                if let Err(refusal) = check_dir(&facts) {
                    return Health::Tamper(refusal);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Health::Clean,
            Err(e) if denied_is_refusal(&e) => return Health::Tamper(Refusal::Unreadable),
            Err(e) => return Health::Error(format!("{}: {}", each.display(), e)),
        }
    }
    match file_facts(file) {
        Ok(facts) => match check_file(&facts) {
            Ok(()) => Health::Clean,
            Err(refusal) => Health::Tamper(refusal),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Health::Clean,
        Err(e) if denied_is_refusal(&e) => Health::Tamper(Refusal::Unreadable),
        Err(e) => Health::Error(format!("{}: {}", file.display(), e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allow(trustee: Trustee, mask: u32) -> Ace {
        Ace {
            kind: AceKind::Allow,
            trustee,
            mask,
        }
    }

    /// The DACL [`DIRECTORY_SDDL`] gives: full control (`FA` = 0x1F01FF) for SYSTEM and
    /// Administrators.
    fn station_dacl() -> Vec<Ace> {
        vec![
            allow(Trustee::System, 0x001F_01FF),
            allow(Trustee::Administrators, 0x001F_01FF),
        ]
    }

    fn good_dir() -> DirFacts {
        DirFacts {
            attributes: ATTRIBUTE_DIRECTORY,
            owner: Trustee::System,
            dacl: Some(station_dacl()),
        }
    }

    #[test]
    fn directory_decision_table() {
        assert_eq!(check_dir(&good_dir()), Ok(()));

        let mut admins = good_dir();
        admins.owner = Trustee::Administrators;
        assert_eq!(check_dir(&admins), Ok(()));

        let mut guest_owned = good_dir();
        guest_owned.owner = Trustee::Other;
        assert_eq!(check_dir(&guest_owned), Err(Refusal::Owner));

        let mut junction = good_dir();
        junction.attributes |= ATTRIBUTE_REPARSE_POINT;
        assert_eq!(check_dir(&junction), Err(Refusal::ReparsePoint));

        let mut file = good_dir();
        file.attributes = 0x20; // FILE_ATTRIBUTE_ARCHIVE
        assert_eq!(check_dir(&file), Err(Refusal::NotADirectory));

        let mut null_dacl = good_dir();
        null_dacl.dacl = None;
        assert_eq!(check_dir(&null_dacl), Err(Refusal::ForeignWrite));

        // Default ProgramData child: Users may add files and folders.
        let mut users_add = good_dir();
        users_add.dacl.as_mut().unwrap().push(allow(
            Trustee::Other,
            FILE_WRITE_DATA | FILE_APPEND_DATA | 0x0012_0089,
        ));
        assert_eq!(check_dir(&users_add), Err(Refusal::ForeignWrite));

        // Read and execute for Users is fine.
        let mut users_read = good_dir();
        users_read
            .dacl
            .as_mut()
            .unwrap()
            .push(allow(Trustee::Other, 0x0012_00A9));
        assert_eq!(check_dir(&users_read), Ok(()));

        // An ACE whose grant cannot be read is refused.
        let mut unknown = good_dir();
        unknown.dacl.as_mut().unwrap().push(Ace {
            kind: AceKind::Unknown,
            trustee: Trustee::System,
            mask: 0,
        });
        assert_eq!(check_dir(&unknown), Err(Refusal::ForeignWrite));

        // A deny is not credited and does not refuse.
        let mut deny = good_dir();
        deny.dacl.as_mut().unwrap().push(Ace {
            kind: AceKind::Deny,
            trustee: Trustee::Other,
            mask: WRITE_RIGHTS,
        });
        assert_eq!(check_dir(&deny), Ok(()));

        // The reparse check wins over the others.
        let mut both = guest_owned.clone();
        both.attributes |= ATTRIBUTE_REPARSE_POINT;
        assert_eq!(check_dir(&both), Err(Refusal::ReparsePoint));
    }

    #[test]
    fn every_write_right_alone_is_foreign_write() {
        for bit in [
            FILE_WRITE_DATA,
            FILE_APPEND_DATA,
            FILE_WRITE_EA,
            FILE_DELETE_CHILD,
            FILE_WRITE_ATTRIBUTES,
            DELETE,
            WRITE_DAC,
            WRITE_OWNER,
            MAXIMUM_ALLOWED,
            GENERIC_ALL,
            GENERIC_WRITE,
        ] {
            assert!(
                ace_grants_foreign_write(&allow(Trustee::Other, bit)),
                "{bit:#x}"
            );
            assert!(!ace_grants_foreign_write(&allow(Trustee::System, bit)));
            assert!(!ace_grants_foreign_write(&allow(
                Trustee::Administrators,
                bit
            )));
        }
        // FILE_READ_DATA | FILE_READ_EA | FILE_EXECUTE | FILE_READ_ATTRIBUTES | READ_CONTROL |
        // SYNCHRONIZE | GENERIC_READ | GENERIC_EXECUTE.
        assert!(!ace_grants_foreign_write(&allow(
            Trustee::Other,
            0x0001
                | 0x0008
                | 0x0020
                | 0x0080
                | 0x0002_0000
                | 0x0010_0000
                | 0x8000_0000
                | 0x2000_0000
        )));
    }

    #[test]
    fn file_decision_table() {
        let good = FileFacts {
            attributes: 0x20,
            links: 1,
        };
        assert_eq!(check_file(&good), Ok(()));
        assert_eq!(
            check_file(&FileFacts {
                attributes: 0x80, // FILE_ATTRIBUTE_NORMAL
                links: 1
            }),
            Ok(())
        );
        assert_eq!(
            check_file(&FileFacts { links: 2, ..good }),
            Err(Refusal::Links)
        );
        assert_eq!(
            check_file(&FileFacts { links: 0, ..good }),
            Err(Refusal::Links)
        );
        assert_eq!(
            check_file(&FileFacts {
                attributes: 0x20 | ATTRIBUTE_REPARSE_POINT,
                links: 1
            }),
            Err(Refusal::ReparsePoint)
        );
        assert_eq!(
            check_file(&FileFacts {
                attributes: ATTRIBUTE_DIRECTORY,
                links: 1
            }),
            Err(Refusal::NotAFile)
        );
    }

    #[test]
    fn chain_from_the_root_down() {
        let root = Path::new("/pd");
        assert_eq!(
            checked_chain(root, Path::new("/pd/Oinap/remote")),
            Ok(vec![
                PathBuf::from("/pd/Oinap"),
                PathBuf::from("/pd/Oinap/remote")
            ])
        );
        assert_eq!(
            checked_chain(root, Path::new("/pd/x")),
            Ok(vec![PathBuf::from("/pd/x")])
        );
        assert_eq!(checked_chain(root, root), Err(Refusal::Placement));
        assert_eq!(
            checked_chain(root, Path::new("/elsewhere/Oinap")),
            Err(Refusal::Placement)
        );
        assert_eq!(
            checked_chain(root, Path::new("/pd/Oinap/../../etc")),
            Err(Refusal::Placement)
        );
    }

    fn not_found() -> std::io::Error {
        std::io::Error::new(std::io::ErrorKind::NotFound, "missing")
    }

    fn good_file() -> FileFacts {
        FileFacts {
            attributes: 0x20,
            links: 1,
        }
    }

    #[test]
    fn assess_a_clean_location() {
        let root = Path::new("/pd");
        let dir = Path::new("/pd/Oinap/remote");
        let file = Path::new("/pd/Oinap/remote/events.jsonl");
        let mut seen = Vec::new();
        let health = assess(
            root,
            dir,
            file,
            |d| {
                seen.push(d.to_path_buf());
                Ok(good_dir())
            },
            |_| Ok(good_file()),
        );
        assert_eq!(health, Health::Clean);
        assert_eq!(
            seen,
            vec![
                PathBuf::from("/pd/Oinap"),
                PathBuf::from("/pd/Oinap/remote")
            ]
        );
        // No journal yet, or no directory yet: nothing to refuse, nothing created.
        assert_eq!(
            assess(root, dir, file, |_| Ok(good_dir()), |_| Err(not_found())),
            Health::Clean
        );
        assert_eq!(
            assess(root, dir, file, |_| Err(not_found()), |_| unreachable!()),
            Health::Clean
        );
    }

    #[test]
    fn assess_a_pre_created_foreign_owned_directory() {
        let health = assess(
            Path::new("/pd"),
            Path::new("/pd/Oinap/remote"),
            Path::new("/pd/Oinap/remote/events.jsonl"),
            |d| {
                let mut facts = good_dir();
                if d.ends_with("remote") {
                    facts.owner = Trustee::Other;
                }
                Ok(facts)
            },
            |_| Ok(good_file()),
        );
        assert_eq!(health, Health::Tamper(Refusal::Owner));
    }

    #[test]
    fn assess_a_hard_linked_journal() {
        let health = assess(
            Path::new("/pd"),
            Path::new("/pd/Oinap/remote"),
            Path::new("/pd/Oinap/remote/events.jsonl"),
            |_| Ok(good_dir()),
            |_| {
                Ok(FileFacts {
                    links: 2,
                    ..good_file()
                })
            },
        );
        assert_eq!(health, Health::Tamper(Refusal::Links));
    }

    #[test]
    fn assess_an_io_error() {
        let broken = || std::io::Error::other("device not ready");
        let root = Path::new("/pd");
        let dir = Path::new("/pd/Oinap/remote");
        let file = Path::new("/pd/Oinap/remote/events.jsonl");
        match assess(root, dir, file, |_| Err(broken()), |_| Ok(good_file())) {
            Health::Error(text) => assert!(text.contains("not ready"), "{text}"),
            other => panic!("{other:?}"),
        }
        match assess(root, dir, file, |_| Ok(good_dir()), |_| Err(broken())) {
            Health::Error(text) => assert!(text.contains("not ready"), "{text}"),
            other => panic!("{other:?}"),
        }
        assert_eq!(
            assess(root, root, file, |_| Ok(good_dir()), |_| Ok(good_file())),
            Health::Tamper(Refusal::Placement)
        );
    }

    #[test]
    fn access_denied_on_the_location_is_tamper() {
        // A trusted location always lets SYSTEM in: denied can only mean someone changed it.
        let denied = || std::io::Error::new(std::io::ErrorKind::PermissionDenied, "denied");
        let root = Path::new("/pd");
        let dir = Path::new("/pd/Oinap/remote");
        let file = Path::new("/pd/Oinap/remote/events.jsonl");
        assert_eq!(
            assess(root, dir, file, |_| Err(denied()), |_| Ok(good_file())),
            Health::Tamper(Refusal::Unreadable)
        );
        assert_eq!(
            assess(root, dir, file, |_| Ok(good_dir()), |_| Err(denied())),
            Health::Tamper(Refusal::Unreadable)
        );
        assert_eq!(Refusal::Unreadable.as_str(), "journal_unreadable");
        assert!(denied_is_refusal(&denied()));
        assert!(!denied_is_refusal(&std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "missing"
        )));
    }

    #[test]
    fn sddl_is_protected_and_names_only_system_and_administrators() {
        assert!(DIRECTORY_SDDL.contains("D:P("));
        let aces: Vec<&str> = DIRECTORY_SDDL
            .split('(')
            .skip(1)
            .map(|a| a.trim_end_matches(')'))
            .collect();
        assert_eq!(aces, vec!["A;OICI;FA;;;SY", "A;OICI;FA;;;BA"]);
    }

    #[test]
    fn refusal_reasons_are_distinct() {
        let all = [
            Refusal::NotADirectory,
            Refusal::ReparsePoint,
            Refusal::Owner,
            Refusal::ForeignWrite,
            Refusal::NotAFile,
            Refusal::Links,
            Refusal::Placement,
            Refusal::Unreadable,
        ];
        let mut names: Vec<&str> = all.iter().map(|r| r.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), all.len());
        assert!(names.iter().all(|n| n.starts_with("journal_")));
    }
}
