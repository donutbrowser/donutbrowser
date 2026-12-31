import { useCallback, useEffect, useRef } from "react";
import { useTranslation } from "react-i18next";
import { Textarea } from "@/components/ui/textarea";
import type { AgentApproval } from "@/lib/agent-tasks";
import { approvalEffect } from "@/lib/agent-work";

/** Less than a line may be left below the edge. */
const END_SLACK_PX = 8;

/**
 * What a yes lets the agent do: the action, where, and every word that goes
 * out. The text is never cut: a long one scrolls, says so, and `onRead` is
 * told once its end was in view.
 */
export function ApprovalDetails({
  approval,
  read,
  onRead,
}: {
  approval: AgentApproval;
  read: boolean;
  onRead: () => void;
}) {
  const { t } = useTranslation();
  const box = useRef<HTMLTextAreaElement>(null);
  const look = useCallback(() => {
    const text = box.current;
    if (!text || text.clientHeight === 0) return;
    const below = text.scrollHeight - text.clientHeight - text.scrollTop;
    if (below <= END_SLACK_PX) onRead();
  }, [onRead]);
  useEffect(() => {
    const text = box.current;
    if (!text) return;
    // It calls once at the start, and again when the text gets more room.
    const watch = new ResizeObserver(look);
    watch.observe(text);
    return () => {
      watch.disconnect();
    };
  }, [look]);
  const effect = approvalEffect(approval);
  if (!effect) return null;
  const { content, control, host } = approval;
  const sends = effect === "post" || effect === "message";
  return (
    <div data-slot="agent-approval-details" className="flex flex-col gap-2">
      <div className="flex min-w-0 flex-col gap-0.5">
        <span
          data-slot="agent-approval-effect"
          data-effect={effect}
          className="text-sm font-medium"
        >
          {t(`agent.approval.effects.${effect}`)}
        </span>
        {(host || control) && (
          <span className="flex flex-wrap gap-x-3 text-xs text-muted-foreground">
            {host && (
              <span data-slot="agent-approval-host" className="break-all">
                {host}
              </span>
            )}
            {control && (
              <span data-slot="agent-approval-control" className="break-words">
                {t("agent.approval.button", { name: control })}
              </span>
            )}
          </span>
        )}
      </div>
      {content ? (
        <>
          <Textarea
            ref={box}
            onScroll={look}
            readOnly
            variant="soft"
            value={content}
            rows={Math.min(8, content.split("\n").length + 1)}
            aria-label={t("agent.approval.content")}
            data-slot="agent-approval-content"
            className="max-h-44 min-h-0 resize-none text-sm leading-5 field-sizing-content md:text-sm"
          />
          {!read && (
            <p
              data-slot="agent-approval-more"
              className="text-xs text-warning-text"
            >
              {t("agent.approval.more")}
            </p>
          )}
        </>
      ) : (
        sends && (
          <p
            data-slot="agent-approval-no-content"
            className="text-xs text-warning-text"
          >
            {t("agent.approval.noContent")}
          </p>
        )
      )}
    </div>
  );
}
