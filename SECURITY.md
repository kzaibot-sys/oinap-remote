# Security policy / Сообщить об уязвимости

Please report vulnerabilities privately through GitHub: **Security → Report a vulnerability** on
<https://github.com/kzaibot-sys/oinap-remote/security/advisories/new>. Do not open a public issue.
Include the version (`OinapRemote.exe --version`), the flavor (station or admin) and steps to reproduce.
We answer within 3 working days and publish a fixed release with credit unless you ask otherwise.

Vulnerabilities in unmodified upstream code also affect RustDesk; we forward them to the RustDesk maintainers
(<https://github.com/rustdesk/rustdesk/security>) after agreeing on timing with you.

---

Сообщайте об уязвимостях закрыто через GitHub: **Security → Report a vulnerability** в этом репозитории, не через
публичные issue. Укажите версию, сборку (станция или админ) и шаги воспроизведения. Ответим в течение 3 рабочих
дней.

## Supported versions and timing / Версии и сроки

The newest `stable` release and the current `beta` get fixes. A security fix in upstream RustDesk is carried to a
`beta` release within 72 hours of its upstream release, and to `stable` after one day on `beta` with no
`update_rolled_back` reports. `scripts/watch-upstream.py` (daily) and `osv-scanner` (weekly) open the issues that
start this clock; see `docs/UPSTREAM.md`.

Поддерживаются последняя `stable` и текущая `beta`. Исправление безопасности из upstream попадает в `beta` за 72 часа
после выхода в upstream, в `stable` после суток на `beta` без отказов обновления.

Reports reach us through GitHub's private vulnerability reporting: it is switched on at the first public release
(`docs/RELEASING.md`). Release files are not code signed; see `docs/smartscreen.en.md`.

