import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { LuPlus, LuTrash2 } from "react-icons/lu";
import { Button } from "@/components/ui/button";
import { FOCUS_RING } from "@/components/ui/focus-ring";
import { Input } from "@/components/ui/input";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import {
  AGENT_COLUMN_TYPES,
  type AgentColumn,
  MAX_COLUMNS,
} from "@/lib/agent-tasks";
import { cn } from "@/lib/utils";

/**
 * "You get: shop, new orders, problems": the columns of the result, in one
 * row under the task. A click on a column changes it.
 */
export function ColumnsRow({
  columns,
  onChange,
}: {
  columns: AgentColumn[];
  onChange: (columns: AgentColumn[]) => void;
}) {
  const { t } = useTranslation();
  const id = useId();
  const [open, setOpen] = useState<number | null>(null);
  const set = (index: number, patch: Partial<AgentColumn>) => {
    onChange(
      columns.map((column, at) =>
        at === index ? { ...column, ...patch } : column,
      ),
    );
  };
  const close = () => {
    setOpen(null);
    // A column that never got a name is not one.
    const named = columns.filter((column) => column.name.trim());
    if (named.length !== columns.length) onChange(named);
  };
  return (
    <div
      data-slot="agent-columns"
      className="flex min-w-0 flex-wrap items-center gap-1 px-2.5 text-xs"
    >
      <span className="mr-1 text-muted-foreground">
        {t("agent.work.youGet")}
      </span>
      {columns.length === 0 && (
        <span className="mr-1">{t("agent.work.oneAnswer")}</span>
      )}
      {columns.map((column, index) => (
        <Popover
          // Columns have no id of their own; their place is their identity.
          key={index}
          open={open === index}
          onOpenChange={(next) => {
            if (next) setOpen(index);
            else close();
          }}
        >
          <PopoverTrigger asChild>
            <button
              type="button"
              data-slot="agent-column"
              className={cn(
                "h-6 max-w-40 cursor-pointer truncate rounded-md bg-foreground/8 px-2 font-medium hover:bg-foreground/12",
                FOCUS_RING,
              )}
            >
              {column.name || t("agent.output.namePlaceholder")}
            </button>
          </PopoverTrigger>
          <PopoverContent
            align="start"
            className="flex w-60 flex-col gap-2 p-3"
          >
            <label htmlFor={`${id}-${index}`} className="sr-only">
              {t("agent.output.name")}
            </label>
            <Input
              id={`${id}-${index}`}
              value={column.name}
              maxLength={60}
              autoFocus
              placeholder={t("agent.output.namePlaceholder")}
              data-slot="agent-column-name"
              className="h-8 text-xs md:text-xs"
              onChange={(event) => {
                // A new name is a new column: nobody said that it counts.
                set(index, { name: event.target.value, count: undefined });
              }}
              onKeyDown={(event) => {
                if (event.key !== "Enter") return;
                event.preventDefault();
                close();
              }}
            />
            <div
              role="group"
              aria-label={t("agent.output.type")}
              className="flex flex-wrap items-center gap-0.5"
            >
              {AGENT_COLUMN_TYPES.map((type) => (
                <button
                  key={type}
                  type="button"
                  aria-pressed={column.type === type}
                  data-slot="agent-column-type"
                  data-type={type}
                  className={cn(
                    "h-7 cursor-pointer rounded-md px-2 text-xs",
                    FOCUS_RING,
                    column.type === type
                      ? "bg-foreground/10 font-medium"
                      : "text-muted-foreground hover:text-foreground",
                  )}
                  onClick={() => {
                    set(index, { type });
                  }}
                >
                  {t(`agent.output.types.${type}`)}
                </button>
              ))}
              <Button
                type="button"
                variant="subtle"
                size="sm"
                aria-label={t("agent.output.remove")}
                title={t("agent.output.remove")}
                className="ml-auto size-7 rounded-md p-0"
                onClick={() => {
                  setOpen(null);
                  onChange(columns.filter((_, at) => at !== index));
                }}
              >
                <LuTrash2 className="size-3.5" aria-hidden="true" />
              </Button>
            </div>
          </PopoverContent>
        </Popover>
      ))}
      {columns.length < MAX_COLUMNS && (
        <button
          type="button"
          data-slot="agent-column-add"
          aria-label={t("agent.output.add")}
          title={t("agent.output.add")}
          className={cn(
            "grid size-6 cursor-pointer place-items-center rounded-md text-muted-foreground hover:bg-foreground/8 hover:text-foreground",
            FOCUS_RING,
          )}
          onClick={() => {
            onChange([...columns, { name: "", type: "text" }]);
            setOpen(columns.length);
          }}
        >
          <LuPlus className="size-3.5" aria-hidden="true" />
        </button>
      )}
    </div>
  );
}
