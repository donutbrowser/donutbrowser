import { invoke } from "@tauri-apps/api/core";
import * as React from "react";
import { useTranslation } from "react-i18next";
import {
  createJobId,
  makeProfileInToast,
} from "@/components/profile-create-jobs";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { errorHelp } from "@/lib/error-help";
import { showErrorToast } from "@/lib/toast-utils";
import type { BrowserProfile } from "@/types";
import { RippleButton } from "./ui/ripple";

interface CloneProfileDialogProps {
  isOpen: boolean;
  onClose: () => void;
  profile: BrowserProfile | null;
  onCloneComplete?: () => void;
}

export function CloneProfileDialog({
  isOpen,
  onClose,
  profile,
  onCloneComplete,
}: CloneProfileDialogProps) {
  const { t } = useTranslation();
  const [name, setName] = React.useState("");
  const inputRef = React.useRef<HTMLInputElement>(null);

  React.useEffect(() => {
    if (!(isOpen && profile)) return;
    setName(`${profile.name} (Copy)`);
    const handle = window.setTimeout(() => {
      inputRef.current?.focus();
      inputRef.current?.select();
    }, 0);
    return () => {
      window.clearTimeout(handle);
    };
  }, [isOpen, profile]);

  if (!profile) return null;

  // The copy is made after the dialog closes; a slow one shows a toast
  // with Stop.
  const handleClone = () => {
    const copyName = name.trim();
    if (!copyName) return;
    onClose();
    const job = {
      id: createJobId(),
      title: t("create.job.title", { name: copyName }),
      stopped: false,
    };
    makeProfileInToast(job, () =>
      invoke<BrowserProfile>("clone_profile", {
        profileId: profile.id,
        name: copyName,
      }),
    )
      .then(() => onCloneComplete?.())
      .catch((err: unknown) => {
        const { reason, ...help } = errorHelp(t, err, job.id);
        showErrorToast(t("errors.cloneProfileFailed", { error: reason }), {
          id: job.id,
          ...help,
        });
      });
  };

  return (
    <Dialog
      open={isOpen}
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
    >
      <DialogContent className="sm:max-w-md">
        <DialogHeader>
          <DialogTitle>{t("profileInfo.clone.title")}</DialogTitle>
          <DialogDescription>
            {t("profileInfo.clone.description")}
          </DialogDescription>
        </DialogHeader>
        <Input
          ref={inputRef}
          value={name}
          onChange={(e) => {
            setName(e.target.value);
          }}
          onKeyDown={(e) => {
            if (e.key === "Enter") handleClone();
          }}
          placeholder={t("profileInfo.clone.namePlaceholder")}
        />
        <DialogFooter>
          <RippleButton variant="outline" onClick={onClose}>
            {t("common.buttons.cancel")}
          </RippleButton>
          <RippleButton onClick={handleClone} disabled={!name.trim()}>
            {t("profileInfo.clone.button")}
          </RippleButton>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
