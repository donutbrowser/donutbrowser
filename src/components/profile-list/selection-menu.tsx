import { Fragment } from "react";
import { useTranslation } from "react-i18next";
import { bulkActions } from "@/components/profile-list/bulk-actions";
import type { ProfileList } from "@/components/profile-list/use-profile-list";
import {
  ContextMenuContent,
  ContextMenuItem,
  ContextMenuLabel,
  ContextMenuSeparator,
} from "@/components/ui/context-menu";
import { ProBadge } from "@/components/ui/pro-badge";
import { cn } from "@/lib/utils";

/** The right-click menu of a selected tile: it acts on the whole selection. */
export function SelectionMenuContent({ list }: { list: ProfileList }) {
  const { t } = useTranslation();
  return (
    <ContextMenuContent data-slot="profile-selection-menu" className="min-w-52">
      <ContextMenuLabel>
        {t("dataTableActionBar.selected", {
          count: list.props.selectedProfiles.length,
        })}
      </ContextMenuLabel>
      {bulkActions(list).map(
        ({ id, Icon, label, count, disabled, needsPro, destructive, run }) => (
          <Fragment key={id}>
            {destructive && <ContextMenuSeparator />}
            <ContextMenuItem
              data-bulk-action={id}
              variant={destructive ? "destructive" : undefined}
              disabled={disabled}
              onSelect={run}
            >
              <Icon className={cn(count !== undefined && "fill-current")} />
              {label}
              {needsPro && <ProBadge />}
            </ContextMenuItem>
          </Fragment>
        ),
      )}
    </ContextMenuContent>
  );
}
