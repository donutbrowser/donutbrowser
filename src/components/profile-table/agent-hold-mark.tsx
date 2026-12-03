import { useState } from "react";
import { useTranslation } from "react-i18next";
import { LuHand, LuUndo2 } from "react-icons/lu";
import { Button } from "@/components/ui/button";
import { FOCUS_RING } from "@/components/ui/focus-ring";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { cn } from "@/lib/utils";

/**
 * On a profile row the person holds: agents cannot use the profile until it
 * is handed back, from here or from the alert above the page.
 */
export function AgentHoldMark({
  profileName,
  helping,
  onHandBack,
}: {
  profileName: string;
  /** An agent asked for help here; otherwise the person took it over. */
  helping: boolean;
  onHandBack: () => Promise<boolean>;
}) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const label = t("agent.alerts.held", { profile: profileName });
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <button
          type="button"
          data-slot="profile-agent-hold"
          aria-label={label}
          className={cn(
            "grid size-5 shrink-0 cursor-pointer place-items-center rounded-md",
            helping
              ? "text-warning-text hover:bg-warning/10"
              : "text-muted-foreground hover:bg-foreground/8",
            FOCUS_RING,
          )}
        >
          <LuHand className="size-3.5" aria-hidden="true" />
        </button>
      </PopoverTrigger>
      <PopoverContent align="start" className="flex w-64 flex-col gap-2 p-3">
        <p className="text-sm font-medium">{label}</p>
        <p className="text-xs text-muted-foreground">
          {t(helping ? "agent.alerts.helpHint" : "agent.alerts.heldHint")}
        </p>
        <Button
          type="button"
          size="sm"
          className="self-end rounded-lg text-xs"
          disabled={busy}
          data-testid="profile-agent-hand-back"
          onClick={async () => {
            setBusy(true);
            const ok = await onHandBack();
            setBusy(false);
            if (ok) setOpen(false);
          }}
        >
          <LuUndo2 className="size-3.5" aria-hidden="true" />
          {t("agent.actions.handBack")}
        </Button>
      </PopoverContent>
    </Popover>
  );
}
