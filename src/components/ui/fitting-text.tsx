import { type HTMLAttributes, useLayoutEffect, useRef, useState } from "react";
import { cn } from "@/lib/utils";

/**
 * The padding, a gap to what stands beside it, and what digits of one width
 * and rounding add to a measured text.
 */
const SPARE_PX = 16;

let ruler: CanvasRenderingContext2D | null = null;

function widthOf(text: string, font: string): number {
  ruler ??= document.createElement("canvas").getContext("2d");
  if (!ruler) return 0;
  ruler.font = font;
  return ruler.measureText(text).width;
}

/**
 * The longest of some texts that has room, and no text when none has. It takes
 * the room that the others in its row leave, so it never moves them. A screen
 * reader always gets the first text.
 */
export function FittingText({
  texts,
  className,
  ...rest
}: {
  /** The same thing in fewer and fewer words. */
  texts: readonly string[];
} & HTMLAttributes<HTMLSpanElement>) {
  const place = useRef<HTMLSpanElement | null>(null);
  const [shown, setShown] = useState(0);
  const all = texts.join("\n");

  useLayoutEffect(() => {
    const element = place.current;
    if (!element) return;
    const fit = () => {
      // `font` is empty when the digits have one width, so take its parts.
      const { fontWeight, fontSize, fontFamily } = getComputedStyle(element);
      const font = `${fontWeight} ${fontSize} ${fontFamily}`;
      const room = element.clientWidth - SPARE_PX;
      setShown(all.split("\n").findIndex((text) => widthOf(text, font) < room));
    };
    fit();
    const observer = new ResizeObserver(fit);
    observer.observe(element);
    return () => observer.disconnect();
  }, [all]);

  return (
    <span
      ref={place}
      className={cn("flex h-8 min-w-0 flex-1 items-center", className)}
      {...rest}
    >
      {shown > 0 && (
        <span aria-hidden="true" className="whitespace-nowrap">
          {texts[shown]}
        </span>
      )}
      <span className={shown === 0 ? "whitespace-nowrap" : "sr-only"}>
        {texts[0]}
      </span>
    </span>
  );
}
