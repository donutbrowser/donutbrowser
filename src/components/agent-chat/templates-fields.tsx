import { type ReactNode, useId, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { LuCheck, LuChevronsUpDown } from "react-icons/lu";
import type { GalleryField } from "@/components/agent-chat/templates-items";
import { Button } from "@/components/ui/button";
import {
  Command,
  CommandEmpty,
  CommandGroup,
  CommandInput,
  CommandItem,
  CommandList,
} from "@/components/ui/command";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import { Textarea } from "@/components/ui/textarea";
import { cn } from "@/lib/utils";

const COUNTRIES =
  "AD AE AF AG AI AL AM AO AR AT AU AW AZ BA BB BD BE BF BG BH BI BJ BM BN BO BR BS BT BW BY BZ CA CD CF CG CH CI CL CM CN CO CR CU CV CW CY CZ DE DJ DK DM DO DZ EC EE EG ER ES ET FI FJ FR GA GB GD GE GH GI GM GN GQ GR GT GW GY HK HN HR HT HU ID IE IL IN IQ IR IS IT JM JO JP KE KG KH KI KM KN KR KW KY KZ LA LB LC LI LK LR LS LT LU LV LY MA MC MD ME MG MK ML MM MN MO MR MT MU MV MW MX MY MZ NA NE NG NI NL NO NP NZ OM PA PE PG PH PK PL PR PS PT PY QA RO RS RU RW SA SB SC SD SE SG SI SK SL SM SN SO SR SS ST SV SY SZ TC TD TG TH TJ TL TM TN TO TR TT TW TZ UA UG US UY UZ VC VE VG VN VU WS XK YE ZA ZM ZW".split(
    " ",
  );

function CountryField({
  id,
  value,
  placeholder,
  onChange,
}: {
  id: string;
  value: string;
  placeholder: string;
  onChange: (value: string) => void;
}) {
  const { t, i18n } = useTranslation();
  const [open, setOpen] = useState(false);
  const countries = useMemo(() => {
    const names = new Intl.DisplayNames([i18n.language], { type: "region" });
    return COUNTRIES.map((code) => names.of(code) ?? code).sort((a, b) =>
      a.localeCompare(b, i18n.language),
    );
  }, [i18n.language]);
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger asChild>
        <Button
          id={id}
          type="button"
          variant="soft"
          role="combobox"
          aria-expanded={open}
          data-slot="agent-template-field"
          className="h-9 w-full justify-between rounded-lg bg-foreground/5 px-3 text-sm font-normal hover:bg-foreground/8"
        >
          <span className={cn("truncate", !value && "text-muted-foreground")}>
            {value || placeholder}
          </span>
          <LuChevronsUpDown
            className="size-3.5 text-muted-foreground"
            aria-hidden="true"
          />
        </Button>
      </PopoverTrigger>
      <PopoverContent
        align="start"
        className="w-(--radix-popover-trigger-width) min-w-56 p-0"
      >
        <Command>
          <CommandInput placeholder={t("agent.templates.searchCountry")} />
          <CommandList className="max-h-64">
            <CommandEmpty>{t("agent.templates.noCountry")}</CommandEmpty>
            <CommandGroup>
              {countries.map((country) => (
                <CommandItem
                  key={country}
                  value={country}
                  onSelect={() => {
                    onChange(country);
                    setOpen(false);
                  }}
                >
                  <LuCheck
                    className={cn(
                      "size-3.5",
                      country === value ? "opacity-100" : "opacity-0",
                    )}
                    aria-hidden="true"
                  />
                  {country}
                </CommandItem>
              ))}
            </CommandGroup>
          </CommandList>
        </Command>
      </PopoverContent>
    </Popover>
  );
}

function FieldInput({
  id,
  hintId,
  field,
  value,
  onChange,
}: {
  id: string;
  hintId: string;
  field: GalleryField;
  value: string;
  onChange: (value: string) => void;
}) {
  if (field.type === "country") {
    return (
      <CountryField
        id={id}
        value={value}
        placeholder={field.example}
        onChange={onChange}
      />
    );
  }
  if (field.type === "list") {
    return (
      <Textarea
        id={id}
        rows={3}
        value={value}
        placeholder={field.example}
        aria-describedby={hintId}
        data-slot="agent-template-field"
        className="max-h-48 min-h-19 resize-none field-sizing-content"
        onChange={(event) => {
          onChange(event.target.value);
        }}
      />
    );
  }
  return (
    <Input
      id={id}
      value={value}
      placeholder={field.example}
      inputMode={
        field.type === "url"
          ? "url"
          : field.type === "number"
            ? "decimal"
            : undefined
      }
      spellCheck={field.type === "url" ? false : undefined}
      autoComplete="off"
      data-slot="agent-template-field"
      onChange={(event) => {
        onChange(event.target.value);
      }}
    />
  );
}

/** A real input for each field of a template. */
export function TemplateFields({
  fields,
  values,
  onChange,
}: {
  fields: readonly GalleryField[];
  values: Readonly<Record<string, string>>;
  onChange: (key: string, value: string) => void;
}): ReactNode {
  const { t } = useTranslation();
  const formId = useId();
  return (
    <div className="flex flex-col gap-3">
      {fields.map((field) => {
        const id = `${formId}-${field.key}`;
        return (
          <div
            key={field.key}
            data-field={field.key}
            className="flex flex-col gap-1.5"
          >
            <div className="flex items-baseline justify-between gap-2">
              <Label htmlFor={id} className="text-xs font-medium">
                {field.label}
              </Label>
              {(field.type === "list" || !field.required) && (
                <span
                  id={`${id}-hint`}
                  className="text-xs text-muted-foreground"
                >
                  {field.type === "list"
                    ? t("agent.templates.listHint")
                    : t("agent.templates.optional")}
                </span>
              )}
            </div>
            <FieldInput
              id={id}
              hintId={`${id}-hint`}
              field={field}
              value={values[field.key] ?? ""}
              onChange={(value) => {
                onChange(field.key, value);
              }}
            />
          </div>
        );
      })}
    </div>
  );
}
