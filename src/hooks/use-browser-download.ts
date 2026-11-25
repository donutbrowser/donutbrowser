import { invoke } from "@tauri-apps/api/core";
import type { Event as TauriEvent } from "@tauri-apps/api/event";
import { listen } from "@tauri-apps/api/event";
import { useCallback, useEffect, useRef, useState } from "react";
import i18n from "@/i18n";
import { parseBackendError, translateBackendError } from "@/lib/backend-errors";
import { getBrowserDisplayName } from "@/lib/browser-utils";
import {
  dismissToast,
  showDownloadToast,
  showErrorToast,
  showSuccessToast,
  showToast,
} from "@/lib/toast-utils";

interface GithubRelease {
  tag_name: string;
  assets: {
    name: string;
    browser_download_url: string;
    hash?: string;
  }[];
  published_at: string;
  is_nightly: boolean;
}

interface BrowserVersionInfo {
  version: string;
  date: string;
}

interface DownloadProgress {
  browser: string;
  version: string;
  downloaded_bytes: number;
  total_bytes?: number;
  percentage: number;
  speed_bytes_per_sec: number;
  eta_seconds?: number;
  stage: string;
  error?: string;
}

/**
 * A failed download, with Retry. The reason is shown only when the backend
 * coded it; raw text such as a network library's message never reaches the
 * person.
 */
function showDownloadErrorToast(
  title: string,
  error: unknown,
  fallback: string,
  id: string,
  retry: () => void,
) {
  showErrorToast(title, {
    id,
    description: parseBackendError(error)
      ? translateBackendError(i18n.t, error)
      : fallback,
    duration: 8000,
    action: {
      label: i18n.t("common.buttons.retry"),
      onClick: () => {
        dismissToast(id);
        retry();
      },
    },
  });
}

/** Starts the app's own download of the active browsers again. */
function retryActiveBrowsers() {
  invoke("ensure_active_browsers_downloaded").catch((err: unknown) => {
    console.error("Failed to restart the browser download:", err);
  });
}

/** Starts the GeoIP database download again; its events show the outcome. */
function retryGeoip() {
  invoke("download_geoip_database").catch((err: unknown) => {
    console.error("Failed to restart the GeoIP download:", err);
  });
}

interface BrowserVersionsResult {
  versions: string[];
  new_versions_count?: number;
  total_versions_count: number;
}

export function useBrowserDownload() {
  const [availableVersions, setAvailableVersions] = useState<GithubRelease[]>(
    [],
  );
  const [downloadedVersionsMap, setDownloadedVersionsMap] = useState<
    Record<string, string[]>
  >({});
  const [downloadingBrowsers, setDownloadingBrowsers] = useState<Set<string>>(
    new Set(),
  );
  const [downloadProgress, setDownloadProgress] =
    useState<DownloadProgress | null>(null);
  // Last non-terminal stage seen per browser-version. The backend's terminal
  // "error" event does not say which phase failed, and only a failed
  // extraction deletes the archive, so the phase it interrupted is what
  // decides which message the user gets.
  const lastDownloadStageRef = useRef(new Map<string, string>());

  const formatTime = useCallback((seconds: number): string => {
    if (seconds < 60) {
      return `${Math.round(seconds)}s`;
    }
    if (seconds < 3600) {
      const minutes = Math.floor(seconds / 60);
      const remainingSeconds = Math.round(seconds % 60);
      return `${minutes}m ${remainingSeconds}s`;
    }
    const hours = Math.floor(seconds / 3600);
    const minutes = Math.floor((seconds % 3600) / 60);
    return `${hours}h ${minutes}m`;
  }, []);

  const formatBytes = useCallback((bytes: number): string => {
    if (bytes === 0) return "0 B";
    const k = 1024;
    const sizes = ["B", "KB", "MB", "GB"];
    const i = Math.floor(Math.log(bytes) / Math.log(k));
    return `${Number.parseFloat((bytes / k ** i).toFixed(1))} ${sizes[i]}`;
  }, []);

  const loadVersions = useCallback(async (browserStr: string) => {
    const browserName = getBrowserDisplayName(browserStr);

    // Use a simple loading state instead of toast for version fetching
    console.log(`Fetching ${browserName} versions...`);

    try {
      const versionInfos = await invoke<BrowserVersionInfo[]>(
        "fetch_browser_versions_cached_first",
        { browserStr },
      );

      // Convert BrowserVersionInfo to GithubRelease format for compatibility
      const githubReleases: GithubRelease[] = versionInfos.map(
        (versionInfo) => ({
          tag_name: versionInfo.version,
          assets: [],
          published_at: versionInfo.date,
          is_nightly: false,
        }),
      );

      setAvailableVersions(githubReleases);
      return githubReleases;
    } catch (error) {
      console.error("Failed to load versions:", error);
      showErrorToast(
        i18n.t("browserDownload.toast.fetchVersionsFailed", {
          browser: browserName,
        }),
        {
          description:
            error instanceof Error
              ? error.message
              : i18n.t("common.errors.unknown"),
          duration: 4000,
        },
      );
      throw error;
    }
  }, []);

  const loadVersionsWithNewCount = useCallback(async (browserStr: string) => {
    const browserName = getBrowserDisplayName(browserStr);

    try {
      // Get versions with new count info and cached detailed info
      const result = await invoke<BrowserVersionsResult>(
        "fetch_browser_versions_with_count_cached_first",
        { browserStr },
      );

      // Get detailed version info for compatibility
      const versionInfos = await invoke<BrowserVersionInfo[]>(
        "fetch_browser_versions_cached_first",
        { browserStr },
      );

      // Convert BrowserVersionInfo to GithubRelease format for compatibility
      const githubReleases: GithubRelease[] = versionInfos.map(
        (versionInfo) => ({
          tag_name: versionInfo.version,
          assets: [],
          published_at: versionInfo.date,
          is_nightly: false,
        }),
      );

      setAvailableVersions(githubReleases);

      // Show notification about new versions if any were found
      if (result.new_versions_count && result.new_versions_count > 0) {
        showSuccessToast(
          i18n.t("browserDownload.toast.foundNewVersions", {
            count: result.new_versions_count,
            browser: browserName,
          }),
          {
            duration: 3000,
            description: i18n.t(
              "browserDownload.toast.totalAvailableVersions",
              { count: result.total_versions_count },
            ),
          },
        );
      }

      return githubReleases;
    } catch (error) {
      console.error("Failed to load versions:", error);
      showErrorToast(
        i18n.t("browserDownload.toast.fetchVersionsFailed", {
          browser: browserName,
        }),
        {
          description:
            error instanceof Error
              ? error.message
              : i18n.t("common.errors.unknown"),
          duration: 4000,
        },
      );
      throw error;
    }
  }, []);

  const loadDownloadedVersions = useCallback(async (browserStr: string) => {
    try {
      const versions = await invoke<string[]>(
        "get_downloaded_browser_versions",
        { browserStr },
      );
      setDownloadedVersionsMap((prev) => ({ ...prev, [browserStr]: versions }));
      return versions;
    } catch (error) {
      console.error("Failed to load downloaded versions:", error);
      throw error;
    }
  }, []);

  const downloadBrowser = useCallback(
    async (
      browserStr: string,
      version: string,
      suppressNotifications = false,
    ) => {
      const browserName = getBrowserDisplayName(browserStr);
      setDownloadingBrowsers((prev) => new Set(prev).add(browserStr));

      try {
        // Check browser compatibility before attempting download
        const isSupported = await invoke<boolean>(
          "is_browser_supported_on_platform",
          { browserStr },
        );
        if (!isSupported) {
          const supportedBrowsers = await invoke<string[]>(
            "get_supported_browsers",
          );
          throw new Error(
            `${browserName} is not supported on your platform. Supported browsers: ${supportedBrowsers
              .map(getBrowserDisplayName)
              .join(", ")}`,
          );
        }

        await invoke("download_browser", { browserStr, version });
        await loadDownloadedVersions(browserStr);
      } catch (error) {
        console.error("Failed to download browser:", error);

        // A download already running reports through its own toasts.
        const inFlight = String(error).includes("is already being downloaded");
        if (!suppressNotifications && !inFlight) {
          // Dismiss any existing download toast and show error
          dismissToast(`download-${browserStr}-${version}`);

          // Same id as the progress listener's error toast, so the concrete
          // backend message replaces the generic one instead of stacking on it.
          showDownloadErrorToast(
            i18n.t("browserDownload.toast.downloadFailed", {
              browser: browserName,
              version,
            }),
            error,
            i18n.t("browserDownload.toast.downloadFailedDescription"),
            `download-error-${browserStr}-${version}`,
            () => {
              invoke("download_browser", { browserStr, version }).catch(
                (err: unknown) => {
                  console.error("Failed to retry the download:", err);
                },
              );
            },
          );
        }
        throw error;
      } finally {
        setDownloadingBrowsers((prev) => {
          const next = new Set(prev);
          next.delete(browserStr);
          return next;
        });
      }
    },
    [loadDownloadedVersions],
  );

  const isVersionDownloaded = useCallback(
    (version: string) => {
      return Object.values(downloadedVersionsMap).some((versions) =>
        versions.includes(version),
      );
    },
    [downloadedVersionsMap],
  );

  // Check if a browser type is currently downloading
  const isBrowserDownloading = useCallback(
    (browserStr: string) => {
      return downloadingBrowsers.has(browserStr);
    },
    [downloadingBrowsers],
  );

  // Legacy isDownloading for backwards compatibility
  const isDownloading = downloadingBrowsers.size > 0;

  // Listen for download progress events (browsers) and GeoIP progress events
  useEffect(() => {
    let unlistenBrowser: (() => void) | null = null;
    let unlistenGeoip: (() => void) | null = null;

    const setupListeners = async () => {
      try {
        // Browser binaries download progress
        unlistenBrowser = await listen<DownloadProgress>(
          "download-progress",
          async (event: TauriEvent<DownloadProgress>) => {
            const progress = event.payload;
            setDownloadProgress(progress);

            const downloadKey = `${progress.browser}-${progress.version}`;
            const interruptedStage =
              lastDownloadStageRef.current.get(downloadKey);

            if (
              progress.stage === "downloading" ||
              progress.stage === "extracting" ||
              progress.stage === "verifying"
            ) {
              lastDownloadStageRef.current.set(downloadKey, progress.stage);
              setDownloadingBrowsers((prev) => {
                if (prev.has(progress.browser)) return prev;
                return new Set(prev).add(progress.browser);
              });
            } else {
              lastDownloadStageRef.current.delete(downloadKey);
            }

            const browserName = getBrowserDisplayName(progress.browser);

            if (progress.stage === "downloading") {
              const speedMBps = (
                progress.speed_bytes_per_sec /
                (1024 * 1024)
              ).toFixed(1);
              const etaText = progress.eta_seconds
                ? formatTime(progress.eta_seconds)
                : i18n.t("browserDownload.toast.calculating");

              const toastId = `download-${browserName.toLowerCase()}-${progress.version}`;
              showDownloadToast(
                browserName,
                progress.version,
                "downloading",
                {
                  percentage: progress.percentage,
                  speed: speedMBps,
                  eta: etaText,
                },
                {
                  onCancel: () => {
                    invoke("cancel_download", {
                      browserStr: progress.browser,
                      version: progress.version,
                    }).catch((err) => {
                      console.error("Failed to cancel download:", err);
                    });
                    dismissToast(toastId);
                  },
                },
              );
            } else if (progress.stage === "extracting") {
              showDownloadToast(
                browserName,
                progress.version,
                "extracting",
                progress.percentage > 0
                  ? { percentage: progress.percentage }
                  : undefined,
              );
            } else if (progress.stage === "verifying") {
              showDownloadToast(browserName, progress.version, "verifying");
            } else if (progress.stage === "cancelled") {
              setDownloadingBrowsers((prev) => {
                const next = new Set(prev);
                next.delete(progress.browser);
                return next;
              });
              dismissToast(
                `download-${browserName.toLowerCase()}-${progress.version}`,
              );
              setDownloadProgress(null);
            } else if (progress.stage === "error") {
              setDownloadingBrowsers((prev) => {
                const next = new Set(prev);
                next.delete(progress.browser);
                return next;
              });
              dismissToast(
                `download-${browserName.toLowerCase()}-${progress.version}`,
              );
              setDownloadProgress(null);
              const wasExtracting = interruptedStage === "extracting";
              showDownloadErrorToast(
                i18n.t(
                  wasExtracting
                    ? "browserDownload.toast.extractionFailed"
                    : "browserDownload.toast.downloadFailed",
                  {
                    browser: browserName,
                    version: progress.version,
                  },
                ),
                progress.error,
                i18n.t(
                  wasExtracting
                    ? "browserDownload.toast.extractionFailedDescription"
                    : "browserDownload.toast.downloadFailedDescription",
                ),
                `download-error-${progress.browser}-${progress.version}`,
                retryActiveBrowsers,
              );
            } else if (progress.stage === "completed") {
              setDownloadingBrowsers((prev) => {
                const next = new Set(prev);
                next.delete(progress.browser);
                return next;
              });
              try {
                await loadDownloadedVersions(progress.browser);
              } catch {
                /* empty */
              }
              showDownloadToast(browserName, progress.version, "completed");
              setDownloadProgress(null);
            }
          },
        );
      } catch (error) {
        console.error("Failed to setup download progress listener:", error);
      }

      try {
        // GeoIP database download progress
        unlistenGeoip = await listen<{
          stage: string;
          percentage: number;
          message: string;
          downloaded_bytes?: number;
          total_bytes?: number;
          speed_bytes_per_sec?: number;
          eta_seconds?: number;
        }>(
          "geoip-download-progress",
          (
            event: TauriEvent<{
              stage: string;
              percentage: number;
              message: string;
              downloaded_bytes?: number;
              total_bytes?: number;
              speed_bytes_per_sec?: number;
              eta_seconds?: number;
            }>,
          ) => {
            const { stage, percentage, speed_bytes_per_sec, eta_seconds } =
              event.payload;
            if (stage === "downloading") {
              const speedMBps = speed_bytes_per_sec
                ? (speed_bytes_per_sec / (1024 * 1024)).toFixed(1)
                : undefined;
              const etaText = eta_seconds ? formatTime(eta_seconds) : undefined;
              showToast({
                id: "geoip-download",
                type: "download",
                title: i18n.t("browserDownload.toast.geoipDownloading"),
                stage: "downloading",
                progress: {
                  percentage,
                  ...(speedMBps ? { speed: speedMBps } : {}),
                  ...(etaText ? { eta: etaText } : {}),
                },
              });
            } else if (stage === "completed") {
              showToast({
                id: "geoip-download",
                type: "download",
                title: i18n.t("browserDownload.toast.geoipDownloaded"),
                stage: "completed",
              });
            } else if (stage === "failed") {
              showDownloadErrorToast(
                i18n.t("browserDownload.toast.geoipFailed"),
                null,
                i18n.t("browserDownload.toast.downloadFailedDescription"),
                "geoip-download",
                retryGeoip,
              );
            }
          },
        );
      } catch (error) {
        console.error("Failed to setup GeoIP progress listener:", error);
      }
    };

    void setupListeners();

    return () => {
      if (unlistenBrowser) {
        try {
          unlistenBrowser();
        } catch (error) {
          console.error("Failed to cleanup browser download listener:", error);
        }
      }
      if (unlistenGeoip) {
        try {
          unlistenGeoip();
        } catch (error) {
          console.error("Failed to cleanup GeoIP progress listener:", error);
        }
      }
    };
  }, [formatTime, loadDownloadedVersions]);

  return {
    availableVersions,
    downloadedVersionsMap,
    isDownloading,
    isBrowserDownloading,
    downloadingBrowsers,
    downloadProgress,
    loadVersions,
    loadVersionsWithNewCount,
    loadDownloadedVersions,
    downloadBrowser,
    isVersionDownloaded,
    formatBytes,
    formatTime,
  };
}
