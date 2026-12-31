import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { LoadingButton } from "@/components/loading-button";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogTitle,
} from "@/components/ui/dialog";
import { translateBackendError } from "@/lib/backend-errors";
import type { BrowserProfile, GroupWithCount } from "@/types";
import { applyMoves } from "./apply";
import { Column } from "./column";
import { moved, movesOf, type Plan, planOf, renamed, toggled } from "./plan";
import { groupNameOf } from "./texts";
import type { GroupSuggestion } from "./types";
import { useColumnDrag } from "./use-column-drag";

/**
 * Where each profile would go, one column for each group. A click leaves a
 * profile out, a drag or the arrow keys put it in another column.
 */
export function GroupReview({
  open,
  onOpenChange,
  suggestions,
  profiles,
  groups,
  load,
  onMoved,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  suggestions: GroupSuggestion[];
  profiles: BrowserProfile[];
  groups: GroupWithCount[];
  /** Works the suggestions out again. */
  load: () => Promise<void>;
  /** All of it is done, by the person's own click. */
  onMoved: () => void;
}) {
  const { t, i18n } = useTranslation();
  const [plan, setPlan] = useState<Plan | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [moving, setMoving] = useState(false);

  // A line that was worked out before opens at once. Without one, or asked
  // for by hand, the person waits for a new answer.
  const [ready, setReady] = useState(false);
  const known = suggestions.length > 0;
  const knownRef = useRef(known);
  knownRef.current = known;
  useEffect(() => {
    if (!open) {
      setPlan(null);
      setReady(false);
      setError(null);
      return;
    }
    if (knownRef.current) {
      setReady(true);
      return;
    }
    let here = true;
    load().then(
      () => here && setReady(true),
      (failure: unknown) => here && setError(translateBackendError(t, failure)),
    );
    return () => {
      here = false;
    };
  }, [open, load, t]);
  useEffect(() => {
    if (!ready || plan) return;
    setPlan(
      planOf(
        suggestions,
        (one) => groupNameOf(one, t, i18n.language),
        new Map(profiles.map((one) => [one.id, one])),
      ),
    );
  }, [ready, plan, suggestions, profiles, t, i18n.language]);

  const moves = useMemo(
    () => (plan ? movesOf(plan, groups) : []),
    [plan, groups],
  );
  const count = moves.reduce((sum, one) => sum + one.profileIds.length, 0);
  const unnamed = moves.some((one) => one.name === "");

  const change = useCallback(
    (next: (plan: Plan) => Plan) =>
      setPlan((before) => (before ? next(before) : before)),
    [],
  );
  const drag = useColumnDrag((id, to) => change((own) => moved(own, id, to)));

  /** Puts a profile into the column before or after its own. */
  const step = (id: string, from: number, by: -1 | 1) => {
    const to = plan?.columns[from + by];
    if (!to) return;
    change((own) => moved(own, id, to.key));
    requestAnimationFrame(() => document.getElementById(`sort-${id}`)?.focus());
  };

  const profilesRef = useRef(profiles);
  profilesRef.current = profiles;
  const apply = async () => {
    setMoving(true);
    const all = await applyMoves(moves, () => profilesRef.current);
    setMoving(false);
    if (all) {
      onMoved();
      onOpenChange(false);
    } else setPlan(null);
  };

  const empty = plan !== null && plan.columns.length === 0;
  return (
    <Dialog open={open} onOpenChange={(next) => !moving && onOpenChange(next)}>
      <DialogContent
        hideClose
        data-slot="group-review"
        className="flex max-w-5xl flex-col gap-0 overflow-hidden border-0 p-0"
        onOpenAutoFocus={(event) => {
          // Not into the name of the first group.
          event.preventDefault();
          (event.currentTarget as HTMLElement | null)?.focus();
        }}
      >
        <header className="flex flex-wrap items-center gap-2 p-4">
          <DialogTitle className="min-w-0 flex-1 text-base font-medium">
            {plan && !empty
              ? t("groupSuggestions.title", { count })
              : t("groupSuggestions.action")}
          </DialogTitle>
          <Button
            variant="soft"
            size="sm"
            disabled={moving}
            onClick={() => onOpenChange(false)}
          >
            {empty || error
              ? t("common.buttons.close")
              : t("common.buttons.cancel")}
          </Button>
          {!empty && !error && (
            <LoadingButton
              size="sm"
              className="h-8"
              isLoading={moving}
              disabled={count === 0 || unnamed}
              onClick={() => void apply()}
            >
              {t("groupSuggestions.move", { count })}
            </LoadingButton>
          )}
        </header>
        <DialogDescription className={empty || error ? "sr-only" : "px-4 pb-3"}>
          {t("groupSuggestions.hint")}
        </DialogDescription>
        {plan && !empty ? (
          <div
            ref={drag.scroller}
            className="grid min-h-0 flex-1 auto-rows-max grid-cols-[repeat(auto-fill,minmax(13rem,1fr))] gap-2.5 overflow-y-auto px-4 pb-4"
          >
            {plan.columns.map((column, place) => (
              <Column
                key={column.key}
                column={column}
                left={plan.left}
                over={drag.over === column.key}
                dragged={drag.dragged}
                disabled={moving}
                onRename={(name) =>
                  change((own) => renamed(own, column.key, name))
                }
                onToggle={(id) => change((own) => toggled(own, id))}
                onStep={(id, by) => step(id, place, by)}
                onGrab={drag.grab}
              />
            ))}
          </div>
        ) : (
          <p
            role={error ? "alert" : "status"}
            className="mx-auto max-w-sm px-6 pt-10 pb-20 text-center text-sm text-pretty text-muted-foreground"
          >
            {error ??
              (empty
                ? t("groupSuggestions.nothing")
                : t("groupSuggestions.working"))}
          </p>
        )}
      </DialogContent>
    </Dialog>
  );
}
