import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { LuCopy, LuDownload, LuRepeat, LuRotateCcw } from "react-icons/lu";
import { useNumber } from "@/components/agent-tasks/parts";
import type { ProfileFacts } from "@/components/agent-work/profile-facts";
import { ResultTable, tableText } from "@/components/agent-work/result-table";
import { StepsPanel } from "@/components/agent-work/steps-panel";
import { TellBar } from "@/components/agent-work/tell-bar";
import {
  needsBrowserUpdate,
  UpdateBrowser,
} from "@/components/agent-work/update-browser";
import { WorkHeader } from "@/components/agent-work/watch";
import { Button } from "@/components/ui/button";
import { FadingScrollArea } from "@/components/ui/fading-scroll-area";
import { type AgentStep, MAX_LIST_ROWS } from "@/lib/agent-tasks";
import { columnInSentence, summaryOf, type Work } from "@/lib/agent-work";
import { translateBackendError } from "@/lib/backend-errors";
import { showErrorToast, showSuccessToast } from "@/lib/toast-utils";

function Action({
  slot,
  icon,
  label,
  onClick,
}: {
  slot: string;
  icon: ReactNode;
  label: string;
  onClick: () => void;
}) {
  return (
    <Button
      type="button"
      variant="soft"
      size="sm"
      data-slot={slot}
      className="h-8 gap-1.5 rounded-lg text-xs [&_svg]:size-3.5"
      onClick={onClick}
    >
      {icon}
      {label}
    </Button>
  );
}

/** What came out, in one sentence: the totals asked for, or how it went. */
function useAnswer(work: Work): {
  answer: string;
  note: string | null;
  cut: string | null;
} {
  const { t, i18n } = useTranslation();
  const format = useNumber();
  const { done, failed, total, rows, sum, problems } = summaryOf(work, [
    t("agent.work.columns.orders"),
  ]);
  const cut = work.rows.filter((row) => row.more).length;
  const facts = [
    rows !== null && !sum && done > 0 && t("agent.work.rows", { count: rows }),
    sum &&
      `${format(sum.value)} ${columnInSentence(sum.column, i18n.language)}`,
    done > 0 && problems === 0 && t("agent.work.noProblems"),
    problems && t("agent.work.problems", { count: problems }),
  ].filter(Boolean);
  return {
    answer:
      facts.length > 0
        ? t("agent.work.answerIn", { facts: facts.join(", "), count: done })
        : t("agent.work.answerDone", { done, count: total }),
    note: failed > 0 ? t("agent.work.answerFailed", { count: failed }) : null,
    cut:
      cut > 0
        ? t("agent.work.listCut", { count: cut, n: format(MAX_LIST_ROWS) })
        : null,
  };
}

/** A task in several profiles that is over: the table is the page. */
export function ResultPane({
  work,
  title,
  stepsOf,
  factsOf,
  selected,
  onSelect,
  onExport,
  onRepeat,
  onRetry,
  onAskMore,
  onSaveTemplate,
}: {
  work: Work;
  title?: string;
  stepsOf: readonly AgentStep[];
  factsOf: (profileId: string) => ProfileFacts | null;
  selected: string | null;
  onSelect: (profileId: string | null) => void;
  onExport: () => void;
  /** Absent for the task of a routine: it repeats already. */
  onRepeat?: () => void;
  onRetry?: () => void;
  onAskMore: (text: string) => Promise<boolean>;
  onSaveTemplate?: ReactNode;
}) {
  const { t } = useTranslation();
  const { answer, note, cut } = useAnswer(work);
  const side = work.rows.find((row) => row.profileId === selected) ?? null;
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(
        tableText(t, work, (id) => factsOf(id)?.name ?? "", "\t"),
      );
      showSuccessToast(t("agent.output.copied"));
    } catch (error) {
      showErrorToast(translateBackendError(t, error));
    }
  };
  return (
    <section
      data-slot="agent-result-page"
      data-work-id={work.id}
      className="@container flex min-h-0 min-w-0 flex-1 flex-col gap-3"
    >
      <WorkHeader work={work} title={title} />
      <div className="flex min-h-0 flex-1 gap-5">
        <FadingScrollArea className="-mx-1 min-h-0 min-w-0 flex-1 px-1">
          <div className="@container flex flex-col gap-6 pt-4 pb-3">
            <div className="flex flex-col gap-4">
              <p
                data-slot="agent-answer"
                className="max-w-[36ch] text-3xl leading-tight font-medium tracking-tight text-balance"
              >
                {answer}
              </p>
              {note && <p className="text-sm text-destructive-text">{note}</p>}
              {cut && (
                <p
                  data-slot="agent-list-cut"
                  className="text-sm text-warning-text"
                >
                  {cut}
                </p>
              )}
              {work.rows.some((row) => needsBrowserUpdate(row.error)) && (
                <UpdateBrowser />
              )}
              <div className="flex flex-wrap items-center gap-1.5">
                <Action
                  slot="agent-table-export"
                  icon={<LuDownload aria-hidden="true" />}
                  label={t("agent.work.exportCsv")}
                  onClick={onExport}
                />
                <Action
                  slot="agent-table-copy"
                  icon={<LuCopy aria-hidden="true" />}
                  label={t("agent.output.copy")}
                  onClick={() => void copy()}
                />
                {onRepeat && (
                  <Action
                    slot="agent-run-save-routine"
                    icon={<LuRepeat aria-hidden="true" />}
                    label={t("agent.work.repeatDaily")}
                    onClick={onRepeat}
                  />
                )}
                {onRetry && (
                  <Action
                    slot="agent-batch-retry"
                    icon={<LuRotateCcw aria-hidden="true" />}
                    label={t("agent.tasks.retryFailed")}
                    onClick={onRetry}
                  />
                )}
                {onSaveTemplate}
              </div>
            </div>
            <ResultTable
              work={work}
              factsOf={factsOf}
              selected={selected}
              onOpen={onSelect}
              large
            />
          </div>
        </FadingScrollArea>
        {side && (
          <StepsPanel
            key={side.profileId}
            row={side}
            steps={stepsOf}
            facts={factsOf(side.profileId)}
            onClose={() => {
              onSelect(null);
            }}
            className="w-[min(22rem,40%)] shrink-0"
          />
        )}
      </div>
      <TellBar
        mode="followUp"
        placeholder={t("agent.work.askMore")}
        onSend={onAskMore}
      />
    </section>
  );
}
