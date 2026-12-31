import { useTranslation } from "react-i18next";
import { LuCloud, LuTriangleAlert } from "react-icons/lu";
import { ProfilePrint } from "@/components/profile-print";
import {
  type AgentActivityStore,
  isLive,
} from "@/components/profile-table/agent-activity";
import { agentRowLine } from "@/components/profile-table/agent-cell";
import {
  formatBandwidth,
  useTrafficSnapshot,
} from "@/components/profile-table/traffic-cell";
import type { TrafficSnapshotStore } from "@/components/profile-table/traffic-snapshots";
import { useAgentRow } from "@/components/profile-table/use-agent-activity";
import {
  type LaunchStage,
  useLaunchActivity,
} from "@/hooks/use-launch-activity";
import { useLiveAge, useLiveHost } from "@/hooks/use-live-pictures";
import { formatTimeAgo } from "@/lib/relative-time";
import { cn } from "@/lib/utils";

/** The ridge of the print that forms at each stage of a launch. */
const STAGE_RIDGE: Record<LaunchStage, number> = {
  queued: 0,
  preparing: 1,
  network: 2,
  extensions: 3,
  starting: 4,
  running: 4,
  failed: 4,
  cancelled: 4,
};

const LABEL =
  "pointer-events-auto flex h-5 min-w-0 items-center gap-1 rounded-md px-1.5 text-[11px] leading-none";
/** On a picture, whatever its colors are. */
const ON_PICTURE = "bg-background/90 text-foreground";

/** A launch: the print forms ridge by ridge, and the stage says what for. */
export function StartingPrint({
  profileId,
  name,
  className,
}: {
  profileId: string;
  name: string;
  className: string;
}) {
  const stage = useLaunchActivity(profileId).at(-1)?.stage ?? "queued";
  return (
    <ProfilePrint
      seed={name}
      forming={STAGE_RIDGE[stage]}
      className={className}
    />
  );
}

export function StageLabel({ profileId }: { profileId: string }) {
  const { t } = useTranslation();
  const stage = useLaunchActivity(profileId).at(-1)?.stage;
  return (
    <span data-slot="tile-label" className="truncate" aria-live="polite">
      {stage && stage !== "failed" && stage !== "cancelled"
        ? t(`appFeedback.launch.${stage}`)
        : t("profileTable.launchTooltip.launching")}
    </span>
  );
}

/** Where a running window is: the site, or when it was last in sight. */
function PlaceLabel({
  profileId,
  cloud,
}: {
  profileId: string;
  cloud: boolean;
}) {
  const { t, i18n } = useTranslation();
  const host = useLiveHost(profileId);
  const age = useLiveAge(profileId);
  const now = Math.floor(Date.now() / 1000);
  const ago =
    age === null
      ? null
      : formatTimeAgo(now - age * 60, now, i18n.language, "narrow");
  const text =
    host || (cloud ? t("profileGrid.cloud") : t("common.status.running"));
  return (
    <span
      data-slot="tile-label"
      data-tip={[cloud && host ? t("profileGrid.cloud") : null, host, ago]
        .filter(Boolean)
        .join(", ")}
      className={cn(LABEL, ON_PICTURE)}
    >
      {cloud && <LuCloud aria-hidden="true" className="size-3 shrink-0" />}
      <span className={cn("truncate", ago && "text-muted-foreground")}>
        {ago ?? text}
      </span>
    </span>
  );
}

function WorkLabel({
  profileId,
  cloud,
  store,
}: {
  profileId: string;
  cloud: boolean;
  store: AgentActivityStore;
}) {
  const { t } = useTranslation();
  const row = useAgentRow(store, profileId);
  if (!row || !isLive(row.status)) {
    return <PlaceLabel profileId={profileId} cloud={cloud} />;
  }
  const line = agentRowLine(t, row);
  return (
    <span
      data-slot="tile-label"
      data-tip={line}
      className={cn(LABEL, ON_PICTURE)}
    >
      <span aria-hidden="true" className="tile-work" />
      <span className="truncate">{line}</span>
    </span>
  );
}

/** The label on a live picture: what the agent does, else the site. */
export function RunningLabel({
  profileId,
  cloud,
  store,
}: {
  profileId: string;
  cloud: boolean;
  store: AgentActivityStore | null;
}) {
  return store ? (
    <WorkLabel profileId={profileId} cloud={cloud} store={store} />
  ) : (
    <PlaceLabel profileId={profileId} cloud={cloud} />
  );
}

/** A state in words that needs no picture behind it, or covers it. */
export function StateLabel({
  text,
  tone,
  onClick,
  tabIndex,
}: {
  text: string;
  tone: "asks" | "stopping" | "desynced";
  onClick?: () => void;
  tabIndex?: number;
}) {
  const inner = (
    <>
      {tone === "desynced" && (
        <LuTriangleAlert
          aria-hidden="true"
          className="size-3 shrink-0 text-warning-text"
        />
      )}
      <span className="truncate">{text}</span>
    </>
  );
  const look = cn(
    LABEL,
    tone === "asks"
      ? "bg-warning font-medium text-warning-foreground"
      : ON_PICTURE,
  );
  return onClick ? (
    <button
      type="button"
      data-slot="tile-label"
      data-tip={text}
      tabIndex={tabIndex}
      className={cn(look, "cursor-pointer")}
      onClick={(event) => {
        event.stopPropagation();
        onClick();
      }}
    >
      {inner}
    </button>
  ) : (
    <span data-slot="tile-label" data-tip={text} className={look}>
      {inner}
    </span>
  );
}

const POINTS = 60;
const HEIGHT = 10;

/** The last minute as one line, scaled to its own peak. */
function trafficLine(
  recent: readonly {
    timestamp: number;
    bytes_sent: number;
    bytes_received: number;
  }[],
): string | null {
  const now = Math.floor(Date.now() / 1000);
  const values = new Array<number>(POINTS).fill(0);
  let peak = 0;
  for (const point of recent) {
    const at = POINTS - 1 - (now - point.timestamp);
    if (at < 0 || at >= POINTS) continue;
    values[at] = point.bytes_sent + point.bytes_received;
    peak = Math.max(peak, values[at]);
  }
  if (peak === 0) return null;
  return values
    .map((value, at) => {
      const y = HEIGHT - 1 - (value / peak) * (HEIGHT - 2);
      return `${at === 0 ? "M" : "L"}${at} ${y.toFixed(1)}`;
    })
    .join("");
}

/**
 * The traffic of a running profile, one line on the lower edge of its
 * picture. The numbers come with the pointer or the focus.
 */
export function TileTraffic({
  profileId,
  name,
  store,
  tabIndex,
  onOpen,
}: {
  profileId: string;
  name: string;
  store: TrafficSnapshotStore;
  tabIndex: number;
  onOpen: () => void;
}) {
  const { t } = useTranslation();
  const snapshot = useTrafficSnapshot(store, profileId);
  const line = snapshot ? trafficLine(snapshot.recent_bandwidth ?? []) : null;
  const rate =
    (snapshot?.current_bytes_sent ?? 0) +
    (snapshot?.current_bytes_received ?? 0);
  return (
    <button
      type="button"
      data-slot="tile-traffic"
      tabIndex={tabIndex}
      aria-label={t("profileTable.aria.traffic", { name })}
      data-tip={t("traffic.title")}
      onClick={(event) => {
        event.stopPropagation();
        onOpen();
      }}
      className="group/traffic absolute inset-x-0 bottom-0 flex h-6 cursor-pointer items-end justify-end outline-none"
    >
      <svg
        aria-hidden="true"
        viewBox={`0 0 ${POINTS - 1} ${HEIGHT}`}
        preserveAspectRatio="none"
        className="absolute inset-x-0 bottom-0 h-2 w-full"
        fill="none"
        strokeLinejoin="round"
      >
        {line && (
          <>
            <path
              d={line}
              vectorEffect="non-scaling-stroke"
              strokeWidth={3}
              className="tile-line-edge"
            />
            <path
              d={line}
              vectorEffect="non-scaling-stroke"
              strokeWidth={1}
              className="tile-line"
            />
          </>
        )}
      </svg>
      <span
        className={cn(
          LABEL,
          ON_PICTURE,
          "tile-reveal relative mr-1.5 mb-2.5 shrink-0 tabular-nums transition-opacity duration-150 group-focus-visible/traffic:ring-2 group-focus-visible/traffic:ring-ring",
        )}
      >
        {formatBandwidth(rate)}
      </span>
    </button>
  );
}
