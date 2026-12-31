import { useId, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { LuDownload, LuUpload } from "react-icons/lu";
import { BigImportLoader } from "@/components/big-import-loader";
import { LoadingButton } from "@/components/loading-button";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import { SoftFields } from "@/components/ui/field-variant";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { OperationFlow } from "@/components/ui/operation-flow";
import { Progress } from "@/components/ui/progress";
import { RippleButton } from "@/components/ui/ripple";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Textarea } from "@/components/ui/textarea";
import { TableRows } from "./table-rows";
import {
  countStatus,
  TABLE_FIELDS,
  type TableImport,
  tableSummary,
} from "./use-table-import";

const NO_COLUMN = "none";

/** Where the table comes from: pasted cells or a file. */
export function TableSourceStep({ table }: { table: TableImport }) {
  const { t } = useTranslation();
  const cellsId = useId();
  return (
    <SoftFields>
      <div className="space-y-4">
        <p className="text-sm text-pretty text-muted-foreground">
          {t("importTable.description")}
        </p>
        <div>
          <Label htmlFor={cellsId} className="sr-only">
            {t("importTable.pasteLabel")}
          </Label>
          <Textarea
            id={cellsId}
            data-slot="table-import-cells"
            value={table.text}
            onChange={(event) => table.setText(event.target.value)}
            placeholder={t("importTable.pastePlaceholder")}
            spellCheck={false}
            autoComplete="off"
            wrap="off"
            className="h-40 resize-none font-mono text-xs"
          />
          <p className="mt-2 text-xs text-pretty text-muted-foreground">
            {t("importTable.columnsHint")}
          </p>
        </div>
        <div className="flex flex-wrap gap-2">
          <Button
            variant="soft"
            size="sm"
            data-slot="table-import-file"
            disabled={table.isReading}
            onClick={() => void table.chooseFile()}
          >
            <LuUpload className="size-3.5" />
            {t("importTable.chooseFile")}
          </Button>
          <Button
            variant="subtle"
            size="sm"
            data-slot="table-import-sample"
            onClick={() => void table.saveSample()}
          >
            <LuDownload className="size-3.5" />
            {t("importTable.saveSample")}
          </Button>
        </div>
      </div>
    </SoftFields>
  );
}

/** The columns, what the import will do in total, and each row. */
export function TableReviewStep({ table }: { table: TableImport }) {
  const { t } = useTranslation();
  const id = useId();
  const [onlyProblems, setOnlyProblems] = useState(false);
  const { preview, counts } = table;
  const problems = useMemo(
    () => preview?.rows.filter((row) => row.outcome === "fail") ?? [],
    [preview],
  );
  if (!preview) return null;
  const asksForSite =
    table.cookieSite !== "" ||
    problems.some((row) => row.error?.includes("TABLE_COOKIES_NEED_SITE"));
  const showsProblems = onlyProblems && counts.fail > 0;
  const summary = [
    t("importTable.countCreate", { count: counts.create }),
    counts.skip > 0 && t("importTable.countSkip", { count: counts.skip }),
    counts.fail > 0 && t("importTable.countFail", { count: counts.fail }),
    counts.newProxies > 0 &&
      t("importTable.countNewProxies", { count: counts.newProxies }),
    counts.newGroups > 0 &&
      t("importTable.countNewGroups", { count: counts.newGroups }),
  ].filter(Boolean);

  return (
    <SoftFields>
      <div className="@container flex min-h-full flex-col gap-4">
        <div className="grid grid-cols-2 gap-x-3 gap-y-3 @xl:grid-cols-4">
          {TABLE_FIELDS.map((field) => (
            <div key={field} className="min-w-0">
              <Label htmlFor={`${id}-${field}`} className="mb-1.5 text-xs">
                {t(`importTable.fields.${field}`)}
              </Label>
              <Select
                value={String(preview.columns[field] ?? NO_COLUMN)}
                onValueChange={(value) =>
                  table.setColumn(
                    field,
                    value === NO_COLUMN ? null : Number(value),
                  )
                }
              >
                <SelectTrigger
                  id={`${id}-${field}`}
                  data-field={field}
                  className="h-8 w-full text-xs"
                >
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem value={NO_COLUMN}>
                    {t("importTable.noColumn")}
                  </SelectItem>
                  {preview.titles.map((title, index) => (
                    <SelectItem key={index} value={String(index)}>
                      {title ?? t("importTable.columnNumber", { n: index + 1 })}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>
          ))}
        </div>

        <div className="flex items-center gap-2">
          <Checkbox
            id={`${id}-header`}
            checked={preview.hasHeader}
            onCheckedChange={(checked) =>
              void table.setHasHeader(checked === true)
            }
          />
          <Label htmlFor={`${id}-header`} className="font-normal">
            {t("importTable.hasHeader")}
          </Label>
        </div>

        {asksForSite && (
          <div>
            <Label htmlFor={`${id}-site`} className="mb-1.5 text-xs">
              {t("importTable.cookieSite")}
            </Label>
            <Input
              id={`${id}-site`}
              data-slot="table-import-site"
              value={table.cookieSite}
              onChange={(event) => table.changeCookieSite(event.target.value)}
              placeholder={t("cookies.paste.sitePlaceholder")}
              spellCheck={false}
              className="h-8 max-w-xs text-xs md:text-xs"
            />
            <p className="mt-1.5 text-xs text-muted-foreground">
              {t("importTable.cookieSiteHint")}
            </p>
          </div>
        )}

        <div className="flex min-h-8 flex-wrap items-center justify-between gap-x-4 gap-y-1">
          <p
            data-slot="table-import-counts"
            aria-live="polite"
            className="text-sm font-medium"
          >
            {summary.join(" · ")}
          </p>
          {counts.fail > 0 && (
            <div className="flex items-center gap-2">
              <Checkbox
                id={`${id}-problems`}
                checked={onlyProblems}
                onCheckedChange={(checked) => setOnlyProblems(checked === true)}
              />
              <Label htmlFor={`${id}-problems`} className="text-xs font-normal">
                {t("importTable.onlyProblems")}
              </Label>
            </div>
          )}
          <p className="w-full text-xs text-pretty text-muted-foreground">
            {preview.columns.externalId === null
              ? t("importTable.withoutIdHint")
              : t("importTable.withIdHint")}
          </p>
        </div>

        <TableRows
          key={showsProblems ? "problems" : "all"}
          rows={showsProblems ? problems : preview.rows}
          results={table.results}
          className="min-h-64 flex-1 basis-0"
        />
      </div>
    </SoftFields>
  );
}

/** The import while it runs, and then the result of each row. */
export function TableResultStep({ table }: { table: TableImport }) {
  const { t } = useTranslation();
  const { preview, results, isImporting, progress } = table;
  if (!preview) return null;
  const failed = countStatus(results.values(), "failed");
  const cancelled = countStatus(results.values(), "cancelled");
  const finished = !isImporting && results.size > 0;
  const rowsDone = t("importTable.progress", {
    done: progress.done,
    total: progress.total,
  });

  return (
    <div className="flex min-h-full flex-col gap-4">
      <OperationFlow
        label={t("importTable.importing")}
        active={isImporting ? 1 : 2}
        busy={isImporting}
        failed={!isImporting && failed > 0}
        steps={[
          {
            id: "table",
            label: t("importTable.tab"),
            detail: t("appFeedback.profileCount", {
              count: preview.rows.length,
            }),
          },
          {
            id: "transfer",
            label: t("appFeedback.transfer"),
            detail: isImporting ? rowsDone : t("appFeedback.finished"),
          },
          {
            id: "receipts",
            label: t("appFeedback.receipts"),
            detail: t("appFeedback.profileCount", {
              count: countStatus(results.values(), "created"),
            }),
          },
        ]}
      />
      {isImporting && (
        <div className="space-y-2">
          <Progress
            value={
              progress.total > 0 ? (progress.done / progress.total) * 100 : 0
            }
            aria-label={t("importTable.importing")}
          />
          <p className="text-xs text-muted-foreground">
            {t("importProfile.cancelHint")}
          </p>
        </div>
      )}
      <BigImportLoader running={isImporting} total={progress.total}>
        {finished && (
          <div className="flex flex-wrap items-center gap-2">
            <h3
              data-slot="table-import-summary"
              className="mr-auto text-sm font-medium"
            >
              {tableSummary(t, results)}
            </h3>
            {failed + cancelled > 0 && (
              <>
                <Button
                  variant="subtle"
                  size="sm"
                  data-slot="table-import-save-rest"
                  onClick={() => void table.saveRest()}
                >
                  <LuDownload className="size-3.5" />
                  {t("importTable.saveRest")}
                </Button>
                <Button
                  variant="soft"
                  size="sm"
                  data-slot="table-import-retry"
                  onClick={() => void table.runImport()}
                >
                  {cancelled > 0
                    ? t("importProfile.importRemaining")
                    : t("common.buttons.retry")}
                </Button>
              </>
            )}
          </div>
        )}
      </BigImportLoader>
      <TableRows
        rows={preview.rows}
        results={results}
        className="min-h-64 flex-1 basis-0"
      />
    </div>
  );
}

export function TableImportActions({
  table,
  onClose,
}: {
  table: TableImport;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  if (table.step === "source") {
    return (
      <LoadingButton
        data-slot="table-import-next"
        isLoading={table.isReading}
        disabled={!table.text.trim()}
        onClick={() =>
          void table.openSource({ kind: "text", text: table.text })
        }
      >
        {t("importProfile.nextButton")}
      </LoadingButton>
    );
  }
  if (table.step === "review") {
    return (
      <>
        <RippleButton variant="outline" onClick={table.reset}>
          {t("common.buttons.back")}
        </RippleButton>
        <LoadingButton
          data-slot="table-import-run"
          isLoading={table.isReading}
          disabled={table.counts.create === 0}
          onClick={() => void table.runImport()}
        >
          {t("importProfile.importButtonCount", {
            count: table.counts.create,
          })}
        </LoadingButton>
      </>
    );
  }
  return table.isImporting ? (
    <RippleButton
      data-slot="table-import-cancel"
      variant="outline"
      disabled={table.isCancelling}
      aria-busy={table.isCancelling}
      onClick={() => void table.cancel()}
    >
      {table.isCancelling
        ? t("importProfile.cancelling")
        : t("importProfile.cancelImport")}
    </RippleButton>
  ) : (
    <RippleButton onClick={onClose}>{t("common.buttons.close")}</RippleButton>
  );
}
