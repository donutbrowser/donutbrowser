import { invoke } from "@tauri-apps/api/core";
import { createSharedResource } from "@/lib/profile-list-store";

/**
 * A program on this computer that asks for the local API. The client over
 * `src-tauri/src/access/api_request.rs`.
 */

/** The API went on without its switch: read the settings again. */
export const LOCAL_API_CHANGED = "local-api-changed";

export interface LocalApiRequest {
  id: string;
  /** The program chose it itself. */
  name: string;
  isOn: boolean;
}

export const localApiRequest = createSharedResource(
  () => invoke<LocalApiRequest | null>("get_local_api_request"),
  { events: ["local-api-request"] },
);

export const answerLocalApiRequest = (id: string, allow: boolean) =>
  invoke<void>("answer_local_api_request", { id, allow });
