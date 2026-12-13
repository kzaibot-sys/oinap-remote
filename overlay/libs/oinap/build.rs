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
    let values = parse(&text);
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
    let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR")).join("server.rs");
    fs::write(&out, code).unwrap_or_else(|e| panic!("cannot write {}: {e}", out.display()));
}
