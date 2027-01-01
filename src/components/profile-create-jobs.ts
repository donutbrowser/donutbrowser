import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useCallback, useEffect, useRef, useState } from "react";
import { useCreateWhenBrowserReady } from "@/components/create-profile-wait";
import { useBrowserDownload } from "@/hooks/use-browser-download";
import { trashIsOff } from "@/hooks/use-trash-events";
import i18n from "@/i18n";
import { translateBackendError } from "@/lib/backend-errors";
import { type CreateKind, setCreateDraft } from "@/lib/create-drafts";
import { errorHelp } from "@/lib/error-help";
import { notifySystem } from "@/lib/system-notify";
import {
  dismissToast,
  showErrorToast,
  showSuccessToast,
  showToast,
  showUndoToast,
} from "@/lib/toast-utils";
import { downloadWayfern } from "@/lib/wayfern-download";
import type {
  BrowserProfile,
  BulkCreateResult,
  TemplateSettings,
  WayfernConfig,
} from "@/types";

/** One profile as the create form describes it; the version comes later. */
export interface NewProfileInput {
  name: string;
  proxyId?: string;
  vpnId?: string;
  wayfernConfig?: WayfernConfig;
  groupId?: string;
  extensionGroupId?: string;
  ephemeral?: boolean;
  dnsBlocklist?: string;
  dnsServer?: string;
  startUrls?: string[];
  launchHook?: string;
  password?: string;
}

export type ProfileCreateRequest =
  | { kind: "one"; profile: NewProfileInput }
  | {
      kind: "batch";
      settings: TemplateSettings;
      name: string;
      count: number;
      password?: string;
    };

export interface ProfileCreateJob {
  /** The name the toasts show. */
  label: string;
  request: ProfileCreateRequest;
  /** The browser version to use; absent while none is ready. */
  version?: string;
  /** The version to download when none is on disk. */
  latestVersion?: string;
  /** What the form held, for Edit after a failure or a Stop. */
  draft: unknown;
}

/** What a create's toast knows about it. */
export interface ToastJob {
  id: string;
  title: string;
  stopped: boolean;
  /** Its toast is on screen. */
  shown?: boolean;
  /** Opens the form again with what was typed; without it, no Edit. */
  edit?: () => void;
}

interface LiveJob extends ProfileCreateJob, ToastJob {
  /** Waiting for the browser, in line behind other creates, or running. */
  phase: "browser" | "line" | "running";
}

/** A quick create shows no toast at all; a slow one shows it after this. */
const QUIET_MS = 400;

let lastJobId = 0;

/** A toast id for a new create. */
export function createJobId() {
  lastJobId += 1;
  return `profile-create-${lastJobId}`;
}

function editAction(job: ToastJob) {
  const edit = job.edit;
  if (!edit) return undefined;
  return {
    label: i18n.t("common.buttons.edit"),
    onClick: () => {
      dismissToast(job.id);
      edit();
    },
  };
}

function showWorking(
  job: ToastJob,
  description: string,
  onStop: (() => void) | null,
  progress?: { done: number; total: number },
) {
  job.shown = true;
  showToast({
    id: job.id,
    type: "loading",
    title: job.title,
    description,
    progress,
    duration: Number.POSITIVE_INFINITY,
    dismissible: false,
    action:
      job.stopped || !onStop
        ? undefined
        : { label: i18n.t("common.buttons.stop"), onClick: onStop },
  });
}

/** The button that fixes the error, with Edit beside it; else Edit alone. */
function failureActions(job: ToastJob, fix: ReturnType<typeof editAction>) {
  const edit = editAction(job);
  return fix ? { action: fix, secondaryAction: edit } : { action: edit };
}

function showDownloadFailed(job: LiveJob) {
  showErrorToast(i18n.t("create.job.downloadFailed", { name: job.label }), {
    id: job.id,
    action: editAction(job),
  });
}

/** Stop came after the backend made the profile: it goes, and says so. */
async function discardStopped(job: ToastJob, profile: BrowserProfile) {
  const t = i18n.t;
  try {
    await invoke("delete_profile", { profileId: profile.id });
  } catch (error) {
    showErrorToast(t("create.job.stoppedLateKept", { name: profile.name }), {
      id: job.id,
      description: translateBackendError(t, error),
    });
    return;
  }
  if (profile.ephemeral || (await trashIsOff())) {
    showSuccessToast(
      t("create.job.stoppedLateDeleted", { name: profile.name }),
      { id: job.id, sound: "trash", action: editAction(job) },
    );
    return;
  }
  showUndoToast(
    t("create.job.stoppedLate", { name: profile.name }),
    async () => {
      try {
        await invoke("restore_trashed_profile", { profileId: profile.id });
      } catch (error) {
        showErrorToast(
          t("trash.restoreFailed", { error: translateBackendError(t, error) }),
        );
      }
    },
    { id: job.id },
  );
}

/**
 * Makes one profile with a backend call that cannot be cancelled. A quick
 * one shows no toast; a slow one shows its toast with Stop, and a profile
 * that is made after Stop goes to the trash, with Undo. A failure is the
 * caller's to report, under `job.id`.
 */
export async function makeProfileInToast(
  job: ToastJob,
  make: () => Promise<BrowserProfile>,
  finish?: (profile: BrowserProfile) => Promise<void>,
) {
  const t = i18n.t;
  const stop = () => {
    if (job.stopped) return;
    job.stopped = true;
    showWorking(job, t("create.job.stopping"), null);
  };
  // A toast already on screen (it waited) goes on at once.
  const timer = window.setTimeout(
    () =>
      showWorking(
        job,
        t(job.stopped ? "create.job.stopping" : "create.job.working"),
        stop,
      ),
    job.shown ? 0 : QUIET_MS,
  );
  try {
    const profile = await make();
    if (job.stopped) {
      await discardStopped(job, profile);
      return;
    }
    await finish?.(profile);
    if (job.shown) {
      showSuccessToast(t("create.job.created", { name: profile.name }), {
        id: job.id,
      });
    }
  } finally {
    window.clearTimeout(timer);
  }
}

/**
 * Runs the creates the New surface hands over, after it has closed: waits
 * for the browser download and its terms, then makes the profiles one job
 * at a time. Each job reports in one toast, with Stop while it can stop and
 * Edit when it did not make what was asked.
 */
export function useProfileCreateJobs(onReopen: (kind: CreateKind) => void) {
  const t = i18n.t;
  const {
    isBrowserDownloading,
    downloadBrowser,
    loadDownloadedVersions,
    downloadedVersionsMap,
  } = useBrowserDownload();
  const downloading = isBrowserDownloading("wayfern");
  const ready =
    (downloadedVersionsMap.wayfern ?? []).length > 0 && !downloading;

  const onReopenRef = useRef(onReopen);
  onReopenRef.current = onReopen;
  const latestRef = useRef<string | undefined>(undefined);
  const waitingRef = useRef<LiveJob[]>([]);
  const [waitingCount, setWaitingCount] = useState(0);
  const lineRef = useRef<Promise<void>>(Promise.resolve());
  const runningRef = useRef(0);

  useEffect(() => {
    void loadDownloadedVersions("wayfern").catch(() => []);
  }, [loadDownloadedVersions]);

  const showProgress = (
    job: LiveJob,
    description: string,
    progress?: { done: number; total: number },
  ) => showWorking(job, description, () => stop(job), progress);

  const waitText = (browserReady: boolean) =>
    browserReady
      ? t("create.job.waitTerms", { browser: "Wayfern" })
      : t("createProfile.version.createWhenReady", { browser: "Wayfern" });

  const setPassword = async (profileId: string, password: string) => {
    try {
      await invoke("set_profile_password", { profileId, password });
    } catch (error) {
      showErrorToast(
        t("errors.setProfilePasswordFailed", {
          error: translateBackendError(t, error),
        }),
      );
    }
  };

  const pickVersion = async (job: LiveJob) => {
    if (job.version) return job.version;
    const versions = await loadDownloadedVersions("wayfern");
    const latest = job.latestVersion ?? latestRef.current;
    return latest && versions.includes(latest) ? latest : versions[0];
  };

  const runOne = async (job: LiveJob, input: NewProfileInput) => {
    const version = await pickVersion(job);
    if (!version) {
      showDownloadFailed(job);
      return;
    }
    await makeProfileInToast(
      job,
      () =>
        invoke<BrowserProfile>("create_browser_profile_new", {
          name: input.name,
          browserStr: "wayfern",
          version,
          releaseType: "stable",
          proxyId: input.proxyId,
          vpnId: input.vpnId,
          wayfernConfig: input.wayfernConfig,
          groupId: input.groupId,
          ephemeral: input.ephemeral,
          dnsBlocklist: input.dnsBlocklist,
          dnsServer: input.dnsServer,
          launchHook: input.launchHook,
          startUrls: input.startUrls,
        }),
      async (profile) => {
        if (input.extensionGroupId) {
          try {
            await invoke("assign_extension_group_to_profile", {
              profileId: profile.id,
              extensionGroupId: input.extensionGroupId,
            });
          } catch (error) {
            console.error("Failed to assign extension group:", error);
          }
        }
        if (input.password && !input.ephemeral) {
          await setPassword(profile.id, input.password);
        }
      },
    );
  };

  const runBatch = async (
    job: LiveJob,
    request: Extract<ProfileCreateRequest, { kind: "batch" }>,
  ) => {
    const { settings, name, count, password } = request;
    showProgress(
      job,
      t("templates.progress", { done: 0, total: count }),
      count > 1 ? { done: 0, total: count } : undefined,
    );
    const stopListening = await listen<{ done: number; total: number }>(
      "profiles-bulk-create-progress",
      (event) => {
        if (job.stopped) return;
        showProgress(
          job,
          t("templates.progress", event.payload),
          count > 1 ? event.payload : undefined,
        );
      },
    );
    try {
      const result = await invoke<BulkCreateResult>("bulk_create_profiles", {
        settings,
        name,
        count,
      });
      const [first] = result.created;
      if (count === 1 && first && password) {
        await setPassword(first.id, password);
      }
      const outcome = result.error
        ? t("templates.stoppedEarly", {
            created: result.created.length,
            total: count,
            error: translateBackendError(t, result.error),
          })
        : t("templates.created", { count: result.created.length });
      if (result.error) {
        showErrorToast(outcome, {
          id: job.id,
          ...failureActions(job, errorHelp(t, result.error, job.id).action),
        });
      } else {
        showSuccessToast(outcome, { id: job.id });
      }
      if (count > 1) {
        void notifySystem({ title: t("templates.notifyTitle"), body: outcome });
      }
    } finally {
      stopListening();
    }
  };

  const execute = async (job: LiveJob) => {
    if (job.stopped) return;
    job.phase = "running";
    runningRef.current += 1;
    try {
      if (job.request.kind === "batch") await runBatch(job, job.request);
      else await runOne(job, job.request.profile);
    } catch (error) {
      const { reason, action, ...help } = errorHelp(
        t,
        error,
        job.id,
        () => void createAfterDownload(job),
      );
      showErrorToast(t("errors.createProfileFailed", { error: reason }), {
        id: job.id,
        ...help,
        ...failureActions(job, action),
      });
    } finally {
      runningRef.current -= 1;
    }
  };

  /** Jobs run one at a time: a batch's Stop is one switch for all batches. */
  const enqueue = (job: LiveJob) => {
    job.phase = "line";
    if (runningRef.current > 0) showProgress(job, t("create.job.queued"));
    const turn = lineRef.current.then(() => execute(job));
    lineRef.current = turn.catch(() => {});
  };

  /** The create that failed for want of a newer Wayfern, once it is there. */
  const createAfterDownload = async (job: LiveJob) => {
    job.phase = "browser";
    showProgress(job, waitText(false));
    const downloaded = await downloadWayfern();
    if (job.stopped) return;
    if (downloaded) enqueue(job);
    else showDownloadFailed(job);
  };

  const releaseWaiting = () => {
    const jobs = waitingRef.current.splice(0);
    setWaitingCount(0);
    for (const job of jobs) enqueue(job);
  };

  const browserWait = useCreateWhenBrowserReady({
    ready,
    downloading,
    startDownload: () => {
      const version = latestRef.current;
      if (!version) return;
      void downloadBrowser("wayfern", version).catch((error: unknown) => {
        console.error("Failed to download Wayfern:", error);
      });
    },
    recheck: async () => (await loadDownloadedVersions("wayfern")).length,
    create: releaseWaiting,
  });
  const browserWaitRef = useRef(browserWait);
  browserWaitRef.current = browserWait;

  function stop(job: LiveJob) {
    if (job.stopped) return;
    job.stopped = true;
    if (job.phase === "running") {
      if (job.request.kind === "batch") {
        void invoke("cancel_bulk_create_profiles");
      }
      showProgress(job, t("create.job.stopping"));
      return;
    }
    const waiting = waitingRef.current;
    const index = waiting.indexOf(job);
    if (index >= 0) {
      waiting.splice(index, 1);
      setWaitingCount(waiting.length);
      if (waiting.length === 0) browserWaitRef.current.cancel();
    }
    showSuccessToast(t("create.job.stopped", { name: job.label }), {
      id: job.id,
      sound: null,
      action: editAction(job),
    });
  }

  // The waiting toasts say what they wait for: the download, then the terms.
  // biome-ignore lint/correctness/useExhaustiveDependencies: the count is the trigger
  useEffect(() => {
    for (const job of waitingRef.current) showProgress(job, waitText(ready));
  }, [ready, waitingCount]);

  // A download that stops without a browser drops the waiting creates.
  const wasWaiting = useRef(false);
  useEffect(() => {
    const was = wasWaiting.current;
    wasWaiting.current = browserWait.waiting;
    if (!was || browserWait.waiting) return;
    const dropped = waitingRef.current.splice(0);
    setWaitingCount(0);
    for (const job of dropped) showDownloadFailed(job);
  }, [browserWait.waiting]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: reads refs only
  const submit = useCallback((request: ProfileCreateJob) => {
    const job: LiveJob = {
      ...request,
      id: createJobId(),
      title:
        request.request.kind === "batch" && request.request.count > 1
          ? t("create.job.titleMany")
          : t("create.job.title", { name: request.label }),
      stopped: false,
      phase: "browser",
      edit: () => {
        setCreateDraft("profile", request.draft);
        onReopenRef.current("profile");
      },
    };
    if (request.latestVersion) latestRef.current = request.latestVersion;
    if (request.version) {
      enqueue(job);
      return;
    }
    waitingRef.current.push(job);
    setWaitingCount(waitingRef.current.length);
    browserWaitRef.current.request();
  }, []);

  return { submit };
}
