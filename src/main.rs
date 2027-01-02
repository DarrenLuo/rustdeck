use axum::serve::ListenerExt;
use clap::Parser;
use rustdeck::{
    api::console::setup::SetupTokenGuard,
    background,
    cli::{
        Cli, CliCommand, MigrateOptions, read_secret_from_cli, run_encrypt_secrets_with_options,
        run_healthcheck, run_init_admin, run_migrate_data_with_options, run_reset_2fa,
        run_reset_password,
    },
    config::Config,
    crypto::SecretCipher,
    env_loader, hbbs_proxy,
    net_tune::{UDP_SIGNALING_BUF, bind_tuned_udp_socket, configure_tcp_stream},
    remote::RemoteSessionManager,
    rendezvous::{
        SignalingPolicy, generate_internal_web_token, load_or_generate_signing_key,
        spawn_rendezvous_server,
    },
    store::{Store, parse_cidr_list},
    wire_transport,
};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::{Instant, timeout_at};
use tracing::{error, info, warn};

const DRAIN_TIMEOUT: Duration = Duration::from_secs(10);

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

    // -------------------------------------------------------------------------
    // Pre-flight validation: mutual exclusion, port uniqueness, IP policies,
    // single authoritative signing/public key, and socket binding BEFORE spawn.
    // -------------------------------------------------------------------------
    let api_addr: SocketAddr = cfg
        .addr
        .trim()
        .parse()
        .map_err(|e| format!("Invalid RUSTDESK_API_ADDR '{}': {e}", cfg.addr))?;
    if api_addr.port() == 0 {
        return Err("RUSTDESK_API_ADDR port must be between 1 and 65535".into());
    }

    let proxy_enabled = !cfg.hbbs_proxy_addr.trim().is_empty();
    if cfg.rendezvous_enabled && proxy_enabled {
        return Err(
            "RUSTDESK_RENDEZVOUS_ENABLED and RUSTDESK_HBBS_PROXY_ADDR are mutually exclusive; clear RUSTDESK_HBBS_PROXY_ADDR when using built-in Rendezvous"
                .into(),
        );
    }

    let mut used_tcp_ports: std::collections::HashMap<u16, &'static str> =
        std::collections::HashMap::from([(api_addr.port(), "RUSTDESK_API_ADDR")]);
    let mut reserve_tcp_port =
        |port: u16, label: &'static str| -> Result<(), Box<dyn std::error::Error>> {
            if port == 0 {
                return Err(format!("{label} port must be between 1 and 65535").into());
            }
            if let Some(prev) = used_tcp_ports.insert(port, label) {
                return Err(format!(
                    "Port conflict on TCP {port}: both {prev} and {label} use port {port}"
                )
                .into());
            }
            Ok(())
        };

    let rz_plan = if cfg.rendezvous_enabled {
        let rz_addr = cfg.effective_rendezvous_addr()?;
        let nat_addr = cfg.effective_rendezvous_nat_addr()?;
        reserve_tcp_port(rz_addr.port(), "RUSTDESK_RENDEZVOUS_ADDR")?;
        reserve_tcp_port(nat_addr.port(), "RUSTDESK_RENDEZVOUS_NAT_PORT")?;
        let acl_mode = cfg.parse_rendezvous_acl_mode()?;
        let lan_cidrs = parse_cidr_list(&cfg.rendezvous_lan_cidrs)
            .map_err(|e| format!("Invalid RUSTDESK_RENDEZVOUS_LAN_CIDRS: {e}"))?;
        Some((rz_addr, nat_addr, acl_mode, lan_cidrs))
    } else {
        None
    };

    let relay_addr_opt = if cfg.builtin_relay_enabled {
        let relay_addr: SocketAddr = cfg.builtin_relay_addr.trim().parse().map_err(|e| {
            format!(
                "Invalid RUSTDESK_BUILTIN_RELAY_ADDR '{}': {e}",
                cfg.builtin_relay_addr
            )
        })?;
        reserve_tcp_port(relay_addr.port(), "RUSTDESK_BUILTIN_RELAY_ADDR")?;
        Some(relay_addr)
    } else {
        None
    };

    let proxy_plan = if proxy_enabled {
        let proxy_addr_str = cfg.hbbs_proxy_addr.trim();
        let proxy_addr: SocketAddr = proxy_addr_str
            .parse()
            .map_err(|e| format!("Invalid RUSTDESK_HBBS_PROXY_ADDR '{proxy_addr_str}': {e}"))?;
        reserve_tcp_port(proxy_addr.port(), "RUSTDESK_HBBS_PROXY_ADDR")?;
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
        Some((proxy_addr, upstream, key_file))
    } else {
        None
    };

    let ip_allowlist = parse_cidr_list(&cfg.rendezvous_ip_allowlist)
        .map_err(|e| format!("Invalid RUSTDESK_RENDEZVOUS_IP_ALLOWLIST: {e}"))?;
    let ip_denylist = parse_cidr_list(&cfg.rendezvous_ip_denylist)
        .map_err(|e| format!("Invalid RUSTDESK_RENDEZVOUS_IP_DENYLIST: {e}"))?;

    // Helpful container guard: warn loudly if a relative `./data/...` key path is used when `/data` exists.
    if (cfg.rendezvous_enabled || cfg.builtin_relay_enabled)
        && cfg.rendezvous_key_file.trim().starts_with("./data")
        && std::path::Path::new("/data").is_dir()
        && std::env::current_dir()
            .ok()
            .is_some_and(|cwd| cwd == std::path::Path::new("/app"))
    {
        warn!(
            configured = %cfg.rendezvous_key_file,
            "RUSTDESK_RENDEZVOUS_KEY_FILE is a relative path under /app while /data volume exists; use /data/id_ed25519 in Docker to persist identity keys across recreates"
        );
    }

    // Resolve ONE single authoritative Ed25519 key across Rendezvous, Proxy, Built-in Relay,
    // Web Remote, and `/api/console/overview`. Fail closed on any load error or explicit mismatch.
    let mut rz_signing_key = None;
    let mut proxy_signing_key = None;
    if cfg.rendezvous_enabled {
        let (sk, derived_pub, _) = load_or_generate_signing_key(&cfg.rendezvous_key_file)?;
        if cfg.key.trim().is_empty() {
            cfg.key = derived_pub;
        } else if cfg.key.trim() != derived_pub {
            return Err(format!(
                "RUSTDESK_KEY ('{}') does not match the public key derived from RUSTDESK_RENDEZVOUS_KEY_FILE ('{derived_pub}'); unset RUSTDESK_KEY or update it to match",
                cfg.key.trim()
            )
            .into());
        }
        rz_signing_key = Some(sk);
    } else if let Some((_, _, ref key_file)) = proxy_plan {
        let mut wait_rx = shutdown_tx.subscribe();
        let sk = wire_transport::load_signing_key_with_wait(
            key_file,
            Duration::from_secs(30),
            &mut wait_rx,
        )
        .await?;
        let derived_pub = wire_transport::public_key_base64(&sk);
        if cfg.key.trim().is_empty() {
            cfg.key = derived_pub;
        } else if cfg.key.trim() != derived_pub {
            return Err(format!(
                "RUSTDESK_KEY ('{}') does not match the public key derived from RUSTDESK_HBBS_KEY_FILE ('{derived_pub}'); unset RUSTDESK_KEY or update it to match",
                cfg.key.trim()
            )
            .into());
        }
        proxy_signing_key = Some(sk);
    } else if cfg.builtin_relay_enabled {
        if cfg.key.trim().is_empty() && !cfg.rendezvous_key_file.trim().is_empty() {
            let (_, derived_pub, _) = load_or_generate_signing_key(&cfg.rendezvous_key_file)?;
            cfg.key = derived_pub;
        }
        if cfg.rendezvous_require_key && cfg.key.trim().is_empty() {
            return Err(
                "RUSTDESK_BUILTIN_RELAY_ENABLED with RUSTDESK_RENDEZVOUS_REQUIRE_KEY=true requires RUSTDESK_KEY or RUSTDESK_RENDEZVOUS_KEY_FILE (refusing to start an open relay)"
                    .into(),
            );
        }
    }

    // Bind ALL network sockets BEFORE spawning background tasks so partial bind failures exit cleanly
    let listener = TcpListener::bind(&cfg.addr).await?;
    let local_addr = listener.local_addr()?;

    let rz_sockets = if let Some((rz_addr, nat_addr, acl_mode, lan_cidrs)) = rz_plan {
        let udp_socket = bind_tuned_udp_socket(rz_addr, UDP_SIGNALING_BUF)?;
        let tcp_listener = TcpListener::bind(rz_addr).await?;
        let nat_listener = TcpListener::bind(nat_addr).await?;
        Some((udp_socket, tcp_listener, nat_listener, acl_mode, lan_cidrs))
    } else {
        None
    };

    let relay_listener_opt = if let Some(relay_addr) = relay_addr_opt {
        Some(TcpListener::bind(relay_addr).await?)
    } else {
        None
    };

    let proxy_sockets = if let Some((proxy_addr, upstream, _)) = proxy_plan {
        let proxy_listener = TcpListener::bind(proxy_addr).await?;
        let udp_socket = if cfg.hbbs_proxy_udp {
            Some(bind_tuned_udp_socket(proxy_addr, UDP_SIGNALING_BUF)?)
        } else {
            None
        };
        Some((proxy_listener, udp_socket, upstream))
    } else {
        None
    };

    let mut service_handles = Vec::new();

    // Start Built-in Rendezvous Signaling Engine
    let rendezvous_handle =
        if let (Some((udp_socket, tcp_listener, nat_listener, acl_mode, lan_cidrs)), Some(sk)) =
            (rz_sockets, rz_signing_key)
        {
            let policy = SignalingPolicy {
                acl_mode,
                require_key: cfg.rendezvous_require_key,
                expected_public_key: cfg.key.trim().to_string(),
                lan_cidrs,
                always_relay: cfg.rendezvous_always_relay,
                ip_allowlist: ip_allowlist.clone(),
                ip_denylist: ip_denylist.clone(),
                default_relay_host: cfg.effective_default_relay_host(),
                internal_web_token: generate_internal_web_token(),
            };
            let (handle, handles) = spawn_rendezvous_server(
                store.clone(),
                sk,
                policy,
                cfg.online_timeout(),
                udp_socket,
                tcp_listener,
                nat_listener,
                shutdown_tx.subscribe(),
            )
            .await?;
            service_handles.extend(handles.into_iter().map(|task| ("Rendezvous", task)));
            Some(handle)
        } else {
            None
        };

    // Start Built-in Lightweight Relay Engine
    let builtin_relay_handle = if let Some(relay_listener) = relay_listener_opt {
        let public_host = cfg.effective_default_relay_host();
        let require_authorized_uuid = rendezvous_handle.as_ref().is_some_and(|rz| {
            matches!(
                rz.acl_mode(),
                rustdeck::config::RendezvousAclMode::Authenticated
                    | rustdeck::config::RendezvousAclMode::Strict
            )
        });
        let relay_policy = rustdeck::relay::BuiltinRelayPolicy {
            ip_allowlist,
            ip_denylist,
            require_authorized_uuid,
        };
        let (handle, task) = rustdeck::relay::spawn_builtin_relay_server_with_policy(
            relay_listener,
            public_host,
            cfg.rendezvous_require_key,
            cfg.key.trim().to_string(),
            relay_policy,
            shutdown_tx.subscribe(),
        )?;
        if let Some(ref rz) = rendezvous_handle {
            rz.attach_builtin_relay(handle.clone()).await;
        }
        service_handles.push(("built-in relay", task));
        Some(handle)
    } else {
        None
    };

    // Start Optional External-hbbs KeyExchange Proxy
    let proxy_handle =
        if let (Some((proxy_listener, udp_socket_opt, upstream)), Some(signing_key)) =
            (proxy_sockets, proxy_signing_key)
        {
            let proxy_local = proxy_listener.local_addr()?;
            let udp_handle = if let Some(udp_socket) = udp_socket_opt {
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
                public_key = %cfg.key.trim(),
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

    if let Some((tcp, udp)) = proxy_handle {
        service_handles.push(("hbbs TCP proxy", tcp));
        if let Some(udp) = udp {
            service_handles.push(("hbbs UDP proxy", udp));
        }
    }

    let bg_handles = background::spawn_background_tasks_with_rendezvous(
        store.clone(),
        cfg.clone(),
        rendezvous_handle.clone(),
        shutdown_rx,
    );

    let remote_manager = Arc::new(RemoteSessionManager::new(cfg.web_remote_max_sessions));
    let app = rustdeck::build_app_with(
        store,
        cfg.clone(),
        rustdeck::AppServices {
            setup_token: setup_token.clone(),
            remote_manager: Some(remote_manager.clone()),
            rendezvous: rendezvous_handle,
            builtin_relay: builtin_relay_handle,
            shutdown_rx: Some(shutdown_tx.subscribe()),
        },
    );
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
    let server = axum::serve(
        listener.tap_io(|stream| configure_tcp_stream(stream, true)),
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async move {
        let _ = server_shutdown_rx
            .wait_for(|shutting_down| *shutting_down)
            .await;
    })
    .into_future();
    tokio::pin!(server);
    let mut stop = shutdown_tx.subscribe();
    let mut service_failure = None;
    let serve_result = tokio::select! {
        biased;
        _ = stop.wait_for(|v| *v) => None,
        failure = first_service_exit(&mut service_handles), if !service_handles.is_empty() => {
            if !*shutdown_tx.borrow() {
                error!(%failure, "Critical service stopped unexpectedly, shutting down");
                service_failure = Some(failure);
            }
            None
        }
        result = &mut server => Some(result),
    };

    let deadline = Instant::now() + DRAIN_TIMEOUT;
    shutdown_tx.send_replace(true);
    remote_manager.shutdown_all();
    signal_task.abort();
    service_handles.extend(bg_handles.into_iter().map(|task| ("background", task)));
    let drain_http = async {
        if let Some(result) = serve_result {
            return result;
        }
        timeout_at(deadline, server).await.map_err(|_| {
            error!("HTTP graceful shutdown exceeded drain deadline");
            std::io::Error::new(std::io::ErrorKind::TimedOut, "HTTP drain timed out")
        })?
    };
    let drain_tasks = futures_util::future::join_all(
        service_handles
            .into_iter()
            .map(|(name, task)| drain_service(name, task, deadline)),
    );
    let (http_result, _) = tokio::join!(drain_http, drain_tasks);
    if let Err(err) = signal_task.await
        && !err.is_cancelled()
    {
        warn!(error = %err, "Signal handler failed");
    }
    if let Some(failure) = service_failure {
        return Err(failure.into());
    }
    http_result?;

    info!("Server shut down cleanly");
    Ok(())
}

async fn first_service_exit(services: &mut Vec<(&'static str, JoinHandle<()>)>) -> String {
    let (result, index, _) =
        futures_util::future::select_all(services.iter_mut().map(|(_, task)| task)).await;
    let (name, _) = services.swap_remove(index);
    match result {
        Ok(()) => format!("{name} exited unexpectedly"),
        Err(err) => format!("{name} task failed: {err}"),
    }
}

async fn drain_service(name: &'static str, mut task: JoinHandle<()>, deadline: Instant) {
    match timeout_at(deadline, &mut task).await {
        Ok(Ok(())) => {}
        Ok(Err(err)) => error!(name, error = %err, "Service task failed during shutdown"),
        Err(_) => {
            warn!(name, "Service shutdown exceeded drain deadline, aborting");
            task.abort();
        }
    }
}

async fn run_cli_command(cfg: Config, cmd: CliCommand) -> Result<(), Box<dyn std::error::Error>> {
    match cmd {
        CliCommand::InitAdmin {
            user,
            password,
            password_stdin,
            display_name,
        } => {
            let password = read_secret_from_cli(password, password_stdin)?;
            let db_url = cfg.effective_database_url_with_args(std::env::args_os());
            let store =
                Store::open_with_options(&db_url, cfg.db_max_connections, cfg.db_min_connections)
                    .await?;
            let created = run_init_admin(&store, &user, &password, &display_name).await?;
            println!(
                "Initial administrator account '{}' created successfully.",
                created.username
            );
        }
        CliCommand::ResetPassword {
            user,
            password,
            password_stdin,
        } => {
            let password = read_secret_from_cli(password, password_stdin)?;
            let db_url = cfg.effective_database_url_with_args(std::env::args_os());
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
            let db_url = cfg.effective_database_url_with_args(std::env::args_os());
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
            allow_empty_source,
            upgrade_source,
        } => {
            let redacted_from = Config::redact_database_url(&from);
            let redacted_to = Config::redact_database_url(&to);
            info!(
                from = %redacted_from,
                to = %redacted_to,
                clear_target,
                allow_empty_source,
                upgrade_source,
                "Starting database migration"
            );
            let counts = run_migrate_data_with_options(
                &from,
                &to,
                MigrateOptions {
                    clear_target,
                    allow_empty_source,
                    upgrade_source,
                },
            )
            .await?;
            println!("Database migration completed: {counts}");
        }
        CliCommand::Healthcheck { url, timeout_secs } => {
            run_healthcheck(&cfg.addr, url.as_deref(), timeout_secs).await?;
        }
        CliCommand::EncryptSecrets {
            old_key,
            old_key_stdin,
            allow_plaintext_decrypt,
        } => {
            let old_key = read_secret_from_cli(old_key, old_key_stdin)?;
            let db_url = cfg.effective_database_url_with_args(std::env::args_os());
            let store =
                Store::open_with_options(&db_url, cfg.db_max_connections, cfg.db_min_connections)
                    .await?;
            run_encrypt_secrets_with_options(
                &store,
                &old_key,
                &cfg.master_key,
                allow_plaintext_decrypt,
            )
            .await?;
        }
    }
    Ok(())
}

async fn shutdown_signal(shutdown_tx: watch::Sender<bool>) {
    let ctrl_c = async {
        if let Err(err) = tokio::signal::ctrl_c().await {
            tracing::error!("Failed to install Ctrl+C handler: {err}");
            std::future::pending::<()>().await;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn supervisor_detects_early_return_and_panic_and_bounds_drain() {
        let mut services = vec![
            ("stuck", tokio::spawn(std::future::pending())),
            ("relay", tokio::spawn(async {})),
        ];
        assert_eq!(
            first_service_exit(&mut services).await,
            "relay exited unexpectedly"
        );
        services.push((
            "proxy",
            tokio::spawn(async { panic!("test service panic") }),
        ));
        assert!(
            first_service_exit(&mut services)
                .await
                .starts_with("proxy task failed")
        );
        let (name, task) = services.pop().unwrap();
        let abort = task.abort_handle();
        drain_service(name, task, Instant::now()).await;
        tokio::time::timeout(Duration::from_secs(1), async {
            while !abort.is_finished() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
    }
}
