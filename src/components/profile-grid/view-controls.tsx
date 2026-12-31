import type { TFunction } from "i18next";
import { useTranslation } from "react-i18next";
import { LuLayoutGrid, LuRows3, LuSquare } from "react-icons/lu";
import { TILE_MAX, TILE_MIN } from "@/components/profile-grid/grid-layout";
import { FOCUS_RING } from "@/components/ui/focus-ring";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";
import {
  type ProfilesView,
  setProfilesView,
  setTileSize,
  useProfilesView,
} from "@/hooks/use-profiles-view";
import { translateBackendError } from "@/lib/backend-errors";
import { tipAnchor } from "@/lib/coach-mark";
import { showErrorToast } from "@/lib/toast-utils";
import { cn } from "@/lib/utils";

const VIEWS = [
  { id: "grid", Icon: LuLayoutGrid },
  { id: "table", Icon: LuRows3 },
] as const satisfies { id: ProfilesView; Icon: unknown }[];

/** Grid or table, at the start of the toolbar. */
export function ProfileViewSwitch({ view }: { view: ProfilesView }) {
  const { t } = useTranslation();
  return (
    <div
      role="group"
      aria-label={t("profileGrid.view.label")}
      data-slot="profile-view-switch"
      {...tipAnchor("profile-view", "bottom")}
      className="flex h-8 shrink-0 items-center gap-0.5 rounded-lg bg-foreground/5 p-0.5"
    >
      {VIEWS.map(({ id, Icon }) => (
        <Tooltip key={id} delayDuration={300}>
          <TooltipTrigger asChild>
            <button
              type="button"
              data-view={id}
              aria-pressed={view === id}
              aria-label={t(`profileGrid.view.${id}`)}
              onClick={() => {
                if (view === id) return;
                setProfilesView(id).catch((error: unknown) => {
                  showErrorToast(translateBackendError(t, error));
                });
              }}
              className={cn(
                "grid h-7 w-8 cursor-pointer place-items-center rounded-md text-muted-foreground transition-colors duration-100 hover:text-foreground aria-pressed:bg-foreground/12 aria-pressed:text-foreground",
                FOCUS_RING,
              )}
            >
              <Icon className="size-3.5" aria-hidden="true" />
            </button>
          </TooltipTrigger>
          <TooltipContent>{t(`profileGrid.view.${id}`)}</TooltipContent>
        </Tooltip>
      ))}
    </div>
  );
}

/** How large the tiles are. */
export function TileSizeSlider() {
  const { t } = useTranslation();
  const size = useProfilesView("tileSize");
  return (
    <label
      className="hidden h-8 items-center gap-2 px-1 text-muted-foreground min-[720px]:flex"
      title={t("profileGrid.size")}
      {...tipAnchor("tile-size", "bottom")}
    >
      <LuSquare className="size-2.5" aria-hidden="true" />
      <input
        type="range"
        data-slot="tile-size"
        aria-label={t("profileGrid.size")}
        min={TILE_MIN}
        max={TILE_MAX}
        value={size}
        onChange={(event) => setTileSize(Number(event.target.value))}
        className={cn("tile-size w-24 rounded-full", FOCUS_RING)}
      />
      <LuSquare className="size-3.5" aria-hidden="true" />
    </label>
  );
}

/**
 * "24 profiles, 3 open", or how many of them the filters leave, and the same
 * in fewer words for a narrow window.
 */
export function gridCounts(
  t: TFunction,
  shown: number,
  total: number,
  open: number,
): string[] {
  const count =
    shown === total
      ? t("profileGrid.count", { count: total })
      : t("profileGrid.countOf", { shown, count: total });
  return open > 0
    ? [`${count}, ${t("profileGrid.open", { count: open })}`, count]
    : [count];
}
