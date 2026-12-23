import type { ProfileLockInfo, ProfileRequest } from "@/types";

/**
 * Asks for a profile a team member runs: what the row's lock mark says, and
 * what each change tells the person. Pure; the cloud decides who may ask.
 */

/** What the lock mark of a row says about the profile and its holder. */
export type LockMark =
  | { kind: "inUse"; canAsk: boolean }
  | { kind: "saving" }
  /** This account asked and waits for the answer. */
  | { kind: "asked"; requestId: string }
  /** The holder said yes; their session uploads. */
  | { kind: "handingOver" };

export function lockMark(
  lock: Pick<ProfileLockInfo, "state" | "canRequest">,
  own: ProfileRequest | undefined,
): LockMark {
  if (own?.status === "granted") return { kind: "handingOver" };
  if (lock.state === "saving") return { kind: "saving" };
  if (own?.status === "open") return { kind: "asked", requestId: own.id };
  return { kind: "inUse", canAsk: lock.canRequest };
}

/** This account's own live ask for a profile. */
export function ownRequest(
  requests: readonly ProfileRequest[],
  profileId: string,
): ProfileRequest | undefined {
  return requests.find(
    (request) => request.profileId === profileId && request.role === "asker",
  );
}

export type RequestNotice =
  /** The holder must answer. */
  | "answer"
  /** The profile is kept for the asker, who can launch it. */
  | "ready"
  /** Its holder closed it before they answered. */
  | "free"
  | "declined"
  | "unanswered"
  | "givenToOther";

/** What a changed ask tells the person; null for nothing new to say. */
export function requestNotice(request: ProfileRequest): RequestNotice | null {
  if (request.role === "holder") {
    return request.status === "open" ? "answer" : null;
  }
  switch (request.status) {
    case "ready":
      return "ready";
    case "declined":
      return "declined";
    case "ended":
      switch (request.reason) {
        case "released":
          return "free";
        case "expired":
          return "unanswered";
        case "handed_over":
          return "givenToOther";
        default:
          return null;
      }
    default:
      return null;
  }
}

/** How long the profile is still kept for the asker, in milliseconds. */
export function reservedFor(request: ProfileRequest, now: number): number {
  const until = Date.parse(request.reservedUntil ?? "");
  return Number.isNaN(until) ? 0 : Math.max(0, until - now);
}
