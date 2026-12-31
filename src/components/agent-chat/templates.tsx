import {
  type KeyboardEvent,
  memo,
  type ReactNode,
  useCallback,
  useDeferredValue,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { useTranslation } from "react-i18next";
import { LuHand, LuPlus } from "react-icons/lu";
import { TemplateIcons } from "@/components/agent-chat/template-icons";
import { TemplateEditor } from "@/components/agent-chat/templates-editor";
import {
  type GalleryTemplate,
  libraryItems,
  ownItem,
  type PickedTemplate,
  pickedTemplate,
} from "@/components/agent-chat/templates-items";
import { TemplatePreview } from "@/components/agent-chat/templates-preview";
import {
  SearchField,
  SidebarToggle,
  sidebarRow,
} from "@/components/agent-shell";
import { PaneHeader, useScheduleWords } from "@/components/agent-tasks/parts";
import { BittenDonut } from "@/components/bitten-donut";
import { AnimatedSwitch } from "@/components/ui/animated-switch";
import { Button } from "@/components/ui/button";
import { FadingScrollArea } from "@/components/ui/fading-scroll-area";
import { FOCUS_RING } from "@/components/ui/focus-ring";
import { Label } from "@/components/ui/label";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Skeleton } from "@/components/ui/skeleton";
import { useOwnTemplates } from "@/hooks/use-own-templates";
import { useTemplateSearch } from "@/hooks/use-template-search";
import { useTemplateLibrary } from "@/lib/agent-template-texts";
import {
  AGENT_TEMPLATES,
  FEATURED_TEMPLATES,
  TEMPLATE_CATEGORIES,
  type TemplateCategory,
} from "@/lib/agent-templates";
import type { OwnTemplateDraft } from "@/lib/agent-templates-own";
import { recentTemplates, rememberTemplate } from "@/lib/agent-templates-store";
import { translateBackendError } from "@/lib/backend-errors";
import { cn } from "@/lib/utils";

/** "9 AM" for "9:00 AM": a card is narrow. */
const shortHours = (words: string) => words.replace(/:00(?=\s?[AP]M\b)/, "");

/** The first cell is what the row is about. */
function ResultLine({ cells }: { cells: readonly string[] }) {
  return (
    <span
      data-slot="agent-template-result"
      className="flex flex-col text-xs leading-5 text-muted-foreground"
    >
      <span className="truncate text-foreground">{cells[0]}</span>
      {cells.length > 1 && (
        <span className="truncate">
          {cells.slice(1).map((cell) => (
            <span key={cell} className="mr-3">
              {cell}
            </span>
          ))}
        </span>
      )}
    </span>
  );
}

const TemplateCard = memo(function TemplateCard({
  item,
  place,
  current,
  asksFirst,
  when,
  result,
  onOpen,
  onFocus,
}: {
  item: GalleryTemplate;
  /** Its place on the page: a template can also be among the recent ones. */
  place: string;
  /** The one card that Tab reaches; arrows go to the others. */
  current: boolean;
  asksFirst: string;
  /** When it runs, in words; empty for one without a schedule. */
  when: string;
  /** One line of a recorded result: a large card. */
  result?: readonly string[];
  onOpen: (item: GalleryTemplate, place: string) => void;
  onFocus: (place: string) => void;
}) {
  return (
    <li className="flex min-w-0">
      <button
        type="button"
        data-slot="agent-template"
        data-template={item.key}
        data-category={item.category ?? undefined}
        data-place={place}
        tabIndex={current ? 0 : -1}
        onFocus={() => {
          onFocus(place);
        }}
        onClick={() => {
          onOpen(item, place);
        }}
        className={cn(
          "flex w-full min-w-0 cursor-pointer flex-col justify-between gap-4 rounded-xl bg-foreground/4 text-left transition-colors duration-150 hover:bg-foreground/8 motion-reduce:transition-none",
          result ? "min-h-36 p-4" : "min-h-24 p-3.5",
          FOCUS_RING,
        )}
      >
        <span className="flex w-full min-w-0 flex-col gap-2">
          <span
            className={cn(
              "font-medium text-balance",
              result ? "text-base leading-6" : "text-sm leading-5",
            )}
          >
            {item.title}
          </span>
          {result && <ResultLine cells={result} />}
        </span>
        <span className="flex min-w-0 items-center gap-2.5 text-xs text-muted-foreground">
          <TemplateIcons template={item} />
          {when && <span className="min-w-0">{when}</span>}
          {item.asksFirst && (
            <span
              data-slot="agent-template-asks"
              title={asksFirst}
              className="ml-auto shrink-0"
            >
              <LuHand className="size-3.5" aria-hidden="true" />
              <span className="sr-only">{asksFirst}</span>
            </span>
          )}
        </span>
      </button>
    </li>
  );
});

interface Section {
  id: string;
  label: string | null;
  items: GalleryTemplate[];
}

/** The lines of the large cards, or the description of one without a run. */
const FEATURED = new Map(
  FEATURED_TEMPLATES.map(({ slug, result }) => [slug, result]),
);

type Filter = "all" | "yours" | "team" | TemplateCategory;

const placeOf = (section: string, key: string) => `${section}/${key}`;

/** The card an arrow key goes to: the nearest one in that direction. */
function neighbour(
  cards: HTMLElement[],
  from: HTMLElement,
  key: string,
): HTMLElement | null {
  const index = cards.indexOf(from);
  if (key === "Home") return cards[0] ?? null;
  if (key === "End") return cards.at(-1) ?? null;
  if (key === "ArrowRight") return cards[index + 1] ?? null;
  if (key === "ArrowLeft") return cards[index - 1] ?? null;
  const down = key === "ArrowDown";
  const start = from.getBoundingClientRect();
  let best: { card: HTMLElement; row: number; shift: number } | null = null;
  const rest = down ? cards.slice(index + 1) : cards.slice(0, index).reverse();
  for (const card of rest) {
    const box = card.getBoundingClientRect();
    if (down ? box.top <= start.top : box.top >= start.top) continue;
    // Cards come in rows, so the first other row decides.
    if (best && box.top !== best.row) break;
    const shift = Math.abs(box.left - start.left);
    if (!best || shift < best.shift) best = { card, row: box.top, shift };
  }
  return best?.card ?? null;
}

const ARROWS = new Set([
  "ArrowDown",
  "ArrowUp",
  "ArrowLeft",
  "ArrowRight",
  "Home",
  "End",
]);

function Empty({ title, children }: { title: string; children: ReactNode }) {
  return (
    <div
      data-slot="agent-templates-empty"
      className="flex flex-col items-start gap-1 px-3 py-6"
    >
      <p className="text-sm font-medium">{title}</p>
      <div className="mt-3 flex flex-wrap gap-2">{children}</div>
    </div>
  );
}

/** What the gallery opens on: the list, one template, or a new own one. */
export interface GalleryOpen {
  slug?: string;
  draft?: OwnTemplateDraft;
  nonce: number;
}

type View =
  | { kind: "list" }
  | { kind: "preview"; key: string }
  | { kind: "edit"; key: string | null; draft: OwnTemplateDraft | null };

function viewOf(open: GalleryOpen | null): View {
  if (open?.draft) return { kind: "edit", key: null, draft: open.draft };
  const template = open?.slug
    ? AGENT_TEMPLATES.find((item) => item.slug === open.slug)
    : undefined;
  return template ? { kind: "preview", key: template.id } : { kind: "list" };
}

/** Every template: search, categories, and one of them up close. */
export function TemplateGallery({
  open,
  canSchedule,
  onPick,
  onWriteOwn,
}: {
  open: GalleryOpen | null;
  canSchedule: boolean;
  onPick: (picked: PickedTemplate) => void;
  /** Goes to a new chat with nothing in the box. */
  onWriteOwn: () => void;
}) {
  const { t } = useTranslation();
  const scheduleWords = useScheduleWords();
  const library = useTemplateLibrary();
  const own = useOwnTemplates();
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState<Filter>("all");
  const [eachOnly, setEachOnly] = useState(false);
  const [recent, setRecent] = useState(recentTemplates);
  const [view, setView] = useState<View>(() => viewOf(open));
  const [seen, setSeen] = useState(open?.nonce ?? null);
  const [current, setCurrent] = useState<string | null>(null);
  const searchRef = useRef<HTMLInputElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const returnTo = useRef<string | null>(null);
  const words = useDeferredValue(query.trim());

  // A link or "Save as template" while the gallery is open already.
  if (open && open.nonce !== seen) {
    setSeen(open.nonce);
    setView(viewOf(open));
  }

  const listed = view.kind === "list";
  useEffect(() => {
    if (!listed) return;
    const place = returnTo.current;
    returnTo.current = null;
    const card = place
      ? listRef.current?.querySelector<HTMLElement>(
          `[data-place="${CSS.escape(place)}"]`,
        )
      : null;
    (card ?? searchRef.current)?.focus();
  }, [listed]);

  const items = useMemo(
    () => (library ? libraryItems(library) : []),
    [library],
  );
  const owned = useMemo(() => own.templates.map(ownItem), [own.templates]);
  const yours = useMemo(
    () => owned.filter((item) => item.own?.editable),
    [owned],
  );
  const team = useMemo(() => owned.filter((item) => item.own?.shared), [owned]);
  const byKey = useMemo(
    () => new Map([...items, ...owned].map((item) => [item.key, item])),
    [items, owned],
  );
  const ownDocs = useMemo(
    () =>
      owned.map((item) => ({
        id: item.key,
        title: item.title,
        description: item.description,
        sites: "",
        columns: item.columns.map((column) => column.label).join(", "),
        topic: "",
        intents: "",
        task: item.prompt,
      })),
    [owned],
  );
  const search = useTemplateSearch(query !== "", ownDocs);

  const passes = useCallback(
    (item: GalleryTemplate) => !eachOnly || item.scope === "each",
    [eachOnly],
  );
  const inFilter = useCallback(
    (item: GalleryTemplate) =>
      filter === "all" ||
      (filter === "yours"
        ? item.own?.editable === true
        : filter === "team"
          ? item.own?.shared === true
          : item.category === filter),
    [filter],
  );
  /** Null while nothing is typed, and for the moment in which the search loads. */
  const found = useMemo(
    () =>
      words && search
        ? search.search(words, (key) => {
            const item = byKey.get(key);
            return item !== undefined && passes(item) && inFilter(item);
          })
        : null,
    [words, search, byKey, passes, inFilter],
  );
  const sections = useMemo<Section[]>(() => {
    const pool = (list: GalleryTemplate[]) => list.filter(passes);
    if (found) {
      return [
        {
          id: "found",
          label: null,
          items: found.ids
            .map((key) => byKey.get(key))
            .filter((item) => item !== undefined),
        },
      ];
    }
    if (filter === "yours") return [{ id: "yours", label: null, items: yours }];
    if (filter === "team") return [{ id: "team", label: null, items: team }];
    const byCategory = TEMPLATE_CATEGORIES.map((category) => ({
      id: category,
      label: t(`agent.templates.categories.${category}`),
      items: pool(items.filter((item) => item.category === category)),
    }));
    if (filter !== "all") {
      return byCategory
        .filter((section) => section.id === filter)
        .map((section) => ({ ...section, label: null }));
    }
    return [
      {
        id: "featured",
        label: t("agent.templates.featured"),
        items: pool(
          FEATURED_TEMPLATES.map(({ slug }) =>
            items.find((item) => item.slug === slug),
          ).filter((item) => item !== undefined),
        ),
      },
      {
        id: "recent",
        label: t("agent.templates.recent"),
        items: pool(
          recent
            .map((key) => byKey.get(key))
            .filter((item) => item !== undefined),
        ),
      },
      { id: "yours", label: t("agent.templates.yours"), items: pool(yours) },
      {
        id: "team",
        label: t("agent.templates.team"),
        items: pool(team.filter((item) => !item.own?.editable)),
      },
      ...byCategory,
    ];
  }, [found, filter, passes, byKey, items, yours, team, recent, t]);

  const shown = sections.filter((section) => section.items.length > 0);
  const count = new Set(
    shown.flatMap((section) => section.items.map((item) => item.key)),
  ).size;
  const places = shown.flatMap((section) =>
    section.items.map((item) => placeOf(section.id, item.key)),
  );
  const tabStop =
    current !== null && places.includes(current) ? current : places[0];

  const counts = useMemo(() => {
    const totals = new Map<Filter, number>([
      ["all", items.length + owned.length],
      ["yours", yours.length],
      ["team", team.length],
    ]);
    for (const item of items) {
      if (item.category) {
        totals.set(item.category, (totals.get(item.category) ?? 0) + 1);
      }
    }
    return totals;
  }, [items, owned, yours, team]);
  const filters: { id: Filter; label: string }[] = [
    { id: "all", label: t("agent.templates.allCategories") },
    { id: "yours", label: t("agent.templates.yours") },
    ...(own.canShare || team.length > 0
      ? [{ id: "team" as const, label: t("agent.templates.team") }]
      : []),
    ...TEMPLATE_CATEGORIES.map((category) => ({
      id: category,
      label: t(`agent.templates.categories.${category}`),
    })),
  ];
  const choose = (next: Filter) => {
    setFilter(next);
    listRef.current?.scrollTo({ top: 0 });
  };

  const openItem = useCallback((item: GalleryTemplate, place: string) => {
    returnTo.current = place;
    setView({ kind: "preview", key: item.key });
  }, []);
  const cards = () => [
    ...(listRef.current?.querySelectorAll<HTMLElement>("[data-place]") ?? []),
  ];
  const onListKey = (event: KeyboardEvent<HTMLDivElement>) => {
    if (!ARROWS.has(event.key) || event.altKey || event.metaKey) return;
    const from = (event.target as HTMLElement).closest<HTMLElement>(
      "[data-place]",
    );
    if (!from) return;
    const next = neighbour(cards(), from, event.key);
    event.preventDefault();
    if (next) next.focus();
    else if (event.key === "ArrowUp") searchRef.current?.focus();
  };
  const onSearchKey = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.nativeEvent.isComposing) return;
    if (event.key === "ArrowDown") {
      event.preventDefault();
      cards()[0]?.focus();
    }
    if (event.key === "Enter" && found && words === query.trim()) {
      const first = shown[0]?.items[0];
      // The same key press must not reach the form that opens.
      event.preventDefault();
      if (first) openItem(first, placeOf(shown[0].id, first.key));
    }
  };

  const reset = () => {
    setQuery("");
    setFilter("all");
    setEachOnly(false);
    searchRef.current?.focus();
  };
  const startNew = () => {
    returnTo.current = null;
    setView({ kind: "edit", key: null, draft: null });
  };
  const newButton = (
    <Button
      type="button"
      variant="soft"
      size="sm"
      data-slot="agent-template-new"
      className="h-8 gap-1.5 rounded-lg text-xs"
      onClick={startNew}
    >
      <LuPlus className="size-3.5" aria-hidden="true" />
      {t("agent.templates.new")}
    </Button>
  );

  const writeButton = (
    <Button
      type="button"
      variant="soft"
      size="sm"
      data-slot="agent-templates-write"
      className="h-8 rounded-lg text-xs"
      onClick={onWriteOwn}
    >
      {t("agent.templates.write")}
    </Button>
  );

  const chosen =
    view.kind === "list" || view.key === null ? null : byKey.get(view.key);
  const loading = library === null;
  const eachId = "agent-templates-each";

  if (view.kind === "edit") {
    return (
      <TemplateEditor
        key={open?.nonce ?? "edit"}
        template={chosen?.own ?? null}
        draft={view.draft}
        onDone={(saved) => {
          own.reload();
          if (saved) setFilter("yours");
          setView({ kind: "list" });
        }}
      />
    );
  }

  return (
    <>
      {view.kind === "preview" && chosen && (
        <TemplatePreview
          key={view.key}
          item={chosen}
          canShare={own.canShare}
          onBack={() => {
            setView({ kind: "list" });
          }}
          onUse={(values) => {
            setRecent(rememberTemplate(chosen.key));
            onPick(pickedTemplate(chosen, values, canSchedule));
          }}
          onEdit={() => {
            setView({ kind: "edit", key: chosen.key, draft: null });
          }}
        />
      )}
      {/* The list keeps its place while one template is open. */}
      <section
        data-slot="agent-templates"
        className={cn(
          "@container flex min-h-0 min-w-0 flex-1 flex-col gap-3",
          view.kind === "preview" && chosen && "hidden",
        )}
      >
        <PaneHeader lead={<SidebarToggle />} title={t("agent.templates.title")}>
          {newButton}
        </PaneHeader>
        <div className="mx-auto flex w-full max-w-5xl shrink-0 flex-wrap items-center gap-x-4 gap-y-2">
          <div className="min-w-56 flex-1">
            <SearchField
              ref={searchRef}
              value={query}
              onChange={setQuery}
              placeholder={t("agent.templates.search")}
              slot="agent-templates-search"
              onKeyDown={onSearchKey}
              className="h-9"
            />
          </div>
          <Select
            value={filter}
            onValueChange={(next) => {
              choose(next as Filter);
            }}
          >
            <SelectTrigger
              size="sm"
              aria-label={t("agent.templates.categoriesLabel")}
              data-slot="agent-templates-category-select"
              className="h-9 w-44 text-xs @[46rem]:hidden"
            >
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {filters.map(({ id, label }) => (
                <SelectItem key={id} value={id} className="text-xs">
                  {label}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
          <div className="flex items-center gap-2">
            <AnimatedSwitch
              id={eachId}
              checked={eachOnly}
              data-slot="agent-templates-each"
              onCheckedChange={setEachOnly}
            />
            <Label htmlFor={eachId} className="text-xs">
              {t("agent.templates.eachOnly")}
            </Label>
          </div>
        </div>
        <div className="mx-auto flex min-h-0 w-full max-w-5xl flex-1 gap-5">
          <FadingScrollArea className="hidden w-44 shrink-0 @[46rem]:block">
            <ul
              aria-label={t("agent.templates.categoriesLabel")}
              className="flex flex-col gap-px pb-4"
            >
              {filters.map(({ id, label }) => (
                <li key={id}>
                  <button
                    type="button"
                    aria-pressed={filter === id}
                    data-slot="agent-templates-category"
                    data-category={id}
                    onClick={() => {
                      choose(id);
                    }}
                    className={sidebarRow(filter === id, "h-8 text-xs")}
                  >
                    <span className="min-w-0 flex-1 truncate">{label}</span>
                    <span className="text-muted-foreground tabular-nums">
                      {counts.get(id) ?? 0}
                    </span>
                  </button>
                </li>
              ))}
            </ul>
          </FadingScrollArea>
          <FadingScrollArea
            ref={listRef}
            className="min-h-0 min-w-0 flex-1"
            onKeyDown={onListKey}
          >
            <p className="sr-only" aria-live="polite">
              {words && !loading ? t("agent.templates.found", { count }) : null}
            </p>
            <div className="flex flex-col gap-7 pb-4">
              {own.error !== null &&
                (filter === "yours" || filter === "team") && (
                  <p className="px-3 text-xs text-destructive-text">
                    {translateBackendError(t, own.error)}
                  </p>
                )}
              {found?.nearest && count > 0 && (
                <Empty title={t("agent.templates.nearest")}>
                  {writeButton}
                </Empty>
              )}
              {loading ? (
                <Skeleton className="h-40 w-full" />
              ) : shown.length > 0 ? (
                shown.map((section) => (
                  <div
                    key={section.id}
                    data-slot="agent-templates-section"
                    data-section={section.id}
                    // Sections off the screen cost no layout until they come.
                    style={
                      section.label
                        ? {
                            contentVisibility: "auto",
                            containIntrinsicSize: "auto 480px",
                          }
                        : undefined
                    }
                    className="flex flex-col gap-2 p-0.5"
                  >
                    {section.label && (
                      <h4 className="px-1 text-sm font-medium">
                        {section.label}
                      </h4>
                    )}
                    <ul
                      aria-label={section.label ?? undefined}
                      className={cn(
                        "grid grid-cols-1 gap-2 @[34rem]:grid-cols-2",
                        section.id !== "featured" && "@[56rem]:grid-cols-3",
                      )}
                    >
                      {section.items.map((item) => {
                        const place = placeOf(section.id, item.key);
                        return (
                          <TemplateCard
                            key={item.key}
                            item={item}
                            place={place}
                            current={place === tabStop}
                            asksFirst={t("agent.templates.asksFirst")}
                            when={
                              item.schedule
                                ? shortHours(
                                    scheduleWords({
                                      cron: item.schedule,
                                      timezone: "",
                                    }),
                                  )
                                : ""
                            }
                            result={
                              section.id === "featured"
                                ? (FEATURED.get(item.slug ?? "") ?? [
                                    item.description,
                                  ])
                                : undefined
                            }
                            onOpen={openItem}
                            onFocus={setCurrent}
                          />
                        );
                      })}
                    </ul>
                  </div>
                ))
              ) : words || eachOnly ? (
                <Empty
                  title={
                    words
                      ? t("agent.templates.noMatch", { query: words })
                      : t("agent.templates.noEach")
                  }
                >
                  <Button
                    type="button"
                    variant="soft"
                    size="sm"
                    data-slot="agent-templates-reset"
                    className="h-8 rounded-lg text-xs"
                    onClick={reset}
                  >
                    {t("agent.templates.showAll")}
                  </Button>
                  {writeButton}
                  <BittenDonut className="ml-auto" />
                </Empty>
              ) : (
                <Empty
                  title={
                    filter === "team"
                      ? t("agent.templates.emptyTeam")
                      : t("agent.templates.emptyYours")
                  }
                >
                  {newButton}
                </Empty>
              )}
            </div>
          </FadingScrollArea>
        </div>
      </section>
    </>
  );
}
