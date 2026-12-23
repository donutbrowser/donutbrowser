import { invoke } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import type { TFunction } from "i18next";
import { useCallback, useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { LuGlobe, LuRefreshCw, LuSearch } from "react-icons/lu";
import { FlagIcon } from "@/components/flag-icon";
import { LoadingButton } from "@/components/loading-button";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { ScrollArea } from "@/components/ui/scroll-area";
import {
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { parseBackendError, translateBackendError } from "@/lib/backend-errors";
import { showErrorToast, showSuccessToast } from "@/lib/toast-utils";
import { cn } from "@/lib/utils";
import type {
  NordVpnCatalog,
  NordVpnCountry,
  NordVpnDetection,
  NordVpnImportResult,
  NordVpnImportServer,
  NordVpnServer,
  NordVpnTestResult,
} from "@/types";

const NORDVPN_CREDENTIALS_URL =
  "https://my.nordaccount.com/dashboard/nordvpn/manual-configuration/service-credentials/";

interface NordVpnDialogProps {
  isOpen: boolean;
  onClose: () => void;
}

function initialCountryCode(catalog: NordVpnCatalog): string {
  const codes = new Set(catalog.countries.map((country) => country.code));
  const language = typeof navigator === "undefined" ? "" : navigator.language;
  const region = language.split("-")[1]?.toUpperCase();
  for (const candidate of [region, "US", catalog.countries[0]?.code]) {
    if (candidate && codes.has(candidate)) {
      return candidate;
    }
  }
  return "";
}

function serverMatchesQuery(server: NordVpnServer, query: string): boolean {
  if (!query) return true;
  return [
    server.server,
    server.name,
    server.hostname,
    server.proxy_host,
    server.city ?? "",
    server.country,
    server.country_code,
  ].some((field) => field.toLowerCase().includes(query));
}

function NordVpnServerRow({
  server,
  checked,
  disabled,
  onToggle,
}: {
  server: NordVpnServer;
  checked: boolean;
  disabled: boolean;
  onToggle: (server: NordVpnServer) => void;
}) {
  const { t } = useTranslation();
  return (
    <label className="flex cursor-pointer items-center gap-3 rounded-md px-2 py-2 text-sm hover:bg-foreground/5">
      <input
        type="checkbox"
        checked={checked}
        disabled={disabled}
        aria-label={t("proxies.nordvpn.server.selectLabel", {
          server: server.server,
        })}
        onChange={() => onToggle(server)}
        className="size-4 shrink-0 cursor-pointer accent-primary disabled:cursor-not-allowed disabled:opacity-50"
      />
      <span className="min-w-0 flex-1">
        <span className="flex items-center justify-between gap-3">
          <span className="truncate font-medium">{server.server}</span>
          <span className="shrink-0 text-xs text-muted-foreground">
            {t("proxies.nordvpn.catalog.load", { load: server.load })}
          </span>
        </span>
        <span className="block truncate text-xs text-muted-foreground">
          {server.city ? `${server.city} · ` : ""}
          {server.proxy_host}
        </span>
      </span>
    </label>
  );
}

function detectionSourceLabel(
  t: TFunction,
  detection: NordVpnDetection,
): string {
  if (detection.credentials_source === "environment") {
    return t("proxies.nordvpn.detect.usingEnv");
  }
  if (detection.credentials_source === "saved") {
    return t("proxies.nordvpn.detect.usingSaved");
  }
  return t("proxies.nordvpn.detect.noCredentials");
}

export function NordVpnDialog({ isOpen, onClose }: NordVpnDialogProps) {
  const { t } = useTranslation();
  const [detection, setDetection] = useState<NordVpnDetection | null>(null);
  const [detectionError, setDetectionError] = useState(false);
  const [catalog, setCatalog] = useState<NordVpnCatalog | null>(null);
  const [catalogLoading, setCatalogLoading] = useState(false);
  const [catalogError, setCatalogError] = useState(false);
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [countryCode, setCountryCode] = useState("");
  const [query, setQuery] = useState("");
  const [selected, setSelected] = useState<Record<string, NordVpnImportServer>>(
    {},
  );
  const [testing, setTesting] = useState(false);
  const [importing, setImporting] = useState(false);
  const busy = testing || importing;

  const loadCatalog = useCallback(async () => {
    setCatalogLoading(true);
    setCatalogError(false);
    try {
      const result = await invoke<NordVpnCatalog>("nordvpn_catalog", {
        sourceJson: null,
      });
      setCatalog(result);
      setCatalogError(false);
    } catch (error) {
      console.error("Failed to load NordVPN catalog:", error);
      setCatalogError(true);
    } finally {
      setCatalogLoading(false);
    }
  }, []);

  useEffect(() => {
    if (!isOpen) return;
    let cancelled = false;
    setDetection(null);
    setDetectionError(false);
    setCatalog(null);
    setCatalogError(false);
    setUsername("");
    setPassword("");
    setCountryCode("");
    setQuery("");
    setSelected({});
    setTesting(false);
    setImporting(false);

    void invoke<NordVpnDetection>("nordvpn_detect")
      .then((result) => {
        if (!cancelled) setDetection(result);
      })
      .catch((error: unknown) => {
        console.error("Failed to detect NordVPN:", error);
        if (!cancelled) setDetectionError(true);
      });
    void loadCatalog();
    return () => {
      cancelled = true;
    };
  }, [isOpen, loadCatalog]);

  useEffect(() => {
    if (!catalog || catalog.countries.length === 0) return;
    setCountryCode((previous) =>
      previous && catalog.countries.some((country) => country.code === previous)
        ? previous
        : initialCountryCode(catalog),
    );
  }, [catalog]);

  const selectedServers = useMemo(() => Object.values(selected), [selected]);
  const selectedCount = selectedServers.length;
  const currentCountry = useMemo<NordVpnCountry | null>(
    () =>
      catalog?.countries.find((country) => country.code === countryCode) ??
      null,
    [catalog, countryCode],
  );
  const normalizedQuery = query.trim().toLowerCase();
  const visibleServers = useMemo(
    () =>
      (currentCountry?.servers ?? []).filter((server) =>
        serverMatchesQuery(server, normalizedQuery),
      ),
    [currentCountry, normalizedQuery],
  );

  const detectedCredentials = Boolean(
    detection?.environment_credentials || detection?.saved_credentials,
  );
  const typedUsername = username.trim();
  const typedPassword = password.trim();
  const partialCredentials =
    typedUsername.length > 0 !== typedPassword.length > 0;
  const credentialsReady = partialCredentials
    ? false
    : typedUsername.length > 0 && typedPassword.length > 0
      ? true
      : detectedCredentials;
  const canTest =
    credentialsReady &&
    !catalogLoading &&
    !busy &&
    (selectedCount > 0 || Boolean(currentCountry?.servers.length));
  const canImport = credentialsReady && !busy && selectedCount > 0;

  const errorText = useCallback(
    (error: unknown, fallback: string) =>
      parseBackendError(error) ? translateBackendError(t, error) : fallback,
    [t],
  );

  const toggleServer = useCallback((server: NordVpnServer) => {
    setSelected((previous) => {
      const next = { ...previous };
      if (next[server.proxy_host]) {
        delete next[server.proxy_host];
      } else {
        next[server.proxy_host] = {
          proxy_host: server.proxy_host,
          country_code: server.country_code,
          city: server.city,
        };
      }
      return next;
    });
  }, []);

  const handleSelectAll = useCallback(() => {
    if (!currentCountry) return;
    setSelected((previous) => {
      const next = { ...previous };
      for (const server of currentCountry.servers) {
        next[server.proxy_host] = {
          proxy_host: server.proxy_host,
          country_code: server.country_code,
          city: server.city,
        };
      }
      return next;
    });
  }, [currentCountry]);

  const handleClearSelection = useCallback(() => {
    setSelected({});
  }, []);

  const handleTest = useCallback(async () => {
    const targetHost =
      selectedServers[0]?.proxy_host ?? currentCountry?.servers[0]?.proxy_host;
    if (!targetHost || !credentialsReady) return;
    setTesting(true);
    try {
      const result = await invoke<NordVpnTestResult>("nordvpn_test", {
        username: typedUsername || null,
        password: typedPassword || null,
        proxyHost: targetHost,
      });
      showSuccessToast(
        t("proxies.nordvpn.test.success", {
          server: result.server,
          ip: result.ip,
        }),
      );
    } catch (error) {
      showErrorToast(errorText(error, t("proxies.nordvpn.test.failed")));
    } finally {
      setTesting(false);
    }
  }, [
    currentCountry,
    credentialsReady,
    errorText,
    selectedServers,
    t,
    typedPassword,
    typedUsername,
  ]);

  const handleImport = useCallback(async () => {
    if (!credentialsReady || selectedCount === 0) return;
    setImporting(true);
    try {
      const result = await invoke<NordVpnImportResult>("nordvpn_import", {
        username: typedUsername || null,
        password: typedPassword || null,
        servers: selectedServers,
      });
      const parts = [
        t("proxies.nordvpn.import.imported", {
          count: result.imported_count,
        }),
      ];
      if (result.skipped_count > 0) {
        parts.push(
          t("proxies.nordvpn.import.skipped", {
            count: result.skipped_count,
          }),
        );
      }
      if (result.failed_count > 0) {
        parts.push(
          t("proxies.nordvpn.import.failedCount", {
            count: result.failed_count,
          }),
        );
      }
      const message =
        result.imported_count > 0
          ? parts.join(" · ")
          : t("proxies.nordvpn.import.nothing");
      if (result.imported_count > 0) {
        showSuccessToast(message);
        onClose();
      } else {
        showErrorToast(message);
      }
    } catch (error) {
      showErrorToast(errorText(error, t("proxies.nordvpn.import.failed")));
    } finally {
      setImporting(false);
    }
  }, [
    errorText,
    onClose,
    credentialsReady,
    selectedCount,
    selectedServers,
    t,
    typedPassword,
    typedUsername,
  ]);

  const handleClose = useCallback(() => {
    if (!busy) onClose();
  }, [busy, onClose]);

  return (
    <Dialog
      open={isOpen}
      onOpenChange={(open) => {
        if (!open) handleClose();
      }}
    >
      <DialogContent className="flex max-h-[88vh] max-w-3xl flex-col">
        <DialogHeader>
          <DialogTitle className="flex items-center gap-2">
            <LuGlobe className="size-5" aria-hidden="true" />
            {t("proxies.nordvpn.title")}
          </DialogTitle>
          <DialogDescription>
            {t("proxies.nordvpn.description")}
          </DialogDescription>
        </DialogHeader>

        <div className="min-h-0 flex-1 space-y-4 overflow-y-auto pr-1">
          <section
            data-slot="nordvpn-detection"
            className="rounded-lg border border-border bg-foreground/5 p-3 text-sm"
          >
            {detection === null && !detectionError ? (
              <span className="text-muted-foreground">
                {t("proxies.nordvpn.detect.loading")}
              </span>
            ) : null}
            {detectionError ? (
              <span className="text-muted-foreground">
                {t("proxies.nordvpn.detect.failed")}
              </span>
            ) : null}
            {detection ? (
              <>
                <div className="flex items-center gap-2 font-medium">
                  <span
                    aria-hidden="true"
                    className={cn(
                      "size-2 shrink-0 rounded-full",
                      detection.cli_installed && detection.logged_in
                        ? "bg-success"
                        : "bg-muted-foreground/50",
                    )}
                  />
                  {detection.cli_installed
                    ? t("proxies.nordvpn.detect.cliDetected")
                    : t("proxies.nordvpn.detect.cliMissing")}
                </div>
                <div className="mt-2 grid gap-1 text-xs text-muted-foreground">
                  {detection.logged_in === true && detection.account_email ? (
                    <span>
                      {t("proxies.nordvpn.detect.loggedIn", {
                        email: detection.account_email,
                      })}
                    </span>
                  ) : null}
                  {detection.logged_in === false ? (
                    <span>{t("proxies.nordvpn.detect.loggedOut")}</span>
                  ) : null}
                  {detection.subscription_active === true ? (
                    <span>
                      {t("proxies.nordvpn.detect.subscriptionActive")}
                    </span>
                  ) : null}
                  {detection.subscription_active === false ? (
                    <span>
                      {t("proxies.nordvpn.detect.subscriptionInactive")}
                    </span>
                  ) : null}
                  <span>
                    {t("proxies.nordvpn.detect.method", {
                      port: detection.proxy_port,
                    })}
                  </span>
                  <span
                    className={cn(
                      detection.credentials_source !== "none" && "text-success",
                    )}
                  >
                    {detectionSourceLabel(t, detection)}
                  </span>
                </div>
              </>
            ) : null}
          </section>

          <section className="space-y-2">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <h3 className="text-sm font-medium">
                {t("proxies.nordvpn.credentials.title")}
              </h3>
              <button
                type="button"
                className="cursor-pointer text-xs text-primary-text underline-offset-4 hover:underline"
                onClick={() => void openUrl(NORDVPN_CREDENTIALS_URL)}
              >
                {t("proxies.nordvpn.credentials.getLink")}
              </button>
            </div>
            <p className="text-xs text-muted-foreground">
              {detectedCredentials
                ? t("proxies.nordvpn.credentials.optionalHint")
                : t("proxies.nordvpn.credentials.requiredHint")}
            </p>
            <div className="grid gap-3 sm:grid-cols-2">
              <div className="space-y-1.5">
                <Label htmlFor="nordvpn-username">
                  {t("proxies.nordvpn.credentials.username")}
                </Label>
                <Input
                  id="nordvpn-username"
                  value={username}
                  onChange={(event) => setUsername(event.target.value)}
                  autoComplete="off"
                  autoCapitalize="none"
                  spellCheck={false}
                  disabled={busy}
                />
              </div>
              <div className="space-y-1.5">
                <Label htmlFor="nordvpn-password">
                  {t("proxies.nordvpn.credentials.password")}
                </Label>
                <Input
                  id="nordvpn-password"
                  type="password"
                  value={password}
                  onChange={(event) => setPassword(event.target.value)}
                  autoComplete="off"
                  disabled={busy}
                />
              </div>
            </div>
            {partialCredentials ? (
              <p className="text-xs text-destructive">
                {t("proxies.nordvpn.credentials.partial")}
              </p>
            ) : null}
          </section>

          <section className="space-y-3">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <h3 className="text-sm font-medium">
                {t("proxies.nordvpn.catalog.title")}
              </h3>
              {catalog ? (
                <span className="text-xs text-muted-foreground">
                  {t("proxies.nordvpn.catalog.summary", {
                    countries: catalog.countries.length,
                    servers: catalog.total_servers,
                  })}
                </span>
              ) : null}
            </div>

            {catalogLoading ? (
              <div className="flex items-center gap-2 rounded-lg border border-border p-4 text-sm text-muted-foreground">
                <LuRefreshCw
                  className="size-4 animate-spin"
                  aria-hidden="true"
                />
                {t("proxies.nordvpn.catalog.loading")}
              </div>
            ) : null}

            {!catalogLoading && catalogError ? (
              <div className="flex flex-wrap items-center justify-between gap-3 rounded-lg border border-border p-4 text-sm">
                <span className="text-muted-foreground">
                  {t("proxies.nordvpn.catalog.error")}
                </span>
                <Button
                  size="sm"
                  variant="soft"
                  className="gap-2"
                  onClick={() => void loadCatalog()}
                >
                  <LuRefreshCw className="size-4" aria-hidden="true" />
                  {t("proxies.nordvpn.catalog.retry")}
                </Button>
              </div>
            ) : null}

            {!catalogLoading && !catalogError && catalog ? (
              <>
                <div className="grid gap-3 sm:grid-cols-2">
                  <div className="space-y-1.5">
                    <Label>{t("proxies.nordvpn.catalog.country")}</Label>
                    <Select value={countryCode} onValueChange={setCountryCode}>
                      <SelectTrigger className="w-full">
                        <SelectValue
                          placeholder={t(
                            "proxies.nordvpn.catalog.countryPlaceholder",
                          )}
                        />
                      </SelectTrigger>
                      <SelectContent>
                        <SelectGroup>
                          {catalog.countries.map((country) => (
                            <SelectItem key={country.code} value={country.code}>
                              <span className="flex min-w-0 items-center gap-2">
                                <FlagIcon countryCode={country.code} />
                                <span className="truncate">{country.name}</span>
                                <span className="shrink-0 text-xs text-muted-foreground">
                                  {t("proxies.nordvpn.catalog.countryCount", {
                                    count: country.server_count,
                                  })}
                                </span>
                              </span>
                            </SelectItem>
                          ))}
                        </SelectGroup>
                      </SelectContent>
                    </Select>
                  </div>
                  <div className="space-y-1.5">
                    <Label htmlFor="nordvpn-server-search">
                      {t("proxies.nordvpn.catalog.search")}
                    </Label>
                    <div className="relative">
                      <LuSearch
                        aria-hidden="true"
                        className="pointer-events-none absolute top-1/2 left-3 size-4 -translate-y-1/2 text-muted-foreground"
                      />
                      <Input
                        id="nordvpn-server-search"
                        className="pl-8"
                        value={query}
                        onChange={(event) => setQuery(event.target.value)}
                        placeholder={t(
                          "proxies.nordvpn.catalog.searchPlaceholder",
                        )}
                        autoCapitalize="none"
                        spellCheck={false}
                      />
                    </div>
                  </div>
                </div>

                <div className="flex flex-wrap items-center justify-between gap-2">
                  <span className="text-xs text-muted-foreground">
                    {currentCountry
                      ? t("proxies.nordvpn.catalog.serverCount", {
                          count: currentCountry.server_count,
                        })
                      : null}
                  </span>
                  <div className="flex flex-wrap items-center gap-2">
                    <Button
                      size="sm"
                      variant="soft"
                      onClick={handleSelectAll}
                      disabled={!currentCountry || busy}
                    >
                      {t("proxies.nordvpn.catalog.selectAll")}
                    </Button>
                    <Button
                      size="sm"
                      variant="soft"
                      onClick={handleClearSelection}
                      disabled={selectedCount === 0 || busy}
                    >
                      {t("proxies.nordvpn.catalog.clear")}
                    </Button>
                  </div>
                </div>

                <ScrollArea className="h-64 rounded-md border border-border">
                  {visibleServers.length === 0 ? (
                    <div className="p-4 text-sm text-muted-foreground">
                      {t("proxies.nordvpn.catalog.noResults")}
                    </div>
                  ) : (
                    <div
                      className="space-y-0.5 p-1"
                      role="group"
                      aria-label={
                        currentCountry
                          ? t("proxies.nordvpn.catalog.listLabel", {
                              country: currentCountry.name,
                            })
                          : undefined
                      }
                    >
                      {visibleServers.map((server) => (
                        <NordVpnServerRow
                          key={server.proxy_host}
                          server={server}
                          checked={Boolean(selected[server.proxy_host])}
                          disabled={busy}
                          onToggle={toggleServer}
                        />
                      ))}
                    </div>
                  )}
                </ScrollArea>
              </>
            ) : null}
          </section>
        </div>

        <DialogFooter className="flex flex-wrap items-center justify-between gap-2 sm:justify-between">
          <span className="text-xs text-muted-foreground">
            {t("proxies.nordvpn.catalog.selected", { count: selectedCount })}
          </span>
          <div className="flex flex-wrap items-center justify-end gap-2">
            <Button variant="outline" onClick={handleClose} disabled={busy}>
              {t("common.buttons.cancel")}
            </Button>
            <LoadingButton
              isLoading={testing}
              variant="soft"
              onClick={() => void handleTest()}
              disabled={!canTest}
            >
              {t("proxies.nordvpn.test.button")}
            </LoadingButton>
            <LoadingButton
              isLoading={importing}
              onClick={() => void handleImport()}
              disabled={!canImport}
            >
              {t("proxies.nordvpn.actions.import", { count: selectedCount })}
            </LoadingButton>
          </div>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
