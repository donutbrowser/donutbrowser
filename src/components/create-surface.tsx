import type * as React from "react";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { LuPlus, LuX } from "react-icons/lu";
import { CreateGroupForm } from "@/components/create-group-dialog";
import {
  CreateProfileForm,
  optionPill,
} from "@/components/create-profile-dialog";
import { useProfileCreateJobs } from "@/components/profile-create-jobs";
import { ProxyForm } from "@/components/proxy-form-dialog";
import {
  AnimatedTabs,
  AnimatedTabsContent,
  AnimatedTabsList,
  AnimatedTabsTrigger,
} from "@/components/ui/animated-tabs";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";
import { VpnForm } from "@/components/vpn-form-dialog";
import { tipAnchor } from "@/lib/coach-mark";
import {
  CREATE_KINDS,
  type CreateKind,
  clearCreateDraft,
} from "@/lib/create-drafts";
import { cn } from "@/lib/utils";

/** The header's one New button; it opens the surface on the page's kind. */
export function NewButton({
  kind,
  onOpen,
}: {
  kind: CreateKind;
  onOpen: (kind: CreateKind) => void;
}) {
  const { t } = useTranslation();
  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <span className="shrink-0">
          <Button
            size="sm"
            data-slot="new-button"
            data-kind={kind}
            {...tipAnchor("new-profile")}
            onClick={() => onOpen(kind)}
            className="flex h-7 items-center gap-1.5 px-2.5 text-xs"
          >
            <LuPlus className="size-3.5" />
            {t("header.newProfile")}
          </Button>
        </span>
      </TooltipTrigger>
      <TooltipContent>{t("create.tooltip")}</TooltipContent>
    </Tooltip>
  );
}

/**
 * New: one dialog with a tab for each kind of thing the app creates. It
 * opens on `kind`. A tab keeps what was typed while others are shown, and
 * after the dialog closes too (a session draft); Create and Cancel clear it.
 */
export function CreateSurface({
  kind,
  onOpen,
  onClose,
  selectedGroupId,
  crossOsUnlocked,
  profileNames,
}: {
  /** The tab to open on; null while closed. */
  kind: CreateKind | null;
  onOpen: (kind: CreateKind) => void;
  onClose: () => void;
  selectedGroupId?: string;
  crossOsUnlocked?: boolean;
  profileNames: readonly string[];
}) {
  const { t } = useTranslation();
  const jobs = useProfileCreateJobs(onOpen);
  const [tab, setTab] = useState<CreateKind>("profile");
  const [shown, setShown] = useState<ReadonlySet<CreateKind>>(new Set());
  const [actionsSlot, setActionsSlot] = useState<HTMLElement | null>(null);

  // Each opening starts on its kind; a tab's form mounts the first time the
  // tab shows and stays mounted until the dialog closes.
  const [openedFor, setOpenedFor] = useState<CreateKind | null>(null);
  if (kind !== openedFor) {
    setOpenedFor(kind);
    if (kind) {
      setTab(kind);
      setShown((previous) =>
        openedFor === null ? new Set([kind]) : new Set(previous).add(kind),
      );
    }
  }

  const select = (next: string) => {
    const value = next as CreateKind;
    setTab(value);
    setShown((previous) => new Set(previous).add(value));
  };
  const cancel = (which: CreateKind) => {
    clearCreateDraft(which);
    onClose();
  };

  return (
    <Dialog
      open={kind !== null}
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
    >
      <DialogContent
        data-slot="create-surface"
        className="flex max-h-[calc(100dvh-max(1.5rem,12vh)-1.5rem)] max-w-lg flex-col gap-4 overflow-hidden rounded-2xl border-0 p-5 shadow-2xl ring-1 ring-foreground/10"
        // Anchored near the top rather than centered, so options that open
        // below push the footer down instead of moving the whole dialog.
        style={
          {
            top: "max(1.5rem, 12vh)",
            "--tw-translate-y": "0px",
          } as React.CSSProperties
        }
        aria-describedby={undefined}
        hideClose
      >
        <AnimatedTabs
          value={tab}
          onValueChange={select}
          className="flex min-h-0 flex-1 flex-col gap-4"
        >
          <DialogHeader className="shrink-0 flex-row items-center justify-between gap-2 space-y-0 pr-0">
            <DialogTitle className="sr-only">
              {t("header.newProfile")}
            </DialogTitle>
            <AnimatedTabsList aria-label={t("header.newProfile")}>
              {CREATE_KINDS.map((each) => (
                <AnimatedTabsTrigger
                  key={each}
                  value={each}
                  data-slot="create-tab"
                  data-kind={each}
                >
                  {t(`create.kinds.${each}`)}
                </AnimatedTabsTrigger>
              ))}
            </AnimatedTabsList>
            <div className="flex shrink-0 items-center gap-1.5">
              <div ref={setActionsSlot} className="contents" />
              <DialogClose
                data-slot="create-close"
                aria-label={t("common.buttons.close")}
                className={cn(optionPill(false), "size-7 justify-center px-0")}
              >
                <LuX />
              </DialogClose>
            </div>
          </DialogHeader>
          {CREATE_KINDS.filter((each) => shown.has(each)).map((each) => (
            <AnimatedTabsContent
              key={each}
              value={each}
              forceMount
              data-slot="create-panel"
              data-kind={each}
              className={cn(
                "min-h-0 flex-1 flex-col gap-4 data-[state=active]:flex data-[state=inactive]:hidden",
                each !== "profile" && "-mx-1 overflow-y-auto px-1",
              )}
            >
              {each === "profile" ? (
                <CreateProfileForm
                  onDone={onClose}
                  onCancel={() => cancel("profile")}
                  onSubmit={jobs.submit}
                  actionsSlot={actionsSlot}
                  active={tab === "profile"}
                  selectedGroupId={selectedGroupId}
                  crossOsUnlocked={crossOsUnlocked}
                  profileNames={profileNames}
                />
              ) : each === "group" ? (
                <CreateGroupForm
                  onCreated={onClose}
                  onCancel={() => cancel("group")}
                />
              ) : each === "proxy" ? (
                <ProxyForm onDone={onClose} onCancel={() => cancel("proxy")} />
              ) : (
                <VpnForm onDone={onClose} onCancel={() => cancel("vpn")} />
              )}
            </AnimatedTabsContent>
          ))}
        </AnimatedTabs>
      </DialogContent>
    </Dialog>
  );
}
