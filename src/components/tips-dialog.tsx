import { AnimatePresence, motion } from "motion/react";
import { type KeyboardEvent, useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  LuChevronLeft,
  LuChevronRight,
  LuCrosshair,
  LuX,
} from "react-icons/lu";
import { FeatureClip } from "@/components/feature-clip";
import { TipIcon } from "@/components/tips/tip-icon";
import { AnimatedSwitch } from "@/components/ui/animated-switch";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogTitle,
} from "@/components/ui/dialog";
import { FadingScrollArea } from "@/components/ui/fading-scroll-area";
import { Label } from "@/components/ui/label";
import { SECTION_LABEL_CLASS } from "@/components/ui/settings-panel";
import { StepTransition } from "@/components/ui/step-transition";
import { useMotionAllowed } from "@/hooks/use-motion-allowed";
import {
  MOTION_DURATION,
  MOTION_EASE_IN,
  MOTION_EASE_OUT,
  MOTION_SPRING_POSITION,
} from "@/lib/motion";
import { isMacOS } from "@/lib/platform";
import {
  TIP_SECTIONS,
  type TipAction,
  type TipDefinition,
  type TipId,
  tipClip,
  tipTextKeys,
} from "@/lib/tips";
import { cn } from "@/lib/utils";

interface TipsDialogProps {
  open: boolean;
  tips: TipDefinition[];
  seen: string[];
  initialTipId: TipId | null;
  autoShow: boolean;
  onOpenChange: (open: boolean) => void;
  onTipShown: (id: TipId) => void;
  onAutoShowChange: (enabled: boolean) => void;
  onAction: (action: TipAction) => void;
  /** Closes the catalog and points the tip's coach mark at its feature. */
  onShowMe: (id: TipId) => void;
  /** Without an account: one line that says the agent exists. */
  onOpenAgent?: () => void;
}

function isTypingTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  return (
    target.isContentEditable ||
    ["INPUT", "TEXTAREA", "SELECT"].includes(target.tagName)
  );
}

/**
 * The tips catalog: every tip this plan may see, grouped by section, with
 * the ones not read yet marked. Each tip is a recording of the feature at
 * work, a few lines on what it does, and a button into the place it lives.
 * The arrows page in either direction and the recording travels the same way.
 * "Show me" closes the catalog and points the tip's coach mark at the
 * feature on the Profiles page.
 */
export function TipsDialog({
  open,
  tips,
  seen,
  initialTipId,
  autoShow,
  onOpenChange,
  onTipShown,
  onAutoShowChange,
  onAction,
  onShowMe,
  onOpenAgent,
}: TipsDialogProps) {
  const { t } = useTranslation();
  const animate = useMotionAllowed();
  const listId = useId();
  const autoShowId = useId();
  const total = tips.length;
  const initialIndex = Math.max(
    0,
    initialTipId ? tips.findIndex((tip) => tip.id === initialTipId) : 0,
  );
  const [index, setIndex] = useState(initialIndex);
  const [direction, setDirection] = useState<1 | -1>(1);
  const tip = tips[Math.min(index, Math.max(0, total - 1))];
  const mod = isMacOS() ? "⌘" : "Ctrl";
  const listRef = useRef<HTMLElement>(null);
  const advanceRef = useRef<HTMLButtonElement>(null);

  // Each tip is reported once as it comes on screen, so the catalog can tell
  // read from new and the inline tip never repeats it.
  const reportedRef = useRef<string | null>(null);
  useEffect(() => {
    if (!open || !tip || reportedRef.current === tip.id) return;
    reportedRef.current = tip.id;
    onTipShown(tip.id);
  }, [open, tip, onTipShown]);

  // The current entry stays in view, also when the catalog opens on a tip
  // far down the list.
  const currentId = tip?.id;
  useEffect(() => {
    if (!open || !currentId) return;
    listRef.current
      ?.querySelector(`[data-tip-id="${currentId}"]`)
      ?.scrollIntoView({ block: "nearest" });
  }, [open, currentId]);

  if (!tip) return null;

  const keys = tipTextKeys(tip.id);
  const last = index >= total - 1;
  const readCount = tips.filter(
    (item) => seen.includes(item.id) || item.id === tip.id,
  ).length;
  const go = (next: number, focusList = false) => {
    const clamped = Math.max(0, Math.min(total - 1, next));
    if (clamped === index) return;
    setDirection(clamped > index ? 1 : -1);
    setIndex(clamped);
    if (focusList) {
      listRef.current
        ?.querySelector<HTMLButtonElement>(
          `[data-tip-id="${tips[clamped].id}"]`,
        )
        ?.focus();
    }
  };

  const sections = TIP_SECTIONS.map((section) => ({
    section,
    entries: tips
      .map((item, itemIndex) => ({ item, itemIndex }))
      .filter(({ item }) => item.section === section),
  })).filter(({ entries }) => entries.length > 0);

  const moveInList = (event: KeyboardEvent<HTMLElement>) => {
    const step = ({ ArrowDown: 1, ArrowUp: -1 } as Record<string, number>)[
      event.key
    ];
    if (!step) return;
    event.preventDefault();
    event.stopPropagation();
    go(index + step, true);
  };

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent
        data-slot="tips-dialog"
        hideClose
        className="h-[min(36rem,calc(100vh-3rem))] gap-0 overflow-hidden p-0 sm:max-w-3xl"
        onOpenAutoFocus={(event) => {
          event.preventDefault();
          advanceRef.current?.focus();
        }}
        onKeyDown={(event) => {
          if (isTypingTarget(event.target)) return;
          if (event.key === "ArrowRight") {
            event.preventDefault();
            go(index + 1);
          } else if (event.key === "ArrowLeft") {
            event.preventDefault();
            go(index - 1);
          }
        }}
      >
        <div className="grid h-full min-h-0 sm:grid-cols-[14rem_minmax(0,1fr)]">
          <aside className="hidden min-h-0 flex-col border-r border-foreground/8 bg-foreground/[0.025] sm:flex">
            <div className="flex flex-col gap-2.5 px-4 pt-5 pb-3">
              <h2 className="text-sm font-medium">{t("tips.title")}</h2>
              <div className="flex flex-col gap-1.5">
                <div
                  aria-hidden="true"
                  className="h-1 overflow-hidden rounded-full bg-foreground/8"
                >
                  <div
                    data-slot="tips-progress"
                    className="h-full origin-left rounded-full bg-primary transition-transform duration-300 ease-[var(--ease-out)] motion-reduce:transition-none"
                    style={{ transform: `scaleX(${readCount / total})` }}
                  />
                </div>
                <p className="text-[11px] text-muted-foreground tabular-nums">
                  {t("tips.progress", { read: readCount, total })}
                </p>
              </div>
            </div>
            <FadingScrollArea className="min-h-0 flex-1 px-2 pb-3">
              <nav
                ref={listRef}
                aria-label={t("tips.title")}
                onKeyDown={moveInList}
              >
                {sections.map(({ section, entries }) => (
                  <div key={section} data-slot="tips-section">
                    <p className={cn(SECTION_LABEL_CLASS, "px-2 pt-3 pb-1.5")}>
                      {t(`tips.sections.${section}`)}
                    </p>
                    <ul data-slot="tips-list" className="flex flex-col gap-px">
                      {entries.map(({ item, itemIndex }) => {
                        const active = itemIndex === index;
                        const read = seen.includes(item.id);
                        return (
                          <li key={item.id}>
                            <button
                              type="button"
                              data-slot="tips-list-item"
                              data-tip-id={item.id}
                              data-seen={read}
                              aria-current={active ? "true" : undefined}
                              tabIndex={active ? 0 : -1}
                              onClick={() => go(itemIndex)}
                              className={cn(
                                "relative isolate flex w-full cursor-pointer items-center gap-2.5 rounded-lg px-2 py-1.5 text-left text-[13px] outline-none transition-colors duration-150",
                                "focus-visible:ring-2 focus-visible:ring-ring",
                                active
                                  ? "text-foreground"
                                  : "text-muted-foreground hover:text-foreground",
                              )}
                            >
                              {active && (
                                <motion.span
                                  aria-hidden="true"
                                  data-slot="tips-list-indicator"
                                  layoutId={
                                    animate ? `${listId}-indicator` : undefined
                                  }
                                  initial={false}
                                  transition={
                                    animate
                                      ? MOTION_SPRING_POSITION
                                      : { duration: 0 }
                                  }
                                  className="absolute inset-0 -z-10 rounded-lg bg-foreground/8"
                                />
                              )}
                              <span
                                className={cn(
                                  "shrink-0 transition-colors duration-200 [&_svg]:size-3.5",
                                  active && "text-foreground",
                                )}
                              >
                                <TipIcon id={item.id} />
                              </span>
                              <span className="min-w-0 flex-1 truncate">
                                {t(tipTextKeys(item.id).label)}
                              </span>
                              <AnimatePresence initial={false}>
                                {!read && !active && (
                                  <motion.span
                                    role="img"
                                    aria-label={t("tips.unread")}
                                    data-slot="tips-unread-dot"
                                    className="size-1.5 shrink-0 rounded-full bg-primary"
                                    exit={
                                      animate
                                        ? { scale: 0, opacity: 0 }
                                        : {
                                            opacity: 0,
                                            transition: { duration: 0 },
                                          }
                                    }
                                    transition={{
                                      duration: 0.2,
                                      ease: MOTION_EASE_OUT,
                                    }}
                                  />
                                )}
                              </AnimatePresence>
                            </button>
                          </li>
                        );
                      })}
                    </ul>
                  </div>
                ))}
              </nav>
              {onOpenAgent && (
                <button
                  type="button"
                  data-slot="tips-agent-line"
                  className="mt-3 w-full cursor-pointer rounded-lg px-2 py-1.5 text-left text-[13px] text-pretty text-muted-foreground outline-none hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring"
                  onClick={onOpenAgent}
                >
                  {t("tips.agentLine")}
                </button>
              )}
            </FadingScrollArea>
            <div className="flex items-center gap-2.5 border-t border-foreground/8 px-4 py-3">
              <AnimatedSwitch
                id={autoShowId}
                data-slot="tips-auto-show"
                checked={autoShow}
                onCheckedChange={onAutoShowChange}
              />
              <Label
                htmlFor={autoShowId}
                className="cursor-pointer text-xs leading-snug font-normal text-muted-foreground"
              >
                {t("tips.autoShow")}
              </Label>
            </div>
          </aside>

          <section
            data-slot="tip-detail"
            data-tip-id={tip.id}
            className="flex min-h-0 min-w-0 flex-col overflow-y-auto"
          >
            <div className="px-5 pt-5 [@media(max-height:640px)]:pt-4">
              <div
                data-slot="tip-clip-panel"
                className="relative mx-auto aspect-[2/1] w-full max-w-[32rem] overflow-hidden rounded-xl bg-foreground/[0.025] [@media(max-height:640px)]:max-w-80"
              >
                <AnimatePresence mode="popLayout" initial={false}>
                  <motion.div
                    key={tip.id}
                    className="absolute inset-0"
                    initial={
                      animate ? { x: direction * 36, scale: 0.98 } : false
                    }
                    animate={{ x: 0, scale: 1, opacity: 1 }}
                    exit={
                      animate
                        ? {
                            x: -direction * 36,
                            scale: 0.98,
                            opacity: 0,
                            transition: {
                              duration: MOTION_DURATION.fast,
                              ease: MOTION_EASE_IN,
                            },
                          }
                        : { opacity: 0, transition: { duration: 0 } }
                    }
                    transition={
                      animate
                        ? { type: "spring", stiffness: 380, damping: 36 }
                        : { duration: 0 }
                    }
                  >
                    <FeatureClip
                      id={tipClip(tip)}
                      className="size-full rounded-xl"
                    />
                  </motion.div>
                </AnimatePresence>
                <DialogClose
                  aria-label={t("common.buttons.close")}
                  className="absolute top-2.5 right-2.5 grid size-7 cursor-pointer place-items-center rounded-full bg-background/80 text-muted-foreground ring-1 ring-foreground/8 backdrop-blur-sm transition-[color,transform] duration-150 ease-[var(--ease-out)] outline-none hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring active:scale-95 motion-reduce:active:scale-100"
                >
                  <LuX className="size-3.5" />
                </DialogClose>
              </div>
            </div>

            <StepTransition
              transitionKey={tip.id}
              direction={direction}
              className="flex flex-col gap-2 px-6 pt-5 [@media(max-height:640px)]:pt-3"
            >
              <DialogTitle className="text-xl leading-tight font-medium text-balance">
                {t(keys.title, { mod })}
              </DialogTitle>
              <p className="max-w-[58ch] text-sm/6 text-pretty text-muted-foreground">
                {t(keys.body, { mod })}
              </p>
            </StepTransition>

            <div className="sticky bottom-0 mt-auto flex flex-wrap items-center justify-between gap-3 bg-background px-5 pt-5 pb-5 [@media(max-height:640px)]:pt-3 [@media(max-height:640px)]:pb-3">
              <div className="flex items-center gap-0.5">
                <Button
                  type="button"
                  variant="subtle"
                  size="icon"
                  className="size-8"
                  aria-label={t("tips.previous")}
                  data-slot="tip-previous"
                  disabled={index === 0}
                  onClick={() => go(index - 1)}
                >
                  <LuChevronLeft className="size-4" />
                </Button>
                <span
                  className="min-w-[6ch] text-center text-xs text-muted-foreground tabular-nums"
                  aria-live="polite"
                >
                  {t("tips.count", { current: index + 1, total })}
                </span>
                <Button
                  type="button"
                  variant="subtle"
                  size="icon"
                  className="size-8"
                  aria-label={t("tips.next")}
                  data-slot="tip-next"
                  disabled={last}
                  onClick={() => go(index + 1)}
                >
                  <LuChevronRight className="size-4" />
                </Button>
              </div>
              <div className="flex items-center gap-2">
                <Button
                  type="button"
                  variant="subtle"
                  size="sm"
                  data-slot="tip-show-me"
                  onClick={() => onShowMe(tip.id)}
                >
                  <LuCrosshair className="size-3.5" />
                  {t("tips.showMe")}
                </Button>
                <Button
                  type="button"
                  variant="soft"
                  size="sm"
                  data-slot="tip-action"
                  onClick={() => onAction(tip.action)}
                >
                  {t(keys.action)}
                </Button>
                <Button
                  ref={advanceRef}
                  type="button"
                  size="sm"
                  data-slot="tip-advance"
                  onClick={() => {
                    if (last) onOpenChange(false);
                    else go(index + 1);
                  }}
                >
                  {t(last ? "tips.done" : "tips.nextShort")}
                </Button>
              </div>
            </div>
          </section>
        </div>
      </DialogContent>
    </Dialog>
  );
}
