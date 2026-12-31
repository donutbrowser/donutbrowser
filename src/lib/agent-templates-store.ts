import { invoke } from "@tauri-apps/api/core";
import type {
  OwnTemplate,
  OwnTemplateDraft,
  OwnTemplates,
} from "@/lib/agent-templates-own";

/** The thin client over `src-tauri/src/agent_tasks/templates.rs`. */

export const OWN_TEMPLATES_CHANGED = "agent-templates-changed";
/** A `donutbrowser://template/<slug>` link waits in the app. */
export const TEMPLATE_LINK = "agent-template-link";

export const listOwnTemplates = () =>
  invoke<OwnTemplates>("list_agent_templates");
export const createOwnTemplate = (template: OwnTemplateDraft) =>
  invoke<OwnTemplate>("create_agent_template", { template });
export const updateOwnTemplate = (id: string, template: OwnTemplateDraft) =>
  invoke<OwnTemplate>("update_agent_template", { id, template });
export const deleteOwnTemplate = (id: string) =>
  invoke<void>("delete_agent_template", { id });
/** Sends it to the team, or takes it back to this computer. */
export const shareOwnTemplate = (id: string, shared: boolean) =>
  invoke<OwnTemplate>("share_agent_template", { id, shared });
/** The slug of the link that waits, once. */
export const takeTemplateLink = () =>
  invoke<string | null>("take_template_link");

const RECENT_KEY = "donut.agentTemplates.recent";
const RECENT_KEPT = 6;

/** The templates used last on this device, newest first, as gallery keys. */
export function recentTemplates(): string[] {
  try {
    const stored: unknown = JSON.parse(localStorage.getItem(RECENT_KEY) ?? "");
    return Array.isArray(stored)
      ? stored.filter((key): key is string => typeof key === "string")
      : [];
  } catch {
    return [];
  }
}

export function rememberTemplate(key: string): string[] {
  const next = [key, ...recentTemplates().filter((item) => item !== key)].slice(
    0,
    RECENT_KEPT,
  );
  try {
    localStorage.setItem(RECENT_KEY, JSON.stringify(next));
  } catch {
    // A full or blocked store only costs the shortcut.
  }
  return next;
}
