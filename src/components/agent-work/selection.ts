import type { GalleryOpen } from "@/components/agent-chat/templates";
import type { AgentRoutineDraft } from "@/lib/agent-tasks";

/** What the main pane of the agent page shows. */
export type PaneSelection =
  | { kind: "new" }
  | { kind: "templates"; open?: GalleryOpen }
  /** Whatever waits for the person: its task opens. */
  | { kind: "inbox" }
  | { kind: "playbooks" }
  | { kind: "telegram" }
  | { kind: "memory"; profileId: string | null }
  | { kind: "chat"; id: string }
  | { kind: "run"; id: string; profileId?: string }
  | { kind: "routine"; id: string }
  | { kind: "draft"; draft: AgentRoutineDraft; nonce: number };
