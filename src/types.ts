import type { CookieBotSchedule } from "@/lib/cookie-bot";
import type { RemoteSessionState } from "@/lib/remote-sessions";

export interface ProxySettings {
  proxy_type: string;
  host: string;
  port: number;
  username?: string;
  password?: string;
  vless_uri?: string;
}

export interface BrowserProfile {
  id: string; // UUID of the profile
  name: string;
  browser: string;
  version: string;
  proxy_id?: string; // Reference to stored proxy
  vpn_id?: string; // Reference to stored VPN config
  launch_hook?: string;
  process_id?: number;
  last_launch?: number;
  release_type: string;
  wayfern_config?: WayfernConfig; // Wayfern configuration
  group_id?: string; // Reference to profile group
  tags?: string[];
  /** Markdown subset: bold, italic, links, line breaks, bullet lists. */
  note?: string;
  /** One of `NOTE_ICONS` in `lib/note-format.ts`. */
  note_icon?: string | null;
  /** One of `NOTE_COLORS` in `lib/note-format.ts`. */
  note_color?: string | null;
  window_color?: string; // Per-profile window frame color "#RRGGBB"; auto-derived from the id when unset
  sync_mode?: SyncMode;
  encryption_salt?: string;
  last_sync?: number; // Timestamp of last successful sync (epoch seconds)
  host_os?: string; // OS where profile was created ("macos", "windows", "linux")
  ephemeral?: boolean;
  temporary?: boolean; // Created for one automation run; deleted when its browser stops
  clear_on_close?: boolean;
  /** Downloads save without asking, in `folder` or Donut's own folder. */
  save_downloads?: { folder?: string } | null;
  extension_group_id?: string;
  proxy_bypass_rules?: string[];
  created_by_id?: string;
  created_by_email?: string;
  /** Profile creation timestamp (epoch seconds, UTC). Undefined for legacy
   * profiles created before this field existed. */
  created_at?: number;
  dns_blocklist?: string;
  dns_server?: string | null;
  status_id?: string | null;
  start_urls?: string[];
  password_protected?: boolean;
}

export interface Extension {
  id: string;
  name: string;
  manifest_name?: string | null;
  file_name: string;
  file_type: string;
  browser_compatibility: string[];
  created_at: number;
  updated_at: number;
  sync_enabled?: boolean;
  last_sync?: number;
  version?: string;
  description?: string;
  author?: string;
  homepage_url?: string;
  /** How the payload was imported: a `.crx`/`.zip` archive, or a folder. */
  source_kind: "archive" | "unpacked";
  /** Absolute folder the extension is loaded from in place. Set means nothing
   * was copied into Donut, so the extension is machine-local and never syncs. */
  linked_path?: string;
  /** Chrome Web Store id, when it came from the store; it can update then. */
  web_store_id?: string | null;
}

export interface ExtensionGroup {
  id: string;
  name: string;
  extension_ids: string[];
  created_at: number;
  updated_at: number;
  sync_enabled?: boolean;
  last_sync?: number;
}

export type SyncMode = "Disabled" | "Regular" | "Encrypted";

export type SyncStatus = "Disabled" | "Syncing" | "Synced" | "Error";

export interface SyncSettings {
  sync_server_url?: string;
  sync_token?: string;
  source?: SyncSourceKind | null;
}

/** Where a device syncs: Donut cloud, the account's own server, or a server with a shared token. */
export type SyncSourceKind = "cloud" | "account" | "self_hosted";

/** Result of `get_sync_source`: the stored servers and the source in use. */
export interface SyncSourceState {
  active: SyncSourceKind | null;
  account_server: string | null;
  self_hosted_server: string | null;
}

/**
 * Result of `check_sync_server_connection`. Files upload straight to the
 * storage host named in the presigned URL rather than through the sync server,
 * so a healthy server is not evidence that sync works: `storage_reachable`
 * false means every transfer will fail at connect.
 *
 * `null` means "not known", which is not the same as false — a server that
 * predates `/readyz`, or a cloud deployment that withholds its storage host,
 * discloses nothing to probe.
 */
export interface SyncServerCheck {
  server_reachable: boolean;
  storage_ready: boolean | null;
  storage_endpoint: string | null;
  storage_reachable: boolean | null;
  storage_error: string | null;
  /** The address Donut accounts sign in to the server with, when allowed. */
  account_url?: string | null;
}

/**
 * Capability and limit set the backend resolves from the plan. Features are
 * gated on these flags instead of a single "is paid?" check, so a plan is just
 * data. Resolve via `getEntitlements()`: the desktop populates it, but it stays
 * optional for older state.
 */
export interface Entitlements {
  active: boolean;
  browserAutomation: boolean;
  crossOsFingerprints: boolean;
  cloudBackup: boolean;
  teamCollaboration: boolean;
  /** Overnight profile warming on a leased remote host. */
  cookieBot: boolean;
  /**
   * May open a HANDS-ON remote session. Not implied by `cookieBot` or by a
   * non-zero `remoteBrowserHours`: solo funds a nightly bot out of its hours and
   * may not drive a remote browser itself, so any UI offering interactive remote
   * control must read this flag.
   */
  remoteInteractive: boolean;
  /**
   * May drive this desktop from donutbrowser.com, the remote MCP endpoint and
   * the API in front of it. Pro, Team and Enterprise.
   *
   * Read by the UI to explain why a connected desktop cannot be driven. The
   * bridge itself never gates on it: the server decides who may send work.
   */
  remoteControl: boolean;
  /**
   * Recipes Donut cloud runs on a calendar. Solo, Pro, Team and Enterprise.
   * The UI reads it to open the Schedules page; the cloud checks the plan on
   * every save and every fire.
   */
  scheduledAutomation: boolean;
  /**
   * Natural-language tasks and routines run by the agent. A hidden rollout
   * flag the cloud sets per account, on any plan. Missing = false.
   */
  agent: boolean;
  /** Agent webhooks and result subscriptions; a second rollout flag. */
  agentIntegrations?: boolean;
  profileLimit: number;
  requestsPerHour: number;
  /**
   * Per-seat monthly allowance for remote sessions. Reporting only: the
   * spendable figure is whatever `get_remote_hours_quota` returns, because a
   * team pools this across its seats and only the server knows the seat count.
   */
  remoteBrowserHours: number;
}

/**
 * What a backend older than the current release actually sends. Read it through
 * `getEntitlements()`, which fills the gaps — never off `CloudUser` directly, or
 * a paying customer's Cookie Bot silently reads `false`.
 *
 * `remoteInteractive` joins the optional set for the same reason `cookieBot`
 * did: a backend predating the solo tier omits it, and reading the absent key as
 * `false` would take interactive remote sessions away from a Pro customer whose
 * only mistake was a stale cached login.
 *
 * `remoteControl` is optional too, but for the opposite reason: a backend that
 * omits it has no remote-control endpoint at all, so `false` is the true answer
 * rather than a gap to fill in. `scheduledAutomation` is the same.
 */
export type ServerEntitlements = Omit<
  Entitlements,
  | "cookieBot"
  | "remoteBrowserHours"
  | "remoteInteractive"
  | "remoteControl"
  | "scheduledAutomation"
  | "agent"
> &
  Partial<
    Pick<
      Entitlements,
      | "cookieBot"
      | "remoteBrowserHours"
      | "remoteInteractive"
      | "remoteControl"
      | "scheduledAutomation"
      | "agent"
    >
  >;

export interface CloudUser {
  id: string;
  email: string;
  plan: string;
  planPeriod: string | null;
  subscriptionStatus: string;
  profileLimit: number;
  cloudProfilesUsed: number;
  proxyBandwidthLimitMb: number;
  proxyBandwidthUsedMb: number;
  proxyBandwidthExtraMb: number;
  // The plan the account is actually served under. For a team member this is
  // the owner's plan while `plan` stays the member's own row, because billing
  // surfaces (subscription, invoices) belong to the row. Optional: the login
  // response and older backends omit it, so read it through
  // `effectivePlanOf()`, never directly.
  effectivePlan?: string;
  teamId?: string;
  teamName?: string;
  teamRole?: string;
  // This device's position among the user's active devices (oldest = 1).
  // Ordinal 1 / isPrimaryDevice === true is the only device that can run
  // browser automation. Optional: older backends omit them.
  deviceOrdinal?: number | null;
  deviceCount?: number | null;
  isPrimaryDevice?: boolean | null;
  // Plan-derived capabilities. The desktop resolves this before handing CloudUser
  // to the UI; optional to stay safe on older cached state.
  entitlements?: ServerEntitlements;
}

/**
 * Cookie Bot and remote-session wire types. Defined next to the transport that
 * owns them (`src/lib/cookie-bot.ts`, `src/lib/remote-sessions.ts`) and
 * re-exported here so a component reads one module. Type-only, so nothing is
 * pulled into the bundle.
 */
export type {
  CookieBotConflict,
  CookieBotPreset,
  CookieBotPresetList,
  CookieBotRun,
  CookieBotRunPage,
  CookieBotRunStarted,
  CookieBotSchedule,
  CookieBotScheduleInput,
  CookieBotScheduleList,
  CookieBotScheduleSaved,
  CookieBotScope,
  CookieBotUsage,
  CookieBotUsageMember,
  CookieBotUsageProfile,
  RemoteHoursMember,
  RemoteHoursQuota,
} from "@/lib/cookie-bot";
export type {
  RemoteSessionPhase,
  RemoteSessionSnapshot,
  RemoteSessionState,
} from "@/lib/remote-sessions";

/** Where a profile stands with the bot, as one row of the profile table reads it. */
export interface ProfileBotState {
  /** The stored enrolment, or null when the profile is not enrolled. */
  schedule: CookieBotSchedule | null;
  /** A remote session for this profile that has not closed yet. */
  liveSession: RemoteSessionState | null;
}

export interface ProfileLockInfo {
  profileId: string;
  lockedBy: string;
  lockedByEmail: string;
  lockedAt: string;
  expiresAt?: string;
}

export interface CloudAuthState {
  user: CloudUser;
  logged_in_at: string;
}

export interface ProfileSyncStatusEvent {
  profile_id: string;
  status: "disabled" | "syncing" | "synced" | "error" | "pending";
}

/**
 * Whether a proxy carries UDP, which decides whether WebRTC can be routed
 * through it at all: a STUN answer came back through its relay. `ipv6` means
 * only IPv6 destinations answered. `unknown` means the probe could not
 * establish it, and is never reported in place of a real "no".
 */
export type UdpSupport = "yes" | "ipv6" | "no" | "unknown";

export interface ProxyCheckResult {
  ip: string;
  city?: string;
  country?: string;
  country_code?: string;
  timestamp: number;
  is_valid: boolean;
  /** The exit's ISP or registered organisation, from the local MaxMind data. */
  isp?: string;
  /** The exit's own timezone, the value a fingerprint is matched against. */
  timezone?: string;
  udp?: UdpSupport;
  /** The address UDP leaves the proxy from, as a STUN server saw it. */
  udp_ip?: string;
  /** How long the whole check took, end to end. */
  latency_ms?: number;
}

/** One remembered check for a proxy. The backend keeps the last 50, newest first. */
export interface ProxyCheckHistoryEntry {
  timestamp: number;
  ok: boolean;
  ip?: string;
  country?: string;
  country_code?: string;
  isp?: string;
  udp?: UdpSupport;
  latency_ms?: number;
}

/** A staged extension downloaded from a link, before the user confirms it. */
export interface FetchedExtension {
  file_name: string;
  file_data: number[];
  name?: string;
  version?: string;
  description?: string;
  source_url: string;
  from_web_store: boolean;
  web_store_id?: string | null;
}

export function isSyncEnabled(profile: BrowserProfile): boolean {
  return profile.sync_mode != null && profile.sync_mode !== "Disabled";
}

export const CLOUD_PROXY_ID = "cloud-included-proxy";

export interface StoredProxy {
  id: string;
  name: string;
  proxy_settings: ProxySettings;
  sync_enabled?: boolean;
  last_sync?: number;
  is_cloud_managed?: boolean;
  is_cloud_derived?: boolean;
  geo_country?: string;
  geo_state?: string;
  geo_region?: string;
  geo_city?: string;
  geo_isp?: string;
  /** The provider's change-IP link; see `rotateProxyIps`. */
  rotation_url?: string | null;
}

export interface LocationItem {
  code: string;
  name: string;
}

export interface GroupBookmark {
  title: string;
  url: string;
  folder?: string | null;
}

export interface ProfileGroup {
  id: string;
  name: string;
  bookmarks?: GroupBookmark[];
  sync_enabled?: boolean;
  last_sync?: number;
}

/** A named, colored label for where a profile's account stands. */
export interface ProfileStatus {
  id: string;
  name: string;
  /** `#rrggbb`, picked by the person. */
  color: string;
  position: number;
  updated_at: number;
}

/**
 * Saved settings that new profiles are made from. A template never holds a
 * device: every profile made from it gets its own.
 */
export interface TemplateSettings {
  name_prefix?: string | null;
  proxy_id?: string | null;
  vpn_id?: string | null;
  /** Proxies to spread new profiles across, one each in turn. */
  proxy_ids?: string[];
  group_id?: string | null;
  tags?: string[];
  status_id?: string | null;
  note?: string | null;
  extension_group_id?: string | null;
  dns_blocklist?: string | null;
  dns_server?: string | null;
  proxy_bypass_rules?: string[];
  start_urls?: string[];
  launch_hook?: string | null;
  ephemeral?: boolean;
  clear_on_close?: boolean;
  wayfern_config?: WayfernConfig | null;
}

export interface ProfileTemplate {
  id: string;
  name: string;
  settings: TemplateSettings;
  position: number;
  updated_at: number;
}

export interface BulkCreateResult {
  created: BrowserProfile[];
  /** Why creation stopped before the count, as a backend error, or null. */
  error: string | null;
  cancelled: boolean;
}

export interface GroupWithCount {
  id: string;
  name: string;
  count: number;
  bookmark_count?: number;
  sync_enabled?: boolean;
  last_sync?: number;
}

export interface ProxyPair {
  profile_id: string;
  proxy_id: string;
}

export interface ProxyDistributionPlan {
  pairs: ProxyPair[];
  unpaired_profile_ids: string[];
  unused_proxy_ids: string[];
  running_profile_ids: string[];
  shared_proxy_ids: string[];
}

export interface ProxyAssignmentResult {
  profile_id: string;
  proxy_id: string;
  ok: boolean;
  error?: string | null;
}

export interface DetectedProfile {
  browser: string;
  name: string;
  path: string;
  description: string;
  mapped_browser: string;
}

export interface ImportProfileItem {
  source_path: string;
  /**
   * Source browser family. Selects which OS keychain entry holds the key that
   * unlocks the source's cookies and passwords, so it decides whether secrets
   * survive the import.
   */
  browser_type?: string;
  new_profile_name: string;
  /** Mutually exclusive with `vpn_id`; the importer rejects setting both. */
  proxy_id?: string | null;
  vpn_id?: string | null;
  /** Import even though the source browser is still running. */
  allow_running?: boolean;
}

/** Stable warning codes; each maps to `importProfile.warnings.*`. */
export type ProfileImportWarning =
  | "secretsNotMigrated"
  | "appBoundEncrypted"
  | "storeTooOld"
  | "storeTooNew"
  | "sourceBrowserRunning"
  | "securePreferencesReset"
  | "extensionsPartial"
  | "storeUnreadable";

export interface ProfileImportReport {
  cookies_migrated: number;
  cookies_unrecoverable: number;
  passwords_migrated: number;
  passwords_unrecoverable: number;
  payment_methods_migrated: number;
  payment_methods_unrecoverable: number;
  extensions_migrated: number;
  history_entries: number;
  bookmarks: number;
  local_storage_origins: number;
  bytes_copied: number;
  warnings: ProfileImportWarning[];
}

export interface ProfileImportItemResult {
  name: string;
  source_path: string;
  /** `cancelled`: not started because the import was cancelled. */
  status: "imported" | "skipped" | "failed" | "cancelled";
  profile_id: string | null;
  error: string | null;
  /** What actually came across. Present when status is "imported". */
  report?: ProfileImportReport | null;
}

export interface ProfileImportBatchResult {
  imported_count: number;
  skipped_count: number;
  failed_count: number;
  cancelled_count?: number;
  /** The import was cancelled; what it imported before is kept. */
  cancelled?: boolean;
  results: ProfileImportItemResult[];
}

export interface ArchiveScanResult {
  extracted_dir: string;
  profiles: DetectedProfile[];
}

export interface ProfileImportProgress {
  total: number;
  completed: number;
  index: number;
  name: string;
  status: "importing" | "imported" | "skipped" | "failed";
}

export interface BrowserReleaseTypes {
  stable?: string;
}

/** The engines a profile can run on: `engines/commands.rs`. */
export type BrowserEngineId = "wayfern" | "chromium";

export type EngineInstallSource = "snapshot" | "local";

export type EngineSignatureStatus =
  "signed" | "adhoc" | "unsigned" | "invalid" | "not_checked";

export interface EngineSignatureCheck {
  status: EngineSignatureStatus;
  authority?: string;
  team_id?: string;
  detail?: string;
}

export interface EngineVersion {
  version: string;
  source?: EngineInstallSource;
  browser_version?: string;
  revision?: number;
  signature?: EngineSignatureStatus;
  installed_at?: number;
  profiles: number;
  running: number;
}

export interface EngineSummary {
  id: BrowserEngineId;
  name: string;
  open_source: boolean;
  license: "bsd-3-clause" | "proprietary";
  source_url: string;
  managed_by_app: boolean;
  requires_terms: boolean;
  fingerprint_engine: boolean;
  platform_supported: boolean;
  platform?: string;
  can_add_local: boolean;
  versions: EngineVersion[];
}

export interface EngineUpdateCheck {
  engine: string;
  latest: string;
  archive_size: number;
  newest_installed?: string;
  update_available: boolean;
}

export type EngineUpstreamStatus =
  "match" | "changed" | "missing" | "unreachable" | "not_applicable";

export interface EngineVerifyReport {
  engine: string;
  version: string;
  source?: EngineInstallSource;
  executable_present: boolean;
  files_match: boolean;
  recorded_sha256?: string;
  current_sha256?: string;
  upstream: EngineUpstreamStatus;
  signature: EngineSignatureCheck;
  ok: boolean;
}

export interface EngineInstallRecord {
  engine: string;
  version: string;
  source: EngineInstallSource;
  snapshot?: {
    platform: string;
    revision: number;
    object: string;
    generation: string;
    url: string;
    archive_size: number;
    archive_md5: string;
    archive_crc32c: string;
    archive_sha256: string;
  };
  executable: string;
  files_sha256: string;
  browser_version?: string;
  signature: EngineSignatureCheck;
  installed_at: number;
}

export interface EngineVersionDetails {
  engine: string;
  version: string;
  install_dir: string;
  executable?: string;
  reported_version?: string;
  record?: EngineInstallRecord;
  profiles: number;
  running: number;
}

export interface AppUpdateInfo {
  current_version: string;
  new_version: string;
  release_notes: string;
  download_url: string;
  is_nightly: boolean;
  published_at: string;
  manual_update_required: boolean;
  release_page_url?: string;
  repo_update: boolean;
  /** URL of the release's SHA256SUMS.txt; downloads are verified against it. */
  checksums_url?: string | null;
  /** GitHub-computed digest of the chosen asset ("sha256:<hex>"). */
  asset_digest?: string | null;
  /** The app installs it without asking; false when the person starts it. */
  auto_install: boolean;
}

export interface AppUpdateProgress {
  stage: string; // "downloading", "extracting", "installing", "completed"
  percentage?: number;
  speed?: string; // MB/s
  eta?: string; // estimated time remaining
  message: string;
}

export type WayfernOS = "windows" | "macos" | "linux" | "android" | "ios";

export type WebRtcMode = "auto" | "tcp_only" | "block";

/** One row of the browser's "Fill with generated" menu. */
export interface PersonaField {
  id: string;
  label: string;
  value: string;
}

/** A claimed screen in CSS pixels. */
export interface ScreenSize {
  width: number;
  height: number;
}

export interface WayfernConfig {
  proxy?: string;
  /** The screen a new profile is created with. Sent only while the profile
   * is created, never stored. */
  screen?: ScreenSize;
  screen_max_width?: number;
  screen_max_height?: number;
  screen_min_width?: number;
  screen_min_height?: number;
  geoip?: string | boolean; // For compatibility with shared config form
  block_images?: boolean; // For compatibility with shared config form
  block_webrtc?: boolean; // Legacy on/off switch; webrtc_mode wins when set
  webrtc_mode?: WebRtcMode; // auto (default) | tcp_only | block
  persona?: string; // JSON array of the user's edits to the persona
  camera_file?: string; // Absolute path to a PNG still or Y4M/MJPEG clip
  camera_crop?: string; // "x,y,width,height" in source pixels
  block_webgl?: boolean;
  restore_session?: boolean; // Reopen the last session's windows and tabs on interactive launches (default true)
  launch_args?: string[];
  executable_path?: string;
  fingerprint?: string; // JSON string of the complete fingerprint config
  randomize_fingerprint_on_launch?: boolean; // Generate new fingerprint on every launch
  os?: WayfernOS; // Operating system for fingerprint generation
  geo_proxy_signature?: string; // Internal: routing the fingerprint's location was computed for
  identity_id?: string; // Internal: the profile's identity id
  identity_overrides?: string; // JSON object of the user's own edits to the device
  location?: string; // JSON object of the exit-derived location fields (timezone, language, coordinates)
}

// Wayfern fingerprint config - matches the blob the browser accepts
export interface WayfernFingerprintConfig {
  // User agent and platform
  userAgent?: string;
  platform?: string;
  platformVersion?: string;
  brand?: string;
  brandVersion?: string;

  // Hardware
  hardwareConcurrency?: number;
  maxTouchPoints?: number;
  deviceMemory?: number;

  // Screen
  screenWidth?: number;
  screenHeight?: number;
  screenAvailWidth?: number;
  screenAvailHeight?: number;
  screenColorDepth?: number;
  screenPixelDepth?: number;
  devicePixelRatio?: number;

  // Window
  windowOuterWidth?: number;
  windowOuterHeight?: number;
  windowInnerWidth?: number;
  windowInnerHeight?: number;
  screenX?: number;
  screenY?: number;

  // Language
  language?: string;
  languages?: string[];

  // Browser features
  doNotTrack?: string;
  cookieEnabled?: boolean;
  webdriver?: boolean;
  pdfViewerEnabled?: boolean;

  // WebGL
  webglVendor?: string;
  webglRenderer?: string;
  webglVersion?: string;
  webglShadingLanguageVersion?: string;
  webglParameters?: string; // JSON string
  webgl2Parameters?: string; // JSON string
  webglShaderPrecisionFormats?: string; // JSON string
  webgl2ShaderPrecisionFormats?: string; // JSON string

  // Timezone and geolocation
  timezone?: string;
  timezoneOffset?: number;
  latitude?: number;
  longitude?: number;
  accuracy?: number;

  // Media queries / preferences
  prefersReducedMotion?: boolean;
  prefersDarkMode?: boolean;
  prefersContrast?: string;
  prefersReducedData?: boolean;

  // Color/HDR
  colorGamutSrgb?: boolean;
  colorGamutP3?: boolean;
  colorGamutRec2020?: boolean;
  hdrSupport?: boolean;

  // Audio
  audioSampleRate?: number;
  audioMaxChannelCount?: number;

  // Storage
  localStorage?: boolean;
  sessionStorage?: boolean;
  indexedDb?: boolean;

  // Canvas
  canvasNoiseSeed?: string;

  // Fonts, plugins, mime types (JSON strings)
  fonts?: string; // JSON array string
  plugins?: string; // JSON array string
  mimeTypes?: string; // JSON array string

  // Battery (optional)
  batteryCharging?: boolean;
  batteryChargingTime?: number;
  batteryDischargingTime?: number;
  batteryLevel?: number;

  // Voices
  voices?: string; // JSON array string

  // Vendor info
  vendor?: string;
  vendorSub?: string;
  productSub?: string;

  // Network (optional)
  connectionEffectiveType?: string;
  connectionDownlink?: number;
  connectionRtt?: number;

  // Performance
  performanceMemory?: number;
}

export interface WayfernLaunchResult {
  id: string;
  processId?: number;
  profilePath?: string;
  url?: string;
  cdp_port?: number;
}

// Synchronizer types
export interface SyncFollowerState {
  profile_id: string;
  profile_name: string;
  failed_at_url: string | null;
  /** Held out of the mirroring on purpose; the window stays open. */
  held: boolean;
}

export interface SyncSessionInfo {
  id: string;
  leader_profile_id: string;
  leader_profile_name: string;
  followers: SyncFollowerState[];
  /** Mirroring is suspended for the whole session. */
  paused: boolean;
}

/** How the follower windows are placed on the host display. */
export type SyncWindowLayout = "grid" | "columns" | "cascade";

// Traffic stats types
export interface BandwidthDataPoint {
  timestamp: number;
  bytes_sent: number;
  bytes_received: number;
}

export interface DomainAccess {
  domain: string;
  request_count: number;
  bytes_sent: number;
  bytes_received: number;
  first_access: number;
  last_access: number;
}

export interface TrafficStats {
  proxy_id: string;
  profile_id?: string;
  session_start: number;
  last_update: number;
  total_bytes_sent: number;
  total_bytes_received: number;
  total_requests: number;
  bandwidth_history: BandwidthDataPoint[];
  domains: Record<string, DomainAccess>;
  unique_ips: string[];
}

export interface TrafficSnapshot {
  profile_id?: string;
  session_start: number;
  last_update: number;
  total_bytes_sent: number;
  total_bytes_received: number;
  total_requests: number;
  current_bytes_sent: number;
  current_bytes_received: number;
  recent_bandwidth: BandwidthDataPoint[];
}

export interface FilteredTrafficStats {
  profile_id?: string;
  session_start: number;
  last_update: number;
  total_bytes_sent: number;
  total_bytes_received: number;
  total_requests: number;
  bandwidth_history: BandwidthDataPoint[];
  period_bytes_sent: number;
  period_bytes_received: number;
  period_requests: number;
  domains: Record<string, DomainAccess>;
  unique_ips: string[];
}

// Cookie copy types
export interface UnifiedCookie {
  name: string;
  value: string;
  domain: string;
  path: string;
  expires: number;
  is_secure: boolean;
  is_http_only: boolean;
  same_site: number;
  creation_time: number;
  last_accessed: number;
}

export interface DomainCookies {
  domain: string;
  cookies: UnifiedCookie[];
  cookie_count: number;
}

export interface CookieReadResult {
  profile_id: string;
  browser_type: string;
  domains: DomainCookies[];
  total_count: number;
}

export interface SelectedCookie {
  domain: string;
  name: string;
}

export interface CookieCopyRequest {
  source_profile_id: string;
  target_profile_ids: string[];
  selected_cookies: SelectedCookie[];
}

export interface CookieCopyResult {
  target_profile_id: string;
  cookies_copied: number;
  cookies_replaced: number;
  errors: string[];
}

// Cookie paste types. Unlike the copy types above these are serialized with
// `rename_all = "camelCase"`, so the field names differ from the Rust structs.
export type CookieIssueSeverity = "error" | "warning" | "info";

export interface CookieIssue {
  code: string;
  severity: CookieIssueSeverity;
  source: string | null;
  params: Record<string, string>;
}

export type CookiePasteFormat = "json" | "netscape" | "nameValue";

export type CookieWriteMode = "merge" | "replaceMatchingSites";

/** Carries no `value`: the value is the credential and never leaves Rust. */
export interface PastedCookiePreview {
  name: string;
  domain: string;
  path: string;
  expires: number;
  isSecure: boolean;
  isHttpOnly: boolean;
  sameSite: number;
}

export interface CookieAnalysis {
  format: CookiePasteFormat | null;
  cookies: PastedCookiePreview[];
  issues: CookieIssue[];
  siteRequired: boolean;
  expiredCount: number;
  /** `null` when the store cannot be read, which is not the same as zero. */
  replaceDeleteCount: number | null;
  clearsOnClose: boolean;
  /** A `{"code":…}` string for `translateBackendError`, or `null` to proceed. */
  blockedBy: string | null;
}

export interface CookiePasteImportResult {
  added: number;
  overwritten: number;
  deleted: number;
  skipped: number;
  issues: CookieIssue[];
}

// Proxy import/export types
export interface ProxyExportData {
  version: string;
  proxies: ExportedProxy[];
  exported_at: string;
  source: string;
}

export interface ExportedProxy {
  name: string;
  type: string;
  host: string;
  port: number;
  username?: string;
  password?: string;
}

export interface ProxyImportResult {
  imported_count: number;
  skipped_count: number;
  errors: string[];
  proxies: StoredProxy[];
}

export interface ParsedProxyLine {
  proxy_type: string;
  host: string;
  port: number;
  username?: string;
  password?: string;
  vless_uri?: string;
  original_line: string;
}

export type ProxyParseResult =
  | ({ status: "parsed" } & ParsedProxyLine)
  | { status: "ambiguous"; line: string; possible_formats: string[] }
  | { status: "invalid"; line: string; reason: string };

// VPN types
export type VpnType = "WireGuard";

export interface VpnConfig {
  id: string;
  name: string;
  vpn_type: VpnType;
  config_data: string; // Raw config content (may be empty in list view)
  created_at: number;
  last_used?: number;
  sync_enabled?: boolean;
  last_sync?: number;
  updated_at?: number;
}

export interface VpnImportResult {
  success: boolean;
  vpn_id?: string;
  vpn_type?: VpnType;
  name: string;
  error?: string;
}

export interface VpnStatus {
  connected: boolean;
  vpn_id: string;
  connected_at?: number;
  bytes_sent?: number;
  bytes_received?: number;
  last_handshake?: number;
}

/**
 * Result of comparing a proxy's exit node against a profile's fingerprint.
 *
 * Three outcomes, not two: the dimensions agree, they disagree, or nothing was
 * compared. `consistent` alone is not the first of those, it is also true when
 * nothing was compared at all, so read it with `checked` and `unverified`.
 */
export interface ConsistencyResult {
  consistent: boolean;
  /** An exit was reached AND at least one dimension was compared against it. */
  checked: boolean;
  exit_ip: string | null;
  exit_country_code: string | null;
  exit_timezone: string | null;
  fingerprint_timezone: string | null;
  fingerprint_language: string | null;
  /** Which dimensions disagree: "timezone", "language". */
  mismatches: string[];
  /**
   * Dimensions the exit supplied but that were never compared, because the
   * fingerprint declares no value of its own. Never a block, but never a pass
   * either.
   */
  unverified: string[];
}

/**
 * How strongly an extension is believed to be a VPN or proxy tool.
 * "capability" is not such a claim: it means only that the extension holds
 * Chromium's `proxy` permission, which download managers do too.
 */
export type VpnExtensionConfidence = "confirmed" | "likely" | "capability";

/** How much of a profile's extension set could be read. */
export type ExtensionScanState =
  "scanned" | "partial" | "encrypted" | "ephemeral" | "missing";

/** An extension found in a profile that could change where the browser connects. */
export interface DetectedVpnExtension {
  /** Acknowledgement identity: `donut:<uuid>` or `crx:<id>`. */
  key: string;
  name: string;
  version: string | null;
  /** "donut" (managed by Donut) or "browser" (installed in the profile). */
  source: string;
  confidence: VpnExtensionConfidence;
  /** Holds the `proxy` permission outright, so it can change the proxy today. */
  proxy_control: boolean;
  signals: string[];
}

/** Local-only checks answered before a launch starts any worker. */
export interface PreLaunchChecks {
  vpn_extensions: DetectedVpnExtension[];
  scan_state: ExtensionScanState;
  consistency: ConsistencyResult;
  exit_probe_pending: boolean;
  /** Dimensions no probe can verify for this profile. Informational. */
  exit_unverified: string[];
  exit_measurement_unreliable: boolean;
  consent_token: string | null;
  /** The profile's proxy or VPN did not answer a check. A warning, not a block. */
  route_unreachable?: RouteUnreachable | null;
  /** No proxy or VPN, and the person asked to be asked before such a launch. */
  route_missing?: boolean;
}

export interface RouteUnreachable {
  kind: "proxy" | "vpn";
  id: string;
  /** A backend error code. */
  code: string;
}

/**
 * What happened when the user asked Donut to become the default browser.
 *
 * macOS and Linux let a program make the change itself, so the answer there is
 * always "set". Windows reserves the final choice for its own settings page:
 * the app registers itself, Windows Settings opens, and the user finishes the
 * job. Treating that case as plain success is how the button used to report a
 * change that had not happened.
 */
export type SetDefaultBrowserOutcome =
  { status: "set" } | { status: "awaitingSystemSettings" };

/** One deleted profile waiting in the trash, as `list_trashed_profiles` reports it. */
export interface TrashedProfileSummary {
  id: string;
  name: string;
  browser: string;
  version: string;
  /** Epoch seconds. */
  deleted_at: number;
  /** Epoch seconds; the entry is purged once this has passed. */
  expires_at: number;
  size_bytes: number;
  group_id?: string;
  password_protected: boolean;
  /** Whether the profile synced when it was deleted. */
  sync_enabled: boolean;
}

/** What else can go to the trash, as `trash_entity` names it. */
export type TrashEntityKind =
  "proxy" | "vpn" | "group" | "extension" | "extension_group" | "template";

/** What `trash_entities` did: the ids that left, and each one that stayed. */
export interface TrashBatchOutcome {
  /** `false` when the trash is off and the entities were erased at once. */
  trashed: boolean;
  removed: string[];
  failed: { id: string; error: string }[];
}

export interface TrashedEntitySummary {
  kind: TrashEntityKind;
  id: string;
  name: string;
  /** Epoch seconds. */
  deleted_at: number;
  /** Epoch seconds; the entry is purged once this has passed. */
  expires_at: number;
  size_bytes: number;
  /** Whether it synced when it was deleted. */
  sync_enabled: boolean;
  /** A proxy's protocol, a VPN's type, an extension's version. */
  detail: string | null;
}

export interface RestoredEntity {
  kind: TrashEntityKind;
  id: string;
  name: string;
  /** It synced before, but sync could not be turned back on. */
  sync_stayed_off: boolean;
}
