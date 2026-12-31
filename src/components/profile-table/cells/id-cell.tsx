import type { ProfileListMeta } from "@/components/profile-list/types";
import { CopyToClipboard } from "@/components/ui/copy-to-clipboard";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";
import type { BrowserProfile } from "@/types";

/**
 * The first eight characters of the profile's UUID: the whole first group of a
 * v4, which is also the prefix `id:` searches on, so what the row shows can be
 * pasted straight back into the search box. The clipboard gets the FULL id:
 * the only thing it is for is the REST and MCP APIs, which take nothing less.
 */
export function ProfileIdCell({
  profile,
  meta,
}: {
  profile: BrowserProfile;
  meta: ProfileListMeta;
}) {
  return (
    <div className="flex h-7 w-full items-center gap-1">
      <Tooltip>
        <TooltipTrigger asChild>
          <span className="flex-1 truncate font-mono text-[11px] text-muted-foreground select-text">
            {profile.id.slice(0, 8)}
          </span>
        </TooltipTrigger>
        <TooltipContent className="font-mono text-[11px]">
          {profile.id}
        </TooltipContent>
      </Tooltip>
      <CopyToClipboard
        text={profile.id}
        variant="subtle"
        className="row-reveal size-6 rounded-md"
        successMessage={meta.t("toasts.success.copied")}
      />
    </div>
  );
}
