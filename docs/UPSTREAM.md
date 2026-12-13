# Работа с upstream

## Модель

`work/` никогда не коммитится. Его состояние полностью задаётся файлами репозитория:

1. `UPSTREAM` → `git fetch --depth 1` тега, проверка, что тег указывает на закреплённый commit;
2. подмодули upstream (`libs/hbb_common`) вклеиваются в дерево коммитом `oinap: vendor upstream submodules`
   (иначе патчи не могли бы их менять, а архив исходников их бы не содержал);
3. `overlay/` и `branding/` — коммит `oinap: overlay`, тег `oinap-overlay`. Берутся только обычные файлы из
   индекса git (`git ls-files --cached`, `scripts/lib-overlay.sh`): новый файл overlay нужно сначала `git add`;
   неотслеживаемые файлы, `target/`, символические ссылки пропускаются, пути с `..` отклоняются;
4. `patches/*.patch` в порядке `patches/series` через `git am --3way`; ветка `oinap`.

## Изменить патч или добавить новый

```bash
scripts/apply.sh
cd work
# правка; один логический патч = один коммит, сообщение в стиле `oinap(<область>): …`
git commit -am "oinap(server): baked-in id/relay server and key"
# правка старого патча: git rebase -i oinap-overlay (локально) и fixup нужного коммита
cd ..
scripts/export-patches.sh   # patches/ и series пересобраны
scripts/check-series.sh     # серия воспроизводится (сравнение с HEAD)
git add patches && git commit
```

Порядок серии: сначала исправления ошибок upstream (`hbb_common: …` и т. п., их потом отправляем в upstream,
см. «Сообщить в upstream»), затем патчи `oinap: …`. Номера файлов (`0001-…`) — это позиция в серии, их назначает
`export-patches.sh`; при вставке патча номера следующих сдвигаются, поэтому ссылайтесь на патч по теме коммита.

Новые файлы кладутся в `overlay/`, а не в патч. Коммиты в `work/`, меняющие файлы overlay или `branding/`,
`export-patches.sh` отклоняет: правьте их в `overlay/` и `branding/`.

## Перенос на новый тег

```bash
scripts/rebase.sh 1.5.6
```

Применяет серию к новому тегу. При конфликте печатает имя патча и оставляет `git am` остановленным в `work/`:
разрешите конфликт, `git -C work am --continue`, примените оставшиеся патчи (`git -C work am ../patches/<…>`),
затем `scripts/rebase.sh --finish 1.5.6`. После этого: пройти `docs/UPSTREAM-INVENTORY.md` заново по новому
дереву, обновить строку «Tech Stack» плана, `scripts/check-series.sh`, тесты.

## Версии тулчейнов

`python3 scripts/upstream-env.py work/.github/workflows/flutter-build.yml >> "$GITHUB_ENV"` — версии Rust,
Flutter, LLVM, vcpkg берутся из upstream этого тега и вручную не дублируются.

## Тесты скриптов

`scripts/test-series.sh` прогоняет фикстуры на пустой серии во временной копии репозитория (настоящие `patches/` и `work/` не
трогаются): символическая ссылка в overlay не копируется, пробный патч проходит apply → export байт в байт,
изменённый, но лишь добавленный в индекс патч ломает `check-series.sh`, конфликтующий патч даёт выход 1 с именем
патча, правка файла overlay в `work/` отклоняется. Запускается в CI.

`scripts/test-branding.sh` — фикстуры для `scripts/check-l10n.py` (нет ключа, `!`, запрещённая фраза, пустое значение
отклоняются; длинная казахская строка даёт предупреждение) и `scripts/check-branding.sh` (цветовой литерал вне темы,
логотип upstream по sha256, правка сгенерированной темы, шрифт). Требует применённого `work/`. Запускается в CI.

**Коммиты в `work/` до `apply.sh`.** `scripts/apply.sh` делает `git checkout -f` и `git clean -ffdx` в `work/`: всё
некоммитнутое там пропадает. Перед каждым запуском `apply.sh` коммитьте правки в `work/`, а правки overlay сначала
`git add`.

## Проверка «нет rustdesk.com»

`scripts/check-no-upstream-hosts.sh <build-dir>` просматривает каждый файл сборки (как `strings`, в ASCII/UTF-8 и
UTF-16LE, без учёта регистра) и завершается с кодом 1, если находит `rustdesk.com` или его поддомен
(`rs-ny.`, `api.`, `admin.` и любые другие), с именем файла и хоста. Код 2 — нет каталога или файлов. Фикстуры:
`scripts/test-no-upstream-hosts.sh` (CI). На собранных программах проверка запускается в CI сборки (Task 9).

## Сообщить в upstream (to report upstream)

Исправления ошибок upstream, сделанные в нашей серии, отправляются в RustDesk отдельно (план 02b, Task 10).
До отправки — через приватное сообщение об уязвимости, если это безопасность.

| Патч | Что | Статус |
|---|---|---|
| `hbb_common: validate CONNECT target host` | `libs/hbb_common/src/proxy.rs`: `http_connect` вставлял имя цели в строку `CONNECT` и заголовок `Host` через `format!` без проверки. Имя с CR/LF давало внедрение заголовков или второго запроса в HTTP(S)-прокси (CRLF injection). Теперь `get_domain_and_port` отклоняет имя с управляющими символами, пробелами, `%` и всё, что не принимает `url::Host::parse` (`ProxyError::TargetParseError`); в запрос идёт нормализованная ASCII-форма `url::Host` (IDNA/punycode), сырой не-ASCII никогда. Первый патч серии. Тест `proxy::tests::connect_target_host_is_validated`. В наших сборках цель — встроенный сервер, поэтому риск низкий. | не отправлено |

## Слежение за upstream и сроки

`.github/workflows/upstream-watch.yml` каждый день в 03:17 UTC (и вручную) запускает `scripts/watch-upstream.py`:

- сравнивает `tag=` из `UPSTREAM` с `releases/latest` у `rustdesk/rustdesk`, а `server_tag=` с `releases/latest` у
  `rustdesk/rustdesk-server`;
- читает опубликованные security advisories `rustdesk/rustdesk` новее нашего тега;
- для нового тега открывает issue `Upstream <tag>` (`Upstream rustdesk-server <tag>` для сервера), для advisory
  `Security: <GHSA>`. Метка `security` ставится, когда есть advisory или в тексте релиза есть
  `security|CVE|vulnerab|RCE|bypass`. Повторный запуск второго issue не создаёт (поиск по заголовку среди всех issue).

`scripts/watch-upstream.py --self-test` проверяет это на записанных ответах (`tests/fixtures/watch-*.json`): новый тег
даёт один issue, тот же тег и старые advisory ничего, новый advisory даёт issue с меткой `security`. Самопроверка идёт и в
`ci.yml`, и перед каждым ежедневным запуском.

`.github/workflows/osv.yml` раз в неделю (понедельник, 04:41 UTC) гонит `osv-scanner` (закреплён по версии и sha256) по
`work/Cargo.lock` и `work/flutter/pubspec.lock`; находка high или critical открывает issue `Security: <id> in <пакет>
<версия>` с меткой `security` (`scripts/osv-report.py`).

### Порядок переноса на новый тег

1. `scripts/rebase.sh <новый тег>`. При конфликте скрипт называет патч; в `work/` разрешить конфликт, `git -C work am
   --continue`, применить остальные патчи, затем `scripts/rebase.sh --finish <тег>`.
2. `scripts/apply.sh`, исправить конфликты в `work/`, закоммитить (иначе `apply.sh` сотрёт правки).
3. `scripts/export-patches.sh`, `scripts/check-series.sh`.
4. Обновить `UPSTREAM-INVENTORY.md`: пункты, которые поменялись (строка «Tech Stack» плана, версии тулчейнов берутся из
   upstream сами).
5. Обновить `UPSTREAM` (`tag`, `commit`, при необходимости `server_tag`), проверить, что закреплённый коммит — тег.
6. CI: `ci`, `build-windows` (оба флейвора, смоук).
7. Тег `v<новый>-oinap.1`, релиз, канал `beta`.

### Сроки

| Что | Срок |
|---|---|
| Исправление безопасности | бета через 72 часа после выхода в upstream; stable после суток на бете без отказов (`update_rolled_back` = 0) |
| Обычный минорный релиз upstream | раз в месяц |
| Образ `rustdesk-server` | тот же порядок через `deploy/remote` монорепо: новый digest, `verify.sh` |

Если за сутки на бете есть `update_rolled_back`, stable откладывается до разбора причины, а в issue остаётся метка
`security`.

