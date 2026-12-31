/** A text as it is, a country by its code, or a topic the app has a name for. */
export type SuggestedName =
  { kind: "text" | "country"; value: string } | { kind: "topic"; value: Topic };

export const TOPICS = [
  "social",
  "shops",
  "ads",
  "crypto",
  "private",
  "testing",
  "games",
  "research",
  "betting",
  "jobs",
  "dating",
  "mail",
] as const;
export type Topic = (typeof TOPICS)[number];

export type SuggestedReason =
  | {
      kind:
        | "names_start"
        | "names_contain"
        | "tagged"
        | "signed_in"
        | "start_page"
        | "uses"
        | "notes_mention"
        | "name_or_site"
        /** A code, by the proxy or by the names. */
        | "country"
        | "names_country";
      value: string;
    }
  | { kind: "names_topic"; value: Topic }
  | { kind: "sites"; value: string[] }
  | { kind: "extensions" | "mail_addresses" };

/** One group of `suggest_groups`. */
export interface GroupSuggestion {
  /** Null for a new group. */
  group_id: string | null;
  name: SuggestedName;
  reason: SuggestedReason;
  profile_ids: string[];
}
