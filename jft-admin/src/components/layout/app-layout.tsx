import { useQuery } from "@tanstack/react-query";
import { LogOut, Menu, UserRound } from "lucide-react";
import { Suspense, useState } from "react";
import { useTranslation } from "react-i18next";
import { NavLink, Outlet, useLocation } from "react-router";
import { api, call } from "@/api/client";
import { useAuth, useMe } from "@/auth/auth";
import { useOrg } from "@/auth/org";
import { ErrorBoundary } from "@/components/error-boundary";
import { LoadingBlock } from "@/components/states";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { NativeSelect } from "@/components/ui/native-select";
import { LANGUAGES, type Language, setLanguage } from "@/i18n";
import { visibleSections } from "@/lib/permissions";
import { type ThemePreference, useTheme } from "@/lib/theme";
import { cn } from "@/lib/utils";
import { SECTION_ICONS } from "./nav-icons";
import { roleLabel } from "./role-label";

/** AGPL-3.0 §13: where the users of this service get its source code. */
export const DEFAULT_SOURCE_URL = "https://github.com/JFT-git/donutbrowser";

function Sidebar({ onNavigate }: { onNavigate?: () => void }) {
  const { t } = useTranslation();
  const me = useMe();
  return (
    <nav
      aria-label={t("layout.navigation")}
      className="flex flex-col gap-0.5 p-3"
    >
      {visibleSections(me).map((section) => {
        const Icon = SECTION_ICONS[section.id];
        return (
          <NavLink
            key={section.id}
            to={section.path}
            end={section.path === "/"}
            onClick={onNavigate}
            className={({ isActive }) =>
              cn(
                "flex items-center gap-2.5 rounded-md px-3 py-2 text-sm transition-colors",
                isActive
                  ? "bg-accent text-accent-foreground font-medium"
                  : "text-muted-foreground hover:bg-accent/60 hover:text-foreground",
              )
            }
          >
            <Icon className="size-4" />
            {t(`nav.${section.id}`)}
          </NavLink>
        );
      })}
    </nav>
  );
}

function OrgPicker() {
  const { t } = useTranslation();
  const { orgId, org, orgs, canSwitch, setOrgId } = useOrg();
  if (!canSwitch) {
    return org ? (
      <span
        className="text-muted-foreground truncate text-sm"
        data-testid="current-org"
      >
        {org.name}
      </span>
    ) : null;
  }
  return (
    <div className="w-56">
      <NativeSelect
        aria-label={t("layout.organization")}
        value={orgId ?? ""}
        onChange={(e) => setOrgId(e.target.value || null)}
        data-testid="org-picker"
      >
        <option value="">{t("layout.noOrgSelected")}</option>
        {orgs.map((o) => (
          <option key={o.id} value={o.id}>
            {o.name} ({o.slug})
          </option>
        ))}
      </NativeSelect>
    </div>
  );
}

function Preferences() {
  const { t, i18n } = useTranslation();
  const { preference, setPreference } = useTheme();
  return (
    <div className="flex items-center gap-2">
      <div className="w-28">
        <NativeSelect
          aria-label={t("layout.theme")}
          value={preference}
          onChange={(e) => setPreference(e.target.value as ThemePreference)}
        >
          <option value="dark">{t("layout.themeDark")}</option>
          <option value="light">{t("layout.themeLight")}</option>
          <option value="system">{t("layout.themeSystem")}</option>
        </NativeSelect>
      </div>
      <div className="w-28">
        <NativeSelect
          aria-label={t("layout.language")}
          value={i18n.language}
          onChange={(e) => setLanguage(e.target.value as Language)}
        >
          {LANGUAGES.map((l) => (
            <option key={l} value={l}>
              {t(`layout.languages.${l}`)}
            </option>
          ))}
        </NativeSelect>
      </div>
    </div>
  );
}

function UserMenu() {
  const { t } = useTranslation();
  const me = useMe();
  const { logout } = useAuth();
  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button variant="ghost" size="sm" aria-label={t("layout.account")}>
          <UserRound />
          <span className="hidden max-w-48 truncate sm:inline">{me.email}</span>
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end">
        <DropdownMenuLabel>
          <div className="truncate">{me.display_name || me.email}</div>
          <div className="text-muted-foreground text-xs font-normal">
            {roleLabel(t, me.role)}
          </div>
        </DropdownMenuLabel>
        <DropdownMenuSeparator />
        <DropdownMenuItem onSelect={() => void logout()}>
          <LogOut /> {t("layout.signOut")}
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

export function Footer() {
  const { t } = useTranslation();
  const version = useQuery({
    queryKey: ["version"],
    queryFn: () => call(api.GET("/api/v1/version")),
    staleTime: Number.POSITIVE_INFINITY,
    retry: false,
  });
  const source = version.data?.source_url ?? DEFAULT_SOURCE_URL;
  return (
    <footer className="text-muted-foreground flex flex-wrap items-center gap-x-4 gap-y-1 border-t px-6 py-3 text-xs">
      <span>
        JFT Admin {__APP_VERSION__}
        {version.data ? ` · jft-server ${version.data.version}` : ""}
      </span>
      <span>{t("layout.license")}</span>
      <a
        href={source}
        target="_blank"
        rel="noreferrer noopener"
        className="hover:text-foreground underline underline-offset-4"
        data-testid="source-link"
      >
        {t("layout.sourceCode")}
      </a>
    </footer>
  );
}

export function AppLayout() {
  const { t } = useTranslation();
  const location = useLocation();
  const [menuOpen, setMenuOpen] = useState(false);
  return (
    <div className="flex min-h-svh">
      <aside className="bg-sidebar hidden w-60 shrink-0 border-r md:block">
        <div className="flex h-14 items-center border-b px-5 font-semibold tracking-tight">
          {t("nav.title")}
        </div>
        <Sidebar />
      </aside>
      {menuOpen ? (
        <div className="fixed inset-0 z-40 md:hidden">
          <button
            type="button"
            aria-label={t("common.close")}
            className="absolute inset-0 bg-black/50"
            onClick={() => setMenuOpen(false)}
          />
          <aside className="bg-sidebar relative z-10 h-full w-64 border-r">
            <div className="flex h-14 items-center border-b px-5 font-semibold">
              {t("nav.title")}
            </div>
            <Sidebar onNavigate={() => setMenuOpen(false)} />
          </aside>
        </div>
      ) : null}
      <div className="flex min-w-0 flex-1 flex-col">
        <header className="flex h-14 items-center gap-3 border-b px-4 md:px-6">
          <Button
            variant="ghost"
            size="icon"
            className="md:hidden"
            aria-label={t("layout.menu")}
            onClick={() => setMenuOpen(true)}
          >
            <Menu />
          </Button>
          <OrgPicker />
          <div className="ml-auto flex items-center gap-2">
            <div className="hidden lg:block">
              <Preferences />
            </div>
            <UserMenu />
          </div>
        </header>
        <main className="flex-1 p-4 md:p-6">
          <ErrorBoundary resetKey={location.pathname}>
            <Suspense fallback={<LoadingBlock />}>
              <Outlet />
            </Suspense>
          </ErrorBoundary>
        </main>
        <Footer />
      </div>
    </div>
  );
}
