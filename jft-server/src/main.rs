use std::io::{BufRead, IsTerminal, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use jft_server::audit::{AuditResult, record_system};
use jft_server::backup::BackupTools;
use jft_server::config::Config;
use jft_server::{AppState, auth, db, telemetry, util};
use uuid::Uuid;

#[derive(Parser)]
#[command(
  name = "jft-server",
  version,
  about = "JFT Browser control server (AGPL-3.0)"
)]
struct Cli {
  #[command(subcommand)]
  command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
  /// Run the HTTP server (the default).
  Serve,
  /// Apply database migrations and exit.
  Migrate,
  /// Create a Super Administrator. The password comes from JFT_ADMIN_PASSWORD or stdin.
  CreateAdmin {
    #[arg(long)]
    email: String,
    #[arg(long, default_value = "")]
    name: String,
  },
  /// Database backups (pg_dump / pg_restore).
  Backup {
    #[command(subcommand)]
    action: BackupAction,
  },
  /// Exit 0 when the server answers its health check (for container health checks).
  Healthcheck {
    #[arg(long, default_value = "http://127.0.0.1:8080/api/v1/ready")]
    url: String,
  },
  /// Check the configuration and exit.
  CheckConfig,
  /// Print the OpenAPI document (what /api/v1/openapi.json serves) and exit.
  Openapi {
    /// Write to this file instead of standard output.
    #[arg(long)]
    out: Option<PathBuf>,
  },
}

#[derive(Subcommand)]
enum BackupAction {
  /// Dump the database into JFT_BACKUP_DIR.
  Create,
  /// List the backups in JFT_BACKUP_DIR.
  List,
  /// Delete all but the newest backups.
  Prune {
    #[arg(long, default_value_t = 14)]
    keep: usize,
  },
  /// Replace the database contents with a backup. Stop the servers first.
  Restore {
    id: Uuid,
    /// Required: the restore replaces every table.
    #[arg(long)]
    yes: bool,
  },
}

fn backup_dir() -> PathBuf {
  PathBuf::from(std::env::var("JFT_BACKUP_DIR").unwrap_or_else(|_| "./backups".to_string()))
}

fn read_password() -> anyhow::Result<String> {
  if let Ok(password) = std::env::var("JFT_ADMIN_PASSWORD")
    && !password.is_empty()
  {
    return Ok(password);
  }
  let stdin = std::io::stdin();
  if stdin.is_terminal() {
    eprint!("Password (at least 12 characters; input is visible unless piped): ");
    std::io::stderr().flush()?;
  }
  let mut line = String::new();
  stdin.lock().read_line(&mut line)?;
  Ok(line.trim_end_matches(['\n', '\r']).to_string())
}

async fn create_admin(email: &str, name: &str) -> anyhow::Result<()> {
  let email = util::normalize_email(email).map_err(|e| anyhow::anyhow!("{e}"))?;
  let password = read_password()?;
  util::validate_password(&password).map_err(|e| anyhow::anyhow!("{e}"))?;
  let pool = db::connect_with_retry(&Config::database_url()?, 2, 15).await?;
  db::migrate(&pool).await?;
  let hash = auth::password::hash_async(password).await?;
  let id = Uuid::new_v4();
  let inserted = sqlx::query(
    "INSERT INTO users (id, org_id, email, display_name, password_hash, builtin_role) \
     VALUES ($1, NULL, $2, $3, $4, 'super_admin') ON CONFLICT DO NOTHING",
  )
  .bind(id)
  .bind(&email)
  .bind(name)
  .bind(hash)
  .execute(&pool)
  .await?;
  if inserted.rows_affected() == 0 {
    anyhow::bail!("an account with this email already exists");
  }
  record_system(
    &pool,
    "user.create_super_admin",
    "user",
    &id.to_string(),
    AuditResult::Success,
    None,
  )
  .await?;
  println!("Super Administrator created: {email} ({id})");
  Ok(())
}

async fn backup(action: BackupAction) -> anyhow::Result<()> {
  let database_url = Config::database_url()?;
  let dir = backup_dir();
  let pg_dump = std::env::var("JFT_PG_DUMP").unwrap_or_else(|_| "pg_dump".to_string());
  let pg_restore = std::env::var("JFT_PG_RESTORE").unwrap_or_else(|_| "pg_restore".to_string());
  let tools = BackupTools {
    database_url: &database_url,
    dir: &dir,
    pg_dump: &pg_dump,
    pg_restore: &pg_restore,
  };
  match action {
    BackupAction::Create => {
      let manifest = tools.create(Some("cli".to_string())).await?;
      if let Ok(pool) = db::connect(&database_url, 1).await {
        let _ = record_system(
          &pool,
          "backup.create",
          "backup",
          &manifest.id.to_string(),
          AuditResult::Success,
          Some(serde_json::json!({ "file": manifest.file_name, "sha256": manifest.sha256 })),
        )
        .await;
      }
      println!("{}", serde_json::to_string_pretty(&manifest)?);
    }
    BackupAction::List => {
      for manifest in tools.list().await? {
        println!(
          "{}  {}  {:>12} bytes  sha256:{}  {}",
          manifest.id,
          manifest.created_at.to_rfc3339(),
          manifest.size_bytes,
          manifest.sha256,
          manifest.file_name
        );
      }
    }
    BackupAction::Prune { keep } => {
      if keep == 0 {
        anyhow::bail!("--keep must be at least 1");
      }
      for id in tools.prune(keep).await? {
        println!("removed {id}");
      }
    }
    BackupAction::Restore { id, yes } => {
      if !yes {
        anyhow::bail!("a restore replaces every table; run again with --yes");
      }
      let manifest = tools
        .get(id)
        .await?
        .ok_or_else(|| anyhow::anyhow!("no backup {id} in {}", dir.display()))?;
      tools.restore(&manifest).await?;
      let pool = db::connect(&database_url, 1).await?;
      db::migrate(&pool).await?;
      record_system(
        &pool,
        "backup.restore",
        "backup",
        &id.to_string(),
        AuditResult::Success,
        None,
      )
      .await?;
      println!("Restored backup {id} ({})", manifest.file_name);
    }
  }
  Ok(())
}

fn openapi(out: Option<PathBuf>) -> anyhow::Result<()> {
  let (_, document) = jft_server::routes::api();
  let json = document.to_pretty_json()? + "\n";
  match out {
    Some(path) => std::fs::write(path, json)?,
    None => std::io::stdout().write_all(json.as_bytes())?,
  }
  Ok(())
}

async fn healthcheck(url: &str) -> anyhow::Result<()> {
  let response = reqwest::Client::builder()
    .timeout(std::time::Duration::from_secs(5))
    .build()?
    .get(url)
    .send()
    .await?;
  if !response.status().is_success() {
    anyhow::bail!("{url} answered {}", response.status());
  }
  Ok(())
}

async fn serve() -> anyhow::Result<()> {
  let config = Config::from_env()?;
  let pool =
    db::connect_with_retry(&config.database_url, config.database_max_connections, 30).await?;
  if config.auto_migrate {
    db::migrate(&pool).await?;
    tracing::info!(
      migrations = db::MIGRATOR.iter().count(),
      "Database migrated"
    );
  }
  let state = AppState::new(config.clone(), pool.clone())?;
  if state.sync_signer.is_none() {
    tracing::warn!("JFT_SYNC_JWT_PRIVATE_KEY is not set: /api/v1/sync/token is off");
  }
  jft_server::spawn_housekeeping(pool);
  #[cfg(unix)]
  if let Some(path) = &config.listen_unix {
    use std::os::unix::fs::{FileTypeExt, PermissionsExt};
    if std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_socket()) {
      std::fs::remove_file(path)?;
    }
    let listener = tokio::net::UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o660))?;
    tracing::info!(socket = %path.display(), version = env!("CARGO_PKG_VERSION"), "JFT server listening");
    jft_server::serve_unix(listener, state, jft_server::shutdown_signal()).await?;
    tracing::info!("JFT server stopped");
    return Ok(());
  }
  let listener = tokio::net::TcpListener::bind(config.listen_addr).await?;
  let address = listener.local_addr()?;
  tracing::info!(
    address = %address,
    version = env!("CARGO_PKG_VERSION"),
    oidc = config.oidc.is_some(),
    sync_backend = config.sync_backend_key.is_some(),
    "JFT server listening"
  );
  jft_server::serve(listener, state, jft_server::shutdown_signal()).await?;
  tracing::info!("JFT server stopped");
  Ok(())
}

#[tokio::main]
async fn main() -> ExitCode {
  telemetry::init();
  let cli = Cli::parse();
  let result = match cli.command.unwrap_or(Command::Serve) {
    Command::Serve => serve().await,
    Command::Migrate => {
      async {
        let pool = db::connect_with_retry(&Config::database_url()?, 2, 30).await?;
        db::migrate(&pool).await?;
        println!("Migrations applied: {}", db::MIGRATOR.iter().count());
        Ok(())
      }
      .await
    }
    Command::CreateAdmin { email, name } => create_admin(&email, &name).await,
    Command::Backup { action } => backup(action).await,
    Command::Healthcheck { url } => healthcheck(&url).await,
    Command::CheckConfig => {
      Config::from_env().map(|config| println!("Configuration is valid: {config:?}"))
    }
    Command::Openapi { out } => openapi(out),
  };
  match result {
    Ok(()) => ExitCode::SUCCESS,
    Err(error) => {
      eprintln!("error: {error:#}");
      ExitCode::FAILURE
    }
  }
}
