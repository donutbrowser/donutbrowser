import { invoke } from "@tauri-apps/api/core";
import type { AgentPlaybookDraft } from "@/lib/agent-playbooks";
import type { AgentRoutineDraft } from "@/lib/agent-tasks";
import { createSharedResource } from "@/lib/profile-list-store";
import type { RecipeStep } from "@/lib/recipes";
import type { AgentSchedule } from "@/lib/schedules";

/**
 * What another device made and would run here. It waits until the person of
 * this computer says yes. The client over `src-tauri/src/access/plans.rs`.
 */

interface Waits<Kind extends string, Content> {
  /** Stands for exactly this content. A change of it is another question. */
  mark: string;
  id: string;
  kind: Kind;
  content: Content;
}

export type ForeignPlan =
  | Waits<"routine", AgentRoutineDraft>
  | Waits<"recipe", { name: string; steps: RecipeStep[] }>
  | Waits<"schedule", Omit<AgentSchedule, "id">>
  | Waits<"playbook", Omit<AgentPlaybookDraft, "shared">>;

export const foreignPlans = createSharedResource(
  () => invoke<ForeignPlan[]>("list_foreign_plans"),
  { events: ["foreign-plans-changed"] },
);
export const answerForeignPlan = (mark: string, runHere: boolean) =>
  invoke<ForeignPlan[]>("answer_foreign_plan", { mark, runHere });

/** The window with the question. A message and two pages open it. */
export const plansWindow = {
  isOpen: false,
  listeners: new Set<() => void>(),
  subscribe(listener: () => void) {
    plansWindow.listeners.add(listener);
    return () => {
      plansWindow.listeners.delete(listener);
    };
  },
  read: () => plansWindow.isOpen,
  show(open: boolean) {
    plansWindow.isOpen = open;
    for (const listener of plansWindow.listeners) listener();
  },
};

/** One step of a recipe on one line: what it does, and with what. */
export function stepLine({ type, ...rest }: RecipeStep): string {
  const details = Object.values(rest)
    .filter((value) => value !== null && value !== undefined)
    .map((value) =>
      typeof value === "object" ? JSON.stringify(value) : String(value),
    );
  return [type, ...details].join("  ");
}
