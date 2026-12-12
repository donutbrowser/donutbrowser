import { openUrl } from "@tauri-apps/plugin-opener";
import { type NoteInline, noteSummary, parseNote } from "@/lib/note-format";
import { cn } from "@/lib/utils";

/** In the text's own color, so it reads on a tooltip as well as on a row. */
const LINK = "underline underline-offset-2";

/**
 * Inline marks as React elements; React escapes every text. A link opens in
 * the system browser, and only where `links` is on: inside a button it is
 * underlined text, since the button takes the click.
 */
function Inline({
  nodes,
  links,
}: {
  nodes: readonly NoteInline[];
  links: boolean;
}) {
  return nodes.map((node, index) => {
    switch (node.kind) {
      case "text":
        return node.text;
      case "bold":
        return (
          <strong key={index} className="font-semibold">
            <Inline nodes={node.children} links={links} />
          </strong>
        );
      case "italic":
        return (
          <em key={index}>
            <Inline nodes={node.children} links={links} />
          </em>
        );
      case "link":
        return links ? (
          <a
            key={index}
            href={node.href}
            title={node.href}
            className={cn(LINK, "cursor-pointer hover:decoration-2")}
            onClick={(event) => {
              event.preventDefault();
              event.stopPropagation();
              void openUrl(node.href).catch((error: unknown) => {
                console.warn("Failed to open a link:", error);
              });
            }}
          >
            <Inline nodes={node.children} links={false} />
          </a>
        ) : (
          <span key={index} className={LINK}>
            <Inline nodes={node.children} links={false} />
          </span>
        );
      default:
        return null;
    }
  });
}

/**
 * The whole note: lines, empty lines and bullet lists. Spans only, so it can
 * sit inside a button; `list-item` still draws the bullets.
 */
export function NoteBody({
  text,
  links = false,
  className,
}: {
  text: string;
  links?: boolean;
  className?: string;
}) {
  return (
    <span
      data-slot="note-body"
      className={cn("block text-sm wrap-break-word", className)}
    >
      {parseNote(text).map((block, index) =>
        block.kind === "line" ? (
          <span key={index} className="block min-h-[1lh]">
            <Inline nodes={block.content} links={links} />
          </span>
        ) : (
          <span key={index} className="block pl-4">
            {block.items.map((item, itemIndex) => (
              <span key={itemIndex} className="list-item list-disc">
                <Inline nodes={item} links={links} />
              </span>
            ))}
          </span>
        ),
      )}
    </span>
  );
}

/** The first line that says something, for one row of the profile list. */
export function NoteSummary({ text }: { text: string }) {
  return <Inline nodes={noteSummary(text)} links={false} />;
}
