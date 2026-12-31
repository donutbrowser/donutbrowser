"""Response shapes, spelled exactly the way the local API sends them.

Every entry here mirrors a ``ToSchema`` struct in ``src-tauri`` field for field.
A Rust ``Option<T>`` becomes a key that may be absent, expressed with the
``total=False`` half of each pair of classes, so ``dict.get`` is the honest way
to read one.

Two spellings live side by side because the app sends both. Most bodies are
snake_case; the browser-facing agent types (``LocatorDescription``,
``LocatorCandidate``, ``PerceptionPage`` and friends) carry the browser's own
camelCase, because they are handed through from the browser rather than
restated. ``AgentClick``, ``AgentHold`` and ``AgentTyping`` are the exceptions
inside the agent surface: they are snake_case with a single ``match`` key. The types below
follow the wire rather than tidying it, so a value read from one call can be
passed straight into the next.
"""

from __future__ import annotations

from typing import Any, Dict, List, Optional, TypedDict

__all__ = [
    "Access",
    "AccessEntered",
    "AccessEntry",
    "AgentClick",
    "AgentDialogAnswer",
    "AgentHold",
    "AgentTask",
    "AgentTaskAnswered",
    "AgentTaskColumn",
    "AgentTaskList",
    "AgentTaskQuestion",
    "AgentTaskRow",
    "AgentTaskStarted",
    "AgentTaskStopped",
    "AgentTaskSummary",
    "AgentTyping",
    "ApiBulkCreateResponse",
    "ApiGroupResponse",
    "ApiProfile",
    "ApiProfileFingerprintResponse",
    "ApiProfileResponse",
    "ApiProfilesResponse",
    "ApiProxyResponse",
    "ApiRemoteSessionsResponse",
    "ApiStatusResponse",
    "ApiVpnExportResponse",
    "ApiVpnResponse",
    "BatchRunResponse",
    "BatchRunResult",
    "BatchStopResponse",
    "BatchStopResult",
    "BulkEditResponse",
    "CookieBotConflict",
    "CookieBotConflictCheck",
    "CookieBotPreset",
    "CookieBotPresetList",
    "CookieBotRun",
    "CookieBotRunPage",
    "CookieBotRunStarted",
    "CookieBotSchedule",
    "CookieBotScheduleDeleted",
    "CookieBotScheduleList",
    "CookieBotScheduleSaved",
    "CookieBotSlot",
    "CookieBotUsage",
    "CookieBotUsageMember",
    "CookieBotUsageProfile",
    "Credits",
    "DetectedProfile",
    "DetectedProfilesResponse",
    "DistributeProxiesResponse",
    "DownloadBrowserResponse",
    "Extension",
    "ExtensionGroup",
    "Extraction",
    "ExtractionField",
    "ExtractionRow",
    "ImportCookiesResponse",
    "ImportProfileItem",
    "ImportProxiesResponse",
    "LocatorAttribute",
    "LocatorBounds",
    "LocatorCandidate",
    "LocatorDescription",
    "LocatorResolution",
    "MonthCredits",
    "OpenDialog",
    "OpenedTab",
    "OriginStorage",
    "PageDialog",
    "PerceptionFrame",
    "PerceptionNode",
    "PerceptionPage",
    "PerceptionStats",
    "PickedElement",
    "ProfileImportBatchResult",
    "ProfileImportItemResult",
    "ProfilePatch",
    "ProfileTemplate",
    "ProxyAssignmentResult",
    "ProxyPair",
    "RemoteHoursBreakdown",
    "RemoteHoursMember",
    "RemoteHoursQuota",
    "RemoteSessionState",
    "RotationResult",
    "RunProfileResponse",
    "RunRemoteResponse",
    "SetCloudSyncResponse",
    "StopRemoteResponse",
    "StorageItem",
    "StorageState",
    "StorageStateImport",
    "SyncedTasks",
    "TemplateSettings",
    "WaitingPlan",
    "GiftCredits",
    "WeekCredits",
]

# The app's own JSON for a proxy's settings. Declared `Object` in the OpenAPI
# document rather than a struct, so it is passed through untouched.
ProxySettings = Dict[str, Any]

# A Wayfern fingerprint/config blob. Also declared `Object` in the document.
WayfernConfig = Dict[str, Any]


class _ApiProfileRequired(TypedDict):
    id: str
    name: str
    browser: str
    version: str
    release_type: str
    tags: List[str]
    is_running: bool
    proxy_bypass_rules: List[str]
    start_urls: List[str]
    ephemeral: bool
    temporary: bool
    clear_on_close: bool
    sync_mode: str
    cloud_sync_enabled: bool
    is_cross_os: bool


class ApiProfile(_ApiProfileRequired, total=False):
    #: Markdown subset: ``**bold**``, ``*italic*``, links, line breaks and
    #: ``- `` bullet lists.
    note: Optional[str]
    #: ``star``, ``flag``, ``alert``, ``check``, ``clock``, ``dollar``,
    #: ``lock``, ``user``, ``bug``, ``heart``, ``fire``, ``pin``,
    #: ``bookmark``, ``key``, ``mail``, ``phone``, ``cart``, ``ban``, ``zap``
    #: or ``info``.
    note_icon: Optional[str]
    #: ``primary``, ``success``, ``warning``, ``destructive`` or ``chart-1``
    #: to ``chart-5``.
    note_color: Optional[str]
    proxy_id: str
    launch_hook: str
    process_id: int
    last_launch: int
    group_id: str
    vpn_id: str
    dns_server: str
    status_id: str
    extension_group_id: str
    host_os: str
    fingerprint_os: str


class ApiProfilesResponse(TypedDict):
    profiles: List[ApiProfile]
    total: int


class ApiProfileResponse(TypedDict):
    profile: ApiProfile


class ApiProfileFingerprintResponse(TypedDict, total=False):
    #: The device the profile presents, as a JSON-encoded object: the shape
    #: ``wayfern_config.fingerprint`` takes on create. ``None`` when there is
    #: none to show.
    fingerprint: Optional[str]


class ApiGroupResponse(TypedDict):
    id: str
    name: str
    profile_count: int


class ApiStatusResponse(TypedDict):
    """A named, colored label for where a profile's account stands."""

    id: str
    name: str
    color: str


class ProfilePatch(TypedDict, total=False):
    """One change applied to many profiles by ``bulk_edit_profiles``.

    A key left out keeps that field as it is. For the fields typed
    ``Optional``, an explicit ``None`` (JSON ``null``) clears the field, so
    the patch is sent exactly as given. An unknown key is refused with 400.
    """

    status_id: Optional[str]
    tags_add: List[str]
    tags_remove: List[str]
    note: Optional[str]
    note_icon: Optional[str]
    note_color: Optional[str]
    group_id: Optional[str]
    extension_group_id: Optional[str]
    dns_blocklist: Optional[str]
    dns_server: Optional[str]
    proxy_bypass_rules: List[str]
    start_urls: List[str]
    launch_hook: Optional[str]
    clear_on_close: bool
    randomize_fingerprint_on_launch: bool
    webrtc_mode: Optional[str]
    block_images: bool
    block_webgl: bool
    restore_session: bool
    new_device: bool


class BulkEditResponse(TypedDict):
    changed: int


class TemplateSettings(TypedDict, total=False):
    """What every profile made from a template starts with.

    A key left out is empty. ``proxy_ids``, when not empty, wins over
    ``proxy_id`` and spreads new profiles across those proxies in turn.
    """

    name_prefix: Optional[str]
    proxy_id: Optional[str]
    vpn_id: Optional[str]
    proxy_ids: List[str]
    group_id: Optional[str]
    tags: List[str]
    status_id: Optional[str]
    note: Optional[str]
    extension_group_id: Optional[str]
    dns_blocklist: Optional[str]
    dns_server: Optional[str]
    proxy_bypass_rules: List[str]
    start_urls: List[str]
    launch_hook: Optional[str]
    ephemeral: bool
    clear_on_close: bool
    wayfern_config: Optional[WayfernConfig]


class ProfileTemplate(TypedDict):
    id: str
    name: str
    settings: TemplateSettings
    position: int
    updated_at: int


class _ApiBulkCreateResponseRequired(TypedDict):
    profiles: List[ApiProfile]


class ApiBulkCreateResponse(_ApiBulkCreateResponseRequired, total=False):
    """``error`` is a ``{"code": ...}`` payload when creation stopped early."""

    error: str


class StorageItem(TypedDict):
    name: str
    value: str


class _OriginStorageRequired(TypedDict):
    origin: str


class OriginStorage(_OriginStorageRequired, total=False):
    # Playwright's own spelling.
    localStorage: List[StorageItem]


class StorageState(TypedDict, total=False):
    """Playwright's ``storageState``: cookies and each origin's Local Storage.

    Each cookie is Playwright's own object (``name``, ``value``, ``domain``,
    ``path``, ``expires``, ``httpOnly``, ``secure``, ``sameSite``), passed
    through untouched.
    """

    cookies: List[Dict[str, Any]]
    origins: List[OriginStorage]


class StorageStateImport(TypedDict):
    origins: int
    items: int
    cookies_imported: int
    cookies_replaced: int
    cookie_errors: List[str]


class _ApiProxyResponseRequired(TypedDict):
    id: str
    name: str
    proxy_settings: ProxySettings


class ApiProxyResponse(_ApiProxyResponseRequired, total=False):
    rotation_url: str
    via_proxy_id: str


class _RotationResultRequired(TypedDict):
    proxy_id: str
    elapsed_ms: int


class RotationResult(_RotationResultRequired, total=False):
    """``status`` is the provider's HTTP status, when it answered."""

    status: int
    error: str


class _ApiVpnRequired(TypedDict):
    id: str
    name: str
    vpn_type: str
    created_at: int


class ApiVpnResponse(_ApiVpnRequired, total=False):
    last_used: int


class ApiVpnExportResponse(TypedDict):
    id: str
    name: str
    vpn_type: str
    config_data: str


class DownloadBrowserResponse(TypedDict):
    browser: str
    version: str
    status: str


class _RunProfileResponseRequired(TypedDict):
    profile_id: str
    remote_debugging_port: int
    headless: bool


class RunProfileResponse(_RunProfileResponseRequired, total=False):
    #: True when the profile was already running and was taken over as it is,
    #: with no restart. Older apps omit it.
    attached: bool


class RunRemoteResponse(TypedDict):
    profile_id: str
    session_id: str
    platform: str
    status: str


class _StopRemoteRequired(TypedDict):
    session_id: str
    status: str
    billed_seconds: int


class StopRemoteResponse(_StopRemoteRequired, total=False):
    credits_used: float


class _SetCloudSyncRequired(TypedDict):
    profile_id: str
    mode: str
    remote_launchable: bool


class SetCloudSyncResponse(_SetCloudSyncRequired, total=False):
    remote_blocked_reason: str


class _RemoteSessionStateRequired(TypedDict):
    session_id: str
    state: str


class RemoteSessionState(_RemoteSessionStateRequired, total=False):
    profile_id: str
    platform: str
    cdp_ready: bool
    kind: str
    run_id: str
    team_id: str
    started_at: str
    ended_at: str
    close_reason: str
    billed_seconds: int
    credits_used: float


class ApiRemoteSessionsResponse(TypedDict):
    sessions: List[RemoteSessionState]


class MonthCredits(TypedDict):
    granted: float
    used: float
    left: float
    resets_at: Optional[str]


class GiftCredits(TypedDict):
    left: float
    ends_at: str


class WeekCredits(TypedDict):
    weekly: float
    left: float
    resets_at: Optional[str]
    state: str


class Credits(TypedDict):
    """The account's credits.

    ``left`` is the monthly ones and ``extra``. ``extra`` is the gift and the
    bought ones together, and ``gift`` is the part of it that ends.
    """

    plan: str
    unlimited: bool
    left: float
    monthly: MonthCredits
    extra: float
    gift: Optional[GiftCredits]
    free: Optional[WeekCredits]
    cloud_browser_hour: float


class RemoteHoursBreakdown(TypedDict, total=False):
    interactive_hours: float
    bot_hours: float


class _RemoteHoursMemberRequired(TypedDict):
    user_id: str
    email: str


class RemoteHoursMember(_RemoteHoursMemberRequired, total=False):
    role: str
    used_hours: float
    interactive_hours: float
    bot_hours: float


class _RemoteHoursQuotaRequired(TypedDict):
    granted_hours: float
    remaining_hours: float


class RemoteHoursQuota(_RemoteHoursQuotaRequired, total=False):
    used_hours: float
    period_start: str
    period_end: str
    scope: str
    team_id: str
    seats: int
    per_seat_hours: float
    breakdown: RemoteHoursBreakdown
    members: List[RemoteHoursMember]
    credits: Optional[Credits]


class CookieBotSlot(TypedDict, total=False):
    run_at_minute: int
    days_mask: int


class _CookieBotScheduleRequired(TypedDict):
    profile_id: str
    profile_name: str
    platform: str
    enabled: bool
    run_at_minute: int
    days_mask: int
    timezone: str
    preset: str
    max_minutes: int


class CookieBotSchedule(_CookieBotScheduleRequired, total=False):
    slots: List[CookieBotSlot]
    template_id: str
    sites: List[str]
    jitter_seconds: int
    sync_enabled: bool
    encrypted_sync: bool
    has_proxy: bool
    proxy_remote_reachable: bool
    touch_fingerprint: bool
    sticky_exit: bool
    profile_state_at: str
    blocked_by: str
    next_run_at: str
    last_run_at: str
    last_run_id: str
    owner_user_id: str
    owner_email: str
    updated_at: str


class CookieBotScheduleList(TypedDict, total=False):
    schedules: List[CookieBotSchedule]
    team_id: str
    scope: str


class _CookieBotConflictRequired(TypedDict):
    user_id: str
    email: str
    run_at_minute: int
    timezone: str
    days_mask: int
    enabled: bool


class CookieBotConflict(_CookieBotConflictRequired, total=False):
    overlaps: bool


class _CookieBotScheduleSavedRequired(TypedDict):
    schedule: CookieBotSchedule


class CookieBotScheduleSaved(_CookieBotScheduleSavedRequired, total=False):
    conflicts: List[CookieBotConflict]


class _CookieBotConflictCheckRequired(TypedDict):
    profile_id: str


class CookieBotConflictCheck(_CookieBotConflictCheckRequired, total=False):
    conflicts: List[CookieBotConflict]


class CookieBotScheduleDeleted(TypedDict):
    profile_id: str
    deleted: bool


class _CookieBotRunRequired(TypedDict):
    id: str
    profile_id: str
    trigger: str
    status: str
    scheduled_for: str


class CookieBotRun(_CookieBotRunRequired, total=False):
    profile_name: str
    user_id: str
    email: str
    team_id: str
    dispatch_after: str
    started_at: str
    ended_at: str
    max_minutes: int
    chunks_total: int
    chunk_index: int
    sites_total: int
    sites_visited: int
    sites_failed: int
    consent_dismissed: int
    billed_seconds: int
    outcome_code: str
    session_id: str


class CookieBotRunPage(TypedDict, total=False):
    runs: List[CookieBotRun]
    next_before: str


class _CookieBotRunStartedRequired(TypedDict):
    run: CookieBotRun


class CookieBotRunStarted(_CookieBotRunStartedRequired, total=False):
    session_id: str


class _CookieBotPresetRequired(TypedDict):
    id: str


class CookieBotPreset(_CookieBotPresetRequired, total=False):
    typical_minutes: int
    recommended: bool
    name: str
    description: str


class CookieBotPresetList(TypedDict, total=False):
    presets: List[CookieBotPreset]
    default_preset: str
    # `templates` and `limits` are whatever the server publishes; the app
    # forwards them without narrowing, so neither is spelled out here.
    templates: List[Dict[str, Any]]
    limits: Dict[str, Any]


class _CookieBotUsageMemberRequired(TypedDict):
    user_id: str
    email: str


class CookieBotUsageMember(_CookieBotUsageMemberRequired, total=False):
    role: str
    interactive_hours: float
    bot_hours: float
    used_hours: float
    credits_used: float
    sessions: int
    bot_runs: int
    bot_runs_failed: int


class _CookieBotUsageProfileRequired(TypedDict):
    profile_id: str


class CookieBotUsageProfile(_CookieBotUsageProfileRequired, total=False):
    profile_name: str
    owner_email: str
    bot_hours: float
    credits_used: float
    runs: int
    runs_failed: int
    last_run_at: str
    last_status: str


class _CookieBotUsageRequired(TypedDict):
    period: str


class CookieBotUsage(_CookieBotUsageRequired, total=False):
    period_start: str
    period_end: str
    team_id: str
    seats: int
    granted_hours: float
    used_hours: float
    credits_used: float
    remaining_hours: float
    members: List[CookieBotUsageMember]
    profiles: List[CookieBotUsageProfile]


class _BatchRunResultRequired(TypedDict):
    profile_id: str
    ok: bool


class BatchRunResult(_BatchRunResultRequired, total=False):
    remote_debugging_port: int
    error: str


class BatchRunResponse(TypedDict):
    results: List[BatchRunResult]


class _BatchStopResultRequired(TypedDict):
    profile_id: str
    ok: bool


class BatchStopResult(_BatchStopResultRequired, total=False):
    error: str


class BatchStopResponse(TypedDict):
    results: List[BatchStopResult]


class _ProxyAssignmentResultRequired(TypedDict):
    profile_id: str
    proxy_id: str
    ok: bool


class ProxyAssignmentResult(_ProxyAssignmentResultRequired, total=False):
    """``error`` is a ``{"code": ...}`` payload when ``ok`` is false."""

    error: str


class ProxyPair(TypedDict):
    """One profile, one proxy. The distribution applies exactly these pairs."""

    profile_id: str
    proxy_id: str


class DistributeProxiesResponse(TypedDict):
    results: List[ProxyAssignmentResult]


class ImportCookiesResponse(TypedDict):
    cookies_imported: int
    cookies_replaced: int
    errors: List[str]


class ImportProxiesResponse(TypedDict):
    imported_count: int
    skipped_count: int
    errors: List[str]
    proxies: List[ApiProxyResponse]


class DetectedProfile(TypedDict):
    browser: str
    mapped_browser: str
    name: str
    path: str
    description: str


class DetectedProfilesResponse(TypedDict):
    profiles: List[DetectedProfile]
    total: int


class _ImportProfileItemRequired(TypedDict):
    source_path: str
    new_profile_name: str


class ImportProfileItem(_ImportProfileItemRequired, total=False):
    """One item of ``import_profiles``.

    ``browser_type`` defaults to the app's own default when absent, and it is
    load-bearing: it picks which keychain entry unlocks the source's cookies
    and passwords.
    """

    browser_type: str
    proxy_id: str
    vpn_id: str
    allow_running: bool


class _ProfileImportItemResultRequired(TypedDict):
    name: str
    source_path: str
    status: str


class ProfileImportItemResult(_ProfileImportItemResultRequired, total=False):
    profile_id: str
    error: str
    report: Dict[str, Any]


class ProfileImportBatchResult(TypedDict):
    imported_count: int
    skipped_count: int
    failed_count: int
    results: List[ProfileImportItemResult]


class _ExtensionRequired(TypedDict):
    id: str
    name: str
    file_name: str
    file_type: str
    browser_compatibility: List[str]
    created_at: int
    updated_at: int
    source_kind: str


class Extension(_ExtensionRequired, total=False):
    manifest_name: str
    sync_enabled: bool
    last_sync: int
    version: str
    description: str
    author: str
    homepage_url: str
    linked_path: str


class _ExtensionGroupRequired(TypedDict):
    id: str
    name: str
    extension_ids: List[str]
    created_at: int
    updated_at: int


class ExtensionGroup(_ExtensionGroupRequired, total=False):
    sync_enabled: bool
    last_sync: int


class LocatorAttribute(TypedDict):
    name: str
    value: str


class LocatorDescription(TypedDict, total=False):
    """How an element is named without a CSS selector.

    At least one key must be set. Keys are the browser's own camelCase; the
    app also accepts ``name_contains`` and ``text_contains`` on input, but a
    locator handed back by ``agent_pick`` uses the spellings below, so reusing
    one verbatim is the reliable path.
    """

    role: str
    name: str
    nameContains: str
    text: str
    textContains: str
    attributes: List[LocatorAttribute]


class LocatorBounds(TypedDict):
    x: float
    y: float
    width: float
    height: float


class _LocatorCandidateRequired(TypedDict):
    role: str
    name: str
    text: str
    signature: str
    bounds: LocatorBounds


class LocatorCandidate(_LocatorCandidateRequired, total=False):
    backendNodeId: int
    value: str
    url: str
    attributes: List[LocatorAttribute]


class _LocatorResolutionRequired(TypedDict):
    matchCount: int
    # `match` is the key the app sends. It is a soft keyword in Python, so it
    # is spelled here exactly as it arrives.
    match: LocatorCandidate
    locator: LocatorDescription
    engine: str


class LocatorResolution(_LocatorResolutionRequired, total=False):
    backendNodeId: int


class _PerceptionNodeRequired(TypedDict):
    id: str
    frameId: str
    role: str
    x: float
    y: float
    width: float
    height: float
    inViewport: bool
    visible: bool
    focused: bool
    disabled: bool


class PerceptionNode(_PerceptionNodeRequired, total=False):
    parentId: str
    name: str
    text: str
    value: str
    checked: str
    expanded: bool
    scrollable: bool
    scrollContainerId: str


class _PerceptionFrameRequired(TypedDict):
    frameId: str
    url: str
    crossOrigin: bool


class PerceptionFrame(_PerceptionFrameRequired, total=False):
    parentFrameId: str


class PerceptionStats(TypedDict):
    totalNodes: int
    returnedNodes: int
    bytes: int
    elapsedMs: int
    framesVisited: int
    framesFailed: int
    framesTruncated: int


class _PerceptionPageRequired(TypedDict):
    snapshotId: str
    nodes: List[PerceptionNode]
    frames: List[PerceptionFrame]
    text: str
    truncated: bool
    stats: PerceptionStats
    engine: str


class PerceptionPage(_PerceptionPageRequired, total=False):
    cursor: str


class _ExtractionFieldRequired(TypedDict):
    key: str
    locator: LocatorDescription
    source: str


class ExtractionField(_ExtractionFieldRequired, total=False):
    """One output column. ``attribute`` is required when ``source`` is ``"attribute"``."""

    attribute: str


class ExtractionRow(TypedDict):
    index: int
    page: int
    values: Dict[str, Any]


class Extraction(TypedDict):
    rows: List[ExtractionRow]
    rowCount: int
    pageCount: int
    byteSize: int
    truncated: bool
    stopReason: str
    engine: str


class PickedElement(TypedDict):
    backendNodeId: int
    locator: LocatorDescription
    matchCount: int
    node: LocatorCandidate
    engine: str


class OpenedTab(TypedDict):
    """A tab that a click opened. ``url`` is empty until it loads something."""

    tab_id: str
    url: str


class _AgentClickRequired(TypedDict):
    clicked: bool
    match: LocatorCandidate
    engine: str
    navigated: bool


class AgentClick(_AgentClickRequired, total=False):
    """What a click did. Note the snake_case body and the ``match`` key.

    ``opened_tabs`` is absent when the click opened no tab.
    """

    opened_tabs: list[OpenedTab]


class _AgentTypingRequired(TypedDict):
    typed: bool
    characters: int
    duration_ms: float
    engine: str
    match: LocatorCandidate
    verified: bool
    typed_with: str
    navigated: bool


class AgentTyping(_AgentTypingRequired, total=False):
    """What a typing call did.

    ``corrections`` is absent on the fallback engine, which does not count its
    own mistypes. ``verified`` is true when the field was read back and holds
    the text; it is false for a field whose value is not the typed text (a
    date or colour picker), and when the page navigated. A field that does not
    hold the text fails with ``TYPE_NOT_APPLIED``. ``typed_with`` is
    ``browser_keyboard``, ``key_events`` (after the browser's keyboard did not
    reach a background tab) or ``inserted``. ``navigated`` is true when the
    page navigated or reloaded once the keys were sent (a submit on Enter), so
    the field was not read back.
    """

    corrections: int


class _AgentHoldRequired(TypedDict):
    held: bool
    engine: str
    navigated: bool
    button: str
    held_ms: int


class AgentHold(_AgentHoldRequired, total=False):
    """What a press and hold did. Note the snake_case body and the ``match`` key.

    ``match`` is the element a locator settled on, absent when a selector named
    it. ``held_ms`` is how long the button was down.
    """

    match: LocatorCandidate


class OpenDialog(TypedDict):
    """A native dialog (alert, confirm, prompt, "leave this page?") on a page.

    ``type`` is ``alert``, ``confirm``, ``prompt`` or ``beforeunload``;
    ``default_prompt`` is the text a prompt puts in its field; ``url`` is the
    page that opened it.
    """

    type: str
    message: str
    default_prompt: str
    url: str


class _PageDialogRequired(TypedDict):
    open: Optional[bool]


class PageDialog(_PageDialogRequired, total=False):
    """Whether a native dialog holds the page.

    ``open`` is true while a dialog holds the page, false when none does, and
    ``None`` when the page answers nothing and no dialog was seen opening on
    it; ``page_responding`` is then false. A navigation ends that.
    """

    dialog: OpenDialog
    page_responding: bool
    note: str


class _AgentDialogAnswerRequired(TypedDict):
    accepted: bool
    dialog: OpenDialog


class AgentDialogAnswer(_AgentDialogAnswerRequired, total=False):
    """What answering a dialog did. ``next`` is a dialog the page opened in
    answer, which holds the page now."""

    next: OpenDialog


class _AccessEntryRequired(TypedDict):
    id: str
    #: ``browser``, ``computer`` or ``agent``.
    who: str
    name: str
    #: Unix seconds: when it was let in, or since when it waits.
    since: int


class AccessEntry(_AccessEntryRequired, total=False):
    #: Unix seconds. ``None`` while it waits.
    used_at: Optional[int]


class WaitingPlan(TypedDict):
    """A routine, recipe or schedule that another device made."""

    id: str
    #: ``routine``, ``recipe`` or ``schedule``.
    kind: str
    content: Dict[str, Any]


class SyncedTasks(TypedDict):
    #: ``open``, ``locked`` or ``replaced``.
    state: str
    #: What to enter on a computer that has the tasks.
    code: Optional[str]


class Access(TypedDict):
    allowed: List[AccessEntry]
    waiting: List[AccessEntry]
    plans: List[WaitingPlan]
    tasks: SyncedTasks


class AccessEntered(TypedDict):
    who: str
    name: Optional[str]


class _AgentTaskColumnRequired(TypedDict):
    name: str


class AgentTaskColumn(_AgentTaskColumnRequired, total=False):
    #: ``text`` (the default), ``number``, ``bool`` or ``url``.
    type: str


class _AgentTaskStartedRequired(TypedDict):
    task_id: str
    state: str
    profiles: int
    next: str


class AgentTaskStarted(_AgentTaskStartedRequired, total=False):
    most_credits: int


class _AgentTaskRowRequired(TypedDict):
    profile_id: str
    state: str
    credits: int


class AgentTaskRow(_AgentTaskRowRequired, total=False):
    """The task's result in one profile. The values come from web pages."""

    name: str
    step: str
    data: Dict[str, Any]
    answer: str
    error: str
    #: Set when the steps or credits ran out: the values are not complete.
    partial: bool
    #: ``steps``, ``credits_set``, ``no_credits`` or ``actions``.
    partial_reason: str


class _AgentTaskQuestionRequired(TypedDict):
    profile_id: str
    question_id: str
    #: ``question`` or ``approval``.
    kind: str
    text: str
    #: ``you``, or ``person`` when only the person in the app can approve.
    answered_by: str


class AgentTaskQuestion(_AgentTaskQuestionRequired, total=False):
    #: What the action does: ``post``, ``message``, ``payment``, ``delete``...
    effect: str
    #: The whole text that goes out.
    content: str
    #: The name of the button, and the site.
    control: str
    host: str


class _AgentTaskRequired(TypedDict):
    task_id: str
    #: ``running``, ``waiting``, ``paused`` or ``finished``.
    state: str
    summary: str
    credits_used: int
    profiles: List[AgentTaskRow]
    note: str


class AgentTask(_AgentTaskRequired, total=False):
    most_credits: int
    waiting: List[AgentTaskQuestion]
    next: str
    next_cursor: str


class _AgentTaskSummaryRequired(TypedDict):
    task_id: str
    task: str
    state: str
    summary: str
    started_at: Optional[str]


class AgentTaskSummary(_AgentTaskSummaryRequired, total=False):
    given_by: str


class AgentTaskList(TypedDict):
    tasks: List[AgentTaskSummary]


class AgentTaskAnswered(TypedDict):
    task_id: str
    profile_id: str
    answered: bool


class AgentTaskStopped(TypedDict):
    task_id: str
    state: str
    next: str
