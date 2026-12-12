import { motion, useReducedMotion } from "motion/react";
import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  LuBot,
  LuCloud,
  LuCookie,
  LuDownload,
  LuEllipsis,
  LuInfo,
  LuKeyboard,
  LuLayoutGrid,
  LuLightbulb,
  LuMessageSquareHeart,
  LuPlug,
  LuPuzzle,
  LuSettings,
  LuTrash2,
  LuUser,
  LuUsers,
  LuWifi,
} from "react-icons/lu";
import { useMotionAllowed } from "@/hooks/use-motion-allowed";
import { type CoachAnchorId, tipAnchor } from "@/lib/coach-mark";
import { MOTION_EASE_OUT, MOTION_SPRING_POSITION } from "@/lib/motion";
import { cn } from "@/lib/utils";
import { RailLogo } from "./rail-logo";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "./ui/dropdown-menu";
import { FOCUS_RING } from "./ui/focus-ring";
import { Tooltip, TooltipContent, TooltipTrigger } from "./ui/tooltip";

export type AppPage =
  | "profiles"
  | "proxies"
  | "extensions"
  | "groups"
  | "cookieBot"
  | "agent"
  | "vpns"
  | "settings"
  | "integrations"
  | "account"
  | "import"
  | "shortcuts"
  | "previews"
  | "trash";

/** The Settings gear as a fidget spinner. */
const FIDGET = {
  /** A press held this long starts the spin. */
  holdMs: 450,
  /** Degrees per second, gained each second while held. */
  accel: 2600,
  top: 1800,
  /** Per second, once let go. */
  friction: 1.1,
  /** The gear has six teeth: it comes to rest on one. */
  tooth: 60,
};

/**
 * Hold the Settings gear and it spins up; let go and it coasts down and
 * clicks onto a tooth. Decorative: the press is still a click, so it opens
 * Settings as always.
 */
function useFidgetGear() {
  const reduceMotion = useReducedMotion();
  const gearRef = useRef<HTMLSpanElement>(null);
  const spin = useRef({
    angle: 0,
    speed: 0,
    held: false,
    heldAt: 0,
    last: 0,
    frame: 0,
    running: false,
  });

  const tick = useCallback((now: number) => {
    const s = spin.current;
    const dt = Math.min(0.04, (now - s.last) / 1000);
    s.last = now;
    if (s.held) {
      if (now - s.heldAt > FIDGET.holdMs) {
        s.speed = Math.min(FIDGET.top, s.speed + FIDGET.accel * dt);
      }
    } else {
      s.speed *= Math.exp(-FIDGET.friction * dt);
    }
    if (!s.held && s.speed < 90) {
      s.speed = 0;
      const tooth = Math.ceil(s.angle / FIDGET.tooth - 0.001) * FIDGET.tooth;
      s.angle += (tooth - s.angle) * (1 - Math.exp(-14 * dt));
      if (tooth - s.angle < 0.2) {
        // Six teeth: a whole number of teeth looks the same as none.
        s.angle = 0;
        s.running = false;
        if (gearRef.current) gearRef.current.style.transform = "";
        return;
      }
    } else {
      s.angle += s.speed * dt;
    }
    if (gearRef.current) {
      gearRef.current.style.transform = `rotate(${(s.angle % 360).toFixed(2)}deg)`;
    }
    s.frame = requestAnimationFrame(tick);
  }, []);

  const press = (event: React.PointerEvent) => {
    if (event.button !== 0 || reduceMotion) return;
    const s = spin.current;
    s.held = true;
    s.heldAt = performance.now();
    if (s.running) return;
    s.running = true;
    s.last = s.heldAt;
    s.frame = requestAnimationFrame(tick);
  };
  const release = () => {
    spin.current.held = false;
  };

  useEffect(() => {
    const s = spin.current;
    return () => cancelAnimationFrame(s.frame);
  }, []);

  return {
    gearRef,
    handlers: {
      onPointerDown: press,
      onPointerUp: release,
      onPointerLeave: release,
      onPointerCancel: release,
    },
  };
}

type PageIcon = React.ComponentType<{ className?: string }>;

/** The icon each page wears in the rail and in the header title. */
export const PAGE_ICONS: Record<AppPage, PageIcon> = {
  profiles: LuUser,
  proxies: LuWifi,
  vpns: LuWifi,
  extensions: LuPuzzle,
  groups: LuUsers,
  cookieBot: LuCookie,
  agent: LuBot,
  integrations: LuPlug,
  account: LuCloud,
  import: LuDownload,
  shortcuts: LuKeyboard,
  previews: LuLayoutGrid,
  trash: LuTrash2,
  settings: LuSettings,
};

/** Rail order, top to bottom: page transitions move in this direction. */
const PAGE_ORDER: AppPage[] = [
  "profiles",
  "proxies",
  "extensions",
  "groups",
  "cookieBot",
  "agent",
  "integrations",
  "account",
  "import",
  "shortcuts",
  "previews",
  "trash",
  "settings",
];

function pageIndex(page: AppPage): number {
  return PAGE_ORDER.indexOf(page === "vpns" ? "proxies" : page);
}

/** +1 when `to` is further down the rail than `from`, -1 when it is above. */
export function pageDirection(from: AppPage, to: AppPage): 1 | -1 {
  return pageIndex(to) >= pageIndex(from) ? 1 : -1;
}

interface RailNavProps {
  currentPage: AppPage;
  onNavigate: (page: AppPage) => void;
  onOpenAbout: () => void;
  /** Opens the feature tips catalog. */
  onOpenTips: () => void;
  onOpenFeedback: () => void;
  /**
   * A remote session is running right now. The Cookie Bot item carries a dot so
   * the state is legible from every other page — an overnight job you cannot
   * see from where you are standing may as well not be observable at all.
   */
  cookieBotRunning?: boolean;
  /** Open agent questions and help requests waiting for the person. */
  agentRequests?: number;
}

const BADGE_SPRING = { type: "spring" as const, stiffness: 600, damping: 26 };

// Under 460 px of height (the minimum window is 400) the rail packs tighter,
// so every item stays on screen.
const RAIL_BUTTON = cn(
  "relative grid size-7 shrink-0 cursor-pointer place-items-center rounded-md transition-colors duration-100 [@media(max-height:460px)]:size-6",
  FOCUS_RING,
);

/**
 * The active item's pill, shared between the rail items so the whole pill
 * glides to the next page, its 2px bar with it.
 */
function ActivePill() {
  const animate = useMotionAllowed();
  return (
    <motion.span
      aria-hidden="true"
      initial={false}
      layoutId={animate ? "rail-active-pill" : undefined}
      transition={animate ? MOTION_SPRING_POSITION : { duration: 0 }}
      data-slot="rail-active-pill"
      className="pointer-events-none absolute inset-0 rounded-md bg-foreground/8"
    >
      <span className="absolute inset-y-1.5 left-[-7px] w-[2px] rounded-full bg-foreground" />
    </motion.span>
  );
}

/**
 * Pings a badge twice when `signal` changes to a new truthy value: a run
 * that starts, a request that arrives. Decorative.
 */
function usePing(signal: number): number {
  const animate = useMotionAllowed();
  const previous = useRef(signal);
  const [ping, setPing] = useState(0);
  useEffect(() => {
    if (signal > previous.current && animate) setPing((n) => n + 1);
    previous.current = signal;
  }, [signal, animate]);
  return ping;
}

function Ping({ id, className }: { id: number; className: string }) {
  const [done, setDone] = useState<number | null>(null);
  if (id === 0 || done === id) return null;
  return (
    <motion.span
      key={id}
      aria-hidden="true"
      className={cn("pointer-events-none absolute rounded-full", className)}
      initial={{ scale: 1, opacity: 0.7 }}
      animate={{ scale: 2.6, opacity: 0 }}
      transition={{ duration: 0.8, ease: MOTION_EASE_OUT, repeat: 1 }}
      onAnimationComplete={() => setDone(id)}
    />
  );
}

function RunningDot({ running }: { running: boolean }) {
  const animate = useMotionAllowed();
  const ping = usePing(running ? 1 : 0);
  if (!running) return null;
  return (
    <>
      <Ping id={ping} className="top-1 right-1 size-1.5 bg-success" />
      <motion.span
        aria-hidden="true"
        className="absolute top-1 right-1 size-1.5 rounded-full bg-success"
        initial={animate ? { scale: 0 } : false}
        animate={{ scale: 1 }}
        transition={animate ? BADGE_SPRING : { duration: 0 }}
      />
    </>
  );
}

function WaitingBadge({ count }: { count: number }) {
  const animate = useMotionAllowed();
  const ping = usePing(count);
  if (count <= 0) return null;
  return (
    <>
      <Ping id={ping} className="-top-1 -right-1 size-4 bg-warning" />
      <motion.span
        aria-hidden="true"
        data-testid="agent-rail-badge"
        className="absolute -top-1 -right-1 grid h-4 min-w-4 place-items-center rounded-full bg-warning px-1 text-[11px] leading-none font-semibold tabular-nums text-warning-foreground"
        // The count is the content, so it starts half grown, never unseen.
        initial={animate ? { scale: 0.5 } : false}
        animate={{ scale: 1 }}
        transition={animate ? BADGE_SPRING : { duration: 0 }}
      >
        {count > 9 ? "9+" : count}
      </motion.span>
    </>
  );
}

interface RailItem {
  page: AppPage;
  labelKey: string;
  /** Where a feature tip points when its feature lives on this page. */
  anchor: CoachAnchorId;
}

const TOP_ITEMS: RailItem[] = [
  { page: "profiles", labelKey: "rail.profiles", anchor: "rail-profiles" },
  { page: "proxies", labelKey: "rail.network", anchor: "rail-proxies" },
  {
    page: "extensions",
    labelKey: "rail.extensions",
    anchor: "rail-extensions",
  },
  { page: "groups", labelKey: "rail.groups", anchor: "rail-groups" },
  { page: "cookieBot", labelKey: "rail.cookieBot", anchor: "rail-cookieBot" },
  { page: "agent", labelKey: "rail.agent", anchor: "rail-agent" },
  {
    page: "integrations",
    labelKey: "rail.integrations",
    anchor: "rail-integrations",
  },
  { page: "account", labelKey: "rail.account", anchor: "rail-account" },
];

interface MoreMenuItem {
  id: string;
  Icon: PageIcon;
  labelKey: string;
  hintKey: string;
  slot?: string;
}

const MORE_PAGES: Array<MoreMenuItem & { page: AppPage }> = [
  {
    id: "import",
    page: "import",
    Icon: PAGE_ICONS.import,
    labelKey: "rail.more.importProfile",
    hintKey: "rail.more.importProfileHint",
  },
  {
    id: "shortcuts",
    page: "shortcuts",
    Icon: PAGE_ICONS.shortcuts,
    labelKey: "rail.more.keyboardShortcuts",
    hintKey: "rail.more.keyboardShortcutsHint",
  },
  {
    id: "previews",
    page: "previews",
    Icon: PAGE_ICONS.previews,
    labelKey: "rail.more.previews",
    hintKey: "rail.more.previewsHint",
  },
  {
    id: "trash",
    page: "trash",
    Icon: PAGE_ICONS.trash,
    labelKey: "rail.more.trash",
    hintKey: "rail.more.trashHint",
  },
];

const MORE_ITEM_CLASS =
  "gap-2 px-2 py-1.5 focus:bg-foreground/5 focus:text-foreground";

export function RailNav({
  currentPage,
  onNavigate,
  onOpenAbout,
  onOpenTips,
  onOpenFeedback,
  cookieBotRunning = false,
  agentRequests = 0,
}: RailNavProps) {
  const { t } = useTranslation();
  const fidget = useFidgetGear();
  const moreActions: Array<MoreMenuItem & { run: () => void }> = [
    ...MORE_PAGES.map((item) => ({
      ...item,
      run: () => onNavigate(item.page),
    })),
    {
      id: "tips",
      Icon: LuLightbulb,
      labelKey: "rail.more.tips",
      hintKey: "rail.more.tipsHint",
      slot: "rail-open-tips",
      run: onOpenTips,
    },
    {
      id: "feedback",
      Icon: LuMessageSquareHeart,
      labelKey: "rail.more.feedback",
      hintKey: "rail.more.feedbackHint",
      slot: "rail-open-feedback",
      run: onOpenFeedback,
    },
    {
      id: "about",
      Icon: LuInfo,
      labelKey: "rail.more.about",
      hintKey: "rail.more.aboutHint",
      run: onOpenAbout,
    },
  ];

  return (
    <nav className="relative flex w-10 shrink-0 flex-col items-center gap-1 border-r border-border bg-background py-2 [@media(max-height:460px)]:gap-0.5 [@media(max-height:460px)]:py-1">
      <RailLogo currentPage={currentPage} onNavigate={onNavigate} />

      <div className="my-1 h-px w-5 shrink-0 bg-border [@media(max-height:460px)]:my-0.5" />

      <div
        data-rail-scroll
        className="flex min-h-0 w-full scrollbar-none flex-col items-center gap-1 overflow-y-auto [-ms-overflow-style:none] [&::-webkit-scrollbar]:hidden [@media(max-height:460px)]:gap-0.5"
      >
        {TOP_ITEMS.map(({ page, labelKey, anchor }) => {
          const Icon = PAGE_ICONS[page];
          const active =
            currentPage === page ||
            (page === "proxies" && currentPage === "vpns");
          const waiting = page === "agent" ? agentRequests : 0;
          const label =
            waiting > 0
              ? t("rail.agentWaiting", { count: waiting })
              : page === "cookieBot" && cookieBotRunning
                ? t("rail.cookieBotRunning")
                : t(labelKey);
          return (
            <Tooltip key={page} delayDuration={300}>
              <TooltipTrigger asChild>
                <button
                  type="button"
                  {...tipAnchor(anchor, "right")}
                  data-rail-bumper
                  onClick={() => {
                    onNavigate(page);
                  }}
                  aria-label={label}
                  aria-current={active ? "page" : undefined}
                  className={cn(
                    RAIL_BUTTON,
                    active
                      ? "text-foreground"
                      : "text-muted-foreground hover:bg-foreground/5 hover:text-foreground",
                  )}
                >
                  {active && <ActivePill />}
                  <Icon className="relative size-3.5" />
                  {page === "cookieBot" && (
                    <RunningDot running={cookieBotRunning} />
                  )}
                  {page === "agent" && <WaitingBadge count={waiting} />}
                </button>
              </TooltipTrigger>
              <TooltipContent side="right">{label}</TooltipContent>
            </Tooltip>
          );
        })}
      </div>

      <div className="flex-1" />

      <DropdownMenu>
        <Tooltip delayDuration={300}>
          <TooltipTrigger asChild>
            <DropdownMenuTrigger asChild>
              <button
                type="button"
                {...tipAnchor("rail-more", "right")}
                data-rail-bumper
                aria-label={t("rail.more.label")}
                className={cn(
                  RAIL_BUTTON,
                  "text-muted-foreground hover:bg-foreground/5 hover:text-foreground aria-expanded:bg-foreground/8 aria-expanded:text-foreground",
                )}
              >
                <LuEllipsis className="size-3.5" />
              </button>
            </DropdownMenuTrigger>
          </TooltipTrigger>
          <TooltipContent side="right">{t("rail.more.label")}</TooltipContent>
        </Tooltip>
        <DropdownMenuContent
          side="right"
          align="end"
          sideOffset={8}
          aria-label={t("rail.more.label")}
          className="w-56"
        >
          {moreActions.map(({ id, Icon, labelKey, hintKey, slot, run }) => (
            <DropdownMenuItem
              key={id}
              data-slot={slot}
              onSelect={run}
              className={MORE_ITEM_CLASS}
            >
              <span className="grid size-5 shrink-0 place-items-center text-muted-foreground">
                <Icon className="size-3" />
              </span>
              <span className="flex min-w-0 flex-col">
                <span className="truncate text-xs font-medium text-foreground">
                  {t(labelKey)}
                </span>
                <span className="truncate text-[11px] text-muted-foreground">
                  {t(hintKey)}
                </span>
              </span>
            </DropdownMenuItem>
          ))}
        </DropdownMenuContent>
      </DropdownMenu>

      <Tooltip delayDuration={300}>
        <TooltipTrigger asChild>
          <button
            type="button"
            {...tipAnchor("rail-settings", "right")}
            {...fidget.handlers}
            data-rail-bumper
            onClick={() => {
              onNavigate("settings");
            }}
            aria-label={t("rail.settings")}
            aria-current={currentPage === "settings" ? "page" : undefined}
            className={cn(
              RAIL_BUTTON,
              currentPage === "settings"
                ? "text-foreground"
                : "text-muted-foreground hover:bg-foreground/5 hover:text-foreground",
            )}
          >
            {currentPage === "settings" && <ActivePill />}
            <span
              ref={fidget.gearRef}
              className="relative inline-grid place-items-center"
            >
              <LuSettings className="size-3.5" />
            </span>
          </button>
        </TooltipTrigger>
        <TooltipContent side="right">{t("rail.settings")}</TooltipContent>
      </Tooltip>
    </nav>
  );
}
