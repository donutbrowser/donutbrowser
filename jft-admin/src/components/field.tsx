import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { Label } from "@/components/ui/label";
import { cn } from "@/lib/utils";

/** A labelled form control with its validation message (a `validation.` key). */
export function Field({
  label,
  htmlFor,
  error,
  hint,
  children,
  className,
}: {
  label: string;
  htmlFor: string;
  error?: string;
  hint?: string;
  children: ReactNode;
  className?: string;
}) {
  const { t, i18n } = useTranslation();
  const message = error
    ? i18n.exists(`validation.${error}`)
      ? t(`validation.${error}`)
      : t("validation.invalid")
    : null;
  return (
    <div className={cn("grid content-start gap-1.5", className)}>
      <Label htmlFor={htmlFor}>{label}</Label>
      {children}
      {message ? (
        <p
          className="text-destructive text-xs"
          role="alert"
          id={`${htmlFor}-error`}
        >
          {message}
        </p>
      ) : hint ? (
        <p className="text-muted-foreground text-xs">{hint}</p>
      ) : null}
    </div>
  );
}
