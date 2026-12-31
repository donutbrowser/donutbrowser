import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import * as React from "react";
import type { NoteOverrides } from "@/components/profile-table/note-cell";

/** Tags and notes edited in place: what the person typed shows at once. */
export function useCellEditing() {
  const [tagsOverrides, setTagsOverrides] = React.useState<
    Record<string, string[]>
  >({});
  const [allTags, setAllTags] = React.useState<string[]>([]);
  const [openTagsEditorFor, setOpenTagsEditorFor] = React.useState<
    string | null
  >(null);
  const [noteOverrides, setNoteOverrides] = React.useState<NoteOverrides>({});
  const [openNoteEditorFor, setOpenNoteEditorFor] = React.useState<
    string | null
  >(null);

  const loadAllTags = React.useCallback(async () => {
    try {
      const tags = await invoke<string[]>("get_all_tags");
      setAllTags(tags);
    } catch (error) {
      console.error("Failed to load tags:", error);
    }
  }, []);

  // Keep stored proxies up-to-date by listening for changes emitted elsewhere in the app
  React.useEffect(() => {
    let unlisten: (() => void) | undefined;
    void (async () => {
      try {
        unlisten = await listen("stored-proxies-changed", () => {
          // Also refresh tags on profile updates
          void loadAllTags();
        });
      } catch (_err) {
        // Best-effort only
      }
    })();
    return () => {
      if (unlisten) unlisten();
    };
  }, [loadAllTags]);

  React.useEffect(() => {
    void loadAllTags();
  }, [loadAllTags]);

  return React.useMemo(
    () => ({
      tagsOverrides,
      setTagsOverrides,
      allTags,
      setAllTags,
      openTagsEditorFor,
      setOpenTagsEditorFor,
      noteOverrides,
      setNoteOverrides,
      openNoteEditorFor,
      setOpenNoteEditorFor,
    }),
    [
      tagsOverrides,
      allTags,
      openTagsEditorFor,
      noteOverrides,
      openNoteEditorFor,
    ],
  );
}
