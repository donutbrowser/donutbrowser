import { invoke } from "@tauri-apps/api/core";
import { useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  type SearchDoc,
  type SearchIndex,
  TemplateSearch,
  Vectors,
} from "@/lib/template-search";

const DOCS = import.meta.glob<SearchIndex>(
  ["../../templates/search/*.json", "!../../templates/search/intents/**"],
  { import: "default" },
);
const fileOf = (language: string) => `../../templates/search/${language}.json`;

/** The app's backend has the table, for the search and for sorting profiles. */
const loadTable = async (): Promise<Vectors> =>
  new Vectors(await invoke<ArrayBuffer>("get_word_table"));

interface Files {
  language: string;
  docs: SearchDoc[];
  table: Vectors;
}

let table: Promise<Vectors> | null = null;

/**
 * The search over the library and the person's own templates. Its files load
 * once `wanted` is true. Null until they are there.
 */
export function useTemplateSearch(
  wanted: boolean,
  own: readonly SearchDoc[],
): TemplateSearch | null {
  const { i18n } = useTranslation();
  const asked = i18n.resolvedLanguage ?? i18n.language;
  const language = DOCS[fileOf(asked)] ? asked : "en";
  const [files, setFiles] = useState<Files | null>(null);
  useEffect(() => {
    if (!wanted || files?.language === language) return;
    let open = true;
    table ??= loadTable();
    void Promise.all([
      table,
      // English after the own language: many people know a task by both names.
      ...[...new Set([language, "en"])].map((one) => DOCS[fileOf(one)]()),
    ])
      .then(([vectors, ...indexes]) => {
        if (!open) return;
        setFiles({
          language,
          docs: indexes.flatMap(({ docs }) => docs),
          table: vectors,
        });
      })
      .catch((error: unknown) => {
        // The next key press after the gallery opens again tries once more.
        table = null;
        console.error("Failed to load the template search:", error);
      });
    return () => {
      open = false;
    };
  }, [wanted, language, files]);
  return useMemo(() => {
    if (!files || files.language !== language) return null;
    const search = new TemplateSearch([...files.docs, ...own]);
    search.addVectors(files.table);
    return search;
  }, [files, language, own]);
}
