import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { SlowLoader } from "@/components/slow-loader";

/** From here on an import is long enough to be worth a picture. */
const BIG = 20;

/** The wait of a big import; its result grows out of the middle. */
export function BigImportLoader({
  running,
  total,
  children,
}: {
  running: boolean;
  total: number;
  children: ReactNode;
}) {
  const { t } = useTranslation();
  if (total < BIG) return children;
  return (
    <SlowLoader loading={running} label={t("importProfile.importingTitle")}>
      {children}
    </SlowLoader>
  );
}
