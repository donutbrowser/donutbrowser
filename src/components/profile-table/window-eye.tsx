import { useEffect, useRef } from "react";
import { livenEye } from "@/components/profile-table/eye-life";
import { FOCUS_RING } from "@/components/ui/focus-ring";
import { cn } from "@/lib/utils";

/**
 * A running profile's eye beside its checkbox, in place of the browser icon.
 * It opens when the window does, blinks now and then, and a click brings the
 * window to the front.
 */
export function WindowEye({
  label,
  onShow,
  tabIndex,
  still = false,
}: {
  label: string;
  onShow: () => void;
  tabIndex?: number;
  /** For an eye that shows only under the pointer: it does not blink. */
  still?: boolean;
}) {
  const eye = useRef<SVGSVGElement | null>(null);
  useEffect(
    () => (still || !eye.current ? undefined : livenEye(eye.current)),
    [still],
  );
  return (
    <button
      type="button"
      data-slot="row-window-eye"
      aria-label={label}
      tabIndex={tabIndex}
      onClick={(event) => {
        event.stopPropagation();
        onShow();
      }}
      className={cn(
        "grid size-6 shrink-0 cursor-pointer place-items-center rounded-md text-foreground/70 transition-colors duration-150 hover:bg-foreground/5 hover:text-foreground",
        FOCUS_RING,
      )}
    >
      <svg
        ref={eye}
        viewBox="0 0 24 24"
        aria-hidden="true"
        className="eye-open size-4"
        fill="none"
        stroke="currentColor"
        strokeWidth={2}
        strokeLinecap="round"
        strokeLinejoin="round"
      >
        <g className="eye-lids">
          <path d="M2.06 12.35a1 1 0 0 1 0-.7 10.75 10.75 0 0 1 19.88 0 1 1 0 0 1 0 .7 10.75 10.75 0 0 1-19.88 0" />
          <circle className="eye-pupil" cx="12" cy="12" r="3" />
        </g>
      </svg>
    </button>
  );
}
