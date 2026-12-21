import { AlertTriangle, Building2, Lock, RefreshCw } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { describeError, isForbidden, requestIdOf } from "@/lib/errors";

export function LoadingBlock({ rows = 4 }: { rows?: number }) {
  const { t } = useTranslation();
  return (
    <div
      className="space-y-2"
      role="status"
      aria-busy="true"
      aria-label={t("common.loading")}
    >
      {Array.from({ length: rows }, (_, i) => (
        <Skeleton key={i} className="h-9 w-full" />
      ))}
    </div>
  );
}

export function ErrorBlock({
  error,
  onRetry,
}: {
  error: unknown;
  onRetry?: () => void;
}) {
  const { t } = useTranslation();
  if (isForbidden(error)) return <NoAccess detail={describeError(t, error)} />;
  const requestId = requestIdOf(error);
  return (
    <Alert variant="destructive">
      <AlertTriangle />
      <AlertTitle>{t("errors.loadFailed")}</AlertTitle>
      <AlertDescription>
        <p>{describeError(t, error)}</p>
        {requestId ? (
          <p className="font-mono text-xs">
            {t("errors.requestId")}: {requestId}
          </p>
        ) : null}
        {onRetry ? (
          <Button
            size="sm"
            variant="outline"
            onClick={onRetry}
            className="mt-2"
          >
            <RefreshCw /> {t("common.retry")}
          </Button>
        ) : null}
      </AlertDescription>
    </Alert>
  );
}

export function NoAccess({ detail }: { detail?: string }) {
  const { t } = useTranslation();
  return (
    <Alert>
      <Lock />
      <AlertTitle>{t("common.noAccess")}</AlertTitle>
      <AlertDescription>{detail ?? t("common.noAccessHint")}</AlertDescription>
    </Alert>
  );
}

export function EmptyBlock({ text }: { text: string }) {
  return (
    <div className="text-muted-foreground rounded-lg border border-dashed p-8 text-center text-sm">
      {text}
    </div>
  );
}

/** An explicit "not available" value: shown instead of a number the server cannot give. */
export function NotAvailable({ reason }: { reason?: string }) {
  const { t } = useTranslation();
  return (
    <span className="text-muted-foreground text-sm" title={reason}>
      {t("common.notAvailable")}
    </span>
  );
}

export function SelectOrgNotice() {
  const { t } = useTranslation();
  return (
    <Alert>
      <Building2 />
      <AlertTitle>{t("layout.selectOrgTitle")}</AlertTitle>
      <AlertDescription>{t("layout.selectOrgHint")}</AlertDescription>
    </Alert>
  );
}
