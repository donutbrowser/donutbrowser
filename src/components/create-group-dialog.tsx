import { invoke } from "@tauri-apps/api/core";
import { useCallback, useState } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { LoadingButton } from "@/components/loading-button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { translateBackendError } from "@/lib/backend-errors";
import { clearCreateDraft, useCreateDraft } from "@/lib/create-drafts";
import type { ProfileGroup } from "@/types";
import { RippleButton } from "./ui/ripple";

interface CreateGroupDialogProps {
  isOpen: boolean;
  onClose: () => void;
  onGroupCreated: (group: ProfileGroup) => void;
}

export function CreateGroupDialog({
  isOpen,
  onClose,
  onGroupCreated,
}: CreateGroupDialogProps) {
  const { t } = useTranslation();
  const [busy, setBusy] = useState(false);
  const handleClose = useCallback(() => {
    if (!busy) onClose();
  }, [busy, onClose]);

  return (
    <Dialog open={isOpen} onOpenChange={handleClose}>
      <DialogContent className="max-w-md">
        <DialogHeader>
          <DialogTitle>{t("groups.createTitle")}</DialogTitle>
          <DialogDescription>{t("groups.createDescription")}</DialogDescription>
        </DialogHeader>
        <CreateGroupForm
          onCreated={(group) => {
            onGroupCreated(group);
            onClose();
          }}
          onCancel={handleClose}
          onBusyChange={setBusy}
        />
      </DialogContent>
    </Dialog>
  );
}

/**
 * The group name field and its footer, without a dialog: the group dialog
 * and the New surface both show it. The name is the session's draft.
 */
export function CreateGroupForm({
  onCreated,
  onCancel,
  onBusyChange,
}: {
  onCreated: (group: ProfileGroup) => void;
  onCancel: () => void;
  onBusyChange?: (busy: boolean) => void;
}) {
  const { t } = useTranslation();
  const [groupName, setGroupName] = useCreateDraft("group", "");
  const [isCreating, setIsCreating] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const handleCreate = useCallback(async () => {
    if (!groupName.trim()) return;

    setIsCreating(true);
    onBusyChange?.(true);
    setError(null);
    try {
      const newGroup = await invoke<ProfileGroup>("create_profile_group", {
        name: groupName.trim(),
      });

      toast.success(t("groups.createSuccess"));
      clearCreateDraft("group");
      onCreated(newGroup);
    } catch (err) {
      console.error("Failed to create group:", err);
      const errorMessage = translateBackendError(t, err);
      setError(errorMessage);
      toast.error(errorMessage);
    } finally {
      setIsCreating(false);
      onBusyChange?.(false);
    }
  }, [groupName, onCreated, onBusyChange, t]);

  return (
    <>
      <div className="space-y-4">
        <div className="space-y-2">
          <Label htmlFor="group-name">{t("groups.form.name")}</Label>
          <Input
            id="group-name"
            placeholder={t("groups.form.namePlaceholder")}
            value={groupName}
            onChange={(e) => {
              setGroupName(e.target.value);
            }}
            onKeyDown={(e) => {
              if (e.key === "Enter" && groupName.trim()) {
                void handleCreate();
              }
            }}
            disabled={isCreating}
            autoFocus
          />
        </div>

        {error && (
          <div
            role="alert"
            className="rounded-lg bg-destructive/10 px-3 py-2 text-sm text-destructive-text"
          >
            {error}
          </div>
        )}
      </div>

      <DialogFooter>
        <RippleButton
          variant="outline"
          onClick={onCancel}
          disabled={isCreating}
        >
          {t("common.buttons.cancel")}
        </RippleButton>
        <LoadingButton
          isLoading={isCreating}
          onClick={() => void handleCreate()}
          disabled={!groupName.trim()}
        >
          {t("common.buttons.create")}
        </LoadingButton>
      </DialogFooter>
    </>
  );
}
