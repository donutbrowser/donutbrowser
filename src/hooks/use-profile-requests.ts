import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { translateBackendError } from "@/lib/backend-errors";
import { requestNotice, reservedFor } from "@/lib/profile-requests";
import { notifySystem } from "@/lib/system-notify";
import {
  dismissToast,
  showErrorToast,
  showSuccessToast,
  showToast,
} from "@/lib/toast-utils";
import { playUiSound } from "@/lib/ui-sounds";
import type { ProfileRequest } from "@/types";

/** How long a free profile's Launch button is offered. */
const FREE_OFFER_MS = 15_000;

/** The live asks this device shows, and their changes one by one. */
export function useProfileRequests(
  onChange?: (request: ProfileRequest) => void,
): ProfileRequest[] {
  const [requests, setRequests] = useState<ProfileRequest[]>([]);
  const onChangeRef = useRef(onChange);
  onChangeRef.current = onChange;

  useEffect(() => {
    let active = true;
    const read = async () => {
      try {
        const list = await invoke<ProfileRequest[]>("get_profile_requests");
        if (active) setRequests(list);
      } catch (err) {
        console.warn("Failed to read profile requests:", err);
      }
    };
    void read();
    const unlisten = listen<{ request: ProfileRequest | null }>(
      "profile-request-changed",
      ({ payload }) => {
        if (payload.request) onChangeRef.current?.(payload.request);
        void read();
      },
    );
    return () => {
      active = false;
      void unlisten.then((fn) => {
        fn();
      });
    };
  }, []);

  return requests;
}

/** Asks the holder for a profile, and says so. */
export function useAskForProfile() {
  const { t } = useTranslation();
  return useCallback(
    async (profileId: string, profile: string): Promise<boolean> => {
      try {
        const request = await invoke<ProfileRequest>("request_profile", {
          profileId,
        });
        showSuccessToast(
          t("teamRequests.asked", { email: request.holderEmail, profile }),
          { id: toastId(request) },
        );
        return true;
      } catch (err) {
        showErrorToast(translateBackendError(t, err));
        return false;
      }
    },
    [t],
  );
}

const toastId = (request: ProfileRequest) => `profile-request-${request.id}`;

/**
 * Shows each ask to the person it is for: the holder answers it, and the
 * asker hears the answer and can launch. Call it once, from the main page.
 */
export function useProfileRequestToasts({
  nameOf,
  onLaunch,
}: {
  nameOf: (profileId: string) => string | null;
  onLaunch: (profileId: string) => void;
}) {
  const { t } = useTranslation();
  // Asks whose toast is up, and those this person is answering now.
  const shown = useRef(new Set<string>());
  const answering = useRef(new Set<string>());
  const latest = useRef({ nameOf, onLaunch });
  latest.current = { nameOf, onLaunch };

  const profileOf = useCallback(
    (request: ProfileRequest) =>
      latest.current.nameOf(request.profileId) ??
      t("teamRequests.unnamedProfile"),
    [t],
  );

  const answer = useCallback(
    async (request: ProfileRequest, handOver: boolean) => {
      if (answering.current.has(request.id)) return;
      answering.current.add(request.id);
      const id = toastId(request);
      const profile = profileOf(request);
      if (handOver) {
        showToast({
          type: "loading",
          id,
          title: t("teamRequests.handingOver", { profile }),
          duration: Number.POSITIVE_INFINITY,
        });
      } else {
        dismissToast(id);
      }
      try {
        await invoke("answer_profile_request", {
          requestId: request.id,
          handOver,
        });
        if (handOver) {
          showSuccessToast(
            t("teamRequests.handedOver", {
              profile,
              email: request.requesterEmail,
            }),
            { id },
          );
        }
      } catch (err) {
        showErrorToast(translateBackendError(t, err), { id });
      } finally {
        answering.current.delete(request.id);
        shown.current.delete(request.id);
      }
    },
    [profileOf, t],
  );

  const say = useCallback(
    (request: ProfileRequest) => {
      const notice = requestNotice(request);
      if (!notice) return;
      const id = toastId(request);
      const profile = profileOf(request);
      const launch = {
        label: t("teamRequests.launch"),
        onClick: () => {
          dismissToast(id);
          latest.current.onLaunch(request.profileId);
        },
      };
      switch (notice) {
        case "answer": {
          const title = t("teamRequests.asks", {
            email: request.requesterEmail,
            profile,
          });
          shown.current.add(request.id);
          playUiSound("attention");
          showToast({
            type: "info",
            id,
            title,
            description: t("teamRequests.asksHint"),
            duration: Number.POSITIVE_INFINITY,
            dismissible: false,
            secondaryAction: {
              label: t("teamRequests.notNow"),
              onClick: () => void answer(request, false),
            },
            action: {
              label: t("teamRequests.handOver"),
              onClick: () => void answer(request, true),
            },
          });
          void notifySystem({ title });
          return;
        }
        case "ready": {
          const left = reservedFor(request, Date.now());
          if (left === 0) return;
          shown.current.add(request.id);
          const title = t("teamRequests.ready", { profile });
          showSuccessToast(title, {
            id,
            description: t("teamRequests.readyHint", {
              time: new Date(request.reservedUntil ?? "").toLocaleTimeString(),
            }),
            duration: left,
            action: launch,
          });
          void notifySystem({ title });
          return;
        }
        case "free": {
          const title = t("teamRequests.free", { profile });
          showSuccessToast(title, {
            id,
            duration: FREE_OFFER_MS,
            action: launch,
          });
          void notifySystem({ title });
          return;
        }
        case "declined":
          showToast({
            type: "info",
            id,
            title: t("teamRequests.declined", {
              email: request.holderEmail,
              profile,
            }),
          });
          return;
        case "unanswered":
          showToast({
            type: "info",
            id,
            title: t("teamRequests.unanswered", {
              email: request.holderEmail,
              profile,
            }),
          });
          return;
        case "givenToOther":
          showToast({
            type: "info",
            id,
            title: t("teamRequests.givenToOther", { profile }),
          });
          return;
      }
    },
    [answer, profileOf, t],
  );

  const requests = useProfileRequests((request) => {
    // Answered or over: its question goes, and what is new is said below.
    if (
      shown.current.has(request.id) &&
      requestNotice(request) === null &&
      !answering.current.has(request.id)
    ) {
      shown.current.delete(request.id);
      dismissToast(toastId(request));
    }
    say(request);
  });

  // What was asked before this window opened or while the stream was down, and
  // questions that went away with it.
  useEffect(() => {
    const live = new Set(requests.map((request) => request.id));
    for (const id of [...shown.current]) {
      if (!live.has(id) && !answering.current.has(id)) {
        shown.current.delete(id);
        dismissToast(`profile-request-${id}`);
      }
    }
    for (const request of requests) {
      if (!shown.current.has(request.id) && !answering.current.has(request.id))
        say(request);
    }
  }, [requests, say]);
}
