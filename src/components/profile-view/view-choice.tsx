import { useTranslation } from "react-i18next";
import { ViewPreview } from "@/components/profile-view/view-preview";
import {
  ChoiceCard,
  ChoiceCheck,
  ChoiceGroup,
} from "@/components/settings/settings-primitives";
import type { ProfilesView } from "@/hooks/use-profiles-view";

const VIEWS: ProfilesView[] = ["grid", "table"];

/** Grid or table, each shown in motion on its own card. */
export function ViewChoice({
  value,
  onChange,
  describe = true,
}: {
  value: ProfilesView;
  onChange: (view: ProfilesView) => void;
  /** One line under each name. The settings show the names only. */
  describe?: boolean;
}) {
  const { t } = useTranslation();
  return (
    <ChoiceGroup
      value={value}
      onValueChange={(view) => onChange(view as ProfilesView)}
      label={t("profileGrid.view.label")}
      slot="profile-view-choice"
      className="grid grid-cols-2 gap-2"
    >
      {VIEWS.map((view) => (
        <ChoiceCard
          key={view}
          value={view}
          slot="profile-view-option"
          className="flex min-w-0 flex-col gap-2 bg-foreground/5 p-2 pb-3 hover:bg-foreground/8"
          check={false}
        >
          <ViewPreview view={view} />
          <span className="flex min-w-0 flex-col gap-0.5 px-1">
            <span className="flex items-center justify-between gap-2 text-sm font-medium">
              {t(`profileGrid.view.${view}`)}
              {view === value && <ChoiceCheck />}
            </span>
            {describe && (
              <span className="text-xs text-pretty text-muted-foreground [@media(max-height:540px)]:hidden">
                {t(`profileGrid.offer.${view}`)}
              </span>
            )}
          </span>
        </ChoiceCard>
      ))}
    </ChoiceGroup>
  );
}
