import type { IconType } from "react-icons";
import {
  LuCookie,
  LuMoon,
  LuPin,
  LuPinOff,
  LuPlay,
  LuPuzzle,
  LuRefreshCw,
  LuShuffle,
  LuSlidersHorizontal,
  LuSquare,
  LuTrash2,
  LuUsers,
  LuWifi,
} from "react-icons/lu";
import type { ProfileList } from "@/components/profile-list/use-profile-list";

interface BulkAction {
  id: string;
  Icon: IconType;
  label: string;
  /** Said instead of the label where the pointer rests. */
  tooltip?: string;
  /** How many of the selected profiles it applies to. */
  count?: number;
  disabled?: boolean;
  /** Needs a plan that this account does not have. */
  needsPro?: boolean;
  destructive?: boolean;
  /** Kept behind "More actions" in the bar. */
  more?: boolean;
  run: () => void;
}

/**
 * What can be done with the selection, for the bar at the lower edge and for
 * the menu of a selected tile.
 */
export function bulkActions(list: ProfileList): BulkAction[] {
  const { props, bot, order, bulkCounts, selectionMay, meta } = list;
  const { t } = meta;
  const { selectedProfiles, bulkActionsUnlocked: unlocked = false } = props;
  const mayEdit = selectionMay("edit");
  const allPinned = selectedProfiles.every((id) => order.pinned.has(id));
  const actions: BulkAction[] = [];
  const add = (
    when: unknown,
    action: Omit<BulkAction, "run">,
    run: (() => void) | undefined,
  ) => {
    if (when && run) actions.push({ ...action, run });
  };
  const paid = (id: "run" | "stop", Icon: IconType, run?: () => void) =>
    add(
      true,
      {
        id,
        Icon,
        label: t(`profiles.actionBar.${id}Count`, { count: bulkCounts[id] }),
        tooltip: t(
          unlocked
            ? `profiles.actionBar.${id}Selected`
            : "profiles.actionBar.proRequired",
        ),
        count: bulkCounts[id],
        disabled: !unlocked || bulkCounts[id] === 0,
        needsPro: !unlocked,
      },
      run,
    );

  paid("run", LuPlay, props.onBulkRun);
  paid("stop", LuSquare, props.onBulkStop);
  add(
    mayEdit,
    { id: "edit", Icon: LuSlidersHorizontal, label: t("bulkEdit.action") },
    () => list.setBulkEditOpen(true),
  );
  add(
    true,
    {
      id: "pin",
      Icon: allPinned ? LuPinOff : LuPin,
      label: t(allPinned ? "profileTable.menu.unpin" : "profileTable.menu.pin"),
    },
    () => order.togglePinned(selectedProfiles),
  );
  add(
    mayEdit,
    {
      id: "group",
      Icon: LuUsers,
      label: t("profiles.actionBar.assignToGroup"),
    },
    props.onBulkGroupAssignment,
  );
  add(
    mayEdit,
    { id: "proxy", Icon: LuWifi, label: t("profiles.actionBar.assignProxy") },
    props.onBulkProxyAssignment,
  );
  add(
    mayEdit,
    {
      id: "distribute",
      Icon: LuShuffle,
      label: t("profiles.actionBar.distributeProxies"),
      more: true,
    },
    props.onBulkProxyDistribution,
  );
  add(
    mayEdit,
    {
      id: "extensions",
      Icon: LuPuzzle,
      label: t("profiles.actionBar.assignExtensionGroup"),
      more: true,
    },
    props.onBulkExtensionGroupAssignment,
  );
  add(
    selectionMay("cookies"),
    {
      id: "cookies",
      Icon: LuCookie,
      label: t("profiles.actionBar.copyCookies"),
      more: true,
    },
    props.onBulkCopyCookies,
  );
  add(
    true,
    {
      id: "sync",
      Icon: LuRefreshCw,
      label: t("profiles.actionBar.enableSync"),
      more: true,
    },
    props.onBulkEnableSync,
  );
  add(
    true,
    {
      id: "bot",
      Icon: LuMoon,
      label: t("cookieBot.actionBar.enrol"),
      disabled: !bot.cookieBotUnlocked,
      needsPro: !bot.cookieBotUnlocked,
      more: true,
    },
    bot.handleBulkCookieBotEnrol,
  );
  add(
    selectionMay("delete"),
    {
      id: "trash",
      Icon: LuTrash2,
      label: t("profileTable.menu.moveToTrash"),
      destructive: true,
      more: true,
    },
    props.onBulkDelete,
  );
  return actions;
}
