import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import type { TemplateTexts } from "@/lib/agent-templates";

/**
 * Label and two sample values of each column, by its name in the catalog, or by
 * `<template id>.<name>` for a column whose words belong to one template.
 */
export type TemplateColumnTexts = Record<
  string,
  { label: string; samples: [string, string] }
>;

export interface TemplateLibraryText {
  texts: TemplateTexts;
  columns: TemplateColumnTexts;
}

// Each language is a chunk of its own; none loads before it is asked for.
const TEXTS = import.meta.glob<TemplateTexts>("../../templates/text/*.json", {
  import: "default",
});
const COLUMNS = import.meta.glob<TemplateColumnTexts>(
  "../../templates/columns/*.json",
  { import: "default" },
);

const loaded = new Map<string, TemplateLibraryText>();

function known(language: string): string {
  return TEXTS[`../../templates/text/${language}.json`] ? language : "en";
}

/** The words of the library in one language of the app. */
export async function loadTemplateLibrary(
  language: string,
): Promise<TemplateLibraryText> {
  const code = known(language);
  const ready = loaded.get(code);
  if (ready) return ready;
  const [texts, columns] = await Promise.all([
    TEXTS[`../../templates/text/${code}.json`](),
    COLUMNS[`../../templates/columns/${code}.json`](),
  ]);
  const library = { texts, columns };
  loaded.set(code, library);
  return library;
}

/** The library in the app's language; null for the moment it takes to load. */
export function useTemplateLibrary(): TemplateLibraryText | null {
  const { i18n } = useTranslation();
  const language = known(i18n.resolvedLanguage ?? i18n.language);
  const [, setReady] = useState(0);
  const library = loaded.get(language) ?? null;
  useEffect(() => {
    if (loaded.has(language)) return;
    let open = true;
    void loadTemplateLibrary(language).then(() => {
      if (open) setReady((count) => count + 1);
    });
    return () => {
      open = false;
    };
  }, [language]);
  return library;
}
