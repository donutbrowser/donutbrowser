import { type HTMLAttributes, type RefObject, useRef } from "react";
import { useScrollFade } from "@/hooks/use-scroll-fade";
import { cn } from "@/lib/utils";

export type FadingScrollAreaProps = HTMLAttributes<HTMLDivElement> & {
  /** The scroll container, for a caller that measures or scrolls it. */
  ref?: RefObject<HTMLDivElement | null>;
};

/**
 * Scrollable container with top/bottom fade overlays. The fades only become
 * visible when the matching direction is actually scrollable. Use in place
 * of `<div className="max-h-[...] overflow-auto rounded-md border">` for
 * lists that should match the borderless aesthetic of the profile table.
 */
export function FadingScrollArea({
  className,
  children,
  ref,
  ...props
}: FadingScrollAreaProps) {
  const ownRef = useRef<HTMLDivElement>(null);
  const scrollRef = ref ?? ownRef;
  useScrollFade(scrollRef);

  return (
    <div
      ref={scrollRef}
      className={cn("scroll-fade overflow-y-auto", className)}
      {...props}
    >
      {children}
    </div>
  );
}
