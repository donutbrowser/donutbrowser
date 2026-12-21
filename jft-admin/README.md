# jft-admin

Веб-панель администратора сервера JFT Browser (`jft-server`). Что она
умеет, как устроены вход и права — `docs/ADMIN_PANEL.md`.

Лицензия: AGPL-3.0. Ссылка на исходный код — в подвале каждой страницы
(адрес из `GET /api/v1/version`, `JFT_SOURCE_URL`).

Стек: Vite 8, React 19, TypeScript 7, Tailwind CSS 4, компоненты shadcn/ui
(скопированы в `src/components/ui`, примитивы Radix), TanStack Query 5,
TanStack Table 9, Zod 4, React Router, i18next (русский по умолчанию и
английский), openapi-fetch + типы из OpenAPI (`openapi-typescript`).
Пакетный менеджер — pnpm; у `jft-admin` свой `package.json`, свой
`pnpm-lock.yaml` и свой `pnpm-workspace.yaml` (это отдельный проект, не часть
корневого workspace).

## Команды

```bash
cd jft-admin
pnpm install
pnpm dev          # http://127.0.0.1:5173/admin/, /api → $JFT_API_URL (по умолчанию http://127.0.0.1:8080)
pnpm build        # tsc --noEmit + сборка в dist/ (base /admin/)
pnpm preview      # dist/ на http://127.0.0.1:4173/admin/ с тем же прокси /api
pnpm typecheck    # tsc --noEmit
pnpm lint         # Biome (правила корневого biome.json)
pnpm format       # Biome с исправлениями
pnpm test         # Vitest: модульные тесты
pnpm e2e          # Playwright (Chromium) против настоящего jft-server, см. ниже
pnpm openapi      # cargo run -- openapi → openapi.json → src/api/schema.d.ts
```

Сервер для `pnpm dev` запускается как описано в `jft-server/README.md`
(например, `JFT_LISTEN_ADDR=127.0.0.1:8080 cargo run`). Первая учётная
запись — `jft-server create-admin --email …`.

## Типы API

`openapi.json` — снимок документа OpenAPI сервера, `src/api/schema.d.ts` —
типы, сгенерированные из него. Оба файла в репозитории. После изменения API
сервера:

```bash
pnpm openapi      # = pnpm openapi:dump && pnpm openapi:types
pnpm typecheck    # покажет места, которые нужно поправить
```

`openapi:dump` вызывает `jft-server openapi --out openapi.json` (сервер и база
не нужны). `openapi:types` запускает `openapi-typescript` 7 через `pnpm dlx`
вместе с TypeScript 5: генератору нужен программный API компилятора, которого
нет в TypeScript 7, которым проверяется проект.

## Структура

```
src/
  api/          schema.d.ts (сгенерирован), client.ts (openapi-fetch),
                auth-fetch.ts (подпись запросов, обновление токенов), session.ts
  auth/         контекст входа (/auth/me, вход, выход) и выбранная организация
  components/   ui/ (shadcn), layout/ (меню, шапка, подвал), таблица, формы, состояния
  hooks/        формы на Zod, мутации с уведомлениями, общие запросы
  i18n/         ru.ts (источник), en.ts (те же ключи — проверяет tsc и тест)
  lib/          permissions.ts (правила видимости), schemas.ts (Zod), format.ts, theme.tsx
  pages/        15 разделов и страница входа; каждый раздел — отдельный чанк
e2e/            run.mjs (окружение), admin.spec.ts (сценарии), totp.ts
```

## Правила

- Видимость разделов и кнопок — только из `lib/permissions.ts` по правам
  `GET /auth/me`; сервер проверяет всё сам. Не дублируйте проверки в
  страницах.
- Никаких придуманных чисел: значение, которого сервер не даёт, показывается
  как «Нет данных» (`NotAvailable`), отсутствие права — «Нет доступа».
- Все строки интерфейса — через `t("…")`; новый ключ добавляется в `ru.ts` и
  `en.ts` (иначе не пройдут `tsc` и `src/i18n/i18n.test.ts`).
- Цвета — только переменные темы (`bg-primary`, `text-destructive`,
  `bg-success/15` …); тёмная тема по умолчанию, светлая и системная — в шапке и
  в настройках.
- Таблицы — `components/data-table.tsx` (TanStack Table 9); постраничный вывод,
  фильтры и сортировка — на сервере там, где API это поддерживает
  (организации, пользователи, профили, журнал аудита).

## Сквозной тест

```bash
pnpm e2e                 # собирает jft-server и панель
node e2e/run.mjs --no-build
```

`e2e/run.mjs`:

1. создаёт кластер PostgreSQL в `/tmp/jfta-*` на свободном порту (только
   Unix-сокет; бинарники — `JFT_PG_BIN`, по умолчанию
   `/opt/homebrew/opt/postgresql@17/bin`);
2. собирает `jft-server`, выполняет `migrate` и `create-admin` (случайный
   пароль), запускает сервер на `127.0.0.1`;
3. собирает панель и запускает `vite preview` с прокси `/api`;
4. запускает Playwright (Chromium, без системного прокси);
5. останавливает всё и удаляет кластер — и при ошибке, и по Ctrl-C.

Нужны Rust, `openssl` и браузер Playwright: `pnpm exec playwright install chromium`.

## Продакшн

`Dockerfile` собирает `dist/` и кладёт его в образ `caddy:2`
(`/srv/admin`). Этот образ (`jft-caddy:local`) — сервис `caddy` в
`deploy/docker-compose.production.yml`; `deploy/Caddyfile` отдаёт панель по
`https://<JFT_DOMAIN>/admin/` (SPA: неизвестные пути → `index.html`, CSP
`default-src 'self'`, кэширование `assets/` навсегда, `index.html` — без
кэша), всё остальное проксирует в jft-server. Подробнее —
`docs/DEPLOYMENT.md`, раздел «Админ-панель».
