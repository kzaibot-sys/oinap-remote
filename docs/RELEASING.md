# Выпуск

Версия: `<upstream>-oinap.<n>`, например `1.5.5-oinap.1`. Тег git: `v1.5.5-oinap.1`. Версия файла Windows
(`FileVersion`, `ProductVersion` MSI): `1.5.5.1`. Одна и та же строка попадает в cargo (`OINAP_VERSION`, окружение
сборки, `libs/oinap/src/update.rs`) и во Flutter (`--dart-define=OINAP_VERSION=…`, ссылка на исходники в окне «О
программе»); их передаёт `build.py`.

## Что собирает CI

`.github/workflows/build-windows.yml`, раннер `windows-2022`:

| Задача | Что делает |
|---|---|
| `bridge` | `scripts/apply.sh`, `flutter_rust_bridge_codegen` на Flutter 3.22.3, как у upstream; артефакт `bridge` |
| `dart-analyze` | `flutter analyze` на применённом дереве: ошибки (не предупреждения upstream) ломают сборку |
| `oinap-windows` | `cargo test` крейта `oinap` на настоящей NTFS: `sync_data` на дескрипторе только для дозаписи, жёсткая ссылка, junction и лишнее право записи в каталоге журнала считаются подменой |
| `vcpkg` | собирает пакеты vcpkg (ffmpeg и др.) и кладёт их в кэш; остальные задачи только восстанавливают |
| `build` (матрица `station`, `admin`) | `apply.sh` в Git Bash, версии из `scripts/upstream-env.py`, `python build.py --flutter --hwcodec --vram --oinap-flavor <f> --skip-portable-pack`, упаковка, `check-no-upstream-hosts.sh` по распакованному пакету, смоук, `cargo test --features … lang` главного крейта (станция) |

Запуск: push в `main`, pull request, вручную (`workflow_dispatch`, можно выбрать флейворы). Теги `v*` запускают
`release.yml`, который вызывает ту же сборку с `production: true`.

### Сервер в сборках CI

Сборка CI собирается с `OINAP_TEST_SERVER=127.0.0.1` и тестовым ключом из `scripts/test-server/`: станция в смоуке
регистрируется на локальном `hbbs`/`hbbr` (rustdesk-server 1.1.16, порты 21126/21127). `libs/oinap/build.rs` отказывается
принимать эту переменную вне GitHub Actions. Релизная сборка (`production: true`) её не получает и берёт сервер и ключ из
`branding/server.toml`.

### Кэши

vcpkg: двоичные пакеты в `actions/cache` (ключ из `vcpkg.json` и коммита vcpkg upstream), сохраняются и при падении
следующего шага. Cargo: реестр и `work/target`. Flutter: кэш SDK в `subosito/flutter-action`. Кэш vcpkg холодный
(40–70 мин, это сборка ffmpeg), тёплый — несколько минут.

### Время сборки

Записывается после каждого изменения состава сборки.

| Дата | Что | Время |
|---|---|---|
| (заполняется после первого зелёного запуска) | | |

## Как выпустить

1. Основная ветка зелёная (`build-windows`, `ci`).
2. Ключи: `branding/server.toml` (`key`) и `branding/trusted-keys.json` (`oinap-2026-1`) без значений `PENDING-*`.
   `release.yml` отказывается выпускать с `PENDING-*`.
3. Первый релиз: сделать репозиторий публичным (Settings, General, Danger zone) и включить Private vulnerability
   reporting (Settings, Code security). `release.yml` не выпускает из закрытого репозитория: источник по AGPL должен
   быть доступен пользователям.
4. Репетиция: `Actions`, `release`, `Run workflow`, версия `1.5.5-oinap.0`. Получится черновик релиза (не публичный) с
   всеми файлами и `SHA256SUMS`; ключи `PENDING-*` при этом допускаются. Черновик и ветку `applied/<версия>` потом
   удалить.
5. Тег: `git tag v1.5.5-oinap.1 && git push origin v1.5.5-oinap.1`. Задача `publish`:
   1. пушит ветку `applied/1.5.5-oinap.1` (вся история: upstream, патчи) **до** публикации;
   2. собирает `oinap-remote-<v>-source.tar.gz` (`work/` без `.git` и `target`);
   3. создаёт релиз: `OinapRemote-station-<v>.zip`, `files.json`, `OinapRemote-<v>.msi`, архив исходников, `SHA256SUMS`;
   4. проверяет, что ветка `applied/<v>` существует (на неё ведёт ссылка «Исходники» в окне «О программе»).
6. Отправить файлы релиза в Microsoft Security Intelligence (https://www.microsoft.com/en-us/wdsi/filesubmission) как
   разработчик ПО. Подписи кода нет (решение владельца); что видит пользователь, см. `docs/smartscreen.{ru,kk,en}.md`.
7. Подписать манифест обновления «админ» ключом `oinap-2026-1` (план 02, API) и опубликовать в канале `beta`, затем
   `stable` (см. сроки в `docs/UPSTREAM.md`).

## Установка на станцию

Агент Oinap скачивает `OinapRemote-station-<v>.zip` и `files.json`, сверяет каждый файл (путь относительный, через `/`,
`sha256`, `size`), запускает `OinapRemote.exe --silent-install` (без параметров) от SYSTEM. Перед первым входом
каталог `C:\ProgramData\Oinap\remote` должен существовать с защищённым DACL, владелец `Administrators` или `SYSTEM`
(иначе журнал отказывает во всех входах): `icacls <dir> /inheritance:r /grant:r *S-1-5-18:(OI)(CI)F *S-1-5-32-544:(OI)(CI)F`
и `icacls <dir> /setowner *S-1-5-32-544`. Если его нет, служба создаёт каталоги сама, с правильным владельцем и DACL.

## Почему windows-2022, а не windows-latest

У `windows-latest` (Windows Server 2025) в Git Bash нет `unzip`, и `subosito/flutter-action` молча не распаковывает Flutter. Upstream собирает на `windows-2022`; мы делаем так же, чтобы набор Visual Studio и vcpkg-кэш совпадали с его.
