import { useTranslation } from "react-i18next";
import { Badge } from "@/components/ui/badge";

const VARIANT = {
  ok: "success",
  degraded: "warning",
  down: "destructive",
  disabled: "secondary",
} as const;

/** ok / degraded / down / disabled, as the server reports a component. */
export function StatusBadge({ status }: { status: string }) {
  const { t, i18n } = useTranslation();
  const variant = VARIANT[status as keyof typeof VARIANT] ?? "outline";
  const label = i18n.exists(`status.${status}`)
    ? t(`status.${status}`)
    : status;
  return (
    <Badge variant={variant} data-status={status}>
      {label}
    </Badge>
  );
}
