import { useEffect, useRef } from "react";
import { livePictures, useIsLive } from "@/hooks/use-live-pictures";
import type { LivePlace, LivePriority } from "@/lib/live-pictures";
import { cn } from "@/lib/utils";

/**
 * What a running profile's window shows, drawn into a canvas that fills the
 * parent. Clear until the first picture, which fades in. The last picture of
 * a window out of sight stays, a little dimmer.
 */
export function LivePicture({
  profileId,
  priority,
  fit = "cover",
}: {
  profileId: string;
  priority: LivePriority;
  /** `cover` crops from the bottom, `contain` shows the whole page. */
  fit?: "cover" | "contain";
}) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const place = useRef<LivePlace | null>(null);
  const wantedPriority = useRef(priority);
  const live = useIsLive(profileId);

  useEffect(() => {
    const element = canvas.current;
    if (!element) return;
    const mine: LivePlace = {
      priority: wantedPriority.current,
      width: 0,
      height: 0,
      onScreen: true,
      draw: (picture) => {
        const { naturalWidth: width, naturalHeight: height } = picture;
        if (element.width !== width) element.width = width;
        if (element.height !== height) element.height = height;
        element.getContext("2d", { alpha: false })?.drawImage(picture, 0, 0);
        element.dataset.live = "true";
      },
      clear: () => {
        delete element.dataset.live;
        // A canvas without pixels holds no memory.
        element.width = 0;
        element.height = 0;
      },
    };
    const measure = () => {
      const scale = window.devicePixelRatio || 1;
      mine.width = Math.round(element.clientWidth * scale);
      mine.height = Math.round(element.clientHeight * scale);
    };
    measure();
    const resized = new ResizeObserver(() => {
      measure();
      livePictures.changed();
    });
    resized.observe(element);
    const seen = new IntersectionObserver((entries) => {
      mine.onScreen = entries[entries.length - 1]?.isIntersecting ?? true;
      livePictures.changed();
    });
    seen.observe(element);
    place.current = mine;
    const remove = livePictures.add(profileId, mine);
    return () => {
      place.current = null;
      resized.disconnect();
      seen.disconnect();
      remove();
      mine.clear();
    };
  }, [profileId]);

  useEffect(() => {
    wantedPriority.current = priority;
    if (!place.current || place.current.priority === priority) return;
    place.current.priority = priority;
    livePictures.changed();
  }, [priority]);

  return (
    <span
      aria-hidden="true"
      className="pointer-events-none absolute inset-0 block overflow-hidden"
    >
      <canvas
        ref={canvas}
        width={0}
        height={0}
        data-slot="live-picture"
        data-resting={!live || undefined}
        className={cn(
          "block size-full object-top opacity-0 transition-[opacity,filter] duration-[450ms] ease-out motion-reduce:transition-none",
          "data-[live=true]:opacity-100 data-[resting=true]:brightness-75 data-[resting=true]:saturate-75",
          fit === "cover" ? "object-cover" : "object-contain",
          // The large view opens with the picture that the tile has already.
          priority === "open" && "transition-none",
        )}
      />
    </span>
  );
}
