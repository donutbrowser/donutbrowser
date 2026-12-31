import { useTranslation } from "react-i18next";
import { LuArrowRight } from "react-icons/lu";
import type { ComposerFill } from "@/components/agent-chat/composer";
import { TemplateIcons } from "@/components/agent-chat/template-icons";
import { FOCUS_RING } from "@/components/ui/focus-ring";
import type { AgentColumn, AgentColumnType } from "@/lib/agent-tasks";
import { cn } from "@/lib/utils";

/** Complete tasks: nothing to fill in, and what each gives back. */
const SUGGESTIONS: readonly {
  id: string;
  marks: string[];
  icon: string | null;
  columns: readonly [key: string, type: AgentColumnType][];
}[] = [
  {
    id: "orders",
    marks: ["amazon", "ebay", "etsy"],
    icon: null,
    columns: [
      ["orders", "number"],
      ["problems", "text"],
    ],
  },
  {
    id: "signedIn",
    marks: [],
    icon: "log-in",
    columns: [
      ["account", "text"],
      ["signedIn", "bool"],
      ["notices", "text"],
    ],
  },
  {
    id: "match",
    marks: [],
    icon: "fingerprint",
    columns: [
      ["ip", "text"],
      ["country", "text"],
      ["match", "bool"],
    ],
  },
];

export function Suggestions({
  onPick,
  onShowAll,
}: {
  onPick: (fill: Omit<ComposerFill, "nonce">) => void;
  onShowAll: () => void;
}) {
  const { t } = useTranslation();
  return (
    <section
      data-slot="ask-suggestions"
      aria-label={t("agent.templates.title")}
      className="flex flex-col gap-2"
    >
      <ul className="grid gap-2 @[40rem]:grid-cols-3">
        {SUGGESTIONS.map(({ id, marks, icon, columns }) => {
          const named: AgentColumn[] = columns.map(([key, type]) => ({
            name: t(`agent.work.columns.${key}`),
            type,
          }));
          return (
            <li key={id}>
              <button
                type="button"
                data-slot="ask-suggestion"
                data-suggestion={id}
                className={cn(
                  "flex min-h-22 w-full cursor-pointer flex-col justify-between gap-4 rounded-xl bg-foreground/4 p-3.5 text-left transition-colors duration-150 hover:bg-foreground/8 motion-reduce:transition-none",
                  FOCUS_RING,
                )}
                onClick={() => {
                  onPick({
                    text: t(`agent.work.suggestions.${id}.prompt`),
                    name: t(`agent.work.suggestions.${id}.title`),
                    repeat: { kind: "once" },
                    effort: null,
                    columns: named,
                  });
                }}
              >
                <span className="text-sm leading-5 font-medium text-balance">
                  {t(`agent.work.suggestions.${id}.title`)}
                </span>
                <TemplateIcons template={{ marks, icon }} />
              </button>
            </li>
          );
        })}
      </ul>
      <button
        type="button"
        data-slot="agent-templates-all"
        className={cn(
          "flex h-8 cursor-pointer items-center gap-1.5 self-start rounded-lg px-3 text-xs text-muted-foreground hover:text-foreground",
          FOCUS_RING,
        )}
        onClick={onShowAll}
      >
        {t("agent.templates.all")}
        <LuArrowRight className="size-3.5" aria-hidden="true" />
      </button>
    </section>
  );
}
