import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { useCreditFormat } from "@/components/credits/credit-format";
import { RingRow } from "@/components/credits/ring-row";
import { SettingsPanel } from "@/components/ui/settings-panel";
import { type CloudProfiles, getCloudProfiles } from "@/lib/cloud-profiles";
import { ringWorth } from "@/lib/credits";

const MOST_RINGS = 8;

/** What the account keeps in Donut cloud, and what that costs a month. */
export function CloudStorage({ stamp }: { stamp: string }) {
  const { t } = useTranslation();
  const format = useCreditFormat();
  const [cloud, setCloud] = useState<CloudProfiles | null>(null);

  // biome-ignore lint/correctness/useExhaustiveDependencies: a payment changes what is open
  useEffect(() => {
    let live = true;
    getCloudProfiles().then(
      (next) => {
        if (live) setCloud(next);
      },
      (error: unknown) => {
        console.warn("Failed to read the cloud profiles:", error);
      },
    );
    return () => {
      live = false;
    };
  }, [stamp]);

  if (!cloud || cloud.profiles.count === 0) return null;
  const { profiles, storage } = cloud;
  const worth = ringWorth(storage.creditsAMonth, MOST_RINGS);
  return (
    <SettingsPanel
      data-slot="cloud-storage"
      aria-labelledby="cloud-storage-title"
      className="flex min-w-0 flex-[1_1_18rem] flex-col gap-4"
    >
      <div>
        <h2
          id="cloud-storage-title"
          className="text-2xl leading-tight font-medium tracking-tight"
        >
          {t("cloudProfiles.name")}
        </h2>
        <p className="mt-1 text-sm text-muted-foreground tabular-nums">
          {t("cloudProfiles.count", { count: profiles.count })},{" "}
          {format.size(profiles.bytes)}
        </p>
      </div>
      <div className="mt-auto flex flex-col gap-3">
        {storage.creditsAMonth > 0 && (
          <RingRow large value={storage.creditsAMonth / worth} />
        )}
        <p className="text-sm">
          {t("cloudProfiles.perMonth", format.amount(storage.creditsAMonth))}
          {storage.creditsAMonth > 0 && (
            <span className="block text-xs text-muted-foreground">
              {t("credits.usage.ring", format.amount(worth))}
            </span>
          )}
        </p>
      </div>
      {storage.open > 0 && (
        <p data-slot="cloud-storage-open" className="text-sm text-warning-text">
          {t("cloudProfiles.openNote", format.amount(storage.open))}
        </p>
      )}
    </SettingsPanel>
  );
}
