import { motion } from "motion/react";
import { useTranslation } from "react-i18next";
import { LuEye, LuLightbulb, LuMousePointerClick } from "react-icons/lu";
import { type AgentStep, hostOf } from "@/lib/agent-tasks";
import { MOTION_DURATION, MOTION_EASE_OUT } from "@/lib/motion";
import { cn } from "@/lib/utils";

const STEP_ICON = {
  think: LuLightbulb,
  act: LuMousePointerClick,
  observe: LuEye,
} as const;

export function StepRow({
  step,
  current,
  animate,
}: {
  step: AgentStep;
  current: boolean;
  animate: boolean;
}) {
  const { t } = useTranslation();
  const Icon = STEP_ICON[step.kind] ?? LuEye;
  const host = hostOf(step.url);
  return (
    <motion.li
      data-slot="agent-step"
      data-kind={step.kind}
      data-current={current ? "true" : undefined}
      initial={animate ? { opacity: 0, y: 4 } : false}
      animate={{ opacity: 1, y: 0 }}
      transition={
        animate
          ? { duration: MOTION_DURATION.slow, ease: MOTION_EASE_OUT }
          : { duration: 0 }
      }
      className="grid grid-cols-[1rem_minmax(0,1fr)] gap-x-3 py-1.5"
    >
      <span
        className="grid h-5 place-items-center"
        title={t(`agent.tasks.stepKinds.${step.kind}`)}
      >
        {current ? (
          <span
            aria-hidden="true"
            className="size-2 animate-pulse rounded-full bg-primary motion-reduce:animate-none"
          />
        ) : (
          <Icon
            className={cn(
              "size-3.5",
              step.kind === "act" ? "text-foreground" : "text-muted-foreground",
            )}
            aria-hidden="true"
          />
        )}
      </span>
      <div className="flex min-w-0 flex-col gap-0.5">
        <p
          className={cn(
            "text-sm leading-5 break-words transition-colors duration-300 motion-reduce:transition-none",
            current || step.kind === "act"
              ? "text-foreground"
              : "text-muted-foreground",
          )}
        >
          {step.text}
        </p>
        {(host || step.tool) && (
          <span className="truncate text-[11px] text-muted-foreground">
            {[step.tool, host].filter(Boolean).join(" · ")}
          </span>
        )}
      </div>
    </motion.li>
  );
}
