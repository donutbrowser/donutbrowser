//! Every route, registered once; the OpenAPI document is generated from the
//! same registrations, so a handler cannot be served without being documented.

pub mod api_keys;
pub mod audit_log;
pub mod auth;
pub mod backups;
pub mod dashboard;
pub mod devices;
pub mod ops;
pub mod orgs;
pub mod policies;
pub mod profiles;
pub mod registry;
pub mod sync;
pub mod system;
pub mod updates;
pub mod users;

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::routing::{get, post};
use utoipa::openapi::security::{ApiKey, ApiKeyValue, HttpAuthScheme, HttpBuilder, SecurityScheme};
use utoipa::{Modify, OpenApi};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use utoipa_swagger_ui::SwaggerUi;

use crate::error::{AppError, AppResult};
use crate::middleware::ClientIp;
use crate::ratelimit::now_secs;
use crate::{AppState, middleware};

/// Counts a public (unauthenticated) request against its address.
pub fn limit_ip(
  state: &AppState,
  ip: &ClientIp,
  bucket: &str,
  limit: u64,
  window_secs: u64,
) -> AppResult<()> {
  let key = format!("ip:{bucket}:{}", ip.label());
  state
    .limiter
    .hit(&key, limit, window_secs, now_secs())
    .map(|_| ())
    .map_err(|retry_after_secs| AppError::RateLimited { retry_after_secs })
}

struct SecuritySchemes;

impl Modify for SecuritySchemes {
  fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
    let components = openapi.components.get_or_insert_with(Default::default);
    components.add_security_scheme(
      "bearer",
      SecurityScheme::Http(
        HttpBuilder::new()
          .scheme(HttpAuthScheme::Bearer)
          .bearer_format("JWT access token from /api/v1/auth/login, or an API key")
          .build(),
      ),
    );
    components.add_security_scheme(
      "api_key",
      SecurityScheme::ApiKey(ApiKey::Header(ApiKeyValue::new("X-API-Key"))),
    );
  }
}

#[derive(OpenApi)]
#[openapi(
  info(
    title = "JFT Server API",
    description = "Accounts, organizations, RBAC, quotas, profile registry, audit, backups, update feed and donut-sync tokens for JFT Browser.\n\nErrors: `{ \"error\": { \"code\", \"message\", \"request_id\" } }`. Source code (AGPL-3.0): see `/api/v1/version`.",
    license(name = "AGPL-3.0", url = "https://www.gnu.org/licenses/agpl-3.0.html")
  ),
  modifiers(&SecuritySchemes),
  components(schemas(crate::error::ErrorBody, crate::error::ErrorDetail)),
  tags(
    (name = "ops", description = "Health, readiness, version"),
    (name = "auth", description = "Sign-in, sessions, TOTP, OIDC"),
    (name = "organizations"), (name = "users"), (name = "roles"), (name = "devices"),
    (name = "quotas"), (name = "registry", description = "Groups, tags, templates, network connections"),
    (name = "profiles"), (name = "tasks"), (name = "api-keys"), (name = "audit"),
    (name = "backups"), (name = "updates"), (name = "sync", description = "Tokens for donut-sync"),
    (name = "policies", description = "Organization policies the server enforces"),
    (name = "dashboard", description = "Counts for the admin panel"),
    (name = "system", description = "Server status, metrics and configuration (Super Administrator)")
  )
)]
pub struct ApiDoc;

/// The router without state, and the OpenAPI document it serves.
pub fn api() -> (Router<AppState>, utoipa::openapi::OpenApi) {
  OpenApiRouter::with_openapi(ApiDoc::openapi())
    .routes(routes!(ops::health))
    .routes(routes!(ops::ready))
    .routes(routes!(ops::version))
    .routes(routes!(auth::login))
    .routes(routes!(auth::refresh))
    .routes(routes!(auth::logout))
    .routes(routes!(auth::me))
    .routes(routes!(auth::change_password))
    .routes(routes!(auth::totp_enroll))
    .routes(routes!(auth::totp_verify))
    .routes(routes!(auth::totp_disable))
    .routes(routes!(auth::my_sessions))
    .routes(routes!(auth::revoke_my_session))
    .routes(routes!(auth::oidc_login))
    .routes(routes!(auth::oidc_callback))
    .routes(routes!(orgs::list_orgs, orgs::create_org))
    .routes(routes!(orgs::get_org, orgs::update_org, orgs::delete_org))
    .routes(routes!(orgs::list_quotas, orgs::set_quota))
    .routes(routes!(orgs::delete_quota))
    .routes(routes!(orgs::org_usage))
    .routes(routes!(users::list_users, users::create_user))
    .routes(routes!(
      users::get_user,
      users::update_user,
      users::delete_user
    ))
    .routes(routes!(users::user_sessions))
    .routes(routes!(users::revoke_user_sessions))
    .routes(routes!(users::reset_user_totp))
    .routes(routes!(users::set_user_groups))
    .routes(routes!(users::builtin_roles))
    .routes(routes!(users::permissions))
    .routes(routes!(users::list_roles, users::create_role))
    .routes(routes!(users::update_role, users::delete_role))
    .routes(routes!(devices::list_devices, devices::register_device))
    .routes(routes!(devices::device_heartbeat))
    .routes(routes!(devices::revoke_device))
    .routes(routes!(registry::list_groups, registry::create_group))
    .routes(routes!(registry::update_group, registry::delete_group))
    .routes(routes!(registry::list_tags, registry::create_tag))
    .routes(routes!(registry::delete_tag))
    .routes(routes!(registry::list_templates, registry::create_template))
    .routes(routes!(
      registry::update_template,
      registry::delete_template
    ))
    .routes(routes!(registry::list_network, registry::create_network))
    .routes(routes!(registry::update_network, registry::delete_network))
    .routes(routes!(profiles::list_profiles, profiles::create_profile))
    .routes(routes!(
      profiles::get_profile,
      profiles::update_profile,
      profiles::delete_profile
    ))
    .routes(routes!(profiles::export_profile))
    .routes(routes!(profiles::launch_profile))
    .routes(routes!(profiles::heartbeat_profile))
    .routes(routes!(profiles::stop_profile))
    .routes(routes!(profiles::list_launches))
    .routes(routes!(profiles::list_tasks, profiles::start_task))
    .routes(routes!(profiles::heartbeat_task))
    .routes(routes!(profiles::finish_task))
    .routes(routes!(api_keys::list_my_keys, api_keys::create_key))
    .routes(routes!(api_keys::revoke_my_key))
    .routes(routes!(api_keys::list_org_keys))
    .routes(routes!(api_keys::revoke_org_key))
    .routes(routes!(audit_log::org_audit))
    .routes(routes!(audit_log::server_audit))
    .routes(routes!(backups::list_backups, backups::create_backup))
    .routes(routes!(backups::restore_backup))
    .routes(routes!(updates::list_releases, updates::publish_release))
    .routes(routes!(updates::delete_release))
    .routes(routes!(updates::release_checksums))
    .routes(routes!(updates::check_update))
    .routes(routes!(sync::issue_token))
    .routes(routes!(policies::get_policies, policies::set_policies))
    .routes(routes!(dashboard::dashboard))
    .routes(routes!(system::status))
    .routes(routes!(system::metrics))
    .routes(routes!(system::settings))
    .split_for_parts()
}

pub fn router(state: AppState) -> Router {
  let (api_router, openapi) = api();
  api_router
    .route("/metrics", get(ops::metrics))
    // donut-sync's backend contract; Caddy does not expose these paths.
    .route("/api/auth/internal/team-scope", post(sync::team_scope))
    .route(
      "/api/auth/internal/profile-usage",
      post(sync::profile_usage),
    )
    .merge(SwaggerUi::new("/api/docs").url("/api/v1/openapi.json", openapi))
    .fallback(ops::not_found)
    .method_not_allowed_fallback(ops::method_not_allowed)
    .layer(axum::middleware::from_fn_with_state(
      state.clone(),
      middleware::observe,
    ))
    .layer(DefaultBodyLimit::max(1024 * 1024))
    .with_state(state)
}
