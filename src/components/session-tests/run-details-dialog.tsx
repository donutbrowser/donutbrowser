import { useTranslation } from "react-i18next";
import {
  CELL_CLASS,
  DataTable,
  ROW_CLASS,
  StatusPill,
} from "@/components/session-tests/parts";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { FadingScrollArea } from "@/components/ui/fading-scroll-area";
import { TableCell, TableRow } from "@/components/ui/table";
import { translateBackendError } from "@/lib/backend-errors";
import {
  failureLabel,
  formatAt,
  formatMs,
  type ObservedCookie,
  runDuration,
  type SessionRun,
  scenarioName,
} from "@/lib/session-tests";

function cookieLine(cookie: ObservedCookie): string {
  const parts = [
    cookie.name,
    cookie.domain,
    cookie.path,
    cookie.secure ? "Secure" : null,
    cookie.http_only ? "HttpOnly" : null,
    `SameSite=${cookie.same_site}`,
    cookie.session ? "session" : `${cookie.expires_in_secs ?? 0}s`,
  ];
  return parts.filter(Boolean).join(" · ");
}

export function RunDetailsDialog({
  run,
  profileName,
  onClose,
}: {
  run: SessionRun | null;
  profileName: (id: string) => string;
  onClose: () => void;
}) {
  const { t, i18n } = useTranslation();
  if (!run) return null;
  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent className="flex max-h-[85vh] max-w-4xl flex-col">
        <DialogHeader>
          <DialogTitle className="flex items-center gap-2">
            {run.task_name}
            <StatusPill status={run.status} />
          </DialogTitle>
          <DialogDescription>
            {t("sessionTests.runDetails.summary", {
              scenario: scenarioName(t, {
                id: run.scenario_id,
                name: run.scenario_name,
              }),
              started: formatAt(run.started_at, i18n.language),
              duration: formatMs(runDuration(run)),
            })}
          </DialogDescription>
        </DialogHeader>
        <FadingScrollArea className="min-h-0 flex-1">
          <div className="flex flex-col gap-6">
            {run.profiles.map((profile) => (
              <section key={profile.profile_id} className="flex flex-col gap-2">
                <header className="flex flex-wrap items-center gap-2">
                  <h3 className="text-sm font-semibold">
                    {profileName(profile.profile_id)}
                  </h3>
                  <StatusPill status={profile.status} />
                  <span className="text-xs text-muted-foreground">
                    {t("sessionTests.runDetails.attempts", {
                      count: profile.attempts,
                    })}
                  </span>
                </header>
                {profile.error && (
                  <p className="rounded-lg bg-destructive/10 px-3 py-2 text-xs text-destructive-text">
                    {translateBackendError(t, profile.error)}
                  </p>
                )}
                <DataTable
                  label={t("sessionTests.runDetails.steps")}
                  headers={[
                    { label: "#", className: "w-10" },
                    { label: t("sessionTests.runDetails.step") },
                    { label: t("sessionTests.runDetails.result") },
                    {
                      label: t("sessionTests.runDetails.duration"),
                      className: "w-20",
                    },
                    { label: t("sessionTests.runDetails.observed") },
                  ]}
                >
                  {profile.steps.map((step) => (
                    <TableRow key={step.index} className={ROW_CLASS}>
                      <TableCell className={CELL_CLASS}>
                        {step.index + 1}
                      </TableCell>
                      <TableCell className={`${CELL_CLASS} max-w-0`}>
                        <div className="flex flex-col">
                          <code className="text-xs">{step.kind}</code>
                          <span className="truncate text-xs text-muted-foreground">
                            {step.label}
                          </span>
                        </div>
                      </TableCell>
                      <TableCell className={CELL_CLASS}>
                        <div className="flex flex-col items-start gap-0.5">
                          <StatusPill status={step.status} step />
                          {step.reason && (
                            <span className="text-xs text-muted-foreground">
                              {failureLabel(t, step.reason)}
                            </span>
                          )}
                        </div>
                      </TableCell>
                      <TableCell className={`${CELL_CLASS} tabular-nums`}>
                        {formatMs(step.duration_ms)}
                      </TableCell>
                      <TableCell className={`${CELL_CLASS} max-w-0`}>
                        {step.observed.map((cookie) => (
                          <div
                            key={`${cookie.name}|${cookie.domain}|${cookie.path}`}
                            className="truncate font-mono text-xs"
                          >
                            {cookieLine(cookie)}
                          </div>
                        ))}
                      </TableCell>
                    </TableRow>
                  ))}
                </DataTable>
                <div className="flex flex-col gap-1">
                  <span className="text-xs font-medium">
                    {t("sessionTests.runDetails.blocked")}
                  </span>
                  {profile.violations.length === 0 ? (
                    <span className="text-xs text-muted-foreground">
                      {t("sessionTests.runDetails.noBlocked")}
                    </span>
                  ) : (
                    <ul className="flex flex-col gap-0.5">
                      {profile.violations.map((violation) => (
                        <li
                          key={`${violation.at}-${violation.host}`}
                          className="font-mono text-xs"
                        >
                          {violation.scheme}://{violation.host}
                          {violation.port ? `:${violation.port}` : ""}{" "}
                          <span className="text-muted-foreground">
                            {violation.redirect
                              ? t("sessionTests.runDetails.blockedRedirect")
                              : violation.resource_type}
                          </span>
                        </li>
                      ))}
                    </ul>
                  )}
                </div>
              </section>
            ))}
          </div>
        </FadingScrollArea>
        <DialogFooter>
          <Button variant="outline" size="sm" onClick={onClose}>
            {t("common.buttons.close")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
