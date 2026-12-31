import { LuCheck } from "react-icons/lu";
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

/** The mark of the chosen entry of a list. It keeps its room, so no name moves. */
export function PickMark({ on = false }: { on?: boolean }) {
  return (
    <span
      aria-hidden="true"
      className="grid size-3.5 shrink-0 place-items-center"
    >
      {on && <LuCheck className="size-3.5" />}
    </span>
  );
}
