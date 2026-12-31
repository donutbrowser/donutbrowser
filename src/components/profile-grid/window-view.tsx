import { useCallback, useEffect, useLayoutEffect, useRef } from "react";
import { useTranslation } from "react-i18next";
import { LuArrowLeft } from "react-icons/lu";
import { LiveWindow } from "@/components/live-window";
import { TRAVEL } from "@/components/profile-grid/spring";
import { Button } from "@/components/ui/button";
import { useLiveHost, useLivePageSize } from "@/hooks/use-live-pictures";
import { featureUsed } from "@/lib/feature-use";
import type { BrowserProfile } from "@/types";

const IN_MS = 260;
const OUT_MS = 180;

/** From where a tile's picture is to where `box` is, as a transform. */
function fromTile(profileId: string, box: HTMLElement): Keyframe | null {
  const tile = document
    .getElementById(`tile-${profileId}`)
    ?.querySelector("[data-slot='tile-picture']")
    ?.getBoundingClientRect();
  const to = box.getBoundingClientRect();
  if (!tile || tile.width === 0 || to.width === 0) return null;
  return {
    transform: `translate(${tile.left - to.left}px, ${tile.top - to.top}px) scale(${tile.width / to.width})`,
    transformOrigin: "0 0",
  };
}

/**
 * One window, large, over the grid. It grows out of its tile and goes back
 * into it. With browser automation in the plan it takes the pointer and the
 * keys. Without, it shows the page, and "Show window" leads to the real one.
 */
export function WindowView({
  profile,
  usable,
  moves,
  hasWindow,
  onShowWindow,
  onClose,
}: {
  profile: BrowserProfile;
  usable: boolean;
  /** Motion may run. */
  moves: boolean;
  /** The browser runs on this computer, so there is a window to show. */
  hasWindow: boolean;
  onShowWindow: () => void;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  useEffect(() => featureUsed("livePictures"), []);
  const host = useLiveHost(profile.id);
  const page = useLivePageSize(profile.id);
  const ratio = page ? page.width / page.height : 16 / 10;
  const box = useRef<HTMLDivElement>(null);
  const cover = useRef<HTMLDivElement>(null);
  const bar = useRef<HTMLDivElement>(null);
  const back = useRef<HTMLButtonElement>(null);
  const leaving = useRef(false);

  // biome-ignore lint/correctness/useExhaustiveDependencies: the way in plays once
  useLayoutEffect(() => {
    back.current?.focus({ preventScroll: true });
    const from = moves && box.current && fromTile(profile.id, box.current);
    if (!from) return;
    const timing = { duration: IN_MS, easing: TRAVEL };
    box.current?.animate(
      [from, { transform: "none", transformOrigin: "0 0" }],
      timing,
    );
    for (const part of [cover, bar]) {
      part.current?.animate([{ opacity: 0 }, { opacity: 1 }], timing);
    }
  }, []);

  const leave = useCallback(() => {
    if (leaving.current) return;
    leaving.current = true;
    const to = moves && box.current && fromTile(profile.id, box.current);
    if (!to) {
      onClose();
      return;
    }
    const timing: KeyframeAnimationOptions = {
      duration: OUT_MS,
      easing: TRAVEL,
      fill: "forwards",
    };
    box.current?.animate(
      [{ transform: "none", transformOrigin: "0 0" }, to],
      timing,
    );
    for (const part of [cover, bar]) {
      part.current?.animate([{ opacity: 1 }, { opacity: 0 }], timing);
    }
    // A timer, not the end of the motion: that never comes in a hidden window.
    window.setTimeout(onClose, OUT_MS);
  }, [moves, profile.id, onClose]);

  // Escape goes back, unless the page has the keys.
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented) return;
      if (document.querySelector('[role="dialog"], [role="menu"]')) return;
      event.preventDefault();
      leave();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [leave]);

  return (
    <section
      data-slot="window-view"
      aria-label={t("profileGrid.window", { name: profile.name })}
      className="absolute inset-0 z-20 flex flex-col gap-3 px-3 pt-2.5 pb-3"
    >
      <div
        ref={cover}
        aria-hidden="true"
        className="absolute inset-0 bg-background"
      />
      <div ref={bar} className="relative flex min-w-0 items-center gap-2">
        <Button
          ref={back}
          variant="soft"
          size="sm"
          data-slot="live-window-back"
          className="h-8 rounded-lg text-xs"
          onClick={leave}
        >
          <LuArrowLeft aria-hidden="true" />
          {t("common.buttons.back")}
        </Button>
        <span className="truncate text-sm font-medium">{profile.name}</span>
        {host && (
          <span className="truncate text-xs text-muted-foreground">{host}</span>
        )}
        {hasWindow && (
          <Button
            variant="soft"
            size="sm"
            data-slot="live-window-show"
            className="ml-auto h-8 rounded-lg text-xs"
            onClick={onShowWindow}
          >
            {t("profileTable.menu.showWindow")}
          </Button>
        )}
      </div>
      <div className="@container-size relative flex min-h-0 flex-1 items-start justify-center">
        <div
          ref={box}
          style={{
            aspectRatio: ratio,
            width: `min(100cqw, 100cqh * ${ratio})`,
          }}
        >
          <LiveWindow
            profileId={profile.id}
            label={t("profileGrid.window", { name: profile.name })}
            usable={usable}
          />
        </div>
      </div>
    </section>
  );
}
