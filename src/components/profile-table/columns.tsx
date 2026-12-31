import type { RowData, TableFeatures } from "@tanstack/react-table";
import type { LegacyColumnDef as ColumnDef } from "@tanstack/react-table/legacy";
import type { TFunction } from "i18next";
import { LuArrowDown, LuArrowUp, LuArrowUpDown, LuInfo } from "react-icons/lu";
import { SystemText } from "@/components/agent-work/profile-facts";
import {
  hasLocalWindow,
  profileSystem,
  showRowWindow,
} from "@/components/profile-list/row-runtime";
import type { ProfileListMeta } from "@/components/profile-list/types";
import { AgentCell } from "@/components/profile-table/agent-cell";
import { PickMark } from "@/components/profile-table/cell-parts";
import { BotCell } from "@/components/profile-table/cells/bot-cell";
import { NonHoverableTooltip } from "@/components/profile-table/cells/cell-tooltips";
import { DnsCell } from "@/components/profile-table/cells/dns-cell";
import { ExtCell } from "@/components/profile-table/cells/extension-cell";
import { ProfileIdCell } from "@/components/profile-table/cells/id-cell";
import { LaunchCell } from "@/components/profile-table/cells/launch-cell";
import { LaunchedCell } from "@/components/profile-table/cells/launched-cell";
import { NameCell } from "@/components/profile-table/cells/name-cell";
import { RouteCell } from "@/components/profile-table/cells/route-cell";
import { StatusCell } from "@/components/profile-table/cells/status-cell";
import { SyncCell } from "@/components/profile-table/cells/sync-cell";
import { TagsCell } from "@/components/profile-table/cells/tags-cell";
import { NoteCell } from "@/components/profile-table/note-cell";
import { SELECT_COLUMN_WIDTH } from "@/components/profile-table/use-column-fit";
import { WindowEye } from "@/components/profile-table/window-eye";
import {
  TableRowCheckbox,
  TableSelectHeader,
} from "@/components/table-controls";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import {
  getBrowserDisplayName,
  getOSDisplayName,
  getOSIcon,
  getProfileIcon,
  isCrossOsProfile,
} from "@/lib/browser-utils";
import { tipAnchor } from "@/lib/coach-mark";
import type { BrowserProfile } from "@/types";

declare module "@tanstack/table-core" {
  interface ColumnMeta<
    TFeatures extends TableFeatures,
    TData extends RowData,
    TValue,
  > {
    // Emit no width for this column so table-fixed hands it all remaining
    // space. Checking columnDef.size alone can't express this: TanStack
    // resolves an unspecified size to its 150px default.
    flexWidth?: boolean;
  }
}

/** What the table adds for its cells to what the list gives. */
export interface ProfileTableMeta extends ProfileListMeta {
  /** Narrow container: the bot column shows its state mark without the label. */
  cookieBotCompact: boolean;
}

/** The columns of the profile table, with their headers and cells. */
export function profileColumns(t: TFunction): ColumnDef<BrowserProfile>[] {
  return [
    {
      id: "select",
      header: ({ table }) => <TableSelectHeader table={table} />,
      cell: ({ row, table }) => {
        const meta = table.options.meta as ProfileTableMeta;
        const profile = row.original;
        if (hasLocalWindow(profile, meta)) {
          return (
            <TableRowCheckbox
              table={table}
              row={row}
              icon={
                <NonHoverableTooltip
                  content={<p>{t("profileTable.menu.showWindow")}</p>}
                >
                  <WindowEye
                    label={t("commandPalette.actions.showWindow", {
                      name: profile.name,
                    })}
                    onShow={() => {
                      showRowWindow(profile, meta);
                    }}
                  />
                </NonHoverableTooltip>
              }
            />
          );
        }
        const crossOs = isCrossOsProfile(profile);
        const os = crossOs
          ? profile.host_os || profile.wayfern_config?.os || ""
          : (profileSystem(profile) ?? "");
        const marked = profile.password_protected || profile.ephemeral;
        // The same browser logo in each row says nothing: the slot shows
        // the system, unless its own column does.
        const Icon =
          marked && !crossOs
            ? getProfileIcon(profile)
            : os && (crossOs || !table.getColumn("system")?.getIsVisible())
              ? getOSIcon(os)
              : null;
        const message = crossOs
          ? t("crossOs.viewOnly", { os: getOSDisplayName(os) })
          : marked
            ? getBrowserDisplayName(profile.browser)
            : getOSDisplayName(os);
        return (
          <TableRowCheckbox
            table={table}
            row={row}
            icon={
              Icon ? (
                <NonHoverableTooltip content={<p>{message}</p>}>
                  <span className="flex">
                    <Icon className="size-4" aria-hidden="true" />
                  </span>
                </NonHoverableTooltip>
              ) : (
                // Holds the place, so every check box is in one line.
                <span />
              )
            }
          />
        );
      },
      enableSorting: false,
      enableHiding: false,
      enableResizing: false,
      size: SELECT_COLUMN_WIDTH,
    },
    {
      id: "actions",
      size: 44,
      cell: ({ row, table }) => (
        <LaunchCell
          profile={row.original}
          meta={table.options.meta as ProfileTableMeta}
        />
      ),
    },
    {
      // Hidden, sort-only column so profiles can be sorted by creation date
      // without showing a Created column in the table. Kept
      // hidden via columnVisibility; sorting still works on hidden columns.
      id: "created_at",
      accessorFn: (row) => row.created_at ?? 0,
      enableSorting: true,
      enableHiding: true,
      sortFn: "basic",
      header: () => null,
      cell: () => null,
    },
    {
      accessorKey: "name",
      // The only column without a fixed width: table-fixed hands it all
      // remaining space as the window grows or shrinks.
      meta: { flexWidth: true },
      // The Name header doubles as the sort control: clicking opens a menu to
      // sort by name (A–Z / Z–A) or by creation date (newest / oldest), so
      // creation-date sorting needs no visible column.
      header: ({ table }) => {
        const meta = table.options.meta as ProfileTableMeta;
        const sort = table.options.state?.sorting?.[0];
        const isActive = (id: string, desc: boolean) =>
          sort?.id === id && !!sort.desc === desc;
        return (
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <Button
                variant="subtle"
                className="-ml-1.5 h-6 justify-start gap-1 rounded-md px-1.5 text-left text-xs font-medium"
              >
                {meta.t("common.labels.name")}
                {isActive("name", false) ? (
                  <LuArrowUp className="size-3" />
                ) : isActive("name", true) ? (
                  <LuArrowDown className="size-3" />
                ) : (
                  <LuArrowUpDown className="size-3 opacity-60" />
                )}
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="start">
              <DropdownMenuItem
                onClick={() => table.setSorting([{ id: "name", desc: false }])}
              >
                <PickMark on={isActive("name", false)} />
                {meta.t("profiles.sort.nameAsc")}
              </DropdownMenuItem>
              <DropdownMenuItem
                onClick={() => table.setSorting([{ id: "name", desc: true }])}
              >
                <PickMark on={isActive("name", true)} />
                {meta.t("profiles.sort.nameDesc")}
              </DropdownMenuItem>
              <DropdownMenuItem
                onClick={() =>
                  table.setSorting([{ id: "created_at", desc: true }])
                }
              >
                <PickMark on={isActive("created_at", true)} />
                {meta.t("profiles.sort.newest")}
              </DropdownMenuItem>
              <DropdownMenuItem
                onClick={() =>
                  table.setSorting([{ id: "created_at", desc: false }])
                }
              >
                <PickMark on={isActive("created_at", false)} />
                {meta.t("profiles.sort.oldest")}
              </DropdownMenuItem>
            </DropdownMenuContent>
          </DropdownMenu>
        );
      },
      enableSorting: true,
      sortFn: "alphanumeric",
      cell: ({ row, table }) => (
        <NameCell
          profile={row.original}
          meta={table.options.meta as ProfileTableMeta}
        />
      ),
    },
    {
      id: "launched",
      size: 92,
      header: ({ table }) => {
        const meta = table.options.meta as ProfileTableMeta;
        return meta.t("profileInfo.fields.lastLaunched");
      },
      cell: ({ row }) => <LaunchedCell profile={row.original} />,
    },
    {
      id: "profileId",
      size: 100,
      enableSorting: false,
      header: ({ table }) => {
        const meta = table.options.meta as ProfileTableMeta;
        return meta.t("profiles.table.profileId");
      },
      cell: ({ row, table }) => {
        const meta = table.options.meta as ProfileTableMeta;
        return <ProfileIdCell profile={row.original} meta={meta} />;
      },
    },
    {
      id: "state",
      size: 100,
      header: ({ table }) => {
        const meta = table.options.meta as ProfileTableMeta;
        return meta.t("profileStatuses.column");
      },
      cell: ({ row, table }) => {
        const meta = table.options.meta as ProfileTableMeta;
        return <StatusCell profile={row.original} meta={meta} />;
      },
    },
    {
      id: "tags",
      size: 100,
      header: ({ table }) => {
        const meta = table.options.meta as ProfileTableMeta;
        return meta.t("profileTable.tagsHeader");
      },
      cell: ({ row, table }) => {
        const meta = table.options.meta as ProfileTableMeta;
        const profile = row.original;
        const isDisabled =
          isCrossOsProfile(profile) || !meta.rights.may("edit", profile);

        return (
          <TagsCell
            profile={profile}
            isDisabled={isDisabled}
            tagsOverrides={meta.tagsOverrides ?? {}}
            allTags={meta.allTags ?? []}
            setAllTags={meta.setAllTags}
            openTagsEditorFor={meta.openTagsEditorFor ?? null}
            setOpenTagsEditorFor={meta.setOpenTagsEditorFor}
            setTagsOverrides={meta.setTagsOverrides}
          />
        );
      },
    },
    {
      id: "note",
      size: 80,
      header: ({ table }) => {
        const meta = table.options.meta as ProfileTableMeta;
        return meta.t("profileTable.noteHeader");
      },
      cell: ({ row, table }) => {
        const meta = table.options.meta as ProfileTableMeta;
        const profile = row.original;
        const isDisabled =
          isCrossOsProfile(profile) || !meta.rights.may("edit", profile);

        return (
          <NoteCell
            profile={profile}
            isDisabled={isDisabled}
            noteOverrides={meta.noteOverrides ?? {}}
            openNoteEditorFor={meta.openNoteEditorFor ?? null}
            setOpenNoteEditorFor={meta.setOpenNoteEditorFor}
            setNoteOverrides={meta.setNoteOverrides}
          />
        );
      },
    },
    {
      id: "proxy",
      size: 110,
      header: ({ table }) => {
        const meta = table.options.meta as ProfileTableMeta;
        return meta.t("profiles.table.proxy");
      },
      cell: ({ row, table }) => (
        <RouteCell
          profile={row.original}
          meta={table.options.meta as ProfileTableMeta}
        />
      ),
    },
    {
      id: "system",
      size: 100,
      header: ({ table }) => {
        const meta = table.options.meta as ProfileTableMeta;
        return meta.t("profiles.table.system");
      },
      cell: ({ row }) => <SystemText os={profileSystem(row.original)} />,
    },
    {
      id: "ext",
      size: 95,
      header: ({ table }) => {
        const meta = table.options.meta as ProfileTableMeta;
        return meta.t("profiles.table.ext");
      },
      cell: ({ row, table }) => {
        const meta = table.options.meta as ProfileTableMeta;
        const profile = row.original;
        return <ExtCell profile={profile} meta={meta} />;
      },
    },
    {
      id: "dns",
      size: 95,
      header: ({ table }) => {
        const meta = table.options.meta as ProfileTableMeta;
        return meta.t("profiles.table.dns");
      },
      cell: ({ row, table }) => {
        const meta = table.options.meta as ProfileTableMeta;
        const profile = row.original;
        return <DnsCell profile={profile} meta={meta} />;
      },
    },
    {
      id: "bot",
      size: 84,
      header: ({ table }) => {
        const meta = table.options.meta as ProfileTableMeta;
        if (meta.cookieBotCompact) return null;
        return meta.t("profiles.table.bot");
      },
      cell: ({ row, table }) => {
        const meta = table.options.meta as ProfileTableMeta;
        return <BotCell profile={row.original} meta={meta} />;
      },
    },
    {
      id: "agent",
      size: 150,
      enableSorting: false,
      header: ({ table }) => {
        const meta = table.options.meta as ProfileTableMeta;
        return meta.t("profileTable.agent.header");
      },
      cell: ({ row, table }) => {
        const meta = table.options.meta as ProfileTableMeta;
        const profile = row.original;
        if (
          !meta.agentActivity ||
          profile.browser !== "wayfern" ||
          isCrossOsProfile(profile)
        ) {
          return null;
        }
        return (
          <AgentCell
            profile={profile}
            store={meta.agentActivity}
            onOpen={meta.onAgentOpen}
            onAsk={meta.onAgentAsk}
          />
        );
      },
    },
    {
      id: "sync",
      header: "",
      size: 28,
      cell: ({ row, table }) => (
        <SyncCell
          profile={row.original}
          meta={table.options.meta as ProfileTableMeta}
        />
      ),
    },
    {
      id: "settings",
      size: 32,
      cell: ({ row, table }) => {
        const meta = table.options.meta as ProfileTableMeta;
        const profile = row.original;

        return (
          <div className="flex h-9 w-full items-center justify-end">
            <Button
              variant="subtle"
              className="size-7 rounded-md p-0"
              data-slot="profile-inspect-trigger"
              data-profile-id={profile.id}
              {...tipAnchor("row-inspect")}
              disabled={!meta.isClient}
              onClick={(event) =>
                meta.openDetails(
                  profile,
                  event.detail === 0 ? "keyboard" : "pointer",
                )
              }
            >
              <span className="sr-only">
                {meta.t("profileTable.aria.details", { name: profile.name })}
              </span>
              <LuInfo className="size-4" />
            </Button>
          </div>
        );
      },
    },
  ];
}
