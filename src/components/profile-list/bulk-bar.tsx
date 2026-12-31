import { Fragment } from "react";
import { useTranslation } from "react-i18next";
import { LuChevronDown } from "react-icons/lu";
import {
  ACTION_BAR_BUTTON_CLASS,
  DataTableActionBar,
  DataTableActionBarAction,
  DataTableActionBarSelection,
} from "@/components/data-table-action-bar";
import { bulkActions } from "@/components/profile-list/bulk-actions";
import type { ProfileList } from "@/components/profile-list/use-profile-list";
import type { ProfileRows } from "@/components/profile-list/use-profile-rows";
import { AgentTaskMenu } from "@/components/profile-table/agent-task-menu";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { ProBadge } from "@/components/ui/pro-badge";
import { cn } from "@/lib/utils";

/** What can be done with the selected profiles, at the lower edge. */
export function BulkBar({
  list,
  rows,
}: {
  list: ProfileList;
  rows: ProfileRows;
}) {
  const { t } = useTranslation();
  const { props } = list;
  const { table } = rows;
  const actions = bulkActions(list);
  return (
    <DataTableActionBar table={table}>
      <DataTableActionBarSelection table={table} />
      {props.onRunAgentTask && (
        <AgentTaskMenu
          profileIds={props.selectedProfiles}
          onNewTask={props.onRunAgentTask}
          onOpen={props.onOpenAgentSource}
        />
      )}
      {actions
        .filter((action) => !action.more)
        .map(({ id, Icon, label, tooltip, count, disabled, needsPro, run }) => (
          <span key={id} className="relative inline-flex">
            <DataTableActionBarAction
              data-bulk-action={id}
              data-count={count}
              tooltip={tooltip ?? label}
              label={label}
              onClick={disabled ? undefined : run}
              disabled={disabled}
            >
              <Icon className={cn(count !== undefined && "fill-current")} />
            </DataTableActionBarAction>
            {needsPro && (
              <ProBadge className="pointer-events-none absolute -top-2 -right-2" />
            )}
          </span>
        ))}
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <Button
            variant="subtle"
            size="sm"
            className={cn("h-7 rounded-lg text-xs", ACTION_BAR_BUTTON_CLASS)}
          >
            {t("tables.moreActions")}
            <LuChevronDown className="size-3.5" />
          </Button>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end">
          {actions
            .filter((action) => action.more)
            .map(
              ({ id, Icon, label, disabled, needsPro, destructive, run }) => (
                <Fragment key={id}>
                  {destructive && <DropdownMenuSeparator />}
                  <DropdownMenuItem
                    data-bulk-action={id}
                    variant={destructive ? "destructive" : undefined}
                    disabled={disabled}
                    onSelect={run}
                  >
                    <Icon />
                    {label}
                    {needsPro && <ProBadge />}
                  </DropdownMenuItem>
                </Fragment>
              ),
            )}
        </DropdownMenuContent>
      </DropdownMenu>
    </DataTableActionBar>
  );
}
