import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { ViewChoice } from "@/components/profile-view/view-choice";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { type ProfilesView, setProfilesView } from "@/hooks/use-profiles-view";
import { translateBackendError } from "@/lib/backend-errors";
import { showErrorToast } from "@/lib/toast-utils";

/** The page is left alone this long before the question comes. */
const QUIET_MS = 4000;

/**
 * Asks a person from before the grid once which view they want. It waits for
 * a quiet page. Closing it keeps the table, and it does not come again.
 */
export function ViewOfferDialog({ due }: { due: boolean }) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const [view, setView] = useState<ProfilesView>("grid");
  const primary = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    if (!due || open) return;
    let timer = 0;
    const wait = () => {
      window.clearTimeout(timer);
      timer = window.setTimeout(() => {
        const busy = document.querySelector(
          '[role="dialog"], [role="alertdialog"], [role="menu"]',
        );
        if (busy || document.visibilityState !== "visible") wait();
        else setOpen(true);
      }, QUIET_MS);
    };
    wait();
    window.addEventListener("pointerdown", wait, true);
    window.addEventListener("keydown", wait, true);
    return () => {
      window.clearTimeout(timer);
      window.removeEventListener("pointerdown", wait, true);
      window.removeEventListener("keydown", wait, true);
    };
  }, [due, open]);

  const answer = (choice: ProfilesView) => {
    setOpen(false);
    setProfilesView(choice).catch((error: unknown) => {
      showErrorToast(translateBackendError(t, error));
    });
  };

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (!next) answer("table");
      }}
    >
      <DialogContent
        data-slot="profile-view-offer"
        className="sm:max-w-xl"
        onOpenAutoFocus={(event) => {
          event.preventDefault();
          primary.current?.focus({ preventScroll: true });
        }}
      >
        <DialogHeader>
          <DialogTitle>{t("profileGrid.offer.title")}</DialogTitle>
          <DialogDescription>{t("profileGrid.offer.body")}</DialogDescription>
        </DialogHeader>
        <ViewChoice value={view} onChange={setView} />
        <Button
          ref={primary}
          size="sm"
          data-slot="profile-view-use"
          className="justify-self-end self-end"
          onClick={() => answer(view)}
        >
          {t("profileGrid.offer.use")}
        </Button>
      </DialogContent>
    </Dialog>
  );
}
