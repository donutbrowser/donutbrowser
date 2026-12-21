import { expect, type Page, test } from "@playwright/test";
import { totpCode } from "./totp";

const ADMIN_EMAIL = process.env.E2E_ADMIN_EMAIL ?? "";
const ADMIN_PASSWORD = process.env.E2E_ADMIN_PASSWORD ?? "";
const API = process.env.E2E_API_URL ?? "";

const suffix = Date.now().toString(36);
const org = { name: `Acme ${suffix}`, slug: `acme-${suffix}` };
const owner = {
  email: `owner-${suffix}@e2e.test`,
  password: "owner password 123",
};
const manager = {
  email: `manager-${suffix}@e2e.test`,
  password: "manager password 123",
};
const SHA = "ab".repeat(32);

async function signIn(page: Page, email: string, password: string) {
  await page.goto("./");
  await expect(page).toHaveURL(/\/admin\/login/);
  await page.getByLabel("E-mail", { exact: true }).fill(email);
  await page.getByLabel("Пароль", { exact: true }).fill(password);
  await page.getByRole("button", { name: "Войти" }).click();
}

async function signOut(page: Page) {
  await page.getByRole("button", { name: "Учётная запись" }).click();
  await page.getByRole("menuitem", { name: "Выйти" }).click();
  await expect(page.getByText("Вы вышли из системы.")).toBeVisible();
}

test.describe
  .serial("admin panel", () => {
    test("super administrator: organization, user, quota, audit, release", async ({
      page,
    }) => {
      await signIn(page, ADMIN_EMAIL, ADMIN_PASSWORD);
      await expect(page.getByRole("heading", { name: "Обзор" })).toBeVisible();
      await expect(page.getByTestId("stat-organizations")).toBeVisible();
      await expect(
        page.getByTestId("service-status").getByText("PostgreSQL"),
      ).toBeVisible();
      await expect(page.getByTestId("source-link")).toHaveAttribute(
        "href",
        /^https:\/\//,
      );

      // Create an organization with its owner; it becomes the selected one.
      await page.getByRole("link", { name: "Организации" }).click();
      await page.getByRole("button", { name: "Новая организация" }).click();
      const orgDialog = page.getByRole("dialog");
      await orgDialog.getByLabel("Название", { exact: true }).fill(org.name);
      await orgDialog
        .getByLabel("Короткое имя", { exact: true })
        .fill(org.slug);
      await orgDialog.getByLabel("E-mail", { exact: true }).fill(owner.email);
      await orgDialog
        .getByLabel("Пароль", { exact: true })
        .fill(owner.password);
      await orgDialog.getByRole("button", { name: "Создать" }).click();
      await expect(
        page.getByText(`Организация «${org.name}» создана`),
      ).toBeVisible();
      await expect(
        page.getByRole("row", { name: new RegExp(org.slug) }),
      ).toContainText("выбрана");
      await expect(page.getByTestId("org-picker")).toHaveValue(/.+/);

      // A user with a role.
      await page.getByRole("link", { name: "Пользователи" }).click();
      await page.getByRole("button", { name: "Новый пользователь" }).click();
      const userDialog = page.getByRole("dialog");
      await userDialog
        .getByLabel("E-mail", { exact: true })
        .fill(manager.email);
      await userDialog.getByLabel("Имя", { exact: true }).fill("E2E Manager");
      await userDialog
        .getByLabel("Пароль", { exact: true })
        .fill(manager.password);
      await userDialog
        .getByLabel("Роль", { exact: true })
        .selectOption({ label: "Менеджер" });
      await userDialog.getByRole("button", { name: "Создать" }).click();
      await expect(
        page.getByText(`Пользователь ${manager.email} создан`),
      ).toBeVisible();
      const managerRow = page.getByRole("row", {
        name: new RegExp(manager.email),
      });
      await expect(managerRow).toContainText("Менеджер");
      await expect(
        page.getByRole("row", { name: new RegExp(owner.email) }),
      ).toContainText("Владелец организации");

      // An organization quota.
      await page.getByRole("link", { name: "Квоты" }).click();
      await page
        .getByRole("button", { name: "Изменить лимит: Профили" })
        .click();
      const quotaDialog = page.getByRole("dialog");
      await quotaDialog.getByLabel("Лимит", { exact: true }).fill("25");
      await quotaDialog.getByRole("button", { name: "Сохранить" }).click();
      await expect(page.getByText("Лимит сохранён")).toBeVisible();
      await expect(page.getByTestId("limit-profiles")).toHaveText("25");

      // The audit log has both changes.
      await page
        .getByRole("navigation")
        .getByRole("link", { name: "Журнал аудита" })
        .click();
      await page.getByLabel("Действие", { exact: true }).fill("quota.set");
      const quotaEntry = page.getByRole("row", { name: /quota\.set/ });
      await expect(quotaEntry).toHaveCount(1);
      await expect(quotaEntry).toContainText("успех");
      await expect(quotaEntry).toContainText(ADMIN_EMAIL);
      await quotaEntry.getByRole("button", { name: "Подробности" }).click();
      await expect(page.getByRole("dialog")).toContainText('"limit": 25');
      await page.keyboard.press("Escape");
      await page.getByLabel("Действие", { exact: true }).fill("user.create");
      await expect(page.getByRole("row", { name: /user\.create/ })).toHaveCount(
        1,
      );

      // Publish a release and find it in the stable feed.
      await page.getByRole("link", { name: "Обновления" }).click();
      await page.getByLabel("Версия", { exact: true }).fill("0.39.0");
      await page
        .getByLabel("Название", { exact: true })
        .fill("JFT Browser 0.39.0");
      await page.getByLabel("Описание (Markdown)").fill("## Что нового\n- e2e");
      await page.getByLabel("Имя файла").fill("JFT.Browser_0.39.0_aarch64.dmg");
      await page
        .getByLabel("Адрес загрузки")
        .fill(
          "https://downloads.example.org/v0.39.0/JFT.Browser_0.39.0_aarch64.dmg",
        );
      await page.getByLabel("Размер, байт").fill("123456789");
      await page.getByLabel("SHA-256").fill(SHA);
      await page
        .getByLabel("Платформа", { exact: true })
        .selectOption("darwin");
      await page
        .getByLabel("Архитектура", { exact: true })
        .selectOption("aarch64");
      await page
        .getByLabel("Подпись обновления")
        .fill("untrusted comment: e2e\nRWQ=");
      await page.getByRole("button", { name: "Опубликовать" }).click();
      await expect(
        page.getByText("Релиз v0.39.0 опубликован в канале stable"),
      ).toBeVisible();
      const release = page.getByTestId("release-v0.39.0");
      await expect(release).toContainText("JFT Browser 0.39.0");
      await expect(release).toContainText("JFT.Browser_0.39.0_aarch64.dmg");
      await expect(release).toContainText("SHA256SUMS.txt");

      // The dashboard counts what was created.
      await page.getByRole("link", { name: "Обзор" }).click();
      await expect(page.getByTestId("stat-users")).toContainText("2");

      await signOut(page);
    });

    test("organization owner: TOTP sign-in and forced sign-in after revocation", async ({
      page,
      request,
    }) => {
      await signIn(page, owner.email, owner.password);
      await expect(page.getByRole("heading", { name: "Обзор" })).toBeVisible();
      // Server-wide sections are hidden from an organization owner.
      await expect(page.getByRole("link", { name: "Мониторинг" })).toHaveCount(
        0,
      );
      await expect(
        page.getByRole("link", { name: "Резервные копии" }),
      ).toHaveCount(0);

      await page.getByRole("link", { name: "Настройки" }).click();
      await page.getByRole("button", { name: "Подключить TOTP" }).click();
      const secret =
        (await page.getByTestId("totp-secret").textContent())?.trim() ?? "";
      expect(secret).toMatch(/^[A-Z2-7]{32}$/);
      // The previous step's code is accepted (clock skew), leaving the current one for sign-in.
      await page.getByLabel("Код из приложения").fill(totpCode(secret, -1));
      await page.getByRole("button", { name: "Подтвердить" }).click();
      await expect(page.getByText("TOTP подключён")).toBeVisible();
      await signOut(page);

      await page.getByLabel("E-mail", { exact: true }).fill(owner.email);
      await page.getByLabel("Пароль", { exact: true }).fill(owner.password);
      await page.getByRole("button", { name: "Войти" }).click();
      await expect(
        page.getByText(
          "Введите шестизначный код из приложения-аутентификатора.",
        ),
      ).toBeVisible();
      await page.getByLabel("Код из приложения").fill("000000");
      await page.getByRole("button", { name: "Подтвердить" }).click();
      await expect(page.getByTestId("login-error")).toContainText(
        "Неверный или уже использованный код",
      );
      await page.getByLabel("Код из приложения").fill(totpCode(secret));
      await page.getByRole("button", { name: "Подтвердить" }).click();
      await expect(page.getByRole("heading", { name: "Обзор" })).toBeVisible();

      // The Super Administrator ends every session of the owner.
      const login = await request.post(`${API}/api/v1/auth/login`, {
        data: { email: ADMIN_EMAIL, password: ADMIN_PASSWORD },
      });
      expect(login.ok()).toBe(true);
      const token = (await login.json()).access_token as string;
      const headers = { authorization: `Bearer ${token}` };
      const orgs = await (
        await request.get(`${API}/api/v1/orgs`, { headers })
      ).json();
      const orgId = orgs.items.find(
        (o: { slug: string }) => o.slug === org.slug,
      ).id as string;
      const users = await (
        await request.get(
          `${API}/api/v1/orgs/${orgId}/users?q=${encodeURIComponent(owner.email)}`,
          { headers },
        )
      ).json();
      const revoked = await request.post(
        `${API}/api/v1/orgs/${orgId}/users/${users.items[0].id}/revoke-sessions`,
        {
          headers,
        },
      );
      expect(revoked.ok()).toBe(true);

      // The next request fails, the refresh is refused, and the panel asks to sign in again.
      await page.getByRole("link", { name: "Пользователи" }).click();
      await expect(page).toHaveURL(/\/admin\/login/);
      await expect(
        page.getByText("Сессия истекла. Войдите снова."),
      ).toBeVisible();
    });

    test("manager: sections follow the role", async ({ page }) => {
      await signIn(page, manager.email, manager.password);
      await expect(page.getByRole("heading", { name: "Обзор" })).toBeVisible();
      await expect(page.getByTestId("stat-users")).toContainText("Нет доступа");
      await expect(page.getByRole("link", { name: "Профили" })).toBeVisible();
      await expect(
        page
          .getByRole("navigation")
          .getByRole("link", { name: "Пользователи" }),
      ).toHaveCount(0);
      await expect(
        page
          .getByRole("navigation")
          .getByRole("link", { name: "Журнал аудита" }),
      ).toHaveCount(0);
      await page.goto("./users");
      await expect(page.getByText("Нет доступа")).toBeVisible();
      await page.goto("./quotas");
      await expect(
        page.getByRole("button", { name: "Изменить лимит: Профили" }),
      ).toHaveCount(0);
      await expect(page.getByTestId("limit-profiles")).toHaveText("25");
      // Reading sections work; changing policies needs policies.manage.
      await page.goto("./profiles");
      await expect(page.getByText("Профили не найдены")).toBeVisible();
      await page.goto("./policies");
      await expect(
        page.getByText(/Изменять политики может роль/),
      ).toBeVisible();
      await expect(page.getByRole("button", { name: "Сохранить" })).toHaveCount(
        0,
      );
      await page.goto("./tasks");
      await expect(
        page.getByText("Сейчас задачи не выполняются"),
      ).toBeVisible();
    });
  });
