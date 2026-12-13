# NOTICE

Oinap Remote is a modified version of **RustDesk** (<https://github.com/rustdesk/rustdesk>).

- Upstream: RustDesk, Copyright (C) Purslane Ltd and the RustDesk contributors,
  licensed under the GNU Affero General Public License v3.0 (see `LICENSE`, copied unchanged from upstream).
- Pinned upstream version: see `UPSTREAM` (repository, tag and commit).
- Upstream submodule `libs/hbb_common` (RustDesk contributors, AGPL-3.0) is included in the applied tree.

## Our changes

Oinap (dev@oinap.kz) modifies RustDesk for computer clubs. All changes are in this repository and are licensed
under AGPL-3.0, the same as upstream:

- `patches/` — the patch series applied on top of the pinned upstream tag, in the order of `patches/series`;
- `overlay/` — new files copied into the upstream tree (the `oinap` crate in `libs/oinap`);
- `scripts/` — tooling that builds the applied tree (`scripts/apply.sh`).

What the series changes, in short: Oinap identity (`OinapRemote`, scheme `oinap-remote://`), the Oinap ID/relay
server and key built in, fixed security options per flavor, no upstream update check and no connections to
rustdesk.com, and a fix to the HTTP proxy `CONNECT` request (target host validated).

Every release publishes the complete corresponding source as `oinap-remote-<version>-source.tar.gz` and as the
branch `applied/<version>`.

## Not covered by AGPL

Oinap names, logos and other brand assets in `branding/` (`logo/`, and the icons rendered from them in
`overlay/res/oinap/` and `overlay/flutter/assets/oinap/`) are not licensed under AGPL-3.0; see
`branding/LICENSE-ASSETS.md`. Forks must remove or replace them.

## Third-party

- Golos Text (`branding/fonts/GolosText-Variable.ttf`, merged from the four unicode-range subsets by
  `scripts/merge-font.py`): Copyright 2019 The Golos Text Project Authors, SIL Open Font License 1.1
  (`branding/fonts/OFL-GolosText.txt`).
- The About window names the upstream project and links to the source of the running version and to `LICENSE`;
  these notices must stay in every build.

---

Oinap Remote — изменённая версия RustDesk (Purslane Ltd и участники RustDesk, AGPL-3.0). Основано на RustDesk,
AGPL-3.0. Наши изменения: `patches/`, `overlay/`, `scripts/`, та же лицензия. Знаки Oinap в `branding/` под AGPL
не распространяются.
