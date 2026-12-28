import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { LuTrash2 } from "react-icons/lu";
import {
  SettingBlock,
  SettingRow,
  SettingsCard,
} from "@/components/settings/settings-primitives";
import { AnimatedDisclosureContent } from "@/components/ui/animated-disclosure";
import { AnimatedSwitch } from "@/components/ui/animated-switch";
import { Button } from "@/components/ui/button";
import { Progress } from "@/components/ui/progress";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { translateBackendError } from "@/lib/backend-errors";
import { showErrorToast } from "@/lib/toast-utils";

interface TranslationState {
  enabled: boolean;
  target: string | null;
  languages: Array<{ code: string; bytes: number }>;
  available: string[];
  downloads: Array<{
    language: string;
    received: number;
    total: number;
    failed: boolean;
  }>;
}

/** The target that follows the language of the app. */
const APP_LANGUAGE = "app";
/** Open profiles download languages too, so the page looks again. */
const POLL_MS = 1000;

const megabytes = (bytes: number) => Math.ceil(bytes / 1_000_000);

export function TranslationSettings({ isOpen }: { isOpen: boolean }) {
  const { t, i18n } = useTranslation();
  const [state, setState] = useState<TranslationState | null>(null);
  // An answer to a question asked before a change must not undo the change.
  const requestRef = useRef(0);

  const ask = useCallback(
    async (command: string, args?: Record<string, unknown>) => {
      const request = ++requestRef.current;
      const next = await invoke<TranslationState>(command, args);
      if (request === requestRef.current) setState(next);
    },
    [],
  );

  const change = (command: string, args: Record<string, unknown>) => {
    ask(command, args).catch((error: unknown) => {
      showErrorToast(translateBackendError(t, error));
    });
  };

  const enabled = state?.enabled ?? false;
  useEffect(() => {
    if (!isOpen) return;
    const load = () => {
      ask("get_translation_state").catch((error: unknown) => {
        console.error("Failed to read the translation state:", error);
      });
    };
    load();
    if (!enabled) return;
    const timer = setInterval(() => {
      if (!document.hidden) load();
    }, POLL_MS);
    return () => {
      clearInterval(timer);
    };
  }, [isOpen, enabled, ask]);

  const nameOf = useMemo(() => {
    const names = new Intl.DisplayNames([i18n.language], { type: "language" });
    return (code: string) => names.of(code) ?? code;
  }, [i18n.language]);

  const byName = (codes: string[]) =>
    [...codes].sort((a, b) =>
      nameOf(a).localeCompare(nameOf(b), i18n.language),
    );

  const target = state?.target ?? null;
  const targets = byName(
    // The choice shows before the list of languages is here.
    [...new Set([...(state?.available ?? []), ...(target ? [target] : [])])],
  );
  const present = new Set([
    // English is one side of every model, so it has none of its own.
    "en",
    ...(state?.languages ?? []).map(({ code }) => code),
    ...(state?.downloads ?? [])
      .filter(({ failed }) => !failed)
      .map(({ language }) => language),
  ]);
  const addable = targets.filter((code) => !present.has(code));

  return (
    <SettingsCard>
      <SettingRow
        htmlFor="settings-translation"
        target="translation"
        label={t("settings.translation.enabled")}
        description={t("settings.translation.enabledDescription")}
      >
        <AnimatedSwitch
          id="settings-translation"
          aria-label={t("settings.translation.enabled")}
          checked={enabled}
          disabled={state === null}
          onCheckedChange={(value) => {
            change("set_translation_settings", {
              enabled: value === true,
              target,
            });
          }}
        />
      </SettingRow>
      <AnimatedDisclosureContent
        open={enabled}
        className="divide-y divide-foreground/8"
      >
        <SettingRow
          htmlFor="settings-translation-target"
          label={t("settings.translation.target")}
        >
          <Select
            value={target ?? APP_LANGUAGE}
            onValueChange={(value) => {
              change("set_translation_settings", {
                enabled,
                target: value === APP_LANGUAGE ? null : value,
              });
            }}
          >
            <SelectTrigger
              id="settings-translation-target"
              variant="soft"
              className="w-56"
            >
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value={APP_LANGUAGE}>
                {t("settings.translation.targetApp", {
                  language: nameOf(i18n.language),
                })}
              </SelectItem>
              {targets.map((code) => (
                <SelectItem key={code} value={code}>
                  {nameOf(code)}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </SettingRow>
        <SettingBlock
          label={t("settings.translation.languages")}
          description={t("settings.translation.languagesDescription")}
        >
          <ul
            data-slot="translation-languages"
            className="flex flex-col gap-1 empty:hidden"
          >
            {byName((state?.languages ?? []).map(({ code }) => code)).map(
              (code) => (
                <li key={code} className="flex h-8 items-center gap-3 text-sm">
                  <span className="min-w-0 flex-1 truncate">
                    {nameOf(code)}
                  </span>
                  <span className="text-xs text-muted-foreground tabular-nums">
                    {t("settings.translation.size", {
                      size: megabytes(
                        state?.languages.find((entry) => entry.code === code)
                          ?.bytes ?? 0,
                      ),
                    })}
                  </span>
                  <Button
                    variant="subtle"
                    size="icon"
                    className="size-8"
                    aria-label={t("settings.translation.remove", {
                      language: nameOf(code),
                    })}
                    onClick={() => {
                      change("remove_translation_language", { language: code });
                    }}
                  >
                    <LuTrash2 className="size-3.5" />
                  </Button>
                </li>
              ),
            )}
            {(state?.downloads ?? []).map((download) => (
              <li
                key={`download-${download.language}`}
                className="flex min-h-8 flex-wrap items-center gap-3 text-sm"
              >
                <span className="min-w-0 flex-1 truncate">
                  {nameOf(download.language)}
                </span>
                {download.failed ? (
                  <>
                    <span
                      role="alert"
                      className="text-xs text-destructive-text"
                    >
                      {t("settings.translation.downloadFailed")}
                    </span>
                    <Button
                      variant="soft"
                      size="sm"
                      onClick={() => {
                        change("download_translation_language", {
                          language: download.language,
                        });
                      }}
                    >
                      {t("common.buttons.retry")}
                    </Button>
                  </>
                ) : (
                  <>
                    <Progress
                      className="w-32"
                      aria-label={nameOf(download.language)}
                      value={
                        download.total > 0
                          ? (download.received / download.total) * 100
                          : 0
                      }
                    />
                    <span className="text-xs text-muted-foreground tabular-nums">
                      {t("settings.translation.progress", {
                        done: megabytes(download.received),
                        total: megabytes(download.total),
                      })}
                    </span>
                  </>
                )}
              </li>
            ))}
          </ul>
          <Select
            // Each pick is an action, so the box goes back to its prompt.
            value=""
            disabled={addable.length === 0}
            onValueChange={(language) => {
              change("download_translation_language", { language });
            }}
          >
            <SelectTrigger
              id="settings-translation-add"
              variant="soft"
              className="w-56"
              aria-label={t("settings.translation.add")}
            >
              <SelectValue placeholder={t("settings.translation.add")} />
            </SelectTrigger>
            <SelectContent>
              {addable.map((code) => (
                <SelectItem key={code} value={code}>
                  {nameOf(code)}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </SettingBlock>
      </AnimatedDisclosureContent>
    </SettingsCard>
  );
}
