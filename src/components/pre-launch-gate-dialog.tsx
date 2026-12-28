import type { TFunction } from "i18next";
import { type ReactNode, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { LuTriangleAlert } from "react-icons/lu";
import { Checkbox } from "@/components/ui/checkbox";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Label } from "@/components/ui/label";
import { translateBackendError } from "@/lib/backend-errors";
import { formatTimeAgo } from "@/lib/relative-time";
import { cn } from "@/lib/utils";
import type {
  ConsistencyResult,
  DetectedVpnExtension,
  ExtensionScanState,
  RouteUnreachable,
  SharedExit,
} from "@/types";
import { RippleButton } from "./ui/ripple";

export interface GateFindings {
  /// Extensions that could reroute traffic. A warning: the user may proceed.
  vpnExtensions: DetectedVpnExtension[];
  scanState: ExtensionScanState;
  /// A measured exit/fingerprint mismatch. A block: the browser has not started.
  fingerprint: ConsistencyResult | null;
  /// An extension holds the proxy permission, so the exit measurement may not
  /// describe the route the browser takes. A caveat on the block, not a waiver.
  measurementUnreliable: boolean;
  /// Dimensions nothing will compare, because the fingerprint declares no value
  /// of its own. Reported so a launch that verified nothing does not read as a
  /// launch that verified everything. Never a block.
  unverified: string[];
  /// The proxy or VPN did not answer a check just now. A warning: the user
  /// may launch anyway.
  routeUnreachable?: RouteUnreachable | null;
  /// The profile has no proxy or VPN and the person asked to be asked first.
  routeMissing?: boolean;
  /// Other profiles with the exit IP of this one. A warning, and only when the
  /// person turned it on.
  sharedExits?: SharedExit[];
}

export interface GateDecision {
  /// `match` moves the profile's location to the measured exit first, then
  /// launches.
  action: "cancel" | "launch" | "match";
  ackFingerprint: boolean;
  ackExtensionKeys: string[];
  /// Profiles that may share an exit IP with this one from now on.
  ackSharedExitProfiles: string[];
  applyToRemaining: boolean;
}

interface PreLaunchGateDialogProps {
  isOpen: boolean;
  profileName: string;
  /// Identifies this specific request, so state resets even when one gate
  /// replaces another without the dialog ever closing.
  requestId: number;
  findings: GateFindings | null;
  /// How many further profiles are queued behind this one; >0 offers to apply
  /// the same decision to all of them.
  remainingCount: number;
  /// The single exit route. Every path out of this dialog calls it exactly
  /// once, so a caller awaiting a decision can never be left hanging.
  onResult: (decision: GateDecision) => void;
}

/// Everything the user can change while one gate is on screen, stamped with
/// the gate it belongs to.
interface GateAnswerState {
  requestId: number;
  ackFingerprint: boolean;
  ackExtensions: boolean;
  ackSharedExits: boolean;
  applyToRemaining: boolean;
  decided: boolean;
}

/// How long after a decision the footer stops accepting another one. Long
/// enough that a double-click cannot answer the gate promoted by its first
/// half, short enough that nobody deliberately answering two queued gates in a
/// row notices it.
const DECISION_COOLDOWN_MS = 500;

function answersFor(requestId: number): GateAnswerState {
  return {
    requestId,
    ackFingerprint: false,
    ackExtensions: false,
    ackSharedExits: false,
    applyToRemaining: false,
    decided: false,
  };
}

function ExtensionEntry({ extension }: { extension: DetectedVpnExtension }) {
  const { t } = useTranslation();
  const capability = t(
    extension.confidence === "confirmed"
      ? "prelaunchGate.vpnExtensionConfirmed"
      : extension.confidence === "likely"
        ? "prelaunchGate.vpnExtensionLikely"
        : "prelaunchGate.vpnExtensionCapability",
  );
  const source = t(
    extension.source === "donut"
      ? "prelaunchGate.sourceDonut"
      : "prelaunchGate.sourceBrowser",
  );

  return (
    <li className="text-xs">
      <span className="font-medium text-foreground">{extension.name}</span>
      <span>
        {/* A version-less manifest is legal, and interpolating an empty string
            into the one template left a doubled space before the colon. */}
        {extension.version
          ? t("prelaunchGate.vpnExtensionEntry", {
              version: extension.version,
              capability,
              source,
            })
          : t("prelaunchGate.vpnExtensionEntryNoVersion", {
              capability,
              source,
            })}
      </span>
    </li>
  );
}

function GateCheckbox({
  id,
  checked,
  onChange,
  label,
}: {
  id: string;
  checked: boolean;
  onChange: (checked: boolean) => void;
  label: string;
}) {
  return (
    <div className="flex items-center gap-2">
      <Checkbox
        id={id}
        checked={checked}
        onCheckedChange={(next) => onChange(next === true)}
      />
      <Label htmlFor={id} className="text-xs font-normal">
        {label}
      </Label>
    </div>
  );
}

/** What is known about one profile with the same exit, in one sentence. */
export function sharedExitText(
  t: TFunction,
  shared: SharedExit,
  language: string,
): string {
  const name = shared.profile_name;
  if (shared.evidence === "same_route") {
    return t("prelaunchGate.sharedExitSameRoute", { name });
  }
  if (shared.evidence === "now" || shared.measured_at === null) {
    return t("prelaunchGate.sharedExitNow", { name });
  }
  // At least a minute, so the sentence never says "used … now".
  const now = Math.floor(Date.now() / 1000);
  const time = formatTimeAgo(
    Math.min(shared.measured_at, now - 60),
    now,
    language,
  );
  return shared.evidence === "open"
    ? t("prelaunchGate.sharedExitOpen", { name, time })
    : t("prelaunchGate.sharedExitEarlier", { name, time });
}

/** One group of findings: a tinted block, never a frame. */
function Finding({
  heading,
  tone = "plain",
  children,
  ...props
}: {
  heading: string;
  tone?: "plain" | "warning";
  children: ReactNode;
  "data-slot"?: string;
}) {
  return (
    <section
      className={cn(
        "space-y-1.5 rounded-lg p-3 text-xs text-muted-foreground",
        tone === "warning" ? "bg-warning/10" : "bg-foreground/5",
      )}
      {...props}
    >
      <h3 className="text-sm font-medium text-foreground">{heading}</h3>
      {children}
    </section>
  );
}

/** A country or language code as its name in the app's language. */
function nameOfCode(
  type: "region" | "language",
  code: string | null,
  locale: string,
): string | null {
  if (!code) return null;
  try {
    return new Intl.DisplayNames([locale], { type }).of(code) ?? code;
  } catch {
    return code;
  }
}

/** What the connection and the profile say, side by side. */
function MismatchTable({ result }: { result: ConsistencyResult }) {
  const { t, i18n } = useTranslation();
  const rows = [
    {
      id: "timezone",
      label: t("prelaunchGate.timezone"),
      exit: result.exit_timezone,
      profile: result.fingerprint_timezone,
    },
    {
      id: "language",
      label: t("prelaunchGate.language"),
      exit: nameOfCode("region", result.exit_country_code, i18n.language),
      profile: nameOfCode(
        "language",
        result.fingerprint_language,
        i18n.language,
      ),
    },
  ].filter((row) => result.mismatches.includes(row.id));

  return (
    <table
      data-slot="gate-mismatch"
      className="w-full rounded-lg bg-foreground/5 text-left text-xs"
    >
      <thead className="text-muted-foreground">
        <tr>
          <td className="p-3 pb-1" />
          <th scope="col" className="p-3 pb-1 font-normal">
            {t("prelaunchGate.connection")}
          </th>
          <th scope="col" className="p-3 pb-1 font-normal">
            {t("prelaunchGate.profile")}
          </th>
        </tr>
      </thead>
      <tbody>
        {rows.map((row) => (
          <tr key={row.id} className="last:*:pb-3">
            <th
              scope="row"
              className="px-3 py-1 font-normal text-muted-foreground"
            >
              {row.label}
            </th>
            <td className="px-3 py-1 text-sm font-medium break-words">
              {row.exit ?? "?"}
            </td>
            <td className="px-3 py-1 text-sm font-medium break-words">
              {row.profile ?? "?"}
            </td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}

export function PreLaunchGateDialog({
  isOpen,
  profileName,
  requestId,
  findings,
  remainingCount,
  onResult,
}: PreLaunchGateDialogProps) {
  const { t, i18n } = useTranslation();
  // All mutable state is stamped with the request it belongs to, and anything
  // stamped with an older request is ignored rather than reset. The dialog
  // never unmounts and a queued gate promotes the next profile without ever
  // closing it, so state carried across that boundary would tick a checkbox
  // for a profile the user never saw — and `decided` carried across it left
  // every button disabled on a dialog that also refused Escape, which is the
  // freeze this shape exists to make unrepresentable.
  //
  // Deliberately not an effect keyed on `requestId`: a reset effect whose body
  // reads none of its dependencies is exactly what a lint autofix reduces to
  // `[]`, and that is how the freeze shipped.
  const [state, setState] = useState<GateAnswerState>(() => answersFor(0));
  const answers = state.requestId === requestId ? state : answersFor(requestId);

  const patch = (next: Partial<GateAnswerState>) => {
    setState((prev) => ({
      ...(prev.requestId === requestId ? prev : answersFor(requestId)),
      ...next,
      requestId,
    }));
  };
  const {
    ackFingerprint,
    ackExtensions,
    ackSharedExits,
    applyToRemaining,
    decided,
  } = answers;

  const fingerprint = findings?.fingerprint ?? null;
  const extensions = findings?.vpnExtensions ?? [];
  const route = findings?.routeUnreachable ?? null;
  const sharedExits = findings?.sharedExits ?? [];
  // Two different claims, kept visually apart. The first names extensions as
  // VPN/proxy tools; the second says only that an extension holds Chromium's
  // proxy permission, which a download manager needs to route its own
  // transfers and which says nothing about what the extension is.
  const vpnExtensions = extensions.filter((e) => e.confidence !== "capability");
  const proxyCapableExtensions = extensions.filter(
    (e) => e.confidence === "capability",
  );
  const canMatch = Boolean(fingerprint?.exit_ip);
  const isBlocked = fingerprint !== null;
  // What nothing compared. A measured result is authoritative about that, so it
  // wins over the local prediction whenever the gate got as far as measuring.
  const unverified = fingerprint
    ? fingerprint.unverified
    : (findings?.unverified ?? []);

  // Two guards, because answering a gate promotes the next one into the same
  // DOM node rather than closing the dialog. The ref settles one gate exactly
  // once even if two clicks land in the same React batch; the cooldown stops
  // the second half of a double-click from answering a dialog that appeared
  // between the two clicks and that nobody has read.
  const decidedRef = useRef<number | null>(null);
  const lastDecisionAtRef = useRef(Number.NEGATIVE_INFINITY);

  const decide = (action: GateDecision["action"]) => {
    if (decided || decidedRef.current === requestId) {
      return;
    }
    const now = performance.now();
    if (now - lastDecisionAtRef.current < DECISION_COOLDOWN_MS) {
      return;
    }
    decidedRef.current = requestId;
    // Only while another gate takes this one's place. After the last one the
    // dialog closes, and the next launch's dialog must answer its first click.
    lastDecisionAtRef.current =
      remainingCount > 0 ? now : Number.NEGATIVE_INFINITY;
    patch({ decided: true });
    onResult({
      action,
      ackFingerprint: ackFingerprint && isBlocked,
      ackExtensionKeys: ackExtensions ? extensions.map((e) => e.key) : [],
      ackSharedExitProfiles: ackSharedExits
        ? sharedExits.map((shared) => shared.profile_id)
        : [],
      applyToRemaining,
    });
  };

  // Only with extensions on the list: it says what that list can be missing.
  const scanNotice = (() => {
    if (extensions.length === 0) return null;
    switch (findings?.scanState) {
      case "encrypted":
        return t("prelaunchGate.scanIncompleteEncrypted");
      case "ephemeral":
      case "missing":
        return t("prelaunchGate.scanIncompleteEmpty");
      case "partial":
        return t("prelaunchGate.scanIncompletePartial");
      default:
        return null;
    }
  })();

  return (
    // Dismissible on purpose: cancelling is the safe outcome, so every way out
    // of this dialog — Escape, the close X, a click outside — resolves the
    // waiting launch as "don't start". A gate that can only be answered by two
    // buttons is one disabled button away from trapping the whole app.
    <Dialog
      open={isOpen}
      onOpenChange={(open) => {
        if (!open) {
          decide("cancel");
        }
      }}
    >
      <DialogContent className="sm:max-w-md">
        <DialogHeader>
          <DialogTitle className="flex items-center gap-2 leading-snug">
            <LuTriangleAlert className="size-5 shrink-0 text-warning-text" />
            {isBlocked
              ? t("prelaunchGate.titleBlocked")
              : t("prelaunchGate.titleWarning")}
          </DialogTitle>
          <DialogDescription className="truncate">
            {profileName}
          </DialogDescription>
        </DialogHeader>

        <div className="space-y-3 text-sm">
          {fingerprint && (
            <>
              <MismatchTable result={fingerprint} />
              <p className="text-xs text-pretty text-muted-foreground">
                {t("prelaunchGate.mismatchRisk")}
                {canMatch && ` ${t("prelaunchGate.matchHint")}`}
              </p>
            </>
          )}

          {findings?.routeMissing && (
            <Finding
              data-slot="gate-route-missing"
              heading={t("prelaunchGate.routeMissingHeading")}
              tone="warning"
            >
              <p>{t("prelaunchGate.routeMissingBody")}</p>
            </Finding>
          )}

          {route && (
            <Finding
              data-slot="gate-route-unreachable"
              heading={
                route.kind === "vpn"
                  ? t("prelaunchGate.routeVpnHeading")
                  : t("prelaunchGate.routeProxyHeading")
              }
              tone="warning"
            >
              <p>
                {translateBackendError(t, JSON.stringify({ code: route.code }))}
              </p>
              <p>{t("prelaunchGate.routeExplainer")}</p>
            </Finding>
          )}

          {sharedExits.length > 0 && (
            <Finding
              data-slot="gate-shared-exit"
              heading={t("prelaunchGate.sharedExitHeading")}
              tone="warning"
            >
              <ul className="max-h-32 space-y-1 overflow-y-auto">
                {sharedExits.map((shared) => (
                  <li
                    key={shared.profile_id}
                    className="break-words text-foreground"
                  >
                    {sharedExitText(t, shared, i18n.language)}
                  </li>
                ))}
              </ul>
              <p>{t("prelaunchGate.sharedExitExplainer")}</p>
            </Finding>
          )}

          {vpnExtensions.length > 0 && (
            <Finding
              heading={t("prelaunchGate.vpnExtensionHeading")}
              tone="warning"
            >
              <ul className="space-y-1">
                {vpnExtensions.map((ext) => (
                  <ExtensionEntry key={ext.key} extension={ext} />
                ))}
              </ul>
              <p>{t("prelaunchGate.vpnExtensionExplainer")}</p>
            </Finding>
          )}

          {proxyCapableExtensions.length > 0 && (
            <Finding heading={t("prelaunchGate.proxyCapableHeading")}>
              <ul className="space-y-1">
                {proxyCapableExtensions.map((ext) => (
                  <ExtensionEntry key={ext.key} extension={ext} />
                ))}
              </ul>
              <p>{t("prelaunchGate.proxyCapableIntro")}</p>
            </Finding>
          )}

          {/* What the check could not compare, or may have measured wrong. */}
          {[
            isBlocked && findings?.measurementUnreliable
              ? t("prelaunchGate.measurementUnreliable")
              : null,
            unverified.includes("timezone")
              ? t("prelaunchGate.exitUnverifiedTimezone")
              : null,
            unverified.includes("language")
              ? t("prelaunchGate.exitUnverifiedLanguage")
              : null,
            scanNotice,
          ]
            .filter((note) => note !== null)
            .map((note) => (
              <p
                key={note}
                className="text-xs text-pretty text-muted-foreground"
              >
                {note}
              </p>
            ))}

          <div className="space-y-2 empty:hidden">
            {isBlocked && (
              <GateCheckbox
                id="gate-ack-fingerprint"
                checked={ackFingerprint}
                onChange={(checked) => patch({ ackFingerprint: checked })}
                label={t("prelaunchGate.dontBlockAgain")}
              />
            )}
            {extensions.length > 0 && (
              <GateCheckbox
                id="gate-ack-extensions"
                checked={ackExtensions}
                onChange={(checked) => patch({ ackExtensions: checked })}
                label={t("prelaunchGate.dontWarnExtensions")}
              />
            )}
            {sharedExits.length > 0 && (
              <GateCheckbox
                id="gate-ack-shared-exit"
                checked={ackSharedExits}
                onChange={(checked) => patch({ ackSharedExits: checked })}
                label={t("prelaunchGate.dontWarnSharedExit")}
              />
            )}
            {remainingCount > 0 && (
              <GateCheckbox
                id="gate-apply-remaining"
                checked={applyToRemaining}
                onChange={(checked) => patch({ applyToRemaining: checked })}
                label={t("prelaunchGate.applyToRemaining")}
              />
            )}
          </div>
        </div>

        {/* A grid, so a long translation never leaves one button alone on a
            second line. */}
        <DialogFooter className="grid grid-cols-2">
          {canMatch && (
            <RippleButton
              className="col-span-2"
              onClick={() => decide("match")}
              disabled={decided}
            >
              {t("prelaunchGate.matchAndLaunch")}
            </RippleButton>
          )}
          {/* Has the focus: a stray Enter must not start a browser or change a
              profile. Never disabled by `decided`: `decide` settles a gate
              once, and the control that ends the dialog safely must not be
              switched off by a stale flag. */}
          <RippleButton
            variant="soft"
            onClick={() => decide("cancel")}
            autoFocus
          >
            {t("common.buttons.cancel")}
          </RippleButton>
          <RippleButton
            variant={canMatch ? "soft" : "default"}
            onClick={() => decide("launch")}
            disabled={decided}
          >
            {t("prelaunchGate.launchAnyway")}
          </RippleButton>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
