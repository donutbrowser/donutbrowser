import { keepPreviousData, useQuery } from "@tanstack/react-query";
import { FileSearch } from "lucide-react";
import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { api, call, type Schemas } from "@/api/client";
import { useMe } from "@/auth/auth";
import { useOrg } from "@/auth/org";
import {
  type Columns,
  columnHelper,
  DataTable,
  Pagination,
} from "@/components/data-table";
import { PageHeader } from "@/components/page";
import { ErrorBlock } from "@/components/states";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { NativeSelect } from "@/components/ui/native-select";
import { useDebounced } from "@/hooks/use-debounced";
import { formatDateTime } from "@/lib/format";
import { isSuperAdmin } from "@/lib/permissions";

type Entry = Schemas["AuditEntry"];

const RESULT_BADGE = {
  success: "success",
  denied: "warning",
  failure: "destructive",
} as const;

function EntryDialog({
  entry,
  onClose,
}: {
  entry: Entry;
  onClose: () => void;
}) {
  const { t, i18n } = useTranslation();
  const rows: [string, string | null | undefined][] = [
    [t("audit.at"), formatDateTime(entry.at, i18n.language)],
    [t("audit.action"), entry.action],
    [t("audit.result"), t(`audit.results.${entry.result}`)],
    [t("audit.actor"), entry.actor_label],
    [t("audit.actorId"), entry.actor_user_id],
    [t("audit.apiKey"), entry.actor_api_key_id],
    [
      t("audit.target"),
      entry.target_type
        ? `${entry.target_type} ${entry.target_id ?? ""}`
        : null,
    ],
    [
      t("audit.request"),
      entry.method ? `${entry.method} ${entry.path} → ${entry.status}` : null,
    ],
    [t("audit.ip"), entry.ip],
    [t("errors.requestId"), entry.request_id],
    [t("audit.org"), entry.org_id],
  ];
  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent closeLabel={t("common.close")} className="sm:max-w-2xl">
        <DialogHeader>
          <DialogTitle>{entry.action}</DialogTitle>
          <DialogDescription>#{entry.id}</DialogDescription>
        </DialogHeader>
        <dl className="grid grid-cols-[max-content_1fr] gap-x-4 gap-y-1.5 text-sm">
          {rows
            .filter(([, value]) => value)
            .map(([label, value]) => (
              <div key={label} className="contents">
                <dt className="text-muted-foreground">{label}</dt>
                <dd className="font-mono text-xs break-all">{value}</dd>
              </div>
            ))}
        </dl>
        {entry.details != null ? (
          <pre className="bg-muted max-h-64 overflow-auto rounded-md p-3 text-xs">
            {JSON.stringify(entry.details, null, 2)}
          </pre>
        ) : null}
      </DialogContent>
    </Dialog>
  );
}

export function AuditPage() {
  const { t, i18n } = useTranslation();
  const me = useMe();
  const { orgId, org } = useOrg();
  const serverWide = isSuperAdmin(me);
  const [page, setPage] = useState(1);
  const [perPage, setPerPage] = useState(50);
  const [action, setAction] = useState("");
  const [result, setResult] = useState("");
  const [targetType, setTargetType] = useState("");
  const [requestId, setRequestId] = useState("");
  const [since, setSince] = useState("");
  const [until, setUntil] = useState("");
  const [onlyOrg, setOnlyOrg] = useState(true);
  const [open, setOpen] = useState<Entry | null>(null);
  const filters = {
    action: useDebounced(action.trim()),
    targetType: useDebounced(targetType.trim()),
    requestId: useDebounced(requestId.trim()),
  };

  const query = {
    page,
    per_page: perPage,
    action: filters.action || undefined,
    result: result || undefined,
    target_type: filters.targetType || undefined,
    request_id: filters.requestId || undefined,
    since: since ? new Date(since).toISOString() : undefined,
    until: until ? new Date(until).toISOString() : undefined,
  };
  const scopeOrg = serverWide ? (onlyOrg ? orgId : null) : orgId;
  const entries = useQuery({
    queryKey: ["audit", "page", scopeOrg, serverWide, query],
    queryFn: () =>
      serverWide
        ? call(
            api.GET("/api/v1/audit", {
              params: { query: { ...query, org_id: scopeOrg ?? undefined } },
            }),
          )
        : call(
            api.GET("/api/v1/orgs/{org_id}/audit", {
              params: { path: { org_id: scopeOrg ?? "" }, query },
            }),
          ),
    enabled: serverWide || Boolean(scopeOrg),
    placeholderData: keepPreviousData,
  });

  const columns = useMemo<Columns<Entry>>(() => {
    const col = columnHelper<Entry>();
    return [
      col.accessor("at", {
        header: () => t("audit.at"),
        cell: (info) => formatDateTime(info.getValue(), i18n.language),
      }),
      col.accessor("action", {
        header: () => t("audit.action"),
        cell: (info) => <code className="text-xs">{info.getValue()}</code>,
      }),
      col.accessor("actor_label", {
        header: () => t("audit.actor"),
        cell: (info) => (
          <span className="block max-w-56 truncate">
            {info.getValue() ?? "—"}
          </span>
        ),
      }),
      col.display({
        id: "target",
        header: () => t("audit.target"),
        cell: (info) => {
          const e = info.row.original;
          return e.target_type ? (
            <span className="text-xs">
              {e.target_type} <code>{e.target_id?.slice(0, 13)}</code>
            </span>
          ) : (
            "—"
          );
        },
      }),
      col.accessor("result", {
        header: () => t("audit.result"),
        cell: (info) => (
          <Badge
            variant={
              RESULT_BADGE[info.getValue() as keyof typeof RESULT_BADGE] ??
              "outline"
            }
          >
            {t(`audit.results.${info.getValue()}`)}
          </Badge>
        ),
      }),
      col.accessor("ip", {
        header: () => t("audit.ip"),
        cell: (info) => info.getValue() ?? "—",
      }),
      col.display({
        id: "details",
        header: () => <span className="sr-only">{t("common.details")}</span>,
        cell: (info) => (
          <Button
            size="icon"
            variant="ghost"
            aria-label={t("common.details")}
            onClick={() => setOpen(info.row.original)}
          >
            <FileSearch />
          </Button>
        ),
      }),
    ];
  }, [t, i18n.language]);

  const reset = () => setPage(1);
  return (
    <>
      <PageHeader title={t("nav.audit")} description={t("audit.description")} />
      <div className="mb-3 grid gap-2 sm:grid-cols-2 lg:grid-cols-4">
        <Input
          placeholder={t("audit.actionFilter")}
          aria-label={t("audit.action")}
          value={action}
          onChange={(e) => {
            setAction(e.target.value);
            reset();
          }}
        />
        <NativeSelect
          aria-label={t("audit.result")}
          value={result}
          onChange={(e) => {
            setResult(e.target.value);
            reset();
          }}
        >
          <option value="">{t("audit.allResults")}</option>
          {(["success", "denied", "failure"] as const).map((r) => (
            <option key={r} value={r}>
              {t(`audit.results.${r}`)}
            </option>
          ))}
        </NativeSelect>
        <Input
          placeholder={t("audit.targetFilter")}
          aria-label={t("audit.target")}
          value={targetType}
          onChange={(e) => {
            setTargetType(e.target.value);
            reset();
          }}
        />
        <Input
          placeholder={t("errors.requestId")}
          aria-label={t("errors.requestId")}
          value={requestId}
          onChange={(e) => {
            setRequestId(e.target.value);
            reset();
          }}
        />
        <div className="grid gap-1">
          <Label
            htmlFor="audit-since"
            className="text-muted-foreground text-xs"
          >
            {t("audit.since")}
          </Label>
          <Input
            id="audit-since"
            type="datetime-local"
            value={since}
            onChange={(e) => {
              setSince(e.target.value);
              reset();
            }}
          />
        </div>
        <div className="grid gap-1">
          <Label
            htmlFor="audit-until"
            className="text-muted-foreground text-xs"
          >
            {t("audit.until")}
          </Label>
          <Input
            id="audit-until"
            type="datetime-local"
            value={until}
            onChange={(e) => {
              setUntil(e.target.value);
              reset();
            }}
          />
        </div>
        {serverWide && orgId ? (
          <label className="flex items-center gap-2 self-end text-sm">
            <input
              type="checkbox"
              className="accent-primary size-4"
              checked={onlyOrg}
              onChange={(e) => {
                setOnlyOrg(e.target.checked);
                reset();
              }}
            />
            {t("audit.onlyOrg", { name: org?.name ?? "" })}
          </label>
        ) : null}
      </div>
      {entries.error ? (
        <ErrorBlock
          error={entries.error}
          onRetry={() => void entries.refetch()}
        />
      ) : (
        <>
          <DataTable
            label={t("nav.audit")}
            columns={columns}
            data={entries.data?.items ?? []}
            isLoading={entries.isPending}
            emptyText={t("audit.empty")}
            getRowId={(e) => String(e.id)}
          />
          {entries.data ? (
            <Pagination
              page={page}
              perPage={perPage}
              total={entries.data.total}
              onPage={setPage}
              onPerPage={(n) => {
                setPerPage(n);
                reset();
              }}
            />
          ) : null}
        </>
      )}
      {open ? <EntryDialog entry={open} onClose={() => setOpen(null)} /> : null}
    </>
  );
}
