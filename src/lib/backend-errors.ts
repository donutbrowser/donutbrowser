import type { TFunction } from "i18next";

/**
 * Backend error codes returned from Rust Tauri commands.
 * Keep this list in sync with the codes used in `src-tauri/src/profile/password.rs`.
 */
export type BackendErrorCode =
  | "ENTERPRISE_SYNC_FORBIDDEN"
  | "ENTERPRISE_SIGNED_OUT"
  | "ENTERPRISE_SERVER_ERROR"
  | "ENTERPRISE_SERVER_UNREACHABLE"
  | "ENTERPRISE_RATE_LIMITED"
  | "ENTERPRISE_ACCOUNT_DISABLED"
  | "ENTERPRISE_INVALID_CREDENTIALS"
  | "ENTERPRISE_INVALID_TOTP"
  | "ENTERPRISE_TOTP_REQUIRED"
  | "ENTERPRISE_NOT_CONFIGURED"
  | "SETTINGS_SAVE_FAILED"
  | "ENTERPRISE_SERVER_URL_REQUIRED"
  | "INVALID_SERVER_URL"
  | "DONUT_CLOUD_DISABLED"
  | "TABLE_PREFERENCES_INVALID"
  | "TABLE_PREFERENCES_LOAD_FAILED"
  | "TABLE_PREFERENCES_SAVE_FAILED"
  | "INCORRECT_PASSWORD"
  | "LOCKED_OUT"
  | "PROFILE_NOT_FOUND"
  | "PROFILE_OTHER_OS"
  | "PROFILE_NOT_PROTECTED"
  | "PROFILE_ALREADY_PROTECTED"
  | "PROFILE_RUNNING"
  | "SITE_STORAGE_NOT_FOUND"
  | "SITE_STORAGE_UNSAFE_PATH"
  | "SITE_STORAGE_IO_FAILED"
  | "PROFILE_PAIRED_TWICE"
  | "URL_SCHEME_NOT_ALLOWED"
  | "TOOL_IS_LOCAL_ONLY"
  | "TYPING_TOO_LONG"
  | "PROFILE_EPHEMERAL"
  | "PROFILE_MISSING_SALT"
  | "PROFILE_LOCKED"
  | "INVALID_PROFILE_ID"
  | "PASSWORD_TOO_SHORT"
  | "INVALID_LAUNCH_HOOK_URL"
  | "DNS_SERVER_INVALID"
  | "PROFILE_STATUS_EXISTS"
  | "PROFILE_STATUS_NOT_FOUND"
  | "PROFILE_STATUS_COLOR_INVALID"
  | "PROFILE_STATUS_NAME_TOO_LONG"
  | "PROFILE_STATUS_LIMIT_REACHED"
  | "PROXY_ROTATION_URL_INVALID"
  | "PROXY_ROTATION_URL_MISSING"
  | "PROXY_ROTATION_TIMEOUT"
  | "PROXY_ROTATION_UNREACHABLE"
  | "PROXY_ROTATION_FAILED"
  | "BYPASS_RULE_INVALID"
  | "START_URL_INVALID"
  | "START_URLS_TOO_MANY"
  | "TOTP_KEY_INVALID"
  | "TOTP_LABEL_TOO_LONG"
  | "TOTP_LIMIT_REACHED"
  | "TOTP_ENTRY_NOT_FOUND"
  | "DNS_BLOCKLIST_INVALID"
  | "WEBRTC_MODE_INVALID"
  | "NOTE_ICON_INVALID"
  | "NOTE_COLOR_INVALID"
  | "TEMPLATE_NOT_FOUND"
  | "TEMPLATE_EXISTS"
  | "TEMPLATE_NAME_TOO_LONG"
  | "TEMPLATE_LIMIT_REACHED"
  | "BULK_CREATE_COUNT_INVALID"
  | "BULK_CREATE_BUSY"
  | "COOKIE_DB_LOCKED"
  | "COOKIE_DB_UNAVAILABLE"
  | "COOKIE_IMPORT_BROWSER_RUNNING"
  | "COOKIE_IMPORT_PROFILE_PROTECTED"
  | "COOKIE_IMPORT_REMOTE_SESSION"
  | "COOKIE_IMPORT_NO_COOKIES"
  | "SELF_HOSTED_REQUIRES_LOGOUT"
  | "SELF_HOSTED_TEAM_SEAT"
  | "ACCOUNT_SYNC_SIGN_IN_REQUIRED"
  | "ACCOUNT_SYNC_PLAN_REQUIRED"
  | "ACCOUNT_SYNC_UNAVAILABLE"
  | "SYNC_SERVER_URL_INVALID"
  | "SYNC_SERVER_UNREACHABLE"
  | "SYNC_SERVER_STORAGE_UNREACHABLE"
  | "SYNC_SERVER_NO_ACCOUNTS"
  | "SYNC_SERVER_ADDRESS_MISMATCH"
  | "REMOTE_NEEDS_DONUT_SYNC"
  | "PROXY_NOT_FOUND"
  | "GROUP_NOT_FOUND"
  | "GROUP_ALREADY_EXISTS"
  | "NAME_CANNOT_BE_EMPTY"
  | "WAYFERN_VERSION_NOT_AVAILABLE"
  | "VPN_NOT_FOUND"
  | "EXTENSION_NOT_FOUND"
  | "EXTENSION_GROUP_NOT_FOUND"
  | "EXTENSION_UNSUPPORTED_FILE_TYPE"
  | "EXTENSION_DIR_NOT_FOUND"
  | "EXTENSION_NOT_A_DIRECTORY"
  | "EXTENSION_PATH_INVALID"
  | "EXTENSION_MANIFEST_MISSING"
  | "EXTENSION_MANIFEST_INVALID"
  | "EXTENSION_DIR_TOO_LARGE"
  | "EXTENSION_PATH_HAS_COMMA"
  | "EXTENSION_LINK_REQUIRES_DIRECTORY"
  | "EXTENSION_LINKED_CANNOT_SYNC"
  | "EXTENSION_URL_INVALID"
  | "EXTENSION_DOWNLOAD_FAILED"
  | "EXTENSION_NOT_AN_EXTENSION"
  | "EXTENSION_TOO_LARGE"
  | "CANNOT_MODIFY_CLOUD_MANAGED_PROXY"
  | "SYNC_LOCKED_BY_PROFILE"
  | "SYNC_NOT_CONFIGURED"
  | "FINGERPRINT_REQUIRES_PRO"
  | "WAYFERN_LAUNCH_ARGS_REQUIRES_PRO"
  | "WAYFERN_LAUNCH_ARG_INVALID"
  | "WAYFERN_LAUNCH_ARG_RESERVED"
  | "WAYFERN_LAUNCH_ARG_NOT_ALLOWED"
  | "WAYFERN_LAUNCH_ARG_VALUE_INVALID"
  | "WAYFERN_LAUNCH_ARGS_LIMIT"
  | "PROXY_NOT_WORKING"
  | "PROXY_PAYMENT_REQUIRED"
  | "PROXY_TLS_HANDSHAKE_FAILED"
  | "VPN_NOT_WORKING"
  | "CAMOUFOX_IMPORT_DEPRECATED"
  | "PROXY_SIDECAR_VERSION_MISMATCH"
  | "PROXY_SIDECAR_NOT_RESPONDING"
  | "WAYFERN_NOT_RESPONDING"
  | "UPDATE_CHECKSUMS_UNAVAILABLE"
  | "UPDATE_CHECKSUM_MISMATCH"
  | "BROWSER_CHECKSUM_UNAVAILABLE"
  | "BROWSER_CHECKSUM_MISMATCH"
  // Browser engines (`engines/` in the backend).
  | "ENGINE_UNKNOWN"
  | "ENGINE_ACTION_UNSUPPORTED"
  | "ENGINE_PLATFORM_UNSUPPORTED"
  | "ENGINE_VERSION_INVALID"
  | "ENGINE_VERSION_NOT_INSTALLED"
  | "ENGINE_VERSION_IN_USE"
  | "CHROMIUM_SNAPSHOT_UNAVAILABLE"
  | "CHROMIUM_LOCAL_INVALID"
  | "CHROMIUM_LOCAL_NOT_CHROMIUM"
  | "CHROMIUM_LAUNCH_FAILED"
  | "SESSION_TEST_INVALID"
  | "SESSION_TEST_NOT_FOUND"
  | "SESSION_TEST_STORAGE_FAILED"
  | "SESSION_TEST_BROWSER_FAILED"
  | "SESSION_TEST_SERVER_FAILED"
  | "SESSION_TEST_EXPORT_FAILED"
  | "SESSION_TEST_BUSY"
  | "SESSION_TEST_PROFILE_RUNNING"
  | "SESSION_TEST_ENGINE_UNSUPPORTED"
  | "SESSION_TEST_SCRATCH_UNAVAILABLE"
  | "SESSION_TEST_TIME_LIMIT"
  | "SESSION_TEST_INTERRUPTED"
  | "SYSTEM_PROXY_UNREACHABLE"
  | "PROFILE_ROUTE_REQUIRED"
  | "PROFILE_ROUTE_UNAVAILABLE"
  | "UPDATE_PROFILES_RUNNING"
  | "UPDATE_PREPARATION_FAILED"
  | "PORTABLE_UPDATE_FAILED"
  | "PROFILE_NAME_EXISTS"
  | "IMPORT_SOURCE_NOT_FOUND"
  | "IMPORT_SOURCE_NOT_CHROMIUM"
  | "IMPORT_SOURCE_BROWSER_RUNNING"
  | "IMPORT_NO_ITEMS"
  | "BROWSER_NOT_DOWNLOADED"
  | "BROWSER_DOWNLOAD_FAILED"
  | "ARCHIVE_EXTRACTION_FAILED"
  | "UNSUPPORTED_ARCHIVE_FORMAT"
  | "CLEAR_ON_CLOSE_UNAVAILABLE"
  | "DOWNLOAD_FOLDER_INVALID"
  | "PROXY_AND_VPN_MUTUALLY_EXCLUSIVE"
  | "FINGERPRINT_MATCH_FAILED"
  | "INVALID_DNS_RULES_JSON"
  | "UNSUPPORTED_DNS_RULES_FORMAT"
  | "DNS_RULES_SAVE_FAILED"
  | "DNS_RULES_EXPORT_FAILED"
  | "WAYFERN_TERMS_REQUIRED"
  | "API_PORT_UNAVAILABLE"
  | "MCP_AGENT_UNKNOWN"
  | "MCP_TOOLSET_UNKNOWN"
  | "SCHEDULED_AUTOMATION_NOT_ENTITLED"
  | "AGENT_SCHEDULE_INVALID"
  | "AGENT_SCHEDULE_NOT_FOUND"
  | "TEAM_ROLE_READ_ONLY"
  | "TEAM_ACTIVITY_FORBIDDEN"
  | "TEAM_ACTIVITY_NOT_ENTITLED"
  | "TEAM_ACTIVITY_INVALID"
  | "TEAM_ACTIVITY_EXPORT_FAILED"
  | "TEAM_ACCESS_FORBIDDEN"
  | "TEAM_ACCESS_INVALID"
  | "TEAM_MEMBER_NOT_FOUND"
  | "TEAM_GROUP_ACCESS_DENIED"
  | "TEAM_ACCESS_NOT_ENTITLED"
  | "REPLAY_RECIPE_NOT_FOUND"
  | "INDEXED_DB_UNAVAILABLE"
  | "INDEXED_DB_TOO_LARGE"
  | "SNAPSHOT_INVALID"
  | "SNAPSHOT_NOTHING_TO_KEEP"
  | "SNAPSHOT_NOT_FOUND"
  | "RESTORE_POINTS_UNSUPPORTED"
  | "RESTORE_POINT_FAILED"
  | "RESTORE_POINTS_NEED_SYNC"
  | "LOCAL_STORAGE_EPHEMERAL"
  | "LOCAL_STORAGE_PROFILE_PROTECTED"
  | "LOCAL_STORAGE_UNREADABLE"
  | "LOCAL_STORAGE_UNWRITABLE"
  | "LOCAL_STORAGE_ORIGIN_INVALID"
  | "LOCAL_STORAGE_ORIGIN_TOO_LARGE"
  | "LOCAL_STORAGE_TOO_MANY_ORIGINS"
  | "LOCAL_STORAGE_IMPORT_TOO_LARGE"
  | "STORAGE_STATE_INVALID"
  | "LOCAL_STORAGE_BROWSER_RUNNING"
  | "LOCAL_STORAGE_REMOTE_SESSION"
  | "MCP_AGENT_INSTALL_FAILED"
  | "MCP_AGENT_REMOVE_FAILED"
  | "MCP_REMOTE_REQUIRES_SIGN_IN"
  | "MCP_REMOTE_UNAUTHORIZED"
  | "MCP_REMOTE_SLOT_TAKEN"
  | "MCP_REMOTE_NOT_ENTITLED"
  | "MCP_REMOTE_UNREACHABLE"
  | "MCP_REMOTE_KEY_MISSING"
  | "MCP_REMOTE_KEY_LIMIT"
  | "MCP_REMOTE_KEY_UNAVAILABLE"
  | "VLESS_CONFIG_INVALID"
  | "XRAY_UNAVAILABLE"
  | "XRAY_UNSUPPORTED_OS"
  | "XRAY_START_FAILED"
  | "CLOUD_NOT_SIGNED_IN"
  | "CLOUD_UNREACHABLE"
  | "CLOUD_REQUEST_FAILED"
  | "CLOUD_BROWSER_UPDATING"
  | "REMOTE_RATE_LIMITED"
  | "REMOTE_NO_CAPACITY"
  // The deployment has no fleet credential at all, which is not the same as a
  // busy fleet — telling the two apart is the whole reason it is coded.
  | "REMOTE_NOT_CONFIGURED"
  // The launch was refused for a reason the user cannot wait out (a bad
  // request, a profile that will not run). `params.detail` carries the
  // server's own words.
  | "REMOTE_LAUNCH_REFUSED"
  // The fleet never answered a launch (timeout or connection failure), even on
  // the retry that de-duplicates on the idempotency key. Nothing was refused;
  // the user can only try again.
  | "REMOTE_FLEET_UNREACHABLE"
  // Already at the account's concurrent-session ceiling. `params.limit`/`live`.
  | "REMOTE_CONCURRENCY_LIMIT"
  // Asked to drive a session that has not reached `live` yet.
  | "REMOTE_SESSION_NOT_DRIVABLE"
  // The profile's OS is not one a leased host serves (e.g. an android
  // fingerprint). `params.platform` names it.
  | "REMOTE_PLATFORM_UNSUPPORTED"
  // Sync is on but no upload has ever completed, so a remote host would pull an
  // empty profile and overwrite the real one. Refused before any lease.
  | "REMOTE_PROFILE_NOT_SYNCED"
  | "REMOTE_NOT_ENTITLED"
  | "REMOTE_INTERACTIVE_NOT_ENTITLED"
  // The profile's exit only resolves on this computer, so a leased host cannot
  // use it. Its own code rather than the Cookie Bot's twin: the two refusals
  // name different features, and a user told their "Cookie Bot" needs a public
  // proxy while they were opening a browser by hand cannot act on that.
  | "REMOTE_REQUIRES_REMOTE_EXIT_NODE"
  // The exit's PROTOCOL is the problem, not its address. A VLESS server is as
  // publicly routable as any other, so the reachability check passes and the
  // sentence above sends the user to fix the one part of their config that was
  // already right. `params.kind` names the protocol.
  | "REMOTE_PROXY_KIND_UNSUPPORTED"
  | "REMOTE_SESSION_REFUSED"
  | "REMOTE_SESSION_NOT_FOUND"
  | "REMOTE_SESSION_CONFLICT"
  | "REMOTE_SYNC_IN_PROGRESS"
  | "REMOTE_HOURS_EXHAUSTED"
  | "REMOTE_REQUIRES_CLOUD_SYNC"
  | "REMOTE_ENCRYPTED_SYNC_UNSUPPORTED"
  | "SYNC_PASSWORD_BLOCKS_REMOTE_RUN"
  | "REMOTE_UNKNOWN_PLATFORM"
  | "PROFILE_RUNNING_REMOTELY"
  | "PROFILE_REMOTE_SYNC_PENDING"
  | "PROFILE_DATA_NOT_DOWNLOADED"
  | "PROFILE_LOCKED_BY_MEMBER"
  | "PROFILE_LOCKED_ELSEWHERE"
  | "PROFILE_LOCK_UNAVAILABLE"
  // Another device of the account, or a teammate, runs this synced profile.
  // `params.device` names it, `params.expiresAt` is when its lease ends,
  // `params.canTakeOver` is "true" for this account's own device.
  | "PROFILE_LEASE_HELD"
  // The pull before a launch timed out and its download had not stopped.
  | "PROFILE_STILL_SYNCING"
  | "NOT_TEAM_MEMBER"
  | "COOKIE_BOT_NOT_ENTITLED"
  | "COOKIE_BOT_NOT_ENROLLED"
  | "COOKIE_BOT_SCHEDULE_CONFLICT"
  | "COOKIE_BOT_RUN_IN_PROGRESS"
  | "COOKIE_BOT_RUN_NOT_FOUND"
  | "COOKIE_BOT_INVALID_SCHEDULE"
  | "COOKIE_BOT_INVALID_TIMEZONE"
  | "COOKIE_BOT_INVALID_PERIOD"
  | "COOKIE_BOT_SITE_LIMIT"
  | "COOKIE_BOT_REQUIRES_CLOUD_SYNC"
  | "COOKIE_BOT_ENCRYPTED_SYNC_UNSUPPORTED"
  | "COOKIE_BOT_UNKNOWN_PLATFORM"
  | "COOKIE_BOT_UNSUPPORTED_PLATFORM"
  | "COOKIE_BOT_REQUIRES_EXIT_NODE"
  // The profile HAS an exit, but only this machine can reach it (127.0.0.1, a
  // LAN address, a `.local` name). Its own code because the fix is different:
  // "attach a proxy" is unactionable advice for someone whose proxy is plainly
  // attached.
  | "COOKIE_BOT_REQUIRES_REMOTE_EXIT_NODE"
  | "COOKIE_BOT_EXIT_CHECK_FAILED"
  // ...and its twin for an exit whose PROTOCOL no host can speak. Kept apart
  // from the address refusal because a VLESS server is publicly routable: the
  // user is not being asked for a different address, they are being asked for a
  // different kind of exit. `params.kind` names it.
  | "COOKIE_BOT_PROXY_KIND_UNSUPPORTED"
  | "COOKIE_BOT_CUSTOM_DNS_UNSUPPORTED"
  // The server's own names for two refusals the schedule, profile-state and
  // run-now routes can return. `COOKIE_BOT_REQUIRES_PROXY` is the
  // server-side twin of the local `COOKIE_BOT_REQUIRES_EXIT_NODE` precondition;
  // without a case here the single most important refusal in the feature
  // rendered as the raw machine identifier.
  | "COOKIE_BOT_REQUIRES_PROXY"
  | "COOKIE_BOT_TOUCH_FINGERPRINT_UNSUPPORTED"
  | "RECIPES_NOT_ENTITLED"
  | "AGENT_RECIPE_INVALID"
  | "AGENT_RECIPE_NOT_FOUND"
  | "AGENT_TARGET_INVALID"
  | "AGENT_TARGET_OFFLINE"
  | "AGENT_PLATFORM_INVALID"
  | "AGENT_RUN_LIMIT_REACHED"
  | "AGENT_REQUEST_NOT_FOUND"
  | "AGENT_REQUEST_CLOSED"
  | "AGENT_ANSWER_EMPTY"
  | "AGENT_NOTE_EMPTY"
  | "AGENT_TEXT_TOO_LONG"
  | "AGENT_SESSION_NOT_FOUND"
  | "AGENT_NOT_ENTITLED"
  | "NO_CREDITS"
  | "AGENT_PLAN_REQUIRED"
  | "TASK_BUDGET"
  | "AGENT_UNSUPPORTED"
  | "AGENT_BUSY"
  | "AGENT_TOKEN_REQUIRED"
  | "AGENT_ENGINE_FAILED"
  | "AGENT_API_BASE_REFUSED"
  | "AGENT_INVALID_PARAMS"
  | "AGENT_TASK_UNKNOWN"
  | "AGENT_TASK_ENDED"
  | "AGENT_APPROVAL_UNKNOWN"
  | "AGENT_ENGINE_RESTARTED"
  | "AGENT_BROWSER_UNREACHABLE"
  | "AGENT_BROWSER_CLOSED"
  | "AGENT_TASK_SILENT"
  | "AGENT_PROMPT_EMPTY"
  | "AGENT_START_URL_INVALID"
  | "AGENT_ROUTINE_INVALID"
  | "AGENT_ROUTINE_NOT_FOUND"
  | "AGENT_ROUTINE_LIMIT"
  | "AGENT_SCHEDULE_TOO_OFTEN"
  | "AGENT_NOT_ENABLED"
  | "DESKTOP_OFFLINE"
  | "DESKTOP_REFUSED"
  | "RUN_LOST"
  | "AGENT_NO_PROFILES"
  | "AGENT_TOO_MANY_PROFILES"
  | "AGENT_TASK_NOT_FOUND"
  | "AGENT_BATCH_NOT_FOUND"
  | "AGENT_ACTION_INVALID"
  | "AGENT_CHAT_NOT_FOUND"
  | "AGENT_COLUMN_DUPLICATE"
  | "AGENT_EXPORT_FAILED"
  | "AGENT_SETTINGS_NOT_SAVED"
  | "AGENT_MEMORY_UNREADABLE"
  | "AGENT_NOTE_NOT_FOUND"
  | "AGENT_PLAYBOOK_INVALID"
  | "AGENT_PLAYBOOK_READ_ONLY"
  | "AGENT_PLAYBOOK_NOT_FOUND"
  | "AGENT_PLAYBOOK_LIMIT"
  | "AGENT_PLAYBOOK_SITE_INVALID"
  | "AGENT_SUBSCRIPTION_INVALID"
  | "AGENT_SUBSCRIPTION_URL_INVALID"
  | "AGENT_SUBSCRIPTION_NOT_FOUND"
  | "AGENT_SUBSCRIPTION_LIMIT"
  | "AGENT_INTEGRATIONS_NOT_ENTITLED"
  | "AGENT_FIELD_INVALID"
  | "AGENT_HOOK_NOT_FOUND"
  | "AGENT_HOOK_BUSY"
  | "AGENT_ROUTINE_DISABLED"
  | "AGENT_ACTION_CAP"
  | "FEEDBACK_MESSAGE_EMPTY"
  | "FEEDBACK_MESSAGE_TOO_LONG"
  | "FEEDBACK_EMAIL_INVALID"
  | "FEEDBACK_INVALID"
  | "FEEDBACK_RATE_LIMITED"
  | "FEEDBACK_SEND_FAILED"
  | "FEEDBACK_LOGS_UNREADABLE"
  | "FINGERPRINT_EXIT_MISMATCH"
  // `detail` carries the browser's error for support.
  | "WAYFERN_FINGERPRINT_APPLY_FAILED"
  | "WAYFERN_FINGERPRINT_GENERATION_FAILED"
  | "WAYFERN_GENERATION_LIMIT_REACHED"
  // Signing in again is the fix; `detail` names the profile's OS.
  | "WAYFERN_CROSS_OS_REQUIRES_PLAN"
  // `detail` names the profile's OS.
  | "WAYFERN_CROSS_OS_PRIMARY_DEVICE"
  | "WAYFERN_IDENTITY_REFUSED"
  | "WAYFERN_INSTANCE_LIMIT_REACHED"
  | "WAYFERN_REINSTALLING"
  | "TOO_MANY_BROWSERS_RUNNING"
  | "WAYFERN_PLAN_CHECK_UNAVAILABLE"
  | "WAYFERN_CUSTOM_FINGERPRINT_REQUIRES_PLAN"
  | "WAYFERN_GENERATION_UNAVAILABLE"
  // `retryAfterSeconds` says when creation is possible again.
  | "PROFILE_GENERATION_LIMIT_REACHED"
  | "WAYFERN_BROWSER_BUSY"
  | "WAYFERN_BROWSER_EXITED"
  | "WAYFERN_SCREEN_NOT_OFFERED"
  | "WAYFERN_SCREEN_NOT_FOUND"
  | "WAYFERN_SCREEN_OPTIONS_FAILED"
  | "PROFILE_EXPORT_FAILED"
  | "PROFILE_EXPORT_TOO_LARGE"
  | "PROFILE_IMPORT_FAILED"
  | "PROFILE_IMPORT_TOO_NEW"
  | "PROFILE_IMPORT_UNSAFE_ARCHIVE"
  | "RECORDING_ALREADY_RUNNING"
  | "PROFILE_NOT_RUNNING"
  | "NETWORK_CAPTURE_FAILED"
  | "NETWORK_CAPTURE_NOT_RUNNING"
  | "BROWSER_UPDATE_REQUIRED"
  | "RECORDING_FAILED"
  | "LAUNCH_CONSENT_EXPIRED"
  | "LAUNCH_CANCELLED"
  | "EXTENSION_UPDATE_CHECK_FAILED"
  | "EXTENSION_NOT_FROM_STORE"
  | "EXTENSION_UPDATE_NEEDS_CONSENT"
  | "PREVIEWS_NOT_ENTITLED"
  | "BOOKMARKS_FILE_INVALID"
  | "VPN_WORKER_START_FAILED"
  | "EXIT_PROBE_FAILED"
  | "CAMOUFOX_REMOVED"
  | "NO_E2E_PASSWORD_SET"
  | "TRASH_ENTRY_NOT_FOUND"
  | "TRASH_RESTORE_CONFLICT"
  | "ENTITY_IN_USE"
  | "VPN_KEY_UNREADABLE"
  // Synchronised windows.
  | "SYNC_SESSION_NOT_FOUND"
  | "SYNC_FOLLOWER_NOT_FOUND"
  | "SYNC_SESSION_UNAVAILABLE"
  | "SYNC_DISPLAY_UNAVAILABLE"
  | "SYNC_DISPLAY_TOO_SMALL"
  | "SYNC_ARRANGE_FAILED"
  // Cloud sync failures, from SyncError::user_code in sync/types.rs.
  | "SYNC_CANCELLED"
  | "SYNC_SERVER_ERROR"
  | "SYNC_STORAGE_REJECTED"
  | "SYNC_TRANSFER_INCOMPLETE"
  | "SYNC_AUTH_FAILED"
  | "SYNC_FORBIDDEN"
  | "SYNC_PROFILE_LIMIT_REACHED"
  | "SYNC_TOO_LARGE"
  | "SYNC_RATE_LIMITED"
  | "SYNC_SERVER_REJECTED"
  | "SYNC_LOCAL_FILES_FAILED"
  | "SYNC_DATA_INVALID"
  | "SYNC_DECRYPT_FAILED"
  | "SYNC_CROSS_OS_PROFILE"
  | "SYNC_EPHEMERAL_PROFILE"
  | "SYNC_TOMBSTONE_NOT_CLEARED"
  | "SYNC_NOT_ENABLED"
  // Proxy and VPN route checks and route health.
  | "PROXY_UPSTREAM_UNREACHABLE"
  | "PROXY_UPSTREAM_TIMEOUT"
  | "PROXY_AUTH_FAILED"
  | "VPN_UNREACHABLE"
  | "INTERNAL_ERROR";

export interface BackendError {
  code: BackendErrorCode;
  params?: Record<string, string>;
}

/** The local time a sync lease ends, e.g. "14:05". */
export function leaseExpiryTime(expiresAt: string | undefined): string {
  const date = expiresAt ? new Date(expiresAt) : null;
  if (!date || Number.isNaN(date.getTime())) return "";
  return date.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
}

/**
 * Try to parse a backend error string as a structured `{code, params}` payload.
 * Returns null if the string isn't structured (e.g. raw error from a command
 * that doesn't yet emit codes — caller should fall back to showing the raw text).
 */
export function parseBackendError(err: unknown): BackendError | null {
  const raw = err instanceof Error ? err.message : String(err);
  // The agent engine and run reports carry a bare code ("AGENT_BUSY").
  if (/^[A-Z][A-Z0-9_]{2,63}$/.test(raw)) return { code: raw } as BackendError;
  // Some commands still put their own context before a coded error
  // ("Failed to load VPN config: {"code":...}"); the code is what counts.
  const start = raw.startsWith("{") ? 0 : raw.indexOf('{"code":');
  if (start < 0) return null;
  const message = raw.slice(start);
  try {
    const parsed = JSON.parse(message);
    if (
      parsed &&
      typeof parsed === "object" &&
      typeof parsed.code === "string"
    ) {
      return parsed as BackendError;
    }
  } catch {
    // not JSON
  }
  return null;
}

/**
 * Translate a backend error to a localized string. Falls back to the raw
 * message if the error isn't a structured backend error.
 */
/**
 * A leased-host operating system as a person reads it.
 *
 * macOS / Windows / Linux are proper nouns, the same in every locale, so they
 * are not translated — only mapped from the wire value the fleet uses.
 */
function remoteOsLabel(platform: string): string {
  switch (platform) {
    case "macos":
      return "macOS";
    case "windows":
      return "Windows";
    case "linux":
      return "Linux";
    case "android":
      return "Android";
    case "ios":
      return "iOS";
    default:
      return platform;
  }
}

/** Validation reason codes of SESSION_TEST_INVALID, translated. */
const REASON_KEYS: Record<string, string> = {
  empty: "sessionTests.reasons.empty",
  too_long: "sessionTests.reasons.tooLong",
  too_many: "sessionTests.reasons.tooMany",
  out_of_range: "sessionTests.reasons.outOfRange",
  invalid_domain: "sessionTests.reasons.invalidDomain",
  wildcard_too_broad: "sessionTests.reasons.wildcardTooBroad",
  invalid_port: "sessionTests.reasons.invalidPort",
  invalid_url: "sessionTests.reasons.invalidUrl",
  url_has_credentials: "sessionTests.reasons.urlHasCredentials",
  scheme_not_allowed: "sessionTests.reasons.schemeNotAllowed",
  host_not_allowed: "sessionTests.reasons.hostNotAllowed",
  invalid_cookie_name: "sessionTests.reasons.invalidCookieName",
  invalid_path: "sessionTests.reasons.invalidPath",
  invalid_json: "sessionTests.reasons.invalidJson",
  invalid_profile: "sessionTests.reasons.invalidProfile",
  isolation_needs_profile: "sessionTests.reasons.isolationNeedsProfile",
  not_found: "sessionTests.reasons.notFound",
  builtin_readonly: "sessionTests.reasons.builtinReadonly",
  in_use: "sessionTests.reasons.inUse",
  no_profiles: "sessionTests.reasons.noProfiles",
  not_running: "sessionTests.reasons.notRunning",
  not_paused: "sessionTests.reasons.notPaused",
};

function sessionTestReason(t: TFunction, reason: string): string {
  const key = REASON_KEYS[reason];
  return key ? t(key) : reason;
}

const KIND_KEYS: Record<string, string> = {
  task: "sessionTests.kinds.task",
  scenario: "sessionTests.kinds.scenario",
  run: "sessionTests.kinds.run",
};

function sessionTestKind(t: TFunction, kind: string): string {
  const key = KIND_KEYS[kind];
  return key ? t(key) : kind;
}

export function translateBackendError(t: TFunction, err: unknown): string {
  const parsed = parseBackendError(err);
  if (!parsed) {
    return err instanceof Error ? err.message : String(err);
  }
  switch (parsed.code) {
    case "TABLE_PREFERENCES_INVALID":
      return t("backendErrors.tablePreferencesInvalid");
    case "TABLE_PREFERENCES_LOAD_FAILED":
      return t("backendErrors.tablePreferencesLoadFailed");
    case "TABLE_PREFERENCES_SAVE_FAILED":
      return t("backendErrors.tablePreferencesSaveFailed");
    case "INCORRECT_PASSWORD":
      return t("backendErrors.incorrectPassword");
    case "LOCKED_OUT": {
      const seconds = Number.parseInt(parsed.params?.seconds ?? "0", 10);
      return t("backendErrors.lockedOut", {
        duration: formatLockoutDuration(t, seconds),
      });
    }
    case "PROFILE_NOT_FOUND":
      return t("backendErrors.profileNotFound");
    case "PROFILE_OTHER_OS":
      return parsed.params?.os
        ? t("crossOs.cannotLaunch", { os: remoteOsLabel(parsed.params.os) })
        : t("crossOs.cannotLaunchUnknown");
    case "PROFILE_NOT_PROTECTED":
      return t("backendErrors.profileNotProtected");
    case "PROFILE_ALREADY_PROTECTED":
      return t("backendErrors.profileAlreadyProtected");
    case "TOOL_IS_LOCAL_ONLY":
      return t("backendErrors.toolIsLocalOnly");
    case "TYPING_TOO_LONG":
      return t("backendErrors.typingTooLong", {
        seconds: parsed.params?.seconds ?? "",
        limit: parsed.params?.limit ?? "",
      });
    case "URL_SCHEME_NOT_ALLOWED":
      return t("backendErrors.urlSchemeNotAllowed");
    case "PROFILE_RUNNING":
      return t("backendErrors.profileRunning");
    case "SITE_STORAGE_NOT_FOUND":
      return t("backendErrors.siteStorageNotFound");
    case "SITE_STORAGE_UNSAFE_PATH":
      return t("backendErrors.siteStorageUnsafePath");
    case "SITE_STORAGE_IO_FAILED":
      return t("backendErrors.siteStorageIoFailed", {
        detail: parsed.params?.detail ?? "",
      });
    case "PROFILE_PAIRED_TWICE":
      return t("backendErrors.profilePairedTwice");
    case "PROFILE_EPHEMERAL":
      return t("backendErrors.profileEphemeral");
    case "PROFILE_MISSING_SALT":
      return t("backendErrors.profileMissingSalt");
    case "PROFILE_LOCKED":
      return t("backendErrors.profileLocked");
    case "INVALID_PROFILE_ID":
      return t("backendErrors.invalidProfileId");
    case "PASSWORD_TOO_SHORT": {
      const min = Number.parseInt(parsed.params?.min ?? "8", 10);
      return t("backendErrors.passwordTooShort", { min });
    }
    case "INVALID_LAUNCH_HOOK_URL":
      return t("backendErrors.invalidLaunchHookUrl");
    case "DNS_SERVER_INVALID":
      return t("backendErrors.dnsServerInvalid");
    case "PROFILE_STATUS_EXISTS":
      return t("backendErrors.profileStatusExists");
    case "PROFILE_STATUS_NOT_FOUND":
      return t("backendErrors.profileStatusNotFound");
    case "PROFILE_STATUS_COLOR_INVALID":
      return t("backendErrors.profileStatusColorInvalid");
    case "PROFILE_STATUS_NAME_TOO_LONG":
      return t("backendErrors.profileStatusNameTooLong");
    case "PROFILE_STATUS_LIMIT_REACHED":
      return t("backendErrors.profileStatusLimitReached");
    case "PROXY_ROTATION_URL_INVALID":
      return t("backendErrors.proxyRotationUrlInvalid");
    case "PROXY_ROTATION_URL_MISSING":
      return t("backendErrors.proxyRotationUrlMissing");
    case "PROXY_ROTATION_TIMEOUT":
      return t("backendErrors.proxyRotationTimeout");
    case "PROXY_ROTATION_UNREACHABLE":
      return t("backendErrors.proxyRotationUnreachable");
    case "PROXY_ROTATION_FAILED":
      return t("backendErrors.proxyRotationFailed", {
        status: parsed.params?.status ?? "",
      });
    case "BYPASS_RULE_INVALID":
      return t("backendErrors.bypassRuleInvalid", {
        rule: parsed.params?.rule ?? "",
      });
    case "START_URL_INVALID":
      return t("backendErrors.startUrlInvalid", {
        url: parsed.params?.url ?? "",
      });
    case "START_URLS_TOO_MANY":
      return t("backendErrors.startUrlsTooMany");
    case "TOTP_KEY_INVALID":
      return t("backendErrors.totpKeyInvalid");
    case "TOTP_LABEL_TOO_LONG":
      return t("backendErrors.totpLabelTooLong");
    case "TOTP_LIMIT_REACHED":
      return t("backendErrors.totpLimitReached");
    case "TOTP_ENTRY_NOT_FOUND":
      return t("backendErrors.totpEntryNotFound");
    case "DNS_BLOCKLIST_INVALID":
      return t("backendErrors.dnsBlocklistInvalid");
    case "WEBRTC_MODE_INVALID":
      return t("backendErrors.webrtcModeInvalid");
    case "NOTE_ICON_INVALID":
      return t("backendErrors.noteIconInvalid");
    case "NOTE_COLOR_INVALID":
      return t("backendErrors.noteColorInvalid");
    case "TEMPLATE_NOT_FOUND":
      return t("backendErrors.templateNotFound");
    case "TEMPLATE_EXISTS":
      return t("backendErrors.templateExists");
    case "TEMPLATE_NAME_TOO_LONG":
      return t("backendErrors.templateNameTooLong");
    case "TEMPLATE_LIMIT_REACHED":
      return t("backendErrors.templateLimitReached");
    case "BULK_CREATE_COUNT_INVALID":
      return t("backendErrors.bulkCreateCountInvalid", {
        max: parsed.params?.max ?? "100",
      });
    case "BULK_CREATE_BUSY":
      return t("backendErrors.bulkCreateBusy");
    case "COOKIE_DB_LOCKED":
      return t("backendErrors.cookieDbLocked");
    case "COOKIE_DB_UNAVAILABLE":
      return t("backendErrors.cookieDbUnavailable");
    case "COOKIE_IMPORT_BROWSER_RUNNING":
      return t("backendErrors.cookieImportBrowserRunning");
    case "COOKIE_IMPORT_PROFILE_PROTECTED":
      return t("backendErrors.cookieImportProfileProtected");
    case "COOKIE_IMPORT_REMOTE_SESSION":
      return t("backendErrors.cookieImportRemoteSession");
    case "COOKIE_IMPORT_NO_COOKIES":
      return t("backendErrors.cookieImportNoCookies");
    case "SELF_HOSTED_REQUIRES_LOGOUT":
      return t("backendErrors.selfHostedRequiresLogout");
    case "SELF_HOSTED_TEAM_SEAT":
      return t("backendErrors.selfHostedTeamSeat");
    case "ACCOUNT_SYNC_SIGN_IN_REQUIRED":
      return t("backendErrors.accountSyncSignInRequired");
    case "ACCOUNT_SYNC_PLAN_REQUIRED":
      return t("backendErrors.accountSyncPlanRequired");
    case "ACCOUNT_SYNC_UNAVAILABLE":
      return t("backendErrors.accountSyncUnavailable");
    case "SYNC_SERVER_URL_INVALID":
      return t("backendErrors.syncServerUrlInvalid");
    case "SYNC_SERVER_UNREACHABLE":
      return t("backendErrors.syncServerUnreachable");
    case "SYNC_SERVER_STORAGE_UNREACHABLE":
      return t("backendErrors.syncServerStorageUnreachable", {
        endpoint: parsed.params?.endpoint ?? "",
      });
    case "SYNC_SERVER_NO_ACCOUNTS":
      return t("backendErrors.syncServerNoAccounts");
    case "SYNC_SERVER_ADDRESS_MISMATCH":
      return t("backendErrors.syncServerAddressMismatch", {
        address: parsed.params?.address ?? "",
      });
    case "REMOTE_NEEDS_DONUT_SYNC":
      return t("backendErrors.remoteNeedsDonutSync");
    case "PROXY_NOT_FOUND":
      return t("backendErrors.proxyNotFound");
    case "GROUP_NOT_FOUND":
      return t("backendErrors.groupNotFound");
    case "GROUP_ALREADY_EXISTS":
      return t("backendErrors.groupAlreadyExists");
    case "DONUT_CLOUD_DISABLED":
      return t("backendErrors.donutCloudDisabled");
    case "INVALID_SERVER_URL":
      return t("backendErrors.invalidServerUrl");
    case "ENTERPRISE_SERVER_URL_REQUIRED":
      return t("backendErrors.enterpriseServerUrlRequired");
    case "SETTINGS_SAVE_FAILED":
      return t("backendErrors.settingsSaveFailed");
    case "ENTERPRISE_NOT_CONFIGURED":
      return t("backendErrors.enterpriseNotConfigured");
    case "ENTERPRISE_TOTP_REQUIRED":
      return t("backendErrors.enterpriseTotpRequired");
    case "ENTERPRISE_INVALID_TOTP":
      return t("backendErrors.enterpriseInvalidTotp");
    case "ENTERPRISE_INVALID_CREDENTIALS":
      return t("backendErrors.enterpriseInvalidCredentials");
    case "ENTERPRISE_ACCOUNT_DISABLED":
      return t("backendErrors.enterpriseAccountDisabled");
    case "ENTERPRISE_RATE_LIMITED":
      return t("backendErrors.enterpriseRateLimited");
    case "ENTERPRISE_SERVER_UNREACHABLE":
      return t("backendErrors.enterpriseServerUnreachable");
    case "ENTERPRISE_SERVER_ERROR":
      return t("backendErrors.enterpriseServerError");
    case "ENTERPRISE_SIGNED_OUT":
      return t("backendErrors.enterpriseSignedOut");
    case "ENTERPRISE_SYNC_FORBIDDEN":
      return t("backendErrors.enterpriseSyncForbidden");
    case "NAME_CANNOT_BE_EMPTY":
      return t("backendErrors.nameCannotBeEmpty");
    case "WAYFERN_VERSION_NOT_AVAILABLE":
      return t("backendErrors.wayfernVersionNotAvailable", {
        requested: parsed.params?.requested ?? "",
        current: parsed.params?.current ?? "",
      });
    case "VPN_NOT_FOUND":
      return t("backendErrors.vpnNotFound");
    case "EXTENSION_NOT_FOUND":
      return t("backendErrors.extensionNotFound");
    case "EXTENSION_GROUP_NOT_FOUND":
      return t("backendErrors.extensionGroupNotFound");
    case "EXTENSION_UNSUPPORTED_FILE_TYPE":
      return t("backendErrors.extensionUnsupportedFileType");
    case "EXTENSION_DIR_NOT_FOUND":
      return t("backendErrors.extensionDirNotFound");
    case "EXTENSION_NOT_A_DIRECTORY":
      return t("backendErrors.extensionNotADirectory");
    case "EXTENSION_PATH_INVALID":
      return t("backendErrors.extensionPathInvalid");
    case "EXTENSION_MANIFEST_MISSING":
      return t("backendErrors.extensionManifestMissing");
    case "EXTENSION_MANIFEST_INVALID":
      return t("backendErrors.extensionManifestInvalid");
    case "EXTENSION_DIR_TOO_LARGE":
      return t("backendErrors.extensionDirTooLarge");
    case "EXTENSION_PATH_HAS_COMMA":
      return t("backendErrors.extensionPathHasComma");
    case "EXTENSION_LINK_REQUIRES_DIRECTORY":
      return t("backendErrors.extensionLinkRequiresDirectory");
    case "EXTENSION_LINKED_CANNOT_SYNC":
      return t("backendErrors.extensionLinkedCannotSync");
    case "EXTENSION_URL_INVALID":
      return t("backendErrors.extensionUrlInvalid");
    case "EXTENSION_DOWNLOAD_FAILED":
      return t("backendErrors.extensionDownloadFailed");
    case "EXTENSION_NOT_AN_EXTENSION":
      return t("backendErrors.extensionNotAnExtension");
    case "EXTENSION_TOO_LARGE":
      return t("backendErrors.extensionTooLarge");
    case "CANNOT_MODIFY_CLOUD_MANAGED_PROXY":
      return t("backendErrors.cannotModifyCloudManagedProxy");
    case "SYNC_LOCKED_BY_PROFILE":
      return t("backendErrors.syncLockedByProfile");
    case "SYNC_NOT_CONFIGURED":
      return t("backendErrors.syncNotConfigured");
    case "FINGERPRINT_REQUIRES_PRO":
      return t("backendErrors.fingerprintRequiresPro");
    case "WAYFERN_LAUNCH_ARGS_REQUIRES_PRO":
      return t("backendErrors.wayfernLaunchArgsRequiresPro");
    case "WAYFERN_LAUNCH_ARG_INVALID":
      return t("backendErrors.wayfernLaunchArgInvalid");
    case "WAYFERN_LAUNCH_ARG_RESERVED":
      return t("backendErrors.wayfernLaunchArgReserved", {
        argument: parsed.params?.argument ?? "",
      });
    case "WAYFERN_LAUNCH_ARG_NOT_ALLOWED":
      return t("backendErrors.wayfernLaunchArgNotAllowed", {
        argument: parsed.params?.argument ?? "",
      });
    case "WAYFERN_LAUNCH_ARG_VALUE_INVALID":
      return t("backendErrors.wayfernLaunchArgValueInvalid", {
        argument: parsed.params?.argument ?? "",
      });
    case "WAYFERN_LAUNCH_ARGS_LIMIT":
      return t("backendErrors.wayfernLaunchArgsLimit", {
        count: parsed.params?.count ?? "",
        length: parsed.params?.length ?? "",
      });
    case "PROXY_NOT_WORKING":
      return t("backendErrors.proxyNotWorking");
    case "PROXY_PAYMENT_REQUIRED":
      return t("backendErrors.proxyPaymentRequired");
    case "PROXY_TLS_HANDSHAKE_FAILED":
      return t("backendErrors.proxyTlsHandshakeFailed", {
        proxy: parsed.params?.proxy ?? "",
      });
    case "VPN_NOT_WORKING":
      return t("backendErrors.vpnNotWorking");
    case "CAMOUFOX_IMPORT_DEPRECATED":
      return t("backendErrors.camoufoxImportDeprecated");
    case "PROXY_SIDECAR_VERSION_MISMATCH":
      return t("backendErrors.proxySidecarVersionMismatch");
    case "PROXY_SIDECAR_NOT_RESPONDING":
      return t("backendErrors.proxySidecarNotResponding", {
        seconds: parsed.params?.seconds ?? "",
      });
    case "WAYFERN_NOT_RESPONDING":
      return t("backendErrors.wayfernNotResponding", {
        seconds: parsed.params?.seconds ?? "",
      });
    case "UPDATE_CHECKSUMS_UNAVAILABLE":
      return t("backendErrors.updateChecksumsUnavailable", {
        version: parsed.params?.version ?? "",
      });
    case "UPDATE_CHECKSUM_MISMATCH":
      return t("backendErrors.updateChecksumMismatch", {
        file: parsed.params?.file ?? "",
      });
    case "BROWSER_CHECKSUM_UNAVAILABLE":
      return t("backendErrors.browserChecksumUnavailable", {
        browser: parsed.params?.browser ?? "",
        version: parsed.params?.version ?? "",
      });
    case "PROFILE_ROUTE_REQUIRED":
      return t("backendErrors.profileRouteRequired");
    case "PROFILE_ROUTE_UNAVAILABLE":
      return t("backendErrors.profileRouteUnavailable");
    case "SYSTEM_PROXY_UNREACHABLE":
      return t("backendErrors.systemProxyUnreachable", {
        proxy: parsed.params?.proxy ?? "",
      });
    case "BROWSER_CHECKSUM_MISMATCH":
      return t("backendErrors.browserChecksumMismatch", {
        browser: parsed.params?.browser ?? "",
        version: parsed.params?.version ?? "",
      });
    case "ENGINE_UNKNOWN":
      return t("backendErrors.engineUnknown", {
        engine: parsed.params?.engine ?? "",
      });
    case "ENGINE_ACTION_UNSUPPORTED":
      return t("backendErrors.engineActionUnsupported", {
        engine: parsed.params?.engine ?? "",
      });
    case "ENGINE_PLATFORM_UNSUPPORTED":
      return t("backendErrors.enginePlatformUnsupported", {
        engine: parsed.params?.engine ?? "",
        platform: parsed.params?.platform ?? "",
      });
    case "ENGINE_VERSION_INVALID":
      return t("backendErrors.engineVersionInvalid", {
        version: parsed.params?.version ?? "",
      });
    case "ENGINE_VERSION_NOT_INSTALLED":
      return t("backendErrors.engineVersionNotInstalled", {
        engine: parsed.params?.engine ?? "",
        version: parsed.params?.version ?? "",
      });
    case "ENGINE_VERSION_IN_USE":
      return t("backendErrors.engineVersionInUse", {
        version: parsed.params?.version ?? "",
        profiles: parsed.params?.profiles ?? "0",
      });
    case "CHROMIUM_SNAPSHOT_UNAVAILABLE":
      return t("backendErrors.chromiumSnapshotUnavailable", {
        detail: parsed.params?.detail ?? "",
      });
    case "CHROMIUM_LOCAL_INVALID":
      return t("backendErrors.chromiumLocalInvalid", {
        detail: parsed.params?.detail ?? "",
      });
    case "CHROMIUM_LOCAL_NOT_CHROMIUM":
      return t("backendErrors.chromiumLocalNotChromium", {
        product: parsed.params?.product ?? "",
      });
    case "CHROMIUM_LAUNCH_FAILED":
      return t("backendErrors.chromiumLaunchFailed", {
        detail: parsed.params?.detail ?? "",
      });
    case "SESSION_TEST_INVALID":
      return t("backendErrors.sessionTestInvalid", {
        field: parsed.params?.field ?? "",
        reason: sessionTestReason(t, parsed.params?.reason ?? ""),
      });
    case "SESSION_TEST_NOT_FOUND":
      return t("backendErrors.sessionTestNotFound", {
        kind: sessionTestKind(t, parsed.params?.kind ?? ""),
      });
    case "SESSION_TEST_STORAGE_FAILED":
      return t("backendErrors.sessionTestStorageFailed", {
        detail: parsed.params?.detail ?? "",
      });
    case "SESSION_TEST_BROWSER_FAILED":
      return t("backendErrors.sessionTestBrowserFailed", {
        detail: parsed.params?.detail ?? "",
      });
    case "SESSION_TEST_SERVER_FAILED":
      return t("backendErrors.sessionTestServerFailed", {
        detail: parsed.params?.detail ?? "",
      });
    case "SESSION_TEST_EXPORT_FAILED":
      return t("backendErrors.sessionTestExportFailed", {
        detail: parsed.params?.detail ?? "",
      });
    case "SESSION_TEST_BUSY":
      return t("backendErrors.sessionTestBusy");
    case "SESSION_TEST_PROFILE_RUNNING":
      return t("backendErrors.sessionTestProfileRunning");
    case "SESSION_TEST_ENGINE_UNSUPPORTED":
      return t("backendErrors.sessionTestEngineUnsupported");
    case "SESSION_TEST_SCRATCH_UNAVAILABLE":
      return t("backendErrors.sessionTestScratchUnavailable");
    case "SESSION_TEST_TIME_LIMIT":
      return t("backendErrors.sessionTestTimeLimit", {
        seconds: parsed.params?.seconds ?? "",
      });
    case "SESSION_TEST_INTERRUPTED":
      return t("backendErrors.sessionTestInterrupted");
    case "UPDATE_PROFILES_RUNNING":
      return t("backendErrors.updateProfilesRunning");
    case "UPDATE_PREPARATION_FAILED":
      return t("backendErrors.updatePreparationFailed");
    case "PORTABLE_UPDATE_FAILED":
      return t("backendErrors.portableUpdateFailed");
    case "PROFILE_NAME_EXISTS":
      return t("backendErrors.profileNameExists", {
        name: parsed.params?.name ?? "",
      });
    case "IMPORT_SOURCE_NOT_FOUND":
      return t("backendErrors.importSourceNotFound");
    case "IMPORT_SOURCE_NOT_CHROMIUM":
      return parsed.params?.family
        ? t("backendErrors.importSourceNotChromiumNamed", {
            family: parsed.params.family,
          })
        : t("backendErrors.importSourceNotChromium");
    case "IMPORT_SOURCE_BROWSER_RUNNING":
      return t("backendErrors.importSourceBrowserRunning", {
        browser: parsed.params?.browser ?? "",
      });
    case "IMPORT_NO_ITEMS":
      return t("backendErrors.importNoItems");
    case "BROWSER_DOWNLOAD_FAILED":
      return t("backendErrors.browserDownloadFailed");
    case "BROWSER_NOT_DOWNLOADED":
      return t("backendErrors.browserNotDownloaded", {
        browser: parsed.params?.browser ?? "",
      });
    case "ARCHIVE_EXTRACTION_FAILED":
      return t("backendErrors.archiveExtractionFailed", {
        detail: parsed.params?.detail ?? "",
      });
    case "UNSUPPORTED_ARCHIVE_FORMAT":
      return t("backendErrors.unsupportedArchiveFormat");
    case "PROXY_AND_VPN_MUTUALLY_EXCLUSIVE":
      return t("backendErrors.proxyAndVpnMutuallyExclusive");
    case "FINGERPRINT_MATCH_FAILED":
      return t("backendErrors.fingerprintMatchFailed");
    case "INVALID_DNS_RULES_JSON":
      return t("backendErrors.invalidDnsRulesJson");
    case "UNSUPPORTED_DNS_RULES_FORMAT":
      return t("backendErrors.unsupportedDnsRulesFormat", {
        format: parsed.params?.format ?? "",
      });
    case "DNS_RULES_SAVE_FAILED":
      return t("backendErrors.dnsRulesSaveFailed");
    case "DNS_RULES_EXPORT_FAILED":
      return t("backendErrors.dnsRulesExportFailed");
    case "WAYFERN_TERMS_REQUIRED":
      return t("backendErrors.wayfernTermsRequired");
    case "API_PORT_UNAVAILABLE":
      return t("backendErrors.apiPortUnavailable");
    case "MCP_REMOTE_REQUIRES_SIGN_IN":
      return t("backendErrors.mcpRemoteRequiresSignIn");
    case "MCP_REMOTE_UNAUTHORIZED":
      return t("backendErrors.mcpRemoteUnauthorized");
    case "MCP_REMOTE_SLOT_TAKEN":
      return t("backendErrors.mcpRemoteSlotTaken");
    case "MCP_REMOTE_NOT_ENTITLED":
      return t("backendErrors.mcpRemoteNotEntitled");
    case "MCP_REMOTE_UNREACHABLE":
      return t("backendErrors.mcpRemoteUnreachable");
    case "MCP_REMOTE_KEY_MISSING":
      return t("backendErrors.mcpRemoteKeyMissing");
    case "MCP_REMOTE_KEY_LIMIT":
      return t("backendErrors.mcpRemoteKeyLimit");
    case "MCP_REMOTE_KEY_UNAVAILABLE":
      return t("backendErrors.mcpRemoteKeyUnavailable");
    case "LOCAL_STORAGE_EPHEMERAL":
      return t("backendErrors.localStorageEphemeral");
    case "LOCAL_STORAGE_PROFILE_PROTECTED":
      return t("backendErrors.localStorageProfileProtected");
    case "LOCAL_STORAGE_UNREADABLE":
      return t("backendErrors.localStorageUnreadable");
    case "LOCAL_STORAGE_UNWRITABLE":
      return t("backendErrors.localStorageUnwritable");
    case "LOCAL_STORAGE_ORIGIN_INVALID":
      return t("backendErrors.localStorageOriginInvalid", {
        origin: parsed.params?.origin ?? "",
      });
    case "LOCAL_STORAGE_ORIGIN_TOO_LARGE":
      return t("backendErrors.localStorageOriginTooLarge", {
        origin: parsed.params?.origin ?? "",
      });
    case "LOCAL_STORAGE_TOO_MANY_ORIGINS":
      return t("backendErrors.localStorageTooManyOrigins");
    case "LOCAL_STORAGE_IMPORT_TOO_LARGE":
      return t("backendErrors.localStorageImportTooLarge");
    case "STORAGE_STATE_INVALID":
      return t("backendErrors.storageStateInvalid");
    case "LOCAL_STORAGE_BROWSER_RUNNING":
      return t("backendErrors.localStorageBrowserRunning");
    case "LOCAL_STORAGE_REMOTE_SESSION":
      return t("backendErrors.localStorageRemoteSession");
    case "SCHEDULED_AUTOMATION_NOT_ENTITLED":
      return t("backendErrors.scheduledAutomationNotEntitled");
    case "AGENT_SCHEDULE_INVALID":
      return t("backendErrors.agentScheduleInvalid");
    case "AGENT_SCHEDULE_NOT_FOUND":
      return t("backendErrors.agentScheduleNotFound");
    case "TEAM_ROLE_READ_ONLY":
      return t("backendErrors.teamRoleReadOnly");
    case "TEAM_ACTIVITY_FORBIDDEN":
      return t("backendErrors.teamActivityForbidden");
    case "TEAM_ACTIVITY_NOT_ENTITLED":
      return t("backendErrors.teamActivityNotEntitled");
    case "TEAM_ACTIVITY_INVALID":
      return t("backendErrors.teamActivityInvalid");
    case "TEAM_ACTIVITY_EXPORT_FAILED":
      return t("backendErrors.teamActivityExportFailed");
    case "TEAM_ACCESS_FORBIDDEN":
      return t("backendErrors.teamAccessForbidden");
    case "TEAM_ACCESS_INVALID":
      return t("backendErrors.teamAccessInvalid");
    case "TEAM_MEMBER_NOT_FOUND":
      return t("backendErrors.teamMemberNotFound");
    case "TEAM_GROUP_ACCESS_DENIED":
      return t("backendErrors.teamGroupAccessDenied");
    case "TEAM_ACCESS_NOT_ENTITLED":
      return t("backendErrors.teamAccessNotEntitled");
    case "REPLAY_RECIPE_NOT_FOUND":
      return t("backendErrors.replayRecipeNotFound");
    case "INDEXED_DB_UNAVAILABLE":
      return t("backendErrors.indexedDbUnavailable");
    case "INDEXED_DB_TOO_LARGE":
      return t("backendErrors.indexedDbTooLarge");
    case "SNAPSHOT_INVALID":
      return t("backendErrors.snapshotInvalid");
    case "SNAPSHOT_NOTHING_TO_KEEP":
      return t("backendErrors.snapshotNothingToKeep");
    case "SNAPSHOT_NOT_FOUND":
      return t("backendErrors.snapshotNotFound");
    case "RESTORE_POINTS_UNSUPPORTED":
      return t("backendErrors.restorePointsUnsupported");
    case "RESTORE_POINT_FAILED":
      return t("backendErrors.restorePointFailed", {
        detail: parsed.params?.detail ?? "",
      });
    case "RESTORE_POINTS_NEED_SYNC":
      return t("backendErrors.restorePointsNeedSync");
    case "MCP_TOOLSET_UNKNOWN":
      return t("backendErrors.mcpToolsetUnknown");
    case "MCP_AGENT_UNKNOWN":
      return t("backendErrors.mcpAgentUnknown");
    case "MCP_AGENT_INSTALL_FAILED":
      return t("backendErrors.mcpAgentInstallFailed", {
        detail: parsed.params?.detail ?? "",
      });
    case "MCP_AGENT_REMOVE_FAILED":
      return t("backendErrors.mcpAgentRemoveFailed", {
        detail: parsed.params?.detail ?? "",
      });
    // Any Xray share link (VLESS, VMess, Trojan, Hysteria2); the code keeps its
    // old name because REST clients match on it. Most rejections mean "your
    // server is a kind we do not support", not "you mistyped". Name the
    // unsupported part instead of implying a typo.
    case "VLESS_CONFIG_INVALID": {
      const reason = parsed.params?.reason;
      const known = [
        "security",
        "flow",
        "transport",
        "encryption",
        "headerType",
        "fingerprint",
        "sni",
        "publicKey",
        "obfs",
        "scheme",
        "parameter",
        "malformed",
      ];
      if (reason && known.includes(reason)) {
        return t(`backendErrors.vlessUnsupported.${reason}`);
      }
      return t("backendErrors.vlessConfigInvalid");
    }
    case "XRAY_UNAVAILABLE":
      return t("backendErrors.xrayUnavailable");
    case "XRAY_UNSUPPORTED_OS":
      return t("backendErrors.xrayUnsupportedOs");
    case "XRAY_START_FAILED":
      return t("backendErrors.xrayStartFailed");
    case "CLEAR_ON_CLOSE_UNAVAILABLE":
      return t("backendErrors.clearOnCloseUnavailable");
    case "DOWNLOAD_FOLDER_INVALID":
      return t("backendErrors.downloadFolderInvalid");
    case "CLOUD_NOT_SIGNED_IN":
      return t("backendErrors.cloudNotSignedIn");
    case "CLOUD_UNREACHABLE":
      return t("backendErrors.cloudUnreachable");
    case "CLOUD_REQUEST_FAILED":
      return t("backendErrors.cloudRequestFailed");
    case "CLOUD_BROWSER_UPDATING":
      return t("backendErrors.cloudBrowserUpdating");
    case "REMOTE_RATE_LIMITED":
      return t("backendErrors.remoteRateLimited");
    case "REMOTE_NO_CAPACITY": {
      // Newer backends name the platform; older ones (and a bare 503 mapped by
      // status alone) do not, so fall back to the platform-free line.
      const platform = parsed.params?.platform;
      return platform
        ? t("backendErrors.remoteNoCapacityPlatform", {
            platform: remoteOsLabel(platform),
          })
        : t("backendErrors.remoteNoCapacity");
    }
    case "REMOTE_NOT_CONFIGURED":
      return t("backendErrors.remoteNotConfigured");
    case "REMOTE_LAUNCH_REFUSED": {
      // The server's own words, when it gave any. Kept as a diagnostic; the
      // generic line stands alone when it did not.
      const detail = parsed.params?.detail?.trim();
      return detail
        ? t("backendErrors.remoteLaunchRefusedDetail", { detail })
        : t("backendErrors.remoteLaunchRefused");
    }
    case "REMOTE_FLEET_UNREACHABLE":
      return t("backendErrors.remoteFleetUnreachable");
    case "REMOTE_CONCURRENCY_LIMIT":
      return t("backendErrors.remoteConcurrencyLimit", {
        live: parsed.params?.live ?? "",
        limit: parsed.params?.limit ?? "",
      });
    case "REMOTE_SESSION_NOT_DRIVABLE":
      return t("backendErrors.remoteSessionNotDrivable");
    case "REMOTE_PLATFORM_UNSUPPORTED":
      return t("backendErrors.remotePlatformUnsupported", {
        platform: remoteOsLabel(parsed.params?.platform ?? ""),
      });
    case "REMOTE_PROFILE_NOT_SYNCED":
      return t("backendErrors.remoteProfileNotSynced");
    case "REMOTE_NOT_ENTITLED":
      return t("backendErrors.remoteNotEntitled");
    // Distinct from the above: the plan HAS remote hours, it just may not spend
    // them by hand (solo funds a nightly Cookie Bot only). Telling such a user
    // "your plan does not include remote execution" while their bot visibly
    // runs every night is the confusing case this code exists to avoid.
    case "REMOTE_INTERACTIVE_NOT_ENTITLED":
      return t("backendErrors.remoteInteractiveNotEntitled");
    case "REMOTE_REQUIRES_REMOTE_EXIT_NODE":
      return t("backendErrors.remoteRequiresRemoteExitNode");
    case "REMOTE_PROXY_KIND_UNSUPPORTED":
      return t("backendErrors.remoteProxyKindUnsupported", {
        kind: parsed.params?.kind ?? "",
      });
    case "REMOTE_SESSION_REFUSED":
      return t("backendErrors.remoteSessionRefused");
    case "REMOTE_SESSION_NOT_FOUND":
      return t("backendErrors.remoteSessionNotFound");
    case "REMOTE_SESSION_CONFLICT":
      return t("backendErrors.remoteSessionConflict");
    case "REMOTE_SYNC_IN_PROGRESS":
      return t("backendErrors.remoteSyncInProgress");
    case "REMOTE_HOURS_EXHAUSTED":
      return t("backendErrors.remoteHoursExhausted", {
        granted: parsed.params?.granted ?? "0",
        used: parsed.params?.used ?? "0",
      });
    case "REMOTE_REQUIRES_CLOUD_SYNC":
      return t("backendErrors.remoteRequiresCloudSync");
    case "REMOTE_ENCRYPTED_SYNC_UNSUPPORTED":
      return t("backendErrors.remoteEncryptedSyncUnsupported");
    case "SYNC_PASSWORD_BLOCKS_REMOTE_RUN":
      return t("backendErrors.syncPasswordBlocksRemoteRun");
    case "REMOTE_UNKNOWN_PLATFORM":
      return t("backendErrors.remoteUnknownPlatform");
    case "PROFILE_RUNNING_REMOTELY":
      return t("backendErrors.profileRunningRemotely");
    case "PROFILE_REMOTE_SYNC_PENDING":
      return t("backendErrors.profileRemoteSyncPending");
    case "PROFILE_DATA_NOT_DOWNLOADED":
      return t("backendErrors.profileDataNotDownloaded");
    case "PROFILE_LOCKED_BY_MEMBER":
      return t("backendErrors.profileLockedByMember", {
        email: parsed.params?.email ?? "",
      });
    case "PROFILE_LOCKED_ELSEWHERE":
      return t("backendErrors.profileLockedElsewhere");
    case "PROFILE_LEASE_HELD":
      return t("backendErrors.profileLeaseHeld", {
        device: parsed.params?.device ?? "",
        time: leaseExpiryTime(parsed.params?.expiresAt),
      });
    case "PROFILE_STILL_SYNCING":
      return t("backendErrors.profileStillSyncing");
    case "PROFILE_LOCK_UNAVAILABLE":
      return t("backendErrors.profileLockUnavailable");
    case "NOT_TEAM_MEMBER":
      return t("backendErrors.notTeamMember");
    case "COOKIE_BOT_NOT_ENTITLED":
      return t("backendErrors.cookieBotNotEntitled");
    case "COOKIE_BOT_NOT_ENROLLED":
      return t("backendErrors.cookieBotNotEnrolled");
    case "COOKIE_BOT_SCHEDULE_CONFLICT":
      return t("backendErrors.cookieBotScheduleConflict", {
        email: parsed.params?.email ?? "",
        time: parsed.params?.time ?? "",
      });
    case "COOKIE_BOT_RUN_IN_PROGRESS":
      return t("backendErrors.cookieBotRunInProgress");
    case "COOKIE_BOT_RUN_NOT_FOUND":
      return t("backendErrors.cookieBotRunNotFound");
    case "COOKIE_BOT_INVALID_SCHEDULE":
      return t("backendErrors.cookieBotInvalidSchedule");
    case "COOKIE_BOT_INVALID_TIMEZONE":
      return t("backendErrors.cookieBotInvalidTimezone", {
        timezone: parsed.params?.timezone ?? "",
      });
    case "COOKIE_BOT_INVALID_PERIOD":
      return t("backendErrors.cookieBotInvalidPeriod");
    case "COOKIE_BOT_SITE_LIMIT":
      // The server sends both bounds. Defaulting `min` to 1 was not the
      // problem — the message never mentioned a minimum at all, so a user who
      // submitted no sites was told about a maximum they had not reached.
      return t("backendErrors.cookieBotSiteLimit", {
        min: parsed.params?.min ?? "1",
        max: parsed.params?.max ?? "40",
      });
    case "COOKIE_BOT_REQUIRES_CLOUD_SYNC":
      return t("backendErrors.cookieBotRequiresCloudSync");
    case "COOKIE_BOT_ENCRYPTED_SYNC_UNSUPPORTED":
      return t("backendErrors.cookieBotEncryptedSyncUnsupported");
    case "COOKIE_BOT_UNKNOWN_PLATFORM":
      return t("backendErrors.cookieBotUnknownPlatform");
    case "COOKIE_BOT_UNSUPPORTED_PLATFORM":
      return t("backendErrors.cookieBotUnsupportedPlatform", {
        platform: parsed.params?.platform ?? "",
      });
    case "COOKIE_BOT_REQUIRES_EXIT_NODE":
    // One condition, two names: the desktop refuses it locally as
    // REQUIRES_EXIT_NODE and the server refuses it as REQUIRES_PROXY. Both
    // resolve to the one sentence a user can act on.
    case "COOKIE_BOT_REQUIRES_PROXY":
      return t("backendErrors.cookieBotRequiresExitNode");
    case "COOKIE_BOT_REQUIRES_REMOTE_EXIT_NODE":
      return t("backendErrors.cookieBotRequiresRemoteExitNode");
    case "COOKIE_BOT_EXIT_CHECK_FAILED":
      return t("backendErrors.cookieBotExitCheckFailed");
    case "COOKIE_BOT_PROXY_KIND_UNSUPPORTED":
      return t("backendErrors.cookieBotProxyKindUnsupported", {
        kind: parsed.params?.kind ?? "",
      });
    case "COOKIE_BOT_CUSTOM_DNS_UNSUPPORTED":
      return t("backendErrors.cookieBotCustomDnsUnsupported");
    case "COOKIE_BOT_TOUCH_FINGERPRINT_UNSUPPORTED":
      return t("backendErrors.cookieBotTouchFingerprintUnsupported");
    case "RECIPES_NOT_ENTITLED":
      return t("backendErrors.recipesNotEntitled");
    case "AGENT_RECIPE_INVALID":
      return t("backendErrors.agentRecipeInvalid");
    case "AGENT_RECIPE_NOT_FOUND":
      return t("backendErrors.agentRecipeNotFound");
    case "AGENT_TARGET_INVALID":
      return t("backendErrors.agentTargetInvalid");
    case "AGENT_TARGET_OFFLINE":
      return t("backendErrors.agentTargetOffline");
    case "AGENT_PLATFORM_INVALID":
      return t("backendErrors.agentPlatformInvalid");
    case "AGENT_RUN_LIMIT_REACHED":
      return t("backendErrors.agentRunLimitReached");
    case "AGENT_REQUEST_NOT_FOUND":
      return t("backendErrors.agentRequestNotFound");
    case "AGENT_REQUEST_CLOSED":
      return t("backendErrors.agentRequestClosed");
    case "AGENT_ANSWER_EMPTY":
      return t("backendErrors.agentAnswerEmpty");
    case "AGENT_NOTE_EMPTY":
      return t("backendErrors.agentNoteEmpty");
    case "AGENT_TEXT_TOO_LONG":
      return t("backendErrors.agentTextTooLong", {
        max: parsed.params?.max ?? "2000",
      });
    case "AGENT_SESSION_NOT_FOUND":
      return t("backendErrors.agentSessionNotFound");
    case "AGENT_NOT_ENTITLED":
    case "AGENT_NOT_ENABLED":
      return t("backendErrors.agentNotEntitled");
    case "DESKTOP_OFFLINE":
      return t("backendErrors.desktopOffline");
    case "DESKTOP_REFUSED":
      return t("backendErrors.desktopRefused");
    case "RUN_LOST":
      return t("backendErrors.runLost");
    case "NO_CREDITS":
      return t("backendErrors.noCredits");
    case "AGENT_PLAN_REQUIRED":
      return t("backendErrors.agentPlanRequired");
    case "TASK_BUDGET":
      return t("backendErrors.taskBudget");
    case "AGENT_UNSUPPORTED":
      return t("backendErrors.agentUnsupported");
    case "AGENT_BUSY":
      return t("backendErrors.agentBusy");
    case "AGENT_TOKEN_REQUIRED":
      return t("backendErrors.agentTokenRequired");
    case "AGENT_ENGINE_FAILED":
    case "AGENT_INVALID_PARAMS":
      return t("backendErrors.agentEngineFailed");
    case "AGENT_API_BASE_REFUSED":
      return t("backendErrors.agentUnsupported");
    case "AGENT_TASK_UNKNOWN":
    case "AGENT_TASK_ENDED":
      return t("backendErrors.agentTaskEnded");
    case "AGENT_ENGINE_RESTARTED":
      return t("backendErrors.agentEngineRestarted");
    case "AGENT_APPROVAL_UNKNOWN":
      return t("backendErrors.agentApprovalClosed");
    case "AGENT_BROWSER_UNREACHABLE":
      return t("backendErrors.agentBrowserUnreachable");
    case "AGENT_BROWSER_CLOSED":
      return t("backendErrors.agentBrowserClosed");
    case "AGENT_TASK_SILENT":
      return t("backendErrors.agentTaskSilent");
    case "AGENT_PROMPT_EMPTY":
      return t("backendErrors.agentPromptEmpty");
    case "AGENT_START_URL_INVALID":
      return t("backendErrors.agentStartUrlInvalid");
    case "AGENT_ROUTINE_INVALID":
      return t("backendErrors.agentRoutineInvalid");
    case "AGENT_ROUTINE_NOT_FOUND":
      return t("backendErrors.agentRoutineNotFound");
    case "AGENT_ROUTINE_LIMIT":
      return t("backendErrors.agentRoutineLimit");
    case "AGENT_SCHEDULE_TOO_OFTEN":
      return t("backendErrors.agentScheduleTooOften");
    case "AGENT_NO_PROFILES":
      return t("backendErrors.agentNoProfiles");
    case "AGENT_TOO_MANY_PROFILES":
      return t("backendErrors.agentTooManyProfiles", {
        max: parsed.params?.max ?? "500",
      });
    case "AGENT_TASK_NOT_FOUND":
      return t("backendErrors.agentTaskNotFound");
    case "AGENT_BATCH_NOT_FOUND":
      return t("backendErrors.agentBatchNotFound");
    case "AGENT_ACTION_INVALID":
      return t("backendErrors.agentActionInvalid");
    case "AGENT_CHAT_NOT_FOUND":
      return t("backendErrors.agentChatNotFound");
    case "AGENT_COLUMN_DUPLICATE":
      return t("backendErrors.agentColumnDuplicate");
    case "AGENT_EXPORT_FAILED":
      return t("backendErrors.agentExportFailed");
    case "AGENT_SETTINGS_NOT_SAVED":
      return t("backendErrors.agentSettingsNotSaved");
    case "AGENT_MEMORY_UNREADABLE":
      return t("backendErrors.agentMemoryUnreadable");
    case "AGENT_NOTE_NOT_FOUND":
      return t("backendErrors.agentNoteNotFound");
    case "AGENT_PLAYBOOK_INVALID":
      return t("backendErrors.agentPlaybookInvalid");
    case "AGENT_PLAYBOOK_READ_ONLY":
      return t("backendErrors.agentPlaybookReadOnly");
    case "AGENT_PLAYBOOK_NOT_FOUND":
      return t("backendErrors.agentPlaybookNotFound");
    case "AGENT_PLAYBOOK_LIMIT":
      return t("backendErrors.agentPlaybookLimit");
    case "AGENT_PLAYBOOK_SITE_INVALID":
      return t("backendErrors.agentPlaybookSiteInvalid");
    case "AGENT_SUBSCRIPTION_INVALID":
      return t("backendErrors.agentSubscriptionInvalid");
    case "AGENT_SUBSCRIPTION_URL_INVALID":
      return t("backendErrors.agentSubscriptionUrlInvalid");
    case "AGENT_SUBSCRIPTION_NOT_FOUND":
      return t("backendErrors.agentSubscriptionNotFound");
    case "AGENT_SUBSCRIPTION_LIMIT":
      return t("backendErrors.agentSubscriptionLimit");
    case "AGENT_INTEGRATIONS_NOT_ENTITLED":
      return t("backendErrors.agentIntegrationsNotEntitled");
    case "AGENT_FIELD_INVALID":
      return t("backendErrors.agentFieldInvalid");
    case "AGENT_HOOK_NOT_FOUND":
      return t("backendErrors.agentHookNotFound");
    case "AGENT_HOOK_BUSY":
      return t("backendErrors.agentHookBusy");
    case "AGENT_ROUTINE_DISABLED":
      return t("backendErrors.agentRoutineDisabled");
    case "AGENT_ACTION_CAP":
      return t("backendErrors.agentActionCap");
    case "FEEDBACK_MESSAGE_EMPTY":
      return t("backendErrors.feedbackMessageEmpty");
    case "FEEDBACK_MESSAGE_TOO_LONG":
      return t("backendErrors.feedbackMessageTooLong", {
        max: parsed.params?.max ?? "5000",
      });
    case "FEEDBACK_EMAIL_INVALID":
      return t("backendErrors.feedbackEmailInvalid");
    case "FEEDBACK_INVALID":
      return t("backendErrors.feedbackInvalid");
    case "FEEDBACK_RATE_LIMITED":
      return t("backendErrors.feedbackRateLimited");
    case "FEEDBACK_SEND_FAILED":
      return t("backendErrors.feedbackSendFailed");
    case "FEEDBACK_LOGS_UNREADABLE":
      return t("backendErrors.feedbackLogsUnreadable");
    // The launch gate's block. The dialog renders the mismatch detail from
    // `params` itself; this string is the fallback for anywhere that only has
    // room for one sentence.
    case "FINGERPRINT_EXIT_MISMATCH":
      return t("backendErrors.fingerprintExitMismatch");
    case "WAYFERN_FINGERPRINT_APPLY_FAILED":
      return t("backendErrors.wayfernFingerprintApplyFailed", {
        detail: parsed.params?.detail ?? "",
      });
    case "WAYFERN_FINGERPRINT_GENERATION_FAILED":
      return t("backendErrors.wayfernFingerprintGenerationFailed", {
        detail: parsed.params?.detail ?? "",
      });
    case "WAYFERN_GENERATION_LIMIT_REACHED":
      return t("backendErrors.wayfernGenerationLimitReached");
    case "WAYFERN_CROSS_OS_REQUIRES_PLAN":
      return t("backendErrors.wayfernCrossOsRequiresPlan", {
        detail: remoteOsLabel(parsed.params?.detail ?? ""),
      });
    case "WAYFERN_CROSS_OS_PRIMARY_DEVICE":
      return t("backendErrors.wayfernCrossOsPrimaryDevice", {
        detail: remoteOsLabel(parsed.params?.detail ?? ""),
      });
    case "WAYFERN_IDENTITY_REFUSED":
      return t("backendErrors.wayfernIdentityRefused", {
        detail: parsed.params?.detail ?? "",
      });
    case "WAYFERN_INSTANCE_LIMIT_REACHED":
      return t("backendErrors.wayfernInstanceLimitReached");
    case "WAYFERN_REINSTALLING":
      return t("backendErrors.wayfernReinstalling");
    case "TOO_MANY_BROWSERS_RUNNING":
      return t("backendErrors.tooManyBrowsersRunning");
    case "WAYFERN_PLAN_CHECK_UNAVAILABLE":
      return t("backendErrors.wayfernPlanCheckUnavailable");
    case "WAYFERN_CUSTOM_FINGERPRINT_REQUIRES_PLAN":
      return t("backendErrors.wayfernCustomFingerprintRequiresPlan");
    case "WAYFERN_GENERATION_UNAVAILABLE":
      return t("backendErrors.wayfernGenerationUnavailable");
    case "PROFILE_GENERATION_LIMIT_REACHED": {
      const seconds = Number.parseInt(
        parsed.params?.retryAfterSeconds ?? "",
        10,
      );
      return t("backendErrors.profileGenerationLimitReached", {
        minutes: Number.isFinite(seconds)
          ? Math.max(1, Math.ceil(seconds / 60))
          : 60,
      });
    }
    case "WAYFERN_BROWSER_BUSY":
      return t("backendErrors.wayfernBrowserBusy");
    case "WAYFERN_BROWSER_EXITED":
      return t("backendErrors.wayfernBrowserExited", {
        detail: parsed.params?.detail ?? "",
      });
    case "WAYFERN_SCREEN_NOT_OFFERED":
      return t("backendErrors.wayfernScreenNotOffered");
    case "WAYFERN_SCREEN_NOT_FOUND":
      return t("backendErrors.wayfernScreenNotFound");
    case "WAYFERN_SCREEN_OPTIONS_FAILED":
      return t("backendErrors.wayfernScreenOptionsFailed", {
        detail: parsed.params?.detail ?? "",
      });
    case "PROFILE_EXPORT_FAILED":
      return t("backendErrors.profileExportFailed", {
        detail: parsed.params?.detail ?? "",
      });
    case "PROFILE_EXPORT_TOO_LARGE":
      return t("backendErrors.profileExportTooLarge");
    case "PROFILE_IMPORT_FAILED":
      return t("backendErrors.profileImportFailed", {
        detail: parsed.params?.detail ?? "",
      });
    case "PROFILE_IMPORT_TOO_NEW":
      return t("backendErrors.profileImportTooNew");
    case "PROFILE_IMPORT_UNSAFE_ARCHIVE":
      return t("backendErrors.profileImportUnsafeArchive");
    case "RECORDING_ALREADY_RUNNING":
      return t("backendErrors.recordingAlreadyRunning");
    case "PROFILE_NOT_RUNNING":
      return t("backendErrors.profileNotRunning");
    case "NETWORK_CAPTURE_FAILED":
      return t("backendErrors.networkCaptureFailed", {
        detail: parsed.params?.detail ?? "",
      });
    case "NETWORK_CAPTURE_NOT_RUNNING":
      return t("backendErrors.networkCaptureNotRunning");
    case "BROWSER_UPDATE_REQUIRED":
      return t("backendErrors.browserUpdateRequired");
    case "RECORDING_FAILED":
      return t("backendErrors.recordingFailed", {
        detail: parsed.params?.detail ?? "",
      });
    case "LAUNCH_CANCELLED":
      return t("backendErrors.launchCancelled");
    case "EXTENSION_UPDATE_CHECK_FAILED":
      return t("backendErrors.extensionUpdateCheckFailed");
    case "EXTENSION_NOT_FROM_STORE":
      return t("backendErrors.extensionNotFromStore");
    case "EXTENSION_UPDATE_NEEDS_CONSENT":
      return t("backendErrors.extensionUpdateNeedsConsent", {
        permissions: parsed.params?.permissions ?? "",
      });
    case "PREVIEWS_NOT_ENTITLED":
      return t("backendErrors.previewsNotEntitled");
    case "BOOKMARKS_FILE_INVALID":
      return t("backendErrors.bookmarksFileInvalid");
    case "LAUNCH_CONSENT_EXPIRED":
      return t("backendErrors.launchConsentExpired");
    case "VPN_WORKER_START_FAILED":
      return t("backendErrors.vpnWorkerStartFailed", {
        detail: parsed.params?.detail ?? "",
      });
    case "EXIT_PROBE_FAILED":
      return t("backendErrors.exitProbeFailed");
    case "CAMOUFOX_REMOVED":
      return t("backendErrors.camoufoxRemoved");
    case "NO_E2E_PASSWORD_SET":
      return t("backendErrors.noE2ePasswordSet");
    case "TRASH_ENTRY_NOT_FOUND":
      return t("backendErrors.trashEntryNotFound");
    case "TRASH_RESTORE_CONFLICT":
      return t("backendErrors.trashRestoreConflict");
    case "ENTITY_IN_USE":
      return t("backendErrors.entityInUse", {
        count: Number(parsed.params?.count ?? 0),
      });
    case "VPN_KEY_UNREADABLE":
      return t("backendErrors.vpnKeyUnreadable");
    case "SYNC_SESSION_NOT_FOUND":
      return t("backendErrors.syncSessionNotFound");
    case "SYNC_FOLLOWER_NOT_FOUND":
      return t("backendErrors.syncFollowerNotFound");
    case "SYNC_SESSION_UNAVAILABLE":
      return t("backendErrors.syncSessionUnavailable");
    case "SYNC_DISPLAY_UNAVAILABLE":
      return t("backendErrors.syncDisplayUnavailable");
    case "SYNC_DISPLAY_TOO_SMALL":
      return t("backendErrors.syncDisplayTooSmall", {
        windows: Number(parsed.params?.count ?? 0),
      });
    case "SYNC_ARRANGE_FAILED":
      return t("backendErrors.syncArrangeFailed");
    case "SYNC_CANCELLED":
      return t("backendErrors.syncCancelled");
    case "SYNC_SERVER_ERROR":
      return t("backendErrors.syncServerError", {
        status: parsed.params?.status ?? "",
      });
    case "SYNC_STORAGE_REJECTED":
      return t("backendErrors.syncStorageRejected", {
        status: parsed.params?.status ?? "",
      });
    case "SYNC_TRANSFER_INCOMPLETE":
      return t("backendErrors.syncTransferIncomplete");
    case "SYNC_AUTH_FAILED":
      return t("backendErrors.syncAuthFailed");
    case "SYNC_FORBIDDEN":
      return t("backendErrors.syncForbidden");
    case "SYNC_PROFILE_LIMIT_REACHED":
      return t("backendErrors.syncProfileLimitReached");
    case "SYNC_TOO_LARGE":
      return t("backendErrors.syncTooLarge");
    case "SYNC_RATE_LIMITED":
      return t("backendErrors.syncRateLimited");
    case "SYNC_SERVER_REJECTED":
      return t("backendErrors.syncServerRejected", {
        status: parsed.params?.status ?? "",
      });
    case "SYNC_LOCAL_FILES_FAILED":
      return t("backendErrors.syncLocalFilesFailed");
    case "SYNC_DATA_INVALID":
      return t("backendErrors.syncDataInvalid");
    case "SYNC_DECRYPT_FAILED":
      return t("backendErrors.syncDecryptFailed");
    case "SYNC_CROSS_OS_PROFILE":
      return t("backendErrors.syncCrossOsProfile");
    case "SYNC_EPHEMERAL_PROFILE":
      return t("backendErrors.syncEphemeralProfile");
    case "SYNC_TOMBSTONE_NOT_CLEARED":
      return t("backendErrors.syncTombstoneNotCleared");
    case "SYNC_NOT_ENABLED":
      return t("backendErrors.syncNotEnabled");
    case "PROXY_UPSTREAM_UNREACHABLE":
      return t("backendErrors.proxyUpstreamUnreachable");
    case "PROXY_UPSTREAM_TIMEOUT":
      return t("backendErrors.proxyUpstreamTimeout");
    case "PROXY_AUTH_FAILED":
      return t("backendErrors.proxyAuthFailed");
    case "VPN_UNREACHABLE":
      return t("backendErrors.vpnUnreachable");
    case "INTERNAL_ERROR":
      return t("backendErrors.internal", {
        detail: parsed.params?.detail ?? "",
      });
    default:
      // The payload parsed as a structured error but carries a code this build
      // does not know: the server can add codes faster than the desktop ships.
      // Returning the raw message here would render the literal JSON to the
      // user, so show a translated line that still names the code for support.
      return t("backendErrors.unknownCode", { code: String(parsed.code) });
  }
}

export function formatLockoutDuration(t: TFunction, seconds: number): string {
  if (seconds < 60)
    return t("backendErrors.lockedOutDuration.seconds", { seconds });
  const minutes = Math.ceil(seconds / 60);
  if (minutes < 60)
    return t("backendErrors.lockedOutDuration.minutes", { minutes });
  const hours = Math.ceil(minutes / 60);
  return t("backendErrors.lockedOutDuration.hours", { hours });
}

/**
 * Extract the lockout countdown in seconds from a backend error, or null.
 */
export function extractLockoutSeconds(err: unknown): number | null {
  const parsed = parseBackendError(err);
  if (parsed?.code !== "LOCKED_OUT") return null;
  const secs = Number.parseInt(parsed.params?.seconds ?? "0", 10);
  return Number.isFinite(secs) && secs > 0 ? secs : null;
}

/**
 * True if the error is a known structured backend error code.
 */
export function isBackendErrorCode(
  err: unknown,
  code: BackendErrorCode,
): boolean {
  return parseBackendError(err)?.code === code;
}
