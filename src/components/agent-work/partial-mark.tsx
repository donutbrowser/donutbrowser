import { usePartialText } from "@/components/agent-work/use-partial-text";
import type { partialReason } from "@/lib/agent-work";
import { cn } from "@/lib/utils";

/** The short mark over an answer that is not complete. */
export function PartialMark({
  ended,
  className,
}: {
  ended: Parameters<typeof partialReason>[0];
  className?: string;
}) {
  const text = usePartialText();
  return (
    <p
      data-slot="agent-partial"
      className={cn("text-sm text-warning-text", className)}
    >
      {text(ended)}
    </p>
  );
}
