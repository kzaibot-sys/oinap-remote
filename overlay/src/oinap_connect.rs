//! Oinap Remote admin: `OinapRemote.exe --oinap-connect` and the connect link, the main-crate end.
//!
//! The Oinap admin app writes `{"v":1,"id","pw","kind","label","rid","staff"}` to stdin; the checks,
//! the link and the decisions are in `oinap::connect`, tested in `libs/oinap`. This file carries
//! the link: to the running client through upstream's URL-scheme path (`core_main::send_uni_link`),
//! or into this process's environment for the client it starts (`flutter/lib/oinap/oinap_connect.dart`
//! reads it). The password is on no command line.
//!
//! A link made here carries the user's link secret (`oinap-link-token` in the user's config
//! directory). A link from a browser page cannot know it: such a link still opens the PC, but its
//! label, staff name and release id are dropped ([`prepare`]).

use hbb_common::{config::Config, log};
use std::fs;

/// File with the link secret, in the user's config directory.
const TOKEN_FILE: &str = "oinap-link-token";

fn read_token() -> Option<String> {
    let token = fs::read_to_string(Config::path(TOKEN_FILE)).ok()?;
    let token = token.trim();
    (token.len() >= oinap::connect::MIN_TOKEN_CHARS).then(|| token.to_owned())
}

/// The secret, made on first use. `None`: it cannot be read or written.
#[cfg(feature = "oinap-admin")]
fn token_or_create() -> Option<String> {
    if let Some(token) = read_token() {
        return Some(token);
    }
    let token: String = (0..2)
        .map(|_| format!("{:016x}", hbb_common::rand::random::<u64>()))
        .collect();
    if let Err(err) = fs::write(Config::path(TOKEN_FILE), &token) {
        log::error!("oinap-connect: cannot write the link secret: {err}");
        return None;
    }
    Some(token)
}

/// What `core_main` does for `--oinap-connect`: `None` when a running client took the link,
/// `StartUi` to become the client, `ExitFailure` for a request that is refused.
#[cfg(feature = "oinap-admin")]
pub fn run() -> Option<crate::core_main::CoreMainAction> {
    use crate::core_main::{send_uni_link, CoreMainAction};
    use oinap::connect::{plan, Handoff, Next, BOOT_URI_ENV};
    let fail = |reason: &str| {
        Some(CoreMainAction::ExitFailure(hbb_common::anyhow::anyhow!(
            "--oinap-connect: {reason}"
        )))
    };
    let Some(token) = token_or_create() else {
        return fail("the link secret is not available");
    };
    let next = plan(std::io::stdin(), &token, |uri| {
        // The link carries the password and the link secret: it is logged redacted only.
        log::info!(
            "oinap-connect: link for the running client: {}",
            oinap::connect::redact_uri(uri)
        );
        if send_uni_link(uri.to_owned()).is_none() {
            Handoff::Delivered
        } else {
            Handoff::NoInstance
        }
    });
    match next {
        Ok(Next::Done) => None,
        Ok(Next::OpenHere { uri }) => {
            std::env::set_var(BOOT_URI_ENV, uri);
            // This process is the interactive window: it looks for updates too.
            crate::oinap_update::start_for_ui(&[]);
            Some(CoreMainAction::StartUi(Vec::new()))
        }
        Err(err) => fail(err.reason()),
    }
}

/// Before a link's session is created (Dart, synchronously): its password becomes one-shot, and
/// `my_name` and `label` are kept in memory when the link carried the user's secret. `false`: the
/// connection must not be made.
pub fn prepare(id: &str, my_name: &str, label: &str, token: &str) -> bool {
    let expected = read_token().unwrap_or_default();
    let trusted = oinap::connect::trusted(token, &expected);
    let non_empty = |s: &str| (!s.is_empty()).then(|| s.to_owned());
    oinap::connect::prepare(id, trusted, non_empty(my_name), non_empty(label))
}
