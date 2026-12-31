/**
 * Response shapes, spelled exactly the way the local API sends them.
 *
 * Every interface here mirrors a `ToSchema` struct in `src-tauri` field for
 * field. A Rust `Option<T>` becomes an optional property.
 *
 * Two spellings live side by side because the app sends both. Most bodies are
 * snake_case; the browser-facing agent types (`LocatorDescription`,
 * `LocatorCandidate`, `PerceptionPage` and friends) carry the browser's own
 * camelCase, because they are handed through from the browser rather than
 * restated. `AgentClick`, `AgentHold` and `AgentTyping` are the exceptions
 * inside the agent surface: they are snake_case with a single `match` key. These types follow
 * the wire rather than tidying it, so a value read from one call can be passed
 * straight into the next.
 */

/** The app's own JSON for a proxy's settings, declared `Object` in the spec. */
export type ProxySettings = Record<string, unknown>;

/** A Wayfern fingerprint/config blob, also declared `Object` in the spec. */
export type WayfernConfig = Record<string, unknown>;

/** Which implementation answered: the browser's native domains, or the fallback. */
export type Engine = "wayfern" | "fallback";

export interface ApiProfile {
  id: string;
  name: string;
  browser: string;
  version: string;
  proxy_id?: string | null;
  launch_hook?: string | null;
  process_id?: number | null;
  last_launch?: number | null;
  release_type: string;
  group_id?: string | null;
  tags: string[];
  /** Markdown subset: `**bold**`, `*italic*`, links, line breaks, `- ` lists. */
  note?: string | null;
  /**
   * `star`, `flag`, `alert`, `check`, `clock`, `dollar`, `lock`, `user`,
   * `bug`, `heart`, `fire`, `pin`, `bookmark`, `key`, `mail`, `phone`,
   * `cart`, `ban`, `zap` or `info`.
   */
  note_icon?: string | null;
  /** `primary`, `success`, `warning`, `destructive` or `chart-1` to `chart-5`. */
  note_color?: string | null;
  is_running: boolean;
  proxy_bypass_rules: string[];
  vpn_id?: string | null;
  /**
   * The DNS server the profile resolves names with, through its own proxy or
   * VPN. `null` when the proxy resolves them.
   */
  dns_server?: string | null;
  /** The profile's status id (see `listStatuses`), or `null`. */
  status_id?: string | null;
  /**
   * Pages a launch from the app opens, in order, instead of the last session.
   * A run with a `url` opens only that URL.
   */
  start_urls: string[];
  extension_group_id?: string | null;
  ephemeral: boolean;
  temporary: boolean;
  clear_on_close: boolean;
  /** `"Disabled"`, `"Regular"` or `"Encrypted"`. */
  sync_mode: string;
  cloud_sync_enabled: boolean;
  host_os?: string | null;
  /**
   * True when a browser bound to its OS created the profile on another OS, so
   * it can only run on a remote host of that OS. Always false for Wayfern
   * profiles, which run on every OS.
   */
  is_cross_os: boolean;
  fingerprint_os?: string | null;
}

export interface ApiProfilesResponse {
  profiles: ApiProfile[];
  total: number;
}

export interface ApiProfileResponse {
  profile: ApiProfile;
}

export interface ApiProfileFingerprintResponse {
  /**
   * The device the profile presents, as a JSON-encoded object: the shape
   * `wayfern_config.fingerprint` takes on create. `null` when there is none
   * to show.
   */
  fingerprint?: string | null;
}

export interface ApiGroupResponse {
  id: string;
  name: string;
  profile_count: number;
}

/** A named, colored label for where a profile's account stands. */
export interface ApiStatusResponse {
  id: string;
  name: string;
  /** `#rrggbb`. */
  color: string;
}

/**
 * One change applied to many profiles by `bulkEditProfiles`.
 *
 * A property left out keeps that field as it is. For the fields that accept
 * `null`, an explicit `null` clears the field, so the patch is sent exactly as
 * given. An unknown property is refused with 400.
 */
export interface ProfilePatch {
  status_id?: string | null;
  tags_add?: string[];
  tags_remove?: string[];
  note?: string | null;
  note_icon?: string | null;
  note_color?: string | null;
  group_id?: string | null;
  extension_group_id?: string | null;
  /** `light`, `normal`, `pro`, `pro_plus`, `ultimate`, `custom`, or `null`. */
  dns_blocklist?: string | null;
  dns_server?: string | null;
  proxy_bypass_rules?: string[];
  start_urls?: string[];
  launch_hook?: string | null;
  /** Left off ephemeral and password-protected profiles, where it means nothing. */
  clear_on_close?: boolean;
  randomize_fingerprint_on_launch?: boolean;
  /** `auto`, `tcp_only` or `block`; `null` clears it. */
  webrtc_mode?: string | null;
  block_images?: boolean;
  block_webgl?: boolean;
  restore_session?: boolean;
  /** Drop the stored device, so the next launch generates a new one. */
  new_device?: boolean;
}

export interface BulkEditResponse {
  /** How many of the profiles actually changed. */
  changed: number;
}

/** What every profile made from a template starts with. Left out is empty. */
export interface TemplateSettings {
  /** What the profiles made from the template are named after. */
  name_prefix?: string | null;
  proxy_id?: string | null;
  vpn_id?: string | null;
  /** Proxies to spread new profiles across, one each in turn. Wins over `proxy_id`. */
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
  /** Fingerprint settings. The device fields are always dropped. */
  wayfern_config?: WayfernConfig | null;
}

export interface ProfileTemplate {
  id: string;
  name: string;
  settings: TemplateSettings;
  position: number;
  updated_at: number;
}

export interface ApiBulkCreateResponse {
  /** The profiles made, in order. */
  profiles: ApiProfile[];
  /** Why creation stopped before `count` (a `{"code": ...}` payload), or `null`. */
  error?: string | null;
}

export interface StorageItem {
  name: string;
  value: string;
}

export interface OriginStorage {
  /** `https://example.com`, the way a page's `origin` reads. */
  origin: string;
  localStorage?: StorageItem[];
}

/** Playwright's `storageState`: cookies and each origin's Local Storage. */
export interface StorageState {
  /**
   * Playwright's own cookie objects (`name`, `value`, `domain`, `path`,
   * `expires`, `httpOnly`, `secure`, `sameSite`), passed through untouched.
   */
  cookies?: Record<string, unknown>[];
  origins?: OriginStorage[];
}

export interface StorageStateImport {
  origins: number;
  items: number;
  cookies_imported: number;
  cookies_replaced: number;
  /** Codes of the cookies that could not be imported. */
  cookie_errors: string[];
}

export interface ApiProxyResponse {
  id: string;
  name: string;
  proxy_settings: ProxySettings;
  /** The provider's "change IP" link, or `null`. `rotateProxy` uses it. */
  rotation_url?: string | null;
  /** The ID of the saved proxy it connects through, or `null`. */
  via_proxy_id?: string | null;
}

export interface RotationResult {
  proxy_id: string;
  /** The provider's HTTP status, when it answered. */
  status?: number | null;
  elapsed_ms: number;
  /** A coded error when the IP change was not confirmed. */
  error?: string | null;
}

export interface ApiVpnResponse {
  id: string;
  name: string;
  /** Always `"WireGuard"`. */
  vpn_type: string;
  created_at: number;
  last_used?: number | null;
}

export interface ApiVpnExportResponse {
  id: string;
  name: string;
  vpn_type: string;
  /** Raw, decrypted `.conf` content. Treat it as a secret. */
  config_data: string;
}

export interface DownloadBrowserResponse {
  browser: string;
  version: string;
  status: string;
}

export interface RunProfileResponse {
  profile_id: string;
  remote_debugging_port: number;
  headless: boolean;
  /**
   * True when the profile was already running and was taken over as it is,
   * with no restart. Older apps omit it.
   */
  attached?: boolean;
}

export interface RunRemoteResponse {
  profile_id: string;
  session_id: string;
  /** Always the profile's own operating system. */
  platform: string;
  status: string;
}

export interface StopRemoteResponse {
  session_id: string;
  status: string;
  billed_seconds: number;
  credits_used?: number;
}

export interface SetCloudSyncResponse {
  profile_id: string;
  mode: string;
  remote_launchable: boolean;
  remote_blocked_reason?: string | null;
}

export interface RemoteSessionState {
  session_id: string;
  profile_id?: string | null;
  platform?: string | null;
  /** `provisioning` | `ready` | `live` | `closed` | `error`. */
  state: string;
  cdp_ready?: boolean;
  /** `interactive` or `cookie_bot`. */
  kind?: string | null;
  run_id?: string | null;
  team_id?: string | null;
  started_at?: string | null;
  ended_at?: string | null;
  close_reason?: string | null;
  billed_seconds?: number | null;
  credits_used?: number;
}

export interface ApiRemoteSessionsResponse {
  sessions: RemoteSessionState[];
}

export interface MonthCredits {
  granted: number;
  used: number;
  left: number;
  resets_at: string | null;
}

export interface GiftCredits {
  left: number;
  ends_at: string;
}

export interface WeekCredits {
  weekly: number;
  left: number;
  resets_at: string | null;
  state: string;
}

/**
 * The account's credits. `left` is the monthly ones and `extra`. `extra` is
 * the gift and the bought ones together, and `gift` is the part of it that ends.
 */
export interface Credits {
  plan: string;
  unlimited: boolean;
  left: number;
  monthly: MonthCredits;
  extra: number;
  gift: GiftCredits | null;
  free: WeekCredits | null;
  cloud_browser_hour: number;
}

export interface RemoteHoursBreakdown {
  interactive_hours?: number;
  bot_hours?: number;
}

export interface RemoteHoursMember {
  user_id: string;
  email: string;
  role?: string | null;
  used_hours?: number;
  interactive_hours?: number;
  bot_hours?: number;
}

export interface RemoteHoursQuota {
  granted_hours: number;
  remaining_hours: number;
  used_hours?: number;
  period_start?: string | null;
  period_end?: string | null;
  /** `user` or `team`. */
  scope?: string | null;
  team_id?: string | null;
  seats?: number;
  per_seat_hours?: number;
  breakdown?: RemoteHoursBreakdown | null;
  members?: RemoteHoursMember[];
  credits?: Credits | null;
}

export interface CookieBotSlot {
  run_at_minute?: number;
  days_mask?: number;
}

export interface CookieBotSchedule {
  profile_id: string;
  profile_name: string;
  platform: string;
  enabled: boolean;
  run_at_minute: number;
  days_mask: number;
  /**
   * Every time-of-day this enrolment fires. An older server sends only the
   * mirrored `run_at_minute`/`days_mask` pair above, so an empty list means
   * "fall back to the pair", never "fires at no time".
   */
  slots?: CookieBotSlot[];
  timezone: string;
  preset: string;
  template_id?: string | null;
  max_minutes: number;
  sites?: string[];
  jitter_seconds?: number;
  sync_enabled?: boolean;
  encrypted_sync?: boolean;
  has_proxy?: boolean;
  proxy_remote_reachable?: boolean;
  touch_fingerprint?: boolean;
  sticky_exit?: boolean;
  profile_state_at?: string | null;
  /** Why tonight would be refused, or absent. */
  blocked_by?: string | null;
  next_run_at?: string | null;
  last_run_at?: string | null;
  last_run_id?: string | null;
  owner_user_id?: string | null;
  owner_email?: string | null;
  updated_at?: string | null;
}

export interface CookieBotScheduleList {
  schedules?: CookieBotSchedule[];
  team_id?: string | null;
  scope?: string | null;
}

export interface CookieBotConflict {
  user_id: string;
  email: string;
  run_at_minute: number;
  timezone: string;
  days_mask: number;
  enabled: boolean;
  overlaps?: boolean;
}

export interface CookieBotScheduleSaved {
  schedule: CookieBotSchedule;
  conflicts?: CookieBotConflict[];
}

export interface CookieBotConflictCheck {
  profile_id: string;
  conflicts?: CookieBotConflict[];
}

export interface CookieBotScheduleDeleted {
  profile_id: string;
  deleted: boolean;
}

export interface CookieBotRun {
  id: string;
  profile_id: string;
  profile_name?: string | null;
  user_id?: string | null;
  email?: string | null;
  team_id?: string | null;
  /** `schedule` or `manual`. */
  trigger: string;
  /** `pending` | `running` | `succeeded` | `partial` | `failed` | `skipped` | `cancelled`. */
  status: string;
  scheduled_for: string;
  dispatch_after?: string | null;
  started_at?: string | null;
  ended_at?: string | null;
  max_minutes?: number;
  chunks_total?: number;
  chunk_index?: number;
  sites_total?: number;
  sites_visited?: number;
  sites_failed?: number;
  consent_dismissed?: number;
  billed_seconds?: number;
  outcome_code?: string | null;
  session_id?: string | null;
}

export interface CookieBotRunPage {
  runs?: CookieBotRun[];
  /** Keyset cursor; absent on the last page. */
  next_before?: string | null;
}

export interface CookieBotRunStarted {
  run: CookieBotRun;
  session_id?: string | null;
}

export interface CookieBotPreset {
  id: string;
  typical_minutes?: number | null;
  recommended?: boolean;
  name?: string | null;
  description?: string | null;
}

export interface CookieBotPresetList {
  presets?: CookieBotPreset[];
  default_preset?: string | null;
  /** Whatever the server publishes; the app forwards it without narrowing. */
  templates?: Record<string, unknown>[];
  limits?: Record<string, unknown> | null;
}

export interface CookieBotUsageMember {
  user_id: string;
  email: string;
  role?: string | null;
  interactive_hours?: number;
  bot_hours?: number;
  used_hours?: number;
  credits_used?: number;
  sessions?: number;
  bot_runs?: number;
  bot_runs_failed?: number;
}

export interface CookieBotUsageProfile {
  profile_id: string;
  profile_name?: string | null;
  owner_email?: string | null;
  bot_hours?: number;
  credits_used?: number;
  runs?: number;
  runs_failed?: number;
  last_run_at?: string | null;
  last_status?: string | null;
}

export interface CookieBotUsage {
  period: string;
  period_start?: string | null;
  period_end?: string | null;
  team_id?: string | null;
  seats?: number;
  granted_hours?: number;
  used_hours?: number;
  credits_used?: number;
  remaining_hours?: number;
  members?: CookieBotUsageMember[];
  profiles?: CookieBotUsageProfile[];
}

export interface BatchRunResult {
  profile_id: string;
  ok: boolean;
  remote_debugging_port?: number | null;
  error?: string | null;
}

export interface BatchRunResponse {
  results: BatchRunResult[];
}

export interface BatchStopResult {
  profile_id: string;
  ok: boolean;
  error?: string | null;
}

export interface BatchStopResponse {
  results: BatchStopResult[];
}

/** One profile, one proxy. The distribution applies exactly these pairs. */
export interface ProxyPair {
  profile_id: string;
  proxy_id: string;
}

export interface ProxyAssignmentResult {
  profile_id: string;
  proxy_id: string;
  ok: boolean;
  /** A `{"code": ...}` payload when `ok` is false, otherwise null. */
  error?: string | null;
}

export interface DistributeProxiesResponse {
  results: ProxyAssignmentResult[];
}

export interface ImportCookiesResponse {
  cookies_imported: number;
  cookies_replaced: number;
  errors: string[];
}

export interface ImportProxiesResponse {
  imported_count: number;
  skipped_count: number;
  errors: string[];
  proxies: ApiProxyResponse[];
}

export interface DetectedProfile {
  browser: string;
  mapped_browser: string;
  name: string;
  path: string;
  description: string;
}

export interface DetectedProfilesResponse {
  profiles: DetectedProfile[];
  total: number;
}

export interface ImportProfileItem {
  source_path: string;
  /**
   * The source browser family (`chromium`, `brave`, `edge`, ...). Load-bearing:
   * it picks which keychain entry unlocks the source's cookies and passwords.
   */
  browser_type?: string;
  new_profile_name: string;
  proxy_id?: string | null;
  vpn_id?: string | null;
  allow_running?: boolean | null;
}

export interface ProfileImportItemResult {
  name: string;
  source_path: string;
  /** `"imported"` | `"skipped"` | `"failed"`. */
  status: string;
  profile_id?: string | null;
  error?: string | null;
  report?: Record<string, unknown> | null;
}

export interface ProfileImportBatchResult {
  imported_count: number;
  skipped_count: number;
  failed_count: number;
  results: ProfileImportItemResult[];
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
  last_sync?: number | null;
  version?: string | null;
  description?: string | null;
  author?: string | null;
  homepage_url?: string | null;
  /** `archive` or `unpacked`. */
  source_kind: string;
  /** Set when the extension is loaded from a folder in place. Never synced. */
  linked_path?: string | null;
}

export interface ExtensionGroup {
  id: string;
  name: string;
  extension_ids: string[];
  created_at: number;
  updated_at: number;
  sync_enabled?: boolean;
  last_sync?: number | null;
}

export interface LocatorAttribute {
  name: string;
  value: string;
}

/**
 * How an element is named without a CSS selector.
 *
 * At least one property must be set. Keys are the browser's own camelCase; the
 * app also accepts `name_contains` and `text_contains` on input, but a locator
 * handed back by `agentPick` uses the spellings below, so reusing one verbatim
 * is the reliable path.
 */
export interface LocatorDescription {
  /** AX role token, matched case- and separator-insensitively. */
  role?: string;
  /** Computed accessible name, exact after whitespace collapse. */
  name?: string;
  nameContains?: string;
  /** Visible text content, from the live layout. */
  text?: string;
  textContains?: string;
  attributes?: LocatorAttribute[];
}

export interface LocatorBounds {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface LocatorCandidate {
  /** Absent on the fallback engine, which has no DOM agent behind it. */
  backendNodeId?: number;
  role: string;
  name: string;
  text: string;
  /** Omitted, never blanked, for a control the page marked protected. */
  value?: string;
  url?: string;
  /** Identifier for the node's structural position. */
  signature: string;
  attributes?: LocatorAttribute[];
  bounds: LocatorBounds;
}

export interface LocatorResolution {
  backendNodeId?: number;
  /** Always 1: present so a caller can assert it rather than infer it. */
  matchCount: number;
  match: LocatorCandidate;
  locator: LocatorDescription;
  engine: Engine;
}

export interface PerceptionNode {
  /** Short, stable, frame-qualified handle. */
  id: string;
  frameId: string;
  role: string;
  x: number;
  y: number;
  width: number;
  height: number;
  inViewport: boolean;
  visible: boolean;
  focused: boolean;
  disabled: boolean;
  parentId?: string;
  name?: string;
  text?: string;
  value?: string;
  /** `"true"`, `"false"` or `"mixed"`; absent for anything not checkable. */
  checked?: string;
  expanded?: boolean;
  scrollable?: boolean;
  scrollContainerId?: string;
}

export interface PerceptionFrame {
  frameId: string;
  url: string;
  crossOrigin: boolean;
  parentFrameId?: string;
}

export interface PerceptionStats {
  totalNodes: number;
  returnedNodes: number;
  bytes: number;
  elapsedMs: number;
  framesVisited: number;
  /** Frames that did not answer in time. */
  framesFailed: number;
  /** Frames cut short by the node or time limit. */
  framesTruncated: number;
}

export interface PerceptionPage {
  snapshotId: string;
  nodes: PerceptionNode[];
  frames: PerceptionFrame[];
  /** Readable text for exactly the nodes returned. */
  text: string;
  truncated: boolean;
  stats: PerceptionStats;
  /** Present when `truncated`: pass it back to continue. */
  cursor?: string;
  engine: Engine;
}

export interface ExtractionField {
  /** The key this column appears under in each row's values. */
  key: string;
  /** Evaluated inside each container; the first match wins. */
  locator: LocatorDescription;
  /** `"text"`, `"attribute"` or `"link"`. */
  source: string;
  /** Required when `source` is `"attribute"`. */
  attribute?: string;
}

export interface ExtractionRow {
  /** Global across pages. */
  index: number;
  /** Zero-based page this row came from. */
  page: number;
  values: Record<string, unknown>;
}

export interface Extraction {
  rows: ExtractionRow[];
  rowCount: number;
  pageCount: number;
  byteSize: number;
  truncated: boolean;
  /**
   * `complete` | `no-container` | `no-next` | `page-cap` | `row-cap` |
   * `byte-cap` | `time-budget`. A missing container is `no-container`, not an
   * error.
   */
  stopReason: string;
  engine: Engine;
}

export interface PickedElement {
  backendNodeId: number;
  /** The smallest description that still resolves to this node. */
  locator: LocatorDescription;
  matchCount: number;
  node: LocatorCandidate;
  engine: Engine;
}

/** A tab that a click opened. */
export interface OpenedTab {
  tab_id: string;
  /** Empty until the tab loads something. */
  url: string;
}

/** What a click did. Note the snake_case body and the `match` key. */
export interface AgentClick {
  clicked: boolean;
  match: LocatorCandidate;
  engine: Engine;
  /** Whether a page load followed the click. */
  navigated: boolean;
  /** Absent when the click opened no tab. */
  opened_tabs?: OpenedTab[];
}

/** What a typing call did. */
export interface AgentTyping {
  typed: boolean;
  characters: number;
  /** Absent on the fallback engine, which does not count its own mistypes. */
  corrections?: number;
  duration_ms: number;
  engine: Engine;
  match: LocatorCandidate;
  /**
   * The field was read back and holds the text. False for a field whose value
   * is not the typed text (a date or colour picker), and when the page
   * navigated; a field that does not hold the text fails with
   * `TYPE_NOT_APPLIED`.
   */
  verified: boolean;
  /**
   * How the text reached the field: the browser's own keyboard, key events
   * (after that keyboard did not reach a background tab), or all at once.
   */
  typed_with: "browser_keyboard" | "key_events" | "inserted";
  /**
   * The page navigated or reloaded once the keys were sent (a submit on
   * Enter), so the field was not read back.
   */
  navigated: boolean;
}

/** What a press and hold did. Note the snake_case body and the `match` key. */
export interface AgentHold {
  held: boolean;
  /** The element a locator settled on. Absent when a selector named it. */
  match?: LocatorCandidate;
  engine: Engine;
  /** Whether a page load followed the release. */
  navigated: boolean;
  button: string;
  /** How long the button was down, in milliseconds. */
  held_ms: number;
}

/** A native dialog (alert, confirm, prompt, "leave this page?") open on a page. */
export interface OpenDialog {
  /** `alert`, `confirm`, `prompt` or `beforeunload`. */
  type: string;
  message: string;
  /** The text a prompt puts in its field. */
  default_prompt: string;
  /** The page that opened it. */
  url: string;
}

/** Whether a native dialog holds the page. */
export interface PageDialog {
  /**
   * True while a dialog holds the page, false when none does, null when the
   * page answers nothing and no dialog was seen opening on it.
   */
  open: boolean | null;
  dialog?: OpenDialog;
  /** False when the page answers nothing. A navigation ends that. */
  page_responding?: boolean;
  note?: string;
}

/** What answering a dialog did. */
export interface AgentDialogAnswer {
  accepted: boolean;
  /** The dialog that was answered. */
  dialog: OpenDialog;
  /** A dialog the page opened in answer. It holds the page now. */
  next?: OpenDialog;
}

/** A task given to Donut's own agent, as it starts. */
/** A browser or an MCP credential that may use this computer, or waits. */
export interface AccessEntry {
  id: string;
  who: "browser" | "computer" | "agent";
  name: string;
  /** Unix seconds: when it was let in, or since when it waits. */
  since: number;
  /** Unix seconds. Null while it waits. */
  used_at?: number | null;
}

export interface Access {
  allowed: AccessEntry[];
  waiting: AccessEntry[];
  /** What another device made. It runs here after a yes. */
  plans: {
    id: string;
    kind: "routine" | "recipe" | "schedule";
    content: Record<string, unknown>;
  }[];
  /** `code` goes into Donut on a computer that has the synced tasks. */
  tasks: { state: "open" | "locked" | "replaced"; code?: string | null };
}

export interface AccessEntered {
  who: AccessEntry["who"];
  name?: string | null;
}

export interface AgentTaskStarted {
  task_id: string;
  state: string;
  /** How many profiles it works in. */
  profiles: number;
  most_credits?: number;
  next: string;
}

/** The task's result in one profile. The values come from web pages. */
export interface AgentTaskRow {
  profile_id: string;
  name?: string;
  /** queued, starting, running, paused, waiting, done, failed, stopped, no_credits or most_credits_reached. */
  state: string;
  credits: number;
  /** What the agent does now, while it works. */
  step?: string;
  /** The columns you asked for. */
  data?: Record<string, string | number | boolean | null>;
  /** The answer in words, for a task without columns. */
  answer?: string;
  error?: string;
  /** The steps or credits ran out: the values are not complete. */
  partial?: boolean;
  /** steps, credits_set, no_credits or actions. */
  partial_reason?: string;
}

/** An open question of one profile. */
export interface AgentTaskQuestion {
  profile_id: string;
  question_id: string;
  kind: "question" | "approval";
  text: string;
  /** `person`: only the person in the app can approve this. */
  answered_by: "you" | "person";
  /** What the action does: post, message, payment, delete, account, ... */
  effect?: string;
  /** The whole text that goes out. */
  content?: string;
  /** The name of the button, and the site. */
  control?: string;
  host?: string;
}

export interface AgentTask {
  task_id: string;
  state: "running" | "waiting" | "paused" | "finished";
  summary: string;
  credits_used: number;
  most_credits?: number;
  profiles: AgentTaskRow[];
  waiting?: AgentTaskQuestion[];
  next?: string;
  next_cursor?: string;
  note: string;
}

export interface AgentTaskSummary {
  task_id: string;
  /** The first words of the task. */
  task: string;
  state: AgentTask["state"];
  summary: string;
  started_at: string | null;
  given_by?: string;
}

export interface AgentTaskAnswered {
  task_id: string;
  profile_id: string;
  answered: boolean;
}

export interface AgentTaskStopped {
  task_id: string;
  state: "stopping" | "finished";
  next: string;
}
