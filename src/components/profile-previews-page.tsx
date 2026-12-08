import { openUrl } from "@tauri-apps/plugin-opener";
import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { LuArrowLeft, LuLayoutGrid } from "react-icons/lu";
import { EntityEmptyState } from "@/components/entity-empty-state";
import { LiveWindow } from "@/components/live-window";
import { Button } from "@/components/ui/button";
import { FOCUS_RING } from "@/components/ui/focus-ring";
import { type LiveViewSize, useLiveViews } from "@/hooks/use-live-views";
import { showProfileWindow } from "@/lib/agent-console";
import { translateBackendError } from "@/lib/backend-errors";
import { PRICING_URL } from "@/lib/plan-labels";
import { showErrorToast } from "@/lib/toast-utils";
import { cn } from "@/lib/utils";
import type { BrowserProfile } from "@/types";

/** A tile: sharp on a 2x screen, two pictures a second. */
const TILE: LiveViewSize = { maxWidth: 640, maxHeight: 400, fps: 2 };
/** The window in use: as sharp as the screen, smooth enough to scroll. */
const IN_USE_FPS = 15;
const IN_USE_MAX_SIDE = 1920;

function inUseSize(): LiveViewSize {
  const scale = window.devicePixelRatio || 1;
  return {
    maxWidth: Math.min(IN_USE_MAX_SIDE, Math.round(window.innerWidth * scale)),
    maxHeight: Math.min(
      IN_USE_MAX_SIDE,
      Math.round(window.innerHeight * scale),
    ),
    fps: IN_USE_FPS,
  };
}

export function ProfilePreviewsPage({
  profiles,
  runningProfileIds,
  unlocked,
}: {
  profiles: BrowserProfile[];
  runningProfileIds: ReadonlySet<string>;
  /** Live previews come with browser automation (Pro and up). */
  unlocked: boolean;
}) {
  const { t } = useTranslation();
  const running = useMemo(
    () =>
      profiles
        .filter((profile) => runningProfileIds.has(profile.id))
        .sort((a, b) => a.name.localeCompare(b.name)),
    [profiles, runningProfileIds],
  );
  const [inUseId, setInUseId] = useState<string | null>(null);
  const inUse = running.find((profile) => profile.id === inUseId) ?? null;
  const sizes = useMemo(
    () =>
      inUse
        ? { [inUse.id]: inUseSize() }
        : Object.fromEntries(running.map((profile) => [profile.id, TILE])),
    [inUse, running],
  );
  const frames = useLiveViews(sizes, unlocked);

  const show = (profile: BrowserProfile) => {
    void showProfileWindow(profile.id).catch((error: unknown) => {
      showErrorToast(translateBackendError(t, error));
    });
  };

  return (
    <div
      data-slot="profile-previews"
      className="flex min-h-0 flex-1 flex-col overflow-y-auto px-6 pt-4 pb-8"
    >
      <div className="mx-auto flex w-full max-w-5xl flex-1 flex-col gap-4">
        {!unlocked ? (
          <EntityEmptyState
            entity="previews"
            icon={LuLayoutGrid}
            title={t("previews.locked")}
          >
            <Button
              variant="soft"
              size="sm"
              onClick={() => void openUrl(PRICING_URL)}
            >
              {t("previews.seePlans")}
            </Button>
          </EntityEmptyState>
        ) : inUse ? (
          <>
            <div className="flex min-w-0 items-center gap-2">
              <Button
                variant="subtle"
                size="sm"
                data-slot="live-window-back"
                onClick={() => setInUseId(null)}
              >
                <LuArrowLeft aria-hidden="true" />
                {t("previews.back")}
              </Button>
              <span className="truncate text-sm font-medium">{inUse.name}</span>
              {frames[inUse.id]?.host && (
                <span className="truncate text-xs text-muted-foreground">
                  {frames[inUse.id]?.host}
                </span>
              )}
              <Button
                variant="soft"
                size="sm"
                className="ml-auto"
                onClick={() => show(inUse)}
              >
                {t("previews.showWindow")}
              </Button>
            </div>
            <LiveWindow
              profileId={inUse.id}
              frame={frames[inUse.id]}
              label={t("previews.liveWindowLabel", { name: inUse.name })}
            />
          </>
        ) : running.length === 0 ? (
          <EntityEmptyState
            entity="previews"
            icon={LuLayoutGrid}
            title={t("previews.empty")}
            description={t("previews.emptyBody")}
          />
        ) : (
          <>
            <p className="text-xs text-muted-foreground">
              {t("previews.description")}
            </p>
            <ul className="grid grid-cols-[repeat(auto-fill,minmax(16rem,1fr))] gap-x-4 gap-y-5">
              {running.map((profile) => {
                const frame = frames[profile.id];
                return (
                  <li key={profile.id}>
                    <button
                      type="button"
                      data-slot="profile-preview"
                      data-profile-id={profile.id}
                      onClick={() => setInUseId(profile.id)}
                      aria-label={t("previews.useHere", {
                        name: profile.name,
                      })}
                      className={cn(
                        "group flex w-full cursor-pointer flex-col gap-2 rounded-xl text-left",
                        FOCUS_RING,
                      )}
                    >
                      <span className="relative block aspect-[16/10] w-full overflow-hidden rounded-xl bg-foreground/5">
                        {frame ? (
                          <img
                            src={frame.image}
                            alt=""
                            className="size-full object-cover object-top transition-transform duration-300 ease-out group-hover:scale-[1.02] motion-reduce:transition-none"
                          />
                        ) : (
                          <span className="block size-full animate-pulse bg-foreground/5 motion-reduce:animate-none" />
                        )}
                      </span>
                      <span className="flex min-w-0 items-baseline gap-2 px-0.5">
                        <span className="truncate text-sm font-medium">
                          {profile.name}
                        </span>
                        {frame?.host && (
                          <span className="truncate text-xs text-muted-foreground">
                            {frame.host}
                          </span>
                        )}
                      </span>
                    </button>
                  </li>
                );
              })}
            </ul>
          </>
        )}
      </div>
    </div>
  );
}
