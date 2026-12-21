import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { LoadingButton } from "@/components/loading-button";
import { Input } from "@/components/ui/input";
import { translateBackendError } from "@/lib/backend-errors";
import { showErrorToast } from "@/lib/toast-utils";
import { SettingBlock } from "./settings-primitives";

interface EnterpriseSession {
  server_url: string;
  email: string;
  org_id: string | null;
  role: string | null;
  permissions: string[];
}

interface EnterpriseStatus {
  signed_in: boolean;
  session: EnterpriseSession | null;
}

/** Sign-in to the organisation's JFT Server (Enterprise mode). */
export function EnterpriseSignIn() {
  const { t } = useTranslation();
  const emailId = useId();
  const passwordId = useId();
  const totpId = useId();
  const [status, setStatus] = useState<EnterpriseStatus | null>(null);
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [totp, setTotp] = useState("");
  const [needsTotp, setNeedsTotp] = useState(false);
  const [busy, setBusy] = useState(false);

  const refresh = useCallback(() => {
    invoke<EnterpriseStatus>("enterprise_status")
      .then(setStatus)
      .catch((err: unknown) => showErrorToast(translateBackendError(t, err)));
  }, [t]);

  useEffect(refresh, [refresh]);

  const signIn = async () => {
    setBusy(true);
    try {
      const next = await invoke<EnterpriseStatus>("enterprise_login", {
        email,
        password,
        totpCode: needsTotp ? totp : null,
      });
      setStatus(next);
      setPassword("");
      setTotp("");
      setNeedsTotp(false);
    } catch (err) {
      if (String(err).includes("ENTERPRISE_TOTP_REQUIRED")) setNeedsTotp(true);
      showErrorToast(translateBackendError(t, err));
    } finally {
      setBusy(false);
    }
  };

  const signOut = async () => {
    setBusy(true);
    try {
      setStatus(await invoke<EnterpriseStatus>("enterprise_logout"));
    } catch (err) {
      showErrorToast(translateBackendError(t, err));
    } finally {
      setBusy(false);
    }
  };

  if (status?.signed_in && status.session) {
    return (
      <SettingBlock
        target="deployment-enterprise-session"
        label={t("settings.deployment.signedInAs", {
          email: status.session.email,
        })}
        description={
          status.session.role
            ? t("settings.deployment.roleLabel", { role: status.session.role })
            : undefined
        }
      >
        <div className="flex justify-end">
          <LoadingButton
            size="sm"
            variant="soft"
            className="h-8"
            isLoading={busy}
            onClick={() => void signOut()}
          >
            {t("settings.deployment.signOut")}
          </LoadingButton>
        </div>
      </SettingBlock>
    );
  }

  return (
    <SettingBlock
      target="deployment-enterprise-sign-in"
      label={t("settings.deployment.signInTitle")}
      description={t("settings.deployment.signInDescription")}
    >
      <form
        className="grid gap-2"
        onSubmit={(event) => {
          event.preventDefault();
          void signIn();
        }}
      >
        <label htmlFor={emailId} className="sr-only">
          {t("settings.deployment.email")}
        </label>
        <Input
          id={emailId}
          variant="soft"
          type="email"
          autoComplete="username"
          placeholder={t("settings.deployment.email")}
          value={email}
          onChange={(event) => setEmail(event.target.value)}
        />
        <label htmlFor={passwordId} className="sr-only">
          {t("settings.deployment.password")}
        </label>
        <Input
          id={passwordId}
          variant="soft"
          type="password"
          autoComplete="current-password"
          placeholder={t("settings.deployment.password")}
          value={password}
          onChange={(event) => setPassword(event.target.value)}
        />
        {needsTotp && (
          <>
            <label htmlFor={totpId} className="sr-only">
              {t("settings.deployment.totpCode")}
            </label>
            <Input
              id={totpId}
              variant="soft"
              inputMode="numeric"
              autoComplete="one-time-code"
              placeholder={t("settings.deployment.totpCode")}
              value={totp}
              onChange={(event) => setTotp(event.target.value)}
            />
          </>
        )}
        <div className="flex justify-end">
          <LoadingButton
            type="submit"
            size="sm"
            className="h-8"
            disabled={!email.trim() || !password}
            isLoading={busy}
          >
            {t("settings.deployment.signIn")}
          </LoadingButton>
        </div>
      </form>
    </SettingBlock>
  );
}
