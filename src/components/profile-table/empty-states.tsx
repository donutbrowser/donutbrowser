import { motion } from "motion/react";
import type * as React from "react";
import { useTranslation } from "react-i18next";
import { LuFolderOpen, LuTriangleAlert, LuUserSearch } from "react-icons/lu";
import { BittenDonut } from "@/components/bitten-donut";
import { Logo } from "@/components/icons/logo";
import { SlowLoader } from "@/components/slow-loader";
import { RippleButton } from "@/components/ui/ripple";
import { useDownloadProgress } from "@/hooks/use-download-progress";
import { useMotionAllowed } from "@/hooks/use-motion-allowed";
import { MOTION_EASE_OUT } from "@/lib/motion";

export type ProfilesEmptyKind =
  "onboarding" | "unavailable" | "group" | "filtered";

const EMPTY_ICONS = {
  unavailable: LuTriangleAlert,
  group: LuFolderOpen,
  filtered: LuUserSearch,
};

interface EmptyAction {
  label: string;
  onClick: () => void;
  primary?: boolean;
}

/** The logo with its ring drawn around it once. */
function DrawnLogo({ animate }: { animate: boolean }) {
  return (
    <div className="relative grid size-14 place-items-center">
      <motion.svg
        aria-hidden="true"
        viewBox="0 0 56 56"
        className="absolute inset-0 size-14 text-muted-foreground/40"
      >
        <motion.circle
          cx={28}
          cy={28}
          r={26}
          fill="none"
          stroke="currentColor"
          strokeWidth={1.5}
          strokeLinecap="round"
          transform="rotate(-90 28 28)"
          initial={animate ? { pathLength: 0 } : false}
          animate={{ pathLength: 1 }}
          transition={{ duration: 0.7, ease: MOTION_EASE_OUT }}
        />
      </motion.svg>
      <motion.span
        className="grid place-items-center"
        initial={animate ? { opacity: 0.6, scale: 0.92 } : false}
        animate={{ opacity: 1, scale: 1 }}
        transition={{ duration: 0.7, ease: MOTION_EASE_OUT }}
      >
        <Logo className="size-10 text-muted-foreground" />
      </motion.span>
    </div>
  );
}

/** The icon at the top of an empty page. */
export function EmptyIcon({
  icon: Icon,
  animate,
}: {
  icon: React.ComponentType<{ className?: string }>;
  animate: boolean;
}) {
  return (
    <motion.div
      aria-hidden="true"
      initial={animate ? { scale: 0.9 } : false}
      animate={{ scale: 1 }}
      transition={{ duration: 0.24, ease: MOTION_EASE_OUT }}
    >
      <Icon className="size-6 text-muted-foreground" />
    </motion.div>
  );
}

/**
 * What the profile table shows with no rows: the first-run invitation,
 * profiles that are there but did not load, an empty group with the two ways
 * to fill it, or a search that matched nothing.
 */
export function ProfilesEmptyState({
  kind,
  onCreateProfile,
  onImportProfiles,
  onClearFilters,
  onCreateProfileInGroup,
  onMoveProfilesHere,
  onRetryLoad,
  onShowFolder,
}: {
  kind: ProfilesEmptyKind;
  onCreateProfile?: () => void;
  onImportProfiles?: () => void;
  onClearFilters?: () => void;
  onCreateProfileInGroup?: () => void;
  onMoveProfilesHere?: () => void;
  onRetryLoad?: () => void;
  onShowFolder?: () => void;
}) {
  const { t } = useTranslation();
  const animate = useMotionAllowed();
  const download = useDownloadProgress(kind === "onboarding");

  const createHere = onCreateProfileInGroup ?? onCreateProfile;
  const content: {
    title: string;
    hint: string;
    actions: EmptyAction[];
  } =
    kind === "onboarding"
      ? {
          title: t("profiles.table.emptyTitle"),
          hint: t("profiles.table.emptyHint"),
          actions: [
            ...(onCreateProfile
              ? [
                  {
                    label: t("profiles.table.emptyCreate"),
                    onClick: onCreateProfile,
                    primary: true,
                  },
                ]
              : []),
            ...(onImportProfiles
              ? [
                  {
                    label: t("profiles.table.emptyImport"),
                    onClick: onImportProfiles,
                  },
                ]
              : []),
          ],
        }
      : kind === "unavailable"
        ? {
            title: t("profiles.unreadable.title"),
            hint: t("profiles.unreadable.hint"),
            actions: [
              ...(onRetryLoad
                ? [
                    {
                      label: t("common.buttons.retry"),
                      onClick: onRetryLoad,
                      primary: true,
                    },
                  ]
                : []),
              ...(onShowFolder
                ? [
                    {
                      label: t("profiles.unreadable.showFolder"),
                      onClick: onShowFolder,
                    },
                  ]
                : []),
            ],
          }
        : kind === "group"
          ? {
              title: t("profileTable.emptyGroupTitle"),
              hint: t("profileTable.emptyGroupHint"),
              actions: [
                ...(createHere
                  ? [
                      {
                        label: t("profileTable.emptyGroupCreate"),
                        onClick: createHere,
                        primary: true,
                      },
                    ]
                  : []),
                ...(onMoveProfilesHere
                  ? [
                      {
                        label: t("profileTable.emptyGroupMove"),
                        onClick: onMoveProfilesHere,
                      },
                    ]
                  : []),
              ],
            }
          : {
              title: t("profiles.table.emptyFilteredTitle"),
              hint: t("profiles.table.emptyFilteredHint"),
              actions: onClearFilters
                ? [{ label: t("tables.clearFilters"), onClick: onClearFilters }]
                : [],
            };

  return (
    <motion.div
      data-slot="profiles-empty-state"
      data-empty-kind={kind}
      className="flex flex-col items-center gap-3 text-center"
      initial={animate ? { opacity: 0.5, y: 6 } : false}
      animate={{ opacity: 1, y: 0 }}
      transition={{ duration: 0.24, ease: MOTION_EASE_OUT }}
    >
      {kind === "onboarding" ? (
        <SlowLoader
          loading={download !== null}
          label={
            download === null
              ? ""
              : t("profiles.table.emptyDownload", { percent: download })
          }
          showLabel
          className="!min-h-24 tabular-nums"
        >
          <DrawnLogo animate={animate} />
        </SlowLoader>
      ) : (
        <EmptyIcon icon={EMPTY_ICONS[kind]} animate={animate} />
      )}
      <div>
        <p className="text-sm font-medium text-foreground">{content.title}</p>
        <p className="mt-1 max-w-sm text-xs text-pretty text-muted-foreground">
          {content.hint}
        </p>
      </div>
      {content.actions.length > 0 && (
        <div className="mt-1 flex flex-wrap justify-center gap-2">
          {content.actions.map((action, index) => (
            <motion.span
              key={action.label}
              className="inline-flex"
              initial={animate ? { opacity: 0.5, y: 4 } : false}
              animate={{ opacity: 1, y: 0 }}
              transition={{
                duration: 0.2,
                delay: animate ? 0.08 + index * 0.04 : 0,
                ease: MOTION_EASE_OUT,
              }}
            >
              <RippleButton
                size="sm"
                variant={action.primary ? "default" : "soft"}
                onClick={action.onClick}
              >
                {action.label}
              </RippleButton>
            </motion.span>
          ))}
        </div>
      )}
      {kind === "filtered" && <BittenDonut className="mt-4" />}
    </motion.div>
  );
}
