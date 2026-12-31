import type { TFunction } from "i18next";
import type { GroupSuggestion, SuggestedReason } from "./types";

function countryName(code: string, language: string): string {
  try {
    return (
      new Intl.DisplayNames([language], { type: "region" }).of(code) ?? code
    );
  } catch {
    return code;
  }
}

export function groupNameOf(
  { name }: GroupSuggestion,
  t: TFunction,
  language: string,
): string {
  switch (name.kind) {
    case "text":
      return name.value;
    case "country":
      return countryName(name.value, language);
    case "topic":
      return t(`groupSuggestions.topics.${name.value}`);
  }
}

export function reasonOf(
  reason: SuggestedReason,
  t: TFunction,
  language: string,
): string {
  switch (reason.kind) {
    case "names_start":
      return t("groupSuggestions.reasons.namesStart", { text: reason.value });
    case "names_contain":
      return t("groupSuggestions.reasons.namesContain", { text: reason.value });
    case "tagged":
      return t("groupSuggestions.reasons.tagged", { text: reason.value });
    case "signed_in":
      return t("groupSuggestions.reasons.signedIn", { text: reason.value });
    case "start_page":
      return t("groupSuggestions.reasons.startPage", { text: reason.value });
    case "uses":
      return t("groupSuggestions.reasons.uses", { text: reason.value });
    case "notes_mention":
      return t("groupSuggestions.reasons.notesMention", {
        text: reason.value,
      });
    case "country":
      return t("groupSuggestions.reasons.country", {
        text: countryName(reason.value, language),
      });
    case "names_country":
      return t("groupSuggestions.reasons.namesCountry", {
        text: countryName(reason.value, language),
      });
    case "names_topic":
      return t(`groupSuggestions.reasons.namesTopic.${reason.value}`);
    case "sites":
      return t("groupSuggestions.reasons.sites", {
        text: reason.value.join(", "),
      });
    case "name_or_site":
      return t("groupSuggestions.reasons.nameOrSite", { text: reason.value });
    case "mail_addresses":
      return t("groupSuggestions.reasons.mailAddresses");
    case "extensions":
      return t("groupSuggestions.reasons.extensions");
  }
}
