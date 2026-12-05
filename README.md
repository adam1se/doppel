# doppel

[![CI](https://github.com/adam1se/doppel/actions/workflows/ci.yml/badge.svg)](https://github.com/adam1se/doppel/actions/workflows/ci.yml)
[![Release](https://github.com/adam1se/doppel/actions/workflows/release.yml/badge.svg)](https://github.com/adam1se/doppel/actions/workflows/release.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

Быстрая CLI-утилита на Rust для поиска и удаления дубликатов файлов.

Копии фото, скачанные дважды файлы, бэкапы бэкапов — дубликаты тихо съедают диск.
`doppel` находит их за три ступени: группировка по размеру → хэш первых 4 КиБ
(быстрая отсечка) → полный SHA-256 только для подозрительных файлов. Хэширование
идёт параллельно через `rayon`, файлы читаются чанками по 8 КиБ и не грузятся в
память целиком.

![demo](assets/screenshot.svg)

## Возможности

- Рекурсивный обход (по умолчанию), символические ссылки игнорируются
- Ошибки доступа не роняют утилиту — предупреждение в stderr и продолжение
- Фильтры: минимальный размер (`1K`/`1M`/`1G`), расширения, glob-маска имени, исключение директорий
- Форматы вывода: человекочитаемый, только пути, JSON, CSV, только счётчики
- Прогресс-бар с ETA при хэшировании (в терминале)
- Удаление: интерактивный выбор, авто-режим «оставить самый старый», dry-run
- Конфиг `.deduprc` / `doppel.toml` (TOML), CLI-флаги важнее конфига
- 65 тестов (юнит + интеграционные), CI на Linux/macOS/Windows, `cargo audit`

## Установка

Готовые бинарники для Linux, macOS и Windows — в [Releases](https://github.com/adam1se/doppel/releases).

Из исходников (нужен Rust 1.75+):

```sh
cargo install --git https://github.com/adam1se/doppel
# или из клона репозитория:
cargo install --path .
```

## Использование

```sh
doppel ~/Downloads                      # найти дубликаты
doppel ~/Photos -e jpg,png              # только jpg и png
doppel ~/Music -g "track_*" -m 1M       # glob-маска + минимум 1 МиБ
doppel . -x node_modules -x .git        # исключить директории
doppel ~/Downloads -f json > dups.json  # JSON для скриптов
doppel ~/Downloads -f csv               # CSV-таблица
doppel ~/Downloads -f count             # только счётчики, без путей
doppel ~/Downloads -p                   # только пути, без хэшей
doppel ~/Downloads --no-recursive       # без поддиректорий
doppel ~/Downloads --dry-run            # что будет удалено (ничего не трогает)
doppel ~/Downloads -i                   # интерактивный выбор: что оставить
doppel ~/Downloads --delete             # удалить, оставив самый старый файл
doppel ~/Downloads --threads 4          # ограничить число потоков
```

### Интерактивный режим

Для каждой группы doppel спрашивает, какой файл оставить:

```
Group 1 — 293.0 KiB each:
  [1] photos\img_001.jpg
  [2] photos\backup\img_001_copy.jpg
Keep which file? [1-2, s=skip, a=abort] (default 1):
```

- число — оставить этот файл, остальные удалить
- `s` — пропустить группу, `a` — отменить всё (ничего не удаляется)
- `-i --dry-run` — сделать выбор, но только показать план удаления

### Конфигурация

Без `--config` ищется `.deduprc`, затем `doppel.toml` в текущей директории.
Все ключи опциональны, CLI-флаги перекрывают конфиг:

```toml
min_size = "1M"
recursive = true
ext = ["jpg", "png"]
glob = "IMG_*"
exclude = [".git", "node_modules"]
format = "pretty"
threads = 8
```

## Производительность

Замер на Ryzen 7 5700X (16 потоков), Windows 10, тёплый файловый кэш,
24 файла × 16 МиБ (384 МиБ, 12 пар дубликатов):

| Режим | Время |
|---|---|
| `--threads 1` | ~0.31 с |
| по умолчанию (16 потоков) | ~0.05 с |

Ускорение ≈ 6×. На холодном кэше и медленном диске выигрыш меньше — узкое место
сменяется на I/O. Раннее сравнение первых 4 КиБ экономит полный хэш для файлов,
которые расходятся уже в начале.

## Как это работает

1. **Скан** — `walkdir` обходит дерево, фильтрует по размеру/расширению/маске,
   собирает `HashMap<размер, Vec<путь>>`; группы из одного файла отбрасываются.
2. **Префикс** — параллельный SHA-256 первых 4 КиБ разбивает группы дальше.
   Файлы ≤ 4 КиБ на этом шаге уже хэшированы полностью.
3. **Полный хэш** — выжившие кандидаты читаются чанками по 8 КиБ и хэшируются
   параллельно; совпавшие (размер, SHA-256) — подтверждённые дубликаты.
4. **Отчёт и удаление** — выбранный формат вывода, статистика, затем
   опциональный интерактив/dry-run/удаление.

## Разработка

```sh
cargo test                      # 48 юнит + 17 интеграционных тестов
cargo fmt --check               # форматирование
cargo clippy --all-targets -- -D warnings
cargo doc --no-deps --open      # документация API
```

CI (GitHub Actions) гоняет тесты на трёх ОС, проверяет fmt/clippy/doc и
запускает `cargo audit`. Релиз по тегу `v*` собирает бинарники для
Linux (x86_64), macOS (x86_64 + aarch64) и Windows (x86_64).

## Лицензия

[MIT](LICENSE)
