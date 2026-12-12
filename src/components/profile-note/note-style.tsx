import type * as React from "react";
import { useTranslation } from "react-i18next";
import type { IconType } from "react-icons";
import {
  LuBan,
  LuBookmark,
  LuBug,
  LuCircleCheck,
  LuCircleDollarSign,
  LuClock,
  LuFlag,
  LuFlame,
  LuHeart,
  LuInfo,
  LuKey,
  LuLock,
  LuMail,
  LuPhone,
  LuPin,
  LuShoppingCart,
  LuStar,
  LuTriangleAlert,
  LuUser,
  LuX,
  LuZap,
} from "react-icons/lu";
import { FOCUS_RING } from "@/components/ui/focus-ring";
import {
  NOTE_COLORS,
  NOTE_ICONS,
  type NoteColor,
  type NoteIcon,
} from "@/lib/note-format";
import { cn } from "@/lib/utils";

const ICONS: Record<NoteIcon, IconType> = {
  star: LuStar,
  flag: LuFlag,
  alert: LuTriangleAlert,
  check: LuCircleCheck,
  clock: LuClock,
  dollar: LuCircleDollarSign,
  lock: LuLock,
  user: LuUser,
  bug: LuBug,
  heart: LuHeart,
  fire: LuFlame,
  pin: LuPin,
  bookmark: LuBookmark,
  key: LuKey,
  mail: LuMail,
  phone: LuPhone,
  cart: LuShoppingCart,
  ban: LuBan,
  zap: LuZap,
  info: LuInfo,
};

/** Text tokens that keep contrast where the token has one for text. */
const TEXT: Record<NoteColor, string> = {
  primary: "text-primary-text",
  success: "text-success-text",
  warning: "text-warning-text",
  destructive: "text-destructive-text",
  "chart-1": "text-chart-1",
  "chart-2": "text-chart-2",
  "chart-3": "text-chart-3",
  "chart-4": "text-chart-4",
  "chart-5": "text-chart-5",
};

const FILL: Record<NoteColor, string> = {
  primary: "bg-primary",
  success: "bg-success",
  warning: "bg-warning",
  destructive: "bg-destructive",
  "chart-1": "bg-chart-1",
  "chart-2": "bg-chart-2",
  "chart-3": "bg-chart-3",
  "chart-4": "bg-chart-4",
  "chart-5": "bg-chart-5",
};

/**
 * The note's icon in its color, or a dot in the color when there is no
 * icon. Screen readers hear the icon's name.
 */
export function NoteMark({
  icon,
  color,
  className,
}: {
  icon: NoteIcon | null;
  color: NoteColor | null;
  className?: string;
}) {
  const { t } = useTranslation();
  if (icon) {
    const Icon = ICONS[icon];
    return (
      <>
        <Icon
          aria-hidden="true"
          className={cn(
            "size-3.5 shrink-0",
            color ? TEXT[color] : "text-muted-foreground",
            className,
          )}
        />
        <span className="sr-only">{`${t(`profileNote.icons.${icon}`)}: `}</span>
      </>
    );
  }
  if (color) {
    return (
      <span
        aria-hidden="true"
        className={cn("size-2 shrink-0 rounded-full", FILL[color], className)}
      />
    );
  }
  return null;
}

/**
 * Options in a grid that arrows move through and pick, one tab stop for the
 * group, as a radio group works.
 */
function ChoiceGrid<T extends string>({
  label,
  options,
  value,
  onChange,
  columns,
  optionLabel,
  renderOption,
}: {
  label: string;
  options: readonly T[];
  value: T | null;
  onChange: (value: T | null) => void;
  columns: number;
  optionLabel: (option: T | null) => string;
  renderOption: (option: T | null) => React.ReactNode;
}) {
  const all: (T | null)[] = [null, ...options];
  const selected = Math.max(0, all.indexOf(value));
  const move = (event: React.KeyboardEvent<HTMLDivElement>) => {
    const step: Record<string, number> = {
      ArrowRight: 1,
      ArrowLeft: -1,
      ArrowDown: columns,
      ArrowUp: -columns,
    };
    let next: number | null = null;
    if (event.key in step) {
      next = Math.min(all.length - 1, Math.max(0, selected + step[event.key]));
    } else if (event.key === "Home") {
      next = 0;
    } else if (event.key === "End") {
      next = all.length - 1;
    }
    if (next === null) return;
    event.preventDefault();
    event.stopPropagation();
    onChange(all[next]);
    const buttons =
      event.currentTarget.querySelectorAll<HTMLButtonElement>("[role=radio]");
    buttons[next]?.focus();
  };
  return (
    <div
      role="radiogroup"
      aria-label={label}
      onKeyDown={move}
      className="grid w-full max-w-72 gap-0.5"
      style={{ gridTemplateColumns: `repeat(${columns}, minmax(0, 1fr))` }}
    >
      {all.map((option, index) => {
        const checked = index === selected;
        return (
          <button
            key={option ?? "none"}
            type="button"
            role="radio"
            aria-checked={checked}
            aria-label={optionLabel(option)}
            title={optionLabel(option)}
            tabIndex={checked ? 0 : -1}
            onClick={() => onChange(option)}
            className={cn(
              "grid aspect-square w-full cursor-pointer place-items-center rounded-md text-muted-foreground transition-colors duration-100 hover:bg-foreground/8 hover:text-foreground",
              checked && "bg-foreground/12 text-foreground",
              FOCUS_RING,
            )}
          >
            {renderOption(option)}
          </button>
        );
      })}
    </div>
  );
}

export function NoteIconPicker({
  value,
  color,
  onChange,
}: {
  value: NoteIcon | null;
  color: NoteColor | null;
  onChange: (icon: NoteIcon | null) => void;
}) {
  const { t } = useTranslation();
  return (
    <ChoiceGrid
      label={t("profileNote.icon")}
      options={NOTE_ICONS}
      value={value}
      onChange={onChange}
      columns={11}
      optionLabel={(icon) =>
        icon ? t(`profileNote.icons.${icon}`) : t("profileNote.noIcon")
      }
      renderOption={(icon) => {
        if (!icon) return <LuX aria-hidden="true" className="size-3.5" />;
        const Icon = ICONS[icon];
        return (
          <Icon
            aria-hidden="true"
            className={cn("size-4", color && TEXT[color])}
          />
        );
      }}
    />
  );
}

export function NoteColorPicker({
  value,
  onChange,
}: {
  value: NoteColor | null;
  onChange: (color: NoteColor | null) => void;
}) {
  const { t } = useTranslation();
  return (
    <ChoiceGrid
      label={t("profileNote.color")}
      options={NOTE_COLORS}
      value={value}
      onChange={onChange}
      columns={10}
      optionLabel={(color) =>
        color ? t(`profileNote.colors.${color}`) : t("profileNote.noColor")
      }
      renderOption={(color) =>
        color ? (
          <span
            aria-hidden="true"
            className={cn("size-3.5 rounded-full", FILL[color])}
          />
        ) : (
          <LuX aria-hidden="true" className="size-3.5" />
        )
      }
    />
  );
}
