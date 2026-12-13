# Опись upstream для патчей Oinap

Тег: **rustdesk 1.5.5**, commit `c8fcee54fa301850cbe22190e0c2dc38ba4f67bf` (последний стабильный релиз на 2026-12-13,
`gh api repos/rustdesk/rustdesk/releases/latest`). Подмодуль `libs/hbb_common` на `4aa4ed26519b15ede45ca3fa5b955c687b4cd3ae`.

Всё ниже прочитано в дереве `work/` после `scripts/apply.sh`. Номера строк относятся к этому тегу и при переносе на
новый тег пересматриваются (`scripts/rebase.sh` напоминает об этом). «Решение» указывает задачу плана 02b, чей патч
трогает это место.

## 0. Устройство дерева, важное для серии

| Что | Где | Следствие |
|---|---|---|
| `hbb_common` — git-подмодуль | `.gitmodules`, `libs/hbb_common` | `scripts/apply.sh` «вклеивает» подмодули в дерево отдельным коммитом `oinap: vendor upstream submodules` (до коммита overlay). Поэтому патчи серии могут менять файлы `libs/hbb_common/**`, а архив исходников содержит их. Закреплённый commit подмодуля записан в сообщении этого коммита. |
| Workspace | `Cargo.toml:219-221`, `members = ["libs/scrap", "libs/hbb_common", "libs/base", …]` | Патч `oinap: cargo features and crate` (Task 3) добавил `libs/oinap` в `members`, как необязательную зависимость приложения и `hbb_common` (фича `hbb_common/oinap`) и фичи `oinap`, `oinap-station`, `oinap-admin`; `Cargo.lock` обновлён в том же патче (`build.py` собирает с `--locked`). `src/lib.rs` даёт `compile_error!`, если включена `oinap` без ровно одного флейвора. `cargo test -p oinap` работает внутри `work/`. |
| Ключи опций | `libs/base/src/config/keys.rs` (основной модуль `keys`), часть — `libs/hbb_common/src/config.rs:2999+` (`pub mod keys`, «only the keys hbb_common itself references») | Имена опций берём оттуда (раздел 10). |
| Версия | `Cargo.toml:3` `version = "1.5.5"`; `flutter-build.yml` `env.VERSION` | Task 3/9: `1.5.5-oinap.<n>`. |
| Тулчейны CI | `.github/workflows/flutter-build.yml`, блок `env:` | `scripts/upstream-env.py` печатает: `RUST_VERSION=1.75`, `FLUTTER_VERSION=3.24.5`, `LLVM_VERSION=15.0.6`, `VCPKG_COMMIT_ID=9e593bb18ea69cc5095e012465dcd675a822ed0d`, `NDK_VERSION=r28c` и др. Значения с `${{ }}` (секреты upstream) пропускаются. |

## 1. `APP_NAME`, `ORG`, `RENDEZVOUS_SERVERS`, `RS_PUB_KEY`

| Точка | Файл:строка | Функция / объект | Заметки |
|---|---|---|---|
| `APP_NAME` | `libs/hbb_common/src/config.rs:71` | `lazy_static! pub static ref APP_NAME: RwLock<String> = "RustDesk"` | Изменяемый в рантайме. Пишут: `src/common.rs:2639` (`read_custom_client`, ключ `app-name`), `src/server.rs:1032`, `src/ipc/unix_credentials.rs:104`. Читают имена IPC-каналов (`ipc_parent_dir_for_uid`, `config.rs:139`), каталоги конфигов (`config.rs:901`, `956`, `1011`…), имя ключа реестра и схемы URI. |
| `ORG` | `libs/hbb_common/src/config.rs:57` | `pub static ref ORG` = `"com.carriez"` | Только `#[cfg(target_os = "macos")]`. Для Windows не нужен. |
| `RENDEZVOUS_SERVERS` | `libs/hbb_common/src/config.rs:116` | `pub const RENDEZVOUS_SERVERS: &[&str] = &["rs-ny.rustdesk.com"]` | Последний запасной вариант в `Config::get_rendezvous_servers()` (`config.rs:1094`). Порядок выбора в `Config::get_rendezvous_server()` (`config.rs:1071`): `EXE_RENDEZVOUS_SERVER` → опция `custom-rendezvous-server` → `PROD_RENDEZVOUS_SERVER` (`config.rs:69`, пустой) → `CONFIG2.rendezvous_server` → список. Без порта добавляется `RENDEZVOUS_PORT = 21116` (`config.rs:119`). |
| `RS_PUB_KEY` | `libs/hbb_common/src/config.rs:117` | `pub const RS_PUB_KEY` = ключ rustdesk.com | Используется в `get_key()` (`src/common.rs:2167`), если опция `key` пуста. |
| `option_env!` | — | **нет** | Ни одна из констант не читается из окружения сборки. Единственный `option_env!` — `TEST_TCP` в `src/rendezvous_mediator.rs:698` (только debug). |
| Встроенный «custom client» | `src/common.rs:2518` `load_custom_client`, `:2616` `read_custom_client` | читает `custom.txt` (подписанный ключом `5Qbwsde3…` RustDesk Ltd) | Для нас неприменим (подпись чужим ключом). |
| Подмена сервера по имени exe | `src/platform/windows.rs:2213` `get_license_from_exe_name` | разбирает имя exe (`…host=…,key=…,api=…,relay=…`) | Вызывается в `get_key()` (`common.rs:2167`), `get_api_server_()` (`common.rs:1296`); то же разбирает `--config <строка>` (`core_main.rs:500-520`, `custom_server::get_custom_server_from_string`) и пишет `key`/`custom-rendezvous-server`/`api-server`/`relay-server`. Переименованием exe можно увести станцию на чужой сервер. |
| API сервер | `src/common.rs:1296` `get_api_server_` | запасной `"https://admin.rustdesk.com"` (`common.rs:1320`) | |
| Relay | `src/rendezvous_mediator.rs:1375` `get_relay_server` | опция `relay-server` → значение от hbbs → `increase_port(host, 1)` | С `id_server=…:21126` запасной relay = `…:21127`, совпадает с нашим hbbr. |

**Сделано (Task 3, патч `oinap: identity and builtin options`), отличия от решения ниже:** `PROD_RENDEZVOUS_SERVER`
не трогается (опция `custom-rendezvous-server` закреплена через `OVERWRITE_SETTINGS` и стоит раньше в порядке выбора);
`get_api_server_` в сборках `oinap` возвращает пустую строку, а не `API_BASE`: у открытого hbbs нет API RustDesk Pro,
а API Oinap им не является, иначе клиент слал бы ему heartbeat/sysinfo/аудит Pro; пустая строка у upstream означает
«API нет» (как `no_register_device`). `get_license_from_exe_name` возвращает ошибку во **всех** сборках `oinap`
(станция и админ), `--config <строка>` игнорируется. `APP_NAME`/`ORG` заданы статически (`DEFAULT_APP_NAME`) и ещё
раз в `apply_oinap_settings()`, которую вызывают `load_custom_client`/`read_custom_client` вместо разбора
`custom.txt`. Литералы `rustdesk.com` в Rust убраны под `cfg(feature = "oinap")`, кроме `src/lang/en.rs`
(`doc_mac_permission`, `doc_fix_wayland`) — это переводы, Task 6; Dart — тоже Task 6.

**Решение (Task 3):** патч заменяет `PROD_RENDEZVOUS_SERVER`/`RENDEZVOUS_SERVERS`/`RS_PUB_KEY` значениями
`oinap::server::{ID_SERVER, KEY}`, задаёт опцию `relay-server` = `RELAY_SERVER`, `get_api_server_` → `API_BASE`,
`APP_NAME` = имя флейвора при старте (`core_main`/`flutter_ffi::initialize`). `get_license_from_exe_name` в сборках
`oinap` возвращает ошибку. Опция `custom-rendezvous-server` и `key` из UI/IPC игнорируются (жёсткие настройки
через `HARD_SETTINGS`/`OVERWRITE_SETTINGS`, см. раздел 10). Проверка «нет `*.rustdesk.com`» — CI Task 3; места с
литералом `rustdesk.com` в Rust: `common.rs:1186/1320/1333`, `client.rs:133/4504`, `hbb_common/src/lib.rs:511`,
`hbb_common/src/config.rs:99-100`; в Dart: `flutter/lib/common.dart`, `desktop/pages/{desktop_home_page,connection_page,desktop_setting_page,install_page}.dart`, `mobile/pages/{settings_page,connection_page}.dart`.

## 2. Схема URI

| Точка | Файл:строка | Функция | Заметки |
|---|---|---|---|
| Префикс | `src/common.rs:1245` | `get_uri_prefix()` = `format!("{}://", get_app_name().to_lowercase())` | Схема выводится из `APP_NAME`. При `APP_NAME = "Oinap Remote"` получится `"oinap remote://"` (с пробелом) — недопустимо. |
| Мост в Dart | `src/flutter_ffi.rs:1156` | `main_uri_prefix_sync()` | |
| Пустая ссылка | `src/common.rs:2690` | `is_empty_uni_link` | |
| Регистрация на Windows (установщик exe) | `src/platform/windows.rs:1595` | `get_after_install()`: `ext = app_name.to_lowercase()`, `reg add HKEY_CLASSES_ROOT\{ext} … "URL Protocol"`, `shell\open\command = "<exe>" "%1"` | Вызов из `install_me()` (`windows.rs:1667`) и `run_after_install()`. Пишет в **HKCR** (машинно), нужен админ. Удаление — `get_uninstall`/`get_before_uninstall` (`windows.rs:1879`, `ext` на `:1883`). |
| Регистрация в MSI | `res/msi/Package/Components/Regs.wxs:72-85` | компоненты `Product.Registry.URLProtocol`, `Product.Registry.Command`, `Root="HKCR"`, ключ `$(var.ProductLower)` | `res/msi/Package/Package.wxs:7` `Scope="perMachine"`. |
| Linux | `src/core_main.rs:198` | ссылка → `try_send_by_dbus` | Не наш случай. |

**Решение (Task 6/7, «админ»):** патч делает `get_uri_prefix()` константой `"oinap-remote://"` в сборках `oinap`
(не зависящей от `APP_NAME`); MSI «админ» — `Scope="perUser"`, `Root="HKCU"` `Software\Classes\oinap-remote`.
В станции схема не регистрируется (`get_after_install` пропускает блок `URL Protocol` при `oinap-station`).

## 3. Разбор URI в Flutter

| Точка | Файл:строка | Функция |
|---|---|---|
| Вход | `flutter/lib/common.dart:2256` | `handleUriLink({cmdArgs, uri, uriString})` |
| Разбор | `flutter/lib/common.dart:2404` | `urlLinkToCmdArgs(Uri uri)` |
| Флаг админ-терминала | `flutter/lib/common.dart:2251` | `setEnvTerminalAdmin()` → env `IS_TERMINAL_ADMIN=Y` |
| Rust-сторона аргументов | `src/core_main.rs:775` | `core_main_invoke_new_connection` (`--connect … --password … --relay`) |

Формат upstream: `authority` = команда (`connect`, `file-transfer`, `terminal`, `terminal-admin`, …), путь = ID
(`rustdesk://connect/<id>?password=…`), либо `rustdesk://<id>`. Параметры запроса: `password`, `key`, `relay`,
`request-approval`, `switch_uuid`. Неизвестные параметры игнорируются. `config`/`password` в authority работают
только на мобильных при встроенной опции.

**Решение (Task 6):** наш формат `oinap-remote://connect?id=…&pw=…[&kind=…][&label=…][&rid=…][&staff=…]` в upstream
не разбирается (ID в query, `pw` вместо `password`). Патч добавляет ветку в начало `urlLinkToCmdArgs`, когда
`uri.scheme == 'oinap-remote'`: `kind` → `--connect|--file-transfer|--terminal-admin`, `pw` → `--password`,
`rid`/`staff` → `my_name` (раздел «Атрибуция»). Ветки `config`/`password` в сборках `oinap` отключаются.

## 4. Проверка пароля и права (`src/server/connection.rs`)

| Точка | Строка | Функция | Заметки |
|---|---|---|---|
| Соль и вызов | `:599` | `Connection::_start`: `salt = Config::get_effective_permanent_password_salt()`, `Hash { salt, challenge }` отправляется клиенту | Одна соль на станцию. |
| Сверка | `:2665` | `verify_h1(h1)`: `SHA256(h1 ‖ challenge) == lr.password` (constant-time) | Клиент присылает `SHA256(SHA256(password ‖ salt) ‖ challenge)`. |
| Открытый пароль | `:2676` | `validate_password_plain` | для временного пароля |
| Хранимый пароль | `:2688` | `validate_password_storage` → `decode_permanent_password_h1_from_storage` (`libs/hbb_common/src/config/permanent_password.rs:177`) | **Хранится h1** = `SHA256(password ‖ salt)`, зашифрованный (`PERMANENT_PASSWORD_ENC_VERSION`), в `Config.password` (`RustDesk.toml`) — `Config::get_local_permanent_password_storage_and_salt()` (`config.rs:1512`). Запись — `Config::set_permanent_password` (`config.rs:1465`, отказ при `disable-change-permanent-password`). |
| Решение по паролю | `:2765` | `validate_password(allow_permanent_password)` | Временный пароль, затем постоянный (локальный или предустановленный `HARD_SETTINGS`). Ставит `ConnAuditPrimaryAuth`. |
| Права | `:2857` | `permission(option, &control_permissions)` | Сначала `control_permissions` (приходят от сервера Pro в `ConnectionMeta`, `:588`; у OSS hbbs их нет → `None`), затем `is_permission_enabled_locally` (`:2840`): опция `access-mode` (`full`/`view`) перекрывает всё, иначе опция `enable-*`. |
| Применение прав при входе | `:640-660` | заполнение `keyboard/clipboard/audio/file/restart/recording/block_input/privacy_mode` | Права вычисляются на соединение. |
| Проверки по типу соединения | `:3070-3120` (`on_message`, `:3033`) | камера (`enable-camera`), терминал (`enable-terminal`), туннель (`enable-tunnel`) | |
| Отметка «вошёл» | `:1947` | `send_logon_response_and_keep_alive` | Точка для события `connected` (Task 5). |
| CM | `:2501` | `try_start_cm` | |
| `my_name` клиента | `:1568`, `:1703`, `:1757` | `self.lr.my_name` | Для `rid` атрибуции (Task 5). |

**Решение (Task 4):** второй постоянный пароль (`remote_view`) хранится так же (h1 с той же солью) в отдельном поле;
`validate_password` в сборке `oinap-station` проверяет `control`, затем `view` и записывает режим соединения;
`permission()` для режима `view` возвращает `false` для всего, кроме экрана; для `control` — таблица Global
Constraints (блокировка ввода, приватность, туннель, камера, запись, удалённая смена настроек — всегда `false`).
`access-mode` и `control_permissions` от сервера в станции не учитываются.

**Сделано (Task 4, патч `oinap: view and control passwords`, строки по `work/` после серии):**

- Пароль просмотра: опция `oinap-view-password` в **локальном** конфиге службы (`LocalConfig`, не `Config2`:
  его не возвращают ни `Data::Options`, ни `SyncConfig`), хранится как постоянный пароль: h1 с солью
  `get_effective_permanent_password_salt()`, зашифрованный. `Config::set_oinap_view_password`,
  `get_oinap_view_password_h1` (`libs/hbb_common/src/config.rs`, под `feature = "oinap"`, тесты
  `config::oinap_view_password_tests`). Если соль сменится, вход по паролю просмотра перестанет проходить (отказ, не
  обход), агент поставит пароли заново.
- `connection.rs:2817` `oinap_validate_password`: `validate_password` (пароль управления) и h1 просмотра под тем же
  условием `permanent_enabled() || allow_permanent_password` → `oinap::grant::tier_for_login`.
- `connection.rs:2833` `oinap_conn_kind`: вид входа; терминал с `os_login.username` — это `--terminal-admin`.
- `connection.rs:1974` → `:2855` `oinap_apply_grant` в начале `send_logon_response_and_keep_alive` (сюда приходят все
  пути авторизации: пароль, клик в CM, недавняя сессия, switch sides, учётные данные Windows). Нет `Tier` → отказ
  `oinap.err.disabled`; `Err(ViewOnly)` → `oinap.err.viewOnly`; иначе флаги соединения `&=` `Grant`. Для
  `TerminalAdmin` токен терминала `SelfUser` (служба), проверка учётных данных Windows не выполняется.
- `connection.rs:877` `SwitchPermission` из CM: `oinap::grant::switch_allowed` (понизить можно, поднять выше `Grant`
  нельзя).
- Проверки `Self::permission(...)` после входа дополнены `oinap_option_allowed` (`:2570`,
  `oinap::grant::option_allowed`): принтер (`PrinterData`, `:1263`) и каналы туннеля (`:2558`).

Сверка всех возможностей, которые upstream закрывает только `Self::permission` / `control_permissions`:

| Возможность (опция) | Где upstream проверяет | Кто ограничивает на станции | view | control |
|---|---|---|---|---|
| клавиатура и мышь (`enable-keyboard`) | флаг `keyboard` (`:654`) | `Grant.keyboard`, `&=` при входе | нет | да |
| буфер обмена (`enable-clipboard`) | флаг `clipboard` | `Grant.clipboard` | нет | да |
| звук (`enable-audio`) | флаг `audio` | `Grant.audio` | нет | да |
| файлы (`enable-file-transfer`) | при входе `:3168`, флаг `file` | `login_grant` (вид `FileTransfer`), `Grant.file` | отказ `viewOnly` | да |
| перезагрузка (`enable-remote-restart`) | флаг `restart` | `Grant.restart` | нет | да |
| запись (`enable-record-session`) | флаг `recording` | `Grant.recording` | нет | нет |
| блокировка ввода (`enable-block-input`) | флаг `block_input` | `Grant.block_input` | нет | нет |
| режим приватности (`enable-privacy-mode`) | флаг `privacy_mode` | `Grant.privacy_mode` | нет | нет |
| терминал (`enable-terminal`) | при входе `:3189` | `login_grant`: `Terminal` → `disabled`, `TerminalAdmin` → `Grant.terminal` | отказ `viewOnly` | только админ |
| камера (`enable-camera`) | при входе `:3180` | `login_grant` (`ViewCamera`) | отказ `disabled` | отказ `disabled` |
| туннель (`enable-tunnel`) | при входе `:3210`, каналы `:2558` | `login_grant` (`PortForward`/`Rdp`), `option_allowed` | отказ | отказ |
| удалённый принтер (`enable-remote-printer`) | `PrinterData` `:1263` | `Grant.remote_printer` через `option_allowed` | нет | нет |

Таблица — тест `grant::tests::option_gate_decision_table`.

**Сделано (Task 4, fix round 1):**

- Запись пароля просмотра — `<отпечаток соли>.<хранилище>` (`oinap::grant::view_password_record`, отпечаток — 16 hex
  от SHA-256 соли с доменом, `config.rs` `oinap_salt_fingerprint`). Сменилась соль — запись читается как пустая:
  `oinap-view-password-set` = `N`, входа по паролю просмотра нет, агент ставит пароль заново.
- Пароли просмотра и управления различаются (`oinap::grant::password_distinct`, сравниваются h1 с одной солью):
  `Config::set_oinap_view_password` отказывает, если совпадает с постоянным (локальным или предустановленным);
  `Config::set_permanent_password` (`config.rs:1511`, под `feature = "oinap"`) отказывает, если совпадает с паролем
  просмотра. Через IPC это ответ `N` / ошибка установки постоянного пароля.
- `connection.rs:3037`: `reset_session_scope_for_login` сбрасывает и `oinap_tier`.
- `connection.rs:4278`, `:4379` → `:2582` `oinap_inbound_audio_allowed`: звук контроллера (`Misc::AudioFormat`,
  `AudioFrame`, голосовой вызов) играет на станции только при `Grant.audio` (`oinap::grant::inbound_audio_allowed`);
  у просмотра его нет.

## 5. Сервер IPC службы: запись настроек

| Точка | Файл:строка | Функция |
|---|---|---|
| Приём соединений | `src/ipc.rs:637` | `start_with_listener(postfix, incoming)` |
| Авторизация Windows (основной канал `""`) | `src/ipc/auth.rs:655` | `authorize_windows_main_ipc_connection`: `server_authorization_status()` (SYSTEM/повышенный/та же сессия) + `ensure_peer_executable_matches_current_by_pid_opt` (тот же exe) |
| Обработчик | `src/ipc.rs:876` | `handle(data, stream)` |
| Одиночная настройка | `src/ipc.rs:985` | `Data::Config((name, Some(value)))`: `id` (`:1042`, пустой игнорируется), `temporary-password`, `permanent-password` (`:1052`, через `trusted_devices::config::update_auth`, отказ при `disable-change-permanent-password`), прочие |
| Набор опций | `src/ipc.rs:1104` | `Data::Options(Some(map))` → `trusted_devices::config::update_options` |
| Синхронизация | `src/ipc.rs:1145` | `Data::SyncConfig` |
| Клиент | `src/ipc.rs:1931` | `set_permanent_password(v)` → `send_config("permanent-password", v)` |

**Решение (Task 4):** `--oinap-apply` (агент под SYSTEM) отправляет новый `Data::OinapApply{id, view, control}`
(или `Config(("oinap-apply", json))`) в основной канал; обработчик в `handle` применяет ID и оба пароля в обход
`disable-change-id`/`disable-change-permanent-password` (эти запреты остаются для UI и CLI). Коды выхода по
Global Constraints.

**Сделано (Task 4, патч `oinap: station hardening`, `src/ipc.rs`):** канал `""` по-прежнему даёт Everyone
`CLIENT_ACCESS`, а upstream пускает любой клиент той же сессии с тем же exe. Поэтому на станции:

- `ipc.rs:666`: при приёме канала клиент определяется один раз по токену процесса: `peer_pid()`
  (`GetNamedPipeClientProcessId`, в `ipc/auth.rs` стал `pub(super)`) → `is_process_running_as_system` /
  `is_elevated` → `oinap::ipc_guard::peer_from_token` (`System` / `Administrators` / `User`; не прочитали — `User`).
  Ничему, что присылает клиент, не верим. Флейвор «админ» токен не читает.
- `ipc.rs:680` → `:941` `oinap_ipc_allowed`: `:917` `oinap_ipc_request` раскладывает `Data` на `ConfigRead(name)`,
  `ConfigWrite(name)`, `OptionsRead/Write`, `SocksWrite`, `Status` (то, что опрашивает CM: `OnlineStatus(None)`,
  `NatType(None)`, `ClickTime`, `MouseMoveTime`, `ControlPermissionsRemoteModify(None)`, `VideoConnCount(None)`,
  `FileTransferEnabledState(None)`), всё прочее `Other`. `oinap::ipc_guard::ipc_request_allowed`: `User` на станции
  получает только `Status`, `OptionsRead` и чтение имён из `USER_READABLE_CONFIG`; не получает `temporary-password`,
  `permanent-password-storage-and-salt` (сохранённый h1 сам по себе даёт вход), `salt`, `unlock-pin`; любая запись
  (`id`, `salt`, `unlock-pin`, `permanent-password`, `temporary-password`, `oinap-view-password`), `Socks(Some)`,
  `Options(Some)`, `SyncConfig`, `Close`, `ConfirmedKey` (закрытый ключ), `SwitchSidesRequest` (вход без пароля),
  `TrustedDeviceManagement`, `InstallOption` и прочее отбрасываются. Канал не закрывается: CM при закрытии канала
  завершается, а он — индикатор подключения для гостя.
- `ipc.rs:1144`, `:1208`: `Config(("oinap-view-password", Some(pw)))` ставит пароль просмотра (ответ `Y`/`N`),
  `Config(("oinap-view-password-set", None))` → `Y`/`N` (патч паролей).
- `ipc.rs:1231`: `privacy-mode-impl-key` не переключает реализацию режима приватности, пока он закреплён выключенным
  (раньше переключение шло до того, как `update_options` отбрасывает закреплённые ключи).
- `ipc/auth.rs:876` (`service_authorization_status_for_session`, его использует только канал `_service` службы,
  `platform/windows.rs` `authorize_service_scoped_ipc_connection`): на станции, кроме проверки сессии upstream, клиент
  должен быть SYSTEM или повышенным администратором (`oinap::ipc_guard::service_pipe_allowed`, токен по
  `peer_from_token`). Канал принимает `Close` (останавливает службу), `SAS`, `UserSid`. Сама
  `is_allowed_windows_session_scoped_peer` не меняется: её же зовёт проверка главного канала, а там пользовательский CM
  должен проходить (его запросы фильтрует `oinap_ipc_allowed`).
- ~~Не сделано, Task 5: запись пароля управления через IPC упирается в `disable-change-permanent-password=Y`.~~
  Сделано в Task 5, ниже.

**Сделано (Task 5, патч `oinap: station cli and events`, `src/ipc.rs`, оверлей `src/oinap_cli.rs`):**

- `ipc.rs:624` новый вариант `Data::Oinap(OinapIpc)` (`:634`: `Status`, `CloseAll`, `ControlPassword`, `Ack`;
  `Debug` не печатает пароль). `:716`: после охранника запрос агента идёт в `:986` `oinap_agent_request`, который
  ещё раз проверяет: только основной канал `""`, только станция, только `System`/`Administrators` по токену
  клиента (`oinap::ipc_guard::agent_request_allowed`); иначе отбрасывается без ответа.
- Пароль управления: `:1018` `oinap_set_control_password` → `trusted_devices/config.rs:255`
  `oinap_set_control_password` (те же отзывы доверенных устройств, что у `set_password`) →
  `hbb_common/src/config.rs:1500` `Config::oinap_set_control_password`. Это единственный путь мимо закреплённого
  `disable-change-permanent-password`: `set_permanent_password` разделён на проверку запрета и
  `set_permanent_password_unpinned` (`:1505`), UI, `--password` и `Config(("permanent-password", …))` по-прежнему
  получают отказ. Пароль 16–64 печатных ASCII, пустой не принимается, равный паролю просмотра — отказ (`Ack(false)`).
- Проверка совпадения с паролем просмотра (`config.rs:3173` `oinap_control_password_collides`) только читает:
  отказ не создаёт соль (раньше `ensure_permanent_password_salt` до сравнения мог её создать в памяти). При пустой
  соли пароля просмотра с ней быть не может (его запись создаёт соль через `get_salt`), сравнивать не с чем. Тест
  `config::oinap_view_password_tests::control_password_collision_is_read_only`.
- Клиентская сторона: `:1046` `ConnectionTmpl<ConnClient>::oinap_server_pid` (`GetNamedPipeServerProcessId`) и
  `:1057` `oinap_server_session_id` (`GetNamedPipeServerSessionId`), только в `oinap-station`.
  Команда агента до отправки чего-либо проверяет, что процесс-сервер канала — LocalSystem
  (`platform::windows::is_process_running_as_system`: токен процесса, SID пользователя = SYSTEM) и в сеансе 0
  (`oinap::cli::pipe_server_trusted`). Иначе ничего не
  отправляется, выход 6 и `{"v":1,"tamper":"ipc_server_not_system"}` в stdout. Это поверх проверки upstream в
  `ipc/windows.rs` `ensure_server` (владелец и DACL канала).

## 6. Точки входа CLI (`src/core_main.rs`, `core_main()` на `:45`)

| Аргумент | Строка | Что делает |
|---|---|---|
| `--terminal-admin` | `:87` (детект нового соединения), `:782` (`core_main_invoke_new_connection`) | Клиентская команда: открыть терминал к ID с запросом прав администратора (`IS_TERMINAL_ADMIN`). |
| `--file-transfer` | `:83`, `:781` | Клиентская команда: передача файлов к ID. |
| `--set-id` | `:478` | Требует установку и root/админа; отказ при `disable-settings` (`is_cli_setting_change_disabled`, `:898`) и `disable-change-id`; затем `ui_interface::change_id_shared` → проверка на hbbs → IPC `Config(("id", …))`. |
| `--silent-install` | `:295` | `platform::get_silent_install_options` + `install_me(options, "", true, debug)`; отказ при `is_disable_installation()`. |
| `--update` | `:254` (Windows), `:368` (macOS) | `prepare_custom_client_update` → `platform::update_me` (`windows.rs:3548`). |
| `--uninstall` | `:249` | `platform::uninstall_me(true)` |
| `--password` | `:436` | постоянный пароль через IPC (админ, установлено) |
| `--terminal-helper` | `:705` | Служебный: helper ConPTY под пользователем (раздел 11). |
| `--server`, `--service`, `--tray`, `--cm` | `:396`, `:392`, `:379`, `:716` | Процессы установленной программы. |

**Решение (Task 4/8):** `--oinap-apply`, `--oinap-status`, `--oinap-close-all` добавляются в ту же цепочку `if`
до ветки `--password`. `--update` в сборках `oinap` отключается (обновляет агент / самообновление «админ»).
(Task 5: сделано иначе — сразу после `init_log`, см. ниже.)

**Сделано (Task 4, fix round 1):** в начале `core_main` (`:51`) станция завершает процесс с кодом 0, если весь список
аргументов не совпадает точно с одной из форм `oinap::station::LAUNCH_SHAPES` (`--service`, `--server`,
`--check-hwcodec-config`, `--cm`, `--silent-install`, `--uninstall`, `--get-id`, `--version`, каждая без
дополнительных аргументов) или токен процесса (`:894` `oinap_station_token`: `is_root` / `is_elevated`) не может её
запускать (`Launch::token_allowed`: `--service`, `--server`, `--check-hwcodec-config` — только LocalSystem; установка
и удаление — администратор; `--cm`, `--get-id`, `--version` — кто угодно). Значит, без аргументов, с `--password`,
`--set-id`, `--option`, `--tray`, `--elevate`, `--service-control`, `--terminal-helper` (на станции терминал идёт от
службы, без помощника), ссылкой `oinap-remote://`, а также `--server --connect X`, `--cm --file-transfer X` и любым
флагом дальше в argv окно не открывается. Команды агента (`--oinap-*`) добавляются точными формами вместе с
обработчиками (Task 5), префикса нет. Перед `StartUi` (`:753`) станция ещё раз выходит, если это не `--cm`
(`oinap::station::ui_allowed`). `--service-control` обрабатывается в `main.rs` до `core_main` только в сборке без
flutter: на станции `platform/windows.rs:4111` (`handle_service_control`) пускает его только администратору или SYSTEM
(`oinap::station::service_control_allowed`), иначе выход с кодом 0. Установка
(`platform/windows.rs`): `C:\Program Files\Oinap\remote`, без ярлыков (рабочий стол, «Пуск», автозапуск трея,
ярлык удаления в папке), без схемы URI, без принтера, без драйвера виртуального дисплея
(`is_virtual_display_supported() == false`), входящее правило брандмауэра с `remoteip=localsubnet`.

**Сделано (Task 5):** формы запуска станции (`oinap::station::LAUNCH_SHAPES`, точный argv, без префикса):

| argv после exe | Токен | Отказ |
|---|---|---|
| `--service`, `--server`, `--check-hwcodec-config` | только LocalSystem | выход 0 |
| `--silent-install`, `--uninstall` | LocalSystem или повышенный администратор | выход 0 |
| `--cm`, `--get-id`, `--version` | кто угодно | — |
| `--oinap-apply` | LocalSystem или повышенный администратор | выход **3** |
| `--oinap-status` | только LocalSystem | выход **3** |
| `--oinap-close-all` | только LocalSystem | выход **3** |

Тесты: `station::tests::launch_decision_table`, `refused_agent_commands_exit_3_everything_else_0`,
`agent_commands_have_exact_shapes`, `launch_gate_bypasses_are_refused` (`--oinap-apply --debug`,
`--oinap-status --connect X`, `--cm --oinap-apply`, `--OINAP-APPLY`, `--oinap-apply=` и т. п.).
`core_main.rs:52` выходит с кодом `oinap::station::launch_refusal` (3 для команды агента без прав, иначе 0);
`:211` после `init_log` вызывает `crate::oinap_cli::run`.

- `--silent-install` на станции опций не принимает: `--silent-install printer=1`, `--silent-install --debug` — это не
  форма запуска, процесс молча выходит с кодом 0 и **ничего не ставит**. Агент передаёт только `--silent-install`
  и проверяет результат по службе, а не по коду выхода.
- Скрипт удаления upstream (`platform/windows.rs:1974`, `:1976`, `:1840`, `:3724`, `:4405`) вызывает
  `"<exe>" --uninstall-cert`, `--uninstall-remote-printer`, `--uninstall-amyuni-idd`. На станции это не формы
  запуска, они намеренно ничего не делают (выход 0): сертификата, принтера и драйвера виртуального дисплея станция
  не ставит (раздел выше), удалять нечего.
- Flutter-раннер (`flutter/windows/runner/main.cpp:27`) обрабатывает `--service-control` в
  `service_control.h` до загрузки библиотеки, то есть до Rust-проверки. Теперь там та же проверка токена
  (`service_control.h:157` `CallerMayControlServices`: повышенный токен или LocalSystem, иначе
  `ERROR_ACCESS_DENIED`), во всех сборках: обычному пользователю менеджер служб и так отказывает.

### Команды агента (контракт CLI станции, Task 5)

Вызывает агент Oinap (служба под SYSTEM). Логика и коды выхода — `oinap::cli`, `oinap::apply`, `oinap::status`
(тесты там); `src/oinap_cli.rs` (модуль есть только в сборке `oinap-station`) только передаёт данные по основному
каналу IPC. Вся команда укладывается в 10 с (`oinap::cli::DEADLINE_MS`); stdin `--oinap-apply` тоже читается не
дольше этого срока (отдельный поток), иначе выход 4 без обращения к станции.

| Код | Значение |
|---|---|
| 0 | сделано |
| 2 | stdin `--oinap-apply` не проходит `parse_apply` (больше 4 КиБ, не JSON, `v != 1`, ID не `^[a-z][a-z0-9_-]{5,15}$`, пароль не 16–64 печатных ASCII, пароли совпадают); канал не открывается |
| 3 | токен не тот (решает шлюз запуска до всего остального) |
| 4 | служба не ответила за 10 с, или stdin `--oinap-apply` не закрыт за 10 с |
| 5 | (добавлено) станция ответила отказом (`N`) или ID не применился |
| 6 | (добавлено) канал обслуживает не LocalSystem в сеансе 0; ничего не отправлено, stdout `{"v":1,"tamper":"ipc_server_not_system"}`. Или `--oinap-status`: отчёт с полем `"tamper":"journal_…"` (журнал отказался от места, ниже). Агент шлёт событие `tamper` |

- `--oinap-apply`: ID (только если отличается, `Config(("id", …))`, затем читается обратно), пароль просмотра
  очищается, ставится пароль управления (`OinapIpc::ControlPassword`, ответ `Ack`), ставится пароль просмотра
  (`Config(("oinap-view-password", …))`, ответ `Y`/`N`). Очистка сначала: ни один новый пароль не столкнётся со
  старым на проверке «пароли разные».
- `--oinap-status`: строка `{"v":1,"version","id","registered","connections":[…],"viewPasswordSet"}`.
  `registered` = онлайн-состояние связи с hbbs `> 0` и ключ подтверждён; подключения — открытые записи журнала,
  которые ещё есть в `AUTHED_CONNS`. `viewPasswordSet` (добавлено): `false` значит, что пароль просмотра пропал
  (например, после смены соли), агент повторяет `--oinap-apply`. При каждом вызове место журнала проверяется заново,
  только чтением (`oinap::journal_guard::assess`, ниже); кроме того, первый отказ, на который наткнулась запись с
  момента запуска сервера, хранится до перезапуска. Любой из них — поля `"tamper":"journal_…"` и
  `"tamperSource":"recorded"|"live"` (записанный отказ важнее) и выход 6; ошибка чтения при текущей проверке —
  поле `"journalError":"…"` (выход 0). Поля появляются только когда есть.
- `--oinap-close-all`: каждому авторизованному подключению `OinapIpc::CloseAll` (`connection.rs:1249`), оно
  закрывается как по кнопке в CM; stdout `{"v":1,"closed":<n>}`.

### Журнал подключений (Task 5)

`%ProgramData%\Oinap\remote\events.jsonl` (`oinap::events`). `connection.rs:2045`: после проверки пароля и до
`authorized = true` вызывается `:2853` `oinap_journal_connected`: строка `connected` дописывается и
сбрасывается на диск (`sync_data`). Ошибка записи — вход отклонён с `oinap.err.auditUnavailable`. `on_close` (и
drop соединения) пишет `disconnected` (`:2898`), ошибка только в лог. Перед строкой, с которой файл превысил бы
1 МиБ, он переименовывается в `events.1.jsonl` (старый заменяется; если переименовать не удалось, строка всё равно
пишется). `peerId` и `peerName` обрезаются до 256 символов, `rid` берётся из полного `my_name`. Запись с диском
(`Session::open`, `Session::end`) идёт через `tokio::task::spawn_blocking`; сессия, брошенная без `end`, отдаёт
строку `disconnected` фоновому потоку `oinap-journal` и не ждёт диска в `Drop`.

Место журнала проверяется перед каждой записью и ротацией (`oinap::journal_guard` — решения, тесты таблиц;
`oinap::journal_fs` — Win32 за `cfg(windows)`). Пишет SYSTEM, а в `%ProgramData%` обычный пользователь может
создавать папки, поэтому без проверок гость мог бы заранее создать `Oinap\remote` или положить туда junction или
жёсткую ссылку и заставить SYSTEM дописать или переименовать чужой файл.

- Каталоги от `%ProgramData%\Oinap` до `%ProgramData%\Oinap\remote` (сам `%ProgramData%` не проверяется):
  отсутствующий создаётся с защищённым DACL `O:SYG:SYD:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)` (наследование выключено,
  полный доступ только SYSTEM и Администраторам, у Users нет ничего). Каждый открывается с
  `FILE_FLAG_OPEN_REPARSE_POINT`, по дескриптору: каталог, не точка повторной обработки, владелец SYSTEM или
  Администраторы, ни одного разрешающего ACE с правом записи (`WRITE_DATA`, `APPEND_DATA`, `DELETE`,
  `DELETE_CHILD`, `WRITE_DAC`, `WRITE_OWNER`, `GENERIC_WRITE/ALL`, …) для кого-то ещё; NULL DACL и
  нераспознанные типы ACE — отказ. `Oinap`, созданный установщиком агента защищённым, проходит; созданный гостем —
  нет.
- Отказ в доступе (`ERROR_ACCESS_DENIED`) к каталогу цепочки или к файлу журнала — тоже отказ места
  (`journal_unreadable`), и при записи, и при проверке в `--oinap-status`: защищённое место всегда пускает SYSTEM,
  значит его изменили.
- `events.jsonl` открывается (`OPEN_ALWAYS`) с `FILE_FLAG_OPEN_REPARSE_POINT` и `DELETE`; по дескриптору: не
  каталог, не точка повторной обработки, `nNumberOfLinks == 1`. Пишется и при ротации переименовывается
  (`SetFileInformationByHandle(FileRenameInfo)`) только этот проверенный дескриптор.
- Отказ — вход отклонён (`oinap.err.auditUnavailable`), первый отказ процесса запоминается до перезапуска
  (`oinap::events::recorded_tamper`; иначе гость убрал бы junction до опроса агентом). `--oinap-status` выводит его
  с `"tamperSource":"recorded"`, а также проверяет место заново при каждом вызове
  (без записи и создания: каталоги по цепочке, затем файл, если есть; отсутствующий каталог или файл — чисто) и
  выводит отказ как `"tamper":"journal_owner|journal_foreign_write|journal_reparse_point|journal_hard_link|journal_not_a_directory|journal_not_a_file|journal_placement|journal_unreadable"`
  с кодом выхода 6; агент шлёт событие `tamper`.

## 7. Проверка обновлений upstream

| Точка | Файл:строка |
|---|---|
| Запуск проверки | `src/common.rs:1069` `check_software_update()` (пропуск, если `is_custom_client()`; опция `enable-check-update`) |
| Запрос | `src/common.rs:1188` `do_check_software_update()` → `hbb_common::version_check_request` (`libs/hbb_common/src/lib.rs:510`, URL `https://api.rustdesk.com/version/latest`) |
| Автообновление | `src/updater.rs:101` `start_auto_update()`, `:149` `start_auto_update_check`, `:155` `start_auto_update_check_`; `:106` `manually_check_update` |
| UI | `src/ui_interface.rs:806` `get_new_version`, `src/ui.rs:525` |

**Решение (Task 3/8):** в сборках `oinap` `check_software_update`, `start_auto_update` и `manually_check_update`
ничего не делают; опции `enable-check-update`/`allow-auto-update` жёстко `N`. Своё обновление — Task 8.

## 8. Подстановка имени приложения в переводах

`src/lang.rs:205` `translate_locale(name, locale)`: если `!crate::is_rustdesk()` (`common.rs:1240`, сравнение
`APP_NAME == "RustDesk"`), подстрока `RustDesk` заменяется на `get_app_name()`, кроме ключей
`upgrade_rustdesk_server_pro*` и `powered_by_me`. Комментарий в коде предполагает, что имя приложения состоит из
букв, цифр и дефиса. Казахский язык в upstream — код **`kz`** (`src/lang/kz.rs`), не `kk`; русский — `ru`.

**Решение (Task 3/7, уточнено в Task 6):** строки Oinap берутся из `libs/oinap/lang/{ru,kk,en}.json`, отображение
`kz → kk` делается в крейте (`oinap::lang::tr`). Патч 0007 в `translate_locale` сначала спрашивает `oinap::lang::tr`, затем
upstream, и в результате upstream заменяет `RustDesk` на `Oinap Remote` без исключений (`oinap::lang::brand`). Имя
RustDesk остаётся только в строке `oinap.about.basedOn` окна «О программе»; плашка «Powered by …» на главном окне
скрыта (`loadPowered`).

## 9. Регулярное выражение ID для `--set-id`

`libs/hbb_common/src/lib.rs:257` `is_valid_custom_id`: `^[a-zA-Z][\w-]{5,15}$`, проверяется в
`src/ui_interface.rs:1558` `change_id_shared_`, затем hbbs (`check_id`). Наши ID `o` + 9 символов base32
(`oq37kpgczt`, 10 символов) и запасные `<id>-<n>` (12 символов) подходят. Изменений не нужно.

## 10. Имена опций

Группа определяет, где опция хранится и как её можно закрепить: `KEYS_SETTINGS` (`libs/base/src/config/keys.rs:300`,
`RustDesk2.toml` службы), `KEYS_LOCAL_SETTINGS` (`:246`), `KEYS_BUILDIN_SETTINGS` (`:368`, только встроенные),
остальное из custom client попадает в `HARD_SETTINGS`. Закреплённые значения задаются через `OVERWRITE_SETTINGS`
(`is_option_can_save` в `hbb_common/src/config.rs:~2905` запрещает их менять).

| Опция | Константа | Файл:строка | Группа / механизм |
|---|---|---|---|
| `approve-mode` | `OPTION_APPROVE_MODE` | `libs/base/src/config/keys.rs:76` | SETTINGS; читается `password_security::approve_mode()` (`hbb_common/src/password_security.rs:77`) |
| `verification-method` | `OPTION_VERIFICATION_METHOD` | `keys.rs:77` | SETTINGS; `temporary_enabled()`/`permanent_enabled()` (`password_security.rs:64/68`) |
| `allow-hide-cm` | литерал | `hbb_common/src/password_security.rs:91` (`hide_cm()`), `src/hbbs_http/sync.rs:646` | обычная опция `Config`; действует только при `approve-mode=password` и `use-permanent-password` |
| `hide-tray` | `OPTION_HIDE_TRAY` | `keys.rs:162` | BUILDIN |
| `enable-check-update` | `OPTION_ENABLE_CHECK_UPDATE` | `keys.rs:35` | LOCAL |
| `allow-auto-update` | `OPTION_ALLOW_AUTO_UPDATE` | `keys.rs:36` | SETTINGS |
| `enable-terminal` | `OPTION_ENABLE_TERMINAL` | `keys.rs:45` | SETTINGS |
| `enable-camera` | `OPTION_ENABLE_CAMERA` | `keys.rs:44` | SETTINGS |
| `enable-tunnel` | `OPTION_ENABLE_TUNNEL` | `keys.rs:48` | SETTINGS |
| `enable-block-input` | `OPTION_ENABLE_BLOCK_INPUT` | `keys.rs:51` | SETTINGS |
| `enable-privacy-mode` | `OPTION_ENABLE_PRIVACY_MODE` | `keys.rs:52` | SETTINGS |
| `enable-record-session` | `OPTION_ENABLE_RECORD_SESSION` | `keys.rs:50` | SETTINGS |
| `enable-remote-printer` | `OPTION_ENABLE_REMOTE_PRINTER` | `keys.rs:15` | SETTINGS |
| `allow-remote-config-modification` | `OPTION_ALLOW_REMOTE_CONFIG_MODIFICATION` | `keys.rs:58` | SETTINGS |
| `enable-lan-discovery` | `OPTION_ENABLE_LAN_DISCOVERY` | `keys.rs:59` | SETTINGS |
| `direct-server` | `OPTION_DIRECT_SERVER` | `libs/hbb_common/src/config.rs:3019` | SETTINGS |
| `disable-settings` | литерал | `hbb_common/src/config.rs:2953` `is_disable_settings()` | HARD (`is_some_hard_opton`, значение `Y`) |
| `disable-change-permanent-password` | `OPTION_DISABLE_CHANGE_PERMANENT_PASSWORD` | `hbb_common/src/config.rs:3029` | BUILDIN |
| `disable-change-id` | `OPTION_DISABLE_CHANGE_ID` | `hbb_common/src/config.rs:3030` | BUILDIN |
| `conn-type` | литерал | `hbb_common/src/config.rs:2920` `is_incoming_only()`, `:2929` `is_outgoing_only()` | HARD (`incoming`/`outgoing`) |
| (доп.) `access-mode` | `OPTION_ACCESS_MODE` | `keys.rs:40` | SETTINGS; перекрывает `enable-*` (раздел 4) |
| (доп.) `enable-keyboard`, `enable-clipboard`, `enable-file-transfer`, `enable-audio`, `enable-remote-restart` | `OPTION_ENABLE_*` | `keys.rs:41/42/43/47/49` | SETTINGS |

**Решение (Task 3):** значения флейворов задаются в крейте `oinap` и вливаются при старте в `OVERWRITE_SETTINGS`
(для SETTINGS/LOCAL), `BUILTIN_SETTINGS` (для BUILDIN) и `HARD_SETTINGS` (`conn-type`, `disable-settings`) тем же
путём, что `read_custom_client_advanced_settings` (`common.rs:2540`), но без подписанного `custom.txt`.

## 11. Терминал на Windows (ConPTY)

**Есть.** Требование владельца не под угрозой.

| Точка | Файл:строка | Функция |
|---|---|---|
| Модули | `src/server.rs:38-41` | `terminal_helper` (`cfg(windows)`), `terminal_service` (все, кроме Android/iOS) |
| PTY | `Cargo.toml:108` | `portable-pty` (форк `rustdesk-org/wezterm`, ветка `rustdesk/pty_based_0.8.1`); на Windows `native_pty_system()` = ConPTY |
| Открытие | `src/server/terminal_service.rs:1049` | `handle_open`: при `user_token` → `handle_open_with_helper` (`:1377`), иначе ConPTY прямо в процессе |
| Helper | `src/server/terminal_helper.rs:703` `launch_terminal_helper_with_token`, `:819` `run_terminal_helper` (CLI `--terminal-helper`, `core_main.rs:705`) | Процесс под пользователем создаёт ConPTY и оболочку (обход несовместимости ConPTY + `CreateProcessAsUserW`), канал с DACL «SYSTEM + пользователь». |
| Под кем запускается | `src/server/connection.rs:4309` `fill_terminal_user_token` (Windows) | |

Под кем работает оболочка в режиме службы (установлено, `--server` под SYSTEM):
- обычный терминал (имя ОС пустое): `handle_installed_user` (`connection.rs:4363`) берёт токен пользователя активной
  консольной сессии → оболочка под **вошедшим пользователем** через helper. До входа пользователя
  (`is_prelogin()`) — отказ «No active console user logged on».
- `--terminal-admin` (клиент отправляет `lr.os_login.username/password`): `handle_administrator_check`
  (`connection.rs:4329`) делает `LogonUser` и требует, чтобы учётка была в группе администраторов; при успехе
  `TerminalUserToken::SelfUser` → оболочка под токеном службы, то есть **SYSTEM**. Неверные данные ограничены
  `check_failure_with_scope(FailureScope::TerminalOsLogin)` и `try_acquire_os_credential_login_gate`.

**Решение (Task 4/5):** в станции «терминал администратора» доступен по паролю `control` без учётки ОС: патч в
`fill_terminal_user_token` для `oinap-station` при режиме `control` и флаге админ-терминала ставит `SelfUser`
(SYSTEM) и не требует `os_login`; для `view` терминал запрещён. В клубах игрок часто вошёл под ограниченной
учёткой или стоит экран блокировки, поэтому вариант «под пользователем» не используется. `kind = terminal` в
событиях.

## 12. Прочее, что пригодится патчам

| Что | Где |
|---|---|
| `is_public()` (адрес относится к rustdesk.com) | `src/common.rs:1324` |
| Входящие только / исходящие только | `hbb_common/src/config.rs:2920/2929` (`conn-type`) |
| `hide_cm()` (без окна CM) | `hbb_common/src/password_security.rs:88` |
| Установка Windows | `src/platform/windows.rs:1667` `install_me`, путь по умолчанию `:1437` `get_default_install_path`, MSI `res/msi/` |
| Удаление | `src/platform/windows.rs:1953` `uninstall_me` |

## 13. Что ещё не заполнено

| Что | Где | Когда |
|---|---|---|
| Ключ сервера hbbs | `branding/server.toml`: `key = "PENDING-TASK1"` | Task 1 (деплой hbbs/hbbr на paybot-prod) ещё не выполнен. Тест крейта проверяет только непустой `KEY`. **TODO Task 9:** джоб релиза должен отказывать при любом значении `PENDING-*`; сейчас такой проверки нет. |
| Публичный ключ подписи `oinap-2026-1` | `branding/trusted-keys.json`: `"PENDING-PLAN07-TASK16"` | Ключ создаётся на сервере в плане 07 Task 16 (`oinap-secrets pubkey prod`). Ключ `test` уже настоящий; крейт принимает его только в `#[cfg(test)]` и при сборке с `OINAP_TEST_KEYS=1` (`oinap::trusted_keys`). **TODO Task 9:** релиз отказывает и при `PENDING-*` здесь. |
| ~~Имя приложения~~ | `APP_NAME` | Решено в Task 3: `APP_NAME = "OinapRemote"`, отображаемое имя `"Oinap Remote"` (`oinap::options::DISPLAY_NAME`), схема `oinap-remote://` — константа (`get_uri_prefix()`, ключ URL Protocol в `get_after_install`/`get_before_uninstall` через `url_scheme()`; ключ `HKCR\.oinapremote` с параметрами установки остаётся от `APP_NAME`). Было: `get_uri_prefix()` и `get_after_install()` выводят из него схему и ключи реестра, а комментарий `lang.rs` предполагает имя без пробелов. Предложение: `APP_NAME = "OinapRemote"` (каналы IPC, каталоги), отображаемое имя «Oinap Remote» отдельно, схема — константа. |

## 14. Логотипы и иконки upstream (sha256)

`scripts/check-branding.sh work/` сравнивает по этому списку каждый файл в `res/`, `flutter/assets/` и
`flutter/windows/runner/resources/` собранного дерева: файл с таким sha256 означает, что исходный логотип upstream остался.
Список снят с тега 1.5.5; при переносе на новый тег пересоберите его (`git show <tag>:<путь> | sha256sum`) и допишите
новые логотипы. Патч 0007 удаляет эти файлы, а их замены лежат в `overlay/res/oinap/` и `overlay/flutter/assets/oinap/`
(`scripts/gen-icons.sh`). Иконки мобильных платформ (`flutter/android`, `ios`, `macos`) не проверяются: для Oinap Remote
собирается только Windows.

```sha256
d1f9e63be757f345cfa3b3a0592ab02897935074e3876419f70fb554cef5872f  res/128x128@2x.png
8d2523dcc7e61bcd2b39d2e17579c0a75e34b5972c30b8cb125f0015945403c7  res/128x128.png
efb15457d20c33a3266f8670a406293866feef7d3130e988704db0318ba8d8cc  res/32x32.png
ffa3be2ea3590f3b5b62b69c0533b1eeb42b3fc1fc1f124b8146bcbc820c6392  res/64x64.png
9dc3ea42b25890c70a1b31d37e89c39a02a4f2bbc1a7d80cbbf6859a40bb4973  res/icon.png
6e1d783459bbb7093f3e3474e44fc6ed5e710f583d1586098b2dd86788f36347  res/mac-icon.png
9cdb04fa68095414b536eb819314a1e018050a7f5ebd9e03771951946c525652  res/mac-tray-dark-x2.png
19538515700f63b5a5d5c75d7c1f0dc25253cea37f71f8671be80d25f0839f76  res/mac-tray-light-x2.png
b8df0a6083a43f5602f7bfca1119fdc39ec5a83c3e89198831fe3416d678eb5b  res/icon.ico
47c04c61824bfeb5916945d74232af798151994251bb4ec58caa4c4897cffe47  res/tray-icon.ico
6c700c102c8b97331edf35a373c652c531baf2c773739db2d684d5c117382c4f  res/design.svg
7ba554d8c5e231dac31dbe4d028a15ddc4c78a887249277d9341e36c89205e28  res/logo-header.svg
9d090a828bd2c8dba6f94252b4f96feea495ebc0681e366a99edc3c119b69a9b  res/logo.svg
744c397a72fef1144d1d8fc2c1bbd39ba79d5d6d74e5b9e04e99e8982426e42a  res/rustdesk-banner.svg
4a3874ea1225d2c458636487c74f4c98b1b73dc63bbc8658837973bb46abee1e  res/rustdesk-server-pro-ar.svg
fd74e32e142f06cc3ac42ba8dba65b6c3a6c11ea690f70bcc80dd0e84838103a  res/scalable.svg
4d6ecc2b45571382576049095435f41576c02e895b8766ef3f300623c35b3488  flutter/assets/icon.svg
5a803ca35bd0ac91235706a34c9b27aef6a8d6abd00d351ad51da104a021db5e  flutter/windows/runner/resources/app_icon.ico
```
