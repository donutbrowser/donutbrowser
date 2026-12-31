import * as React from "react";
import { useTranslation } from "react-i18next";
import type { ProfilesListProps } from "@/components/profile-list/types";
import type { BrowserProfile } from "@/types";

/** Renames a profile in place, in its row or on its tile. */
export function useInlineRename({
  isRuntimeLocked,
  onRenameProfile,
}: Pick<ProfilesListProps, "onRenameProfile"> & {
  /** A profile that runs, starts or stops keeps its name. */
  isRuntimeLocked: (profileId: string) => boolean;
}) {
  const { t } = useTranslation();
  const [profileToRename, setProfileToRename] =
    React.useState<BrowserProfile | null>(null);
  const [newProfileName, setNewProfileName] = React.useState("");
  const [renameError, setRenameError] = React.useState<string | null>(null);
  const [isRenamingSaving, setIsRenamingSaving] = React.useState(false);
  const renameContainerRef = React.useRef<HTMLDivElement | null>(null);

  // A running browser keeps the name it launched with, so close any inline
  // rename that was open when the profile entered a runtime transition.
  const locked =
    profileToRename !== null && isRuntimeLocked(profileToRename.id);
  React.useEffect(() => {
    if (!locked) return;
    setProfileToRename(null);
    setNewProfileName("");
    setRenameError(null);
  }, [locked]);

  const startRename = React.useCallback((profile: BrowserProfile) => {
    setProfileToRename(profile);
    setNewProfileName(profile.name);
    setRenameError(null);
  }, []);

  const handleRename = React.useCallback(async () => {
    if (!profileToRename || !newProfileName.trim()) return;

    try {
      setIsRenamingSaving(true);
      await onRenameProfile(profileToRename.id, newProfileName.trim());
      setProfileToRename(null);
      setNewProfileName("");
      setRenameError(null);
    } catch (error) {
      setRenameError(
        error instanceof Error
          ? error.message
          : t("errors.renameProfileFailed", { error: String(error) }),
      );
    } finally {
      setIsRenamingSaving(false);
    }
  }, [profileToRename, newProfileName, onRenameProfile, t]);

  // Cancel inline rename on outside click
  React.useEffect(() => {
    if (!profileToRename) return;
    const handleClickOutside = (event: MouseEvent) => {
      const target = event.target as Node | null;
      if (
        target &&
        renameContainerRef.current &&
        !renameContainerRef.current.contains(target)
      ) {
        setProfileToRename(null);
        setNewProfileName("");
        setRenameError(null);
      }
    };
    document.addEventListener("mousedown", handleClickOutside);
    return () => {
      document.removeEventListener("mousedown", handleClickOutside);
    };
  }, [profileToRename]);

  return React.useMemo(
    () => ({
      renameContainerRef,
      profileToRename,
      setProfileToRename,
      newProfileName,
      setNewProfileName,
      renameError,
      setRenameError,
      isRenamingSaving,
      startRename,
      handleRename,
    }),
    [
      profileToRename,
      newProfileName,
      renameError,
      isRenamingSaving,
      startRename,
      handleRename,
    ],
  );
}
