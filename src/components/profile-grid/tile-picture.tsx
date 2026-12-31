import { memo, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { LuLock, LuPlay, LuSquare } from "react-icons/lu";
import { LivePicture } from "@/components/live-picture";
import type { TileActions } from "@/components/profile-grid/tile-actions";
import {
  sameProps,
  type TileModel,
} from "@/components/profile-grid/tile-model";
import {
  RunningLabel,
  StageLabel,
  StartingPrint,
  StateLabel,
  TileTraffic,
} from "@/components/profile-grid/tile-parts";
import { canOpen, hasPicture } from "@/components/profile-grid/tile-state";
import { ProfilePrint } from "@/components/profile-print";
import type { AgentActivityStore } from "@/components/profile-table/agent-activity";
import { isLive } from "@/components/profile-table/agent-activity";
import type { TrafficSnapshotStore } from "@/components/profile-table/traffic-snapshots";
import { useAgentRow } from "@/components/profile-table/use-agent-activity";
import { WindowEye } from "@/components/profile-table/window-eye";
import { Button } from "@/components/ui/button";
import { FOCUS_RING } from "@/components/ui/focus-ring";
import {
  useLivePicturesShown,
  usePictureHidden,
} from "@/hooks/use-live-pictures";
import type { LivePriority } from "@/lib/live-pictures";
import { cn } from "@/lib/utils";

/**
 * The way to end a launch comes under the pointer after this time. Before, the
 * pointer still rests where it pressed Launch, and the person sees the print
 * form.
 */
const CANCEL_AFTER_MS = 900;

const PRINT = "tile-print absolute left-1/2 aspect-square -translate-1/2";
/** Over half of a small tile, and never under 40 % of a large one. */
const PRINT_PLACE = "top-[47%] h-[max(40%,min(56%,5rem))]";
/** Higher and smaller: the reason below it can take two lines. */
const PRINT_PLACE_FAILED = "top-[34%] h-[max(36%,min(44%,4rem))]";

function AgentPicture({
  profileId,
  watched,
  store,
}: {
  profileId: string;
  watched: boolean;
  store: AgentActivityStore;
}) {
  const row = useAgentRow(store, profileId);
  const works = row !== undefined && isLive(row.status);
  return (
    <LivePicture
      profileId={profileId}
      priority={watched ? "watched" : works ? "agent" : "rest"}
    />
  );
}

function TileLive({
  profileId,
  watched,
  store,
}: {
  profileId: string;
  watched: boolean;
  store: AgentActivityStore | null;
}) {
  if (store) {
    return (
      <AgentPicture profileId={profileId} watched={watched} store={store} />
    );
  }
  const priority: LivePriority = watched ? "watched" : "rest";
  return <LivePicture profileId={profileId} priority={priority} />;
}

/** True some time after `on` became true. */
function useLater(on: boolean, ms: number): boolean {
  const [late, setLate] = useState(false);
  useEffect(() => {
    if (!on) return;
    const timer = window.setTimeout(() => setLate(true), ms);
    return () => {
      window.clearTimeout(timer);
      setLate(false);
    };
  }, [on, ms]);
  return late;
}

/** The round button in the middle: launch, try again, or end a launch. */
function CenterButton({
  slot,
  label,
  tip,
  disabled,
  tabIndex,
  onClick,
  children,
}: {
  slot: string;
  label: string;
  tip: string | null;
  disabled: boolean;
  tabIndex: number;
  onClick: () => void;
  children: React.ReactNode;
}) {
  return (
    <button
      type="button"
      data-slot={slot}
      aria-label={label}
      data-tip={tip || undefined}
      aria-disabled={disabled || undefined}
      tabIndex={tabIndex}
      onClick={(event) => {
        event.stopPropagation();
        if (!disabled) onClick();
      }}
      className={cn(
        "tile-center tile-idle absolute top-[47%] left-1/2 grid size-9 -translate-1/2 cursor-pointer place-items-center rounded-full bg-primary text-primary-foreground transition-[opacity,scale] duration-150 ease-[var(--ease-out)] active:scale-95 aria-disabled:cursor-not-allowed aria-disabled:bg-foreground/20 aria-disabled:text-foreground motion-reduce:transition-opacity",
        "tile-reveal",
        FOCUS_RING,
      )}
    >
      {children}
    </button>
  );
}

/** Who has the profile, what happens with it, and the way to ask for it. */
function Holder({
  holder,
  tabIndex,
  onAsk,
}: {
  holder: NonNullable<TileModel["holder"]>;
  tabIndex: number;
  onAsk: () => void;
}) {
  const { t } = useTranslation();
  const { initial, line, state, tip, canAsk } = holder;
  return (
    <>
      <span
        data-slot="tile-label"
        className={cn(
          "absolute inset-x-1.5 top-[47%] flex -translate-y-1/2 flex-col items-center gap-1.5 text-center text-[11px] leading-tight text-muted-foreground transition-opacity duration-150",
          canAsk && "tile-conceal",
        )}
      >
        <span
          aria-hidden="true"
          className="grid size-7 place-items-center rounded-full bg-foreground/8 text-xs font-medium text-foreground uppercase"
        >
          {initial}
        </span>
        <span className="w-full" data-tip={tip}>
          <span className="block truncate">{line}</span>
          {state && <span className="block truncate">{state}</span>}
        </span>
      </span>
      {canAsk && (
        <Button
          type="button"
          size="sm"
          tabIndex={tabIndex}
          data-testid="profile-team-ask"
          className={cn(
            "tile-idle absolute top-[47%] left-1/2 h-7 -translate-1/2 rounded-lg px-2.5 text-xs transition-opacity duration-150",
            "tile-reveal",
          )}
          onClick={(event) => {
            event.stopPropagation();
            onAsk();
          }}
        >
          {t("teamRequests.ask")}
        </Button>
      )}
    </>
  );
}

/**
 * The upper part of a tile: the profile's window while it runs, else its
 * print. What to do with it comes with the pointer or the focus.
 */
export const TilePicture = memo(function TilePicture({
  profileId,
  model,
  watched,
  tabIndex,
  actions,
  agentActivity,
  trafficStore,
}: {
  profileId: string;
  model: TileModel;
  /** The pointer is on the tile. */
  watched: boolean;
  tabIndex: number;
  actions: TileActions;
  agentActivity: AgentActivityStore | null;
  trafficStore: TrafficSnapshotStore;
}) {
  const { t } = useTranslation();
  const { state, name } = model;
  const shown = useLivePicturesShown();
  const hidden = usePictureHidden(profileId);
  const canCancel = useLater(state === "starting", CANCEL_AFTER_MS);
  const live = hasPicture(state);
  const runs = canOpen(state);
  const startable =
    state === "stopped" || state === "failed" || state === "elsewhere";

  return (
    <>
      {state === "starting" ? (
        <>
          <StartingPrint
            profileId={profileId}
            name={name}
            className={cn(
              PRINT,
              PRINT_PLACE,
              "tile-forms text-foreground",
              canCancel && "tile-conceal",
            )}
          />
          <span
            aria-hidden="true"
            className="tile-launched pointer-events-none absolute top-[47%] left-1/2 size-9 -translate-1/2 rounded-full bg-primary"
          />
        </>
      ) : (
        state !== "taken" && (
          <ProfilePrint
            seed={name}
            className={cn(
              PRINT,
              state === "failed" ? PRINT_PLACE_FAILED : PRINT_PLACE,
              live
                ? "text-foreground"
                : state === "failed"
                  ? "text-destructive/70"
                  : state === "foreign"
                    ? "text-foreground/20"
                    : "text-foreground/40",
              startable && "tile-conceal",
            )}
          />
        )
      )}

      {live && shown && !hidden && (
        <span
          data-folds={state === "stopping" || undefined}
          className="tile-live absolute inset-0"
        >
          <TileLive
            profileId={profileId}
            watched={watched}
            store={agentActivity}
          />
        </span>
      )}

      {state === "taken" && model.holder && (
        <Holder
          holder={model.holder}
          tabIndex={tabIndex}
          onAsk={() => actions.askFor(profileId)}
        />
      )}

      {startable && (
        <CenterButton
          slot="tile-launch"
          label={t("profileTable.aria.launch", { name })}
          tip={model.canLaunch ? null : model.hint}
          disabled={!model.canLaunch}
          tabIndex={tabIndex}
          onClick={() => actions.launch(profileId)}
        >
          {model.hasPassword ? (
            <LuLock className="size-4" />
          ) : (
            <LuPlay className="size-4 translate-x-px fill-current" />
          )}
        </CenterButton>
      )}
      {state === "starting" && canCancel && (
        <CenterButton
          slot="tile-cancel"
          label={t("profileTable.aria.cancelLaunch", { name })}
          tip={null}
          disabled={false}
          tabIndex={tabIndex}
          onClick={() => actions.cancel(profileId)}
        >
          <LuSquare className="size-3.5 fill-current" />
        </CenterButton>
      )}

      {runs && (
        <span
          className={cn(
            "tile-idle absolute top-1.5 right-1.5 flex gap-1 transition-opacity duration-150 [&>*]:bg-background/90",
            "tile-reveal",
          )}
        >
          {model.hasWindow && (
            <span
              className="rounded-md"
              data-tip={t("profileTable.menu.showWindow")}
            >
              <WindowEye
                label={t("commandPalette.actions.showWindow", { name })}
                still
                tabIndex={tabIndex}
                onShow={() => actions.showWindow(profileId)}
              />
            </span>
          )}
          <button
            type="button"
            data-slot="tile-stop"
            aria-label={t("profileTable.aria.stop", { name })}
            data-tip={model.stopHint}
            tabIndex={tabIndex}
            onClick={(event) => {
              event.stopPropagation();
              actions.stop(profileId);
            }}
            className={cn(
              "grid size-6 cursor-pointer place-items-center rounded-md text-foreground transition-colors duration-150 hover:text-destructive-text",
              FOCUS_RING,
            )}
          >
            <LuSquare className="size-3 fill-current" />
          </button>
        </span>
      )}

      {runs && (
        <TileTraffic
          profileId={profileId}
          name={name}
          store={trafficStore}
          tabIndex={tabIndex}
          onOpen={() => actions.traffic(profileId)}
        />
      )}

      {live ? (
        <span className="tile-corner pointer-events-none absolute bottom-2.5 left-1.5 flex min-w-0">
          {state === "asks" ? (
            <StateLabel
              text={model.text ?? ""}
              tone="asks"
              tabIndex={tabIndex}
              onClick={() => actions.answer(profileId)}
            />
          ) : state === "stopping" ? (
            <StateLabel text={model.text ?? ""} tone="stopping" />
          ) : model.desynced ? (
            <StateLabel text={model.desynced} tone="desynced" />
          ) : (
            <RunningLabel
              profileId={profileId}
              cloud={state === "cloud"}
              store={agentActivity}
            />
          )}
        </span>
      ) : (
        <span
          className={cn(
            "pointer-events-none absolute inset-x-2 bottom-1.5 flex text-[11px] leading-snug",
            state === "failed"
              ? "text-destructive-text"
              : "text-muted-foreground",
          )}
        >
          {state === "starting" ? (
            <StageLabel profileId={profileId} />
          ) : state === "taken" ? null : (
            <span
              data-slot="tile-label"
              data-tip={
                state === "stopped" ? undefined : (model.hint ?? undefined)
              }
              className={cn(
                "pointer-events-auto",
                state === "failed" ? "line-clamp-2 text-balance" : "truncate",
              )}
            >
              {model.text ?? model.ago}
            </span>
          )}
        </span>
      )}
    </>
  );
}, sameProps);
