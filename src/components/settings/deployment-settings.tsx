import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { LoadingButton } from "@/components/loading-button";
import { Input } from "@/components/ui/input";
import { translateBackendError } from "@/lib/backend-errors";
import { showErrorToast, showSuccessToast } from "@/lib/toast-utils";
import { EnterpriseSignIn } from "./enterprise-sign-in";
import {
  ChoiceCard,
  ChoiceGroup,
  SettingBlock,
  SettingsCard,
} from "./settings-primitives";

export type DeploymentMode = "local" | "self_hosted" | "enterprise";

export interface DeploymentConfig {
  mode: DeploymentMode;
  enterprise_server_url: string | null;
  update_server_url: string | null;
  sync_server_configured: boolean;
}

const MODES: Array<{ id: DeploymentMode; title: string; body: string }> = [
  {
    id: "local",
    title: "settings.deployment.local",
    body: "settings.deployment.localDescription",
  },
  {
    id: "self_hosted",
    title: "settings.deployment.selfHosted",
    body: "settings.deployment.selfHostedDescription",
  },
  {
    id: "enterprise",
    title: "settings.deployment.enterprise",
    body: "settings.deployment.enterpriseDescription",
  },
];

/** Local, Self-Hosted or Enterprise: how this JFT Browser installation works. */
export function DeploymentSettings() {
  const { t } = useTranslation();
  const serverId = useId();
  const updateId = useId();
  const [saved, setSaved] = useState<DeploymentConfig | null>(null);
  const [mode, setMode] = useState<DeploymentMode>("local");
  const [serverUrl, setServerUrl] = useState("");
  const [updateUrl, setUpdateUrl] = useState("");
  const [isSaving, setIsSaving] = useState(false);

  const apply = useCallback((config: DeploymentConfig) => {
    setSaved(config);
    setMode(config.mode);
    setServerUrl(config.enterprise_server_url ?? "");
    setUpdateUrl(config.update_server_url ?? "");
  }, []);

  useEffect(() => {
    invoke<DeploymentConfig>("get_deployment_config")
      .then(apply)
      .catch((err: unknown) => showErrorToast(translateBackendError(t, err)));
  }, [apply, t]);

  const dirty =
    saved !== null &&
    (saved.mode !== mode ||
      (saved.enterprise_server_url ?? "") !== serverUrl.trim() ||
      (saved.update_server_url ?? "") !== updateUrl.trim());

  const save = async () => {
    setIsSaving(true);
    try {
      const config = await invoke<DeploymentConfig>("set_deployment_mode", {
        mode,
        enterpriseServerUrl: serverUrl.trim() || null,
        updateServerUrl: updateUrl.trim() || null,
      });
      apply(config);
      showSuccessToast(t("settings.deployment.saved"));
    } catch (err) {
      showErrorToast(translateBackendError(t, err));
    } finally {
      setIsSaving(false);
    }
  };

  return (
    <SettingsCard>
      <SettingBlock
        target="deployment-mode"
        label={t("settings.deployment.modeLabel")}
        description={t("settings.deployment.description")}
      >
        <ChoiceGroup
          value={mode}
          onValueChange={(value) => setMode(value as DeploymentMode)}
          label={t("settings.deployment.modeLabel")}
          slot="settings-deployment-mode"
          className="grid gap-2 sm:grid-cols-3"
        >
          {MODES.map((entry) => (
            <ChoiceCard
              key={entry.id}
              value={entry.id}
              label={t(entry.title)}
              className="flex flex-col items-start gap-1 p-3 text-left"
            >
              <span className="text-sm font-medium">{t(entry.title)}</span>
              <span className="text-xs leading-relaxed text-muted-foreground">
                {t(entry.body)}
              </span>
            </ChoiceCard>
          ))}
        </ChoiceGroup>
        {mode === "self_hosted" && !saved?.sync_server_configured && (
          <p className="text-xs text-warning">
            {t("settings.deployment.selfHostedHint")}
          </p>
        )}
      </SettingBlock>

      {mode === "enterprise" && (
        <SettingBlock
          target="deployment-server"
          label={
            <label htmlFor={serverId}>
              {t("settings.deployment.serverUrl")}
            </label>
          }
          description={t("settings.deployment.serverUrlDescription")}
        >
          <Input
            id={serverId}
            variant="soft"
            inputMode="url"
            placeholder="https://jft.example.com"
            value={serverUrl}
            onChange={(event) => setServerUrl(event.target.value)}
          />
        </SettingBlock>
      )}

      {saved?.mode === "enterprise" && saved.enterprise_server_url && (
        <EnterpriseSignIn />
      )}

      <SettingBlock
        target="deployment-updates"
        label={
          <label htmlFor={updateId}>
            {t("settings.deployment.updateServerUrl")}
          </label>
        }
        description={t("settings.deployment.updateServerUrlDescription")}
      >
        <Input
          id={updateId}
          variant="soft"
          inputMode="url"
          placeholder="https://jft.example.com"
          value={updateUrl}
          onChange={(event) => setUpdateUrl(event.target.value)}
        />
        <div className="flex justify-end">
          <LoadingButton
            size="sm"
            className="h-8"
            disabled={!dirty}
            isLoading={isSaving}
            onClick={() => void save()}
          >
            {t("common.buttons.save")}
          </LoadingButton>
        </div>
      </SettingBlock>
    </SettingsCard>
  );
}
