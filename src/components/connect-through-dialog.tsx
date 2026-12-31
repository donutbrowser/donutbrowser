import { invoke } from "@tauri-apps/api/core";
import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { ConnectThroughSelect } from "@/components/connect-through-select";
import { LoadingButton } from "@/components/loading-button";
import {
  Dialog,
  DialogContent,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Label } from "@/components/ui/label";
import { RippleButton } from "@/components/ui/ripple";
import { translateBackendError } from "@/lib/backend-errors";
import { showErrorToast, showSuccessToast } from "@/lib/toast-utils";
import type { StoredProxy } from "@/types";

/** One first proxy for every selected proxy. */
export function ConnectThroughDialog({
  proxies,
  isOpen,
  onClose,
}: {
  proxies: StoredProxy[];
  isOpen: boolean;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  return (
    <Dialog open={isOpen} onOpenChange={onClose}>
      <DialogContent className="max-w-md">
        <DialogHeader>
          <DialogTitle>{t("proxies.chain.bulkTitle")}</DialogTitle>
        </DialogHeader>
        <ConnectThroughForm proxies={proxies} onClose={onClose} />
      </DialogContent>
    </Dialog>
  );
}

function ConnectThroughForm({
  proxies,
  onClose,
}: {
  proxies: StoredProxy[];
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const [through, setThrough] = useState("");
  const [isSaving, setIsSaving] = useState(false);
  const ids = useMemo(() => proxies.map(({ id }) => id), [proxies]);

  const save = async () => {
    setIsSaving(true);
    const results = await Promise.allSettled(
      ids.map((proxyId) =>
        invoke("update_stored_proxy", { proxyId, viaProxyId: through }),
      ),
    );
    setIsSaving(false);
    const saved = results.filter(({ status }) => status === "fulfilled").length;
    if (saved > 0) {
      showSuccessToast(t("proxies.chain.saved", { changed: saved }));
    }
    results.forEach((result, index) => {
      if (result.status === "fulfilled") return;
      showErrorToast(
        t("proxies.rotation.failedFor", {
          name: proxies[index].name,
          error: translateBackendError(t, result.reason),
        }),
      );
    });
    onClose();
  };

  return (
    <>
      <div className="grid gap-2 py-4">
        <Label htmlFor="bulk-connect-through">{t("proxies.chain.label")}</Label>
        <ConnectThroughSelect
          id="bulk-connect-through"
          value={through}
          onChange={setThrough}
          selfIds={ids}
          disabled={isSaving}
        />
        <p
          id="bulk-connect-through-hint"
          className="text-xs text-muted-foreground"
        >
          {t("proxies.chain.bulkHint")}
        </p>
      </div>
      <DialogFooter>
        <RippleButton variant="outline" onClick={onClose} disabled={isSaving}>
          {t("common.buttons.cancel")}
        </RippleButton>
        <LoadingButton isLoading={isSaving} onClick={() => void save()}>
          {t("common.buttons.save")}
        </LoadingButton>
      </DialogFooter>
    </>
  );
}
