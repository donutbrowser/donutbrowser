import { memo, useEffect, useRef } from "react";
import { useTranslation } from "react-i18next";
import {
  LuCloud,
  LuCloudAlert,
  LuCloudUpload,
  LuCookie,
  LuFlame,
  LuLock,
  LuPuzzle,
  LuShieldBan,
  LuShieldCheck,
  LuStickyNote,
  LuTag,
  LuWifi,
  LuWifiOff,
} from "react-icons/lu";
import { ProfileFlag } from "@/components/agent-work/profile-facts";
import type { TileActions } from "@/components/profile-grid/tile-actions";
import {
  sameProps,
  type TileFact,
  type TileFactId,
  type TileModel,
  type TileRoute,
} from "@/components/profile-grid/tile-model";
import { tileRoom } from "@/components/profile-grid/tile-room";
import { usePop } from "@/components/profile-grid/use-pop";
import { NoteMark } from "@/components/profile-note/note-style";
import { FOCUS_RING } from "@/components/ui/focus-ring";
import { getOSIcon } from "@/lib/browser-utils";
import { tipAnchor } from "@/lib/coach-mark";
import { textWidth } from "@/lib/text-width";
import { cn } from "@/lib/utils";

const ICONS: Record<TileFactId, React.ComponentType<{ className?: string }>> = {
  password: LuLock,
  sync: LuCloud,
  note: LuStickyNote,
  extensions: LuPuzzle,
  tags: LuTag,
  bot: LuCookie,
  forget: LuFlame,
  dns: LuShieldBan,
};

const TARGET = cn(
  "flex h-6 shrink-0 cursor-pointer items-center justify-center rounded-md transition-colors duration-100 hover:text-foreground",
  FOCUS_RING,
);

function FactIcon({ fact, note }: { fact: TileFact; note: TileModel["note"] }) {
  if (fact.id === "note" && note && (note.icon || note.color)) {
    return (
      <NoteMark
        icon={note.icon}
        color={note.color}
        className={note.icon ? "size-3" : undefined}
      />
    );
  }
  const Icon =
    fact.id === "sync" && fact.tone === "destructive"
      ? LuCloudAlert
      : fact.id === "sync" && fact.busy
        ? LuCloudUpload
        : ICONS[fact.id];
  return (
    <Icon
      className={cn(
        "size-3",
        fact.tone === "destructive" && "text-destructive-text",
        fact.tone === "warning" && "text-warning-text",
        fact.busy && "animate-pulse text-foreground motion-reduce:animate-none",
      )}
    />
  );
}

function FactButton({
  fact,
  note,
  fresh,
  tabIndex,
  onPress,
}: {
  fact: TileFact;
  note: TileModel["note"];
  /** The tile was there before this fact. */
  fresh: boolean;
  tabIndex: number;
  onPress: (event: React.MouseEvent<HTMLButtonElement>, id: TileFactId) => void;
}) {
  const icon = useRef<HTMLSpanElement>(null);
  const look =
    fact.id === "note" ? `${note?.icon}${note?.color}${fact.label}` : fact.id;
  usePop(icon, fact.id === "sync" ? fact.id : `${look}${fact.label}`, fresh);
  return (
    <button
      type="button"
      data-slot={`tile-${fact.id}`}
      aria-label={fact.label}
      data-tip={fact.label}
      tabIndex={tabIndex}
      {...(fact.id === "dns" ? tipAnchor("row-dns") : {})}
      onClick={(event) => onPress(event, fact.id)}
      className={cn(TARGET, "w-[18px]")}
    >
      <span ref={icon} className="flex">
        <FactIcon fact={fact} note={note} />
      </span>
    </button>
  );
}

function RouteMark({ route }: { route: TileRoute }) {
  if (route.country) {
    // A white flag needs an edge on a white page.
    return (
      <ProfileFlag
        country={route.country}
        className="ring-1 ring-foreground/10"
      />
    );
  }
  const Icon =
    route.kind === "vpn"
      ? LuShieldCheck
      : route.kind === "proxy"
        ? LuWifi
        : LuWifiOff;
  return <Icon aria-hidden="true" className="size-3 shrink-0" />;
}

/**
 * The line under the name: where the profile goes out, then an icon for each
 * thing that is set, then its system. Each one is also the way to change it.
 */
export const TileFacts = memo(function TileFacts({
  profileId,
  model,
  width,
  tabIndex,
  actions,
}: {
  profileId: string;
  model: TileModel;
  /** The width of the tile. */
  width: number;
  tabIndex: number;
  actions: TileActions;
}) {
  const { t } = useTranslation();
  const { route, facts, system, name } = model;
  const room = tileRoom({
    width,
    place: textWidth(route.place, 11.5),
    icons: facts.length,
  });
  const folded = facts.slice(room.icons);
  const System = system ? getOSIcon(system) : null;
  // The facts at the last look, folded ones too: more room is no news.
  const known = useRef<ReadonlySet<TileFactId> | null>(null);
  useEffect(() => {
    known.current = new Set(facts.map((fact) => fact.id));
  }, [facts]);
  const canRoute = model.canEdit && !model.isBusy;

  const press = (
    event: React.MouseEvent<HTMLButtonElement>,
    id: TileFactId,
  ) => {
    event.stopPropagation();
    switch (id) {
      case "sync":
        actions.sync(profileId);
        break;
      case "bot":
        actions.bot(profileId);
        break;
      case "password":
      case "forget":
        actions.details(profileId, event.detail === 0 ? "keyboard" : "pointer");
        break;
      default:
        if (model.canEdit) actions.edit(profileId, id, event.currentTarget);
    }
  };

  return (
    <div className="flex h-6 items-center text-[11.5px] text-muted-foreground">
      <button
        type="button"
        data-slot="tile-proxy"
        {...tipAnchor("row-proxy")}
        data-route={route.kind}
        aria-label={t("profileTable.aria.proxy", { name, value: route.place })}
        aria-disabled={!canRoute || undefined}
        data-tip={route.label}
        tabIndex={tabIndex}
        onClick={(event) => {
          event.stopPropagation();
          if (canRoute) actions.edit(profileId, "route", event.currentTarget);
        }}
        className={cn(
          TARGET,
          "-mx-1 min-w-6 shrink justify-start gap-1.5 px-1 aria-disabled:cursor-default",
        )}
      >
        <span className="relative flex shrink-0">
          <RouteMark route={route} />
          {route.health && (
            <span
              data-slot="proxy-health-dot"
              data-health={route.health}
              className={cn(
                "absolute -top-1 -right-1 size-1.5 rounded-full ring-2 ring-background",
                route.health === "down" ? "bg-destructive" : "bg-warning",
              )}
            />
          )}
        </span>
        {room.place && <span className="truncate">{route.place}</span>}
      </button>

      <span className="ml-auto flex shrink-0 items-center">
        {facts.slice(0, room.icons).map((fact) => (
          <FactButton
            key={fact.id}
            fact={fact}
            note={model.note}
            fresh={known.current !== null && !known.current.has(fact.id)}
            tabIndex={tabIndex}
            onPress={press}
          />
        ))}
        {folded.length > 0 && (
          <button
            type="button"
            data-slot="tile-more"
            aria-label={folded.map((fact) => fact.label).join(". ")}
            data-tip={folded.map((fact) => fact.label).join("\n")}
            tabIndex={tabIndex}
            onClick={(event) => {
              event.stopPropagation();
              actions.details(
                profileId,
                event.detail === 0 ? "keyboard" : "pointer",
              );
            }}
            className={cn(TARGET, "w-6 text-[11px] tabular-nums")}
          >
            +{folded.length}
          </button>
        )}
        {System && (
          <span
            data-slot="tile-system"
            role="img"
            aria-label={model.systemName}
            data-tip={model.systemName}
            className="flex h-6 w-[18px] items-center justify-end"
          >
            <System className="size-3" aria-hidden="true" />
          </span>
        )}
      </span>
    </div>
  );
}, sameProps);
