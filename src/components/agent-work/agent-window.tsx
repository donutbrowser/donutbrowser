import { useCallback, useState } from "react";
import { useTranslation } from "react-i18next";
import { LuMaximize2 } from "react-icons/lu";
import { LiveLine } from "@/components/agent-chat/live-view";
import { ApprovalDetails } from "@/components/agent-work/approval-details";
import {
  type ProfileFacts,
  ProfileFlag,
} from "@/components/agent-work/profile-facts";
import { SlowLoader } from "@/components/slow-loader";
import { Button } from "@/components/ui/button";
import { FOCUS_RING } from "@/components/ui/focus-ring";
import { Input } from "@/components/ui/input";
import type { ProfilePreview } from "@/hooks/use-profile-previews";
import { showProfileWindow } from "@/lib/agent-console";
import { type AgentPoint, hostOf, isTaskMoving } from "@/lib/agent-tasks";
import type { WorkRow } from "@/lib/agent-work";
import { approvalEffect } from "@/lib/agent-work";
import { translateBackendError } from "@/lib/backend-errors";
import { showErrorToast } from "@/lib/toast-utils";
import { cn } from "@/lib/utils";

export type AnswerWork = (
  row: WorkRow,
  approve: boolean,
  text?: string,
) => Promise<void>;

/** The agent's pointer, over the point of the page where it acts. */
function AgentPointer({ point }: { point: AgentPoint }) {
  const x = point.x / point.width;
  const y = point.y / point.height;
  return (
    // The box is as large as the picture, so its own size is the scale.
    <span
      aria-hidden="true"
      data-slot="agent-pointer"
      className="pointer-events-none absolute inset-0 transition-transform duration-700 ease-[cubic-bezier(0.23,1,0.32,1)] motion-reduce:transition-none"
      style={{ transform: `translate(${x * 100}%, ${y * 100}%)` }}
    >
      <svg
        viewBox="0 0 24 24"
        className="size-5 text-primary drop-shadow"
        role="presentation"
      >
        <path
          d="M4 2.5 20 11l-7 2-3.4 6.8z"
          fill="currentColor"
          stroke="var(--background)"
          strokeWidth="1.5"
          strokeLinejoin="round"
        />
      </svg>
    </span>
  );
}

/** The live page, as wide as its box or as high, from the top left corner. */
function PagePicture({
  image,
  pointer,
}: {
  image: string;
  pointer: AgentPoint | null;
}) {
  const [ratio, setRatio] = useState(1.6);
  return (
    <span className="absolute inset-0 block overflow-hidden [container-type:size]">
      <span
        className="absolute top-0 left-0 block"
        style={{
          width: `max(100cqw, ${100 * ratio}cqh)`,
          aspectRatio: ratio,
        }}
      >
        <img
          src={image}
          alt=""
          draggable={false}
          className="block size-full"
          onLoad={(event) => {
            const { naturalWidth, naturalHeight } = event.currentTarget;
            if (naturalWidth > 0 && naturalHeight > 0)
              setRatio(naturalWidth / naturalHeight);
          }}
        />
        {pointer && <AgentPointer point={pointer} />}
      </span>
    </span>
  );
}

/**
 * What a profile waits with, and the way to answer it: words for a question,
 * yes or no for an approval, both when the engine does not say which it is.
 */
export function AnswerControls({
  row,
  onAnswer,
}: {
  row: WorkRow;
  onAnswer: AnswerWork;
}) {
  const { t } = useTranslation();
  const [text, setText] = useState("");
  const [busy, setBusy] = useState(false);
  // Which question's text was read to its end.
  const [readId, setReadId] = useState<string | null>(null);
  const askedId = row.approval?.approvalId ?? null;
  const onRead = useCallback(() => {
    setReadId(askedId);
  }, [askedId]);
  if (!row.approval) return null;
  const { kind, content } = row.approval;
  const read = !content || readId === askedId;
  // The action and its text say it all; without them the question does.
  const asksInWords =
    kind === "question" || !content || !approvalEffect(row.approval);
  const answer = async (approve: boolean) => {
    setBusy(true);
    try {
      await onAnswer(row, approve, text.trim() || undefined);
      setText("");
    } catch (error) {
      showErrorToast(translateBackendError(t, error));
    } finally {
      setBusy(false);
    }
  };
  return (
    <form
      data-slot="agent-approval"
      aria-label={t("agent.tasks.approvalTitle")}
      className="flex flex-col gap-2"
      onSubmit={(event) => {
        event.preventDefault();
        if (read) void answer(true);
      }}
    >
      {asksInWords && (
        <p
          data-slot="agent-approval-question"
          className="line-clamp-4 text-sm leading-5 break-words whitespace-pre-wrap"
        >
          {row.approval.question}
        </p>
      )}
      <ApprovalDetails approval={row.approval} read={read} onRead={onRead} />
      <div className="flex flex-wrap items-center gap-1.5">
        {kind !== "approval" && (
          <Input
            variant="soft"
            value={text}
            maxLength={2000}
            aria-label={t("agent.chat.replyLabel")}
            placeholder={t(
              kind === "question"
                ? "agent.work.answer"
                : "agent.chat.replyPlaceholder",
            )}
            data-slot="agent-approval-reply"
            className="h-8 min-w-20 flex-1 text-xs md:text-xs"
            onChange={(event) => {
              setText(event.target.value);
            }}
          />
        )}
        {kind !== "question" && (
          <Button
            type="button"
            variant="soft"
            size="sm"
            disabled={busy}
            data-slot="agent-approval-decline"
            className="h-8 rounded-lg text-xs"
            onClick={() => void answer(false)}
          >
            {t("agent.tasks.decline")}
          </Button>
        )}
        <Button
          type="submit"
          size="sm"
          disabled={busy || !read || (kind === "question" && !text.trim())}
          data-slot="agent-approval-approve"
          className="h-8 rounded-lg text-xs"
        >
          {t(
            kind === "question" || text.trim()
              ? "agent.chat.send"
              : "agent.tasks.approve",
          )}
        </Button>
      </div>
    </form>
  );
}

const SHAPES = {
  short: "aspect-[9/4]",
  wide: "aspect-video",
  // Never higher than the pane that holds the window (a size container).
  tall: "aspect-[7/5] max-h-[max(12rem,calc(100cqh-4.75rem))]",
} as const;
export type WindowShape = keyof typeof SHAPES;

/**
 * The browser window of a profile while the agent works in it: where it is,
 * who it is, the live page with the agent's pointer, and what happens now. A
 * window that needs the person has the accent and the answer on it.
 */
export function AgentWindow({
  row,
  facts,
  preview,
  selected = false,
  shape = "short",
  onOpen,
  onAnswer,
}: {
  row: WorkRow;
  facts: ProfileFacts | null;
  preview: ProfilePreview | undefined;
  selected?: boolean;
  /** How tall the page is for its width; `tall` is the one window. */
  shape?: WindowShape;
  /** Shows the profile's steps; a large window has them beside it. */
  onOpen?: () => void;
  onAnswer: AnswerWork;
}) {
  const { t } = useTranslation();
  const name = facts?.name ?? t("agent.tasks.unknownProfile");
  const host = preview?.host || hostOf(row.step?.url);
  const needsYou = row.status === "needs_approval";
  // What goes out gets its own place, and the page above it stays in view.
  const detailed =
    row.approval !== null && approvalEffect(row.approval) !== null;
  const line = needsYou
    ? t("agent.work.needsYou")
    : row.status === "paused"
      ? t("agent.tasks.status.paused")
      : (row.step?.text ??
        t(
          row.status === "launching"
            ? "agent.tasks.launching"
            : "agent.tasks.waitingFirstStep",
        ));
  const label = t("commandPalette.actions.showWindow", { name });
  const show = () => {
    void showProfileWindow(row.profileId).catch((error: unknown) => {
      showErrorToast(translateBackendError(t, error));
    });
  };
  // The words that go out and the two buttons stay in view with it.
  const size =
    needsYou && detailed ? (shape === "tall" ? "h-48" : "h-28") : SHAPES[shape];
  const picture = (
    <SlowLoader
      loading={!preview?.image && (row.status === "launching" || !row.step)}
      label={line}
      className={cn(
        "!min-h-0 w-full overflow-hidden rounded-lg bg-background",
        size,
      )}
    >
      <span
        className={cn(
          "relative block w-full overflow-hidden rounded-lg bg-background",
          size,
        )}
      >
        {preview?.image && (
          <PagePicture
            image={preview.image}
            pointer={needsYou || row.status === "paused" ? null : row.pointer}
          />
        )}
      </span>
    </SlowLoader>
  );

  return (
    <article
      data-slot="agent-window"
      data-profile-id={row.profileId}
      data-status={row.status}
      aria-label={t("agent.live.label", { name })}
      className={cn(
        "flex min-w-0 flex-col rounded-xl bg-foreground/6",
        needsYou && "ring-2 ring-primary",
        selected && !needsYou && "ring-1 ring-foreground/40",
      )}
    >
      <header className="flex h-9 items-center gap-2 pr-1 pl-3 text-xs">
        <ProfileFlag country={facts?.country ?? null} />
        <span className="min-w-0 shrink truncate font-medium">{name}</span>
        <span className="flex h-6 min-w-12 flex-1 items-center rounded-md bg-background/60 px-2 text-muted-foreground">
          <span className="truncate">{host || t("agent.work.newTab")}</span>
        </span>
        <Button
          type="button"
          variant="subtle"
          size="sm"
          data-slot="agent-live-show"
          aria-label={label}
          title={label}
          className="size-7 shrink-0 rounded-lg p-0 text-muted-foreground"
          onClick={show}
        >
          <LuMaximize2 className="size-3" aria-hidden="true" />
        </Button>
      </header>
      {/* The page keeps 8 px of the window around it: a white page is the
          person's page, not a block of ours. */}
      <div className="relative px-2">
        {onOpen ? (
          <button
            type="button"
            data-slot="agent-window-open"
            aria-label={t("agent.tasks.streamLabel", { name })}
            onClick={onOpen}
            className={cn("block w-full cursor-pointer rounded-lg", FOCUS_RING)}
          >
            {picture}
          </button>
        ) : (
          picture
        )}
        {needsYou && row.approval && !detailed && (
          <div className="absolute inset-x-2 bottom-0 rounded-lg bg-popover p-3 text-popover-foreground">
            <AnswerControls row={row} onAnswer={onAnswer} />
          </div>
        )}
      </div>
      {needsYou && row.approval && detailed && (
        <div className="px-3 pt-3">
          <AnswerControls row={row} onAnswer={onAnswer} />
        </div>
      )}
      <div className="px-3 py-2">
        <span className="flex min-w-0 items-center gap-2 text-xs">
          <span
            aria-hidden="true"
            className={cn(
              "size-1.5 shrink-0 rounded-full",
              needsYou || isTaskMoving(row.status)
                ? "bg-primary"
                : "bg-foreground/40",
            )}
          />
          <LiveLine
            text={line}
            className={cn("min-w-0 flex-1", needsYou && "font-medium")}
          />
        </span>
      </div>
    </article>
  );
}
