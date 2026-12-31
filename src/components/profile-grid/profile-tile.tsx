import { memo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { LuCheck, LuPin } from "react-icons/lu";
import type { TileActions } from "@/components/profile-grid/tile-actions";
import { TileFacts } from "@/components/profile-grid/tile-facts";
import {
  sameProps,
  type TileModel,
} from "@/components/profile-grid/tile-model";
import { TilePicture } from "@/components/profile-grid/tile-picture";
import type { TileState } from "@/components/profile-grid/tile-state";
import { usePop } from "@/components/profile-grid/use-pop";
import { ProfileStatusDot } from "@/components/profile-statuses-dialog";
import type { AgentActivityStore } from "@/components/profile-table/agent-activity";
import type { TrafficSnapshotStore } from "@/components/profile-table/traffic-snapshots";
import { useAgentIntro } from "@/components/profile-table/use-agent-activity";
import { FOCUS_RING } from "@/components/ui/focus-ring";
import { tipAnchor } from "@/lib/coach-mark";
import { cn } from "@/lib/utils";

/** A state in words, for a screen reader. */
const STATE_KEYS: Record<TileState, string> = {
  starting: "profileTable.launchTooltip.launching",
  stopping: "profileTable.launchTooltip.stopping",
  asks: "agent.tasks.status.needs_approval",
  running: "common.status.running",
  cloud: "profileGrid.cloud",
  returning: "profileMotion.handoffReturning",
  taken: "backendErrors.profileLockedElsewhere",
  elsewhere: "profileGrid.elsewhere",
  foreign: "tables.stopped",
  failed: "appFeedback.launch.failed",
  stopped: "tables.stopped",
};

interface ProfileTileProps {
  profileId: string;
  model: TileModel;
  selected: boolean;
  /** Something is selected, so every tile shows its check box. */
  picking: boolean;
  /** The grid's one tab stop. */
  active: boolean;
  columnIndex: number;
  width: number;
  actions: TileActions;
  agentActivity: AgentActivityStore | null;
  trafficStore: TrafficSnapshotStore;
  /** The name while it is edited in place. */
  editor: React.ReactNode;
  /** Set while a new profile's tile flashes once. */
  flashAt: number | null;
}

/**
 * One profile in the grid: its window or its print, its name, and its facts.
 * Drawn again only when one of these changes. A picture never does that.
 */
export const ProfileTile = memo(function ProfileTile({
  profileId,
  model,
  selected,
  picking,
  active,
  columnIndex,
  width,
  actions,
  agentActivity,
  trafficStore,
  editor,
  flashAt,
}: ProfileTileProps) {
  const { t } = useTranslation();
  const [watched, setWatched] = useState(false);
  const { state, name, status } = model;
  const tabIndex = active ? 0 : -1;
  const intro = useAgentIntro(agentActivity, profileId);
  const dot = useRef<HTMLSpanElement>(null);
  usePop(dot, status?.name ?? "", false);
  return (
    <div
      id={`tile-${profileId}`}
      role="gridcell"
      aria-colindex={columnIndex + 1}
      aria-selected={selected}
      aria-label={[
        name,
        t(STATE_KEYS[state]),
        model.text,
        status?.name,
        model.route.place,
        model.systemName,
      ]
        .filter(Boolean)
        .join(", ")}
      data-slot="profile-tile"
      {...tipAnchor("tile")}
      data-profile-id={profileId}
      data-state={state}
      data-selected={selected || undefined}
      data-picking={picking || undefined}
      data-moving={model.isMoving || undefined}
      data-inspected={model.isInspected || undefined}
      tabIndex={tabIndex}
      onPointerEnter={() => setWatched(true)}
      onPointerLeave={() => setWatched(false)}
      className="group/tile tile relative min-w-0 outline-none"
    >
      <div
        data-slot="tile-picture"
        {...tipAnchor(intro ? "agent-intro" : "row-launch")}
        className="tile-picture relative aspect-[16/10] w-full rounded-lg"
      >
        <div className="tile-inner absolute inset-0 isolate overflow-hidden rounded-lg">
          <TilePicture
            profileId={profileId}
            model={model}
            watched={watched}
            tabIndex={tabIndex}
            actions={actions}
            agentActivity={agentActivity}
            trafficStore={trafficStore}
          />
          {flashAt !== null && (
            <span
              key={flashAt}
              aria-hidden="true"
              data-slot="profile-row-flash"
              className="tile-flash pointer-events-none absolute inset-0 bg-primary/12"
            />
          )}
        </div>
      </div>

      <button
        type="button"
        role="checkbox"
        aria-checked={selected}
        aria-label={t("tables.selectRowNamed", { name })}
        data-slot="tile-check"
        tabIndex={tabIndex}
        onClick={(event) => {
          event.stopPropagation();
          actions.select(profileId, event.shiftKey);
        }}
        className={cn(
          "tile-reveal absolute top-0.5 left-0.5 grid size-7 cursor-pointer place-items-center rounded-md transition-opacity duration-150 group-data-[picking]/tile:opacity-100",
          FOCUS_RING,
        )}
      >
        <span
          className={cn(
            "tile-check-box grid size-[18px] place-items-center rounded-[5px]",
            selected
              ? "bg-primary text-primary-foreground"
              : "bg-background/85 ring-[1.5px] ring-foreground/60 ring-inset",
          )}
        >
          <LuCheck aria-hidden="true" className="tile-check-mark size-3" />
        </span>
      </button>

      <div className="mt-0.5 flex h-6 items-center px-0.5">
        {(status || (model.usesStatuses && model.canEdit)) && (
          <button
            type="button"
            data-slot="tile-status"
            {...tipAnchor("row-status")}
            aria-label={`${t("profileTable.aria.status", { name })}: ${status?.name ?? t("profileStatuses.none")}`}
            data-tip={status?.name ?? t("profileStatuses.none")}
            tabIndex={tabIndex}
            onClick={(event) => {
              event.stopPropagation();
              if (model.canEdit) {
                actions.edit(profileId, "status", event.currentTarget);
              }
            }}
            className={cn(
              "-ml-1.5 grid h-6 w-5 shrink-0 cursor-pointer place-items-center rounded-md",
              FOCUS_RING,
            )}
          >
            <span ref={dot} className="flex">
              {status ? (
                <ProfileStatusDot color={status.color} className="size-1.5" />
              ) : (
                <span
                  aria-hidden="true"
                  className="size-1.5 rounded-full ring-1 ring-foreground/35"
                />
              )}
            </span>
          </button>
        )}
        {editor ?? (
          <button
            type="button"
            data-slot="tile-name"
            {...tipAnchor("row-inspect")}
            data-tip-cut={name}
            tabIndex={tabIndex}
            onClick={(event) => {
              event.stopPropagation();
              actions.details(
                profileId,
                event.detail === 0 ? "keyboard" : "pointer",
              );
            }}
            className={cn(
              "flex h-6 min-w-0 cursor-pointer items-center rounded-md text-[13px] font-medium",
              FOCUS_RING,
            )}
          >
            <span className="truncate">{name}</span>
          </button>
        )}
        {model.isPinned && (
          <LuPin
            data-slot="profile-pinned"
            aria-label={t("profileTable.pinned")}
            className="ml-1 size-3 shrink-0 text-muted-foreground"
          />
        )}
      </div>
      <div className="px-0.5">
        <TileFacts
          profileId={profileId}
          model={model}
          width={width}
          tabIndex={tabIndex}
          actions={actions}
        />
      </div>
    </div>
  );
}, sameProps);
