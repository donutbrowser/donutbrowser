import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { useCreditFormat } from "@/components/credits/credit-format";
import {
  type CreditRange,
  RangeControl,
} from "@/components/credits/credit-usage";
import { RankedBars } from "@/components/credits/ranked-bars";
import { translateBackendError } from "@/lib/backend-errors";
import { type CreditMember, getCreditUsage } from "@/lib/credits";

/** What each member spent from the team's balance, the most first. */
export function TeamCredits({ stamp }: { stamp: string }) {
  const { t } = useTranslation();
  const format = useCreditFormat();
  const [range, setRange] = useState<CreditRange>(30);
  const [members, setMembers] = useState<CreditMember[] | null>(null);
  const [error, setError] = useState<unknown>(null);

  // biome-ignore lint/correctness/useExhaustiveDependencies: the balance moved, so someone spent
  useEffect(() => {
    let live = true;
    getCreditUsage(range)
      .then((usage) => {
        if (!live) return;
        setMembers(usage?.members ?? []);
        setError(null);
      })
      .catch((reason: unknown) => {
        if (live) setError(reason);
      });
    return () => {
      live = false;
    };
  }, [range, stamp]);

  return (
    <section
      data-slot="team-credits"
      aria-labelledby="team-credits-title"
      className="flex flex-col gap-4"
    >
      <div className="flex flex-wrap items-center justify-between gap-3">
        <h2 id="team-credits-title" className="text-base font-medium">
          {t("credits.team.title")}
        </h2>
        <RangeControl value={range} onChange={setRange} />
      </div>
      {error ? (
        <p role="alert" className="text-sm text-destructive-text">
          {translateBackendError(t, error)}
        </p>
      ) : members === null ? (
        <div className="h-44" aria-busy="true" />
      ) : members.length === 0 ? (
        <p className="text-sm text-muted-foreground">
          {t("credits.team.empty")}
        </p>
      ) : (
        <RankedBars
          aria-label={t("credits.team.title")}
          items={members.map((member) => ({
            id: member.userId,
            label: member.email,
            parts: [
              {
                key: "credits",
                value: member.credits,
                color: "var(--tone-1)",
              },
            ],
          }))}
          format={format.credits}
        />
      )}
    </section>
  );
}
