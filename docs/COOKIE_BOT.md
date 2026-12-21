# Cookie Bot: тестирование сессий

Cookie Bot в JFT Browser — локальный инструмент **функционального тестирования**
браузерных сессий на ваших собственных ресурсах или ресурсах, которые вам явно
разрешено тестировать, а также на встроенном тестовом сервере. Он проверяет, как
браузер создаёт, хранит, отправляет и удаляет cookie, как работают вход и выход,
и что профили изолированы друг от друга.

Чего Cookie Bot **не делает** и не будет делать: «прогрев» аккаунтов, накрутку
активности, имитацию поведения человека, скрытие автоматизации или подмену
отпечатка, обход CAPTCHA. Браузер запускается как есть, шаги выполняются
напрямую (`element.click()`, установка значения поля), без задержек «под
человека».

Облачный Cookie Bot исходного Donut Browser (прогрев профилей в облаке
производителя: `src-tauri/src/cookie_bot.rs`, `src/components/cookie-bot-*.tsx`)
в JFT не используется: его файлы остались в дереве, но пункт «Cookie Bot» в
боковой панели открывает новый локальный модуль `session_tests`.

## Архитектура

```
src-tauri/src/session_tests/
├── mod.rs              состояние, очередь, планировщик, Tauri-команды
├── allowlist.rs        разбор и сопоставление разрешённых доменов, решение по запросу/редиректу
├── browser.rs          мультиплексный CDP-клиент, страж (Fetch) и страница, которой управляют шаги
├── executor.rs         выполнение шагов сценария в браузере профиля; пауза/стоп
├── runner.rs           задание: профили группы с лимитом параллельности, повторы, лимит времени
├── host.rs             запуск профилей приложения (обычный путь запуска) и временных профилей Chromium
├── scenario.rs         формат сценария, валидация, плейсхолдеры, встроенные сценарии
├── schedule.rs         расписание (интервал / ежедневно) и расчёт следующего запуска
├── store.rs            задачи, сценарии, история, настройки: JSON в каталоге данных
├── report.rs           статистика и экспорт JSON / CSV / HTML
├── test_server.rs      встроенный тестовый веб-сервер (axum, 127.0.0.1, случайный порт)
├── model.rs            модель результатов (без поля для значения cookie)
└── integration_test.rs #[ignore] тест на настоящем Chromium

src/components/session-tests/   страница (8 вкладок), редакторы задачи и сценария, детали запуска
src/hooks/use-session-tests.ts  загрузка данных, подписка на событие session-tests-changed
src/lib/session-tests.ts        типы, вызовы команд, подписи статусов
```

## Задачи

| Поле | Значение |
| --- | --- |
| `name` | имя задачи (до 100 символов) |
| `target` | `{ "kind": "profile", "id": "<uuid>" }` или `{ "kind": "group", "id": "<id группы>" }` |
| `allowed_domains` | список разрешённых доменов (до 100), см. ниже |
| `scenario_id` | встроенный (`builtin:<id>`) или пользовательский сценарий |
| `schedule` | `{ "kind": "manual" }`, `{ "kind": "interval", "minutes": 5..10080 }`, `{ "kind": "daily", "hour": 0..23, "minute": 0..59 }` |
| `concurrency` | сколько профилей группы выполняется одновременно (1–8) |
| `retries` | повторы после **технической** ошибки (0–5); непройденная проверка не повторяется |
| `time_limit_secs` | лимит времени на одну попытку (10–3600 с); пауза в лимит не засчитывается |
| `headless` | запускать браузер без окна |

Запуск: очередь → не более `max_parallel_jobs` заданий одновременно (настройка,
1–8). Задание можно приостановить (пауза наступает на границе шага),
продолжить и остановить; задание в очереди при остановке завершается сразу.
Задача, у которой уже есть задание в очереди или в работе, повторно не
ставится (`SESSION_TEST_BUSY`).

Профиль запускается **обычным путём запуска приложения**
(`launch_browser_profile_impl` с `LaunchOptions::automation`): с его прокси,
VPN, DNS-правилами и расширениями, на `about:blank`. Если профиль уже открыт
человеком, задание завершается с `SESSION_TEST_PROFILE_RUNNING`. Поддерживаются
профили на движках семейства Chromium (Chromium и Wayfern).

## Разрешённые домены

Запись — точный хост или маска поддоменов, при необходимости с портом:

| Запись | Что разрешает |
| --- | --- |
| `example.com` | только `example.com` (любой порт) |
| `*.example.com` | любые поддомены любой глубины, **но не** сам `example.com` |
| `example.com:8443` | только этот порт (для `https://example.com` порт — 443) |
| `пример.рф` | сравнивается в punycode: `xn--e1afmkfd.xn--p1ai` |
| `10.0.0.5`, `[::1]:8080`, `2001:db8::1` | IP-адрес (с портом или без) |

Схема `http(s)://` и завершающий `/` в записи отбрасываются; путь, `@`,
пробелы, `*` и `*.com` (маска над одним уровнем) отклоняются с кодом
`SESSION_TEST_INVALID`. Встроенный тестовый сервер (`127.0.0.1:<порт>` и
`localhost:<порт>`, только его порт) разрешён всегда, поэтому список может быть
пустым для встроенных сценариев. При сохранении задачи все URL, которые
открывает сценарий, проверяются по списку (`host_not_allowed`).

### Как список применяется

К каждому браузеру задания подключается страж (`browser.rs`):

1. `Target.setAutoAttach { autoAttach, waitForDebuggerOnStart, flatten }` на
   уровне браузера: каждая новая вкладка, всплывающее окно, фрейм другого
   сайта и воркер подключаются и **ставятся на паузу** до включения перехвата.
2. В каждой такой сессии `Fetch.enable` с шаблоном `*` на стадии запроса, затем
   `Runtime.runIfWaitingForDebugger`.
3. Каждый `Fetch.requestPaused` решается функцией
   `allowlist::decide_request`: разрешённый запрос продолжается
   (`Fetch.continueRequest`), остальные завершаются
   `Fetch.failRequest { errorReason: "BlockedByClient" }` и записываются как
   нарушение (хост, схема, порт, причина, тип ресурса, номер шага, признак
   редиректа).
4. Каждый шаг редиректа приходит как отдельный приостановленный запрос и
   проверяется сам по себе: разрешённый сайт не может перенаправить браузер на
   хост вне списка.

Схемы `about:`, `data:`, `blob:`, `chrome:`, `chrome-extension:`, `devtools:`
сети не касаются и разрешены; `file:`, `ftp:` и прочие блокируются. Если
перехват для страницы или фрейма включить не удалось, задание завершается
технической ошибкой, а не продолжает работу без стража.

## Встроенный тестовый сервер

`test_server.rs`, axum на `127.0.0.1:0`. Отвечает только на заголовок `Host`
`127.0.0.1:<порт>` или `localhost:<порт>` (защита от DNS rebinding), остальным
— `421`. Все cookie сервера называются `jft_ct_*` и получают случайное значение.

| Путь | Назначение |
| --- | --- |
| `/cookies/set?name=jft_ct_x&max_age=&expires=past\|future&secure=1&httponly=1&samesite=strict\|lax\|none&domain=&path=` | одна cookie с заданными атрибутами (имя только с префиксом `jft_ct_`, атрибуты без `;`) |
| `/cookies/matrix` | 48 cookie: время жизни (сессия / Max-Age / Expires) × Secure × HttpOnly × SameSite (нет / Strict / Lax / None); `None` без `Secure` браузер отвергает — это тоже проверяется |
| `/cookies/samesite` | `jft_ct_ss_strict`, `_lax`, `_none` (Secure), `_default` |
| `/echo`, `/scoped/echo` | список **имён** полученных cookie (`li[data-cookie-name]`), значения не выводятся |
| `/echo.json` | то же в JSON, с CORS только для `http://localhost:<порт>` |
| `/cross/fetch`, `/cross/link` | межсайтовый запрос с учётными данными и межсайтовая ссылка (`localhost` → `127.0.0.1`) |
| `/consent`, `/consent/accept`, `/consent/reject` | баннер согласия; аналитическая cookie только после принятия |
| `/login` (GET/POST), `/account`, `/logout` | вход и выход тестового пользователя `jft-tester`; пароль создаётся при каждом запуске приложения и подставляется через `{{test_password}}` |
| `/redirect/in`, `/redirect/out` | редирект внутри сервера и редирект на `http://cookie-bot-blocked.invalid/landing` |

## Сценарии

Сценарий — JSON (поля `deny_unknown_fields`, ошибки указывают путь, например
`steps[3].selector`):

```json
{
  "name": "Вход и сохранение сессии",
  "description": "Проверка cookie входа на стенде",
  "steps": [
    { "type": "navigate", "url": "https://staging.example.com/login" },
    { "type": "fill", "selector": "#email", "value": "qa@example.com" },
    { "type": "fill", "selector": "#password", "value": "…" },
    { "type": "click", "selector": "button[type=submit]" },
    { "type": "assert_logged_in", "url": "https://staging.example.com/account", "selector": ".user-menu" },
    { "type": "expect_cookie", "name": "sid", "secure": true, "http_only": true, "same_site": "lax",
      "expires_in": { "min_secs": 3000, "max_secs": 90000 } },
    { "type": "restart_browser" },
    { "type": "assert_logged_in", "url": "https://staging.example.com/account", "selector": ".user-menu" }
  ]
}
```

| Шаг | Поля |
| --- | --- |
| `navigate` | `url` |
| `click` | `selector` (ждёт навигацию, если клик её начал) |
| `fill` | `selector`, `value` |
| `wait` | `ms` (≤ 60000) и/или `selector` (ждать появления, по умолчанию 10 с) |
| `expect_cookie` | `name`; необязательно `domain`, `path`, `secure`, `http_only`, `same_site` (`strict`/`lax`/`none`/`unspecified`), `session`, `host_only`, `expires_in {min_secs,max_secs}`, `js_visible` |
| `expect_no_cookie` | `name`, необязательно `domain` |
| `expect_element` | `selector`, `present` (по умолчанию `true`) |
| `clear_cookies` | `names` (необязательно) — удаляет только cookie разрешённых доменов и `jft_ct_*` тестового сервера, никогда чужие |
| `restart_browser` | — (проверка сохранения на диске) |
| `logout` | `selector` или `url` |
| `assert_logged_in` / `assert_logged_out` | `url` (необязательно), `selector` элемента, видимого только при входе |
| `check_isolation` | `url`, `cookie`, `other_profile_id`; без профиля — временный пустой профиль Chromium, только для тестового сервера |
| `expect_blocked` | `url`; шаг пройден, только если страж что-то заблокировал |

Плейсхолдеры: `{{server}}` = `http://127.0.0.1:<порт>`, `{{server_alt}}` =
`http://localhost:<порт>` (другой сайт), `{{test_user}}`, `{{test_password}}`.
В URL запрещены схемы кроме http/https и учётные данные (`user:pass@`).

### Встроенные сценарии

| id | Что проверяет |
| --- | --- |
| `builtin:cookie_creation` | матрица атрибутов: Secure/HttpOnly/SameSite/срок сохраняются; `SameSite=None` без `Secure` отвергается |
| `builtin:persistence_restart` | постоянная cookie переживает перезапуск, сессионная — нет |
| `builtin:expiry` | `Max-Age=2` истекает, `Expires` в прошлом не сохраняется, в будущем — сохраняется |
| `builtin:secure` | `Secure` сохраняется; на loopback cookie отправляется (loopback — защищённый контекст) |
| `builtin:http_only` | HttpOnly-cookie не видна в `document.cookie`, но приходит на сервер |
| `builtin:same_site` | межсайтовый fetch: Strict/Lax/без атрибута не отправляются; межсайтовая ссылка: Lax/None/без атрибута — да, Strict — нет |
| `builtin:domain` | cookie без `Domain` остаётся на своём хосте, чужой `Domain` отвергается |
| `builtin:path` | cookie с `Path=/scoped` отправляется только под `/scoped` |
| `builtin:consent` | без согласия и после отказа нет аналитической cookie, после принятия — есть |
| `builtin:clear_cookies` | очистка удаляет cookie из хранилища и из запросов |
| `builtin:auth_persistence` | cookie входа HttpOnly/Lax/срок 1 ч, вход сохраняется после перезапуска |
| `builtin:session_end` | выход завершает сессию и удаляет cookie |
| `builtin:isolation` | cookie одного профиля не видна в другом |
| `builtin:allowlist_redirect` | редирект внутри списка работает, редирект и запрос за его пределы блокируются |

## Результаты, отчёты, статистика

Для каждого профиля хранятся статус, число попыток, шаги (тип, метка, статус,
длительность, причина неудачи, наблюдённые cookie) и нарушения списка доменов.

**Значения cookie не хранятся и не экспортируются**: в `ObservedCookie` просто
нет поля для значения (из ответа CDP читаются только имя и атрибуты), видимость
из скрипта проверяется в самой странице, наружу уходят только имена. Метка шага
`fill` — только селектор, без значения; URL в метках и отчётах — без query,
фрагмента и учётных данных. Тест `report::tests::no_export_carries_a_value…` и
интеграционный тест проверяют это для всех трёх форматов, интеграционный — по
всем значениям, которые реально выдал тестовый сервер, и по паролю.

Экспорт: JSON (вся модель), CSV (строка на шаг; поля с `= + - @` в начале
экранируются от формул), HTML (самодостаточная страница, всё экранировано).
Статистика: всего задач, активных, выполняется/в очереди, завершённых,
пройденных, с ошибками, средняя длительность, пройдено/не пройдено проверок,
число блокировок.

После каждого задания из профиля удаляются cookie `jft_ct_*` с
`127.0.0.1`/`localhost`, чтобы в настоящем профиле не оставалось следов
тестового сервера.

## Расписание

`interval` — через N минут после предыдущего срабатывания; `daily` — в
локальное время. Время, пропущенное переходом на летнее время, срабатывает в
первую существующую минуту после него; повторяющееся время — в первый раз.
Планировщик проверяет задачи раз в 20 с, пока приложение открыто; пропущенный
пока приложение было закрыто запуск выполняется один раз при открытии.
Приостановленная задача по расписанию не запускается.

## Хранение

`<каталог данных>/session_tests/`: `tasks.json`, `scenarios.json`
(пользовательские), `runs.json` (история, по умолчанию 200 завершённых),
`settings.json`. Запись атомарная (`app_dirs::write_private`: временный файл,
`fsync`, переименование, права `0600`). Повреждённый файл переименовывается в
`*.corrupt-<время>`, модуль стартует с пустыми данными. Задания, прерванные
закрытием приложения, при следующем запуске помечаются ошибкой
`SESSION_TEST_INTERRUPTED`.

## Tauri-команды

`list_session_tasks`, `save_session_task`, `delete_session_task`,
`set_session_task_paused`, `list_session_scenarios`, `save_session_scenario`,
`delete_session_scenario`, `run_session_task`, `pause_session_run`,
`resume_session_run`, `stop_session_run`, `list_session_runs`,
`clear_session_runs`, `get_session_test_stats`, `export_session_report`,
`get_session_test_settings`, `save_session_test_settings`,
`get_session_test_server`. Ошибки — JSON `{code, params}`:
`SESSION_TEST_INVALID {field, reason}`, `SESSION_TEST_NOT_FOUND {kind}`,
`SESSION_TEST_BUSY`, `SESSION_TEST_PROFILE_RUNNING`,
`SESSION_TEST_ENGINE_UNSUPPORTED`, `SESSION_TEST_SCRATCH_UNAVAILABLE`,
`SESSION_TEST_BROWSER_FAILED`, `SESSION_TEST_SERVER_FAILED`,
`SESSION_TEST_STORAGE_FAILED`, `SESSION_TEST_EXPORT_FAILED`,
`SESSION_TEST_TIME_LIMIT`, `SESSION_TEST_INTERRUPTED`. После изменений
отправляется событие `session-tests-changed`.

Журнал: `Session test run queued|finished run=<id> task=<id> …`,
`Session test profile run failed profile=<uuid> …`; URL, хосты, значения
cookie и введённые значения в журнал не пишутся.

## Тесты

```bash
# модульные: allowlist (маски, IDN, порты, IP), решение по редиректам,
# валидация сценариев, редактирование отчётов, расписание, хранилище,
# очередь/повторы/лимит времени, тестовый сервер
cargo test --lib session_tests

# на настоящем Chromium (скачивает снимок ~200 МБ):
# все встроенные сценарии, блокировка редиректа, негативные проверки,
# групповое задание через runner, отчёты без значений
cargo test --lib session_tests -- --ignored --nocapture
```

`JFT_CHROMIUM_WORKDIR=<каталог>` сохраняет загрузку между запусками,
`JFT_CHROMIUM_REVISION=<n>` фиксирует ревизию.

## Ограничения

- Атрибут `Domain` на loopback проверяется только как «cookie хоста не уходит
  на другой хост» и «чужой Domain отвергается»: общий домен для поддоменов
  требует настоящего домена — используйте пользовательский сценарий на своём
  стенде.
- На `http://127.0.0.1`/`localhost` браузер считает контекст защищённым, поэтому
  отказ в `Secure` на незащищённом HTTP встроенными сценариями не проверяется.
- Межсайтовая отправка `SameSite=None` во fetch зависит от политики сторонних
  cookie браузера и встроенным сценарием не утверждается (проверяется
  межсайтовая навигация).
- Страж подключается после старта браузера: страницы, которые профиль
  восстановил при запуске до подключения, могли успеть загрузиться. Запуск в
  режиме автоматизации открывает только `about:blank`.
- Запросы самого процесса браузера (обновление компонентов и т. п.) не
  проходят через страницы и Fetch-перехватом не видны.
- Временный профиль для `check_isolation` требует установленного Chromium
  (для профилей Wayfern) или явного `other_profile_id`.
