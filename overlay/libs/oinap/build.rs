//! Reads `branding/server.toml` and generates the `server` constants.
//! The branding directory is `$OINAP_BRANDING_DIR`, or the first `branding/`
//! found walking up from this crate (repo root for `overlay/`, `work/` for the applied tree).
use std::{env, fs, path::PathBuf};

const REQUIRED: [&str; 4] = ["id_server", "relay_server", "key", "api_base"];

fn branding_dir() -> PathBuf {
    println!("cargo:rerun-if-env-changed=OINAP_BRANDING_DIR");
    if let Some(dir) = env::var_os("OINAP_BRANDING_DIR") {
        return PathBuf::from(dir);
    }
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    manifest
        .ancestors()
        .map(|a| a.join("branding"))
        .find(|b| b.join("server.toml").is_file())
        .unwrap_or_else(|| {
            panic!(
                "branding/server.toml not found above {}",
                manifest.display()
            )
        })
}

/// Minimal parser for `name = "value"` lines; `#` starts a comment line.
fn parse(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (no, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (name, value) = line
            .split_once('=')
            .unwrap_or_else(|| panic!("server.toml:{}: expected name = \"value\"", no + 1));
        let value = value.trim();
        let inner = value
            .strip_prefix('"')
            .and_then(|v| v.strip_suffix('"'))
            .unwrap_or_else(|| panic!("server.toml:{}: value must be a quoted string", no + 1));
        if inner.contains(['"', '\\']) {
            panic!(
                "server.toml:{}: quotes and backslashes are not allowed",
                no + 1
            );
        }
        out.push((name.trim().to_string(), inner.to_string()));
    }
    out
}

fn main() {
    let dir = branding_dir();
    println!("cargo:rustc-env=OINAP_BRANDING_DIR={}", dir.display());
    println!(
        "cargo:rerun-if-changed={}",
        dir.join("trusted-keys.json").display()
    );
    let path = dir.join("server.toml");
    println!("cargo:rerun-if-changed={}", path.display());
    let text =
        fs::read_to_string(&path).unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
    let mut values = parse(&text);
    apply_test_server(&mut values);
    let mut code = String::new();
    for name in REQUIRED {
        let value = values
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
            .unwrap_or_else(|| panic!("{}: missing `{name}`", path.display()));
        if value.is_empty() {
            panic!("{}: `{name}` is empty", path.display());
        }
        code.push_str(&format!(
            "pub const {}: &str = {:?};\n",
            name.to_ascii_uppercase(),
            value
        ));
    }
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let out = out_dir.join("server.rs");
    fs::write(&out, code).unwrap_or_else(|e| panic!("cannot write {}: {e}", out.display()));

    trusted_keys(
        &dir.join("trusted-keys.json"),
        &out_dir.join("trusted_keys.rs"),
    );
}

/// CI only: `OINAP_TEST_SERVER=<host>` points the ID and relay server at a local `hbbs`/`hbbr`
/// (ports 21126 and 21127) and `OINAP_TEST_SERVER_KEY` is that server's public key. Refused unless
/// `GITHUB_ACTIONS=true`, so a release or a developer build can never carry it by accident.
fn apply_test_server(values: &mut Vec<(String, String)>) {
    println!("cargo:rerun-if-env-changed=OINAP_TEST_SERVER");
    println!("cargo:rerun-if-env-changed=OINAP_TEST_SERVER_KEY");
    let Some(host) = env::var("OINAP_TEST_SERVER").ok().filter(|h| !h.is_empty()) else {
        return;
    };
    if env::var("GITHUB_ACTIONS").as_deref() != Ok("true") {
        panic!("OINAP_TEST_SERVER is only for GitHub Actions builds");
    }
    if host.contains(|c: char| !(c.is_ascii_alphanumeric() || c == '.' || c == '-')) {
        panic!("OINAP_TEST_SERVER must be a host name or an IPv4 address");
    }
    let key = env::var("OINAP_TEST_SERVER_KEY")
        .ok()
        .filter(|k| !k.is_empty())
        .expect("OINAP_TEST_SERVER needs OINAP_TEST_SERVER_KEY");
    for (name, value) in [
        ("id_server", format!("{host}:21126")),
        ("relay_server", format!("{host}:21127")),
        ("key", key),
    ] {
        values.retain(|(n, _)| n != name);
        values.push((name.to_string(), value));
    }
}

/// `trusted-keys.json` is a flat object of `"keyId": "base64url key"` strings.
fn parse_flat_json(text: &str, path: &str) -> Vec<(String, String)> {
    let body = text
        .trim()
        .strip_prefix('{')
        .and_then(|t| t.strip_suffix('}'))
        .unwrap_or_else(|| panic!("{path}: expected a JSON object"));
    let mut out = Vec::new();
    for item in body.split(',').map(str::trim).filter(|i| !i.is_empty()) {
        let (k, v) = item
            .split_once(':')
            .unwrap_or_else(|| panic!("{path}: expected \"id\": \"key\", got {item}"));
        let unquote = |s: &str| -> String {
            let s = s.trim();
            let inner = s
                .strip_prefix('"')
                .and_then(|x| x.strip_suffix('"'))
                .unwrap_or_else(|| panic!("{path}: {s} must be a JSON string"));
            if inner.is_empty() || inner.contains(['"', '\\']) {
                panic!("{path}: empty string or escapes in {s}");
            }
            inner.to_string()
        };
        out.push((unquote(k), unquote(v)));
    }
    out
}

/// Generates `PRODUCTION` (every key except `test`) and `TEST` (the `test` key).
/// `OINAP_TEST_KEYS=1` at build time sets `cfg(oinap_test_keys)`, which accepts the test key
/// outside `#[cfg(test)]`.
fn trusted_keys(path: &std::path::Path, out: &std::path::Path) {
    println!("cargo:rustc-check-cfg=cfg(oinap_test_keys)");
    println!("cargo:rerun-if-env-changed=OINAP_TEST_KEYS");
    if env::var("OINAP_TEST_KEYS").as_deref() == Ok("1") {
        println!("cargo:rustc-cfg=oinap_test_keys");
    }
    let display = path.display().to_string();
    let text = fs::read_to_string(path).unwrap_or_else(|e| panic!("cannot read {display}: {e}"));
    let keys = parse_flat_json(&text, &display);
    let mut production = String::new();
    let mut test = None;
    for (id, key) in &keys {
        if id == "test" {
            test = Some(key.clone());
        } else {
            production.push_str(&format!("    ({id:?}, {key:?}),\n"));
        }
    }
    let test = test.unwrap_or_else(|| panic!("{display}: missing `test` key"));
    let code = format!(
        "pub const PRODUCTION: &[(&str, &str)] = &[\n{production}];\npub const TEST: (&str, &str) = (\"test\", {test:?});\n"
    );
    fs::write(out, code).unwrap_or_else(|e| panic!("cannot write {}: {e}", out.display()));
}
