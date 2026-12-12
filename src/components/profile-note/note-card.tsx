import * as React from "react";
import { useTranslation } from "react-i18next";
import {
  NoteEditorPopover,
  saveProfileNote,
} from "@/components/profile-note/note-editor";
import { NoteMark } from "@/components/profile-note/note-style";
import { NoteBody } from "@/components/profile-note/note-view";
import { PopoverTrigger } from "@/components/ui/popover";
import { translateBackendError } from "@/lib/backend-errors";
import {
  isEmptyNoteValue,
  type ProfileNoteValue,
  profileNoteValue,
  sameNoteValue,
} from "@/lib/note-format";
import { showErrorToast } from "@/lib/toast-utils";
import type { BrowserProfile } from "@/types";

/** The note in Profile info, with the same editor as the profile list. */
export function ProfileNoteCard({
  profile,
  disabled,
}: {
  profile: BrowserProfile;
  disabled: boolean;
}) {
  const { t } = useTranslation();
  const [open, setOpen] = React.useState(false);
  const [saved, setSaved] = React.useState<ProfileNoteValue | null>(null);
  const stored = profileNoteValue(profile);
  const note = saved ?? stored;

  React.useEffect(() => {
    if (saved && sameNoteValue(saved, stored)) setSaved(null);
  }, [saved, stored]);

  const label = t("profileInfo.fields.note");
  return (
    <NoteEditorPopover
      note={note}
      label={label}
      open={open}
      onOpenChange={(next) => setOpen(next && !disabled)}
      onSave={(next) => {
        setSaved(next);
        saveProfileNote(profile.id, next).catch((error: unknown) => {
          setSaved(null);
          showErrorToast(translateBackendError(t, error));
        });
      }}
    >
      <PopoverTrigger asChild>
        <button
          type="button"
          disabled={disabled}
          data-slot="profile-edit-note"
          className="min-w-0 rounded-lg bg-foreground/5 px-3 py-2.5 text-left transition-colors hover:bg-foreground/8 focus-visible:outline-2 focus-visible:outline-ring disabled:opacity-50"
        >
          <span className="block text-xs text-muted-foreground">{label}</span>
          {isEmptyNoteValue(note) ? (
            <span className="mt-0.5 block text-sm">
              {t("profileInfo.values.none")}
            </span>
          ) : (
            <span className="mt-0.5 flex min-w-0 items-start gap-1.5">
              {(note.icon || note.color) && (
                <span className="flex h-5 items-center">
                  <NoteMark icon={note.icon} color={note.color} />
                </span>
              )}
              <span className="line-clamp-6 min-w-0">
                <NoteBody text={note.text} />
              </span>
            </span>
          )}
        </button>
      </PopoverTrigger>
    </NoteEditorPopover>
  );
}
