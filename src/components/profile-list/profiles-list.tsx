import * as React from "react";
import { useTranslation } from "react-i18next";
import { GroupSuggestions } from "@/components/group-suggestions";
import { ProfileGrid } from "@/components/profile-grid/profile-grid";
import {
  ProfileViewSwitch,
  TileSizeSlider,
} from "@/components/profile-grid/view-controls";
import { WindowView } from "@/components/profile-grid/window-view";
import { BulkBar } from "@/components/profile-list/bulk-bar";
import { ProfileInspector } from "@/components/profile-list/profile-inspector";
import { ProfileListDialogs } from "@/components/profile-list/profile-list-dialogs";
import {
  getRowRuntime,
  hasLocalWindow,
  showRowWindow,
} from "@/components/profile-list/row-runtime";
import type { ProfilesListProps } from "@/components/profile-list/types";
import { useProfileList } from "@/components/profile-list/use-profile-list";
import { useProfileRows } from "@/components/profile-list/use-profile-rows";
import {
  type ProfileTableMeta,
  profileColumns,
} from "@/components/profile-table/columns";
import { ProfilesEmptyState } from "@/components/profile-table/empty-states";
import { ProfileTable } from "@/components/profile-table/profile-table";
import { useColumnFit } from "@/components/profile-table/use-column-fit";
import { TableViewControls } from "@/components/table-controls";
import { useProfilesView } from "@/hooks/use-profiles-view";

/** From this width on, the details of a profile stand beside the list. */
const INSPECTOR_WIDTH = 1200;

/**
 * The Profiles page below its header: the toolbar, the list as a grid or a
 * table, the details of one profile and the bar for the selection.
 */
export function ProfilesList(props: ProfilesListProps) {
  const { t } = useTranslation();
  const list = useProfileList(props);
  const { meta: listMeta, isEmpty } = list;

  const [tableWidth, setTableWidth] = React.useState(0);
  const columnFit = useColumnFit(list, tableWidth);
  const { cookieBotCompact } = columnFit;
  const meta = React.useMemo<ProfileTableMeta>(
    () => ({ ...listMeta, cookieBotCompact }),
    [listMeta, cookieBotCompact],
  );
  const columns = React.useMemo(() => profileColumns(t), [t]);
  const rows = useProfileRows(list, {
    columns,
    columnVisibility: columnFit.columnVisibility,
    meta,
  });

  const view = useProfilesView("view");
  const loaded = useProfilesView("loaded");
  const [opened, setOpened] = React.useState<string | null>(null);
  const openedProfile = opened ? list.profilesById.get(opened) : undefined;
  // A window that closed has nothing to show.
  const openedRuns =
    openedProfile !== undefined &&
    getRowRuntime(openedProfile, listMeta).isRunning;
  React.useEffect(() => {
    if (opened && !openedRuns) setOpened(null);
  }, [opened, openedRuns]);
  const closeWindow = React.useCallback(() => {
    setOpened((before) => {
      if (before) {
        requestAnimationFrame(() =>
          document.getElementById(`tile-${before}`)?.focus(),
        );
      }
      return null;
    });
  }, []);

  const workspaceRef = React.useRef<HTMLDivElement | null>(null);
  const [inspectorBeside, setInspectorBeside] = React.useState(false);
  React.useEffect(() => {
    const element = workspaceRef.current;
    if (!element) return;
    const update = () =>
      setInspectorBeside(element.clientWidth >= INSPECTOR_WIDTH);
    update();
    const observer = new ResizeObserver(update);
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  return (
    <>
      {isEmpty && (
        <div className="flex min-h-0 flex-1 items-center justify-center px-6 py-10">
          <ProfilesEmptyState
            kind={props.profilesUnavailable ? "unavailable" : "onboarding"}
            onCreateProfile={props.onCreateProfile}
            onImportProfiles={props.onImportProfiles}
            onRetryLoad={props.onRetryLoad}
            onShowFolder={props.onShowProfilesFolder}
          />
        </div>
      )}
      <div
        hidden={isEmpty}
        data-slot="profile-toolbar"
        className="@container/tools mb-3 shrink-0"
      >
        <div className="flex items-center gap-1.5">
          <ProfileViewSwitch view={view} />
          {props.filterControls}
          {view === "grid" && <TileSizeSlider />}
          <TableViewControls
            table={rows.table}
            view={list.order.view}
            labels={columnFit.columnLabels}
            columns={view === "table"}
          />
        </div>
      </div>
      {!isEmpty && (
        <GroupSuggestions
          profiles={list.allProfiles}
          groups={props.groups}
          runningProfiles={list.runningProfiles}
        />
      )}
      <div
        ref={workspaceRef}
        hidden={isEmpty}
        data-slot="profile-workspace"
        className="relative flex min-h-0 min-w-0 flex-1 gap-3"
      >
        {!loaded ? null : view === "grid" ? (
          <ProfileGrid list={list} rows={rows} onOpenWindow={setOpened} />
        ) : (
          <ProfileTable
            list={list}
            rows={rows}
            layout={columnFit}
            meta={meta}
            onWidthChange={setTableWidth}
          />
        )}
        <ProfileInspector list={list} beside={inspectorBeside} />
      </div>
      {opened && openedProfile && openedRuns && (
        <WindowView
          key={opened}
          profile={openedProfile}
          moves={list.motionAllowed}
          usable={props.bulkActionsUnlocked ?? false}
          hasWindow={hasLocalWindow(openedProfile, listMeta)}
          onShowWindow={() => showRowWindow(openedProfile, listMeta)}
          onClose={closeWindow}
        />
      )}
      <BulkBar list={list} rows={rows} />
      <ProfileListDialogs list={list} />
    </>
  );
}
