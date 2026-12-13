//! Oinap Remote admin: self-update from a manifest signed by Oinap (the main-crate end).
//!
//! Every decision (signature, flavor, channel, no downgrade, size and hash of the installer, the
//! URLs) is `oinap::update`, tested in `libs/oinap`. This file moves data: the release request, the
//! download to `<update dir>\OinapRemote-<v>-<random>.msi.part` (the user's own directory, see [`update_dir`], never a shared temp directory; the name is random and the file is created new), the sidecar `<msi>.json` (the signed
//! answer, verified again before the installer runs), and `msiexec /i <msi> /qn`. Errors go to the
//! log; the user is shown nothing. After the update the About window shows
//! `oinap.update.installed` ([`updated_to`]).

use crate::hbbs_http::create_http_client_with_url_strict;
use hbb_common::{
    config::{Config, LocalConfig},
    log, ResultType,
};
use oinap::update::{
    check_channel, check_file, create_exclusive, file_url, installed_note, may_install,
    may_install_now, may_start, started_for_link,
    msi_file_name, msi_name_matches, parse_admin_manifest, plain_dir, release_url, AdminManifest,
    SignedPayload, TrustedKeys, CHECK_INTERVAL_SECS, DEFAULT_CHANNEL, MAX_PAYLOAD_BYTES,
    RUNNING_VERSION,
};
use std::{
    fs,
    io::{Read, Write},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
    time::Duration,
};

/// Installers whose handle is held open (read sharing only) until the process ends, so the file
/// that was hashed cannot be replaced while `msiexec` starts.
static HELD: Mutex<Vec<fs::File>> = Mutex::new(Vec::new());

/// Local option: the channel to follow (`stable` by default).
const CHANNEL_OPTION: &str = "oinap-channel";
/// File in the user's config directory: the version the installer was started for.
const MARKER_FILE: &str = "oinap-installed-version";
const SIDECAR_SUFFIX: &str = ".json";
const PART_SUFFIX: &str = ".part";

fn channel() -> String {
    let option = LocalConfig::get_option(CHANNEL_OPTION);
    if option.is_empty() {
        DEFAULT_CHANNEL.to_owned()
    } else {
        option
    }
}

/// Whether this process has administrator rights (or SYSTEM). Unknown counts as yes.
fn elevated() -> bool {
    #[cfg(windows)]
    return crate::platform::is_elevated(None).unwrap_or(true);
    #[cfg(not(windows))]
    return crate::platform::is_root();
}

/// The per-user directory of downloaded updates: `%LOCALAPPDATA%\Oinap Remote\update`, made if
/// missing. It must be a real directory (no link or junction).
fn update_dir() -> ResultType<PathBuf> {
    let dir = match std::env::var_os("LOCALAPPDATA") {
        Some(base) if cfg!(windows) => PathBuf::from(base).join("Oinap Remote").join("update"),
        _ => Config::path("update"),
    };
    fs::create_dir_all(&dir)?;
    if !plain_dir(&dir) {
        hbb_common::bail!("{} is not a plain directory", dir.display());
    }
    Ok(dir)
}

/// Set once the checker runs in this process: only that process may install on exit.
static STARTED: AtomicBool = AtomicBool::new(false);
/// This process was started for a link (see [`started_for_link`]): its first connection is about
/// to open, so installing waits until the last window closes.
static FOR_LINK: AtomicBool = AtomicBool::new(false);

/// Starts the checker from the main window, after it has decided whether it hands the start link
/// on (the Flutter side calls this only in the process that stays). `args` are this process's
/// arguments (`oinap::update::may_start`). The service, the server, the connection manager,
/// `--oinap-*` commands, every other helper mode and any process with administrator rights do
/// nothing. A process that hands a link to a running window never gets here.
pub fn start_for_ui(args: &[String]) {
    if !may_start(args, elevated()) || STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    FOR_LINK.store(
        started_for_link(args, std::env::var_os(oinap::connect::BOOT_URI_ENV).is_some()),
        Ordering::SeqCst,
    );
    start();
}

/// True when an installer may start now: no open connection in this process and no link opening.
fn idle_now() -> bool {
    may_install_now(
        FOR_LINK.load(Ordering::SeqCst),
        !crate::updater::has_no_active_conns(),
    )
}

/// Checks at start and every 6 hours, on its own thread. Never shows anything. An installer
/// started here waits for [`idle_now`]; it is never forced.
fn start() {
    let spawned = std::thread::Builder::new()
        .name("oinap-update".to_owned())
        .spawn(|| loop {
            remove_stale_parts();
            install_pending(idle_now());
            if let Err(err) = check_once() {
                log::warn!("oinap update: {err}");
            }
            std::thread::sleep(Duration::from_secs(CHECK_INTERVAL_SECS));
        });
    if let Err(err) = spawned {
        log::warn!("oinap update: cannot start the checker: {err}");
    }
}

fn read_bounded(response: impl Read, limit: usize) -> ResultType<String> {
    let mut text = String::new();
    response.take(limit as u64 + 1).read_to_string(&mut text)?;
    if text.len() > limit {
        hbb_common::bail!("answer is longer than {limit} bytes");
    }
    Ok(text)
}

/// One check: ask, verify, download, store. `Ok` also when there is nothing newer.
fn check_once() -> ResultType<()> {
    let wanted = channel();
    let Some(url) = release_url(oinap::server::API_BASE, &wanted, RUNNING_VERSION) else {
        hbb_common::bail!("no release url for channel {wanted}");
    };
    let response = create_http_client_with_url_strict(&url)?.get(&url).send()?;
    if response.status().as_u16() == 204 {
        return Ok(());
    }
    if response.status().as_u16() != 200 {
        hbb_common::bail!("release answer {}", response.status());
    }
    let body = read_bounded(response, MAX_PAYLOAD_BYTES * 2)?;
    let manifest = verify_body(&body)?;
    check_channel(&manifest, &wanted).map_err(|e| hbb_common::anyhow::anyhow!("{e}"))?;
    let msi = match ready_file(&manifest)? {
        Some(msi) => msi,
        None => {
            let msi = new_msi_path(&manifest)?;
            download(&manifest, &msi)?;
            msi
        }
    };
    // The signed answer is what the installer step verifies again.
    fs::write(sidecar_path(&msi), body)?;
    log::info!("oinap update: {} is ready", manifest.version);
    Ok(())
}

/// The signed answer, verified against the pinned keys and the running version.
fn verify_body(body: &str) -> ResultType<AdminManifest> {
    let signed =
        SignedPayload::from_response(body).map_err(|e| hbb_common::anyhow::anyhow!("{e}"))?;
    parse_admin_manifest(&signed, &TrustedKeys::pinned(), RUNNING_VERSION)
        .map_err(|e| hbb_common::anyhow::anyhow!("{e}"))
}

fn random_nonce() -> String {
    format!("{:016x}", hbb_common::rand::random::<u64>())
}

/// A new, unpredictable name for the installer of `manifest` in the update directory.
fn new_msi_path(manifest: &AdminManifest) -> ResultType<PathBuf> {
    let name = msi_file_name(manifest, &random_nonce())
        .ok_or_else(|| hbb_common::anyhow::anyhow!("no installer name"))?;
    Ok(update_dir()?.join(name))
}

/// An installer already downloaded for this manifest that is still the signed file.
fn ready_file(manifest: &AdminManifest) -> ResultType<Option<PathBuf>> {
    for entry in fs::read_dir(update_dir()?)?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if msi_name_matches(&name, manifest) && check_file(&entry.path(), &manifest.msi).is_ok() {
            return Ok(Some(entry.path()));
        }
    }
    Ok(None)
}

/// Removes `.part` files left by a download that did not finish. `remove_file` removes a link
/// itself and never follows it.
fn remove_stale_parts() {
    if let Ok(entries) = update_dir().and_then(|dir| Ok(fs::read_dir(dir)?)) {
        for entry in entries.flatten() {
            if entry.file_name().to_string_lossy().ends_with(PART_SUFFIX) {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

fn sidecar_path(msi: &std::path::Path) -> PathBuf {
    let mut name = msi.as_os_str().to_owned();
    name.push(SIDECAR_SUFFIX);
    PathBuf::from(name)
}

/// Downloads to `<msi>.part`, renames to `<msi>` only when size and SHA-256 are the signed ones.
fn download(manifest: &AdminManifest, msi: &std::path::Path) -> ResultType<()> {
    let Some(url) = file_url(oinap::server::API_BASE, &manifest.msi.sha256) else {
        hbb_common::bail!("no file url");
    };
    let mut part = msi.as_os_str().to_owned();
    part.push(PART_SUFFIX);
    let part = PathBuf::from(part);
    let result = (|| -> ResultType<()> {
        let response = create_http_client_with_url_strict(&url)?.get(&url).send()?;
        if !response.status().is_success() {
            hbb_common::bail!("file answer {}", response.status());
        }
        // One byte past the signed size tells "exactly" from "more".
        let mut limited = response.take(manifest.msi.size + 1);
        // A leftover `.part` is removed (a link is removed, never followed); the new one must not exist.
        let _ = fs::remove_file(&part);
        let mut file = create_exclusive(&part)?;
        std::io::copy(&mut limited, &mut file)?;
        file.flush()?;
        drop(file);
        check_file(&part, &manifest.msi).map_err(|e| hbb_common::anyhow::anyhow!("{e}"))?;
        fs::rename(&part, msi)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&part);
    }
    result
}

/// Runs the installer of a downloaded update when `idle` (no connection is open): at start, and
/// when the last window closes. The sidecar is verified again and the file is hashed again right
/// before `msiexec`; a leftover that fails is deleted.
pub fn install_pending(idle: bool) {
    if !idle || elevated() {
        return;
    }
    let Ok(entries) = update_dir().and_then(|dir| Ok(fs::read_dir(dir)?)) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !(name.starts_with("OinapRemote-") && name.ends_with(&format!(".msi{SIDECAR_SUFFIX}"))) {
            continue;
        }
        let sidecar = entry.path();
        let msi = PathBuf::from(sidecar.to_string_lossy().trim_end_matches(SIDECAR_SUFFIX));
        let outcome = fs::read_to_string(&sidecar)
            .map_err(Into::into)
            .and_then(|body| verify_body(&body))
            .and_then(|m| {
                // The file name must be the one this manifest names.
                if !msi
                    .file_name()
                    .is_some_and(|n| msi_name_matches(&n.to_string_lossy(), &m))
                {
                    hbb_common::bail!("installer name differs from the manifest");
                }
                // The hash is checked on an open handle that stays open until the process ends.
                let held = may_install(&m, RUNNING_VERSION, &msi)
                    .map_err(|e| hbb_common::anyhow::anyhow!("{e}"))?;
                Ok((m, held))
            });
        match outcome {
            Ok((manifest, held)) => {
                if let Ok(mut all) = HELD.lock() {
                    all.push(held);
                }
                run_installer(&manifest, &msi);
                return;
            }
            Err(err) => {
                log::warn!("oinap update: {name} is not installed: {err}");
                let _ = fs::remove_file(&sidecar);
                let _ = fs::remove_file(&msi);
            }
        }
    }
}

#[cfg(windows)]
fn run_installer(manifest: &AdminManifest, msi: &std::path::Path) {
    if let Err(err) = fs::write(Config::path(MARKER_FILE), &manifest.version) {
        log::warn!("oinap update: cannot write the marker: {err}");
    }
    if let Err(err) = std::process::Command::new("msiexec")
        .arg("/i")
        .arg(msi)
        .arg("/qn")
        .spawn()
    {
        log::warn!("oinap update: msiexec did not start: {err}");
    }
}

#[cfg(not(windows))]
fn run_installer(manifest: &AdminManifest, _msi: &std::path::Path) {
    log::info!(
        "oinap update: {} is ready (the installer is Windows only)",
        manifest.version
    );
}

/// When the last window closes: installs a downloaded update if no connection is open.
/// Only in the process that runs the checker (the main window); the link of a process started for
/// one has been closed by then, so it counts as idle too.
pub fn install_on_exit() {
    if STARTED.load(Ordering::SeqCst) {
        install_pending(crate::updater::has_no_active_conns());
    }
}

/// The version the About window reports as just installed, or empty.
pub fn updated_to() -> String {
    fs::read_to_string(Config::path(MARKER_FILE))
        .ok()
        .and_then(|marker| installed_note(&marker, RUNNING_VERSION))
        .unwrap_or_default()
}
