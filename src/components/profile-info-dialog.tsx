import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open as openDialog, save } from "@tauri-apps/plugin-dialog";
import { readTextFile, writeTextFile } from "@tauri-apps/plugin-fs";
import { hideOthers } from "aria-hidden";
import Color from "color";
import type { TFunction } from "i18next";
import { motion } from "motion/react";
import { Dialog as DialogPrimitive } from "radix-ui";
import { DismissableLayer, FocusGuards, FocusScope } from "radix-ui/internal";
import * as React from "react";
import { useTranslation } from "react-i18next";
import {
  LuActivity,
  LuClipboard,
  LuClipboardCheck,
  LuCookie,
  LuCopy,
  LuDownload,
  LuEraser,
  LuFingerprint,
  LuGlobe,
  LuGroup,
  LuHouse,
  LuKey,
  LuKeyRound,
  LuLayoutTemplate,
  LuLink,
  LuLock,
  LuLockOpen,
  LuPuzzle,
  LuRefreshCcwDot,
  LuRefreshCw,
  LuRoute,
  LuScrollText,
  LuTimer,
  LuTrash2,
  LuUpload,
  LuUsers,
  LuX,
} from "react-icons/lu";
import { useCreditFormat } from "@/components/credits/credit-format";
import { DnsServerField } from "@/components/dns-server-field";
import { LogViewer } from "@/components/log-viewer";
import { NetworkRequestsPanel } from "@/components/network-requests-panel";
import { ProfileHandoffStatus } from "@/components/profile-handoff-status";
import { DebugEndpointBlock } from "@/components/profile-info/debug-endpoint";
import {
  DraftSaveBar,
  SavedNote,
  SectionHeader,
  useSavedFlash,
} from "@/components/profile-info/draft-save-bar";
import {
  lockProfileNow,
  ProfileMoreMenu,
  RunInCloudButton,
  RunningBanner,
  RunToggleButton,
  useCanRunRemote,
  useProfileUnlocked,
} from "@/components/profile-info/header-actions";
import { SiteStoragePanel } from "@/components/profile-info/site-storage";
import { ProfileLaunchActivity } from "@/components/profile-launch-activity";
import { ProfileNoteCard } from "@/components/profile-note/note-card";
import { ProfileTagsCard } from "@/components/profile-tags-card";
import { ExportProfileSection } from "@/components/profile-transfer";
import { RestorePoints } from "@/components/restore-points";
import { SharedFingerprintConfigForm } from "@/components/shared-fingerprint-config-form";
import { ProfileTotpSection } from "@/components/totp-code";
import { AnimatedSwitch } from "@/components/ui/animated-switch";
import { Button } from "@/components/ui/button";
import { Checkbox } from "@/components/ui/checkbox";
import {
  ColorPicker,
  ColorPickerEyeDropper,
  ColorPickerFormat,
  ColorPickerHue,
  ColorPickerOutput,
  ColorPickerSelection,
} from "@/components/ui/color-picker";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { SoftFields } from "@/components/ui/field-variant";
import { FOCUS_RING } from "@/components/ui/focus-ring";
import { Input } from "@/components/ui/input";
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Textarea } from "@/components/ui/textarea";
import { LaunchArgumentsEditor } from "@/components/wayfern-config-form";
import { WindowDragArea } from "@/components/window-drag-area";
import { useInputModality } from "@/hooks/use-input-modality";
import { useMotionAllowed } from "@/hooks/use-motion-allowed";
import { useTeamRights } from "@/hooks/use-team-rights";
import { confirmLeave, useUnsavedChanges } from "@/hooks/use-unsaved-changes";
import { translateBackendError } from "@/lib/backend-errors";
import { getProfileIcon, getProfileNativeOs } from "@/lib/browser-utils";
import { getCloudProfileSize, setProfileSync } from "@/lib/cloud-profiles";
import { linesFromText } from "@/lib/lines";
import { MOTION_DURATION, MOTION_EASE_OUT, MOTION_SPRING } from "@/lib/motion";
import { rotateProxyIps } from "@/lib/proxy-rotation";
import { formatDuration, formatTimeAgo } from "@/lib/relative-time";
import type { RemoteHandoffState } from "@/lib/remote-sessions";
import { showErrorToast, showSuccessToast } from "@/lib/toast-utils";
import { playUiSound } from "@/lib/ui-sounds";
import { cn } from "@/lib/utils";
import type {
  BrowserProfile,
  ProfileGroup,
  StoredProxy,
  SyncMode,
  VpnConfig,
  WayfernConfig,
} from "@/types";

/** What the sidebar sections and the header open. They find an action by
 * `id`, never by its translated label. */
type ProfileActionId =
  | "sync"
  | "group"
  | "fingerprint"
  | "synchronizer"
  | "cookiesCopy"
  | "cookiesManage"
  | "saveTemplate"
  | "extension"
  | "delete";

interface ProfileAction {
  id: ProfileActionId;
  icon: React.ReactNode;
  label: string;
  onClick: () => void;
  disabled?: boolean;
  hidden?: boolean;
}

interface ProfileInfoDialogProps {
  isOpen: boolean;
  onClose: () => void;
  presentation?: "modal" | "inspector";
  openMethod?: "pointer" | "keyboard";
  handoffState?: RemoteHandoffState | null;
  profile: BrowserProfile | null;
  storedProxies: StoredProxy[];
  vpnConfigs: VpnConfig[];
  onOpenProfileSyncDialog?: (profile: BrowserProfile) => void;
  onAssignProfilesToGroup?: (profileIds: string[]) => void;
  onConfigureWayfern?: (profile: BrowserProfile) => void;
  onCopyCookiesToProfile?: (profile: BrowserProfile) => void;
  onOpenCookieManagement?: (profile: BrowserProfile) => void;
  onAssignExtensionGroup?: (profileIds: string[]) => void;
  onCloneProfile?: (profile: BrowserProfile) => void;
  onSaveAsTemplate?: (profile: BrowserProfile) => void;
  onDeleteProfile?: (profile: BrowserProfile) => void;
  onLaunchWithSync?: (profile: BrowserProfile) => void;
  crossOsUnlocked?: boolean;
  isRunning?: boolean;
  isDisabled?: boolean;
  isCrossOs?: boolean;
  syncStatuses: Record<string, { status: string; error?: string }>;
  /** Launches a stopped profile or stops a running one, as the row does. */
  onToggleRun?: () => void | Promise<unknown>;
  canToggleRun?: boolean;
  isLaunching?: boolean;
  isStopping?: boolean;
}

function ClearOnCloseToggle({
  profile,
  isDisabled,
}: {
  profile: BrowserProfile;
  isDisabled: boolean;
}) {
  const { t } = useTranslation();
  const [enabled, setEnabled] = React.useState(profile.clear_on_close === true);
  const [saving, setSaving] = React.useState(false);
  const { saved, flash } = useSavedFlash();

  React.useEffect(() => {
    setEnabled(profile.clear_on_close === true);
  }, [profile.clear_on_close]);

  const toggle = async (next: boolean) => {
    setEnabled(next);
    setSaving(true);
    try {
      await invoke("update_profile_clear_on_close", {
        profileId: profile.id,
        clearOnClose: next,
      });
      flash();
    } catch (error) {
      setEnabled(!next);
      showErrorToast(translateBackendError(t, error));
    } finally {
      setSaving(false);
    }
  };

  return (
    <div className="flex items-center gap-3 rounded-lg bg-foreground/5 px-3 py-2">
      <LuEraser className="size-4 shrink-0 text-muted-foreground" />
      <div className="min-w-0 flex-1">
        <p className="flex items-center gap-2 text-sm font-medium">
          {t("clearOnClose.label")}
          <SavedNote saved={saved} className="font-normal" />
        </p>
        <p className="text-[11px] text-muted-foreground">
          {t("clearOnClose.description")}
        </p>
      </div>
      <AnimatedSwitch
        checked={enabled}
        disabled={saving || isDisabled}
        onCheckedChange={(v) => void toggle(v === true)}
        aria-label={t("clearOnClose.label")}
      />
    </div>
  );
}

function SaveDownloadsToggle({
  profile,
  isDisabled,
}: {
  profile: BrowserProfile;
  isDisabled: boolean;
}) {
  const { t } = useTranslation();
  const [choice, setChoice] = React.useState(profile.save_downloads ?? null);
  const [saving, setSaving] = React.useState(false);
  const { saved, flash } = useSavedFlash();

  React.useEffect(() => {
    setChoice(profile.save_downloads ?? null);
  }, [profile.save_downloads]);

  const apply = async (save: boolean, folder: string | null) => {
    const previous = choice;
    setChoice(save ? { folder: folder ?? undefined } : null);
    setSaving(true);
    try {
      const updated = await invoke<BrowserProfile>(
        "set_profile_save_downloads",
        { profileId: profile.id, save, folder },
      );
      setChoice(updated.save_downloads ?? null);
      flash();
    } catch (error) {
      setChoice(previous);
      showErrorToast(translateBackendError(t, error));
    } finally {
      setSaving(false);
    }
  };

  const chooseFolder = async () => {
    const picked = await openDialog({ directory: true, multiple: false });
    if (typeof picked === "string") await apply(true, picked);
  };

  const folder = choice?.folder;
  return (
    <div className="flex items-center gap-3 rounded-lg bg-foreground/5 px-3 py-2">
      <LuDownload className="size-4 shrink-0 text-muted-foreground" />
      <div className="min-w-0 flex-1">
        <p className="flex items-center gap-2 text-sm font-medium">
          {t("saveDownloads.label")}
          <SavedNote saved={saved} className="font-normal" />
        </p>
        <p className="truncate text-[11px] text-muted-foreground">
          {choice
            ? t("saveDownloads.into", {
                folder: folder ?? t("saveDownloads.donutFolder"),
              })
            : t("saveDownloads.description")}
        </p>
        {choice && (
          <div className="mt-1 flex gap-3">
            <button
              type="button"
              disabled={saving || isDisabled}
              onClick={() => void chooseFolder()}
              className={cn(
                "text-[11px] font-medium text-foreground/80 hover:text-foreground disabled:opacity-50",
                FOCUS_RING,
              )}
            >
              {t("saveDownloads.chooseFolder")}
            </button>
            {folder && (
              <button
                type="button"
                disabled={saving || isDisabled}
                onClick={() => void apply(true, null)}
                className={cn(
                  "text-[11px] font-medium text-foreground/80 hover:text-foreground disabled:opacity-50",
                  FOCUS_RING,
                )}
              >
                {t("saveDownloads.useDonutFolder")}
              </button>
            )}
          </div>
        )}
      </div>
      <AnimatedSwitch
        checked={choice !== null}
        disabled={saving || isDisabled}
        onCheckedChange={(v) => void apply(v === true, null)}
        aria-label={t("saveDownloads.label")}
      />
    </div>
  );
}

function InfoCard({
  label,
  value,
  onClick,
  disabled,
}: {
  label: string;
  value: string;
  onClick?: () => void;
  disabled?: boolean;
}) {
  if (onClick)
    return (
      <button
        type="button"
        disabled={disabled}
        onClick={onClick}
        className={cn(
          "min-w-0 rounded-lg bg-foreground/5 px-3 py-2.5 text-left transition-colors hover:bg-foreground/8 disabled:opacity-50",
          FOCUS_RING,
        )}
      >
        <span className="block text-xs text-muted-foreground">{label}</span>
        <span className="mt-0.5 block break-words text-sm">{value}</span>
      </button>
    );
  return (
    <div className="rounded-lg bg-foreground/5 px-3 py-2.5">
      <p className="text-xs text-muted-foreground">{label}</p>
      <p className="mt-0.5 break-words text-sm">{value}</p>
    </div>
  );
}

function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024)
    return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

/**
 * Shows the total bytes routed through Donut's local proxy worker for this
 * profile. Only counts traffic flowing through the donut-proxy binary — not
 * the browser's full network usage, hence the "Local" qualifier.
 */
function LocalDataTransferCard({
  profileId,
  t,
}: {
  profileId: string;
  t: TFunction;
}) {
  type Snapshot = {
    total_bytes_sent: number;
    total_bytes_received: number;
  };
  const [value, setValue] = React.useState<string>("—");

  React.useEffect(() => {
    let mounted = true;
    const fetchSnapshot = async () => {
      try {
        const snap = await invoke<Snapshot | null>(
          "get_profile_traffic_snapshot",
          { profileId },
        );
        if (!mounted) return;
        if (!snap) {
          setValue("0 B");
          return;
        }
        setValue(
          formatBytes(snap.total_bytes_sent + snap.total_bytes_received),
        );
      } catch {
        if (mounted) setValue("—");
      }
    };
    void fetchSnapshot();
    const interval = window.setInterval(fetchSnapshot, 5000);
    return () => {
      mounted = false;
      window.clearInterval(interval);
    };
  }, [profileId]);

  return (
    <InfoCard label={t("profileInfo.fields.localDataTransfer")} value={value} />
  );
}

interface ProfileActivity {
  launches: number;
  run_seconds: number;
  running_since?: number;
}

/** Launches and run time on this device; the open session counts too. */
function ActivityCards({ profileId }: { profileId: string }) {
  const { t, i18n } = useTranslation();
  const [activity, setActivity] = React.useState<ProfileActivity | null>(null);

  React.useEffect(() => {
    let mounted = true;
    invoke<ProfileActivity>("get_profile_activity", { profileId })
      .then((next) => {
        if (mounted) setActivity(next);
      })
      .catch(() => {
        if (mounted) setActivity(null);
      });
    return () => {
      mounted = false;
    };
  }, [profileId]);

  const now = Math.floor(Date.now() / 1000);
  const seconds = activity
    ? activity.run_seconds +
      (activity.running_since ? now - activity.running_since : 0)
    : null;
  return (
    <>
      <InfoCard
        label={t("profileInfo.fields.totalSessions")}
        value={
          activity
            ? new Intl.NumberFormat(i18n.language).format(activity.launches)
            : "—"
        }
      />
      <InfoCard
        label={t("profileInfo.fields.runTime")}
        value={seconds === null ? "—" : formatDuration(seconds, i18n.language)}
      />
    </>
  );
}

// Shown only for legacy profiles that predate the feature and have no stored
// color yet (new profiles get a backend-derived one at creation/launch).
const DEFAULT_SWATCH_COLOR = "#94a3b8";

function WindowColorSwatch({ profile }: { profile: BrowserProfile }) {
  const { t } = useTranslation();
  const [color, setColor] = React.useState(profile.window_color);
  const { saved, flash } = useSavedFlash();
  // The picker stays mounted while the popup closes and can still report a
  // color, rounded once more. Only a color chosen while it is open counts.
  const picking = React.useRef(false);

  React.useEffect(() => {
    setColor(profile.window_color);
  }, [profile.window_color]);

  const persist = React.useCallback(
    async (hex: string) => {
      try {
        await invoke("update_profile_window_color", {
          profileId: profile.id,
          windowColor: hex,
        });
        flash();
      } catch (error) {
        setColor(profile.window_color);
        showErrorToast(translateBackendError(t, error));
      }
    },
    [profile.id, profile.window_color, flash, t],
  );

  return (
    <div className="flex shrink-0 flex-col items-center gap-1">
      <Popover
        onOpenChange={(open) => {
          picking.current = open;
          if (!open && color && color !== profile.window_color)
            void persist(color);
        }}
      >
        <PopoverTrigger asChild>
          <button
            type="button"
            aria-label={t("profileInfo.fields.windowColor")}
            title={t("profileInfo.fields.windowColor")}
            className={cn(
              "size-9 shrink-0 cursor-pointer rounded-lg border shadow-sm",
              FOCUS_RING,
            )}
            style={{ backgroundColor: color ?? DEFAULT_SWATCH_COLOR }}
          />
        </PopoverTrigger>
        <PopoverContent align="end" sideOffset={6} className="w-[264px] p-3">
          <ColorPicker
            className="rounded-md border bg-background p-3 shadow-sm"
            value={color ?? DEFAULT_SWATCH_COLOR}
            onColorChange={([r, g, b]) => {
              if (!picking.current) return;
              setColor(Color({ r, g, b }).hex().toLowerCase());
            }}
          >
            <ColorPickerSelection className="h-32 rounded" />
            <div className="mt-3 flex items-center gap-3">
              <ColorPickerEyeDropper />
              <ColorPickerHue className="flex-1" />
            </div>
            <div className="mt-3 flex items-center gap-2">
              <ColorPickerOutput />
              <ColorPickerFormat />
            </div>
          </ColorPicker>
        </PopoverContent>
      </Popover>
      {saved ? (
        <SavedNote saved />
      ) : (
        <span className="max-w-20 text-center text-[11px] text-muted-foreground">
          {t("profileInfo.fields.windowColor")}
        </span>
      )}
    </div>
  );
}

function profileInfoFocusSurfaces(surface: HTMLElement): HTMLElement[] {
  const surfaces = [surface];
  const seen = new Set<HTMLElement>(surfaces);
  for (let index = 0; index < surfaces.length; index++) {
    for (const trigger of surfaces[index].querySelectorAll(
      '[aria-expanded="true"][aria-controls]',
    )) {
      for (const id of trigger.getAttribute("aria-controls")?.split(/\s+/) ??
        []) {
        const popup = surface.ownerDocument.getElementById(id);
        if (popup && !seen.has(popup)) {
          seen.add(popup);
          surfaces.push(popup);
        }
      }
    }
  }
  return surfaces;
}

export function ProfileInfoDialog(props: ProfileInfoDialogProps) {
  const { t } = useTranslation();
  const motionAllowed = useMotionAllowed();
  const inputModality = useInputModality();
  const {
    isOpen,
    onClose,
    profile,
    presentation = "modal",
    openMethod = inputModality,
  } = props;
  const [section, setSection] = React.useState<ProfileSection>("overview");
  // Every way out of the panel, and every section switch, asks first when a
  // section keeps a draft that is not saved.
  const requestClose = React.useCallback(async () => {
    if (await confirmLeave()) onClose();
  }, [onClose]);
  const requestSection = React.useCallback(
    async (next: ProfileSection) => {
      if (next === section) return;
      if (await confirmLeave()) setSection(next);
    },
    [section],
  );
  const surfaceRef = React.useRef<HTMLDivElement>(null);
  const returnFocusRef = React.useRef<HTMLElement | null>(null);
  const titleId = React.useId();
  const isModal = presentation === "modal";
  const previousProfileId = React.useRef(profile?.id);
  FocusGuards.useFocusGuards();

  React.useLayoutEffect(() => {
    if (!isOpen) return;
    const activeElement = document.activeElement;
    if (
      activeElement instanceof HTMLElement &&
      !surfaceRef.current?.contains(activeElement)
    ) {
      returnFocusRef.current = activeElement;
    }
  }, [isOpen]);

  React.useEffect(() => {
    if (!isOpen || !isModal || !surfaceRef.current) return;
    // An open picker may already hide the inspector itself. Keep its owned
    // portal accessible while that picker continues to manage its own layer.
    return hideOthers(profileInfoFocusSurfaces(surfaceRef.current));
  }, [isOpen, isModal]);

  React.useLayoutEffect(() => {
    const changedProfile = previousProfileId.current !== profile?.id;
    previousProfileId.current = profile?.id;
    if (isOpen && changedProfile && openMethod === "keyboard") {
      surfaceRef.current
        ?.querySelector<HTMLElement>('[aria-current="location"]')
        ?.focus({ preventScroll: true });
    }
  }, [isOpen, openMethod, profile?.id]);

  React.useLayoutEffect(() => {
    const surface = surfaceRef.current;
    if (
      isOpen &&
      isModal &&
      surface &&
      !profileInfoFocusSurfaces(surface).some((node) =>
        node.contains(document.activeElement),
      )
    ) {
      surface
        .querySelector<HTMLElement>('[aria-current="location"]')
        ?.focus({ preventScroll: true });
    }
  }, [isOpen, isModal]);

  const restoreFocus = (event: Event) => {
    event.preventDefault();
    const activeElement = document.activeElement;
    const returnTarget =
      returnFocusRef.current?.isConnected &&
      returnFocusRef.current !== document.body
        ? returnFocusRef.current
        : Array.from(
            document.querySelectorAll<HTMLElement>(
              '[data-slot="profile-inspect-trigger"]',
            ),
          ).find((trigger) => trigger.dataset.profileId === profile?.id);
    // A profile action may have opened another dialog. Its focus wins.
    if (
      returnTarget &&
      (activeElement === document.body ||
        (activeElement instanceof Node &&
          surfaceRef.current?.contains(activeElement)))
    ) {
      returnTarget.focus({ preventScroll: true });
    }
  };

  if (!profile || !isOpen) return null;

  // Dialog.Content changes component type when modal changes. Composing the
  // same Radix primitives keeps the form DOM and drafts through window resizes.
  return (
    <DialogPrimitive.Root
      open={isOpen}
      modal={isModal}
      onOpenChange={(open) => {
        if (!open) void requestClose();
      }}
    >
      {isModal && (
        <div
          data-slot="dialog-overlay"
          className="pointer-events-auto fixed inset-0 z-9999 bg-background/50"
        >
          <div
            data-tauri-drag-region
            data-window-drag-area="true"
            aria-hidden="true"
            className="absolute inset-x-0 top-0 h-11"
          />
          <WindowDragArea />
        </div>
      )}
      <FocusScope.Root
        asChild
        trapped={isModal}
        loop={isModal}
        onMountAutoFocus={(event) => {
          event.preventDefault();
          if (isModal || openMethod === "keyboard") {
            surfaceRef.current
              ?.querySelector<HTMLElement>('[aria-current="location"]')
              ?.focus({ preventScroll: true });
          }
        }}
        onUnmountAutoFocus={restoreFocus}
      >
        <DismissableLayer.Root
          asChild
          disableOutsidePointerEvents={isModal}
          deferPointerDownOutside
          onDismiss={() => void requestClose()}
          onFocusOutside={(event) => event.preventDefault()}
          onPointerDownOutside={(event) => {
            const original = event.detail.originalEvent;
            if (
              original.button === 2 ||
              (original.button === 0 && original.ctrlKey)
            ) {
              event.preventDefault();
            }
          }}
          onInteractOutside={(event) => {
            if (!isModal) event.preventDefault();
            const target = event.target;
            if (target instanceof Element) {
              if (target.closest('[data-window-drag-area="true"]')) {
                event.preventDefault();
              }
              const trigger = target.closest<HTMLElement>(
                '[data-slot="profile-inspect-trigger"]',
              );
              if (trigger) returnFocusRef.current = trigger;
            }
          }}
        >
          <motion.div
            ref={surfaceRef}
            role="dialog"
            aria-modal={isModal || undefined}
            aria-labelledby={titleId}
            data-slot={isModal ? "dialog-content" : "profile-inspector"}
            data-profile-id={profile.id}
            // The table's inspector slot slides in from x 24 on the same
            // spring, so only the modal enters by itself: it grows from its
            // center.
            initial={
              motionAllowed && openMethod !== "keyboard" && isModal
                ? { scale: 0.97 }
                : false
            }
            animate={{ scale: 1 }}
            transition={MOTION_SPRING.page}
            className={cn(
              "@container/profile-info flex min-h-0 min-w-0 shrink-0 flex-col overflow-hidden rounded-lg bg-card text-card-foreground",
              isModal
                ? "fixed top-1/2 left-1/2 z-10000 h-[min(clamp(30rem,80vh,48rem),calc(100vh-3rem))] w-[calc(100%-2rem)] max-w-[60rem] -translate-1/2"
                : "h-full w-[29rem]",
            )}
          >
            <DialogPrimitive.Title id={titleId} className="sr-only">
              {t("profileInfo.title")}: {profile.name}
            </DialogPrimitive.Title>
            <ProfileInfoContents
              key={profile.id}
              {...props}
              onRequestClose={requestClose}
              section={section}
              onSectionChange={(next) => void requestSection(next)}
            />
          </motion.div>
        </DismissableLayer.Root>
      </FocusScope.Root>
    </DialogPrimitive.Root>
  );
}

function ProfileInfoContents({
  isOpen,
  onClose,
  profile,
  handoffState,
  storedProxies,
  vpnConfigs,
  onOpenProfileSyncDialog,
  onAssignProfilesToGroup,
  onConfigureWayfern,
  onCopyCookiesToProfile,
  onOpenCookieManagement,
  onAssignExtensionGroup,
  onCloneProfile,
  onSaveAsTemplate,
  onDeleteProfile,
  onLaunchWithSync,
  crossOsUnlocked = false,
  isRunning = false,
  isDisabled = false,
  isCrossOs = false,
  syncStatuses,
  onToggleRun,
  canToggleRun = true,
  isLaunching = false,
  isStopping = false,
  onRequestClose,
  section,
  onSectionChange,
}: ProfileInfoDialogProps & {
  onRequestClose: () => Promise<void>;
  section: ProfileSection;
  onSectionChange: (section: ProfileSection) => void;
}) {
  const { t } = useTranslation();
  const rights = useTeamRights();
  const [copied, setCopied] = React.useState(false);
  const [groupName, setGroupName] = React.useState<string | null>(null);
  const [extensionGroupName, setExtensionGroupName] = React.useState<
    string | null
  >(null);

  React.useEffect(() => {
    let current = true;
    setGroupName(null);
    if (!isOpen || !profile?.group_id) {
      return;
    }
    void (async () => {
      try {
        const groups = await invoke<ProfileGroup[]>("get_groups");
        const group = groups.find((g) => g.id === profile.group_id);
        if (current) setGroupName(group?.name ?? null);
      } catch {
        if (current) setGroupName(null);
      }
    })();
    return () => {
      current = false;
    };
  }, [isOpen, profile?.group_id]);

  React.useEffect(() => {
    let current = true;
    setExtensionGroupName(null);
    if (!isOpen || !profile?.extension_group_id) {
      return;
    }
    void (async () => {
      try {
        const group = await invoke<{ name: string } | null>(
          "get_extension_group_for_profile",
          { profileId: profile.id },
        );
        if (current) setExtensionGroupName(group?.name ?? null);
      } catch {
        if (current) setExtensionGroupName(null);
      }
    })();
    return () => {
      current = false;
    };
  }, [isOpen, profile?.extension_group_id, profile?.id]);

  React.useEffect(() => {
    if (!isOpen) {
      setCopied(false);
    }
  }, [isOpen]);

  if (!profile) return null;

  const mayEdit = rights.may("edit", profile);
  const mayUseCookies = rights.may("cookies", profile);
  const ProfileIcon = getProfileIcon(profile);
  const isWayfern = profile.browser === "wayfern";
  const isDeleteDisabled = isRunning;

  const proxyName = profile.proxy_id
    ? storedProxies.find((p) => p.id === profile.proxy_id)?.name
    : null;
  const vpnName = profile.vpn_id
    ? vpnConfigs.find((v) => v.id === profile.vpn_id)?.name
    : null;
  const networkLabel = vpnName
    ? t("profileInfo.network.vpnLabel", { name: vpnName })
    : proxyName
      ? t("profileInfo.network.proxyLabel", { name: proxyName })
      : t("profileInfo.values.none");

  const syncStatus = syncStatuses[profile.id];
  const syncMode = profile.sync_mode ?? "Disabled";

  const handleCopyId = async () => {
    try {
      await navigator.clipboard.writeText(profile.id);
      playUiSound("copy");
      setCopied(true);
      setTimeout(() => {
        setCopied(false);
      }, 2000);
    } catch {
      // The clipboard refused; the id stays on screen to select by hand.
    }
  };

  // An action that opens another surface closes the panel, so a draft gets
  // its Save, Discard or Stay first.
  const handleAction = (action: () => void) => {
    void (async () => {
      if (!(await confirmLeave())) return;
      onClose();
      action();
    })();
  };

  const actions: ProfileAction[] = [
    {
      id: "sync",
      icon: <LuRefreshCw className="size-4" />,
      label: t("profiles.actions.syncSettings"),
      onClick: () => {
        handleAction(() => onOpenProfileSyncDialog?.(profile));
      },
      disabled: isCrossOs,
      hidden: profile.ephemeral === true,
    },
    {
      id: "group",
      icon: <LuGroup className="size-4" />,
      label: t("profiles.actions.assignToGroup"),
      onClick: () => {
        handleAction(() => onAssignProfilesToGroup?.([profile.id]));
      },
      disabled: isDisabled,
      hidden: !mayEdit,
    },
    {
      id: "fingerprint",
      icon: <LuFingerprint className="size-4" />,
      label: t("profiles.actions.changeFingerprint"),
      onClick: () => {
        handleAction(() => onConfigureWayfern?.(profile));
      },
      // Viewing and editing fingerprints both require an active paid plan.
      disabled: isDisabled || !crossOsUnlocked,
      hidden: !isWayfern || !onConfigureWayfern,
    },
    {
      id: "synchronizer",
      icon: <LuUsers className="size-4" />,
      label: t("profiles.synchronizer.launchWithSync"),
      onClick: () => {
        handleAction(() => onLaunchWithSync?.(profile));
      },
      disabled: isDisabled || isRunning || !crossOsUnlocked,
      hidden:
        profile.browser !== "wayfern" ||
        !onLaunchWithSync ||
        !rights.may("start", profile),
    },
    {
      id: "cookiesCopy",
      icon: <LuCopy className="size-4" />,
      label: t("profiles.actions.copyCookiesToProfile"),
      onClick: () => {
        handleAction(() => onCopyCookiesToProfile?.(profile));
      },
      disabled: isDisabled,
      hidden:
        !isWayfern ||
        profile.ephemeral === true ||
        !onCopyCookiesToProfile ||
        !mayUseCookies,
    },
    {
      id: "cookiesManage",
      icon: <LuCookie className="size-4" />,
      label: t("profileInfo.actions.manageCookies"),
      onClick: () => {
        handleAction(() => onOpenCookieManagement?.(profile));
      },
      disabled: isDisabled,
      hidden:
        !isWayfern ||
        profile.ephemeral === true ||
        !onOpenCookieManagement ||
        !mayUseCookies,
    },
    {
      id: "saveTemplate",
      icon: <LuLayoutTemplate className="size-4" />,
      label: t("templates.saveCurrent"),
      onClick: () => {
        handleAction(() => onSaveAsTemplate?.(profile));
      },
      hidden: !onSaveAsTemplate || !rights.mayShared("create"),
    },
    {
      id: "extension",
      icon: <LuPuzzle className="size-4" />,
      label: t("profileInfo.actions.assignExtensionGroup"),
      onClick: () => {
        handleAction(() => onAssignExtensionGroup?.([profile.id]));
      },
      disabled: isDisabled,
      hidden: profile.ephemeral === true || !mayEdit,
    },
    {
      id: "delete",
      icon: <LuTrash2 className="size-4" />,
      label: t("profiles.actions.delete"),
      onClick: () => {
        handleAction(() => onDeleteProfile?.(profile));
      },
      disabled: isDeleteDisabled,
      hidden: !rights.may("delete", profile),
    },
  ];

  const visibleActions = actions.filter((a) => !a.hidden);

  return (
    <ProfileInfoLayout
      profile={profile}
      ProfileIcon={ProfileIcon}
      isRunning={isRunning}
      isDisabled={isDisabled || !mayEdit}
      isBusy={isDisabled}
      mayStart={rights.may("start", profile)}
      mayTakeOut={rights.may("takeOut", profile)}
      networkLabel={networkLabel}
      groupName={groupName}
      extensionGroupName={extensionGroupName}
      syncMode={syncMode}
      syncStatus={syncStatus}
      handoffStatus={
        <ProfileHandoffStatus
          profileId={profile.id}
          state={handoffState ?? null}
          syncStatus={syncStatus}
          onOpenSync={
            onOpenProfileSyncDialog
              ? () => handleAction(() => onOpenProfileSyncDialog(profile))
              : undefined
          }
        />
      }
      storedProxies={storedProxies}
      vpnConfigs={vpnConfigs}
      copied={copied}
      handleCopyId={handleCopyId}
      onClose={() => void onRequestClose()}
      onCloneProfile={rights.mayDuplicate(profile) ? onCloneProfile : undefined}
      handoffState={handoffState ?? null}
      crossOsUnlocked={crossOsUnlocked}
      onToggleRun={onToggleRun}
      canToggleRun={canToggleRun}
      isLaunching={isLaunching}
      isStopping={isStopping}
      visibleActions={visibleActions}
      section={section}
      onSectionChange={onSectionChange}
      t={t}
    />
  );
}

interface ProfileInfoLayoutProps {
  section: ProfileSection;
  onSectionChange: (section: ProfileSection) => void;
  profile: BrowserProfile;
  ProfileIcon: React.ComponentType<{ className?: string }>;
  isRunning: boolean;
  /** Its settings cannot be changed now, or not by this member. */
  isDisabled: boolean;
  /** It runs, starts or stops. */
  isBusy: boolean;
  mayStart: boolean;
  mayTakeOut: boolean;
  networkLabel: string;
  groupName: string | null;
  extensionGroupName: string | null;
  syncMode: string;
  syncStatus: { status: string; error?: string } | undefined;
  handoffStatus: React.ReactNode;
  copied: boolean;
  storedProxies: StoredProxy[];
  vpnConfigs: VpnConfig[];
  handleCopyId: () => Promise<void>;
  onClose: () => void;
  onCloneProfile?: (profile: BrowserProfile) => void;
  handoffState: RemoteHandoffState | null;
  crossOsUnlocked: boolean;
  onToggleRun?: () => void | Promise<unknown>;
  canToggleRun: boolean;
  isLaunching: boolean;
  isStopping: boolean;
  visibleActions: ProfileAction[];
  t: TFunction;
}

type ProfileSection =
  | "overview"
  | "fingerprint"
  | "network"
  | "launch"
  | "data"
  | "security"
  | "activity";

function ProfileInfoLayout({
  section: requestedSection,
  onSectionChange,
  profile,
  ProfileIcon,
  isRunning,
  isDisabled,
  isBusy,
  mayStart,
  mayTakeOut,
  networkLabel,
  groupName,
  extensionGroupName,
  syncMode,
  syncStatus,
  handoffStatus,
  storedProxies,
  vpnConfigs,
  copied,
  handleCopyId,
  onClose,
  onCloneProfile,
  handoffState,
  crossOsUnlocked,
  onToggleRun,
  canToggleRun,
  isLaunching,
  isStopping,
  visibleActions,
  t,
}: ProfileInfoLayoutProps) {
  const { i18n } = useTranslation();
  const contentId = React.useId();
  const motionAllowed = useMotionAllowed();
  const [unlocked, recheckUnlocked] = useProfileUnlocked(profile, isRunning);
  const canLock = unlocked && !isRunning && !isLaunching && !isStopping;
  const lockNow = async () => {
    if (await lockProfileNow(profile, t as never)) recheckUnlocked();
  };
  const canRunRemote = useCanRunRemote(profile, isRunning, handoffState);

  // Map sidebar items to existing actions by their stable, language-independent
  // `id`, so clicking a section triggers the existing dialog handler. Matching
  // on `label` would break for every non-English locale (the labels are
  // translated) and hide whole sections.
  const findAction = React.useCallback(
    (id: ProfileActionId) => visibleActions.find((a) => a.id === id),
    [visibleActions],
  );

  // An ephemeral profile is discarded when the browser closes, so it has
  // nowhere to keep cookies, extensions or a synced copy. The sections were
  // hidden outright, which left no way to discover that and read as the app
  // being broken or the plan lacking the feature. Keep them listed and explain.
  const isEphemeral = profile.ephemeral === true;
  const isWayfernProfile = profile.browser === "wayfern";

  const deleteAction = findAction("delete");
  const fingerprintAction = findAction("fingerprint");
  const cookiesManageAction = findAction("cookiesManage");
  const cookiesCopyAction = findAction("cookiesCopy");
  const cookiesAction = cookiesManageAction ?? cookiesCopyAction;
  const extensionAction = findAction("extension");
  const saveTemplateAction = findAction("saveTemplate");
  const syncAction = findAction("sync");
  const synchronizerAction = findAction("synchronizer");

  // Cookie count is fetched at the layout level so the sidebar badge can
  // surface it without waiting for the user to open the Cookies section.
  // The effect deps must be primitive — `cookiesAction` is a new object
  // every render and using it directly here caused an infinite re-render
  // loop that froze the entire app when the dialog opened.
  // Skipped while running: the cookie DB is held by the browser and we
  // don't want to compete for its lock from the badge fetch.
  const cookiesSupported = !!cookiesAction;
  const [cookieCount, setCookieCount] = React.useState<number | null>(null);
  React.useEffect(() => {
    if (!cookiesSupported || isRunning) {
      setCookieCount(null);
      return;
    }
    let mounted = true;
    void (async () => {
      try {
        const data = await invoke<{ total_count: number }>(
          "get_profile_cookie_stats",
          { profileId: profile.id },
        );
        if (mounted) setCookieCount(data.total_count);
      } catch {
        if (mounted) setCookieCount(null);
      }
    })();
    return () => {
      mounted = false;
    };
  }, [profile.id, cookiesSupported, isRunning]);

  const showCookies = !!cookiesAction || (isEphemeral && isWayfernProfile);
  const showExtensions = !!extensionAction || isEphemeral;
  const showSync = !!syncAction || isEphemeral;
  // Nothing to carry: an ephemeral profile keeps no data between launches
  // and a temporary one is deleted when its browser stops.
  const showTransfer = !isEphemeral && profile.temporary !== true && mayTakeOut;

  const sidebarItems: {
    id: ProfileSection;
    icon: React.ReactNode;
    label: string;
    badge?: string;
    destructive?: boolean;
    hidden?: boolean;
  }[] = [
    {
      id: "overview",
      icon: <LuClipboard className="size-3.5" />,
      label: t("profileInfo.sections.overview"),
    },
    {
      id: "fingerprint",
      icon: <LuFingerprint className="size-3.5" />,
      label: t("profileInfo.sections.fingerprint"),
      badge: profile.password_protected
        ? t("profileInfo.badges.locked")
        : undefined,
      hidden: !fingerprintAction,
    },
    {
      id: "network",
      icon: <LuGlobe className="size-3.5" />,
      label: t("profileInfo.sections.network"),
      badge: profile.proxy_id || profile.vpn_id ? networkLabel : undefined,
    },
    {
      id: "launch",
      icon: <LuHouse className="size-3.5" />,
      label: t("profileInfo.sections.launch"),
      badge: profile.launch_hook
        ? t("profileInfo.badges.active")
        : profile.start_urls?.length
          ? String(profile.start_urls.length)
          : (extensionGroupName ?? undefined),
    },
    {
      id: "data",
      icon: <LuCookie className="size-3.5" />,
      label: t("profileInfo.sections.data"),
      badge:
        cookieCount !== null && cookieCount > 0
          ? cookieCount.toLocaleString()
          : undefined,
      hidden: !showCookies && !showSync && !showTransfer,
    },
    {
      id: "security",
      icon: <LuKey className="size-3.5" />,
      label: t("profileInfo.sections.security"),
    },
    {
      id: "activity",
      icon: <LuActivity className="size-3.5" />,
      label: t("profileInfo.sections.activity"),
    },
  ];
  const section = sidebarItems.some(
    (item) => item.id === requestedSection && !item.hidden,
  )
    ? requestedSection
    : "overview";

  // A section switch slides in from the side of the section it came from.
  const sectionOrder = sidebarItems
    .filter((it) => !it.hidden)
    .map((it) => it.id);
  const lastSection = React.useRef(section);
  const slideFrom = React.useRef(0);
  if (lastSection.current !== section) {
    slideFrom.current =
      sectionOrder.indexOf(section) >= sectionOrder.indexOf(lastSection.current)
        ? 1
        : -1;
    lastSection.current = section;
  }

  const runningHere = isRunning && handoffState !== "running";

  return (
    <SoftFields>
      {/* Top bar */}
      <div className="flex min-h-11 shrink-0 items-center gap-1.5 px-3 py-2">
        <p
          className="min-w-0 flex-1 truncate px-1 text-xs font-medium"
          title={profile.name}
        >
          {profile.name}
        </p>
        {canRunRemote && mayStart && <RunInCloudButton profile={profile} />}
        {onToggleRun && (
          <RunToggleButton
            profile={profile}
            isRunning={isRunning}
            isLaunching={isLaunching}
            isStopping={isStopping}
            canToggle={canToggleRun}
            onToggle={onToggleRun}
          />
        )}
        <ProfileMoreMenu
          profile={profile}
          onDuplicate={
            onCloneProfile ? () => onCloneProfile(profile) : undefined
          }
          duplicateDisabled={isBusy}
          onSaveTemplate={saveTemplateAction?.onClick}
          saveTemplateLabel={saveTemplateAction?.label}
          onLock={canLock ? () => void lockNow() : undefined}
          onDelete={deleteAction?.onClick}
          deleteDisabled={deleteAction?.disabled}
        />
        <button
          type="button"
          data-slot="profile-info-close"
          aria-label={t("profileInfo.aria.close", { name: profile.name })}
          onClick={onClose}
          className={cn(
            "grid size-7 shrink-0 place-items-center rounded-md text-muted-foreground transition-colors duration-100 hover:bg-foreground/8 hover:text-foreground",
            FOCUS_RING,
          )}
        >
          <LuX className="size-3.5" />
        </button>
      </div>

      {runningHere && (
        <RunningBanner
          profile={profile}
          canStop={canToggleRun}
          isStopping={isStopping}
          onStop={onToggleRun}
        />
      )}

      {/* Body */}
      <div className="flex min-h-0 flex-1 flex-col @[40rem]/profile-info:flex-row">
        {/* Sidebar */}
        <nav
          aria-label={t("profileMotion.inspectorSections")}
          data-slot="profile-info-sections"
          className="flex max-h-[40%] shrink-0 flex-wrap gap-1 overflow-y-auto px-3 py-2 @[40rem]/profile-info:max-h-none @[40rem]/profile-info:w-44 @[40rem]/profile-info:flex-col @[40rem]/profile-info:flex-nowrap @[40rem]/profile-info:px-2"
        >
          {sidebarItems
            .filter((it) => !it.hidden)
            .map((it) => {
              const active = section === it.id;
              return (
                <button
                  key={it.id}
                  type="button"
                  data-slot="profile-info-section"
                  data-section={it.id}
                  aria-current={active ? "location" : undefined}
                  aria-controls={contentId}
                  onClick={() => onSectionChange(it.id)}
                  className={cn(
                    "relative isolate flex min-h-8 max-w-full items-center gap-2 rounded-md px-2 py-1.5 text-left text-xs transition-colors duration-100",
                    FOCUS_RING,
                    active
                      ? "text-foreground"
                      : "text-muted-foreground hover:bg-foreground/5 hover:text-foreground",
                  )}
                >
                  {active && (
                    <motion.span
                      aria-hidden="true"
                      layoutId={
                        motionAllowed
                          ? "profile-info-active-section"
                          : undefined
                      }
                      transition={MOTION_SPRING.position}
                      className="absolute inset-0 -z-10 rounded-md bg-foreground/8"
                    />
                  )}
                  <span className="shrink-0">{it.icon}</span>
                  <span className="min-w-0 flex-1 break-words">{it.label}</span>
                  {it.badge && (
                    <span
                      title={it.badge}
                      className={cn(
                        "hidden max-w-[64px] truncate text-[11px] @[40rem]/profile-info:inline",
                        active ? "opacity-80" : "text-muted-foreground",
                      )}
                    >
                      {it.badge}
                    </span>
                  )}
                </button>
              );
            })}
        </nav>

        {/* Main */}
        <div
          id={contentId}
          data-slot="profile-info-content"
          data-profile-id={profile.id}
          data-section={section}
          className="flex min-h-0 min-w-0 flex-1 flex-col overflow-y-auto overscroll-contain p-4"
        >
          <motion.div
            key={section}
            data-slot="profile-info-section-body"
            initial={
              motionAllowed && slideFrom.current !== 0
                ? { x: 8 * slideFrom.current }
                : false
            }
            animate={{ x: 0 }}
            transition={{
              duration: MOTION_DURATION.base,
              ease: MOTION_EASE_OUT,
            }}
            className="flex min-h-full flex-none flex-col"
          >
            {section === "overview" && (
              <div className="flex flex-col gap-3">
                {/* Hero */}
                <div className="flex items-center gap-3">
                  <ProfileIcon className="size-7 shrink-0 text-foreground" />
                  <div className="min-w-0 flex-1">
                    <div className="flex items-center gap-1.5">
                      <h3 className="break-words text-base font-medium">
                        {profile.name}
                      </h3>
                    </div>
                    <div className="mt-1 flex flex-wrap items-center gap-1.5 text-[11px]">
                      <span className="font-mono text-muted-foreground">
                        {profile.version}
                      </span>
                    </div>
                  </div>
                  <WindowColorSwatch profile={profile} />
                </div>

                {handoffStatus}
                <ProfileLaunchActivity
                  profileId={profile.id}
                  running={isRunning}
                />
                {!isEphemeral && (
                  <SiteStoragePanel profile={profile} isRunning={isRunning} />
                )}

                {/* ID */}
                <div className="flex items-center gap-2 rounded-lg bg-foreground/5 px-3 py-2">
                  <span className="shrink-0 text-xs font-medium text-muted-foreground">
                    {t("profiles.table.profileId")}
                  </span>
                  <span
                    className="min-w-0 flex-1 truncate font-mono text-xs"
                    title={profile.id}
                  >
                    {profile.id}
                  </span>
                  <button
                    type="button"
                    onClick={() => void handleCopyId()}
                    className={cn(
                      "shrink-0 rounded-sm text-muted-foreground transition-colors hover:text-foreground",
                      FOCUS_RING,
                    )}
                    aria-label={
                      copied
                        ? t("common.buttons.copied")
                        : t("profileInfo.aria.copyId", { name: profile.name })
                    }
                  >
                    {copied ? (
                      <LuClipboardCheck className="size-3.5" />
                    ) : (
                      <LuClipboard className="size-3.5" />
                    )}
                  </button>
                </div>

                {/* 2x2 cards */}
                <div className="grid grid-cols-2 gap-2">
                  <InfoCard
                    label={t("profileInfo.fields.group")}
                    value={groupName ?? t("profileInfo.values.none")}
                    onClick={findAction("group")?.onClick}
                    disabled={findAction("group")?.disabled}
                  />
                  <InfoCard
                    label={t("profileInfo.fields.proxyVpn")}
                    value={networkLabel}
                    onClick={() => onSectionChange("network")}
                  />
                  <ProfileTagsCard
                    key={`${profile.id}:tags`}
                    profile={profile}
                    disabled={isDisabled}
                  />
                  <ProfileNoteCard
                    key={`${profile.id}:note`}
                    profile={profile}
                    disabled={isDisabled}
                  />
                </div>

                {/* Activity */}
                <div className="mt-1 flex flex-col gap-1.5">
                  <span className="text-xs font-medium text-muted-foreground">
                    {t("profileInfo.sections.activity")}
                  </span>
                  <div className="grid grid-cols-2 gap-2">
                    <InfoCard
                      label={t("profileInfo.fields.created")}
                      value={
                        profile.created_at
                          ? new Date(profile.created_at * 1000).toLocaleString(
                              undefined,
                              { dateStyle: "medium", timeStyle: "short" },
                            )
                          : t("profileInfo.values.unknown")
                      }
                    />
                    {profile.external_id && (
                      <InfoCard
                        label={t("importTable.fields.externalId")}
                        value={profile.external_id}
                      />
                    )}
                    <InfoCard
                      label={t("profileInfo.fields.lastLaunched")}
                      value={
                        isRunning
                          ? t("profileInfo.values.activeNow")
                          : profile.last_launch
                            ? formatTimeAgo(
                                profile.last_launch,
                                Math.floor(Date.now() / 1000),
                                i18n.language,
                              )
                            : t("profileInfo.values.never")
                      }
                    />
                    {/* Read again when the browser starts or stops. */}
                    <ActivityCards
                      key={`${profile.id}:${isRunning}`}
                      profileId={profile.id}
                    />
                    <LocalDataTransferCard profileId={profile.id} t={t} />
                  </div>
                </div>

                {!profile.ephemeral && !profile.password_protected && (
                  <ClearOnCloseToggle
                    profile={profile}
                    isDisabled={isDisabled}
                  />
                )}

                <SaveDownloadsToggle
                  profile={profile}
                  isDisabled={isDisabled}
                />

                {profile.created_by_email && (
                  <div className="rounded-lg bg-foreground/5 px-3 py-2">
                    <p className="text-xs font-medium text-muted-foreground">
                      {t("sync.team.title")}
                    </p>
                    <p className="mt-0.5 text-sm">
                      {t("sync.team.createdBy", {
                        email: profile.created_by_email,
                      })}
                    </p>
                  </div>
                )}
              </div>
            )}

            {section === "fingerprint" && (
              <FingerprintSectionInline
                profile={profile}
                isDisabled={isDisabled}
                crossOsUnlocked={crossOsUnlocked}
                t={t}
              />
            )}

            {section === "network" && (
              <div className="flex flex-col gap-8">
                <NetworkSectionInline
                  profile={profile}
                  storedProxies={storedProxies}
                  vpnConfigs={vpnConfigs}
                  isDisabled={isDisabled}
                  t={t}
                />
                <LineListEditor
                  id="bypass-rules"
                  profileId={profile.id}
                  lines={profile.proxy_bypass_rules ?? []}
                  icon={<LuRoute className="size-4" />}
                  title={t("profileInfo.network.bypassRulesTitle")}
                  description={t("profileInfo.network.bypassRulesDescription")}
                  placeholder={t("profileInfo.network.rulePlaceholder")}
                  isDisabled={isDisabled}
                  onSave={async (rules) =>
                    (
                      await invoke<BrowserProfile>(
                        "update_profile_proxy_bypass_rules",
                        { profileId: profile.id, rules },
                      )
                    ).proxy_bypass_rules ?? []
                  }
                />
              </div>
            )}

            {section === "launch" && (
              <div className="flex flex-col gap-8">
                <LineListEditor
                  id="start-pages"
                  profileId={profile.id}
                  lines={profile.start_urls ?? []}
                  icon={<LuHouse className="size-4" />}
                  title={t("profileInfo.sections.startPages")}
                  description={t("startPages.description")}
                  placeholder={t("startPages.placeholder")}
                  isDisabled={isDisabled}
                  onSave={async (startUrls) =>
                    (
                      await invoke<BrowserProfile>(
                        "update_profile_start_urls",
                        { profileId: profile.id, startUrls },
                      )
                    ).start_urls ?? []
                  }
                />
                {showExtensions &&
                  (isEphemeral ? (
                    <EphemeralSectionNotice
                      title={t("profileInfo.sections.extensions")}
                      description={t(
                        "profileInfo.ephemeral.extensionsUnavailable",
                      )}
                      t={t}
                    />
                  ) : (
                    <ExtensionsSectionInline
                      profile={profile}
                      isDisabled={isDisabled}
                      t={t}
                    />
                  ))}
                <div className="flex flex-col gap-5">
                  {isWayfernProfile && (
                    <DebugEndpointBlock
                      profile={profile}
                      isRunning={runningHere}
                    />
                  )}
                  <LaunchHookEditor profile={profile} t={t} />
                  {synchronizerAction && (
                    <Button
                      data-slot="profile-start-synchronizer"
                      variant="soft"
                      size="sm"
                      className="h-auto min-h-8 self-start whitespace-normal"
                      onClick={synchronizerAction.onClick}
                      disabled={synchronizerAction.disabled}
                    >
                      {synchronizerAction.icon}
                      {synchronizerAction.label}
                    </Button>
                  )}
                </div>
              </div>
            )}

            {section === "data" && (
              <div className="flex flex-col gap-8">
                {showCookies &&
                  (isEphemeral ? (
                    <EphemeralSectionNotice
                      title={t("profileInfo.sections.cookies")}
                      description={t(
                        "profileInfo.ephemeral.cookiesUnavailable",
                      )}
                      t={t}
                    />
                  ) : (
                    <CookiesSectionInline
                      profile={profile}
                      isRunning={isRunning}
                      isDisabled={isBusy}
                      onCopyCookies={cookiesCopyAction?.onClick}
                      onImportCookies={cookiesManageAction?.onClick}
                      t={t}
                    />
                  ))}
                {showSync &&
                  (isEphemeral ? (
                    <EphemeralSectionNotice
                      title={t("profileInfo.sections.sync")}
                      description={t("profileInfo.ephemeral.syncUnavailable")}
                      t={t}
                    />
                  ) : (
                    <SyncSectionInline
                      profile={profile}
                      syncMode={syncMode}
                      syncStatus={syncStatus}
                      isDisabled={isDisabled}
                      t={t}
                    />
                  ))}
                {showTransfer && (
                  <div className="flex flex-col gap-3">
                    <SectionHeader
                      icon={<LuDownload className="size-4" />}
                      title={t("profileInfo.sections.transfer")}
                    />
                    <ExportProfileSection
                      profile={profile}
                      isRunning={isRunning}
                    />
                  </div>
                )}
              </div>
            )}

            {section === "security" && (
              <div className="flex flex-col gap-8">
                <SecuritySectionInline
                  profile={profile}
                  isRunning={isRunning}
                  canLock={canLock}
                  onLock={() => void lockNow()}
                  t={t}
                />
                <div className="flex flex-col gap-3">
                  <SectionHeader
                    icon={<LuKeyRound className="size-4" />}
                    title={t("profileInfo.sections.twoFactor")}
                  />
                  <ProfileTotpSection profileId={profile.id} />
                </div>
              </div>
            )}

            {section === "activity" && (
              <div className="flex flex-col gap-8">
                {isWayfernProfile && (
                  <div className="flex flex-col gap-3">
                    <SectionHeader
                      icon={<LuActivity className="size-4" />}
                      title={t("profileInfo.sections.requests")}
                    />
                    <p className="text-xs text-muted-foreground">
                      {t("profileInfo.sectionDesc.requests")}
                    </p>
                    <NetworkRequestsPanel
                      profileId={profile.id}
                      running={runningHere}
                    />
                  </div>
                )}
                <div className="flex flex-col gap-3">
                  <SectionHeader
                    icon={<LuScrollText className="size-4" />}
                    title={t("profileInfo.sections.logs")}
                  />
                  <p className="text-xs text-muted-foreground">
                    {t("profileInfo.sectionDesc.logs")}
                  </p>
                  <LogViewer profileId={profile.id} />
                </div>
              </div>
            )}
          </motion.div>
        </div>
      </div>
    </SoftFields>
  );
}

function isValidHttpUrl(value: string): boolean {
  const trimmed = value.trim();
  if (!trimmed) return false;
  try {
    const u = new URL(trimmed);
    return u.protocol === "http:" || u.protocol === "https:";
  } catch {
    return false;
  }
}

function LaunchHookEditor({
  profile,
  t,
}: {
  profile: BrowserProfile;
  t: TFunction;
}) {
  const { t: tFn } = useTranslation();
  const [savedValue, setSavedValue] = React.useState(profile.launch_hook ?? "");
  const [value, setValue] = React.useState(savedValue);
  const [isSaving, setIsSaving] = React.useState(false);
  const [error, setError] = React.useState<string | null>(null);
  const { saved, flash, clear } = useSavedFlash();
  const trimmed = value.trim();
  const dirty = trimmed !== savedValue;
  const showInvalidHint = trimmed.length > 0 && !isValidHttpUrl(trimmed);

  React.useEffect(() => {
    setSavedValue(profile.launch_hook ?? "");
  }, [profile.launch_hook]);

  const save = async (): Promise<boolean> => {
    if (showInvalidHint) return false;
    setIsSaving(true);
    setError(null);
    try {
      await invoke("update_profile_launch_hook", {
        profileId: profile.id,
        launchHook: trimmed ? trimmed : null,
      });
      setSavedValue(trimmed);
      setValue(trimmed);
      flash();
      return true;
    } catch (e) {
      setError(translateBackendError(tFn, e));
      return false;
    } finally {
      setIsSaving(false);
    }
  };

  const discard = () => {
    setValue(savedValue);
    setError(null);
  };

  useUnsavedChanges(`profile-info:${profile.id}:launch-hook`, {
    dirty,
    save,
    discard,
    label: t("profileInfo.sections.launchHook"),
  });

  return (
    <div className="flex flex-col gap-3">
      <SectionHeader
        icon={<LuLink className="size-4" />}
        title={t("profileInfo.sections.launchHook")}
      />
      <p className="text-xs text-muted-foreground">
        {t("profileInfo.sectionDesc.launchHook")}
      </p>
      <Input
        type="url"
        data-slot="profile-launch-hook-input"
        aria-label={t("profileInfo.sections.launchHook")}
        value={value}
        onChange={(e) => {
          setValue(e.target.value);
          setError(null);
          clear();
        }}
        placeholder={t("profiles.launchHook.placeholder")}
        className="font-mono text-xs"
      />
      {showInvalidHint && (
        <p className="text-xs text-warning-text">
          {t("profileInfo.launchHook.invalidUrlHint")}
        </p>
      )}
      <DraftSaveBar
        dirty={dirty}
        saving={isSaving}
        saved={saved}
        error={error}
        canSave={!showInvalidHint}
        onSave={() => void save()}
        onDiscard={discard}
      />
    </div>
  );
}

/// A list edited one item per line, saved with the draft save bar.
function LineListEditor({
  id,
  profileId,
  lines,
  icon,
  title,
  description,
  placeholder,
  isDisabled,
  onSave,
}: {
  id: string;
  profileId: string;
  lines: string[];
  icon: React.ReactNode;
  title: string;
  description: string;
  placeholder: string;
  isDisabled: boolean;
  /** Saves the items and returns them as stored. */
  onSave: (lines: string[]) => Promise<string[]>;
}) {
  const { t } = useTranslation();
  const stored = lines.join("\n");
  const [savedValue, setSavedValue] = React.useState(stored);
  const [value, setValue] = React.useState(stored);
  const [isSaving, setIsSaving] = React.useState(false);
  const [error, setError] = React.useState<string | null>(null);
  const { saved, flash, clear } = useSavedFlash();
  const dirty = linesFromText(value).join("\n") !== savedValue;

  React.useEffect(() => {
    setSavedValue(stored);
  }, [stored]);

  const submit = async (): Promise<boolean> => {
    setIsSaving(true);
    setError(null);
    try {
      const next = (await onSave(linesFromText(value))).join("\n");
      setSavedValue(next);
      setValue(next);
      flash();
      return true;
    } catch (e) {
      setError(translateBackendError(t, e));
      return false;
    } finally {
      setIsSaving(false);
    }
  };

  const discard = () => {
    setValue(savedValue);
    setError(null);
  };

  useUnsavedChanges(`profile-info:${profileId}:${id}`, {
    dirty,
    save: submit,
    discard,
    label: title,
  });

  return (
    <div className="flex flex-col gap-3">
      <SectionHeader icon={icon} title={title} />
      <p className="text-xs text-muted-foreground">{description}</p>
      <Textarea
        data-slot={`profile-${id}-input`}
        aria-label={title}
        value={value}
        onChange={(e) => {
          setValue(e.target.value);
          setError(null);
          clear();
        }}
        placeholder={placeholder}
        rows={5}
        spellCheck={false}
        disabled={isDisabled || isSaving}
        className="font-mono text-xs"
      />
      <DraftSaveBar
        dirty={dirty}
        saving={isSaving}
        saved={saved}
        error={error}
        disabled={isDisabled}
        onSave={() => void submit()}
        onDiscard={discard}
      />
    </div>
  );
}

function SyncSectionInline({
  profile,
  syncMode,
  syncStatus,
  isDisabled,
  t,
}: {
  profile: BrowserProfile;
  syncMode: string;
  syncStatus: { status: string; error?: string } | undefined;
  isDisabled: boolean;
  t: TFunction;
}) {
  const [isSaving, setIsSaving] = React.useState(false);
  const [error, setError] = React.useState<string | null>(null);
  const { saved, flash } = useSavedFlash();

  const onChangeMode = async (mode: SyncMode) => {
    setIsSaving(true);
    setError(null);
    try {
      if (await setProfileSync(profile, mode)) flash();
    } catch (e) {
      setError(translateBackendError(t as never, e));
    } finally {
      setIsSaving(false);
    }
  };

  return (
    <div className="flex flex-col gap-3">
      <SectionHeader
        icon={<LuRefreshCw className="size-4" />}
        title={t("profileInfo.sections.sync")}
        saved={saved}
      />
      <p className="text-xs text-muted-foreground">
        {t("profileInfo.sectionDesc.sync")}
      </p>
      <div className="flex flex-col gap-1.5">
        <span className="text-xs font-medium text-muted-foreground">
          {t("profileInfo.fields.syncMode")}
        </span>
        <Select
          value={syncMode}
          disabled={isDisabled || isSaving}
          onValueChange={(v) => {
            void onChangeMode(v as SyncMode);
          }}
        >
          <SelectTrigger
            aria-label={t("profileInfo.fields.syncMode")}
            className="h-8 w-full text-xs"
          >
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectItem value="Disabled">{t("sync.mode.disabled")}</SelectItem>
            <SelectItem value="Regular">{t("sync.mode.regular")}</SelectItem>
            <SelectItem value="Encrypted">
              {t("sync.mode.encrypted")}
            </SelectItem>
          </SelectContent>
        </Select>
      </div>
      {syncStatus && (
        <div className="rounded-lg bg-foreground/5 px-3 py-2">
          <p className="text-xs font-medium text-muted-foreground">
            {t("profileInfo.fields.syncStatus")}
          </p>
          <p className="mt-0.5 text-sm">
            {t(`profileInfo.syncStatusValue.${syncStatus.status}`)}
          </p>
          {syncStatus.error && (
            <p className="mt-1 text-xs text-destructive-text">
              {translateBackendError(t as never, syncStatus.error)}
            </p>
          )}
        </div>
      )}
      {syncMode !== "Disabled" && (
        <>
          <CloudSize profileId={profile.id} status={syncStatus?.status} />
          <RestorePoints profileId={profile.id} isDisabled={isDisabled} />
        </>
      )}
      {error && <p className="text-xs text-destructive-text">{error}</p>}
    </div>
  );
}

/** What the profile stores in Donut cloud. Nothing for a server of one's own. */
function CloudSize({
  profileId,
  status,
}: {
  profileId: string;
  status: string | undefined;
}) {
  const { t } = useTranslation();
  const format = useCreditFormat();
  const [bytes, setBytes] = React.useState<number | null>(null);
  // biome-ignore lint/correctness/useExhaustiveDependencies: a sync that ends changes the size
  React.useEffect(() => {
    let live = true;
    getCloudProfileSize(profileId).then(
      (size) => {
        if (live) setBytes(size);
      },
      () => {},
    );
    return () => {
      live = false;
    };
  }, [profileId, status]);
  if (bytes === null) return null;
  return (
    <p
      data-slot="cloud-size"
      className="text-xs text-muted-foreground tabular-nums"
    >
      {t("cloudProfiles.size", { size: format.size(bytes) })}
    </p>
  );
}

function NetworkSectionInline({
  profile,
  storedProxies,
  vpnConfigs,
  isDisabled,
  t,
}: {
  profile: BrowserProfile;
  storedProxies: StoredProxy[];
  vpnConfigs: VpnConfig[];
  isDisabled: boolean;
  t: TFunction;
}) {
  const [isSaving, setIsSaving] = React.useState(false);
  const [error, setError] = React.useState<string | null>(null);
  // Track the effective selection so the dropdown reflects the last save
  // even before the parent `profile` prop refreshes from a backend event.
  const [proxyId, setProxyId] = React.useState<string | null>(
    profile.proxy_id ?? null,
  );
  const [vpnId, setVpnId] = React.useState<string | null>(
    profile.vpn_id ?? null,
  );
  const rotatableProxy = storedProxies.find(
    (p) => p.id === proxyId && p.rotation_url,
  );
  const dnsServerId = React.useId();
  const [savedDnsServer, setSavedDnsServer] = React.useState(
    profile.dns_server ?? "",
  );
  const [dnsServer, setDnsServer] = React.useState(profile.dns_server ?? "");
  const [dnsServerValid, setDnsServerValid] = React.useState(true);
  const dnsServerChanged = dnsServer.trim() !== savedDnsServer;

  React.useEffect(() => {
    setProxyId(profile.proxy_id ?? null);
    setVpnId(profile.vpn_id ?? null);
  }, [profile.proxy_id, profile.vpn_id]);

  React.useEffect(() => {
    setSavedDnsServer(profile.dns_server ?? "");
    setDnsServer(profile.dns_server ?? "");
  }, [profile.dns_server]);

  const { saved, flash } = useSavedFlash();

  const onDnsServerSave = async (): Promise<boolean> => {
    if (!dnsServerChanged) return true;
    if (!dnsServerValid) return false;
    setIsSaving(true);
    setError(null);
    try {
      const updated = await invoke<BrowserProfile>(
        "update_profile_dns_server",
        {
          profileId: profile.id,
          dnsServer: dnsServer.trim() || null,
        },
      );
      setSavedDnsServer(updated.dns_server ?? "");
      setDnsServer(updated.dns_server ?? "");
      flash();
      return true;
    } catch (e) {
      setError(translateBackendError(t as never, e));
      return false;
    } finally {
      setIsSaving(false);
    }
  };

  useUnsavedChanges(`profile-info:${profile.id}:dns-server`, {
    dirty: dnsServerChanged,
    save: onDnsServerSave,
    discard: () => setDnsServer(savedDnsServer),
    label: t("profileInfo.fields.dns"),
  });

  const onProxyChange = async (value: string) => {
    const nextId = value === "__none__" ? null : value;
    setIsSaving(true);
    setError(null);
    try {
      await invoke("update_profile_proxy", {
        profileId: profile.id,
        proxyId: nextId,
      });
      // Clearing the proxy implicitly clears any VPN binding too on the
      // backend, but we mirror it locally for an immediate visual.
      setProxyId(nextId);
      if (nextId !== null) setVpnId(null);
      flash();
    } catch (e) {
      setError(translateBackendError(t as never, e));
    } finally {
      setIsSaving(false);
    }
  };

  const onVpnChange = async (value: string) => {
    const nextId = value === "__none__" ? null : value;
    setIsSaving(true);
    setError(null);
    try {
      await invoke("update_profile_vpn", {
        profileId: profile.id,
        vpnId: nextId,
      });
      setVpnId(nextId);
      if (nextId !== null) setProxyId(null);
      flash();
    } catch (e) {
      setError(translateBackendError(t as never, e));
    } finally {
      setIsSaving(false);
    }
  };

  return (
    <div className="flex flex-col gap-3">
      <SectionHeader
        icon={<LuGlobe className="size-4" />}
        title={t("profileInfo.sections.network")}
        saved={saved}
      />
      <p className="text-xs text-muted-foreground">
        {t("profileInfo.sectionDesc.network")}
      </p>

      <div className="flex items-center gap-2">
        <span className="w-12 shrink-0 text-xs font-medium text-muted-foreground">
          {t("profileInfo.fields.proxy")}
        </span>
        <Select
          value={proxyId ?? "__none__"}
          disabled={isDisabled || isSaving}
          onValueChange={(v) => {
            void onProxyChange(v);
          }}
        >
          <SelectTrigger
            aria-label={t("profileInfo.fields.proxy")}
            className="h-8 min-w-0 flex-1 text-xs"
          >
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectItem value="__none__">
              {t("profileInfo.values.none")}
            </SelectItem>
            {storedProxies.map((p) => (
              <SelectItem key={p.id} value={p.id}>
                {p.name}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
        {rotatableProxy && (
          <Button
            type="button"
            variant="soft"
            size="sm"
            className="h-8 shrink-0 gap-1.5 px-2.5 text-xs"
            data-slot="profile-proxy-rotate"
            title={t("proxies.rotation.actionTooltip")}
            disabled={isSaving}
            onClick={() => void rotateProxyIps([rotatableProxy], t as never)}
          >
            <LuRefreshCcwDot className="size-3.5" />
            {t("proxies.rotation.action")}
          </Button>
        )}
      </div>

      <div className="flex items-center gap-2">
        <span className="w-12 shrink-0 text-xs font-medium text-muted-foreground">
          {t("profileInfo.fields.vpn")}
        </span>
        <Select
          value={vpnId ?? "__none__"}
          disabled={isDisabled || isSaving}
          onValueChange={(v) => {
            void onVpnChange(v);
          }}
        >
          <SelectTrigger
            aria-label={t("profileInfo.fields.vpn")}
            className="h-8 min-w-0 flex-1 text-xs"
          >
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectItem value="__none__">
              {t("profileInfo.values.none")}
            </SelectItem>
            {vpnConfigs.map((v) => (
              <SelectItem key={v.id} value={v.id}>
                {v.name}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      </div>

      <form
        className="flex items-start gap-2"
        onSubmit={(event) => {
          event.preventDefault();
          void onDnsServerSave();
        }}
      >
        <label
          htmlFor={dnsServerId}
          className="w-12 shrink-0 pt-2.5 text-xs font-medium text-muted-foreground"
        >
          {t("profileInfo.fields.dns")}
        </label>
        <div className="min-w-0 flex-1">
          <DnsServerField
            id={dnsServerId}
            value={dnsServer}
            onChange={setDnsServer}
            onValidityChange={setDnsServerValid}
            disabled={isDisabled || isSaving}
            action={
              dnsServerChanged && (
                <Button
                  type="submit"
                  className="shrink-0"
                  disabled={isDisabled || isSaving || !dnsServerValid}
                >
                  {t("common.buttons.save")}
                </Button>
              )
            }
          />
        </div>
      </form>

      {error && <p className="text-xs text-destructive-text">{error}</p>}
    </div>
  );
}

/// Explains why a section has nothing to offer on an ephemeral profile.
/// Mirrors the locked-fingerprint empty state so the two read as one pattern.
function EphemeralSectionNotice({
  title,
  description,
  t,
}: {
  title: string;
  description: string;
  t: TFunction;
}) {
  return (
    <div className="flex flex-col items-center gap-3 rounded-lg bg-foreground/5 p-6 text-center">
      <LuTimer className="size-4 shrink-0 text-muted-foreground" />
      <h3 className="text-sm font-medium text-foreground">{title}</h3>
      <p className="max-w-[48ch] text-sm text-pretty text-muted-foreground">
        {description}
      </p>
      <p className="max-w-[48ch] text-xs text-pretty text-muted-foreground">
        {t("profileInfo.ephemeral.hint")}
      </p>
    </div>
  );
}

function ExtensionsSectionInline({
  profile,
  isDisabled,
  t,
}: {
  profile: BrowserProfile;
  isDisabled: boolean;
  t: TFunction;
}) {
  type ExtensionGroupOption = { id: string; name: string };
  const [groups, setGroups] = React.useState<ExtensionGroupOption[]>([]);
  const [groupId, setGroupId] = React.useState<string | null>(
    profile.extension_group_id ?? null,
  );
  const [isSaving, setIsSaving] = React.useState(false);
  const [error, setError] = React.useState<string | null>(null);
  const { saved, flash } = useSavedFlash();

  React.useEffect(() => {
    setGroupId(profile.extension_group_id ?? null);
  }, [profile.extension_group_id]);

  React.useEffect(() => {
    let mounted = true;
    let unlisten: (() => void) | undefined;
    const load = async () => {
      try {
        const data = await invoke<ExtensionGroupOption[]>(
          "list_extension_groups",
        );
        if (mounted) setGroups(data);
      } catch (e) {
        if (mounted) setError(translateBackendError(t as never, e));
      }
    };
    void load();
    void listen("extensions-changed", () => {
      void load();
    }).then((u) => {
      if (mounted) unlisten = u;
      else u();
    });
    return () => {
      mounted = false;
      unlisten?.();
    };
  }, [t]);

  const onChange = async (value: string) => {
    const next = value === "__none__" ? null : value;
    setIsSaving(true);
    setError(null);
    try {
      await invoke("assign_extension_group_to_profile", {
        profileId: profile.id,
        extensionGroupId: next,
      });
      setGroupId(next);
      flash();
    } catch (e) {
      setError(translateBackendError(t as never, e));
    } finally {
      setIsSaving(false);
    }
  };

  return (
    <div className="flex flex-col gap-3">
      <SectionHeader
        icon={<LuPuzzle className="size-4" />}
        title={t("profileInfo.sections.extensions")}
        saved={saved}
      />
      <p className="text-xs text-muted-foreground">
        {t("profileInfo.sectionDesc.extensions")}
      </p>
      <div className="flex flex-col gap-1.5">
        <span className="text-xs font-medium text-muted-foreground">
          {t("profileInfo.fields.extensionGroup")}
        </span>
        <Select
          value={groupId ?? "__none__"}
          disabled={isDisabled || isSaving}
          onValueChange={(v) => {
            void onChange(v);
          }}
        >
          <SelectTrigger
            aria-label={t("profileInfo.fields.extensionGroup")}
            className="h-8 w-full text-xs"
          >
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectItem value="__none__">
              {t("profileInfo.values.none")}
            </SelectItem>
            {groups.map((g) => (
              <SelectItem key={g.id} value={g.id}>
                {g.name}
              </SelectItem>
            ))}
          </SelectContent>
        </Select>
      </div>
      {error && <p className="text-xs text-destructive-text">{error}</p>}
    </div>
  );
}

function CookiesSectionInline({
  profile,
  isRunning,
  isDisabled,
  onCopyCookies,
  onImportCookies,
  t,
}: {
  profile: BrowserProfile;
  isRunning: boolean;
  isDisabled: boolean;
  onCopyCookies?: () => void;
  onImportCookies?: () => void;
  t: TFunction;
}) {
  type CookieStats = {
    profile_id: string;
    browser_type: string;
    total_count: number;
    domains: { domain: string; count: number }[];
  };
  const [stats, setStats] = React.useState<CookieStats | null>(null);
  const [isLoading, setIsLoading] = React.useState(!isRunning);
  const [error, setError] = React.useState<string | null>(null);

  React.useEffect(() => {
    if (isRunning) {
      setStats(null);
      setIsLoading(false);
      setError(null);
      return;
    }
    let mounted = true;
    setIsLoading(true);
    setError(null);
    void (async () => {
      try {
        const data = await invoke<CookieStats>("get_profile_cookie_stats", {
          profileId: profile.id,
        });
        if (mounted) setStats(data);
      } catch (e) {
        if (mounted) setError(translateBackendError(t as never, e));
      } finally {
        if (mounted) setIsLoading(false);
      }
    })();
    return () => {
      mounted = false;
    };
  }, [profile.id, isRunning, t]);

  const [isExporting, setIsExporting] = React.useState(false);

  // Export all of this profile's cookies in one of the same formats import
  // accepts (JSON or Netscape). The backend formats every cookie; we just pick
  // a destination file.
  const handleExport = React.useCallback(
    async (format: "json" | "netscape") => {
      setIsExporting(true);
      try {
        const content = await invoke<string>("export_profile_cookies", {
          profileId: profile.id,
          format,
        });
        const ext = format === "json" ? "json" : "txt";
        const filePath = await save({
          defaultPath: `${profile.name}_cookies.${ext}`,
          filters: [
            {
              name: format === "json" ? "JSON" : "Text",
              extensions: [ext],
            },
          ],
        });
        if (!filePath) return;
        await writeTextFile(filePath, content);
        showSuccessToast(t("cookies.export.success"));
      } catch (e) {
        showErrorToast(translateBackendError(t as never, e));
      } finally {
        setIsExporting(false);
      }
    },
    [profile.id, profile.name, t],
  );

  const domains = stats?.domains ?? [];

  return (
    <div className="flex min-h-0 flex-1 flex-col gap-3">
      <SectionHeader
        icon={<LuCookie className="size-4" />}
        title={t("profileInfo.sections.cookies")}
      >
        <div className="flex flex-wrap items-center gap-2">
          <DropdownMenu>
            <DropdownMenuTrigger asChild>
              <Button
                variant="soft"
                size="sm"
                className="h-7 gap-1.5"
                disabled={
                  isDisabled ||
                  isRunning ||
                  isExporting ||
                  !stats ||
                  stats.total_count === 0
                }
              >
                <LuDownload className="size-3.5" />
                {t("common.buttons.export")}
              </Button>
            </DropdownMenuTrigger>
            <DropdownMenuContent align="end">
              <DropdownMenuItem
                onClick={() => {
                  void handleExport("json");
                }}
              >
                {t("cookies.export.json")}
              </DropdownMenuItem>
              <DropdownMenuItem
                onClick={() => {
                  void handleExport("netscape");
                }}
              >
                {t("cookies.export.netscape")}
              </DropdownMenuItem>
            </DropdownMenuContent>
          </DropdownMenu>
          {onImportCookies && (
            <Button
              variant="soft"
              size="sm"
              className="h-7 gap-1.5"
              disabled={isDisabled || isRunning}
              onClick={onImportCookies}
            >
              <LuUpload className="size-3.5" />
              {t("common.buttons.import")}
            </Button>
          )}
          {onCopyCookies && (
            <Button
              variant="soft"
              size="sm"
              className="h-7 gap-1.5"
              disabled={isDisabled}
              onClick={onCopyCookies}
            >
              <LuCopy className="size-3.5" />
              {t("common.buttons.copy")}
            </Button>
          )}
        </div>
      </SectionHeader>
      <p className="text-xs text-muted-foreground">
        {t("profileInfo.sectionDesc.cookies")}
      </p>
      {isRunning ? (
        <div className="rounded-lg bg-foreground/5 px-3 py-2">
          <p className="text-xs text-muted-foreground">
            {t("profileInfo.cookies.runningNotice")}
          </p>
        </div>
      ) : (
        <>
          <div className="rounded-lg bg-foreground/5 px-3 py-2">
            <p className="text-xs font-medium text-muted-foreground">
              {t("profileInfo.fields.cookieCount")}
            </p>
            <p className="mt-0.5 text-sm">
              {isLoading
                ? t("profileInfo.values.loading")
                : stats
                  ? stats.total_count.toLocaleString()
                  : "—"}
            </p>
          </div>
          {profile.ephemeral !== true && !profile.password_protected && (
            <StorageStateBlock
              profile={profile}
              isDisabled={isDisabled}
              t={t}
            />
          )}
          {domains.length > 0 && (
            <div className="flex min-h-0 flex-1 flex-col overflow-hidden rounded-lg bg-foreground/5">
              <p className="shrink-0 border-b border-foreground/8 px-3 py-2 text-xs font-medium text-muted-foreground">
                {t("profileInfo.cookies.domainsHeader", {
                  count: domains.length,
                })}
              </p>
              <ul className="flex-1 space-y-1 overflow-y-auto px-3 py-2 text-xs">
                {domains.map((d) => (
                  <li
                    key={d.domain}
                    className="flex items-center justify-between gap-2"
                  >
                    <span className="truncate font-mono">{d.domain}</span>
                    <span className="text-muted-foreground tabular-nums">
                      {d.count}
                    </span>
                  </li>
                ))}
              </ul>
            </div>
          )}
          {error && <p className="text-xs text-destructive-text">{error}</p>}
        </>
      )}
    </div>
  );
}

/**
 * The profile's Local Storage with its cookies, as one Playwright
 * `storageState` file: export it to an automation tool, or import one.
 */
function StorageStateBlock({
  profile,
  isDisabled,
  t,
}: {
  profile: BrowserProfile;
  isDisabled: boolean;
  t: TFunction;
}) {
  const [stats, setStats] = React.useState<{
    origins: number;
    items: number;
  } | null>(null);
  const [busy, setBusy] = React.useState(false);
  const [withIndexedDb, setWithIndexedDb] = React.useState(false);

  const loadStats = React.useCallback(async () => {
    try {
      setStats(
        await invoke<{ origins: number; items: number }>(
          "get_profile_local_storage_stats",
          { profileId: profile.id },
        ),
      );
    } catch {
      setStats(null);
    }
  }, [profile.id]);

  React.useEffect(() => {
    void loadStats();
  }, [loadStats]);

  const handleExport = async () => {
    setBusy(true);
    try {
      const content = await invoke<string>("export_profile_storage_state", {
        profileId: profile.id,
        includeCookies: true,
        includeIndexedDb: withIndexedDb,
      });
      const filePath = await save({
        defaultPath: `${profile.name}_storage_state.json`,
        filters: [{ name: "JSON", extensions: ["json"] }],
      });
      if (!filePath) return;
      await writeTextFile(filePath, content);
      showSuccessToast(t("profileInfo.localStorage.exported"));
    } catch (e) {
      showErrorToast(translateBackendError(t as never, e));
    } finally {
      setBusy(false);
    }
  };

  const handleImport = async () => {
    setBusy(true);
    try {
      const selected = await openDialog({
        multiple: false,
        filters: [{ name: "JSON", extensions: ["json"] }],
      });
      if (!selected || typeof selected !== "string") return;
      const content = await readTextFile(selected);
      const result = await invoke<{
        origins: number;
        items: number;
        cookies_imported: number;
        indexed_db_records: number;
      }>("import_profile_storage_state", { profileId: profile.id, content });
      showSuccessToast(
        t(
          result.indexed_db_records > 0
            ? "profileInfo.localStorage.importedWithIndexedDb"
            : "profileInfo.localStorage.imported",
          {
            items: result.items,
            origins: result.origins,
            cookies: result.cookies_imported,
            records: result.indexed_db_records,
          },
        ),
      );
      void loadStats();
    } catch (e) {
      showErrorToast(translateBackendError(t as never, e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div
      data-slot="profile-storage-state"
      className="flex items-center justify-between gap-3 rounded-lg bg-foreground/5 px-3 py-2"
    >
      <div className="min-w-0">
        <p className="text-xs font-medium text-muted-foreground">
          {t("profileInfo.localStorage.title")}
        </p>
        <p className="mt-0.5 text-sm" data-slot="profile-local-storage-stats">
          {stats
            ? t("profileInfo.localStorage.stats", {
                origins: stats.origins,
                items: stats.items,
              })
            : "—"}
        </p>
        <p className="mt-0.5 text-xs text-muted-foreground">
          {t("profileInfo.localStorage.hint")}
        </p>
        <label
          htmlFor={`storage-indexed-db-${profile.id}`}
          className="mt-1.5 flex cursor-pointer items-start gap-2 text-xs"
        >
          <Checkbox
            id={`storage-indexed-db-${profile.id}`}
            checked={withIndexedDb}
            disabled={isDisabled || busy}
            onCheckedChange={(checked) => setWithIndexedDb(checked === true)}
            data-slot="storage-state-indexed-db"
          />
          <span>
            <span className="block">
              {t("profileInfo.localStorage.includeIndexedDb")}
            </span>
            <span className="block text-muted-foreground">
              {t("profileInfo.localStorage.indexedDbHint")}
            </span>
          </span>
        </label>
      </div>
      <div className="flex shrink-0 items-center gap-2">
        <Button
          variant="soft"
          size="sm"
          className="h-7 gap-1.5"
          data-slot="storage-state-export"
          disabled={isDisabled || busy}
          onClick={() => void handleExport()}
        >
          <LuDownload className="size-3.5" />
          {t("common.buttons.export")}
        </Button>
        <Button
          variant="soft"
          size="sm"
          className="h-7 gap-1.5"
          data-slot="storage-state-import"
          disabled={isDisabled || busy}
          onClick={() => void handleImport()}
        >
          <LuUpload className="size-3.5" />
          {t("common.buttons.import")}
        </Button>
      </div>
    </div>
  );
}

// Inline fingerprint editor. Reuses SharedFingerprintConfigForm so the same
// field set as the standalone dialog is available without opening a nested modal.
function FingerprintSectionInline({
  profile,
  isDisabled,
  crossOsUnlocked,
  t,
}: {
  profile: BrowserProfile;
  isDisabled: boolean;
  crossOsUnlocked: boolean;
  t: TFunction;
}) {
  const initial = JSON.stringify(profile.wayfern_config ?? {});
  const [wayfernConfig, setWayfernConfig] = React.useState<WayfernConfig>(
    () => profile.wayfern_config ?? {},
  );
  const [isSaving, setIsSaving] = React.useState(false);
  const [error, setError] = React.useState<string | null>(null);
  const { saved, flash, clear } = useSavedFlash();
  const isWayfern = profile.browser === "wayfern";
  const dirty = isWayfern && JSON.stringify(wayfernConfig) !== initial;

  // Keyed on the stored value, not the object: a profile list refresh hands a
  // new object with the same config and must not wipe the draft.
  // biome-ignore lint/correctness/useExhaustiveDependencies: `initial` is the stored config
  React.useEffect(() => {
    setWayfernConfig(profile.wayfern_config ?? {});
    setError(null);
  }, [initial]);

  const save = async (): Promise<boolean> => {
    setIsSaving(true);
    setError(null);
    try {
      await invoke("update_wayfern_config", {
        profileId: profile.id,
        config: wayfernConfig,
      });
      flash();
      return true;
    } catch (e) {
      setError(translateBackendError(t as never, e));
      return false;
    } finally {
      setIsSaving(false);
    }
  };

  const discard = () => {
    setWayfernConfig(profile.wayfern_config ?? {});
    setError(null);
  };

  useUnsavedChanges(`profile-info:${profile.id}:fingerprint`, {
    dirty,
    save,
    discard,
    label: t("profileInfo.sections.fingerprint"),
  });

  if (!isWayfern) {
    return (
      <div className="flex flex-col gap-3">
        <SectionHeader
          icon={<LuFingerprint className="size-4" />}
          title={t("profileInfo.sections.fingerprint")}
        />
        <p className="text-xs text-muted-foreground">
          {t("profileInfo.fingerprint.notSupported")}
        </p>
      </div>
    );
  }

  const onWayfernChange = (key: keyof WayfernConfig, value: unknown) => {
    setWayfernConfig((prev) => ({ ...prev, [key]: value }));
    setError(null);
    clear();
  };

  const hasCustomValues = Boolean(
    profile.wayfern_config?.identity_overrides?.trim(),
  );

  return (
    <div className="flex flex-col gap-3">
      <SectionHeader
        icon={<LuFingerprint className="size-4" />}
        title={t("profileInfo.sections.fingerprint")}
      />
      <p className="text-xs text-muted-foreground">
        {t("profileInfo.sectionDesc.fingerprint")}
      </p>

      {crossOsUnlocked ? (
        <SharedFingerprintConfigForm
          config={wayfernConfig}
          onConfigChange={onWayfernChange}
          forceAdvanced={true}
          readOnly={isDisabled}
          crossOsUnlocked={crossOsUnlocked}
          limitedMode={false}
          profileVersion={profile.version}
          profileBrowser={profile.browser}
          profileId={profile.id}
          nativeOS={getProfileNativeOs(profile)}
        />
      ) : (
        <>
          <div className="flex flex-col items-center gap-3 rounded-lg bg-foreground/5 p-6 text-center">
            <LuLock className="size-4 shrink-0 text-muted-foreground" />
            <h3 className="text-sm font-medium text-foreground">
              {t("profileInfo.fingerprint.lockedTitle")}
            </h3>
            <p className="max-w-[48ch] text-sm text-pretty text-muted-foreground">
              {t("profileInfo.fingerprint.lockedDescription")}
            </p>
            {hasCustomValues && (
              <p
                data-slot="profile-fingerprint-overrides-kept"
                className="max-w-[48ch] text-xs text-pretty text-muted-foreground"
              >
                {t("profileInfo.fingerprint.customValuesKept")}
              </p>
            )}
          </div>
          <LaunchArgumentsEditor
            config={wayfernConfig}
            onConfigChange={onWayfernChange}
            readOnly={isDisabled}
          />
        </>
      )}

      <DraftSaveBar
        dirty={dirty}
        saving={isSaving}
        saved={saved}
        error={error}
        disabled={isDisabled}
        onSave={() => void save()}
        onDiscard={discard}
      />
    </div>
  );
}

// Inline password set / change / remove form. Replaces three separate
// nested modal dialogs with one in-page form that branches on the current
// `password_protected` state of the profile.
function SecuritySectionInline({
  profile,
  isRunning,
  canLock,
  onLock,
  t,
}: {
  profile: BrowserProfile;
  isRunning: boolean;
  canLock: boolean;
  onLock: () => void;
  t: TFunction;
}) {
  // Mode is implied by current state: unprotected → "set"; protected →
  // "change" by default, with a "remove" alternative.
  type Mode = "set" | "change" | "remove";
  const initialMode: Mode = profile.password_protected ? "change" : "set";
  const [mode, setMode] = React.useState<Mode>(initialMode);
  const [oldPassword, setOldPassword] = React.useState("");
  const [password, setPassword] = React.useState("");
  const [confirm, setConfirm] = React.useState("");
  const [isSubmitting, setIsSubmitting] = React.useState(false);
  const [error, setError] = React.useState<string | null>(null);
  const [success, setSuccess] = React.useState<string | null>(null);
  const [isVerifyOpen, setIsVerifyOpen] = React.useState(false);
  const [verifyPassword, setVerifyPassword] = React.useState("");
  const [isVerifying, setIsVerifying] = React.useState(false);

  const onVerify = async () => {
    setIsVerifying(true);
    try {
      await invoke("verify_profile_password", {
        profileId: profile.id,
        password: verifyPassword,
      });
      showSuccessToast(t("profilePassword.verifyDialog.matchToast"));
      setIsVerifyOpen(false);
      setVerifyPassword("");
    } catch (e) {
      const message = translateBackendError(
        t as unknown as Parameters<typeof translateBackendError>[0],
        e,
      );
      showErrorToast(message);
    } finally {
      setIsVerifying(false);
    }
  };

  // Reset the form whenever the underlying profile state changes (e.g. the
  // user just set a password — flip to "change" mode and clear fields).
  React.useEffect(() => {
    setMode(profile.password_protected ? "change" : "set");
    setOldPassword("");
    setPassword("");
    setConfirm("");
    setError(null);
    setSuccess(null);
  }, [profile.password_protected]);

  const reset = () => {
    setOldPassword("");
    setPassword("");
    setConfirm("");
    setError(null);
  };

  const validate = (): string | null => {
    if (mode === "change" || mode === "remove") {
      if (!oldPassword) return t("profilePassword.errors.passwordRequired");
    }
    if (mode === "set" || mode === "change") {
      if (password.length < 8) return t("profilePassword.errors.tooShort");
      if (password !== confirm) return t("profilePassword.errors.mismatch");
    }
    return null;
  };

  const onSubmit = async () => {
    if (isRunning) return;
    const v = validate();
    if (v) {
      setError(v);
      return;
    }
    setIsSubmitting(true);
    setError(null);
    setSuccess(null);
    try {
      if (mode === "set") {
        await invoke("set_profile_password", {
          profileId: profile.id,
          password,
        });
        showSuccessToast(t("profilePassword.toasts.set"));
      } else if (mode === "change") {
        await invoke("change_profile_password", {
          profileId: profile.id,
          oldPassword,
          newPassword: password,
        });
        showSuccessToast(t("profilePassword.toasts.changed"));
      } else {
        await invoke("remove_profile_password", {
          profileId: profile.id,
          password: oldPassword,
        });
        showSuccessToast(t("profilePassword.toasts.removed"));
      }
      reset();
    } catch (e) {
      const message = translateBackendError(
        t as unknown as Parameters<typeof translateBackendError>[0],
        e,
      );
      setError(message);
      showErrorToast(message);
    } finally {
      setIsSubmitting(false);
    }
  };

  return (
    <div className="flex flex-col gap-3">
      <SectionHeader
        icon={<LuKey className="size-4" />}
        title={t("profileInfo.sections.security")}
      />
      <p className="text-xs text-muted-foreground">
        {profile.password_protected
          ? t("profileInfo.security.protected")
          : t("profileInfo.security.unprotected")}
      </p>

      {canLock && (
        <div
          data-slot="profile-unlocked"
          className="flex items-center gap-3 rounded-lg bg-foreground/5 px-3 py-2"
        >
          <LuLockOpen className="size-4 shrink-0 text-muted-foreground" />
          <div className="min-w-0 flex-1">
            <p className="text-sm font-medium">
              {t("profileInfo.security.unlockedTitle")}
            </p>
            <p className="text-[11px] text-muted-foreground">
              {t("profileInfo.security.unlockedDescription")}
            </p>
          </div>
          <Button
            variant="soft"
            size="sm"
            data-slot="profile-lock-now"
            className="h-7 shrink-0 gap-1.5 text-xs"
            onClick={onLock}
          >
            <LuLock className="size-3.5" />
            {t("profileTable.menu.lockNow")}
          </Button>
        </div>
      )}

      {profile.password_protected && (
        <div className="flex gap-1.5">
          <button
            type="button"
            onClick={() => {
              setVerifyPassword("");
              setIsVerifyOpen(true);
            }}
            className={cn(
              "h-8 flex-1 rounded-lg bg-foreground/5 px-2 text-xs text-muted-foreground transition-colors hover:bg-foreground/8 hover:text-foreground",
              FOCUS_RING,
            )}
          >
            {t("profilePassword.modes.validate")}
          </button>
          <button
            type="button"
            onClick={() => {
              setMode("change");
              reset();
            }}
            aria-pressed={mode === "change"}
            className={cn(
              "h-8 flex-1 rounded-lg px-2 text-xs transition-colors",
              FOCUS_RING,
              mode === "change"
                ? "bg-foreground/12 text-foreground"
                : "bg-foreground/5 text-muted-foreground hover:bg-foreground/8 hover:text-foreground",
            )}
          >
            {t("profilePassword.modes.change")}
          </button>
          <button
            type="button"
            onClick={() => {
              setMode("remove");
              reset();
            }}
            aria-pressed={mode === "remove"}
            className={cn(
              "h-8 flex-1 rounded-lg px-2 text-xs transition-colors",
              FOCUS_RING,
              mode === "remove"
                ? "bg-destructive/10 text-destructive-text"
                : "bg-foreground/5 text-muted-foreground hover:bg-foreground/8 hover:text-foreground",
            )}
          >
            {t("profilePassword.modes.remove")}
          </button>
        </div>
      )}

      <div className="flex flex-col gap-2">
        {(mode === "change" || mode === "remove") && (
          <Input
            type="password"
            value={oldPassword}
            onChange={(e) => {
              setOldPassword(e.target.value);
              setError(null);
            }}
            aria-label={t("profilePassword.fields.currentPassword")}
            placeholder={t("profilePassword.fields.currentPassword")}
            disabled={isRunning || isSubmitting}
            className="h-8 text-xs"
          />
        )}
        {(mode === "set" || mode === "change") && (
          <>
            <Input
              type="password"
              value={password}
              onChange={(e) => {
                setPassword(e.target.value);
                setError(null);
              }}
              aria-label={t("profilePassword.fields.newPassword")}
              placeholder={t("profilePassword.fields.newPassword")}
              disabled={isRunning || isSubmitting}
              className="h-8 text-xs"
            />
            <Input
              type="password"
              value={confirm}
              onChange={(e) => {
                setConfirm(e.target.value);
                setError(null);
              }}
              aria-label={t("profilePassword.fields.confirmPassword")}
              placeholder={t("profilePassword.fields.confirmPassword")}
              disabled={isRunning || isSubmitting}
              className="h-8 text-xs"
            />
          </>
        )}
      </div>

      {error && <p className="text-xs text-destructive-text">{error}</p>}
      {success && !error && (
        <p className="text-xs text-success-text">{success}</p>
      )}

      {isRunning && (
        <p className="text-xs text-muted-foreground">
          {t("profileInfo.security.cannotWhileRunning")}
        </p>
      )}

      <Button
        size="sm"
        variant={mode === "remove" ? "destructive" : "default"}
        className="h-7 self-start text-xs"
        disabled={isRunning || isSubmitting}
        onClick={() => {
          void onSubmit();
        }}
      >
        {mode === "set"
          ? t("profilePassword.modes.set")
          : mode === "change"
            ? t("profilePassword.modes.change")
            : t("profilePassword.modes.remove")}
      </Button>

      <Dialog
        open={isVerifyOpen}
        onOpenChange={(open) => {
          if (!isVerifying) {
            setIsVerifyOpen(open);
            if (!open) setVerifyPassword("");
          }
        }}
      >
        <DialogContent className="max-w-md">
          <DialogHeader>
            <DialogTitle>{t("profilePassword.verifyDialog.title")}</DialogTitle>
            <DialogDescription>
              {t("profilePassword.verifyDialog.description")}
            </DialogDescription>
          </DialogHeader>
          <Input
            type="password"
            placeholder={t("profilePassword.fields.currentPassword")}
            value={verifyPassword}
            autoFocus
            onChange={(e) => setVerifyPassword(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && verifyPassword.length > 0) {
                e.preventDefault();
                void onVerify();
              }
            }}
          />
          <DialogFooter>
            <Button
              variant="outline"
              disabled={isVerifying}
              onClick={() => {
                setIsVerifyOpen(false);
                setVerifyPassword("");
              }}
            >
              {t("common.buttons.cancel")}
            </Button>
            <Button
              disabled={isVerifying || verifyPassword.length === 0}
              onClick={() => void onVerify()}
            >
              {isVerifying
                ? t("common.buttons.loading")
                : t("profilePassword.verifyDialog.submit")}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}
