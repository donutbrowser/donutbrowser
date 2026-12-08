import { invoke } from "@tauri-apps/api/core";
import * as React from "react";
import { useTranslation } from "react-i18next";
import { FiCheck, FiX } from "react-icons/fi";
import { LuCheck, LuCircleDashed, LuCopy } from "react-icons/lu";
import { toast } from "sonner";
import {
  CheckPill,
  CheckSpinner,
  type CheckState,
} from "@/components/entity-page";
import { FlagIcon } from "@/components/flag-icon";
import { Button } from "@/components/ui/button";
import { ConfirmationMark } from "@/components/ui/confirmation-mark";
import { OperationFlow } from "@/components/ui/operation-flow";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from "@/components/ui/tooltip";
import { translateBackendError } from "@/lib/backend-errors";
import { formatRelativeTime } from "@/lib/flag-utils";
import { runProxyCheck, useProxyCheck } from "@/lib/proxy-check-store";
import { playUiSound } from "@/lib/ui-sounds";
import { cn } from "@/lib/utils";
import type {
  ProxyCheckHistoryEntry,
  ProxyCheckResult,
  StoredProxy,
  UdpSupport,
} from "@/types";

const COPIED_MARK_MS = 1600;

const UDP_LABEL_KEYS: Record<UdpSupport, string> = {
  yes: "proxyCheck.udpYes",
  ipv6: "proxyCheck.udpIpv6",
  no: "proxyCheck.udpNo",
  unknown: "proxyCheck.udpUnknown",
};

const UDP_TOOLTIP_KEYS: Record<UdpSupport, string> = {
  yes: "proxyCheck.udpTooltipYes",
  ipv6: "proxyCheck.udpTooltipIpv6",
  no: "proxyCheck.udpTooltipNo",
  unknown: "proxyCheck.udpTooltipUnknown",
};

/** A capability, not a fault: "no" is as calm as "unknown", only "yes" stands
 * out. The tooltip says what a missing UDP path costs. */
const UDP_TONE: Record<UdpSupport, string> = {
  yes: "text-foreground",
  ipv6: "text-foreground",
  no: "text-muted-foreground",
  unknown: "text-muted-foreground/70",
};

/**
 * Whether a proxy carries UDP, as a table cell. Reads the same shared receipt
 * the check button does, so a check run from any row updates every row.
 */
export function ProxyUdpBadge({ proxy }: { proxy: StoredProxy }) {
  const { t } = useTranslation();
  const { result } = useProxyCheck(proxy);
  const verdict: UdpSupport = result?.udp ?? "unknown";
  // A site then sees one address over HTTP and another over WebRTC.
  const splitExit =
    result?.udp_ip && result.ip && result.udp_ip !== result.ip
      ? { udpIp: result.udp_ip, ip: result.ip }
      : null;

  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <span
          data-slot="proxy-udp-verdict"
          data-udp={verdict}
          data-udp-split={splitExit ? "true" : undefined}
          className={cn(
            "inline-flex max-w-full items-center text-xs",
            splitExit ? "text-warning" : UDP_TONE[verdict],
          )}
        >
          {verdict === "unknown" ? (
            <>
              <LuCircleDashed aria-hidden="true" className="size-3 shrink-0" />
              <span className="sr-only">{t(UDP_LABEL_KEYS[verdict])}</span>
            </>
          ) : (
            <span className="truncate">{t(UDP_LABEL_KEYS[verdict])}</span>
          )}
        </span>
      </TooltipTrigger>
      <TooltipContent>
        <p>{t(UDP_TOOLTIP_KEYS[verdict])}</p>
        {splitExit && <p>{t("proxyCheck.udpExitDiffers", splitExit)}</p>}
      </TooltipContent>
    </Tooltip>
  );
}

/** How many remembered checks the strip draws; the list below keeps them all. */
const TREND_BARS = 40;

/**
 * The remembered checks as one thin bar per check, oldest on the left, so a
 * proxy that is slowing down or starting to fail shows as a shape before
 * anyone reads a line. A failed check has no latency and carries a cross at
 * the baseline instead of a bar; the newest check is the dark one.
 */
function LatencyStrip({ history }: { history: ProxyCheckHistoryEntry[] }) {
  const { t } = useTranslation();
  const entries = history.slice(0, TREND_BARS).reverse();
  const peak = entries.reduce(
    (max, entry) =>
      entry.ok && typeof entry.latency_ms === "number"
        ? Math.max(max, entry.latency_ms)
        : max,
    0,
  );
  if (entries.length < 2 || peak === 0) return null;
  return (
    <div data-slot="proxy-check-trend" className="space-y-1">
      <div
        role="img"
        aria-label={t("proxyCheck.trendLabel", { count: entries.length })}
        className="flex h-10 items-end gap-0.5"
      >
        {entries.map((entry, index) => {
          const latest = index === entries.length - 1;
          const ms =
            entry.ok && typeof entry.latency_ms === "number"
              ? entry.latency_ms
              : null;
          return (
            <Tooltip key={`${entry.timestamp}-${index}`}>
              <TooltipTrigger asChild>
                <span
                  data-slot="proxy-check-bar"
                  data-ok={entry.ok}
                  className="flex h-full w-1.5 flex-col justify-end"
                >
                  {ms === null ? (
                    <FiX
                      aria-hidden="true"
                      className="size-1.5 shrink-0 text-destructive-text"
                    />
                  ) : (
                    <span
                      className={cn(
                        "w-full rounded-t-[3px]",
                        latest ? "bg-foreground" : "bg-muted-foreground/45",
                      )}
                      style={{ height: `${Math.max(8, (ms / peak) * 100)}%` }}
                    />
                  )}
                </span>
              </TooltipTrigger>
              <TooltipContent>
                <p>
                  {ms === null
                    ? t("proxyCheck.historyFailed")
                    : t("proxyCheck.latencyValue", { ms })}
                  {" · "}
                  {formatRelativeTime(entry.timestamp)}
                </p>
              </TooltipContent>
            </Tooltip>
          );
        })}
      </div>
      <p className="text-[11px] text-muted-foreground tabular-nums">
        {t("proxyCheck.trendPeak", { ms: peak })}
      </p>
    </div>
  );
}

/** One remembered check, as a single line. */
function HistoryRow({ entry }: { entry: ProxyCheckHistoryEntry }) {
  const { t } = useTranslation();
  const verdict: UdpSupport = entry.udp ?? "unknown";
  return (
    <li
      data-slot="proxy-check-history-entry"
      className="flex items-baseline justify-between gap-3 py-1"
    >
      <span className="min-w-0 flex-1 truncate">
        <span
          className={entry.ok ? "text-foreground" : "text-destructive-text"}
        >
          {t(entry.ok ? "proxyCheck.historyOk" : "proxyCheck.historyFailed")}
        </span>
        {entry.ip && (
          <span className="ml-2 font-mono text-foreground">{entry.ip}</span>
        )}
        {entry.country_code && (
          <FlagIcon countryCode={entry.country_code} className="ml-1" />
        )}
        {entry.isp && <span className="ml-2">{entry.isp}</span>}
      </span>
      <span className="flex shrink-0 items-baseline gap-2 tabular-nums">
        <span className={UDP_TONE[verdict]}>
          {t("proxyCheck.udpLabel")} {t(UDP_LABEL_KEYS[verdict])}
        </span>
        {typeof entry.latency_ms === "number" && (
          <span>{t("proxyCheck.latencyValue", { ms: entry.latency_ms })}</span>
        )}
        <span>{formatRelativeTime(entry.timestamp)}</span>
      </span>
    </li>
  );
}

interface ProxyCheckButtonProps {
  proxy: StoredProxy;
  disabled?: boolean;
  /** `status` spells the last result out as a pill, for the proxy list. */
  variant?: "icon" | "status";
}

export function ProxyCheckButton({
  proxy,
  disabled = false,
  variant = "icon",
}: ProxyCheckButtonProps) {
  const { t } = useTranslation();
  const [open, setOpen] = React.useState(false);
  const { result, checking, failure } = useProxyCheck(proxy);
  const [copied, setCopied] = React.useState(false);
  const copiedTimer = React.useRef<number | null>(null);
  const [history, setHistory] = React.useState<ProxyCheckHistoryEntry[] | null>(
    null,
  );

  /** The trail is read from disk rather than accumulated here, so it is the
   * same list however many windows or rows have run a check. */
  const loadHistory = React.useCallback(async () => {
    try {
      setHistory(
        await invoke<ProxyCheckHistoryEntry[]>("get_proxy_check_history", {
          proxyId: proxy.id,
        }),
      );
    } catch (error) {
      console.error("Failed to load the proxy check history:", error);
      setHistory([]);
    }
  }, [proxy.id]);

  React.useEffect(() => {
    if (open) void loadHistory();
  }, [open, loadHistory]);

  React.useEffect(
    () => () => {
      if (copiedTimer.current !== null) {
        window.clearTimeout(copiedTimer.current);
      }
    },
    [],
  );

  const handleCheck = React.useCallback(async () => {
    if (checking) return;
    try {
      const outcome = await runProxyCheck(proxy, (error) =>
        translateBackendError(t, error),
      );
      if (!outcome) return;

      const location =
        [outcome.city, outcome.country].filter(Boolean).join(", ") ||
        t("proxyCheck.unknownLocation");
      toast.success(
        <div className="flex flex-col">
          {t("proxyCheck.locationToast")}
          <div className="flex items-center whitespace-nowrap">
            {location}
            {outcome.country_code && (
              <FlagIcon
                countryCode={outcome.country_code}
                className="ml-1 text-sm"
              />
            )}
          </div>
        </div>,
      );
    } catch (error) {
      toast.error(
        t("proxyCheck.failed", { error: translateBackendError(t, error) }),
      );
    } finally {
      // A failed check is a line in the trail too, so the list is refreshed
      // either way.
      void loadHistory();
    }
  }, [checking, proxy, t, loadHistory]);

  const copyExitIp = React.useCallback(async (ip: string) => {
    try {
      await navigator.clipboard.writeText(ip);
    } catch {
      return;
    }
    playUiSound("copy");
    setCopied(true);
    if (copiedTimer.current !== null) {
      window.clearTimeout(copiedTimer.current);
    }
    copiedTimer.current = window.setTimeout(() => {
      setCopied(false);
      copiedTimer.current = null;
    }, COPIED_MARK_MS);
  }, []);

  const triggerLabel = t(
    checking
      ? "proxyCheck.tooltipChecking"
      : result
        ? "appFeedback.routeDetails"
        : "proxyCheck.tooltipDefault",
  );
  const state: CheckState = checking
    ? "checking"
    : !result
      ? "idle"
      : result.is_valid
        ? "ok"
        : "failed";

  return (
    <Popover open={open} onOpenChange={setOpen}>
      <Tooltip>
        <TooltipTrigger asChild>
          <PopoverTrigger asChild>
            {variant === "status" ? (
              <CheckPill
                state={state}
                resultKey={result?.timestamp}
                onClick={() => {
                  if (!result) void handleCheck();
                }}
                disabled={disabled}
                aria-busy={checking}
                aria-label={triggerLabel}
                icon={
                  state === "checking" ? (
                    <CheckSpinner />
                  ) : state === "ok" && result?.country_code ? (
                    <FlagIcon
                      countryCode={result.country_code}
                      className="h-2.5 shrink-0 rounded-[2px]"
                    />
                  ) : state === "ok" ? (
                    <LuCheck className="text-success-text" />
                  ) : state === "failed" ? (
                    <FiX />
                  ) : (
                    <LuCircleDashed />
                  )
                }
              >
                {state === "checking"
                  ? t("appFeedback.checking")
                  : state === "ok"
                    ? typeof result?.latency_ms === "number"
                      ? t("proxyCheck.latencyValue", { ms: result.latency_ms })
                      : t("proxyCheck.historyOk")
                    : state === "failed"
                      ? t("proxyCheck.historyFailed")
                      : t("entities.check.notChecked")}
              </CheckPill>
            ) : (
              <Button
                variant="ghost"
                size="sm"
                className="size-7 p-0"
                onClick={() => {
                  if (!result) void handleCheck();
                }}
                disabled={disabled}
                aria-busy={checking}
                aria-label={triggerLabel}
              >
                <span
                  aria-hidden="true"
                  className="inline-flex size-3 items-center justify-center"
                >
                  {checking ? (
                    <span className="size-3 animate-spin rounded-full border border-current border-t-transparent motion-reduce:animate-none" />
                  ) : result?.is_valid && result.country_code ? (
                    <span className="relative inline-flex items-center justify-center">
                      <FlagIcon
                        countryCode={result.country_code}
                        className="h-2.5"
                      />
                      <FiCheck className="absolute right-[-4px] bottom-[-6px]" />
                    </span>
                  ) : result && !result.is_valid ? (
                    <FiX className="size-3 text-destructive-text" />
                  ) : result?.is_valid ? (
                    <FiCheck className="size-3" />
                  ) : (
                    // An empty status slot: no verdict yet, not a question.
                    <LuCircleDashed className="size-3.5 text-muted-foreground" />
                  )}
                </span>
              </Button>
            )}
          </PopoverTrigger>
        </TooltipTrigger>
        <TooltipContent>
          <ProxyCheckTooltip result={result} checking={checking} />
        </TooltipContent>
      </Tooltip>
      <PopoverContent
        data-slot="proxy-route-details"
        align="end"
        className="w-[min(30rem,calc(100vw-2rem))] space-y-3 p-4"
      >
        <ProxyRouteDetails
          proxy={proxy}
          result={result}
          checking={checking}
          failure={failure}
          disabled={disabled}
          history={history}
          copied={copied}
          onCopyExitIp={copyExitIp}
          onCheck={handleCheck}
        />
      </PopoverContent>
    </Popover>
  );
}

function exitLocation(
  result: ProxyCheckResult | null,
  t: (key: string) => string,
) {
  return (
    (result && [result.city, result.country].filter(Boolean).join(", ")) ||
    t("proxyCheck.unknownLocation")
  );
}

/** The tooltip's words; drawn only while the tooltip shows. */
function ProxyCheckTooltip({
  result,
  checking,
}: {
  result: ProxyCheckResult | null;
  checking: boolean;
}) {
  const { t } = useTranslation();
  if (checking) return <p>{t("proxyCheck.tooltipChecking")}</p>;
  if (result?.is_valid)
    return (
      <div className="space-y-1">
        <p className="flex items-center gap-1">
          {result.country_code && (
            <FlagIcon countryCode={result.country_code} />
          )}
          {exitLocation(result, t)}
        </p>
        <p className="text-xs text-primary-foreground">
          {t("proxyCheck.tooltipIp", { ip: result.ip })}
        </p>
        <p className="text-xs text-primary-foreground">
          {t("proxyCheck.tooltipChecked", {
            time: formatRelativeTime(result.timestamp),
          })}
        </p>
      </div>
    );
  if (result)
    return (
      <div>
        <p>{t("proxyCheck.tooltipFailedTitle")}</p>
        <p className="text-xs text-primary-foreground">
          {t("proxyCheck.tooltipFailed", {
            time: formatRelativeTime(result.timestamp),
          })}
        </p>
      </div>
    );
  return <p>{t("appFeedback.notChecked")}</p>;
}

/** The route, the last check and its history; drawn only while open. */
function ProxyRouteDetails({
  proxy,
  result,
  checking,
  failure,
  disabled,
  history,
  copied,
  onCopyExitIp,
  onCheck,
}: {
  proxy: StoredProxy;
  result: ProxyCheckResult | null;
  checking: boolean;
  failure: string | null;
  disabled: boolean;
  history: ProxyCheckHistoryEntry[] | null;
  copied: boolean;
  onCopyExitIp: (ip: string) => Promise<void>;
  onCheck: () => Promise<void>;
}) {
  const { t } = useTranslation();
  const location = exitLocation(result, t);
  return (
    <>
      <h3 className="break-words text-sm font-medium">{proxy.name}</h3>
      <OperationFlow
        label={t("appFeedback.routeDetails")}
        // A failed check stops at the proxy: the device end is fine.
        active={checking ? 1 : result?.is_valid ? 2 : result ? 1 : 0}
        busy={checking}
        failed={!checking && !!result && !result.is_valid}
        steps={[
          {
            id: "device",
            label: t("appFeedback.thisDevice"),
            detail: t("appFeedback.connectionTest"),
          },
          {
            id: "proxy",
            label: t("profileInfo.fields.proxyVpn"),
            detail: `${proxy.proxy_settings.host}:${proxy.proxy_settings.port}`,
          },
          {
            id: "exit",
            label: t("appFeedback.verifiedExit"),
            detail: result?.is_valid ? (
              <>
                <button
                  type="button"
                  data-slot="proxy-exit-ip"
                  onClick={() => void onCopyExitIp(result.ip)}
                  aria-label={t(
                    copied ? "common.buttons.copied" : "common.buttons.copy",
                  )}
                  className="inline-flex max-w-full items-center gap-1 rounded-sm font-mono text-foreground hover:text-muted-foreground focus-visible:outline-2 focus-visible:outline-ring"
                >
                  <span className="break-all">{result.ip}</span>
                  {copied ? (
                    <ConfirmationMark />
                  ) : (
                    <LuCopy aria-hidden="true" className="size-3 shrink-0" />
                  )}
                </button>
                <span className="block">{location}</span>
              </>
            ) : (
              t("appFeedback.notVerified")
            ),
          },
        ]}
      />
      <div
        role="status"
        className="space-y-1 text-xs leading-relaxed text-muted-foreground"
      >
        <p>
          {checking
            ? t("proxyCheck.tooltipChecking")
            : result
              ? t(
                  result.is_valid
                    ? "appFeedback.lastCheckPassed"
                    : "proxyCheck.tooltipFailedTitle",
                )
              : t("appFeedback.notChecked")}
        </p>
        {result && (
          <p>
            {t("proxyCheck.tooltipChecked", {
              time: new Date(result.timestamp * 1000).toLocaleString(),
            })}
          </p>
        )}
        {result && (
          <dl className="grid grid-cols-[auto_1fr] gap-x-3 gap-y-0.5">
            <dt>{t("proxyCheck.udpLabel")}</dt>
            <dd
              data-slot="proxy-udp-detail"
              className={UDP_TONE[result.udp ?? "unknown"]}
            >
              {t(UDP_LABEL_KEYS[result.udp ?? "unknown"])}
            </dd>
            {result.isp && (
              <>
                <dt>{t("proxyCheck.ispLabel")}</dt>
                <dd
                  data-slot="proxy-exit-isp"
                  className="break-words text-foreground"
                >
                  {result.isp}
                </dd>
              </>
            )}
            {result.timezone && (
              <>
                <dt>{t("proxyCheck.timezoneLabel")}</dt>
                <dd data-slot="proxy-exit-timezone" className="text-foreground">
                  {result.timezone}
                </dd>
              </>
            )}
            {typeof result.latency_ms === "number" && (
              <>
                <dt>{t("proxyCheck.latencyLabel")}</dt>
                <dd className="tabular-nums text-foreground">
                  {t("proxyCheck.latencyValue", { ms: result.latency_ms })}
                </dd>
              </>
            )}
          </dl>
        )}
        {failure && (
          <p className="break-words text-destructive-text">{failure}</p>
        )}
        <p>{t("appFeedback.routeScope")}</p>
      </div>
      <section
        data-slot="proxy-check-history"
        className="space-y-1 text-xs text-muted-foreground"
      >
        <h4 className="font-medium text-foreground">
          {t("proxyCheck.historyTitle")}
        </h4>
        {history && <LatencyStrip history={history} />}
        {history && history.length > 0 ? (
          <ul className="max-h-48 divide-y divide-border overflow-y-auto">
            {history.map((entry, index) => (
              <HistoryRow key={`${entry.timestamp}-${index}`} entry={entry} />
            ))}
          </ul>
        ) : (
          <p>{t("proxyCheck.historyEmpty")}</p>
        )}
      </section>
      <Button
        size="sm"
        variant="secondary"
        disabled={checking || disabled}
        onClick={() => void onCheck()}
      >
        {t("proxyCheck.tooltipDefault")}
      </Button>
    </>
  );
}
