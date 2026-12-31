import * as React from "react";
import { createPortal } from "react-dom";
import { useTranslation } from "react-i18next";
import type { IconType } from "react-icons";
import { LuShieldBan, LuWifi } from "react-icons/lu";
import { tableSelectionCounts } from "@/components/data-table-action-bar";
import { nextTile, placeOf } from "@/components/profile-grid/grid-layout";
import { PressRing } from "@/components/profile-grid/press-ring";
import { ProfileTile } from "@/components/profile-grid/profile-tile";
import type {
  TileActions,
  TileField,
} from "@/components/profile-grid/tile-actions";
import {
  type OpenField,
  TileEditor,
} from "@/components/profile-grid/tile-editor";
import { tileModel } from "@/components/profile-grid/tile-model";
import { canOpen, type TileState } from "@/components/profile-grid/tile-state";
import { noteTilesInView } from "@/components/profile-grid/tiles-in-view";
import { useAreaSelect } from "@/components/profile-grid/use-area-select";
import { useTileLookups } from "@/components/profile-grid/use-tile-lookups";
import { useTileMotion } from "@/components/profile-grid/use-tile-motion";
import {
  TILE_CONTROL,
  useTilePress,
} from "@/components/profile-grid/use-tile-press";
import {
  useGridLayout,
  useVisibleRows,
} from "@/components/profile-grid/use-visible-rows";
import { ListEmptyState } from "@/components/profile-list/list-empty-state";
import { RowMenu } from "@/components/profile-list/row-menu";
import {
  getRowRuntime,
  hasLocalWindow,
  showRowWindow,
  toggleRowRun,
} from "@/components/profile-list/row-runtime";
import { useNewProfile } from "@/components/profile-list/use-new-profile";
import type { ProfileList } from "@/components/profile-list/use-profile-list";
import type { ProfileRows } from "@/components/profile-list/use-profile-rows";
import {
  profileIdAt,
  useRowKeys,
} from "@/components/profile-list/use-row-keys";
import { RenameInput } from "@/components/profile-table/cells/name-cell";
import { SharedTooltip } from "@/components/ui/shared-tooltip";
import { hasLivePicture } from "@/hooks/use-live-pictures";
import { useAskForProfile } from "@/hooks/use-profile-requests";
import { noteGridWidth, useProfilesView } from "@/hooks/use-profiles-view";
import { useScrollFade } from "@/hooks/use-scroll-fade";
import { isCrossOsProfile } from "@/lib/browser-utils";
import { selectTableRange } from "@/lib/table-tools";
import { showErrorToast } from "@/lib/toast-utils";
import { cn } from "@/lib/utils";
import type { BrowserProfile } from "@/types";

const LAUNCHES: ReadonlySet<TileState> = new Set([
  "stopped",
  "failed",
  "elsewhere",
]);

/**
 * What the menu of a tile changes: also the facts that have no icon yet. The
 * two that are changed most stand on its first level, with an icon.
 */
const CHANGES = [
  { id: "route", labelKey: "profiles.table.proxy", icon: LuWifi },
  { id: "dns", labelKey: "dnsBlocklist.title", icon: LuShieldBan },
  { id: "status", labelKey: "profileStatuses.column" },
  { id: "tags", labelKey: "profileTable.tagsHeader" },
  { id: "note", labelKey: "profileTable.noteHeader" },
  { id: "extensions", labelKey: "profiles.table.ext" },
] as const satisfies { id: TileField; labelKey: string; icon?: IconType }[];

/** Within this time a second click belongs to the first. */
const AGAIN_MS = 500;

/** How long the grid looks for a tile that a key scrolled to. */
const FOCUS_FRAMES = 8;

/**
 * The profiles as tiles. Only the rows near the view are in the page, one
 * tooltip and one popover serve all tiles, and a tile is drawn again only when
 * its own values change.
 */
export function ProfileGrid({
  list,
  rows,
  onOpenWindow,
}: {
  list: ProfileList;
  rows: ProfileRows;
  /** Opens one window large. */
  onOpenWindow: (profileId: string) => void;
}) {
  const { t } = useTranslation();
  const { meta, props, profilesById, allProfiles, motionAllowed, rename } =
    list;
  const {
    isLoading = false,
    selectedProfiles,
    onSelectedProfilesChange,
  } = props;
  const { sortedRows, table } = rows;
  const scroller = React.useRef<HTMLDivElement | null>(null);
  useScrollFade(scroller);

  // The width the person chose for a tile. The columns stretch it.
  const size = useProfilesView("tileSize");
  const grid = useGridLayout(scroller, size);
  const layout = grid?.layout ?? null;
  React.useEffect(() => {
    if (grid) noteGridWidth(grid.width);
  }, [grid]);
  const columns = layout?.columns ?? 1;
  const rowCount = Math.ceil(sortedRows.length / columns);
  const visible = useVisibleRows({ scroller, layout, rowCount });
  const orderKey = React.useMemo(
    () => sortedRows.map((row) => row.id).join(","),
    [sortedRows],
  );
  // biome-ignore lint/correctness/useExhaustiveDependencies: the key names the order
  const order = React.useMemo(
    () => new Map(sortedRows.map((row, index) => [row.id, index])),
    [orderKey],
  );

  // Without the rows that are drawn around the view.
  const seen = layout
    ? sortedRows
        .slice(visible.seenFirst * columns, visible.seenEnd * columns)
        .map((row) => row.id)
        .join(",")
    : "";
  React.useEffect(() => {
    noteTilesInView(seen ? seen.split(",") : []);
  }, [seen]);
  React.useEffect(() => () => noteTilesInView([]), []);

  const scrollToTile = React.useRef<((index: number) => void) | null>(null);
  scrollToTile.current = (index) => {
    const element = scroller.current;
    if (!element || !layout) return;
    const { y } = placeOf(index, layout);
    const bar = selectedProfiles.length > 0 ? 88 : 0;
    const bottom = y + layout.row - element.clientHeight + bar;
    if (y < element.scrollTop) element.scrollTop = y;
    else if (bottom > element.scrollTop) element.scrollTop = bottom;
  };
  const flash = useNewProfile({
    allProfiles,
    shown: sortedRows,
    isLoading,
    scrollToIndex: scrollToTile,
  });

  // The grid is one tab stop. Arrows move it from tile to tile.
  const [focused, setFocused] = React.useState<string | null>(null);
  const activeId =
    focused !== null && order.has(focused) ? focused : sortedRows[0]?.id;
  const focusTile = React.useCallback((index: number, id: string) => {
    setFocused(id);
    scrollToTile.current?.(index);
    let frames = 0;
    const focus = () => {
      const tile = document.getElementById(`tile-${id}`);
      if (tile) tile.focus({ preventScroll: true });
      else if (++frames < FOCUS_FRAMES) requestAnimationFrame(focus);
    };
    focus();
  }, []);

  const [openField, setOpenField] = React.useState<OpenField | null>(null);
  const closeField = React.useCallback(() => setOpenField(null), []);

  const anchorRef = React.useRef<string | null>(null);
  const select = (profileId: string, range: boolean, on?: boolean) => {
    const ids = sortedRows.map((row) => row.id);
    onSelectedProfilesChange((before) => {
      const next = selectTableRange(
        ids,
        Object.fromEntries(before.map((id) => [id, true as const])),
        anchorRef.current,
        profileId,
        on ?? (range || !before.includes(profileId)),
        range,
      );
      return Object.keys(next).filter((id) => next[id]);
    });
    if (!range) anchorRef.current = profileId;
  };

  const askFor = useAskForProfile();
  const lookups = useTileLookups(list);

  // The handlers read the newest state through a ref: the object the tiles
  // get never changes.
  const run = {
    launch: (id) => withProfile(id, meta.launchRow),
    cancel: (id) => withProfile(id, meta.cancelRow),
    stop: (id) => withProfile(id, meta.stopRow),
    open: (id) => {
      if (hasLivePicture(id)) onOpenWindow(id);
      else withProfile(id, showWithoutPicture);
    },
    showWindow: (id) => withProfile(id, (one) => showRowWindow(one, meta)),
    select,
    details: (id, method) =>
      withProfile(id, (one) => list.openDetails(one, method)),
    edit: (id, field, anchor) =>
      withProfile(id, (profile) => setOpenField({ profile, field, anchor })),
    sync: (id) =>
      withProfile(id, (one) => props.onOpenProfileSyncDialog?.(one)),
    bot: (id) =>
      withProfile(id, (one) => {
        const { schedule } = meta.getProfileBotState(id);
        if (schedule) meta.onBotEdit(one, schedule);
        else meta.onBotViewActivity(one);
      }),
    traffic: (id) => meta.onOpenTrafficDialog?.(id),
    askFor: (id) => withProfile(id, (one) => void askFor(id, one.name)),
    answer: (id) => props.agentAsks?.get(id)?.open(),
  } satisfies TileActions;
  function withProfile(
    id: string,
    act: (profile: NonNullable<ReturnType<typeof profilesById.get>>) => void,
  ) {
    const profile = profilesById.get(id);
    if (profile) act(profile);
  }
  /** There is nothing to see large, so the real window comes to the front. */
  function showWithoutPicture(profile: BrowserProfile) {
    if (hasLocalWindow(profile, meta)) showRowWindow(profile, meta);
    else list.openDetails(profile, "pointer");
  }
  const runRef = React.useRef<TileActions>(run);
  runRef.current = run;
  const [actions] = React.useState<TileActions>(() => ({
    launch: (...args) => runRef.current.launch(...args),
    cancel: (...args) => runRef.current.cancel(...args),
    stop: (...args) => runRef.current.stop(...args),
    open: (...args) => runRef.current.open(...args),
    showWindow: (...args) => runRef.current.showWindow(...args),
    select: (...args) => runRef.current.select(...args),
    details: (...args) => runRef.current.details(...args),
    edit: (...args) => runRef.current.edit(...args),
    sync: (...args) => runRef.current.sync(...args),
    bot: (...args) => runRef.current.bot(...args),
    traffic: (...args) => runRef.current.traffic(...args),
    askFor: (...args) => runRef.current.askFor(...args),
    answer: (...args) => runRef.current.answer(...args),
  }));

  const gridRef = React.useRef<HTMLDivElement | null>(null);
  const ids = React.useMemo(
    () => (orderKey ? orderKey.split(",") : []),
    [orderKey],
  );
  const press = useTilePress({ list, grid: gridRef, scroller, layout, ids });
  const areaRef = React.useRef<HTMLDivElement | null>(null);
  useAreaSelect({
    box: areaRef,
    grid: gridRef,
    scroller,
    layout,
    ids,
    selected: selectedProfiles,
    onSelect: onSelectedProfilesChange,
  });
  const menuByKeyboard = React.useRef(false);
  const takeRowKey = useRowKeys(list, rows, {
    axis: "x",
    onMenuKey: () => {
      menuByKeyboard.current = true;
    },
  });

  const onKeyDown = (event: React.KeyboardEvent<HTMLElement>) => {
    const target = event.target as HTMLElement;
    if (target.matches('input, textarea, [contenteditable="true"]')) return;
    const id = profileIdAt(target);
    const profile = id ? profilesById.get(id) : undefined;
    if (!id || !profile) return;
    const onTile = target.dataset.slot === "profile-tile";
    const picking = selectedProfiles.length > 0;
    if (picking && event.key === "Enter") {
      event.preventDefault();
      event.stopPropagation();
      if (event.metaKey || event.ctrlKey) launchSelection();
      else select(id, false);
      return;
    }
    if (picking && event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      onSelectedProfilesChange([]);
      return;
    }
    if (takeRowKey(event, profile, onTile)) return;
    if (event.defaultPrevented || event.metaKey || event.ctrlKey) return;
    if (event.altKey) return;
    if (!onTile && event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      document.getElementById(`tile-${id}`)?.focus();
      return;
    }
    if (onTile && event.key === "Enter") {
      event.preventDefault();
      const state = target.dataset.state as TileState;
      if (canOpen(state)) actions.open(id);
      else if (LAUNCHES.has(state) && getRowRuntime(profile, meta).canToggle)
        actions.launch(id);
      return;
    }
    if (onTile && event.key === "F2") {
      event.preventDefault();
      if (
        !isCrossOsProfile(profile) &&
        list.rights.may("edit", profile) &&
        !getRowRuntime(profile, meta).isRuntimeLocked
      ) {
        list.startRename(profile);
      }
      return;
    }
    const index = order.get(id);
    if (index === undefined || !layout) return;
    const page = Math.floor((scroller.current?.clientHeight ?? 0) / layout.row);
    const next = nextTile(event.key, index, sortedRows.length, columns, page);
    if (next === null) return;
    event.preventDefault();
    const nextId = sortedRows[next]?.id;
    if (!nextId || nextId === id) return;
    if (event.shiftKey) {
      anchorRef.current ??= id;
      if (selectedProfiles.length === 0) anchorRef.current = id;
      select(nextId, true, true);
    }
    focusTile(next, nextId);
  };

  const launchSelection = () => {
    if (props.bulkActionsUnlocked) props.onBulkRun?.();
    else if (selectedProfiles.length === 1) {
      const only = profilesById.get(selectedProfiles[0]);
      if (only) toggleRowRun(only, meta);
    } else showErrorToast(t("profiles.actionBar.proRequired"));
  };

  // While something is selected, a click anywhere on a tile selects. It comes
  // here before any button of the tile hears of it.
  const pickedAt = React.useRef(Number.NEGATIVE_INFINITY);
  const onClickCapture = (event: React.MouseEvent<HTMLElement>) => {
    const target = event.target as HTMLElement;
    if (!scroller.current?.contains(target)) return;
    if (press.takeSpent()) {
      event.preventDefault();
      event.stopPropagation();
      return;
    }
    const id = profileIdAt(target);
    if (!id) {
      if (selectedProfiles.length > 0) onSelectedProfilesChange([]);
      return;
    }
    if (target.closest('input, [contenteditable="true"]')) return;
    // The second half of a double click selects too: it must not launch what
    // the first half took out of the selection.
    const again =
      event.detail > 1 && performance.now() - pickedAt.current < AGAIN_MS;
    if (
      selectedProfiles.length === 0 &&
      !again &&
      !event.shiftKey &&
      !event.metaKey &&
      !event.ctrlKey
    ) {
      return;
    }
    event.preventDefault();
    event.stopPropagation();
    pickedAt.current = performance.now();
    select(id, event.shiftKey);
  };

  const onClick = (event: React.MouseEvent<HTMLElement>) => {
    const target = event.target as HTMLElement;
    const id = profileIdAt(target);
    if (!id || target.closest(TILE_CONTROL)) return;
    const picture = target.closest("[data-slot='tile-picture']");
    const tile = target.closest<HTMLElement>("[data-slot='profile-tile']");
    if (picture && canOpen(tile?.dataset.state as TileState)) {
      actions.open(id);
    }
  };
  const onDoubleClick = (event: React.MouseEvent<HTMLElement>) => {
    const target = event.target as HTMLElement;
    const tile = target.closest<HTMLElement>("[data-slot='profile-tile']");
    const id = tile?.dataset.profileId;
    const profile = id ? profilesById.get(id) : undefined;
    if (!id || !profile || target.closest(TILE_CONTROL)) return;
    if (performance.now() - pickedAt.current < AGAIN_MS) return;
    window.getSelection()?.removeAllRanges();
    if (
      LAUNCHES.has(tile?.dataset.state as TileState) &&
      getRowRuntime(profile, meta).canToggle
    ) {
      actions.launch(id);
    }
  };

  const firstIndex = visible.first * columns;
  const drawn = layout
    ? sortedRows.slice(firstIndex, visible.end * columns)
    : [];
  const picking = selectedProfiles.length > 0;
  const selected = React.useMemo(
    () => new Set(selectedProfiles),
    [selectedProfiles],
  );

  return (
    <div
      ref={scroller}
      data-slot="profile-grid"
      onPointerDownCapture={(event) => {
        press.onPointerDown(event);
        // The menu opens on a long touch too, and that is the selection here.
        if (event.pointerType === "touch") event.stopPropagation();
      }}
      onContextMenuCapture={(event) => {
        if ((event.nativeEvent as PointerEvent).pointerType !== "touch") return;
        event.preventDefault();
        event.stopPropagation();
      }}
      onClickCapture={onClickCapture}
      className={cn(
        "scroll-fade relative -mr-3 -ml-1 min-h-0 min-w-0 flex-1 overflow-x-hidden overflow-y-auto pt-1 pl-1 select-none",
        tableSelectionCounts(table).selected > 0 &&
          "pb-[calc(var(--table-action-bar-height,56px)+32px)]",
      )}
    >
      {sortedRows.length === 0 ? (
        isLoading ? (
          <GridSkeleton grid={grid} />
        ) : list.isEmpty ? null : (
          <div className="py-16">
            <ListEmptyState list={list} />
          </div>
        )
      ) : (
        <RowMenu
          list={list}
          openedByKeyboard={menuByKeyboard}
          forSelection
          changesOf={(profile) => {
            const tile = document.getElementById(`tile-${profile.id}`);
            const at = tile?.querySelector<HTMLElement>(
              "[data-slot='tile-name']",
            );
            const { isRuntimeLocked } = getRowRuntime(profile, meta);
            if (
              !at ||
              isCrossOsProfile(profile) ||
              !list.rights.may("edit", profile)
            ) {
              return [];
            }
            return CHANGES.filter(
              ({ id }) => id !== "route" || !isRuntimeLocked,
            ).map(({ id, labelKey, ...change }) => ({
              id,
              label: t(labelKey),
              icon: "icon" in change ? change.icon : undefined,
              run: () => actions.edit(profile.id, id, at),
            }));
          }}
        >
          <div
            ref={gridRef}
            role="grid"
            aria-label={t("profiles.title")}
            aria-rowcount={rowCount}
            aria-colcount={columns}
            aria-multiselectable="true"
            data-reorder-scope=""
            onKeyDown={onKeyDown}
            onClick={onClick}
            onDoubleClick={onDoubleClick}
            onFocus={(event) => {
              const id = profileIdAt(event.target);
              if (id && id !== focused) setFocused(id);
            }}
            style={{
              width: grid?.width,
              height: layout ? rowCount * layout.row : undefined,
            }}
          >
            {layout && (
              <GridRows
                first={visible.first}
                columns={columns}
                ids={drawn.map((row) => row.id)}
              />
            )}
            <div
              role="presentation"
              className="grid gap-x-3 gap-y-3.5"
              style={{
                gridTemplateColumns: `repeat(${columns}, minmax(0, 1fr))`,
                transform: layout
                  ? `translateY(${visible.first * layout.row}px)`
                  : undefined,
              }}
            >
              {drawn.map((row, offset) => (
                <ProfileTile
                  key={row.id}
                  profileId={row.id}
                  model={tileModel(row.original, meta, lookups, {
                    isInspected: list.info.profile?.id === row.id,
                    isMoving: press.movingIds?.has(row.id) ?? false,
                  })}
                  selected={selected.has(row.id)}
                  picking={picking}
                  active={row.id === activeId}
                  columnIndex={(firstIndex + offset) % columns}
                  width={Math.floor((layout?.tile ?? 0) / 4) * 4}
                  actions={actions}
                  agentActivity={meta.agentActivity}
                  trafficStore={meta.trafficStore}
                  editor={
                    rename.profileToRename?.id === row.id ? (
                      <RenameInput
                        profile={row.original}
                        meta={meta}
                        className="-ml-1 px-1 text-[13px]"
                      />
                    ) : null
                  }
                  flashAt={
                    motionAllowed && flash?.id === row.id ? flash.at : null
                  }
                />
              ))}
            </div>
            {layout && motionAllowed && press.held && !picking && (
              <PressRing
                place={placeOf(order.get(press.held) ?? 0, layout)}
                width={layout.tile}
              />
            )}
          </div>
        </RowMenu>
      )}
      {layout && (
        <TileMotion
          scroller={scroller}
          order={order}
          layout={layout}
          enabled={motionAllowed}
        />
      )}
      <SharedTooltip root={scroller} />
      {createPortal(
        // The layer keeps the pointer from what it goes over: no tooltip opens.
        <div
          ref={areaRef}
          aria-hidden="true"
          data-slot="selection-area"
          data-state="closed"
          className="fixed inset-0 z-[60] data-[state=closed]:hidden"
        >
          <div className="absolute top-0 left-0 rounded-md border border-foreground/50 bg-foreground/10" />
        </div>,
        document.body,
      )}
      <TileEditor open={openField} meta={meta} onClose={closeField} />
    </div>
  );
}

function TileMotion(props: Parameters<typeof useTileMotion>[0]) {
  useTileMotion(props);
  return null;
}

/**
 * The rows, for a screen reader only. Each one owns its tiles by their IDs:
 * the tiles themselves stand in one CSS grid, so a new number of columns moves
 * them and does not make them again.
 */
function GridRows({
  first,
  columns,
  ids,
}: {
  first: number;
  columns: number;
  ids: string[];
}) {
  const count = Math.ceil(ids.length / columns);
  return Array.from({ length: count }, (_, row) => (
    <div
      key={first + row}
      role="row"
      tabIndex={-1}
      aria-rowindex={first + row + 1}
      aria-owns={ids
        .slice(row * columns, (row + 1) * columns)
        .map((id) => `tile-${id}`)
        .join(" ")}
    />
  ));
}

function GridSkeleton({ grid }: { grid: ReturnType<typeof useGridLayout> }) {
  if (!grid) return null;
  const { layout, width } = grid;
  return (
    <div
      aria-hidden="true"
      className="grid gap-x-3 gap-y-3.5"
      style={{
        width,
        gridTemplateColumns: `repeat(${layout.columns}, minmax(0, 1fr))`,
      }}
    >
      {Array.from({ length: layout.columns * 2 }, (_, index) => (
        <div key={index} style={{ height: layout.row - 14 }}>
          <div className="aspect-[16/10] w-full animate-pulse rounded-lg bg-foreground/5 motion-reduce:animate-none" />
          <div className="mt-2.5 h-2.5 w-2/3 rounded-full bg-foreground/5" />
        </div>
      ))}
    </div>
  );
}
