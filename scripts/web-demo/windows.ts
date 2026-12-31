import i18n from "@/i18n";
import type { BrowserProfile } from "@/types";
import type { Stage } from "./stage/stage";
import { words } from "./words";

/** The browsers that the visitor started. They stand on the stage over the app. */
const windows = new Map<string, ReturnType<Stage["open"]>>();

export function openWindow(
  { id, name }: BrowserProfile,
  order: number,
  onClose: () => void,
): void {
  const known = windows.get(id);
  if (known) {
    known.toFront();
    return;
  }
  const tile = document.querySelector(
    `[data-slot=profile-tile][data-profile-id="${id}"], [data-slot=profile-tile]`,
  );
  const { left, top, width, height } = (
    tile ?? document.body
  ).getBoundingClientRect();
  const opened = window.donutStage?.open(
    {
      name,
      order,
      closeLabel: i18n.t("common.buttons.close"),
      sitesSee: words.sitesSee,
    },
    { x: left, y: top, width, height },
    onClose,
  );
  if (opened) windows.set(id, opened);
}

export function closeWindow(profileId: string): void {
  windows.get(profileId)?.close();
  windows.delete(profileId);
}
