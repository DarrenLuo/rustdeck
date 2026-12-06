use clap::Parser;
use rustdeck::{
    background, build_app,
    cli::{Cli, CliCommand, run_migrate_data, run_reset_2fa, run_reset_password},
    config::Config,
    env_loader,
    store::Store,
};
use std::net::SocketAddr;
use tokio::net::TcpListener;
use tokio::sync::watch;
use tracing::{info, warn};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Load .env synchronously before spawning any threads (sound for Rust 2024 set_var)
    // and before initializing tracing_subscriber so RUST_LOG in .env takes effect.
    let args: Vec<String> = std::env::args().collect();
    let explicit_env = env_loader::extract_env_file_arg(&args);
    let loaded_env = env_loader::load_dotenv(explicit_env.as_deref())?;

    let cli = Cli::parse();

    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info,tower_http=info")),
        )
        .init();

    if let Some(ref path) = loaded_env {
        info!(path = %path.display(), "Loaded environment variables from .env file");
    }

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;

    runtime.block_on(async_main(cli))
}

async fn async_main(cli: Cli) -> Result<(), Box<dyn std::error::Error>> {
    let cfg = cli.config;

    if let Some(cmd) = cli.command {
        return run_cli_command(cfg, cmd).await;
    }

    let db_url = cfg.effective_database_url();
    let redacted_db = Config::redact_database_url(&db_url);
    let store =
        Store::open_with_options(&db_url, cfg.db_max_connections, cfg.db_min_connections).await?;

    info!(
        addr = %cfg.addr,
        db_backend = store.backend_name(),
        db = %redacted_db,
        auto_add_ab = cfg.auto_add_ab,
        token_ttl_days = cfg.token_ttl_days(),
        online_timeout_secs = cfg.online_timeout().as_secs(),
        trust_proxy = cfg.trust_proxy,
        allow_unbound_register = cfg.allow_unbound_register,
        audit_retention_days = cfg.audit_retention_days,
        "Starting RustDeck"
    );

    let seeded = store
        .ensure_seed_admin(&cfg.admin_user, &cfg.admin_pass, &cfg.admin_display)
        .await?;
    if seeded {
        warn!(
            username = %cfg.admin_user,
            "Initialized default administrator account. Please log in to the Web Console and change the password immediately."
        );
    }

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    background::spawn_background_tasks(store.clone(), cfg.clone(), shutdown_rx);

    let app = build_app(store, cfg.clone());
    let listener = TcpListener::bind(&cfg.addr).await?;
    let local_addr = listener.local_addr()?;
    info!("Listening on http://{local_addr}");

    let serve_result = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal(shutdown_tx.clone()))
    .await;

    let _ = shutdown_tx.send(true);
    serve_result?;

    info!("Server shut down cleanly");
    Ok(())
}

async fn run_cli_command(cfg: Config, cmd: CliCommand) -> Result<(), Box<dyn std::error::Error>> {
    match cmd {
        CliCommand::ResetPassword { user, password } => {
            let db_url = cfg.effective_database_url();
            let store =
                Store::open_with_options(&db_url, cfg.db_max_connections, cfg.db_min_connections)
                    .await?;
            run_reset_password(&store, &user, &password).await?;
            println!(
                "Password reset and all active sessions revoked for user '{}'.",
                user.trim()
            );
        }
        CliCommand::Reset2fa { user } => {
            let db_url = cfg.effective_database_url();
            let store =
                Store::open_with_options(&db_url, cfg.db_max_connections, cfg.db_min_connections)
                    .await?;
            run_reset_2fa(&store, &user).await?;
            println!(
                "Two-factor authentication disabled for user '{}'.",
                user.trim()
            );
        }
        CliCommand::MigrateData {
            from,
            to,
            clear_target,
        } => {
            let redacted_from = Config::redact_database_url(&from);
            let redacted_to = Config::redact_database_url(&to);
            info!(
                from = %redacted_from,
                to = %redacted_to,
                clear_target,
                "Starting database migration"
            );
            let counts = run_migrate_data(&from, &to, clear_target).await?;
            println!("Database migration completed: {counts}");
        }
    }
    Ok(())
}

async fn shutdown_signal(shutdown_tx: watch::Sender<bool>) {
    let ctrl_c = async {
        if let Err(err) = tokio::signal::ctrl_c().await {
            tracing::error!("Failed to install Ctrl+C handler: {err}");
        }
    };

    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(err) => {
                tracing::error!("Failed to install SIGTERM handler: {err}");
                std::future::pending::<()>().await;
            }
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {}
        _ = terminate => {}
    }

    info!("Shutdown signal received, stopping server...");
    let _ = shutdown_tx.send(true);
}
