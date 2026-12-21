# Браузерные движки

Профиль запускается на одном из двух движков:

| Движок | `browser` в профиле | Лицензия | Откуда берётся | Отпечаток (fingerprint) |
| --- | --- | --- | --- | --- |
| Wayfern | `wayfern` | проприетарная, условия: <https://wayfern.com/tos> | манифест `https://donutbrowser.com/wayfern.json`, загрузка с `download.wayfern.com` | генерируется движком (идентичность, локация, WebRTC) |
| Chromium | `chromium` | открытый код: BSD-3-Clause для кода Chromium плюс лицензии сторонних компонентов (полный список — `chrome://credits` в самом браузере) | снимки (snapshots) из публичного бакета `chromium-browser-snapshots` или Chromium, уже установленный на компьютере | нет: браузер показывает себя как есть |

Wayfern остаётся ровно таким, каким был: манифест, загрузка, проверка SHA-256 по
файлу `.sha256`, условия использования, `WAYFERN_TOKEN`, почасовой лимит генерации
профилей и все проверки, которые делает сам бинарник Wayfern, не изменены и для
профилей Chromium не подменяются заглушками — они просто не выполняются, потому
что относятся к Wayfern.

Google Chrome и Chrome for Testing не используются: их бинарники распространяются
не по открытой лицензии. При добавлении локального браузера приложение запускает
его с `--version` и принимает только продукт `Chromium` (например, Chromium или
ungoogled-chromium); `Google Chrome …` и `Google Chrome for Testing …` отклоняются
с кодом `CHROMIUM_LOCAL_NOT_CHROMIUM`.

## Архитектура

```
src-tauri/src/
├── browser.rs                 BrowserType { Wayfern, Chromium }, трейт Browser,
│                              WayfernBrowser / ChromiumBrowser, BrowserFactory
├── engines/
│   ├── mod.rs                 метаданные снимка для загрузчика, проверка архива,
│   │                          запись установки
│   ├── snapshots.rs           бакет: платформы, LAST_CHANGE, JSON API объектов,
│   │                          MD5 / CRC32C / SHA-256 архива
│   ├── install.rs             запись установки (engine-install.json), поиск
│   │                          исполняемого файла, подпись (codesign), хеш дерева
│   │                          файлов, регистрация локального Chromium, symlink-guard
│   ├── chromium.rs            командная строка и запуск профиля Chromium
│   ├── commands.rs            Tauri-команды менеджера движков
│   └── isolation_test.rs      #[ignore] интеграционный тест на настоящем Chromium
├── browser_runner.rs          общий путь запуска: маршрут (прокси/VPN/Xray),
│                              локальный donut-proxy, профиль, расширения;
│                              ветвление Wayfern / Chromium только там, где
│                              начинается специфика Wayfern
├── downloader.rs              одна загрузка для обоих движков (тосты прогресса);
│                              проверка: SHA-256 (Wayfern) или метаданные GCS (Chromium)
└── wayfern_manager.rs         реестр запущенных браузеров Chromium-семейства;
                               добавлен register_instance для профилей Chromium
```

Оба движка — Chromium по устройству процесса: один и тот же формат каталога
профиля, `--user-data-dir`, DevTools-протокол. Поэтому поиск процесса по
`--user-data-dir` (`find_wayfern_process_by_profile` уже узнавал имена
`chromium`/`chrome`), остановка (`Browser.close` → SIGTERM → SIGKILL), проверка
статуса, открытие URL в запущенном браузере и CDP общие. Профиль Chromium после
запуска регистрируется в том же реестре (`register_instance`), так что стоп,
статус и очистка после выхода работают одинаково.

Что выполняется только для Wayfern: выбор поддерживаемой сборки
(`on_supported_version`), генерация и применение идентичности, разрешение
локации, проверка «отпечаток против выхода прокси» (fingerprint gate),
WebRTC-выход, токен, повтор при отказе плана, пересылка условий Wayfern.

Что общее: проверка «маршрут обязателен», резолв прокси/VPN/Xray, всегда
запускаемый локальный воркер donut-proxy (SOCKS5 на 127.0.0.1), DNS-блоклист и
DNS-сервер профиля, правила обхода прокси, эфемерные и защищённые паролем
профили, восстановление старой раскладки импорта, расширения (`--load-extension`),
webhook запуска, учёт трафика.

### Запуск Chromium

`engines/chromium.rs::launch_args`:

```
--remote-debugging-port=<свободный порт>
--remote-debugging-address=127.0.0.1
--user-data-dir=<data>/profiles/<uuid>/profile   (или RAM-каталог эфемерного профиля)
--no-first-run
--no-default-browser-check
--proxy-server=socks5://127.0.0.1:<порт воркера>
--host-resolver-rules=MAP * ~NOTFOUND , EXCLUDE 127.0.0.1 , EXCLUDE localhost
--force-webrtc-ip-handling-policy=disable_non_proxied_udp
--headless=new                 (только автоматизация/API)
--disk-cache-size=1            (эфемерный профиль)
--disable-dev-shm-usage        (Linux)
--load-extension=<a>,<b>       (группа расширений)
<URL стартовых страниц>        (только то, что разбирается как URL и не начинается с «-»)
```

Весь трафик идёт в локальный воркер; с SOCKS5 Chromium передаёт прокси имена
хостов, а `--host-resolver-rules` не даёт разрешить имя локальным резолвером
(утечка DNS мимо прокси). SOCKS5 в Chromium не несёт UDP, поэтому WebRTC
ограничен проксируемым трафиком. Профиль, который указывает прокси/VPN, но не
получил апстрим, не запускается (`PROFILE_ROUTE_UNAVAILABLE`), а не уходит
напрямую.

Нет и не будет: `--wayfern-*`, `--user-agent`, `--lang`, `--window-size`,
`--disable-blink-features=AutomationControlled`, `--enable-automation`,
`--no-sandbox` и прочего, что меняет отпечаток или прячет автоматизацию —
unit-тест `nothing_spoofs_a_fingerprint_or_hides_automation` это проверяет.

### Версии и автообновление

Версия профиля Chromium — либо ревизия снимка (`1778905`), либо id локальной
установки (`local-<12 hex от SHA-256 пути>`). Обе формы проверяются перед
использованием как имя каталога (`install::is_valid_version`).

Chromium «закреплён»: приложение не переводит профили Chromium на другие сборки,
не удаляет неиспользуемые сборки Chromium и не скачивает новые ревизии само
(`BrowserType::auto_updates_profiles`, проверяется в `auto_updater.rs` и
`downloaded_browsers_registry.rs`). Новая ревизия появляется в бакете примерно
каждый час, поэтому автоматическая докачка была бы недопустимой. Обновление —
явное действие в менеджере движков.

### Менеджер движков

Настройки → «Браузерные движки» (`src/components/settings/engine-manager.tsx`).
Tauri-команды (`engines/commands.rs`, все зарегистрированы в `lib.rs` и в
`e2e/coverage-map.mjs`):

| Команда | Что делает |
| --- | --- |
| `list_browser_engines` | движки, лицензия, источник, поддержка платформы, установленные сборки и сколько профилей их используют |
| `install_engine_version` | ставит ревизию (по умолчанию — последнюю) через общий загрузчик, прогресс в тех же тостах |
| `remove_engine_version` | удаляет сборку, если её не использует ни один профиль (включая корзину); у локальной — только регистрацию |
| `check_engine_updates` | последняя ревизия в бакете против последней установленной |
| `verify_engine_version` | перепроверка установленной сборки (см. ниже) |
| `get_engine_version_info` | путь, исполняемый файл, запись установки, что браузер сообщает о себе сейчас |
| `add_local_chromium` | регистрирует Chromium с диска (исполняемый файл или `.app`) |

Для Wayfern менеджер только показывает установленные версии; установка,
удаление, проверка обновлений отвечают `ENGINE_ACTION_UNSUPPORTED` — этим
занимается штатный поток Wayfern.

В диалоге создания профиля есть переключатель «Движок». Для Chromium скрыты
выбор ОС, экран, форма отпечатка, лимит генерации и пакетное создание; если
сборки нет — кнопка «Установить последнюю». На платформе, где Wayfern
недоступен (Intel Mac), форма по умолчанию открывается на Chromium. В таблице
профилей движок виден в подсказке иконки строки, в карточке профиля — рядом с
версией.

## Источник и проверка снимков Chromium

Платформы бакета (`engines/snapshots.rs`):

| ОС/CPU приложения | Папка | Архив | Распаковывается в |
| --- | --- | --- | --- |
| macOS arm64 | `Mac_Arm` | `chrome-mac.zip` | `Chromium.app` |
| macOS x64 | `Mac` | `chrome-mac.zip` | `Chromium.app` |
| Linux x64 | `Linux_x64` | `chrome-linux.zip` | `chrome` |
| Windows x64 | `Win_x64` | `chrome-win.zip` | `chrome.exe` |

Linux arm64 и Windows arm64 браузерного архива в бакете не имеют — для них
доступен только локальный Chromium.

Порядок установки:

1. `LAST_CHANGE` платформы → ревизия. Если у этой ревизии нет архива (сборка не
   удалась), берётся ближайшая более старая из той же сотни через листинг JSON API
   (`matchGlob=**/chrome-*.zip`).
2. JSON API объекта (`storage/v1/b/chromium-browser-snapshots/o/<имя>`) →
   `size`, `md5Hash`, `crc32c`, `generation`, `mediaLink`. Без любого из двух
   хешей загрузка не начинается (`BROWSER_CHECKSUM_UNAVAILABLE`); ссылка должна
   быть `https://storage.googleapis.com/...`.
3. Загрузка по `mediaLink` с `generation=` — то есть ровно того поколения
   объекта, метаданные которого прочитаны (докачка по Range поддерживается).
4. За один проход по файлу считаются MD5, CRC32C (Castagnoli) и SHA-256;
   сравниваются размер, MD5, CRC32C. Несовпадение — архив удаляется,
   `BROWSER_CHECKSUM_MISMATCH`.
5. Распаковка общим распаковщиком. В ZIP для macOS есть символические ссылки
   внутри фреймворка; теперь они восстанавливаются как ссылки, и только если цель
   относительная и не выходит за каталог распаковки (иначе ошибка).
6. Запись `engine-install.json` рядом с файлами: ревизия, объект, generation,
   URL, размер, MD5, CRC32C, **SHA-256 архива**, SHA-256 «дерева» (каждый файл и
   каждая ссылка распакованной сборки), версия, которую сообщает браузер,
   результат проверки подписи, время. Без записи установка не считается
   завершённой.

`verify_engine_version` пересчитывает SHA-256 дерева (у локального —
SHA-256 исполняемого файла), снова читает метаданные объекта в бакете
(`match` / `changed` / `missing` / `unreachable`) и заново проверяет подпись.

### Что проверено, а что нет — честно

* Целостность: байты архива совпадают с объектом, который хранит Google Cloud
  Storage (MD5 + CRC32C от самого GCS, HTTPS до `storage.googleapis.com`).
  MD5 криптографически слаб; защиту от подмены даёт HTTPS и то, что хеши
  берутся у того же сервиса. Скомпрометированный бакет эта проверка не
  обнаружит.
* Происхождение по подписи: **не проверено**. Снимок `Mac_Arm` подписан только
  ad-hoc (linker-signed, `Signature=adhoc`, без Team ID);
  `codesign --verify --strict` на `Chromium.app` завершается ошибкой
  `code has no resources but signature indicates they must be present`.
  Снимок `Mac` (x86_64) не подписан вовсе: `code object is not signed at all`.
  Приложение показывает это как «ad-hoc подпись: происхождение не
  подтверждено» / «не подписано». На Linux и Windows подпись не проверяется
  (`not_checked`).
* После установки: любое изменение файлов сборки видно по SHA-256 дерева.

## macOS Intel (x86_64)

Проверено 21.12.2026 на Apple Silicon (macOS 27.0) с Rosetta 2
(`arch -x86_64 /usr/bin/true` → успех).

| Слой | Состояние | Что проверено |
| --- | --- | --- |
| Tauri v2 | не блокирует | `x86_64-apple-darwin` поддерживается; `minimumSystemVersion` 10.13 |
| Rust-зависимости | не блокируют | `rustup target add x86_64-apple-darwin`; `cargo check --target x86_64-apple-darwin` — успешно (без ошибок и предупреждений); `cargo build --target x86_64-apple-darwin --bin donutbrowser --bin donut-proxy` (debug) — успешно, оба файла `Mach-O 64-bit executable x86_64` |
| Запуск приложения | работает под Rosetta 2 | debug-сборка x86_64 запущена в изолированном окружении (`DONUTBROWSER_DATA_ROOT`, отдельный `HOME`/`TMPDIR`, без сети при старте): в логе `Donut started version=dev-0.38.0 os="macOS 27.0" arch=x86_64`, `Sync scheduler started`, `Main window shown` (через 4 с, т.к. фронтенд — заглушка без `pnpm build`), процесс работал ~20 с и был остановлен. На настоящем Intel Mac не проверялось |
| Wayfern | **блокирует** | в манифесте (версия 159.0.8154.61) `downloads.macos-x64 = null`; `WAYFERN_PLATFORMS` не содержит `macos-x64`, а сборку arm64 Intel-процессор не исполнит. Обойти нельзя — нужна сборка от поставщика |
| Движок Chromium | не блокирует (нативно не проверено) | в бакете есть папка `Mac` (x86_64). Интеграционный тест с `JFT_CHROMIUM_PLATFORM=Mac` скачал снимок (r1778915, r1778925; ~210 МБ), проверил размер/MD5/CRC32C, распаковал, записал установку; Chromium 162.0.8231.0 x86_64 под Rosetta 2 стартует и открывает DevTools, но страницы не загружаются (см. ниже), поэтому тест изоляции для эмулируемой сборки **не проходит**. Unit-тесты движка, собранные под `x86_64-apple-darwin` и запущенные под Rosetta (`cargo test --target x86_64-apple-darwin --lib engines::`): 25 passed, `translated=true` |
| Xray (сторонний) | исправлено | в `download-xray.mjs` добавлен `x86_64-apple-darwin` → `Xray-macos-64.zip`, SHA-256 `f5b0471d3459eff1b82e48af0aeac186abcc3298210070afbbbd8437a4e8b203`: посчитан по файлу релиза v26.3.27 и совпал со строкой `SHA2-256` в `Xray-macos-64.zip.dgst`. `node src-tauri/download-xray.mjs --target x86_64-apple-darwin` скачал и проверил архив; бинарник `Mach-O x86_64`, `xray version` → `Xray 26.3.27 … darwin/amd64` |
| donut-proxy (свой sidecar) | не блокирует | собирается под `x86_64-apple-darwin` вместе с приложением |
| Сборочная система / CI | **блокирует выпуск** | в `.github/workflows/release.yml` матрица macOS только `aarch64-apple-darwin`; шаги подписи/нотаризации и DMG привязаны к `matrix.platform == 'macos-latest'`. Нужна запись матрицы с `--target x86_64-apple-darwin` (или universal-сборка), подпись и нотаризация для неё. В этой ветке CI не менялся |

Особенность Rosetta 2. Снимок `Mac` (x86_64) на Apple Silicon (macOS 27.0)
запускается, DevTools отвечает, но GPU-процесс Chromium падает внутри Rosetta
(`assertion failed [arm_interval().contains(address)] … CodeFragmentMetadata.cpp:53`),
и ни одна страница не загружается; Chromium сам пишет в лог, что работа x64-сборки
под Rosetta «neither tested nor maintained». С `--disable-gpu` (только для
диагностики и в тесте, не в продукте) рендерится `data:`-страница, но загрузка
`http://127.0.0.1/…` всё равно не завершается (`Page.navigate` без ответа 60 с,
`--dump-dom` без вывода 50 с). Поэтому, если x86_64-сборка приложения
запущена под Rosetta (`sysctl.proc_translated = 1`), она берёт снимок `Mac_Arm`,
а не `Mac` (`snapshots::host_platform`). На настоящем Intel Mac GPU-процесс
работает нативно; это не проверялось за отсутствием такой машины.
Первый запуск x86_64-сборки под Rosetta медленный (трансляция ~200 МБ кода):
и `--version`, и DevTools могут отвечать дольше минуты.

Итог: на Intel Mac приложение может работать с движком Chromium (снимки
`Mac` или локальный Chromium); Wayfern там недоступен, пока поставщик не
выпустит сборку `macos-x64`. Для выпуска нужен CI-таргет x86_64.

## Тесты

* Unit-тесты (`cargo test --lib engines::` и смежные): разбор ревизий, сопоставление
  платформ и архивов, URL объектов, разбор метаданных GCS (отказ без хешей, с
  чужой ссылкой, с другим объектом), выбор ближайшей ревизии, MD5/CRC32C/SHA-256
  на эталонных значениях, проверка «первое несовпавшее поле», командная строка
  (прокси, DNS-правило, WebRTC, отсутствие флагов отпечатка/маскировки,
  расширения, headless, эфемерность, фильтр URL), классификация вывода
  `codesign`, symlink-guard, хеш дерева, запись установки, регистрация локального
  Chromium и отказ Google Chrome, распаковка ZIP с символическими ссылками.
* `engines::isolation_test` (`#[ignore]`, скачивает ~200 МБ):

  ```
  cargo test --lib engines::isolation_test -- --ignored --nocapture
  JFT_CHROMIUM_PLATFORM=Mac   # сборка Intel (под Rosetta 2 на Apple Silicon)
  JFT_CHROMIUM_WORKDIR=/tmp/… # сохранить архив между запусками (проверяется заново)
  JFT_CHROMIUM_REVISION=<n>   # конкретная ревизия вместо последней
  ```

  Скачивает последний снимок, проверяет MD5/CRC32C/размер, распаковывает,
  пишет запись установки, поднимает локальный HTTP-сервер, запускает два профиля
  headless одновременно с разными `--user-data-dir`, в профиле A ставит
  постоянную cookie (`Set-Cookie`) и элемент localStorage, проверяет через CDP,
  что A их видит, а B — нет (ни `document.cookie`, ни `localStorage`, ни
  `Storage.getCookies` всего браузера), затем перезапускает A и проверяет, что
  данные сохранились на диске.

  Результат 21.12.2026, macOS 27.0 arm64, `Mac_Arm` r1778905 (Chromium
  162.0.8231.0, архив 189 974 548 байт, SHA-256
  `da0ed117e8af503cdbf4fe33d3535f62af1773e99165310dcef2653b4029c5e0`):
  **passed** (дважды). A видит `jft_session=A` и `A` в localStorage, B видит
  пустую строку, `null` и пустую банку cookie; после перезапуска A данные на
  месте; все три процесса остановлены через `Browser.close` (`how=closed`).
  Подпись: ad-hoc. Для `Mac` (x86_64 под Rosetta 2) — **failed**, см. раздел про
  macOS Intel.
* E2E (`e2e/tests/browser.test.mjs`): контракт команд менеджера движков,
  регистрация локального «Chromium» и отказ «Google Chrome». Набор `e2e:browser`
  требует `WAYFERN_TEST_TOKEN` и в этой ветке не запускался.
