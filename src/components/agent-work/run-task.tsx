import { useState } from "react";
import { useTranslation } from "react-i18next";
import type { ProfileFacts } from "@/components/agent-work/profile-facts";
import { ResultPane } from "@/components/agent-work/result";
import { WatchPane } from "@/components/agent-work/watch";
import { useTaskSteps } from "@/hooks/use-agent-tasks";
import {
  type AgentBatch,
  type AgentControl,
  answerAgentApproval,
  controlAgentTask,
  isTaskActive,
  retryAgentBatch,
  stopAgentBatch,
} from "@/lib/agent-tasks";
import { workOfBatch } from "@/lib/agent-work";
import { translateBackendError } from "@/lib/backend-errors";
import { showSpendError } from "@/lib/credit-errors";
import { showErrorToast } from "@/lib/toast-utils";

/** A task in several profiles: watched while it works, then its result. */
export function RunTask({
  batch,
  title,
  focusProfileId = null,
  factsOf,
  onExport,
  onRepeat,
  onAskMore,
}: {
  batch: AgentBatch;
  title?: string;
  /** A profile to open at once, as a notification asks. */
  focusProfileId?: string | null;
  factsOf: (profileId: string) => ProfileFacts | null;
  onExport: () => void;
  onRepeat?: () => void;
  onAskMore: (text: string) => Promise<boolean>;
}) {
  const { t } = useTranslation();
  const [selected, setSelected] = useState(focusProfileId);
  const work = workOfBatch(batch);
  const shown =
    selected ?? (work.rows.length === 1 ? work.rows[0].profileId : null);
  const task = batch.tasks.find((item) => item.profileId === shown);
  const steps = useTaskSteps(batch.id, shown, task?.taskId ?? null);

  /** One action on every profile it fits; the first refusal is told. */
  const each = async (
    ids: string[],
    action: AgentControl,
    message?: string,
  ): Promise<boolean> => {
    const outcomes = await Promise.allSettled(
      ids.map((id) => controlAgentTask(batch.id, id, action, message)),
    );
    const refused = outcomes.find((outcome) => outcome.status === "rejected");
    if (refused) showErrorToast(translateBackendError(t, refused.reason));
    return !refused;
  };
  const idsWhere = (fits: (status: string) => boolean) =>
    batch.tasks
      .filter((item) => item.taskId && fits(item.status))
      .map((item) => item.profileId);

  if (batch.finished) {
    return (
      <ResultPane
        work={work}
        title={title}
        stepsOf={steps}
        factsOf={factsOf}
        selected={selected}
        onSelect={setSelected}
        onExport={onExport}
        onRepeat={onRepeat}
        onRetry={
          batch.tally.failed > 0
            ? () => {
                retryAgentBatch(batch.id).catch((error: unknown) => {
                  showSpendError(t, error);
                });
              }
            : undefined
        }
        onAskMore={onAskMore}
      />
    );
  }
  return (
    <WatchPane
      work={work}
      title={title}
      stepsOf={steps}
      factsOf={factsOf}
      selected={selected}
      onSelect={setSelected}
      stopping={batch.stopping}
      onAnswer={async (row, approve, text) => {
        if (!row.approval) return;
        await answerAgentApproval(
          batch.id,
          row.profileId,
          row.approval.approvalId,
          approve,
          text,
        );
      }}
      onPause={() =>
        void each(
          idsWhere((s) => s === "running"),
          "pause",
        )
      }
      onResume={() =>
        void each(
          idsWhere((s) => s === "paused"),
          "resume",
        )
      }
      onStop={() => {
        stopAgentBatch(batch.id).catch((error: unknown) => {
          showErrorToast(translateBackendError(t, error));
        });
      }}
      onTell={(text) =>
        each(
          selected ? [selected] : idsWhere((s) => isTaskActive(s as never)),
          "steer",
          text,
        )
      }
    />
  );
}
