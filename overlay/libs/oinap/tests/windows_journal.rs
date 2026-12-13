//! The journal on a real Windows file system (CI: `windows-latest`, an administrator): an append
//! with `sync_data` on the append-only handle works, and a planted hard link, junction or foreign
//! write right on the journal location is refused as tamper. Linux has other tests of the same
//! decisions (`journal_guard`); only Windows can show the Win32 calls do what they should.
#![cfg(windows)]

use oinap::events::{Ev, EventLog, Kind, Mode, RemoteEvent};
use oinap::journal_guard::{Health, Refusal};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

fn event(conn_id: i32) -> RemoteEvent {
    RemoteEvent {
        ev: Ev::Connected,
        conn_id,
        peer_id: "oadmin0001".into(),
        peer_name: "admin".into(),
        rid: None,
        mode: Mode::Control,
        kind: Kind::Desktop,
        at_ms: 1_797_156_930_123,
    }
}

/// `<temp>\<name>\Oinap\remote`, created by the journal itself with its protected DACL.
struct Fixture {
    root: PathBuf,
    log: EventLog,
}

impl Fixture {
    fn new(name: &str) -> Fixture {
        let root =
            std::env::temp_dir().join(format!("oinap-journal-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let dir = root.join("Oinap").join("remote");
        let log = EventLog::with_root(root.clone(), dir);
        Fixture { root, log }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = Command::new("cmd")
            .args(["/C", "rmdir"])
            .arg(self.root.join("Oinap").join("remote"))
            .output();
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn run(cmd: &str, args: &[&str]) {
    let out = Command::new(cmd).args(args).output().unwrap();
    assert!(
        out.status.success(),
        "{cmd} {args:?}: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

fn refusal(e: &std::io::Error) -> Option<Refusal> {
    oinap::journal_fs::refusal_of(e)
}

fn str_path(p: &Path) -> &str {
    p.to_str().unwrap()
}

#[test]
fn append_with_sync_data_works_and_the_location_is_clean() {
    let f = Fixture::new("append");
    f.log
        .append(&event(1))
        .expect("append (and sync_data) on the append-only handle");
    f.log.append(&event(2)).unwrap();
    let text = fs::read_to_string(f.log.path()).unwrap();
    assert_eq!(text.lines().count(), 2);
    assert_eq!(f.log.health(), Health::Clean);
}

#[test]
fn hard_link_to_the_journal_is_refused() {
    let f = Fixture::new("hardlink");
    f.log.append(&event(1)).unwrap();
    let planted = f.root.join("planted.txt");
    fs::hard_link(f.log.path(), &planted).unwrap();
    let e = f.log.append(&event(2)).expect_err("a second link");
    assert_eq!(refusal(&e), Some(Refusal::Links), "{e}");
    assert_eq!(f.log.health(), Health::Tamper(Refusal::Links));
}

#[test]
fn junction_in_place_of_the_journal_directory_is_refused() {
    let f = Fixture::new("junction");
    f.log.append(&event(1)).unwrap();
    let elsewhere = f.root.join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    let remote = f.log.dir().to_path_buf();
    // The station's own directory is protected; the administrator (SYSTEM equivalent here) may
    // still replace it, which is the attack the check must see.
    run("cmd", &["/C", "rmdir", "/S", "/Q", str_path(&remote)]);
    run(
        "cmd",
        &[
            "/C",
            "mklink",
            "/J",
            str_path(&remote),
            str_path(&elsewhere),
        ],
    );
    let e = f.log.append(&event(2)).expect_err("a junction");
    assert_eq!(refusal(&e), Some(Refusal::ReparsePoint), "{e}");
    assert_eq!(f.log.health(), Health::Tamper(Refusal::ReparsePoint));
    assert!(
        !elsewhere.join("events.jsonl").exists(),
        "nothing written through the junction"
    );
}

#[test]
fn write_right_for_users_on_the_journal_directory_is_refused() {
    let f = Fixture::new("acl");
    f.log.append(&event(1)).unwrap();
    run(
        "icacls",
        &[str_path(f.log.dir()), "/grant", "*S-1-5-32-545:(OI)(CI)(M)"],
    );
    let e = f.log.append(&event(2)).expect_err("Users may write");
    assert_eq!(refusal(&e), Some(Refusal::ForeignWrite), "{e}");
    assert_eq!(f.log.health(), Health::Tamper(Refusal::ForeignWrite));
}
