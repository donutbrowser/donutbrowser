import { useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import {
  CODE_DIGITS,
  CODE_SLOT,
  CODE_WANTED_TOAST,
  type CodeOwner,
  codeDigits,
  enterAccessCode,
} from "@/lib/access";
import { translateBackendError } from "@/lib/backend-errors";
import { dismissToast, showSuccessToast } from "@/lib/toast-utils";

/**
 * The digits that a browser, an agent or another computer shows. What they
 * belong to is found from the digits, so the person does not say it.
 */
export function AccessCodeField({ onEntered }: { onEntered: () => void }) {
  const { t } = useTranslation();
  const codeId = useId();
  const noteId = useId();
  const field = useRef<HTMLInputElement>(null);
  const [code, setCode] = useState("");
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    dismissToast(CODE_WANTED_TOAST);
    field.current?.focus();
  }, []);

  const said = ({ who, name }: CodeOwner) => {
    if (who === "computer") return t("integrations.access.computerAllowed");
    const shown = name ?? t("integrations.access.browser");
    return who === "browser"
      ? t("integrations.access.browserAllowed", { name: shown })
      : t("integrations.access.agentAllowed", { name: shown });
  };

  const enter = async (digits: string) => {
    setBusy(true);
    setProblem(null);
    try {
      showSuccessToast(said(await enterAccessCode(digits)));
      onEntered();
    } catch (error) {
      setProblem(translateBackendError(t, error));
      field.current?.focus();
    } finally {
      setCode("");
      setBusy(false);
    }
  };

  const type = (text: string) => {
    const digits = codeDigits(text);
    setCode(digits);
    if (digits) setProblem(null);
    if (digits.length === CODE_DIGITS && !busy) void enter(digits);
  };

  return (
    <div className="flex flex-col gap-1.5 pt-4 @md:pl-7.5">
      <Label htmlFor={codeId} className="text-sm font-medium">
        {t("integrations.access.codeLabel")}
      </Label>
      <Input
        ref={field}
        id={codeId}
        data-slot={CODE_SLOT}
        value={code}
        inputMode="numeric"
        autoComplete="off"
        placeholder="000000"
        aria-describedby={noteId}
        aria-invalid={problem !== null}
        readOnly={busy}
        className="h-11 w-44 font-mono text-xl tracking-[0.2em] tabular-nums"
        onChange={(event) => {
          type(event.target.value);
        }}
      />
      <p
        id={noteId}
        aria-live="polite"
        className={
          problem
            ? "text-xs text-destructive-text"
            : "text-xs text-muted-foreground"
        }
      >
        {problem ?? t("integrations.access.codeHint")}
      </p>
    </div>
  );
}
