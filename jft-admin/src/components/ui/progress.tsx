import { cn } from "@/lib/utils";

/** A plain meter: `value` from 0 to 100. */
function Progress({
  value,
  className,
  label,
}: {
  value: number;
  className?: string;
  label: string;
}) {
  const clamped = Math.max(0, Math.min(100, value));
  return (
    <div
      role="meter"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={Math.round(clamped)}
      className={cn(
        "bg-muted h-2 w-full overflow-hidden rounded-full",
        className,
      )}
    >
      <div
        className={cn(
          "h-full rounded-full transition-all",
          clamped >= 90
            ? "bg-destructive"
            : clamped >= 75
              ? "bg-warning"
              : "bg-primary",
        )}
        style={{ width: `${clamped}%` }}
      />
    </div>
  );
}

export { Progress };
