//! Oinap Remote admin: self-update from a manifest signed by Oinap (the main-crate end).
//!
//! Every decision (signature, flavor, channel, no downgrade, size and hash of the installer, the
//! URLs) is `oinap::update`, tested in `libs/oinap`. This file moves data: the release request, the
//! download to `%TEMP%\OinapRemote-<v>.msi.part`, the sidecar `OinapRemote-<v>.msi.json` (the signed
//! answer, verified again before the installer runs), and `msiexec /i <msi> /qn`. Errors go to the
//! log; the user is shown nothing. After the update the About window shows
//! `oinap.update.installed` ([`updated_to`]).

use crate::hbbs_http::create_http_client_with_url_strict;
use hbb_common::{
    config::{Config, LocalConfig},
    log, ResultType,
};
use oinap::update::{
    check_channel, check_file, file_url, installed_note, msi_file_name, may_install,
    parse_admin_manifest, release_url, AdminManifest, SignedPayload, TrustedKeys,
    CHECK_INTERVAL_SECS, DEFAULT_CHANNEL, MAX_PAYLOAD_BYTES, RUNNING_VERSION,
};
use std::{
    fs,
    io::{Read, Write},
    path::PathBuf,
    time::Duration,
};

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

/// Checks at start and every 6 hours, on its own thread. Never shows anything.
pub fn start() {
    let spawned = std::thread::Builder::new()
        .name("oinap-update".to_owned())
        .spawn(|| loop {
            // Whatever a previous run downloaded goes first; the window has just opened, so no
            // connection can be running yet.
            install_pending(true);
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
    response
        .take(limit as u64 + 1)
        .read_to_string(&mut text)?;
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
    let msi = msi_path(&manifest);
    if check_file(&msi, &manifest.msi).is_err() {
        download(&manifest, &msi)?;
    }
    // The signed answer is what the installer step verifies again.
    fs::write(sidecar_path(&msi), body)?;
    log::info!("oinap update: {} is ready", manifest.version);
    Ok(())
}

/// The signed answer, verified against the pinned keys and the running version.
fn verify_body(body: &str) -> ResultType<AdminManifest> {
    let signed = SignedPayload::from_response(body).map_err(|e| hbb_common::anyhow::anyhow!("{e}"))?;
    parse_admin_manifest(&signed, &TrustedKeys::pinned(), RUNNING_VERSION)
        .map_err(|e| hbb_common::anyhow::anyhow!("{e}"))
}

fn msi_path(manifest: &AdminManifest) -> PathBuf {
    std::env::temp_dir().join(msi_file_name(manifest))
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
        let mut file = fs::File::create(&part)?;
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
    if !idle {
        return;
    }
    let Ok(entries) = fs::read_dir(std::env::temp_dir()) else {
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
                if msi.file_name().map(|n| n.to_string_lossy().into_owned()) != Some(msi_file_name(&m)) {
                    hbb_common::bail!("installer name differs from the manifest");
                }
                may_install(&m, RUNNING_VERSION, &msi).map_err(|e| hbb_common::anyhow::anyhow!("{e}"))?;
                Ok(m)
            });
        match outcome {
            Ok(manifest) => {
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
    log::info!("oinap update: {} is ready (the installer is Windows only)", manifest.version);
}

/// When the last window closes: installs a downloaded update if no connection is open.
pub fn install_on_exit() {
    install_pending(crate::updater::has_no_active_conns());
}

/// The version the About window reports as just installed, or empty.
pub fn updated_to() -> String {
    fs::read_to_string(Config::path(MARKER_FILE))
        .ok()
        .and_then(|marker| installed_note(&marker, RUNNING_VERSION))
        .unwrap_or_default()
}
