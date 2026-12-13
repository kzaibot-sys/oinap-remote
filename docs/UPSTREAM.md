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

`scripts/test-series.sh` прогоняет фикстуры во временной копии репозитория (настоящие `patches/` и `work/` не
трогаются): символическая ссылка в overlay не копируется, пробный патч проходит apply → export байт в байт,
изменённый, но лишь добавленный в индекс патч ломает `check-series.sh`, конфликтующий патч даёт выход 1 с именем
патча, правка файла overlay в `work/` отклоняется. Запускается в CI.
