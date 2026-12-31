import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { NestedPane, SidebarToggle } from "@/components/agent-shell";
import { StateDot } from "@/components/agent-tasks/parts";
import { FOCUS_RING } from "@/components/ui/focus-ring";
import { useTelegramTrouble } from "@/hooks/use-telegram";
import { cn } from "@/lib/utils";

/** The settings of the agent, each a tab of one page. */
export const SETTINGS_TABS = [
  "playbooks",
  "memory",
  "telegram",
  "console",
] as const;
export type SettingsTab = (typeof SETTINGS_TABS)[number];

/**
 * What the agent knows, where it writes to the person, and the person's own
 * agents that connect to Donut.
 */
export function AgentSettings({
  tab,
  waiting,
  onTab,
  children,
}: {
  tab: SettingsTab;
  /** Requests of connected agents that wait for the person. */
  waiting: number;
  onTab: (tab: SettingsTab) => void;
  children: ReactNode;
}) {
  const { t } = useTranslation();
  const telegramTrouble = useTelegramTrouble();
  return (
    <section
      data-slot="agent-settings"
      data-tab={tab}
      className="flex min-h-0 min-w-0 flex-1 flex-col gap-4"
    >
      <header className="flex min-h-9 shrink-0 items-center gap-3">
        <SidebarToggle />
        <h2 className="sr-only">{t("agent.work.settings")}</h2>
        <nav
          data-slot="agent-settings-tabs"
          aria-label={t("agent.work.settings")}
          className="-mx-1 flex min-w-0 items-center gap-1 overflow-x-auto px-1 [scrollbar-width:none]"
        >
          {SETTINGS_TABS.map((item) => (
            <button
              key={item}
              type="button"
              data-settings-tab={item}
              data-trouble={
                item === "telegram" && telegramTrouble ? "true" : undefined
              }
              aria-current={item === tab ? "page" : undefined}
              onClick={() => {
                onTab(item);
              }}
              className={cn(
                "flex h-8 shrink-0 cursor-pointer items-center gap-1.5 rounded-lg px-3 text-sm",
                FOCUS_RING,
                item === tab
                  ? "bg-foreground/8 font-medium"
                  : "text-muted-foreground hover:text-foreground",
              )}
            >
              {t(
                item === "telegram" ? "telegram.title" : `agent.${item}.title`,
              )}
              {item === "telegram" && telegramTrouble && (
                <span
                  role="img"
                  aria-label={t("telegram.needsLook")}
                  className="size-1.5 rounded-full bg-warning"
                />
              )}
              {item === "console" && waiting > 0 && (
                <span className="flex items-center gap-1 text-xs tabular-nums">
                  <StateDot status="running" className="size-1.5" />
                  {waiting}
                </span>
              )}
            </button>
          ))}
        </nav>
      </header>
      <NestedPane>{children}</NestedPane>
    </section>
  );
}
