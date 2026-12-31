import { cn } from "@/lib/utils";

/** Rings from above, in a row. The last one is as whole as its share. */
export function RingRow({
  value,
  large = false,
  className,
}: {
  /** How many rings, with a part of one. */
  value: number;
  large?: boolean;
  className?: string;
}) {
  const count = Math.max(1, Math.ceil(value - 0.05));
  return (
    <span
      aria-hidden="true"
      data-slot="ring-row"
      className={cn("flex flex-wrap gap-1", className)}
    >
      {Array.from({ length: count }, (_, i) => {
        const share = Math.min(1, Math.max(0.12, value - i));
        return (
          <span
            key={i}
            className={cn(
              "rounded-full border-foreground",
              large ? "size-6 border-[7.5px]" : "size-4 border-[5px]",
            )}
            style={
              share < 1
                ? {
                    maskImage: `conic-gradient(from 180deg, #000 ${share * 360}deg, transparent 0)`,
                  }
                : undefined
            }
          />
        );
      })}
    </span>
  );
}
