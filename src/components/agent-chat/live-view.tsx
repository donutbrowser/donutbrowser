import { AnimatePresence, motion } from "motion/react";
import type { ReactNode } from "react";
import { LuAppWindow } from "react-icons/lu";
import { useMotionAllowed } from "@/hooks/use-motion-allowed";
import { MOTION_DURATION, MOTION_EASE_OUT } from "@/lib/motion";
import { cn } from "@/lib/utils";

/** A line that crossfades when its text changes, in place. */
export function LiveLine({
  text,
  className,
}: {
  text: string;
  className?: string;
}) {
  const animate = useMotionAllowed();
  return (
    <span className={cn("relative block h-4 overflow-hidden", className)}>
      <AnimatePresence initial={false}>
        <motion.span
          key={text}
          initial={animate ? { opacity: 0, y: 3 } : false}
          animate={{ opacity: 1, y: 0 }}
          exit={animate ? { opacity: 0, y: -3 } : { opacity: 0 }}
          transition={
            animate
              ? { duration: MOTION_DURATION.slow, ease: MOTION_EASE_OUT }
              : { duration: 0 }
          }
          className="absolute inset-0 truncate leading-4"
        >
          {text}
        </motion.span>
      </AnimatePresence>
    </span>
  );
}

/** The picture of a profile's window, or a quiet mark until one comes. */
export function LiveFrame({
  image,
  mark,
  className,
}: {
  image: string | undefined;
  /** What shows in place of a picture; a window icon by default. */
  mark?: ReactNode;
  className?: string;
}) {
  return (
    <span
      className={cn(
        "relative grid place-items-center overflow-hidden bg-foreground/5",
        className,
      )}
    >
      {image ? (
        <img
          src={image}
          alt=""
          className="absolute inset-1 size-[calc(100%-0.5rem)] rounded-lg object-cover object-top"
        />
      ) : (
        (mark ?? (
          <LuAppWindow
            className="size-5 text-muted-foreground"
            aria-hidden="true"
          />
        ))
      )}
    </span>
  );
}
