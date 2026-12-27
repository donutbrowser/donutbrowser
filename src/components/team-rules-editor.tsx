import * as React from "react";
import { useTranslation } from "react-i18next";
import { LuCheck, LuChevronDown, LuPlus, LuTrash2, LuX } from "react-icons/lu";
import { Button } from "@/components/ui/button";
import {
  Command,
  CommandEmpty,
  CommandGroup,
  CommandInput,
  CommandItem,
  CommandList,
} from "@/components/ui/command";
import { FOCUS_RING } from "@/components/ui/focus-ring";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import {
  ruleSays,
  TEAM_RIGHTS,
  type TeamRight,
  type TeamRule,
  withNextSay,
} from "@/lib/team-rights";
import { cn } from "@/lib/utils";

interface Named {
  id: string;
  name: string;
}

type Place = Pick<TeamRule, "scope" | "id">;

/** Profiles listed at a time; the search finds the rest. */
const LISTED = 100;

function PlacePicker({
  label,
  groups,
  profiles,
  onPick,
}: {
  label: string;
  groups: Named[];
  profiles: Named[];
  onPick: (place: Place) => void;
}) {
  const { t } = useTranslation();
  const [open, setOpen] = React.useState(false);
  const [search, setSearch] = React.useState("");
  const wanted = search.trim().toLowerCase();
  const matching = (items: Named[]) =>
    wanted
      ? items.filter((item) => item.name.toLowerCase().includes(wanted))
      : items;
  const option = (value: Place, name: string) => (
    <CommandItem
      key={`${value.scope}:${value.id ?? ""}`}
      value={`${value.scope}:${value.id ?? ""}`}
      onSelect={() => {
        onPick(value);
        setOpen(false);
      }}
    >
      <span className="truncate">{name}</span>
    </CommandItem>
  );
  const shownGroups = matching(groups);
  const shownProfiles = matching(profiles).slice(0, LISTED);
  const wholeTeam = t("teamAccess.rules.wholeTeam");

  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <Button
          variant="soft"
          size="sm"
          className="h-7 max-w-full min-w-0 justify-between gap-1.5"
          aria-label={t("teamAccess.rules.placeAria", { place: label })}
          data-slot="team-rule-place"
        >
          <span className="truncate">{label}</span>
          <LuChevronDown className="size-3.5 shrink-0" />
        </Button>
      </PopoverTrigger>
      <PopoverContent className="w-64 p-0" align="start">
        <Command shouldFilter={false}>
          <CommandInput
            value={search}
            onValueChange={setSearch}
            placeholder={t("teamAccess.rules.searchPlace")}
          />
          <CommandList>
            <CommandEmpty>{t("teamAccess.rules.noPlace")}</CommandEmpty>
            {(!wanted || wholeTeam.toLowerCase().includes(wanted)) &&
              option({ scope: "team" }, wholeTeam)}
            {shownGroups.length > 0 && (
              <CommandGroup heading={t("teamActivity.types.group")}>
                {shownGroups.map((group) =>
                  option({ scope: "group", id: group.id }, group.name),
                )}
              </CommandGroup>
            )}
            {shownProfiles.length > 0 && (
              <CommandGroup heading={t("teamActivity.types.profile")}>
                {shownProfiles.map((profile) =>
                  option({ scope: "profile", id: profile.id }, profile.name),
                )}
              </CommandGroup>
            )}
          </CommandList>
        </Command>
      </PopoverContent>
    </Popover>
  );
}

function RightChip({
  right,
  rule,
  onClick,
}: {
  right: TeamRight;
  rule: TeamRule;
  onClick: () => void;
}) {
  const { t } = useTranslation();
  const says = ruleSays(rule, right);
  const name = t(`teamAccess.rights.${right}`);
  return (
    <button
      type="button"
      data-right={right}
      data-says={says ?? "none"}
      aria-label={
        says === "allow"
          ? t("teamAccess.rules.allowedAria", { right: name })
          : says === "deny"
            ? t("teamAccess.rules.deniedAria", { right: name })
            : t("teamAccess.rules.unsetAria", { right: name })
      }
      onClick={onClick}
      className={cn(
        "flex h-7 items-center gap-1 rounded-md px-2 text-xs transition-colors duration-100",
        FOCUS_RING,
        says === "allow"
          ? "bg-success/10 text-foreground hover:bg-success/20"
          : says === "deny"
            ? "bg-destructive/10 text-foreground hover:bg-destructive/20"
            : "bg-foreground/5 text-muted-foreground hover:bg-foreground/10",
      )}
    >
      {says === "allow" && <LuCheck className="size-3 text-success" />}
      {says === "deny" && <LuX className="size-3 text-destructive" />}
      {name}
    </button>
  );
}

/** The rules of one member: a place, and what is allowed and denied there. */
export function TeamRulesEditor({
  rules,
  onChange,
  groups,
  profiles,
}: {
  rules: TeamRule[];
  onChange: (rules: TeamRule[]) => void;
  /** With the entry for profiles in no group. */
  groups: Named[];
  profiles: Named[];
}) {
  const { t } = useTranslation();
  const placeName = (place: Place) => {
    if (place.scope === "team") return t("teamAccess.rules.wholeTeam");
    const known = (place.scope === "group" ? groups : profiles).find(
      (item) => item.id === place.id,
    );
    // It may be on another computer only.
    return known?.name ?? place.id ?? "";
  };
  const change = (index: number, rule: TeamRule) =>
    onChange(rules.map((item, at) => (at === index ? rule : item)));

  return (
    <div className="flex flex-col gap-2" data-testid="team-rules">
      <div>
        <p className="text-sm">{t("teamAccess.rules.title")}</p>
        <p className="text-xs text-muted-foreground">
          {t("teamAccess.rules.description")}
        </p>
      </div>
      {rules.map((rule, index) => {
        const name = placeName(rule);
        return (
          <div
            key={index}
            className="flex flex-col gap-1.5 rounded-md bg-foreground/5 p-2"
            data-slot="team-rule"
          >
            <div className="flex items-center justify-between gap-2">
              <PlacePicker
                label={name}
                groups={groups}
                profiles={profiles}
                onPick={(place) =>
                  change(index, {
                    ...place,
                    allow: rule.allow,
                    deny: rule.deny,
                  })
                }
              />
              <Button
                variant="subtle"
                size="icon"
                className="size-7 shrink-0"
                aria-label={t("teamAccess.rules.removeAria", { place: name })}
                onClick={() => onChange(rules.filter((_, at) => at !== index))}
              >
                <LuTrash2 className="size-3.5" />
              </Button>
            </div>
            <div className="flex flex-wrap gap-1">
              {TEAM_RIGHTS.map((right) => (
                <RightChip
                  key={right}
                  right={right}
                  rule={rule}
                  onClick={() => change(index, withNextSay(rule, right))}
                />
              ))}
            </div>
          </div>
        );
      })}
      <Button
        variant="subtle"
        size="sm"
        className="self-start"
        data-testid="team-rule-add"
        onClick={() =>
          onChange([...rules, { scope: "team", allow: [], deny: [] }])
        }
      >
        <LuPlus className="size-3.5" />
        {t("teamAccess.rules.add")}
      </Button>
    </div>
  );
}
