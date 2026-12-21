# Синхронизация с upstream (Donut Browser)

Remote `upstream` = `https://github.com/donutbrowser/donutbrowser.git`, push в него
запрещён (`git remote set-url --push upstream DISABLED_NO_PUSH_TO_UPSTREAM`).

## Процедура

```bash
git fetch upstream
git switch develop
git switch -c sync/upstream-$(date +%Y%m%d)
git merge --no-ff upstream/main
```

При конфликтах:

| Файлы | Решение |
|---|---|
| `src/i18n/locales/*.json` | Взять версию upstream (`git checkout --theirs`), затем `node scripts/jft/rebrand-locales.mjs` и заново добавить ключи JFT (`settings.deployment.*`, `about.basedOn`, новые `backendErrors.*`) — `pnpm test:i18n-parity` покажет пропуски |
| `src-tauri/tauri.conf.json` | Сохранить `productName`, `mainBinaryName`, `identifier`, `desktopTemplate` JFT |
| `src-tauri/icons/*` | Оставить иконки JFT |
| `.github/workflows/*`, `.github/scripts/*`, `.github/prompts/*`, `.github/triage/*` | Workflows upstream, удалённые в JFT (публикация в инфраструктуру вендора, AI-сервисы), остаются удалёнными: при конфликте «изменено в upstream / удалено у нас» выполните `git rm` для этих файлов. Свои workflows JFT — `lint`, `test`, `build-*`, `docker`, `release`, `dependency-review`, `upstream-check`, `codeql`, `osv` ([DEVELOPMENT.md](DEVELOPMENT.md#ci-github-actions)) |
| `README.md`, `SECURITY.md`, `CONTRIBUTING.md`, `AGENTS.md` | Оставить версии JFT; полезные технические правила upstream перенести в `AGENTS.md` вручную |
| Остальное | Обычное ручное слияние |

После слияния:

```bash
node scripts/jft/rebrand-locales.mjs --check
pnpm format && pnpm lint && pnpm test
```

Затем Pull Request `sync/upstream-*` → `develop`. Непроверенный код upstream в `main`
автоматически не попадает: workflow `upstream-check.yml` только сообщает о новых
коммитах.

## Где живут отличия JFT

- `src-tauri/src/branding.rs`, `src/lib/brand.ts` — имя продукта, каталоги, репозиторий.
- `src-tauri/src/deployment.rs` — режимы работы, отключение облака вендора.
- `scripts/jft/` — скрипты ребрендинга.
- `jft-server/`, `deploy/` — собственная серверная часть.
- `docs/` — документация JFT.
