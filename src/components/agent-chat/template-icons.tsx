import { createElement, type SVGProps } from "react";
import { LuBookmark } from "react-icons/lu";
import type { AgentTemplate } from "@/lib/agent-templates";
import { cn } from "@/lib/utils";
import lineShapes from "../../../templates/lines.json";
import markShapes from "../../../templates/marks.json";

type Shape = readonly [tag: string, attributes: Readonly<SVGProps<SVGElement>>];

/** The mark of a site. Without a color it brings its own colors. */
interface Mark {
  name: string;
  /** The `viewBox`. */
  box: string;
  shapes: Shape[];
  color?: string;
  /** The ground on which the color is lost: there it takes the text's color. */
  ink?: "dark" | "light";
  /** Width by height, for a mark that is a word. */
  wide?: number;
}

const MARKS = markShapes as unknown as Readonly<Record<string, Mark>>;
const LINES = lineShapes as unknown as Readonly<Record<string, Shape[]>>;

const SIZE = 16;
const WIDEST = 1.9;

const draw = (shapes: readonly Shape[]) =>
  shapes.map(([tag, attributes], index) =>
    // The shapes of an icon never change their order.
    createElement(tag, { key: index, ...attributes }),
  );

function MarkIcon({ mark }: { mark: Mark }) {
  const width = SIZE * (mark.wide ? WIDEST : 1);
  return (
    <svg
      width={width}
      height={mark.wide ? width / mark.wide : SIZE}
      viewBox={mark.box}
      fill={mark.color ? "currentColor" : undefined}
      style={{ "--mark": mark.color } as React.CSSProperties}
      className={cn(
        "shrink-0",
        mark.ink === "dark"
          ? "text-(--mark) dark:text-foreground"
          : mark.ink === "light"
            ? "text-foreground dark:text-(--mark)"
            : "text-(--mark)",
      )}
      aria-hidden="true"
    >
      {draw(mark.shapes)}
    </svg>
  );
}

/** The marks of the sites a template works on, else its own line icon. */
export function TemplateIcons({
  template,
}: {
  template: Pick<AgentTemplate, "marks" | "icon">;
}) {
  const marks = template.marks.map((id) => MARKS[id]);
  const line = template.icon ? LINES[template.icon] : undefined;
  if (marks.length > 0) {
    return (
      <span
        role="img"
        data-slot="template-icons"
        aria-label={marks.map((mark) => mark.name).join(", ")}
        className="flex h-4 shrink-0 items-center gap-1.5"
      >
        {marks.map((mark) => (
          <MarkIcon key={mark.name} mark={mark} />
        ))}
      </span>
    );
  }
  return (
    <span
      data-slot="template-icons"
      className="flex h-4 shrink-0 items-center text-muted-foreground"
      aria-hidden="true"
    >
      {line ? (
        <svg
          width={SIZE}
          height={SIZE}
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          strokeWidth={2}
          strokeLinecap="round"
          strokeLinejoin="round"
          aria-hidden="true"
        >
          {draw(line)}
        </svg>
      ) : (
        <LuBookmark className="size-4" />
      )}
    </span>
  );
}
