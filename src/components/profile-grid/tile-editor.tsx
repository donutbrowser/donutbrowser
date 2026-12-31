import { type RefObject, useRef } from "react";
import { useTranslation } from "react-i18next";
import type { TileField } from "@/components/profile-grid/tile-actions";
import type { ProfileListMeta } from "@/components/profile-list/types";
import { NoteEditorPopover } from "@/components/profile-note/note-editor";
import { DnsPicker } from "@/components/profile-table/cells/dns-cell";
import { ExtensionPicker } from "@/components/profile-table/cells/extension-cell";
import { ProxyPicker } from "@/components/profile-table/cells/proxy-cell";
import { StatusPicker } from "@/components/profile-table/cells/status-cell";
import { TagsEditor } from "@/components/profile-table/cells/tags-cell";
import { useNoteSaving } from "@/components/profile-table/note-cell";
import {
  Popover,
  PopoverAnchor,
  PopoverContent,
} from "@/components/ui/popover";
import type { BrowserProfile } from "@/types";

export interface OpenField {
  profile: BrowserProfile;
  field: TileField;
  anchor: HTMLElement;
}

const WIDTH: Record<Exclude<TileField, "note">, string> = {
  route: "w-60",
  status: "w-52",
  extensions: "w-56",
  tags: "w-60 p-1.5",
  dns: "w-48",
};

function Picker({
  open,
  meta,
  onClose,
}: {
  open: OpenField;
  meta: ProfileListMeta;
  onClose: () => void;
}) {
  const { profile, field } = open;
  switch (field) {
    case "route": {
      const has = (map: Record<string, string | null>) =>
        Object.hasOwn(map, profile.id);
      const vpnId = has(meta.vpnOverrides)
        ? meta.vpnOverrides[profile.id]
        : (profile.vpn_id ?? null);
      const proxyId = has(meta.proxyOverrides)
        ? meta.proxyOverrides[profile.id]
        : (profile.proxy_id ?? null);
      return (
        <ProxyPicker
          profileId={profile.id}
          meta={{
            ...meta,
            handleProxySelection: (id, next) => {
              onClose();
              return meta.handleProxySelection(id, next);
            },
            handleVpnSelection: (id, next) => {
              onClose();
              return meta.handleVpnSelection(id, next);
            },
          }}
          selectedId={vpnId ?? proxyId ?? null}
          proxyId={vpnId ? null : proxyId}
          vpnId={vpnId}
        />
      );
    }
    case "status":
      return <StatusPicker profile={profile} meta={meta} onDone={onClose} />;
    case "extensions":
      return <ExtensionPicker profile={profile} meta={meta} onDone={onClose} />;
    case "dns":
      return <DnsPicker profile={profile} meta={meta} onDone={onClose} />;
    case "tags":
      return (
        <TagsEditor
          profile={profile}
          tags={meta.tagsOverrides[profile.id] ?? profile.tags ?? []}
          allTags={meta.allTags}
          setAllTags={meta.setAllTags}
          setTagsOverrides={meta.setTagsOverrides}
          onClose={onClose}
        />
      );
    case "note":
      return null;
  }
}

function NoteField({
  open,
  meta,
  anchor,
  onClose,
}: {
  open: OpenField;
  meta: ProfileListMeta;
  anchor: RefObject<HTMLElement>;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const { note, save } = useNoteSaving(
    open.profile,
    meta.noteOverrides,
    meta.setNoteOverrides,
  );
  return (
    <NoteEditorPopover
      note={note}
      label={t("profileTable.aria.note", { name: open.profile.name })}
      open
      onOpenChange={(next) => {
        if (!next) onClose();
      }}
      onSave={save}
    >
      <PopoverAnchor virtualRef={anchor} />
    </NoteEditorPopover>
  );
}

/**
 * The popover that changes one fact of one tile: the same lists as in the
 * cells of the table. The grid has one, at the icon that was pressed.
 */
export function TileEditor({
  open,
  meta,
  onClose,
}: {
  open: OpenField | null;
  meta: ProfileListMeta;
  onClose: () => void;
}) {
  const anchor = useRef<HTMLElement>(document.body);
  if (!open) return null;
  anchor.current = open.anchor;
  if (open.field === "note") {
    return (
      <NoteField
        key={open.profile.id}
        open={open}
        meta={meta}
        anchor={anchor}
        onClose={onClose}
      />
    );
  }
  return (
    <Popover
      open
      onOpenChange={(next) => {
        if (!next) onClose();
      }}
    >
      <PopoverAnchor virtualRef={anchor} />
      <PopoverContent
        align="start"
        className={`${WIDTH[open.field]} ${open.field === "tags" ? "" : "p-0"}`}
        onCloseAutoFocus={(event) => {
          event.preventDefault();
          open.anchor.focus({ preventScroll: true });
        }}
      >
        <Picker open={open} meta={meta} onClose={onClose} />
      </PopoverContent>
    </Popover>
  );
}
