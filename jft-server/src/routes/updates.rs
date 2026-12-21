//! The update feed. Administrators publish releases (URLs, SHA-256 digests and
//! detached signatures made offline by the release pipeline); the server
//! stores them and never signs anything, so no private key lives here.
//!
//! Two read formats:
//! - `GET /api/v1/updates/releases?channel=` returns GitHub-release-shaped JSON,
//!   newest first, which the desktop app's updater reads, with a
//!   `SHA256SUMS.txt` asset in every release.
//! - `GET /api/v1/updates/{channel}/{target}/{arch}?current=` answers like a
//!   Tauri updater endpoint: the newest signed release above `current`, or 204.

use std::collections::{BTreeMap, HashSet};

use axum::Extension;
use axum::Json;
use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::AppState;
use crate::audit::Audit;
use crate::auth::Principal;
use crate::error::{ApiJson, ApiPath, ApiQuery, AppError, AppResult};
use crate::middleware::ClientIp;
use crate::rbac::Permission;
use crate::routes::limit_ip;

pub const CHECKSUMS_ASSET: &str = "SHA256SUMS.txt";
const CHANNELS: [&str; 3] = ["stable", "beta", "nightly"];
const TARGETS: [&str; 3] = ["darwin", "linux", "windows"];
const ARCHES: [&str; 4] = ["x86_64", "aarch64", "i686", "armv7"];

#[derive(Deserialize, ToSchema)]
pub struct AssetInput {
  /// File name as the client sees it, e.g. `JFT.Browser_0.39.0_aarch64.dmg`.
  pub name: String,
  /// Where the file is downloaded from (https).
  pub url: String,
  pub size: i64,
  /// Hex SHA-256 of the file, optionally prefixed `sha256:`.
  pub sha256: String,
  /// darwin, linux or windows: makes the asset eligible for the Tauri-style endpoint.
  pub target: Option<String>,
  /// x86_64, aarch64, i686 or armv7.
  pub arch: Option<String>,
  /// Detached updater signature (e.g. minisign), produced offline.
  pub signature: Option<String>,
}

#[derive(Deserialize, ToSchema)]
pub struct PublishRelease {
  /// stable, beta or nightly.
  pub channel: String,
  /// Semantic version, e.g. `0.39.0`, `0.40.0-beta.1`.
  pub version: String,
  /// Defaults to `v{version}`; required for nightly: `nightly-YYYYMMDD-<hash>`.
  pub tag_name: Option<String>,
  pub name: Option<String>,
  /// Release notes (Markdown).
  pub notes: Option<String>,
  pub published_at: Option<DateTime<Utc>>,
  pub assets: Vec<AssetInput>,
}

#[derive(Serialize, ToSchema)]
pub struct GithubAsset {
  pub name: String,
  pub browser_download_url: String,
  pub size: i64,
  /// `sha256:<hex>`.
  pub digest: String,
}

#[derive(Serialize, ToSchema)]
pub struct GithubRelease {
  pub tag_name: String,
  pub name: String,
  pub body: String,
  pub published_at: String,
  pub prerelease: bool,
  pub assets: Vec<GithubAsset>,
}

#[derive(sqlx::FromRow)]
struct ReleaseRow {
  id: Uuid,
  channel: String,
  version: String,
  tag_name: String,
  name: String,
  notes: String,
  published_at: DateTime<Utc>,
}

#[derive(sqlx::FromRow, Clone)]
struct AssetRow {
  release_id: Uuid,
  name: String,
  url: String,
  size: i64,
  sha256: String,
  target: Option<String>,
  arch: Option<String>,
  signature: Option<String>,
}

fn parse_version(value: &str) -> Option<semver::Version> {
  semver::Version::parse(value.trim().trim_start_matches('v')).ok()
}

/// `nightly-20261221-abc1234` → (20261221, "abc1234").
fn nightly_parts(tag: &str) -> Option<(u32, &str)> {
  let rest = tag.strip_prefix("nightly-")?;
  let (date, hash) = rest.split_once('-')?;
  let valid = date.len() == 8
    && date.bytes().all(|b| b.is_ascii_digit())
    && (7..=40).contains(&hash.len())
    && hash.bytes().all(|b| b.is_ascii_hexdigit());
  valid
    .then(|| (date.parse().ok(), hash))
    .and_then(|(d, h)| Some((d?, h)))
}

fn normalize_sha256(value: &str) -> AppResult<String> {
  let hex = value
    .trim()
    .trim_start_matches("sha256:")
    .to_ascii_lowercase();
  if hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
    Ok(hex)
  } else {
    Err(AppError::validation("sha256 must be 64 hex characters"))
  }
}

fn channel_param(channel: &str) -> AppResult<&'static str> {
  CHANNELS
    .into_iter()
    .find(|c| *c == channel)
    .ok_or_else(|| AppError::validation("channel must be stable, beta or nightly"))
}

/// Which stored channels a client on `channel` is offered.
fn offered(channel: &str) -> &'static [&'static str] {
  match channel {
    "beta" => &["stable", "beta"],
    "nightly" => &["nightly"],
    _ => &["stable"],
  }
}

#[derive(Serialize, ToSchema)]
pub struct PublishedRelease {
  pub id: Uuid,
  pub channel: String,
  pub version: String,
  pub tag_name: String,
  pub assets: usize,
}

#[utoipa::path(post, path = "/api/v1/updates/releases", tag = "updates", security(("bearer" = []), ("api_key" = [])),
  request_body = PublishRelease,
  responses((status = 201, body = PublishedRelease), (status = 403, description = "Needs server.manage", body = crate::error::ErrorBody),
            (status = 409, description = "Tag already published", body = crate::error::ErrorBody),
            (status = 422, body = crate::error::ErrorBody)))]
pub async fn publish_release(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiJson(body): ApiJson<PublishRelease>,
) -> AppResult<(StatusCode, Json<PublishedRelease>)> {
  audit.action("release.publish");
  principal.require(Permission::ServerManage)?;
  let channel = channel_param(&body.channel)?;
  let version = parse_version(&body.version)
    .ok_or_else(|| AppError::validation("version must be a semantic version, e.g. 0.39.0"))?;
  let tag = match channel {
    "nightly" => {
      let tag = body.tag_name.clone().ok_or_else(|| {
        AppError::validation("nightly releases need tag_name nightly-YYYYMMDD-<hash>")
      })?;
      if nightly_parts(&tag).is_none() {
        return Err(AppError::validation(
          "nightly tag_name must look like nightly-20261221-abc1234",
        ));
      }
      tag
    }
    _ => {
      if channel == "stable" && !version.pre.is_empty() {
        return Err(AppError::validation(
          "stable versions have no pre-release part",
        ));
      }
      if channel == "beta" && version.pre.is_empty() {
        return Err(AppError::validation(
          "beta versions need a pre-release part, e.g. 0.40.0-beta.1",
        ));
      }
      let expected = format!("v{version}");
      match &body.tag_name {
        Some(tag) if *tag != expected => {
          return Err(AppError::validation(format!("tag_name must be {expected}")));
        }
        _ => expected,
      }
    }
  };
  if body.assets.is_empty() || body.assets.len() > 100 {
    return Err(AppError::validation("a release has 1 to 100 assets"));
  }
  let mut names = HashSet::new();
  let mut signed_targets = HashSet::new();
  let mut assets = Vec::new();
  for asset in &body.assets {
    let name = asset.name.trim();
    if name.is_empty() || name.len() > 255 || name.contains('/') || name.contains('\\') {
      return Err(AppError::validation(format!("invalid asset name {name}")));
    }
    if !names.insert(name.to_string()) {
      return Err(AppError::validation(format!("duplicate asset {name}")));
    }
    let url = url::Url::parse(&asset.url)
      .map_err(|_| AppError::validation(format!("invalid url for {name}")))?;
    if !matches!(url.scheme(), "https" | "http") {
      return Err(AppError::validation(format!(
        "url of {name} must be http(s)"
      )));
    }
    if asset.size < 0 {
      return Err(AppError::validation("size must be zero or more"));
    }
    let sha256 = normalize_sha256(&asset.sha256)?;
    if asset
      .target
      .as_deref()
      .is_some_and(|t| !TARGETS.contains(&t))
    {
      return Err(AppError::validation(
        "target must be darwin, linux or windows",
      ));
    }
    if asset.arch.as_deref().is_some_and(|a| !ARCHES.contains(&a)) {
      return Err(AppError::validation(
        "arch must be x86_64, aarch64, i686 or armv7",
      ));
    }
    if asset.target.is_some() != asset.arch.is_some() {
      return Err(AppError::validation("give target and arch together"));
    }
    if let (Some(target), Some(arch), Some(signature)) =
      (&asset.target, &asset.arch, &asset.signature)
    {
      if signature.trim().is_empty() || signature.len() > 8192 {
        return Err(AppError::validation("signature must be 1-8192 characters"));
      }
      if !signed_targets.insert((target.clone(), arch.clone())) {
        return Err(AppError::validation(format!(
          "only one signed updater asset per {target}/{arch}"
        )));
      }
    }
    assets.push((name.to_string(), asset, sha256));
  }

  let id = Uuid::new_v4();
  let mut tx = state.db.begin().await?;
  sqlx::query(
    "INSERT INTO releases (id, channel, version, tag_name, name, notes, published_at, created_by) \
     VALUES ($1,$2,$3,$4,$5,$6,$7,$8)",
  )
  .bind(id)
  .bind(channel)
  .bind(version.to_string())
  .bind(&tag)
  .bind(body.name.clone().unwrap_or_else(|| tag.clone()))
  .bind(body.notes.clone().unwrap_or_default())
  .bind(body.published_at.unwrap_or_else(Utc::now))
  .bind(principal.user_id)
  .execute(&mut *tx)
  .await?;
  for (name, asset, sha256) in &assets {
    sqlx::query(
      "INSERT INTO release_assets (id, release_id, name, url, size, sha256, target, arch, signature) \
       VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)",
    )
    .bind(Uuid::new_v4())
    .bind(id)
    .bind(name)
    .bind(&asset.url)
    .bind(asset.size)
    .bind(sha256)
    .bind(&asset.target)
    .bind(&asset.arch)
    .bind(&asset.signature)
    .execute(&mut *tx)
    .await?;
  }
  tx.commit().await?;
  audit
    .target("release", &tag)
    .details(serde_json::json!({ "channel": channel, "version": version.to_string(), "assets": assets.len() }));
  Ok((
    StatusCode::CREATED,
    Json(PublishedRelease {
      id,
      channel: channel.to_string(),
      version: version.to_string(),
      tag_name: tag,
      assets: assets.len(),
    }),
  ))
}

#[utoipa::path(delete, path = "/api/v1/updates/releases/{tag}", tag = "updates", security(("bearer" = []), ("api_key" = [])),
  params(("tag" = String, Path)),
  responses((status = 204, description = "Withdrawn from every feed"), (status = 404, body = crate::error::ErrorBody)))]
pub async fn delete_release(
  State(state): State<AppState>,
  Extension(audit): Extension<Audit>,
  principal: Principal,
  ApiPath(tag): ApiPath<String>,
) -> AppResult<StatusCode> {
  audit.action("release.delete").target("release", &tag);
  principal.require(Permission::ServerManage)?;
  let done = sqlx::query("DELETE FROM releases WHERE tag_name = $1")
    .bind(&tag)
    .execute(&state.db)
    .await?;
  if done.rows_affected() == 0 {
    return Err(AppError::not_found("release"));
  }
  Ok(StatusCode::NO_CONTENT)
}

fn checksums_text(assets: &[AssetRow]) -> String {
  let mut lines: Vec<String> = assets
    .iter()
    .filter(|a| a.name != CHECKSUMS_ASSET)
    .map(|a| format!("{}  {}\n", a.sha256, a.name))
    .collect();
  lines.sort_by(|a, b| a[66..].cmp(&b[66..]));
  lines.concat()
}

async fn releases_with_assets(
  state: &AppState,
  channels: &[&str],
) -> AppResult<Vec<(ReleaseRow, Vec<AssetRow>)>> {
  let channels: Vec<String> = channels.iter().map(|c| c.to_string()).collect();
  let releases: Vec<ReleaseRow> = sqlx::query_as(
    "SELECT id, channel, version, tag_name, name, notes, published_at FROM releases \
     WHERE channel = ANY($1) AND published_at <= now() ORDER BY published_at DESC LIMIT 200",
  )
  .bind(&channels)
  .fetch_all(&state.db)
  .await?;
  let ids: Vec<Uuid> = releases.iter().map(|r| r.id).collect();
  let assets: Vec<AssetRow> = sqlx::query_as(
    "SELECT release_id, name, url, size, sha256, target, arch, signature FROM release_assets \
     WHERE release_id = ANY($1) ORDER BY name",
  )
  .bind(&ids)
  .fetch_all(&state.db)
  .await?;
  let mut by_release: BTreeMap<Uuid, Vec<AssetRow>> = BTreeMap::new();
  for asset in assets {
    by_release.entry(asset.release_id).or_default().push(asset);
  }
  Ok(
    releases
      .into_iter()
      .map(|r| {
        let assets = by_release.remove(&r.id).unwrap_or_default();
        (r, assets)
      })
      .collect(),
  )
}

/// Newest first: by version for stable and beta, by publish time for nightly.
fn sort_newest_first(releases: &mut [(ReleaseRow, Vec<AssetRow>)]) {
  releases.sort_by(|(a, _), (b, _)| {
    if a.channel == "nightly" || b.channel == "nightly" {
      return b.published_at.cmp(&a.published_at);
    }
    match (parse_version(&a.version), parse_version(&b.version)) {
      (Some(va), Some(vb)) => vb.cmp(&va).then(b.published_at.cmp(&a.published_at)),
      _ => b.published_at.cmp(&a.published_at),
    }
  });
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ReleaseListParams {
  /// stable (default), beta or nightly. Beta also lists stable releases.
  pub channel: Option<String>,
}

#[utoipa::path(get, path = "/api/v1/updates/releases", tag = "updates", params(ReleaseListParams),
  responses((status = 200, description = "GitHub-release-shaped list, newest first", body = Vec<GithubRelease>),
            (status = 429, body = crate::error::ErrorBody)))]
pub async fn list_releases(
  State(state): State<AppState>,
  Extension(ip): Extension<ClientIp>,
  ApiQuery(params): ApiQuery<ReleaseListParams>,
) -> AppResult<Json<Vec<GithubRelease>>> {
  limit_ip(
    &state,
    &ip,
    "updates",
    state.config.public_rate_limit_per_minute,
    60,
  )?;
  let channel = channel_param(params.channel.as_deref().unwrap_or("stable"))?;
  let mut releases = releases_with_assets(&state, offered(channel)).await?;
  sort_newest_first(&mut releases);
  let public_url = state.config.public_url.clone();
  let feed = releases
    .into_iter()
    .map(|(release, assets)| {
      let mut out: Vec<GithubAsset> = assets
        .iter()
        .map(|a| GithubAsset {
          name: a.name.clone(),
          browser_download_url: a.url.clone(),
          size: a.size,
          digest: format!("sha256:{}", a.sha256),
        })
        .collect();
      // Without an uploaded SHA256SUMS.txt the server lists the one it derives
      // from the published digests (needs JFT_PUBLIC_URL for an absolute URL).
      if !assets.iter().any(|a| a.name == CHECKSUMS_ASSET)
        && let Some(base) = &public_url
      {
        let text = checksums_text(&assets);
        out.push(GithubAsset {
          name: CHECKSUMS_ASSET.to_string(),
          browser_download_url: format!(
            "{base}/api/v1/updates/releases/{}/{CHECKSUMS_ASSET}",
            release.tag_name
          ),
          size: text.len() as i64,
          digest: format!("sha256:{}", crate::util::sha256_hex(text.as_bytes())),
        });
      }
      GithubRelease {
        prerelease: release.channel != "stable",
        tag_name: release.tag_name,
        name: release.name,
        body: release.notes,
        published_at: release
          .published_at
          .to_rfc3339_opts(SecondsFormat::Secs, true),
        assets: out,
      }
    })
    .collect();
  Ok(Json(feed))
}

#[utoipa::path(get, path = "/api/v1/updates/releases/{tag}/SHA256SUMS.txt", tag = "updates",
  params(("tag" = String, Path)),
  responses((status = 200, description = "`<sha256>  <file>` per asset", content_type = "text/plain"),
            (status = 404, body = crate::error::ErrorBody)))]
pub async fn release_checksums(
  State(state): State<AppState>,
  Extension(ip): Extension<ClientIp>,
  ApiPath(tag): ApiPath<String>,
) -> AppResult<Response> {
  limit_ip(
    &state,
    &ip,
    "updates",
    state.config.public_rate_limit_per_minute,
    60,
  )?;
  let release: Option<(Uuid,)> = sqlx::query_as("SELECT id FROM releases WHERE tag_name = $1")
    .bind(&tag)
    .fetch_optional(&state.db)
    .await?;
  let (id,) = release.ok_or_else(|| AppError::not_found("release"))?;
  let assets: Vec<AssetRow> = sqlx::query_as(
    "SELECT release_id, name, url, size, sha256, target, arch, signature FROM release_assets WHERE release_id = $1",
  )
  .bind(id)
  .fetch_all(&state.db)
  .await?;
  Ok(
    (
      [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
      checksums_text(&assets),
    )
      .into_response(),
  )
}

#[derive(Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct CheckParams {
  /// The version the client runs: `0.39.0` or `nightly-20261221-abc1234`.
  pub current: String,
}

#[derive(Serialize, ToSchema)]
pub struct UpdateManifest {
  pub version: String,
  pub notes: String,
  pub pub_date: String,
  pub url: String,
  pub signature: String,
  pub sha256: String,
  pub tag_name: String,
}

fn is_newer(channel: &str, release: &ReleaseRow, current: &str) -> bool {
  if channel == "nightly" {
    let Some((new_date, new_hash)) = nightly_parts(&release.tag_name) else {
      return false;
    };
    return match nightly_parts(current) {
      Some((current_date, current_hash)) if current_date == new_date => current_hash != new_hash,
      Some((current_date, _)) => new_date > current_date,
      // A build that is not a nightly moves onto the nightly channel.
      None => true,
    };
  }
  match (parse_version(&release.version), parse_version(current)) {
    (Some(new), Some(current)) => new > current,
    _ => false,
  }
}

#[utoipa::path(get, path = "/api/v1/updates/{channel}/{target}/{arch}", tag = "updates",
  params(("channel" = String, Path), ("target" = String, Path), ("arch" = String, Path), CheckParams),
  responses((status = 200, description = "A newer signed release", body = UpdateManifest),
            (status = 204, description = "Up to date"),
            (status = 422, body = crate::error::ErrorBody)))]
pub async fn check_update(
  State(state): State<AppState>,
  Extension(ip): Extension<ClientIp>,
  ApiPath((channel, target, arch)): ApiPath<(String, String, String)>,
  ApiQuery(params): ApiQuery<CheckParams>,
) -> AppResult<Response> {
  limit_ip(
    &state,
    &ip,
    "updates",
    state.config.public_rate_limit_per_minute,
    60,
  )?;
  let channel = channel_param(&channel)?;
  if !TARGETS.contains(&target.as_str()) || !ARCHES.contains(&arch.as_str()) {
    return Err(AppError::validation("unknown target or arch"));
  }
  if channel != "nightly" && parse_version(&params.current).is_none() {
    return Err(AppError::validation("current must be a semantic version"));
  }
  let mut releases = releases_with_assets(&state, offered(channel)).await?;
  sort_newest_first(&mut releases);
  let found = releases.into_iter().find_map(|(release, assets)| {
    if !is_newer(channel, &release, &params.current) {
      return None;
    }
    let asset = assets.into_iter().find(|a| {
      a.target.as_deref() == Some(target.as_str())
        && a.arch.as_deref() == Some(arch.as_str())
        && a.signature.is_some()
    })?;
    Some((release, asset))
  });
  let Some((release, asset)) = found else {
    return Ok(StatusCode::NO_CONTENT.into_response());
  };
  Ok(
    Json(UpdateManifest {
      version: release.version,
      notes: release.notes,
      pub_date: release
        .published_at
        .to_rfc3339_opts(SecondsFormat::Secs, true),
      url: asset.url,
      signature: asset.signature.unwrap_or_default(),
      sha256: asset.sha256,
      tag_name: release.tag_name,
    })
    .into_response(),
  )
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn nightly_tags_parse() {
    assert_eq!(
      nightly_parts("nightly-20261221-abc1234"),
      Some((20261221, "abc1234"))
    );
    assert_eq!(nightly_parts("nightly-2026122-abc1234"), None);
    assert_eq!(nightly_parts("nightly-20261221-xyz"), None);
    assert_eq!(nightly_parts("v1.0.0"), None);
  }

  #[test]
  fn checksums_are_sorted_lines() {
    let asset = |name: &str, c: char| AssetRow {
      release_id: Uuid::nil(),
      name: name.to_string(),
      url: String::new(),
      size: 0,
      sha256: c.to_string().repeat(64),
      target: None,
      arch: None,
      signature: None,
    };
    let text = checksums_text(&[
      asset("b.dmg", 'b'),
      asset("a.msi", 'a'),
      asset(CHECKSUMS_ASSET, 'c'),
    ]);
    assert_eq!(
      text,
      format!("{}  a.msi\n{}  b.dmg\n", "a".repeat(64), "b".repeat(64))
    );
  }
}
