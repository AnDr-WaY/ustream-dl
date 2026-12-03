<div align="center">

# UstreamDL

**Скачивайте записи лекций с U:Stream / Opencast — видео, mp3 и субтитры — без логина.**  
Нативное приложение для macOS, Windows и Linux. Без Python, ffmpeg и cookie браузера.

[![Release](https://img.shields.io/github/v/release/AnDr-WaY/ustream-dl?style=flat-square)](https://github.com/AnDr-WaY/ustream-dl/releases)
[![License](https://img.shields.io/badge/license-MIT-blue?style=flat-square)](LICENSE)
[![Platforms](https://img.shields.io/badge/platforms-macOS%20%C2%B7%20Windows%20%C2%B7%20Linux-brightgreen?style=flat-square)](https://github.com/AnDr-WaY/ustream-dl/releases)
[![Built with Rune](https://img.shields.io/badge/UI-Rune%20%2B%20OpenCode%20theme-8A2BE2?style=flat-square)](https://github.com/anomalyco/rune)

**English version: [README.md](README.md)**

<img src="docs/ru/shot-list.png" alt="UstreamDL — список лекций" width="100%">

</div>

## Оглавление

- [Зачем](#зачем) · [Возможности](#возможности) · [Установка](#установка) · [Как найти лекции](#как-найти-лекции) · [Отдайте агенту](#отдайте-агенту) · [Командная строка](#командная-строка) · [Сборка из исходников](#сборка-из-исходников) · [FAQ](#faq) · [Лицензия](#лицензия)

## Зачем

Университеты записывают лекции на серверы Opencast (в Венском университете это **U:Stream**) и вставляют
плеер в Moodle за логином. Сами записи обычно доступны без логина — плеер просто прячет кнопку скачивания.
UstreamDL находит курс и забирает файлы напрямую: mp4 (480p/720p/1080p), только звук mp3 (~80 МБ на
90-минутную лекцию) и автосубтитры (vtt, ~40 КБ — полный дословный транскрипт).

## Возможности

| | |
|---|---|
| 🔎 **Поиск курса по названию** | введите «Linear Algebra» → выберите курс → все его лекции. Ссылка не нужна. |
| 🔗 **Или вставьте ссылку** | на любую лекцию (`…/watch.html?id=…`, `…/live/…`) или страницу курса (`…index.html?series=…`); «весь курс» покажет весь курс по одной лекции. |
| 🧩 **Букмарклет** | для записей, встроенных в Moodle: один клик копирует ссылку плеера (`docs/bookmarklet.html`). |
| ⬇️ **Видео / mp3 / vtt** | два переключателя: *Видео: нет · 480p · 720p · 1080p* и *Аудио и субтитры: ничего · mp3 · vtt · mp3 + vtt*. «Нет» + vtt = только субтитры. |
| 📅 **Период дат** | пикеры с календарём, фильтруют курс на лету. |
| ⏸ **Докачка и параллельность** | оборванные файлы сохраняются как `.part` и докачиваются (HTTP Range); 1–6 параллельных загрузок; готовые пропускаются. |
| 📁 **Пикер папки** | нативный диалог Finder / Проводник / zenity рядом с полем пути, плюс «Открыть папку»; по умолчанию `~/Downloads/<курс>`. |
| ⚙️ **Страница настроек** | язык интерфейса (RU / EN; сначала язык системы, выбор запоминается) и обновления.
| ⬆️ **Обновления в приложении** | проверка GitHub Releases при старте (можно выключить), «Обновить до vX.Y.Z» скачивает сборку под вашу платформу, подменяет приложение и перезапускает; в один клик на macOS, Windows и Linux. |
| 🩺 **Устойчивость** | повторы с паузой, когда каталог Opencast отвечает HTTP 500 (бывает по несколько минут). |

| Список | Загрузка |
|---|---|
| ![список](docs/ru/shot-list.png) | ![загрузка](docs/ru/shot-progress.png) |

## Установка

Скачайте нужный файл со страницы [Releases](https://github.com/AnDr-WaY/ustream-dl/releases) (~18 МБ в архиве, ~44 МБ бинарник).

**macOS (Apple Silicon или Intel)** — `UstreamDL-macos-arm64.zip` / `UstreamDL-macos-intel.zip`  
Распакуйте, перетащите `UstreamDL.app` в «Программы». Приложение подписано dev-сертификатом, но не нотаризовано:
при первом запуске правый клик → **Открыть** (один раз). Минимум macOS 11.

**Windows** — `UstreamDL-windows-x64.zip`  
Распакуйте куда угодно, запустите `UstreamDL.exe`. SmartScreen может ругаться («неизвестный издатель») → *Подробнее → Всё равно запустить*. Портативное, ничего не ставится.

**Linux (x86_64)** — `UstreamDL-linux-x64.tar.gz`  
Распакуйте, запустите `./ustream-dl`. Нужны `libxkbcommon0 libxkbcommon-x11-0 libwayland-client0` и драйвер Vulkan
(`mesa-vulkan-drivers` или драйвер вашей видеокарты — иначе Rune перейдёт на программный рендер). `INSTALL.txt` в
архиве объясняет, как добавить пункт меню (`UstreamDL.desktop`).

## Как найти лекции

1. **Название курса** — введите в «или по названию курса», нажмите **Enter**, кликните «Открыть» у нужного курса.
2. **Ссылка** — откройте лекцию в Moodle, откройте плеер в новой вкладке, скопируйте адрес (`https://ustream.univie.ac.at/paella8/ui/watch.html?id=…`). Включите **весь курс**, чтобы получить все лекции курса.
3. **Букмарклет** — откройте `docs/bookmarklet.html`, перетащите кнопку на панель закладок. На странице Moodle со встроенной записью нажмите её — ссылка скопируется.

Простые ссылки Moodle не работают (нужен логин; приложения его не имеет и честно об этом скажет).

## Отдайте агенту

Не хочется кликать? Поручите это своему кодинг-агенту. Всё нужное лежит в **[`agent-skill/`](agent-skill/)**:

- `agent-skill/PROMPT.md` — **готовый промпт**: вставьте его Claude Code / OpenCode / Codex / Cursor первым сообщением. Агент сам спросит, какой курс, сервер, что скачивать и куда, покажет список лекций, дождётся «ок», скачает и — если попросите — сделает из субтитров транскрипты и выжимку для экзамена.
- `agent-skill/scripts/opencast-dl.py` — тот же скачиватель в виде **Python-CLI в один файл** (только стандартная библиотека, без логина): `--search "название"`, `--series <id> --all`, `--audio --subs`, `--video 1080p`, `--from/--to`, докачка.
- `agent-skill/SKILL.md` — know-how (детали API, подводные камни, пайплайн транскрипт → сигналы экзамена), чтобы поставить агенту как скилл.

Быстрый пример:

```sh
python3 agent-skill/scripts/opencast-dl.py --search "Introduction to Linear Algebra"   # найти id курса
python3 agent-skill/scripts/opencast-dl.py --all --subs --series 0362928f-…            # все транскрипты лекций (vtt)
python3 agent-skill/scripts/opencast-dl.py --all --audio --subs <url>                  # mp3 + vtt на весь курс
```

## Командная строка

У нативного приложения те же команды без окна:

```sh
ustream-dl --list <url> [--all]             # таблица лекций
ustream-dl --courses "Linear Algebra"       # поиск курсов по названию
ustream-dl --get <url> <папка> --subs       # скачать без окна (ещё --audio, --video 720p, --all)
ustream-dl --self-update                     # то же, что кнопка «Обновить»
```

## Сборка из исходников

```sh
cargo build --release
./target/release/ustream-dl                                  # открыть окно
USTREAMDL_LANG=en ./target/release/ustream-dl -- --snap out.png --scene list   # скриншот без окна
```

Rust + [Rune](https://github.com/anomalyco/rune) (зафиксированный `dev`-ревизией с соответствующим `[patch.crates-io]`), reqwest с rustls.
Релизы собирает GitHub Actions под все три платформы (`.github/workflows/release.yml`).
Для Linux нужны `libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev`. Живой сетевой тест:
`cargo test --test live -- --ignored --nocapture`.

## FAQ

- **Сколько весит?** ~18 МБ в архиве, ~44 МБ бинарник. 90-минутная лекция: ~400 МБ в 720p, ~1.5 ГБ в 1080p, ~80 МБ mp3, ~40 КБ vtt.
- **Нужен мой логин Moodle?** Нет. Приложение ходит прямо на сервер Opencast; записи в Univie читаются анонимно.
- **Список показывает 0 минут / пусто?** Вы вставили ссылку на живой трансляции курса, где записей ещё нет, или каталог захлебнулся — нажмите «Показать» ещё раз.
- **А это законно?** Скачиваются те же файлы, что стримит официальный плеер, с теми же правами доступа. Для личной учёбы.

## Лицензия

MIT — см. [LICENSE](LICENSE). UI-фреймворк Rune — MIT © Anomaly.
