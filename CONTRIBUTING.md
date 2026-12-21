# Участие в разработке JFT Browser

Вклад приветствуется. Перед крупным изменением откройте issue и обсудите его с
сопровождающими: так меньше шансов сделать работу, которая не войдёт.

Ошибку или уязвимость в коде, который JFT не менял, полезно сообщить и в
upstream — [Donut Browser](https://github.com/donutbrowser/donutbrowser).
Уязвимости — только закрыто, см. [SECURITY.md](SECURITY.md).

## Политика использования AI

AI может писать ваш код. Говорить за вас и быть соавтором он не может.

- **Всегда сообщайте об использовании AI.** В шаблоне pull request два варианта,
  отметить нужно ровно один. PR, где не отмечено ничего, отмечены оба или раздел
  удалён, сопровождающие закрывают. В issue тот же вопрос.
- **Никаких AI-соавторов.** Коммит с трейлером `Co-Authored-By:`, называющим
  AI-инструмент, или строкой «Generated with …» не принимается. Уберите их до
  отправки (`git commit --amend` или rebase); многие агенты добавляют их по
  умолчанию.
- **Пишите своими словами.** Сообщения коммитов, описание PR и ответы в ревью
  должны быть вашими. Неидеальный язык — нормально; длинный, равномерно
  уверенный текст от модели отнимает у ревьюера время.

Сообщение об использовании AI никогда не ставится вам в минус. PR закрывают за
то, что это скрыли.

## Лицензия вклада

JFT Browser — производная работа от Donut Browser под **AGPL-3.0**. Отправляя
вклад, вы лицензируете его на тех же условиях (AGPL-3.0). Сохраняйте
уведомления об авторских правах upstream и атрибуцию Donut Browser; не
добавляйте код, который обходит ограничения проприетарных компонентов третьих
сторон (Wayfern). Подробно — [docs/LICENSES.md](docs/LICENSES.md).

`CONTRIBUTOR_LICENSE_AGREEMENT.md` — соглашение проекта Donut Browser. Оно
касается вкладов в upstream, а не в JFT.

## Перед началом

- Поищите открытые issues и PR по теме.
- Убедитесь, что никто уже не делает то же самое.
- Проверьте, что изменение вписывается в [ROADMAP.md](ROADMAP.md) и
  [TODO.md](TODO.md).

## Окружение

Инструменты, команды и тесты — [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md). Коротко:

```bash
git clone https://github.com/JFT-git/donutbrowser.git
cd donutbrowser
git switch develop
git switch -c feature/my-change
pnpm install
pnpm tauri dev
```

Нужны Node.js (`.node-version`), pnpm (`packageManager` в `package.json`), Rust
stable и [системные зависимости Tauri 2](https://v2.tauri.app/start/prerequisites/).
Nix flake (`nix develop`, `nix run .#setup`) остался от upstream и для JFT не
проверялся.

## Проверки

Перед каждым коммитом:

```bash
pnpm format && pnpm lint && pnpm test
node scripts/jft/rebrand-locales.mjs --check
```

Если менялся `jft-server`:

```bash
cd jft-server && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

Тесты `jft-server` требуют PostgreSQL 17 (`jft-server/README.md`). Если менялись
workflows — `actionlint` и `zizmor .github/workflows .github/actions`.

CI (`lint.yml`, `test.yml`, `dependency-review.yml`, `codeql.yml`) запускается на
каждый PR в `develop` и `main`.

## Правила

- Ветка для PR — `develop`. `main` получает `develop` перед релизом.
- Сообщение коммита — одна строка `<type>: <summary>` короче 30 символов, без
  описания и трейлеров (типы: feat, fix, refactor, perf, test, docs, chore, ci,
  build, style, revert).
- Переводы: любой текст интерфейса — во все 11 файлов `src/i18n/locales/`;
  после слияния локалей upstream запускайте `scripts/jft/rebrand-locales.mjs`.
- Бренд: имя продукта и адреса — только через `src-tauri/src/branding.rs` и
  `src/lib/brand.ts`.
- Ошибки команд Tauri — JSON-коды (`{ "code": "…" }`) с переводом, не текст.
- Цвета — только переменные темы (`src/lib/themes.ts`), не классы вида
  `text-red-500`.
- Lock-файлы (`pnpm-lock.yaml`, `Cargo.lock`) меняйте, только если цель PR —
  обновить зависимости.
- Отличия от upstream держите в модулях JFT, чтобы слияния оставались
  небольшими ([docs/UPSTREAM_SYNC.md](docs/UPSTREAM_SYNC.md)).
- Документация для людей — на русском; код, комментарии, строки журнала — на
  английском. Пишите, что проверено, а что нет.

Подробные технические правила — `AGENTS.md`.

## Pull request

- Заполните шаблон: какое issue закрывает, как проверить, раздел об AI.
- Ссылайтесь на issues (`Fixes #123`, `Refs #123`).
- Для изменений интерфейса приложите скриншоты или видео.
- Включите «Allow edits from maintainers».
