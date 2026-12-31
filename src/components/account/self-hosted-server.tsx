import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { LuEye, LuEyeOff, LuServer } from "react-icons/lu";
import { LoadingButton } from "@/components/loading-button";
import { Button } from "@/components/ui/button";
import { SoftFields } from "@/components/ui/field-variant";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import {
  FeatureIcon,
  SettingsPanel,
  StatusLight,
} from "@/components/ui/settings-panel";
import { translateBackendError } from "@/lib/backend-errors";
import { showErrorToast, showSuccessToast } from "@/lib/toast-utils";
import type { SyncSettings } from "@/types";

type ConnectionStatus = "unknown" | "testing" | "connected" | "error";

const FIELD_LABEL_CLASS = "text-xs font-medium text-muted-foreground";

/**
 * A sync server of one's own, set up signed out. Signed in, the account card
 * names where the account syncs (`AccountSyncServer`); the backend refuses a
 * new shared token then (`save_sync_settings`), so one device never syncs one
 * profile to two places.
 */
export function SelfHostedServer() {
  const { t } = useTranslation();
  // Loaded once when the form opens and persisted
  // via `save_sync_settings` so the rest of the app picks up the new URL/token
  // from `SettingsManager`.
  const [serverUrl, setServerUrl] = useState("");
  const [token, setToken] = useState("");
  const [showToken, setShowToken] = useState(false);
  const [isSavingSelfHosted, setIsSavingSelfHosted] = useState(false);
  const [isTestingConnection, setIsTestingConnection] = useState(false);
  const [connectionStatus, setConnectionStatus] =
    useState<ConnectionStatus>("unknown");

  const hasConfig = Boolean(serverUrl && token);
  const loadSelfHostedSettings = useCallback(async () => {
    try {
      const settings = await invoke<SyncSettings>("get_sync_settings");
      setServerUrl(settings.sync_server_url ?? "");
      setToken(settings.sync_token ?? "");
      setConnectionStatus("unknown");
    } catch (error) {
      console.error("Failed to load sync settings:", error);
    }
  }, []);

  useEffect(() => {
    void loadSelfHostedSettings();
  }, [loadSelfHostedSettings]);

  const handleTestConnection = useCallback(async () => {
    if (!serverUrl) {
      showErrorToast(t("sync.config.serverUrlRequired"));
      return;
    }
    setIsTestingConnection(true);
    setConnectionStatus("testing");
    try {
      const healthUrl = `${serverUrl.replace(/\/$/, "")}/health`;
      const response = await fetch(healthUrl);
      if (response.ok) {
        setConnectionStatus("connected");
        showSuccessToast(t("sync.config.connectionSuccess"));
      } else {
        setConnectionStatus("error");
        showErrorToast(t("sync.config.serverError"));
      }
    } catch {
      setConnectionStatus("error");
      showErrorToast(t("sync.config.connectFailed"));
    } finally {
      setIsTestingConnection(false);
    }
  }, [serverUrl, t]);

  const handleSaveSelfHosted = useCallback(async () => {
    setIsSavingSelfHosted(true);
    try {
      await invoke<SyncSettings>("save_sync_settings", {
        syncServerUrl: serverUrl || null,
        syncToken: token || null,
      });
      try {
        await invoke("restart_sync_service");
      } catch (e) {
        console.error("Failed to restart sync service:", e);
      }
      showSuccessToast(t("sync.config.settingsSaved"));
    } catch (error) {
      console.error("Failed to save sync settings:", error);
      // Use the structured backend-error translator so the cloud-vs-self-
      // hosted mutex (`SELF_HOSTED_REQUIRES_LOGOUT`) shows a clear message
      // instead of the generic "save failed" toast.
      showErrorToast(translateBackendError(t, error));
    } finally {
      setIsSavingSelfHosted(false);
    }
  }, [serverUrl, token, t]);

  const handleDisconnectSelfHosted = useCallback(async () => {
    setIsSavingSelfHosted(true);
    try {
      await invoke<SyncSettings>("save_sync_settings", {
        syncServerUrl: null,
        syncToken: null,
      });
      try {
        await invoke("restart_sync_service");
      } catch (e) {
        console.error("Failed to restart sync service:", e);
      }
      setServerUrl("");
      setToken("");
      setConnectionStatus("unknown");
      showSuccessToast(t("sync.config.disconnected"));
    } catch (error) {
      console.error("Failed to disconnect:", error);
      showErrorToast(t("sync.config.disconnectFailed"), {
        description: translateBackendError(t, error),
      });
    } finally {
      setIsSavingSelfHosted(false);
    }
  }, [t]);

  const connectionTone = {
    unknown: "muted",
    testing: "muted",
    connected: "success",
    error: "destructive",
  } as const;
  const connectionLabel = {
    unknown: t("account.selfHosted.statusUnknown"),
    testing: t("appFeedback.checking"),
    connected: t("sync.status.connected"),
    error: t("sync.status.error"),
  };

  return (
    <SettingsPanel className="flex flex-col gap-4">
      <div className="flex items-start gap-3">
        <FeatureIcon active={connectionStatus === "connected"}>
          <LuServer />
        </FeatureIcon>
        <div className="min-w-0 flex-1">
          <p className="text-sm font-medium">{t("account.selfHosted.title")}</p>
          <p className="mt-0.5 text-xs leading-relaxed text-muted-foreground">
            {t("account.selfHosted.description")}
          </p>
        </div>
      </div>

      <SoftFields>
        <div className="grid gap-4 @xl:grid-cols-2">
          <div className="space-y-1.5">
            <Label
              htmlFor="self-hosted-server-url"
              className={FIELD_LABEL_CLASS}
            >
              {t("sync.serverUrl")}
            </Label>
            <Input
              id="self-hosted-server-url"
              type="url"
              placeholder={t("sync.serverUrlPlaceholder")}
              value={serverUrl}
              onChange={(e) => {
                setServerUrl(e.target.value);
                setConnectionStatus("unknown");
              }}
              autoComplete="off"
              spellCheck={false}
            />
          </div>

          <div className="space-y-1.5">
            <Label htmlFor="self-hosted-token" className={FIELD_LABEL_CLASS}>
              {t("sync.token")}
            </Label>
            <div className="relative">
              <Input
                id="self-hosted-token"
                type={showToken ? "text" : "password"}
                placeholder={t("sync.tokenPlaceholder")}
                value={token}
                onChange={(e) => {
                  setToken(e.target.value);
                  setConnectionStatus("unknown");
                }}
                autoComplete="off"
                spellCheck={false}
                className="pr-10"
              />
              <Button
                type="button"
                variant="subtle"
                size="icon"
                onClick={() => {
                  setShowToken((v) => !v);
                }}
                aria-label={
                  showToken
                    ? t("common.aria.hideToken")
                    : t("common.aria.showToken")
                }
                className="absolute top-1/2 right-1.5 size-6 -translate-y-1/2 rounded-md"
              >
                {showToken ? (
                  <LuEyeOff className="size-3.5" />
                ) : (
                  <LuEye className="size-3.5" />
                )}
              </Button>
            </div>
          </div>
        </div>
      </SoftFields>

      <div className="flex flex-wrap items-center gap-2">
        <span
          role="status"
          className="mr-auto inline-flex items-center gap-2 text-xs text-muted-foreground"
        >
          <StatusLight
            tone={connectionTone[connectionStatus]}
            live={
              connectionStatus === "testing" || connectionStatus === "connected"
            }
          />
          <span>{t("account.selfHosted.connectionStatus")}</span>
          <span className="font-medium text-foreground">
            {connectionLabel[connectionStatus]}
          </span>
        </span>
        {hasConfig && (
          <Button
            size="sm"
            variant="subtle"
            disabled={isSavingSelfHosted || isTestingConnection}
            onClick={() => void handleDisconnectSelfHosted()}
            className="h-8 rounded-lg text-xs hover:bg-destructive/10 hover:text-destructive-text"
          >
            {t("account.selfHosted.disconnect")}
          </Button>
        )}
        <LoadingButton
          size="sm"
          variant="soft"
          isLoading={isTestingConnection}
          disabled={!serverUrl || isSavingSelfHosted}
          onClick={() => void handleTestConnection()}
          className="h-8 rounded-lg text-xs"
        >
          {t("account.selfHosted.testConnection")}
        </LoadingButton>
        <LoadingButton
          size="sm"
          isLoading={isSavingSelfHosted}
          disabled={!serverUrl || !token || isTestingConnection}
          onClick={() => void handleSaveSelfHosted()}
          className="h-8 rounded-lg text-xs"
        >
          {t("common.buttons.save")}
        </LoadingButton>
      </div>
    </SettingsPanel>
  );
}
