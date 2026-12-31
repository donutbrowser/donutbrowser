import {
  type ReactNode,
  useEffect,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { useTranslation } from "react-i18next";
import { useCadenceWords } from "@/components/agent-schedules";
import { useScheduleWords } from "@/components/agent-tasks/parts";
import { LoadingButton } from "@/components/loading-button";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { FadingScrollArea } from "@/components/ui/fading-scroll-area";
import { useProfileEvents } from "@/hooks/use-profile-events";
import { translateBackendError } from "@/lib/backend-errors";
import {
  answerForeignPlan,
  type ForeignPlan,
  foreignPlans,
  plansWindow,
  stepLine,
} from "@/lib/foreign-plans";
import { dismissToast, showErrorToast, showToast } from "@/lib/toast-utils";
import { cn } from "@/lib/utils";

const TOAST = "foreign-plans";
const NOTICE = "foreign-plans-notice";

function useForeignPlans() {
  const [plans, setPlans] = useState(() => foreignPlans.peek() ?? []);
  useEffect(() => {
    const off = foreignPlans.subscribe({ value: setPlans });
    foreignPlans
      .load()
      .then(setPlans)
      .catch((error: unknown) => {
        console.warn("Failed to read what other devices made:", error);
      });
    return off;
  }, []);
  return plans;
}

/** On a page: something waits for the person, and a way to it. */
export function ForeignPlansNotice({ className }: { className?: string }) {
  const { t } = useTranslation();
  const plans = useForeignPlans();
  if (plans.length === 0) return null;
  return (
    <div
      data-slot={NOTICE}
      className={cn(
        "flex shrink-0 flex-col items-start gap-1 rounded-xl bg-foreground/5 px-2.5 py-2",
        className,
      )}
    >
      <p className="text-xs leading-relaxed text-muted-foreground">
        {t("agent.foreign.notice", { count: plans.length })}
      </p>
      <Button
        type="button"
        variant="link"
        className="h-auto p-0 text-xs"
        onClick={() => {
          plansWindow.show(true);
        }}
      >
        {t("agent.foreign.look")}
      </Button>
    </div>
  );
}

function Fact({ label, children }: { label: string; children: ReactNode }) {
  return (
    <>
      <dt className="text-muted-foreground">{label}</dt>
      <dd className="min-w-0 break-words">{children}</dd>
    </>
  );
}

/** All that decides what the plan does, as text and never as markup. */
function PlanFacts({
  plan,
  profileName,
}: {
  plan: ForeignPlan;
  profileName: (id: string) => string;
}) {
  const { t } = useTranslation();
  const scheduleWords = useScheduleWords();
  const cadenceWords = useCadenceWords();
  const profiles = (ids: string[]) => (
    <Fact label={t("agent.foreign.profiles")}>
      {ids.map(profileName).join(", ")}
    </Fact>
  );
  const text = "col-span-2 whitespace-pre-wrap break-words";
  return (
    <dl className="grid grid-cols-[auto_minmax(0,1fr)] gap-x-4 gap-y-1.5 text-xs">
      {plan.kind === "routine" && (
        <>
          <dd className={text}>{plan.content.prompt}</dd>
          <Fact label={t("agent.foreign.when")}>
            {scheduleWords(plan.content.schedule)}
          </Fact>
          {profiles(plan.content.profileIds)}
          {plan.content.startUrl && (
            <Fact label={t("agent.tasks.startUrl")}>
              {plan.content.startUrl}
            </Fact>
          )}
          <Fact label={t("agent.tasks.autonomy")}>
            {t(
              `agent.tasks.autonomyOptions.${plan.content.autonomy ?? "auto"}`,
            )}
          </Fact>
        </>
      )}
      {plan.kind === "recipe" && (
        <dd className={cn(text, "font-mono")}>
          {plan.content.steps.map(stepLine).join("\n")}
        </dd>
      )}
      {plan.kind === "playbook" && (
        <>
          <dd className={text}>{plan.content.instructions}</dd>
          {plan.content.sites.length > 0 && (
            <Fact label={t("agent.playbooks.sites")}>
              {plan.content.sites.join(", ")}
            </Fact>
          )}
        </>
      )}
      {plan.kind === "schedule" && (
        <>
          <Fact label={t("agent.foreign.when")}>
            {cadenceWords(plan.content)}
          </Fact>
          {profiles(plan.content.profileIds)}
        </>
      )}
    </dl>
  );
}

/**
 * The question about what another device made. It is on every page: a
 * schedule can be due while the person is anywhere in Donut.
 */
export function ForeignPlansWindow() {
  const { t } = useTranslation();
  const plans = useForeignPlans();
  const { profiles } = useProfileEvents();
  const open = useSyncExternalStore(plansWindow.subscribe, plansWindow.read);
  const [answering, setAnswering] = useState<string | null>(null);
  const told = useRef(new Set<string>());

  useEffect(() => {
    if (plans.length === 0) {
      dismissToast(TOAST);
      plansWindow.show(false);
      return;
    }
    const news = plans.some((plan) => !told.current.has(plan.mark));
    told.current = new Set(plans.map((plan) => plan.mark));
    const shown = document.querySelector(`[data-slot="${NOTICE}"]`) !== null;
    if (!news || shown || plansWindow.isOpen) return;
    showToast({
      id: TOAST,
      type: "info",
      title: t("agent.foreign.title"),
      description: t("agent.foreign.notice", { count: plans.length }),
      duration: 60_000,
      action: {
        label: t("agent.foreign.look"),
        onClick: () => {
          plansWindow.show(true);
        },
      },
    });
  }, [plans, t]);

  useEffect(() => {
    if (open) dismissToast(TOAST);
  }, [open]);

  const profileName = (id: string) =>
    profiles.find((profile) => profile.id === id)?.name ??
    t("agent.tasks.unknownProfile");

  const answer = async (mark: string, runHere: boolean) => {
    setAnswering(mark);
    try {
      await answerForeignPlan(mark, runHere);
      await foreignPlans.refresh();
    } catch (error) {
      showErrorToast(translateBackendError(t, error));
    } finally {
      setAnswering(null);
    }
  };

  return (
    <Dialog
      open={open && plans.length > 0}
      onOpenChange={(next) => {
        plansWindow.show(next);
      }}
    >
      <DialogContent
        data-slot="foreign-plans"
        className="flex max-h-[80vh] flex-col sm:max-w-lg"
      >
        <DialogHeader>
          <DialogTitle>{t("agent.foreign.title")}</DialogTitle>
          <DialogDescription>{t("agent.foreign.body")}</DialogDescription>
        </DialogHeader>
        <FadingScrollArea className="-mx-1 min-h-0 flex-1 px-1">
          <ul className="flex flex-col gap-3">
            {plans.map((plan) => (
              <li
                key={plan.mark}
                data-slot="foreign-plan"
                className="flex flex-col gap-3 rounded-xl bg-foreground/5 p-3"
              >
                <h3 className="text-sm font-medium break-words">
                  {t(`agent.foreign.kinds.${plan.kind}`, {
                    name: plan.content.name,
                  })}
                </h3>
                <PlanFacts plan={plan} profileName={profileName} />
                <div className="flex justify-end gap-2">
                  <Button
                    type="button"
                    size="sm"
                    variant="subtle"
                    className="h-8 rounded-lg text-xs"
                    disabled={answering !== null}
                    onClick={() => void answer(plan.mark, false)}
                  >
                    {t("agent.foreign.notHere")}
                  </Button>
                  <LoadingButton
                    type="button"
                    size="sm"
                    variant="soft"
                    className="h-8 rounded-lg text-xs"
                    isLoading={answering === plan.mark}
                    disabled={answering !== null}
                    onClick={() => void answer(plan.mark, true)}
                  >
                    {t("agent.foreign.runHere")}
                  </LoadingButton>
                </div>
              </li>
            ))}
          </ul>
        </FadingScrollArea>
      </DialogContent>
    </Dialog>
  );
}
