import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import type { UnreadableProfile } from "@/lib/profile-list-store";

const NAMES_SHOWN = 3;

/** Names the profiles that are on disk but not in the table, so none of them
 * looks deleted. */
export function UnreadableProfilesNotice({
  profiles,
  onShowFolder,
  onRetry,
}: {
  profiles: UnreadableProfile[];
  onShowFolder: () => void;
  onRetry: () => void;
}) {
  const { t, i18n } = useTranslation();
  const shown = profiles
    .slice(0, NAMES_SHOWN)
    .map((profile) => profile.name ?? profile.folder.slice(0, 8));
  if (profiles.length > NAMES_SHOWN) {
    shown.push(`+${profiles.length - NAMES_SHOWN}`);
  }
  const names = new Intl.ListFormat(i18n.language, {
    type: "unit",
    style: "short",
  }).format(shown);

  return (
    <div
      className="mb-2 flex flex-wrap items-center gap-x-3 gap-y-1 rounded-md bg-warning/10 px-3 py-2 text-xs text-foreground"
      data-testid="unreadable-profiles-notice"
      role="status"
    >
      <p className="min-w-0 flex-1 basis-64 text-pretty">
        {t("profiles.unreadable.notice", { names })}
        {profiles.some((profile) => profile.reason === "denied") &&
          ` ${t("profiles.unreadable.denied")}`}
      </p>
      <div className="flex gap-1">
        <Button size="sm" variant="subtle" onClick={onShowFolder}>
          {t("profiles.unreadable.showFolder")}
        </Button>
        <Button size="sm" variant="subtle" onClick={onRetry}>
          {t("common.buttons.retry")}
        </Button>
      </div>
    </div>
  );
}
