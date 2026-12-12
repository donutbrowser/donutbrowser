import { cn } from "@/lib/utils";

/**
 * An unset value in a row. A faint dash keeps a long table calm; the
 * label stays for screen readers, and an editable cell names its action
 * while the pointer is over it.
 */
export function EmptyCellValue({
  label,
  hint,
}: {
  label: string;
  hint?: string | null;
}) {
  return (
    <span className="flex min-w-0 flex-1 truncate text-sm text-muted-foreground">
      <span
        aria-hidden="true"
        className={cn("opacity-50", hint && "group-hover/cell:hidden")}
      >
        —
      </span>
      {hint && (
        <span
          aria-hidden="true"
          className="hidden truncate group-hover/cell:inline"
        >
          {hint}
        </span>
      )}
      <span className="sr-only">{label}</span>
    </span>
  );
}

/** Names an editable cell's control for screen readers: "Tags for X: ". */
export function CellLabel({ text }: { text: string }) {
  return <span className="sr-only">{`${text}: `}</span>;
}
