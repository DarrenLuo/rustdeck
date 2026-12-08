use clap::Parser;
use rustdeck::{
    api::console::setup::SetupTokenGuard,
    background, build_app_with_remote_manager,
    cli::{
        Cli, CliCommand, run_encrypt_secrets, run_healthcheck, run_init_admin, run_migrate_data,
        run_reset_2fa, run_reset_password,
    },
    config::Config,
    crypto::SecretCipher,
    env_loader, hbbs_proxy,
    remote::RemoteSessionManager,
    store::Store,
};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::{TcpListener, UdpSocket};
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
    let mut cfg = cli.config;

    if let Some(cmd) = cli.command {
        return run_cli_command(cfg, cmd).await;
    }

    let cipher = SecretCipher::from_master_key_str(&cfg.master_key)?;
    let db_url = cfg.effective_database_url();
    let redacted_db = Config::redact_database_url(&db_url);
    let store = Store::open_with_options(&db_url, cfg.db_max_connections, cfg.db_min_connections)
        .await?
        .with_cipher(cipher);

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
        encryption_at_rest = store.encryption_at_rest_enabled(),
        "Starting RustDeck"
    );

    let needs_setup = !store.has_any_user().await?;
    let setup_token = if needs_setup {
        Some(SetupTokenGuard::generate_token())
    } else {
        None
    };

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    // Install Ctrl+C / SIGTERM handler before blocking startup waits (such as waiting
    // for the hbbs key file) so containers stop promptly on signal.
    let signal_task = tokio::spawn(shutdown_signal(shutdown_tx.clone()));

    // Optional built-in hbbs TCP KeyExchange proxy (fixes `Failed to secure tcp: deadline has elapsed`
    // for logged-in 1.4.x/1.5.x+ RustDesk clients connecting to open-source hbbs).
    let proxy_handle = if !cfg.hbbs_proxy_addr.trim().is_empty() {
        let proxy_addr = cfg.hbbs_proxy_addr.trim().to_string();
        let upstream = cfg.hbbs_upstream.trim().to_string();
        let key_file = cfg.hbbs_key_file.trim().to_string();
        if upstream.is_empty() {
            return Err(
                "RUSTDESK_HBBS_UPSTREAM (--hbbs-upstream) must be set when RUSTDESK_HBBS_PROXY_ADDR is enabled"
                    .into(),
            );
        }
        if key_file.is_empty() {
            return Err(
                "RUSTDESK_HBBS_KEY_FILE (--hbbs-key-file) must be set when RUSTDESK_HBBS_PROXY_ADDR is enabled"
                    .into(),
            );
        }
        let mut wait_rx = shutdown_tx.subscribe();
        let signing_key = hbbs_proxy::load_signing_key_with_wait(
            &key_file,
            Duration::from_secs(30),
            &mut wait_rx,
        )
        .await?;
        let derived_pub = hbbs_proxy::public_key_base64(&signing_key);
        if cfg.key.trim().is_empty() {
            cfg.key = derived_pub.clone();
        } else if cfg.key.trim() != derived_pub {
            warn!(
                configured_key = %cfg.key.trim(),
                derived_key = %derived_pub,
                "RUSTDESK_KEY does not match the public key derived from RUSTDESK_HBBS_KEY_FILE; clients will reject KeyExchange signatures unless the keys match"
            );
        }
        let proxy_listener = TcpListener::bind(&proxy_addr).await?;
        let proxy_local = proxy_listener.local_addr()?;
        let udp_handle = if cfg.hbbs_proxy_udp {
            let udp_socket = UdpSocket::bind(&proxy_addr).await?;
            let udp_local = udp_socket.local_addr()?;
            info!(
                listen = %udp_local,
                upstream = %upstream,
                "hbbs UDP transparent proxy listening"
            );
            Some(tokio::spawn(hbbs_proxy::run_udp_proxy(
                udp_socket,
                upstream.clone(),
                shutdown_tx.subscribe(),
            )))
        } else {
            None
        };
        info!(
            listen = %proxy_local,
            upstream = %upstream,
            udp_enabled = cfg.hbbs_proxy_udp,
            public_key = %derived_pub,
            "hbbs TCP KeyExchange proxy listening"
        );
        let tcp_handle = tokio::spawn(hbbs_proxy::run_proxy(
            proxy_listener,
            upstream,
            signing_key,
            shutdown_tx.subscribe(),
        ));
        Some((tcp_handle, udp_handle))
    } else {
        None
    };

    let bg_handles = background::spawn_background_tasks(store.clone(), cfg.clone(), shutdown_rx);

    let remote_manager = Arc::new(RemoteSessionManager::new(cfg.web_remote_max_sessions));
    let app = build_app_with_remote_manager(
        store,
        cfg.clone(),
        setup_token.clone(),
        remote_manager.clone(),
    );
    let listener = TcpListener::bind(&cfg.addr).await?;
    let local_addr = listener.local_addr()?;
    info!("Listening on http://{local_addr}");

    if let Some(ref token) = setup_token {
        warn!("No administrator account exists yet — first-run setup is required.");
        println!();
        println!("========================================================================");
        println!("  FIRST-RUN SETUP REQUIRED — NO ADMINISTRATOR ACCOUNT EXISTS YET");
        println!("  Open the Web Console at http://{local_addr} and enter this one-time token:");
        println!();
        println!("    Setup Token:  {token}");
        println!();
        println!("  Or create the initial administrator via CLI:");
        println!("    rustdeck init-admin --user <username> --password <strong-password>");
        println!("========================================================================");
        println!();
    }

    let mut server_shutdown_rx = shutdown_tx.subscribe();
    let serve_result = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async move {
        let _ = server_shutdown_rx
            .wait_for(|shutting_down| *shutting_down)
            .await;
    })
    .await;

    let _ = shutdown_tx.send(true);
    signal_task.abort();
    remote_manager.shutdown_all();
    if let Some((tcp_handle, udp_handle)) = proxy_handle {
        let _ = tokio::time::timeout(Duration::from_secs(3), tcp_handle).await;
        if let Some(udp_handle) = udp_handle {
            let _ = tokio::time::timeout(Duration::from_secs(3), udp_handle).await;
        }
    }
    for handle in bg_handles {
        let _ = tokio::time::timeout(Duration::from_secs(3), handle).await;
    }
    serve_result?;

    info!("Server shut down cleanly");
    Ok(())
}

async fn run_cli_command(cfg: Config, cmd: CliCommand) -> Result<(), Box<dyn std::error::Error>> {
    match cmd {
        CliCommand::InitAdmin {
            user,
            password,
            display_name,
        } => {
            let db_url = cfg.effective_database_url();
            let store =
                Store::open_with_options(&db_url, cfg.db_max_connections, cfg.db_min_connections)
                    .await?;
            let created = run_init_admin(&store, &user, &password, &display_name).await?;
            println!(
                "Initial administrator account '{}' created successfully.",
                created.username
            );
        }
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
        CliCommand::Healthcheck { url, timeout_secs } => {
            run_healthcheck(&cfg.addr, url.as_deref(), timeout_secs).await?;
        }
        CliCommand::EncryptSecrets { old_key } => {
            let db_url = cfg.effective_database_url();
            let store =
                Store::open_with_options(&db_url, cfg.db_max_connections, cfg.db_min_connections)
                    .await?;
            let report = run_encrypt_secrets(&store, &old_key, &cfg.master_key).await?;
            println!(
                "Re-encrypted {} secret record(s): users_totp={}, webhooks={}, oidc_providers={}, address_books={}, ab_peers={}",
                report.total(),
                report.users_totp,
                report.webhooks,
                report.oidc_providers,
                report.address_books,
                report.ab_peers
            );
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
