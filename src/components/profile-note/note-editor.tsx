import { invoke } from "@tauri-apps/api/core";
import * as React from "react";
import { useTranslation } from "react-i18next";
import type { IconType } from "react-icons";
import { LuBold, LuItalic, LuLink, LuList, LuSmilePlus } from "react-icons/lu";
import {
  NoteColorPicker,
  NoteIconPicker,
  NoteMark,
} from "@/components/profile-note/note-style";
import { Button } from "@/components/ui/button";
import { FOCUS_RING } from "@/components/ui/focus-ring";
import { Popover, PopoverContent } from "@/components/ui/popover";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";
import {
  continueNoteList,
  insertNoteLink,
  type NoteSelection,
  type ProfileNoteValue,
  sameNoteValue,
  tidyNoteValue,
  toggleNoteList,
  toggleNoteMark,
} from "@/lib/note-format";
import { isMacOS } from "@/lib/platform";
import { cn } from "@/lib/utils";
import type { BrowserProfile } from "@/types";

/** The whole note in one edit: text, icon and color. */
export function saveProfileNote(profileId: string, note: ProfileNoteValue) {
  return invoke<BrowserProfile>("update_profile_note", {
    profileId,
    note: note.text.trim() || null,
    noteIcon: note.icon,
    noteColor: note.color,
  });
}

const MAX_TEXTAREA_PX = 240;

/** Whether the icon and color panel was open last; it opens the same way. */
let stylePanelOpen = false;

function ToolButton({
  icon: Icon,
  label,
  keys,
  onPress,
}: {
  icon: IconType;
  label: string;
  keys?: string;
  onPress: () => void;
}) {
  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <button
          type="button"
          aria-label={label}
          aria-keyshortcuts={keys}
          // Keeps the textarea's focus and selection for the edit.
          onMouseDown={(event) => event.preventDefault()}
          onClick={onPress}
          className={cn(
            "grid size-7 cursor-pointer place-items-center rounded-md text-muted-foreground transition-colors duration-100 hover:bg-foreground/8 hover:text-foreground",
            FOCUS_RING,
          )}
        >
          <Icon aria-hidden="true" className="size-3.5" />
        </button>
      </TooltipTrigger>
      <TooltipContent>{keys ? `${label} (${keys})` : label}</TooltipContent>
    </Tooltip>
  );
}

/**
 * A note's text with a small formatting toolbar, and its icon and color.
 * Enter saves, Shift+Enter starts a new line (a new item in a list), Mod+B
 * and Mod+I mark bold and italic.
 */
export function NoteEditor({
  value,
  onChange,
  onCommit,
  onCancel,
  label,
  textareaRef,
}: {
  value: ProfileNoteValue;
  onChange: (value: ProfileNoteValue) => void;
  onCommit: () => void;
  onCancel: () => void;
  label: string;
  textareaRef: React.RefObject<HTMLTextAreaElement | null>;
}) {
  const { t } = useTranslation();
  const [styleOpen, setStyleOpen] = React.useState(stylePanelOpen);
  const panelId = React.useId();
  const hintId = React.useId();
  const mac = isMacOS();
  const mod = (key: string) => (mac ? `Meta+${key}` : `Control+${key}`);

  /** Grows the textarea with its text, up to a limit. */
  const fit = React.useCallback(() => {
    const textarea = textareaRef.current;
    if (!textarea) return;
    textarea.style.height = "auto";
    textarea.style.height = `${Math.min(textarea.scrollHeight, MAX_TEXTAREA_PX)}px`;
  }, [textareaRef]);
  React.useLayoutEffect(fit, [fit]);

  const edit = (change: (sel: NoteSelection) => NoteSelection | null) => {
    const textarea = textareaRef.current;
    if (!textarea) return false;
    const next = change({
      text: textarea.value,
      start: textarea.selectionStart,
      end: textarea.selectionEnd,
    });
    if (!next) return false;
    onChange({ ...value, text: next.text });
    requestAnimationFrame(() => {
      fit();
      textarea.focus();
      textarea.setSelectionRange(next.start, next.end);
    });
    return true;
  };

  const onKeyDown = (event: React.KeyboardEvent<HTMLTextAreaElement>) => {
    if (event.nativeEvent.isComposing) return;
    const modKey = mac ? event.metaKey : event.ctrlKey;
    if (event.key === "Enter" && !event.shiftKey && !modKey && !event.altKey) {
      event.preventDefault();
      onCommit();
      return;
    }
    if (event.key === "Enter" && event.shiftKey) {
      if (edit(continueNoteList)) event.preventDefault();
      return;
    }
    if (modKey && !event.shiftKey && !event.altKey) {
      const key = event.key.toLowerCase();
      if (key === "b" || key === "i") {
        event.preventDefault();
        edit((sel) => toggleNoteMark(sel, key === "b" ? "**" : "_"));
      }
    }
  };

  const toggleStyle = () => {
    stylePanelOpen = !styleOpen;
    setStyleOpen(stylePanelOpen);
  };

  return (
    <div
      role="group"
      aria-label={label}
      data-slot="note-editor"
      className="flex flex-col gap-2"
      // The table around a cell's editor moves between cells on arrows and
      // reads Space and Enter: none of that belongs to the editor's keys.
      onKeyDown={(event) => {
        if (event.key !== "Escape") event.stopPropagation();
      }}
    >
      <textarea
        ref={textareaRef}
        value={value.text}
        onChange={(event) => onChange({ ...value, text: event.target.value })}
        onInput={fit}
        onKeyDown={onKeyDown}
        aria-label={label}
        aria-describedby={hintId}
        placeholder={t("profiles.note.placeholder")}
        rows={3}
        className={cn(
          "w-full resize-none rounded-lg bg-foreground/5 px-2.5 py-2 text-sm leading-5 placeholder:text-muted-foreground hover:bg-foreground/8 focus-visible:bg-foreground/8",
          FOCUS_RING,
        )}
        style={{ maxHeight: MAX_TEXTAREA_PX }}
      />
      <div
        role="toolbar"
        aria-label={t("profileNote.toolbar.label")}
        className="flex items-center gap-0.5"
      >
        <ToolButton
          icon={LuBold}
          label={t("profileNote.toolbar.bold")}
          keys={mod("B")}
          onPress={() => edit((sel) => toggleNoteMark(sel, "**"))}
        />
        <ToolButton
          icon={LuItalic}
          label={t("profileNote.toolbar.italic")}
          keys={mod("I")}
          onPress={() => edit((sel) => toggleNoteMark(sel, "_"))}
        />
        <ToolButton
          icon={LuLink}
          label={t("profileNote.toolbar.link")}
          onPress={() => edit(insertNoteLink)}
        />
        <ToolButton
          icon={LuList}
          label={t("profileNote.toolbar.list")}
          onPress={() => edit(toggleNoteList)}
        />
        <button
          type="button"
          aria-expanded={styleOpen}
          aria-controls={panelId}
          onClick={toggleStyle}
          className={cn(
            "ml-auto flex h-7 cursor-pointer items-center gap-1.5 rounded-md px-2 text-xs text-muted-foreground transition-colors duration-100 hover:bg-foreground/8 hover:text-foreground aria-expanded:bg-foreground/8 aria-expanded:text-foreground",
            FOCUS_RING,
          )}
        >
          {value.icon || value.color ? (
            <NoteMark icon={value.icon} color={value.color} />
          ) : (
            <LuSmilePlus aria-hidden="true" className="size-3.5" />
          )}
          {t("profileNote.style")}
        </button>
      </div>
      {styleOpen && (
        <div id={panelId} className="flex flex-col gap-2">
          <NoteIconPicker
            value={value.icon}
            color={value.color}
            onChange={(icon) => onChange({ ...value, icon })}
          />
          <NoteColorPicker
            value={value.color}
            onChange={(color) => onChange({ ...value, color })}
          />
        </div>
      )}
      <div className="flex items-center gap-2">
        <p id={hintId} className="min-w-0 flex-1 text-xs text-muted-foreground">
          {t("profileNote.hint")}
        </p>
        <Button size="sm" variant="ghost" onClick={onCancel}>
          {t("common.buttons.cancel")}
        </Button>
        <Button size="sm" onClick={onCommit}>
          {t("common.buttons.save")}
        </Button>
      </div>
    </div>
  );
}

/**
 * The note editor in a popover over its trigger, which `children` holds
 * inside a `PopoverTrigger`. Enter, Save, a click outside or focus leaving
 * the editor save; Escape and Cancel drop the edit. `onSave` gets the note
 * only when it changed, and the popover closes at once: the caller shows the
 * new note while it saves.
 */
export function NoteEditorPopover({
  note,
  label,
  open,
  onOpenChange,
  onSave,
  align = "start",
  children,
}: {
  note: ProfileNoteValue;
  label: string;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onSave: (note: ProfileNoteValue) => void;
  align?: "start" | "center" | "end";
  children: React.ReactNode;
}) {
  const [draft, setDraft] = React.useState(note);
  const cancelled = React.useRef(false);
  const textareaRef = React.useRef<HTMLTextAreaElement | null>(null);

  const finish = (save: boolean) => {
    if (save) {
      const next = tidyNoteValue(draft);
      if (!sameNoteValue(next, tidyNoteValue(note))) onSave(next);
    }
    onOpenChange(false);
  };

  return (
    <Popover
      open={open}
      onOpenChange={(next) => {
        if (next) {
          setDraft(note);
          cancelled.current = false;
          onOpenChange(true);
          return;
        }
        finish(!cancelled.current);
      }}
    >
      {children}
      <PopoverContent
        className="w-80 p-3"
        align={align}
        onEscapeKeyDown={() => {
          cancelled.current = true;
        }}
        onOpenAutoFocus={(event) => {
          event.preventDefault();
          const textarea = textareaRef.current;
          if (!textarea) return;
          textarea.focus();
          textarea.setSelectionRange(
            textarea.value.length,
            textarea.value.length,
          );
        }}
      >
        <NoteEditor
          value={draft}
          onChange={setDraft}
          onCommit={() => finish(true)}
          onCancel={() => finish(false)}
          label={label}
          textareaRef={textareaRef}
        />
      </PopoverContent>
    </Popover>
  );
}
