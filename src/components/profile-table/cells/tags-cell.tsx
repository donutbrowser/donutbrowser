import { invoke } from "@tauri-apps/api/core";
import * as React from "react";
import { useTranslation } from "react-i18next";
import MultipleSelector, { type Option } from "@/components/multiple-selector";
import {
  CellLabel,
  EmptyCellValue,
} from "@/components/profile-table/cell-parts";
import { Badge } from "@/components/ui/badge";
import { FOCUS_RING } from "@/components/ui/focus-ring";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";
import { translateBackendError } from "@/lib/backend-errors";
import { fontTextWidth } from "@/lib/text-width";
import { showErrorToast } from "@/lib/toast-utils";
import { cn } from "@/lib/utils";
import type { BrowserProfile } from "@/types";

/** The width and font of the last tags cell measured: every row has the same. */
let lastTagsRoom: { available: number; font: string } | null = null;

/** How many tags fit whole in the room, with a "+N" badge for the rest. */
function fitTags(
  tags: string[],
  room: { available: number; font: string },
): number {
  const padding = 16;
  const gap = 4;
  let used = 0;
  let count = 0;
  for (let i = 0; i < tags.length; i++) {
    const width = fontTextWidth(room.font, tags[i]) + padding;
    const remaining = tags.length - (i + 1);
    const extra =
      remaining > 0 ? fontTextWidth(room.font, `+${remaining}`) + padding : 0;
    const nextUsed =
      used + (used > 0 ? gap : 0) + width + (remaining > 0 ? gap + extra : 0);
    if (nextUsed > room.available) break;
    used += (used > 0 ? gap : 0) + width;
    count = i + 1;
  }
  return count;
}

/** The tags of a profile while they are edited: each change saves at once. */
export function TagsEditor({
  profile,
  tags: effectiveTags,
  allTags,
  setAllTags,
  setTagsOverrides,
  onClose,
}: {
  profile: BrowserProfile;
  tags: string[];
  allTags: string[];
  setAllTags: React.Dispatch<React.SetStateAction<string[]>>;
  setTagsOverrides: React.Dispatch<
    React.SetStateAction<Record<string, string[]>>
  >;
  onClose: () => void;
}) {
  const { t: translate } = useTranslation();
  const [isFocused, setIsFocused] = React.useState(false);
  const valueOptions: Option[] = React.useMemo(
    () => effectiveTags.map((t) => ({ value: t, label: t })),
    [effectiveTags],
  );
  const allOptions: Option[] = React.useMemo(
    () => allTags.map((t) => ({ value: t, label: t })),
    [allTags],
  );

  const onTagsChange = React.useCallback(
    async (newTagsRaw: string[]) => {
      // Dedupe tags
      const seen = new Set<string>();
      const newTags: string[] = [];
      for (const t of newTagsRaw) {
        if (!seen.has(t)) {
          seen.add(t);
          newTags.push(t);
        }
      }
      const before = effectiveTags;
      setTagsOverrides((prev) => ({ ...prev, [profile.id]: newTags }));
      try {
        await invoke<BrowserProfile>("update_profile_tags", {
          profileId: profile.id,
          tags: newTags,
        });
        setAllTags((prev) => {
          const next = new Set(prev);
          for (const t of newTags) next.add(t);
          return Array.from(next).sort();
        });
      } catch (error) {
        setTagsOverrides((prev) => ({ ...prev, [profile.id]: before }));
        showErrorToast(translateBackendError(translate as never, error));
      }
    },
    [profile.id, effectiveTags, setTagsOverrides, setAllTags, translate],
  );

  const handleChange = React.useCallback(
    async (opts: Option[]) => {
      const newTagsRaw = opts.map((o) => o.value);
      await onTagsChange(newTagsRaw);
    },
    [onTagsChange],
  );

  return (
    <MultipleSelector
      value={valueOptions}
      options={allOptions}
      onChange={(opts) => void handleChange(opts)}
      creatable
      selectFirstItem={false}
      placeholder={
        effectiveTags.length === 0
          ? translate("profileTable.addTagsPlaceholder")
          : ""
      }
      className={cn(
        "border-0! bg-transparent focus-within:ring-0! focus-within:ring-offset-0!",
        "[&_div:first-child]:border-0! [&_div:first-child]:ring-0! [&_div:first-child]:focus-within:ring-0!",
        "[&_div:first-child]:min-h-6! [&_div:first-child]:px-2! [&_div:first-child]:py-1!",
        "[&_div:first-child>div]:h-6! [&_div:first-child>div]:items-center",
        "[&_input]:mt-0! [&_input]:ml-0! [&_input]:px-0!",
        !isFocused && "[&_div:first-child>div]:justify-center",
      )}
      badgeClassName="shrink-0"
      inputProps={{
        className: "!py-0 text-sm caret-current !ml-0 !mt-0 !px-0",
        onKeyDown: (e) => {
          if (e.key === "Escape") onClose();
        },
        onFocus: () => {
          setIsFocused(true);
        },
        onBlur: () => {
          setIsFocused(false);
        },
      }}
    />
  );
}

export const TagsCell = React.memo<{
  profile: BrowserProfile;
  isDisabled: boolean;
  tagsOverrides: Record<string, string[]>;
  allTags: string[];
  setAllTags: React.Dispatch<React.SetStateAction<string[]>>;
  openTagsEditorFor: string | null;
  setOpenTagsEditorFor: React.Dispatch<React.SetStateAction<string | null>>;
  setTagsOverrides: React.Dispatch<
    React.SetStateAction<Record<string, string[]>>
  >;
}>(
  ({
    profile,
    isDisabled,
    tagsOverrides,
    allTags,
    setAllTags,
    openTagsEditorFor,
    setOpenTagsEditorFor,
    setTagsOverrides,
  }) => {
    const { t: translate } = useTranslation();
    const effectiveTags: string[] = Object.hasOwn(tagsOverrides, profile.id)
      ? tagsOverrides[profile.id]
      : (profile.tags ?? []);

    const containerRef = React.useRef<HTMLDivElement | null>(null);
    const editorRef = React.useRef<HTMLDivElement | null>(null);
    // A row that mounts on a scroll takes the last measured room, so it
    // draws its tags once instead of all of them and then fewer.
    const [visibleCount, setVisibleCount] = React.useState<number>(() =>
      lastTagsRoom
        ? fitTags(effectiveTags, lastTagsRoom)
        : effectiveTags.length,
    );

    React.useLayoutEffect(() => {
      // Only measure when not editing this profile's tags
      if (openTagsEditorFor === profile.id) return;
      const container = containerRef.current;
      if (!container) return;
      // Called after layout, so reading the size and font forces none.
      const ro = new ResizeObserver(() => {
        const available = container.clientWidth;
        if (available <= 0) return;
        const style = window.getComputedStyle(container);
        lastTagsRoom = {
          available,
          font: `${style.fontWeight} ${style.fontSize} ${style.fontFamily}`,
        };
        setVisibleCount(fitTags(effectiveTags, lastTagsRoom));
      });
      ro.observe(container);
      return () => {
        ro.disconnect();
      };
    }, [effectiveTags, openTagsEditorFor, profile.id]);

    React.useEffect(() => {
      if (openTagsEditorFor !== profile.id) return;
      const handleClick = (e: MouseEvent) => {
        const target = e.target as Node | null;
        if (
          editorRef.current &&
          target &&
          !editorRef.current.contains(target)
        ) {
          setOpenTagsEditorFor(null);
        }
      };
      document.addEventListener("mousedown", handleClick);
      return () => {
        document.removeEventListener("mousedown", handleClick);
      };
    }, [openTagsEditorFor, profile.id, setOpenTagsEditorFor]);

    React.useEffect(() => {
      if (openTagsEditorFor === profile.id && editorRef.current) {
        // Focus the inner input of MultipleSelector on open
        const inputEl = editorRef.current.querySelector("input");
        if (inputEl) {
          inputEl.focus();
        }
      }
    }, [openTagsEditorFor, profile.id]);

    if (openTagsEditorFor !== profile.id) {
      const hiddenCount = Math.max(0, effectiveTags.length - visibleCount);
      const ButtonContent = (
        <button
          type="button"
          ref={containerRef as unknown as React.RefObject<HTMLButtonElement>}
          className={cn(
            "group/cell flex h-6 w-full cursor-pointer items-center gap-1 overflow-hidden rounded-md border-none bg-transparent px-2 py-1 transition-colors duration-100",
            FOCUS_RING,
            isDisabled
              ? "cursor-not-allowed opacity-60"
              : "cursor-pointer hover:bg-foreground/8",
          )}
          onClick={() => {
            if (!isDisabled) setOpenTagsEditorFor(profile.id);
          }}
        >
          <CellLabel
            text={translate("profileTable.aria.tags", { name: profile.name })}
          />
          {effectiveTags.slice(0, visibleCount).map((t) => (
            <Badge key={t} variant="soft" className="px-2 py-0 text-xs">
              {t}
            </Badge>
          ))}
          {effectiveTags.length === 0 && (
            <EmptyCellValue
              hint={
                isDisabled ? null : translate("profileTable.addTagsPlaceholder")
              }
              label={translate("profileTable.noTags")}
            />
          )}
          {hiddenCount > 0 && (
            <Badge
              variant="soft"
              className="px-1.5 py-0 text-xs text-muted-foreground"
            >
              +{hiddenCount}
            </Badge>
          )}
        </button>
      );

      return (
        <div className="h-6 w-full cursor-pointer">
          <Tooltip>
            <TooltipTrigger asChild>{ButtonContent}</TooltipTrigger>
            {hiddenCount > 0 && (
              <TooltipContent className="max-w-[320px]">
                <div className="flex flex-wrap gap-1">
                  {effectiveTags.map((t) => (
                    <Badge key={t} variant="soft" className="px-2 py-0 text-xs">
                      {t}
                    </Badge>
                  ))}
                </div>
              </TooltipContent>
            )}
          </Tooltip>
        </div>
      );
    }

    return (
      <div
        className={cn(
          "relative h-6 w-full",
          isDisabled && "pointer-events-none opacity-60",
        )}
      >
        <div
          ref={editorRef}
          className="absolute top-0 left-0 z-50 min-h-6 w-40 rounded-md bg-popover shadow-md"
        >
          <TagsEditor
            profile={profile}
            tags={effectiveTags}
            allTags={allTags}
            setAllTags={setAllTags}
            setTagsOverrides={setTagsOverrides}
            onClose={() => setOpenTagsEditorFor(null)}
          />
        </div>
      </div>
    );
  },
);

TagsCell.displayName = "TagsCell";
