import { invoke } from "@tauri-apps/api/core";
import type { KeyboardEvent, PointerEvent } from "react";
import { useEffect, useRef } from "react";
import { FOCUS_RING } from "@/components/ui/focus-ring";
import type { LiveFrame } from "@/hooks/use-live-views";
import { isMacOS } from "@/lib/platform";
import { cn } from "@/lib/utils";

/** Mouse buttons as `PointerEvent.button` numbers them. */
const BUTTONS = ["left", "middle", "right", "back", "forward"];
/** A press this close to the last one, in time and place, adds to its count. */
const MULTI_CLICK_MS = 500;
const MULTI_CLICK_PX = 4;
/** Editing commands a Cmd shortcut runs on macOS; a key event alone does not. */
const MAC_COMMANDS: Record<string, string> = {
  a: "selectAll",
  c: "copy",
  x: "cut",
  z: "undo",
};

type Modified = Pick<
  KeyboardEvent,
  "altKey" | "ctrlKey" | "metaKey" | "shiftKey"
>;

/** Modifier bits as the browser's input domain numbers them. */
function modifiers(event: Modified): number {
  return (
    (event.altKey ? 1 : 0) |
    (event.ctrlKey ? 2 : 0) |
    (event.metaKey ? 4 : 0) |
    (event.shiftKey ? 8 : 0)
  );
}

function macCommands(event: KeyboardEvent): string[] {
  if (!isMacOS() || !event.metaKey) return [];
  const key = event.key.toLowerCase();
  if (key === "z" && event.shiftKey) return ["redo"];
  const command = MAC_COMMANDS[key];
  return command ? [command] : [];
}

/**
 * A profile's page, live, to use from here: the pointer, the wheel and the
 * keys go to the page while the picture has the focus. A paste goes as typed
 * text. The picture is the page's viewport, so a point on it is the same
 * point on the page.
 */
export function LiveWindow({
  profileId,
  frame,
  label,
}: {
  profileId: string;
  frame: LiveFrame | undefined;
  /** Names the page for assistive technology. */
  label: string;
}) {
  const surface = useRef<HTMLTextAreaElement>(null);
  const keysDown = useRef(new Set<string>());
  const lastPress = useRef({ at: 0, x: 0, y: 0, count: 0 });
  const queuedMove = useRef<PointerEvent<HTMLTextAreaElement> | null>(null);

  const send = (input: object) => {
    void invoke("live_view_input", { profileId, input }).catch(() => {});
  };
  const point = (event: { clientX: number; clientY: number }) => {
    const rect = surface.current?.getBoundingClientRect();
    if (!rect || rect.width === 0 || rect.height === 0) return { x: 0, y: 0 };
    return {
      x: (event.clientX - rect.left) / rect.width,
      y: (event.clientY - rect.top) / rect.height,
    };
  };

  // A wheel listener React adds is passive and cannot keep the app from
  // scrolling.
  useEffect(() => {
    const element = surface.current;
    if (!element) return;
    const onWheel = (event: WheelEvent) => {
      event.preventDefault();
      const scale = event.deltaMode === 1 ? 16 : 1;
      send({
        kind: "wheel",
        ...point(event),
        deltaX: event.deltaX * scale,
        deltaY: event.deltaY * scale,
        modifiers: modifiers(event),
      });
    };
    element.addEventListener("wheel", onWheel, { passive: false });
    return () => element.removeEventListener("wheel", onWheel);
  });

  const mouse = (
    action: "move" | "down" | "up",
    event: PointerEvent<HTMLTextAreaElement>,
    clickCount: number,
  ) =>
    send({
      kind: "mouse",
      action,
      ...point(event),
      button: action === "move" ? "none" : (BUTTONS[event.button] ?? "none"),
      buttons: event.buttons,
      clickCount,
      modifiers: modifiers(event),
    });

  const onPointerDown = (event: PointerEvent<HTMLTextAreaElement>) => {
    event.preventDefault();
    surface.current?.focus();
    event.currentTarget.setPointerCapture(event.pointerId);
    const last = lastPress.current;
    const near =
      Math.abs(event.clientX - last.x) <= MULTI_CLICK_PX &&
      Math.abs(event.clientY - last.y) <= MULTI_CLICK_PX;
    const count =
      near && event.timeStamp - last.at <= MULTI_CLICK_MS ? last.count + 1 : 1;
    lastPress.current = {
      at: event.timeStamp,
      x: event.clientX,
      y: event.clientY,
      count,
    };
    mouse("down", event, count);
  };

  const onPointerMove = (event: PointerEvent<HTMLTextAreaElement>) => {
    const pending = queuedMove.current !== null;
    queuedMove.current = event;
    if (pending) return;
    requestAnimationFrame(() => {
      const latest = queuedMove.current;
      queuedMove.current = null;
      if (latest) mouse("move", latest, 0);
    });
  };

  const onKey = (action: "down" | "up", event: KeyboardEvent) => {
    const paste =
      (isMacOS() ? event.metaKey : event.ctrlKey) &&
      event.key.toLowerCase() === "v";
    // The paste itself arrives as a paste event, with the copied text.
    if (paste) return;
    event.preventDefault();
    event.stopPropagation();
    if (action === "up" && !keysDown.current.delete(event.code)) return;
    if (action === "down") keysDown.current.add(event.code);
    send({
      kind: "key",
      action,
      key: event.key,
      code: event.code,
      text:
        event.key === "Enter"
          ? "\r"
          : event.key.length === 1
            ? event.key
            : undefined,
      keyCode: event.keyCode,
      modifiers: modifiers(event),
      commands: action === "down" ? macCommands(event) : [],
    });
  };

  return (
    <div className="relative mx-auto w-fit max-w-full">
      {frame ? (
        <img
          src={frame.image}
          alt=""
          draggable={false}
          className="block max-h-[calc(100vh-11rem)] w-auto max-w-full rounded-xl"
        />
      ) : (
        <span className="block aspect-[16/10] w-[min(64rem,100%)] animate-pulse rounded-xl bg-foreground/5 motion-reduce:animate-none" />
      )}
      <textarea
        ref={surface}
        data-slot="live-window"
        aria-label={label}
        value=""
        onChange={() => {}}
        spellCheck={false}
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={(event) => mouse("up", event, lastPress.current.count)}
        onContextMenu={(event) => event.preventDefault()}
        onKeyDown={(event) => onKey("down", event)}
        onKeyUp={(event) => onKey("up", event)}
        onBlur={() => keysDown.current.clear()}
        onPaste={(event) => {
          event.preventDefault();
          const text = event.clipboardData.getData("text/plain");
          if (text) send({ kind: "text", text });
        }}
        className={cn(
          "absolute inset-0 size-full cursor-default resize-none overflow-hidden rounded-xl bg-transparent text-transparent caret-transparent outline-none",
          FOCUS_RING,
        )}
      />
    </div>
  );
}
