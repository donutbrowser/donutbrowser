import { invoke } from "@tauri-apps/api/core";
import type { TFunction } from "i18next";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { LoadingButton } from "@/components/loading-button";
import {
  SettingBlock,
  SettingRow,
  SettingsCard,
} from "@/components/settings/settings-primitives";
import { Badge } from "@/components/ui/badge";
import { Input } from "@/components/ui/input";
import { useBrowserDownload } from "@/hooks/use-browser-download";
import {
  engineVersionLabel,
  useBrowserEngines,
} from "@/hooks/use-browser-engines";
import { translateBackendError } from "@/lib/backend-errors";
import { formatBytes } from "@/lib/format-bytes";
import { showErrorToast, showSuccessToast } from "@/lib/toast-utils";
import type {
  EngineSummary,
  EngineUpdateCheck,
  EngineVerifyReport,
  EngineVersion,
  EngineVersionDetails,
} from "@/types";

function signatureLabel(t: TFunction, status: EngineVersion["signature"]) {
  return status ? t(`engines.signature.${status}`) : null;
}

function VersionRow({
  engine,
  version,
  onChanged,
}: {
  engine: EngineSummary;
  version: EngineVersion;
  onChanged: () => void;
}) {
  const { t } = useTranslation();
  const [busy, setBusy] = useState<"verify" | "details" | "remove" | null>(
    null,
  );
  const [report, setReport] = useState<EngineVerifyReport | null>(null);
  const [details, setDetails] = useState<EngineVersionDetails | null>(null);
  const managed = engine.id === "chromium";

  const run = async <T,>(
    kind: "verify" | "details" | "remove",
    work: () => Promise<T>,
  ) => {
    setBusy(kind);
    try {
      return await work();
    } catch (error) {
      showErrorToast(translateBackendError(t, error));
      return undefined;
    } finally {
      setBusy(null);
    }
  };

  const verify = () =>
    run("verify", async () => {
      setReport(
        await invoke<EngineVerifyReport>("verify_engine_version", {
          engine: engine.id,
          version: version.version,
        }),
      );
    });

  const showDetails = () => {
    if (details) {
      setDetails(null);
      return;
    }
    void run("details", async () => {
      setDetails(
        await invoke<EngineVersionDetails>("get_engine_version_info", {
          engine: engine.id,
          version: version.version,
        }),
      );
    });
  };

  const remove = () =>
    run("remove", async () => {
      await invoke("remove_engine_version", {
        engine: engine.id,
        version: version.version,
      });
      showSuccessToast(t("engines.removed", { version: version.version }));
      onChanged();
    });

  const record = details?.record;
  const facts: Array<[string, string]> = details
    ? [
        [t("engines.fields.installDir"), details.install_dir],
        [t("engines.fields.executable"), details.executable ?? ""],
        [t("engines.fields.reports"), details.reported_version ?? ""],
        [
          t("engines.fields.archiveSha256"),
          record?.snapshot?.archive_sha256 ?? "",
        ],
        [
          t("engines.fields.digests"),
          record?.snapshot
            ? `${record.snapshot.archive_md5} / ${record.snapshot.archive_crc32c}`
            : "",
        ],
      ].filter((fact): fact is [string, string] => Boolean(fact[1]))
    : [];

  return (
    <SettingBlock
      label={
        <span className="flex flex-wrap items-center gap-2">
          <span className="font-mono">
            {engineVersionLabel(t, engine.id, version)}
          </span>
          {version.signature && (
            <Badge variant="soft" className="font-normal">
              {signatureLabel(t, version.signature)}
            </Badge>
          )}
        </span>
      }
      description={t("engines.usage", { profiles: version.profiles })}
    >
      <div className="flex flex-wrap items-center gap-2">
        <LoadingButton
          size="sm"
          variant="soft"
          className="h-8"
          isLoading={busy === "details"}
          onClick={showDetails}
        >
          {t("engines.details")}
        </LoadingButton>
        {managed && (
          <>
            <LoadingButton
              size="sm"
              variant="soft"
              className="h-8"
              isLoading={busy === "verify"}
              onClick={() => void verify()}
            >
              {t("engines.verify")}
            </LoadingButton>
            <LoadingButton
              size="sm"
              variant="soft"
              className="h-8 text-destructive-text"
              isLoading={busy === "remove"}
              disabled={version.profiles > 0}
              onClick={() => void remove()}
            >
              {t("engines.remove")}
            </LoadingButton>
          </>
        )}
      </div>
      {report && (
        <div role="status" className="flex flex-col gap-1 text-xs">
          <p
            className={
              report.ok ? "text-success-text" : "text-destructive-text"
            }
          >
            {t(report.ok ? "engines.verifyOk" : "engines.verifyFailed")}
          </p>
          <p className="text-muted-foreground">
            {t(`engines.upstream.${report.upstream}`)}
          </p>
          <p className="text-muted-foreground">
            {signatureLabel(t, report.signature.status)}
          </p>
        </div>
      )}
      {facts.length > 0 && (
        <dl className="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 text-xs">
          {facts.map(([label, value]) => (
            <div key={label} className="contents">
              <dt className="text-muted-foreground">{label}</dt>
              <dd className="font-mono break-all select-text">{value}</dd>
            </div>
          ))}
        </dl>
      )}
    </SettingBlock>
  );
}

function ChromiumActions({
  engine,
  onChanged,
}: {
  engine: EngineSummary;
  onChanged: () => void;
}) {
  const { t } = useTranslation();
  const { isBrowserDownloading } = useBrowserDownload();
  const [checking, setChecking] = useState(false);
  const [installing, setInstalling] = useState(false);
  const [update, setUpdate] = useState<EngineUpdateCheck | null>(null);
  const [localPath, setLocalPath] = useState("");
  const [adding, setAdding] = useState(false);
  const downloading = installing || isBrowserDownloading("chromium");

  const check = async () => {
    setChecking(true);
    try {
      setUpdate(
        await invoke<EngineUpdateCheck>("check_engine_updates", {
          engine: engine.id,
        }),
      );
    } catch (error) {
      showErrorToast(translateBackendError(t, error));
    } finally {
      setChecking(false);
    }
  };

  // The download toasts show the progress; a failure arrives here as well.
  const install = async () => {
    setInstalling(true);
    try {
      await invoke<string>("install_engine_version", { engine: engine.id });
      onChanged();
    } catch (error) {
      showErrorToast(translateBackendError(t, error));
    } finally {
      setInstalling(false);
    }
  };

  const addLocal = async () => {
    const path = localPath.trim();
    if (!path) return;
    setAdding(true);
    try {
      const added = await invoke<EngineVersion>("add_local_chromium", {
        path,
      });
      showSuccessToast(
        t("engines.added", { version: added.browser_version ?? "" }),
      );
      setLocalPath("");
      onChanged();
    } catch (error) {
      showErrorToast(translateBackendError(t, error));
    } finally {
      setAdding(false);
    }
  };

  return (
    <>
      <SettingRow
        label={t("engines.installLatest")}
        description={
          update
            ? update.update_available
              ? t("engines.updateAvailable", {
                  latest: update.latest,
                  size: formatBytes(update.archive_size),
                })
              : t("engines.upToDate", { latest: update.latest })
            : undefined
        }
      >
        <LoadingButton
          size="sm"
          variant="soft"
          className="h-8"
          isLoading={checking}
          onClick={() => void check()}
        >
          {t("engines.checkUpdates")}
        </LoadingButton>
        <LoadingButton
          size="sm"
          className="h-8"
          isLoading={downloading}
          disabled={!engine.platform_supported}
          onClick={() => void install()}
        >
          {t("engines.installLatest")}
        </LoadingButton>
      </SettingRow>
      <SettingBlock
        label={t("engines.addLocalLabel")}
        description={t("engines.addLocalHint")}
      >
        <form
          className="flex items-center gap-2"
          onSubmit={(event) => {
            event.preventDefault();
            void addLocal();
          }}
        >
          <Input
            variant="soft"
            value={localPath}
            onChange={(event) => setLocalPath(event.target.value)}
            placeholder={t("engines.addLocalPlaceholder")}
            aria-label={t("engines.addLocalLabel")}
            spellCheck={false}
            className="h-8 font-mono text-xs"
          />
          <LoadingButton
            type="submit"
            size="sm"
            variant="soft"
            className="h-8"
            isLoading={adding}
            disabled={!localPath.trim()}
          >
            {t("engines.addLocal")}
          </LoadingButton>
        </form>
      </SettingBlock>
    </>
  );
}

/** The engine manager: every engine, its license, and its installed builds. */
export function EngineManager() {
  const { t } = useTranslation();
  const { engines, reload } = useBrowserEngines();
  const changed = () => void reload();

  return (
    <div className="flex flex-col gap-3">
      <p className="text-xs leading-relaxed text-muted-foreground">
        {t("engines.description")}
      </p>
      {engines.map((engine) => (
        <SettingsCard key={engine.id}>
          <SettingRow
            label={
              <span className="flex flex-wrap items-center gap-2">
                {engine.name}
                <Badge variant="soft" className="font-normal">
                  {t(
                    engine.license === "proprietary"
                      ? "engines.license.proprietary"
                      : "engines.license.bsd",
                  )}
                </Badge>
                {engine.managed_by_app && (
                  <Badge variant="soft" className="font-normal">
                    {t("engines.managedByApp")}
                  </Badge>
                )}
              </span>
            }
            description={t(
              engine.id === "chromium"
                ? "engines.chromiumSummary"
                : "engines.wayfernSummary",
            )}
          />
          {!engine.platform_supported && (
            <SettingRow label={t("engines.unsupportedPlatform")} />
          )}
          {engine.versions.length === 0 ? (
            <SettingRow label={t("engines.noVersions")} />
          ) : (
            engine.versions.map((version) => (
              <VersionRow
                key={version.version}
                engine={engine}
                version={version}
                onChanged={changed}
              />
            ))
          )}
          {engine.id === "chromium" && (
            <ChromiumActions engine={engine} onChanged={changed} />
          )}
        </SettingsCard>
      ))}
    </div>
  );
}
