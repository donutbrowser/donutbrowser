import { listen } from "@tauri-apps/api/event";
import { type ReactNode, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { LuBot, LuGlobe, LuKeyRound, LuMonitor } from "react-icons/lu";
import { AccessCodeField } from "@/components/access-code-field";
import { DeleteConfirmationDialog } from "@/components/delete-confirmation-dialog";
import { ForeignPlansNotice } from "@/components/foreign-plans";
import { AnimatedDisclosureContent } from "@/components/ui/animated-disclosure";
import { Button } from "@/components/ui/button";
import { FeatureIcon, SettingsPanel } from "@/components/ui/settings-panel";
import {
  forgetMcpAccess,
  forgetWebBrowser,
  getMcpAccess,
  getWebTasks,
  MCP_ACCESS_CHANGED,
  type McpAccess,
  type McpCaller,
  WEB_TASKS_CHANGED,
  type WebTasks,
} from "@/lib/access";
import { eraseSyncedAgentChats } from "@/lib/agent-chat";
import { translateBackendError } from "@/lib/backend-errors";
import { formatTimeAgo } from "@/lib/relative-time";
import { showErrorToast } from "@/lib/toast-utils";

/** A value of the backend that an event keeps current. */
function useKept<T>(read: () => Promise<T>, event: string) {
  const [value, setValue] = useState<T | null>(null);
  useEffect(() => {
    read()
      .then(setValue)
      .catch((error: unknown) => {
        console.warn("Failed to read who may use this computer:", error);
      });
    const unlisten = listen<T>(event, ({ payload }) => {
      setValue(payload);
    });
    return () => {
      void unlisten.then((off) => {
        off();
      });
    };
  }, [read, event]);
  return [value, setValue] as const;
}

function Row({
  slot,
  icon,
  name,
  note,
  children,
}: {
  slot: string;
  icon: ReactNode;
  name: string;
  note: string;
  children: ReactNode;
}) {
  return (
    <li data-slot={slot} className="flex h-8 items-center gap-3 text-sm">
      {icon}
      <span className="min-w-0 flex-1 truncate">
        {name}
        <span className="pl-2 text-xs text-muted-foreground">{note}</span>
      </span>
      {children}
    </li>
  );
}

/**
 * Who may use this computer from outside: browsers with the account page and
 * MCP credentials, and the other computers with the tasks of the account. Each
 * got in with a code that the person typed.
 */
export function AccessPanel({
  remoteOn,
  askCode,
}: {
  /** Remote control is on, so they can reach this computer. */
  remoteOn: boolean;
  /** A new number opens the field for a code. */
  askCode: number;
}) {
  const { t, i18n } = useTranslation();
  const [tasks, setTasks] = useKept<WebTasks>(getWebTasks, WEB_TASKS_CHANGED);
  const [agents, setAgents] = useKept<McpAccess>(
    getMcpAccess,
    MCP_ACCESS_CHANGED,
  );
  const [asking, setAsking] = useState(askCode > 0);
  const [busy, setBusy] = useState(false);
  /** The name of the computer that the person wants to take out. */
  const [removing, setRemoving] = useState(false);
  /** Kept while the question closes, so its title does not change. */
  const [leaving, setLeaving] = useState<string | null>(null);

  const [asked, setAsked] = useState(askCode);
  if (asked !== askCode) {
    setAsked(askCode);
    setAsking(true);
  }

  const remove = async (forget: () => Promise<void>) => {
    setBusy(true);
    try {
      await forget();
    } catch (error) {
      showErrorToast(translateBackendError(t, error));
    } finally {
      setBusy(false);
    }
  };

  const used = (at: number) =>
    t("integrations.access.used", {
      time: formatTimeAgo(
        Math.floor(at / 1000),
        Math.floor(Date.now() / 1000),
        i18n.language,
      ),
    });
  const removeButton = (name: string, onClick: () => void) => (
    <Button
      type="button"
      size="sm"
      variant="subtle"
      className="h-8 rounded-lg text-xs hover:text-destructive-text"
      disabled={busy}
      aria-label={t("integrations.access.removeLabel", { name })}
      onClick={onClick}
    >
      {t("integrations.access.remove")}
    </Button>
  );
  const icon = "size-3.5 shrink-0 text-muted-foreground";
  const agentIcon = <LuBot className={icon} aria-hidden="true" />;

  const browsers = tasks?.browsers ?? [];
  const computers = tasks?.computers ?? [];
  const waiting = agents?.waiting ?? [];
  const allowed = agents?.allowed ?? [];
  const callers = browsers.length + waiting.length + allowed.length > 0;
  const someone = callers || computers.length > 0;

  return (
    <SettingsPanel data-slot="access" className="mt-3">
      <div className="flex items-start gap-3">
        <FeatureIcon active={someone}>
          <LuKeyRound />
        </FeatureIcon>
        <div className="flex min-w-0 flex-1 flex-col gap-0.5">
          <h3 className="text-sm font-medium">
            {t("integrations.access.label")}
          </h3>
          <p className="text-xs leading-relaxed text-muted-foreground">
            {t("integrations.access.description")}
          </p>
        </div>
        {!asking && (
          <Button
            type="button"
            size="sm"
            variant="soft"
            data-slot="access-enter"
            className="h-8 shrink-0 rounded-lg text-xs"
            onClick={() => {
              setAsking(true);
            }}
          >
            {t("integrations.access.enterCode")}
          </Button>
        )}
      </div>

      <AnimatedDisclosureContent open={asking}>
        {asking && (
          <AccessCodeField
            onEntered={() => {
              setAsking(false);
            }}
          />
        )}
      </AnimatedDisclosureContent>

      {someone && (
        <ul className="flex flex-col gap-1 pt-4 @md:pl-7.5">
          {waiting.map((agent: McpCaller) => (
            <Row
              key={agent.id}
              slot="agent-waiting"
              icon={agentIcon}
              name={agent.name}
              note={t("integrations.access.waits")}
            >
              {null}
            </Row>
          ))}
          {browsers.map((browser) => {
            const name = browser.label ?? t("integrations.access.browser");
            return (
              <Row
                key={browser.id}
                slot="web-browser"
                icon={<LuGlobe className={icon} aria-hidden="true" />}
                name={name}
                note={used(browser.usedAt)}
              >
                {removeButton(
                  name,
                  () =>
                    void remove(async () => {
                      setTasks(await forgetWebBrowser(browser.id));
                    }),
                )}
              </Row>
            );
          })}
          {computers.map((computer) => {
            const name = computer.name ?? t("integrations.access.computer");
            return (
              <Row
                key={computer.id}
                slot="other-computer"
                icon={<LuMonitor className={icon} aria-hidden="true" />}
                name={name}
                note={used(computer.seenAt)}
              >
                {removeButton(name, () => {
                  setLeaving(computer.name);
                  setRemoving(true);
                })}
              </Row>
            );
          })}
          {allowed.map((agent) => (
            <Row
              key={agent.id}
              slot="agent-allowed"
              icon={agentIcon}
              name={agent.name}
              note={used(agent.usedAt ?? agent.at)}
            >
              {removeButton(
                agent.name,
                () =>
                  void remove(async () => {
                    setAgents(await forgetMcpAccess(agent.id));
                  }),
              )}
            </Row>
          ))}
        </ul>
      )}
      {callers && !remoteOn && (
        <p className="pt-2 text-xs text-warning-text @md:pl-7.5">
          {t("integrations.access.needsRemote")}
        </p>
      )}
      <ForeignPlansNotice className="mt-4" />
      <DeleteConfirmationDialog
        isOpen={removing}
        onClose={() => {
          setRemoving(false);
        }}
        onConfirm={async () => {
          await remove(eraseSyncedAgentChats);
          setRemoving(false);
        }}
        title={
          leaving
            ? t("integrations.access.removeComputerTitle", { name: leaving })
            : t("integrations.access.removeUnnamedComputerTitle")
        }
        description={t("integrations.access.removeComputerBody")}
        confirmButtonText={t("integrations.access.remove")}
        isLoading={busy}
      />
    </SettingsPanel>
  );
}
