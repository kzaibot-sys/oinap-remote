# Oinap Remote

**RU.** Удалённый доступ для компьютерных клубов Oinap. Это форк [RustDesk](https://github.com/rustdesk/rustdesk)
под AGPL-3.0. Две сборки: «станция» (служба на ПК клуба, только входящие) и «админ» (программа сотрудника,
только исходящие). Обе работают только с сервером Oinap.

**EN.** Remote access for Oinap computer clubs. A fork of RustDesk, AGPL-3.0. Two flavors: *station* (club PC
service, incoming only) and *admin* (staff app, outgoing only).

## Как устроен репозиторий / Layout

Репозиторий хранит не копию дерева RustDesk, а закреплённый тег upstream, серию патчей и overlay (как
ungoogled-chromium):

| Path | What |
|---|---|
| `UPSTREAM` | upstream repository, tag and commit |
| `patches/series`, `patches/*.patch` | our changes to upstream files, applied in order |
| `overlay/` | new files copied over the tree (`libs/oinap` crate) |
| `branding/` | server constants, trusted keys, brand assets (`LICENSE-ASSETS.md`) |
| `scripts/` | `apply.sh`, `export-patches.sh`, `rebase.sh`, `check-series.sh`, `upstream-env.py`, `check-no-upstream-hosts.sh` |
| `docs/` | `UPSTREAM.md` (workflow), `UPSTREAM-INVENTORY.md` (upstream code points the patches rely on) |

## Сборка исходников / Getting the source tree

```bash
scripts/apply.sh          # work/ = upstream tag + overlay + patches, branch `oinap`
scripts/check-series.sh   # apply -> export -> the series must not change
cargo test --manifest-path overlay/libs/oinap/Cargo.toml --all-features
cargo test --manifest-path work/Cargo.toml -p oinap --features station   # the crate inside the applied tree
```

Флейвор выбирается при сборке / Flavor at build time: `python build.py --flutter --oinap-flavor station|admin`
(cargo feature `oinap-station`/`oinap-admin`, `--dart-define=OINAP_FLAVOR=…`).

Сборка программ (Rust + Flutter, Windows) идёт в CI; версии тулчейнов берутся из upstream
`.github/workflows/flutter-build.yml` скриптом `scripts/upstream-env.py`.

## Где исходники релиза / Release source

Каждый релиз на GitHub содержит `oinap-remote-<version>-source.tar.gz` с применёнными патчами и ветку
`applied/<version>`. Ссылка на исходники есть в окне «О программе».

## Лицензия / License

AGPL-3.0, см. `LICENSE` (без изменений из upstream) и `NOTICE.md`. Знаки Oinap в `branding/` — не под AGPL,
см. `branding/LICENSE-ASSETS.md`.

## Безопасность / Security

См. [`SECURITY.md`](SECURITY.md).
