import * as React from "react";
import { useTranslation } from "react-i18next";
import {
  NoteEditorPopover,
  saveProfileNote,
} from "@/components/profile-note/note-editor";
import { NoteMark } from "@/components/profile-note/note-style";
import { NoteBody, NoteSummary } from "@/components/profile-note/note-view";
import {
  CellLabel,
  EmptyCellValue,
} from "@/components/profile-table/cell-parts";
import { FOCUS_RING } from "@/components/ui/focus-ring";
import { PopoverTrigger } from "@/components/ui/popover";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";
import { translateBackendError } from "@/lib/backend-errors";
import {
  isEmptyNoteValue,
  type ProfileNoteValue,
  profileNoteValue,
  sameNoteValue,
} from "@/lib/note-format";
import { showErrorToast } from "@/lib/toast-utils";
import { cn } from "@/lib/utils";
import type { BrowserProfile } from "@/types";

export type NoteOverrides = Record<string, ProfileNoteValue>;

/**
 * The note of a profile, and its save. A saved note shows at once: it stays an
 * override until the profile list carries it.
 */
export function useNoteSaving(
  profile: BrowserProfile,
  noteOverrides: NoteOverrides,
  setNoteOverrides: React.Dispatch<React.SetStateAction<NoteOverrides>>,
) {
  const { t } = useTranslation();
  const stored = profileNoteValue(profile);
  const override = noteOverrides[profile.id];
  const note = override ?? stored;

  React.useEffect(() => {
    if (override && sameNoteValue(override, stored)) {
      setNoteOverrides((prev) => {
        const { [profile.id]: _, ...rest } = prev;
        return rest;
      });
    }
  }, [override, stored, profile.id, setNoteOverrides]);

  const save = (next: ProfileNoteValue) => {
    const before = noteOverrides[profile.id];
    setNoteOverrides((prev) => ({ ...prev, [profile.id]: next }));
    saveProfileNote(profile.id, next).catch((error: unknown) => {
      setNoteOverrides((prev) => {
        const { [profile.id]: _, ...rest } = prev;
        return before ? { ...rest, [profile.id]: before } : rest;
      });
      showErrorToast(translateBackendError(t, error));
    });
  };

  return { note, save };
}

/**
 * The Note column: the icon in its color and the first line, the whole note
 * on hover or focus, and the editor in place on a click.
 */
export const NoteCell = React.memo<{
  profile: BrowserProfile;
  isDisabled: boolean;
  noteOverrides: NoteOverrides;
  openNoteEditorFor: string | null;
  setOpenNoteEditorFor: React.Dispatch<React.SetStateAction<string | null>>;
  setNoteOverrides: React.Dispatch<React.SetStateAction<NoteOverrides>>;
}>(
  ({
    profile,
    isDisabled,
    noteOverrides,
    openNoteEditorFor,
    setOpenNoteEditorFor,
    setNoteOverrides,
  }) => {
    const { t } = useTranslation();
    const { note, save } = useNoteSaving(
      profile,
      noteOverrides,
      setNoteOverrides,
    );
    const open = openNoteEditorFor === profile.id;
    const empty = isEmptyNoteValue(note);
    const label = t("profileTable.aria.note", { name: profile.name });

    return (
      <div className="min-h-6 w-full">
        <NoteEditorPopover
          note={note}
          label={label}
          open={open}
          onOpenChange={(next) => {
            if (next && isDisabled) return;
            setOpenNoteEditorFor(next ? profile.id : null);
          }}
          onSave={save}
        >
          <Tooltip>
            <TooltipTrigger asChild>
              <PopoverTrigger asChild>
                <button
                  type="button"
                  aria-disabled={isDisabled || undefined}
                  data-slot="note-cell"
                  className={cn(
                    "group/cell flex min-h-6 w-full min-w-0 items-center gap-1.5 rounded-md border-none bg-transparent px-2 py-1 text-left transition-colors duration-100",
                    FOCUS_RING,
                    isDisabled
                      ? "cursor-not-allowed opacity-60"
                      : "cursor-pointer hover:bg-foreground/8",
                  )}
                >
                  <CellLabel text={label} />
                  {empty ? (
                    <EmptyCellValue
                      hint={isDisabled ? null : t("profiles.note.placeholder")}
                      label={t("profiles.note.empty")}
                    />
                  ) : (
                    <>
                      <NoteMark icon={note.icon} color={note.color} />
                      <span className="min-w-0 flex-1 truncate text-sm">
                        <NoteSummary text={note.text} />
                      </span>
                    </>
                  )}
                </button>
              </PopoverTrigger>
            </TooltipTrigger>
            {note.text && !open && (
              <TooltipContent className="max-w-[320px]">
                <NoteBody text={note.text} links className="text-xs" />
              </TooltipContent>
            )}
          </Tooltip>
        </NoteEditorPopover>
      </div>
    );
  },
);

NoteCell.displayName = "NoteCell";
