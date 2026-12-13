# Test server key

`id_ed25519` and `id_ed25519.pub` are a throwaway key pair for the local `hbbs` the Windows smoke test starts
(`scripts/smoke-station.ps1`). It protects nothing: it exists only on CI runners and is not used by any
release build. A build with `OINAP_TEST_SERVER` set takes this public key (`OINAP_TEST_SERVER_KEY`) and
the host of the local server instead of `branding/server.toml`; `libs/oinap/build.rs` refuses to do that outside
GitHub Actions.
