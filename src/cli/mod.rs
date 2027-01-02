mod migrate;

use crate::config::Config;
use crate::crypto::SecretCipher;
use crate::error::{AppError, AppResult};
use crate::store::{Store, UpdateUserInput, User};
use clap::{Parser, Subcommand};
pub use migrate::{
    MigrateOptions, MigrationCounts, run_migrate_data, run_migrate_data_with_options,
};
use std::fmt;

#[derive(Debug, Parser)]
#[command(
    name = "rustdeck",
    version,
    about = "RustDeck — Open-Source Self-Hosted Control Plane & API Server for RustDesk"
)]
pub struct Cli {
    #[command(flatten)]
    pub config: Config,

    #[command(subcommand)]
    pub command: Option<CliCommand>,
}

/// Reads a secret argument either directly from the CLI flag or from one line of stdin
/// (stripping any leading UTF-8 BOM and trailing CR/LF).
pub fn read_secret_from_cli(value: Option<String>, from_stdin: bool) -> AppResult<String> {
    if !from_stdin {
        return Ok(value.unwrap_or_default());
    }
    let mut line = String::new();
    std::io::stdin()
        .read_line(&mut line)
        .map_err(|_| AppError::bad_request("Failed to read secret from stdin"))?;
    let line = line
        .trim_start_matches('\u{feff}')
        .trim_end_matches(['\r', '\n']);
    if line.is_empty() {
        return Err(AppError::bad_request("Empty secret on stdin"));
    }
    Ok(line.to_owned())
}

impl fmt::Debug for CliCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("CliCommand { arguments: [REDACTED] }")
    }
}

#[derive(Subcommand)]
pub enum CliCommand {
    /// Create the initial administrator account (only allowed when the database has no users)
    #[command(name = "init-admin")]
    InitAdmin {
        /// Administrator username
        #[arg(long)]
        user: String,
        /// Administrator password (minimum 8 characters)
        #[arg(
            long,
            hide_env_values = true,
            required_unless_present = "password_stdin",
            conflicts_with = "password_stdin"
        )]
        password: Option<String>,
        /// Read the password from one line of standard input
        #[arg(long)]
        password_stdin: bool,
        /// Optional display name (defaults to username)
        #[arg(long = "display-name", default_value = "")]
        display_name: String,
    },
    /// Reset a user's password and revoke all active sessions
    ResetPassword {
        /// Target username
        #[arg(long)]
        user: String,
        /// New password (minimum 4 characters)
        #[arg(
            long,
            hide_env_values = true,
            required_unless_present = "password_stdin",
            conflicts_with = "password_stdin"
        )]
        password: Option<String>,
        /// Read the password from one line of standard input
        #[arg(long)]
        password_stdin: bool,
    },
    /// Disable two-factor authentication (TOTP) for a user
    #[command(name = "reset-2fa")]
    Reset2fa {
        /// Target username
        #[arg(long)]
        user: String,
    },
    /// Copy all 20 database tables between SQLite, PostgreSQL, and MySQL/MariaDB
    MigrateData {
        /// Source database URL or SQLite path
        #[arg(long, hide_env_values = true)]
        from: String,
        /// Target database URL or SQLite path
        #[arg(long, hide_env_values = true)]
        to: String,
        /// Clear existing rows in the target database before migrating
        #[arg(long, default_value_t = false)]
        clear_target: bool,
        /// Allow clearing a populated target when the source contains no users
        #[arg(long, default_value_t = false)]
        allow_empty_source: bool,
        /// Upgrade an older existing SQLite source schema in place before reading
        #[arg(long, default_value_t = false)]
        upgrade_source: bool,
    },
    /// Probe the running RustDeck HTTP server's /healthz endpoint (used by Docker HEALTHCHECK)
    Healthcheck {
        /// Optional explicit healthcheck URL (defaults to http://127.0.0.1:<port>/healthz from RUSTDESK_API_ADDR)
        #[arg(long)]
        url: Option<String>,
        /// Request timeout in seconds
        #[arg(long, default_value_t = 3)]
        timeout_secs: u64,
    },
    /// Encrypt legacy plaintext secrets at rest or rotate RUSTDESK_MASTER_KEY in-place
    #[command(name = "encrypt-secrets")]
    EncryptSecrets {
        /// Previous master key when rotating keys (omit when encrypting legacy plaintext rows for the first time)
        #[arg(long, hide_env_values = true, conflicts_with = "old_key_stdin")]
        old_key: Option<String>,
        /// Read the previous master key from one line of standard input
        #[arg(long)]
        old_key_stdin: bool,
        /// Explicitly permit writing plaintext when no new master key is supplied
        #[arg(long)]
        allow_plaintext_decrypt: bool,
    },
}

/// Resolves the local `/healthz` URL from the configured listen address (`RUSTDESK_API_ADDR`),
/// handling IPv4, IPv6 (`[::]:21114` -> `[::1]:21114`), and explicit bind IPs cleanly.
pub fn resolve_healthcheck_url(listen_addr: &str, override_url: Option<&str>) -> String {
    if let Some(url) = override_url.map(str::trim).filter(|s| !s.is_empty()) {
        return url.to_string();
    }
    let trimmed = listen_addr.trim();
    if let Ok(sa) = trimmed.parse::<std::net::SocketAddr>() {
        let port = if sa.port() > 0 { sa.port() } else { 21114 };
        let host = match sa.ip() {
            std::net::IpAddr::V4(v4) if v4.is_unspecified() => "127.0.0.1".to_string(),
            std::net::IpAddr::V4(v4) => v4.to_string(),
            std::net::IpAddr::V6(v6) if v6.is_unspecified() => "[::1]".to_string(),
            std::net::IpAddr::V6(v6) => format!("[{v6}]"),
        };
        return format!("http://{host}:{port}/healthz");
    }
    let port = trimmed
        .rsplit(':')
        .next()
        .and_then(|p| p.parse::<u16>().ok())
        .filter(|&p| p > 0)
        .unwrap_or(21114);
    format!("http://127.0.0.1:{port}/healthz")
}

/// Probes the local RustDeck server's `/healthz` endpoint for container health checks
/// without requiring external `curl` or `wget` binaries in the runtime image.
pub async fn run_healthcheck(
    listen_addr: &str,
    override_url: Option<&str>,
    timeout_secs: u64,
) -> AppResult<()> {
    let url = resolve_healthcheck_url(listen_addr, override_url);
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(std::time::Duration::from_secs(timeout_secs.clamp(1, 30)))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| AppError::internal(format!("Failed to build HTTP client: {e}")))?;

    let resp = client.get(&url).send().await.map_err(|e| {
        AppError::internal(format!("Healthcheck request failed: {}", e.without_url()))
    })?;

    if !resp.status().is_success() {
        return Err(AppError::internal(format!(
            "Healthcheck returned HTTP {}",
            resp.status().as_u16()
        )));
    }

    let body: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| AppError::internal(format!("Healthcheck response is not valid JSON: {e}")))?;

    if body.get("status").and_then(|v| v.as_str()) != Some("ok") {
        return Err(AppError::internal(
            "Healthcheck payload did not report status=ok",
        ));
    }

    Ok(())
}

/// Encrypts all legacy plaintext secrets or rotates ciphertext from `old_key` to `new_key`.
pub async fn run_encrypt_secrets(
    store: &Store,
    old_key: &str,
    new_key: &str,
) -> AppResult<crate::store::ReencryptReport> {
    run_encrypt_secrets_with_options(store, old_key, new_key, false).await
}

pub async fn run_encrypt_secrets_with_options(
    store: &Store,
    old_key: &str,
    new_key: &str,
    allow_plaintext_decrypt: bool,
) -> AppResult<crate::store::ReencryptReport> {
    let old_cipher = SecretCipher::from_master_key_str(old_key).map_err(AppError::bad_request)?;
    let new_cipher = SecretCipher::from_master_key_str(new_key).map_err(AppError::bad_request)?;
    if !new_cipher.is_enabled() && !old_cipher.is_enabled() {
        return Err(AppError::bad_request(
            "Set RUSTDESK_MASTER_KEY (--master-key) to encrypt secrets, or pass --old-key with --allow-plaintext-decrypt to decrypt to plaintext",
        ));
    }
    let report = store
        .reencrypt_all_secrets_with_options(&old_cipher, &new_cipher, allow_plaintext_decrypt)
        .await?;
    let action = if !new_cipher.is_enabled() {
        "Decrypted to plaintext"
    } else if old_cipher.is_enabled() {
        "Rotated"
    } else {
        "Encrypted"
    };
    println!("{action} {} secret record(s)", report.total());
    Ok(report)
}

/// Creates the initial administrator account when the database has no users yet.
pub async fn run_init_admin(
    store: &Store,
    username: &str,
    password: &str,
    display_name: &str,
) -> AppResult<User> {
    store
        .init_initial_admin(username, password, display_name)
        .await
}

/// Resets a user's password and revokes all of their active login tokens.
pub async fn run_reset_password(
    store: &Store,
    username: &str,
    new_password: &str,
) -> AppResult<()> {
    let trimmed = username.trim();
    let target = store
        .get_user_by_username(trimmed)
        .await?
        .ok_or_else(|| AppError::not_found(format!("User '{trimmed}' not found")))?;

    store
        .update_user(
            target.id,
            UpdateUserInput {
                new_password: Some(new_password.to_owned()),
                ..Default::default()
            },
        )
        .await?;

    Ok(())
}

/// Disables TOTP 2FA and clears recovery codes/challenges for a user.
pub async fn run_reset_2fa(store: &Store, username: &str) -> AppResult<()> {
    let trimmed = username.trim();
    let target = store
        .get_user_by_username(trimmed)
        .await?
        .ok_or_else(|| AppError::not_found(format!("User '{trimmed}' not found")))?;

    store.disable_totp(target.id).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_default_cli_and_subcommands() {
        let configured = Cli::try_parse_from([
            "rustdeck",
            "--trust-proxy",
            "true",
            "--allow-unbound-register",
            "false",
            "--audit-retention-days",
            "30",
            "--cors-origin",
            "https://console.example.com",
            "--max-body-bytes",
            "1048576",
        ])
        .unwrap();
        assert!(configured.command.is_none());
        assert!(configured.config.trust_proxy);
        assert!(!configured.config.allow_unbound_register);
        assert_eq!(configured.config.audit_retention_days, 30);
        assert_eq!(configured.config.cors_origin, "https://console.example.com");
        assert_eq!(configured.config.max_body_bytes, 1_048_576);

        let init_admin = Cli::try_parse_from([
            "rustdeck",
            "--db",
            "init.db",
            "init-admin",
            "--user",
            "rootadmin",
            "--password",
            "StrongPass#2026",
            "--display-name",
            "Root Admin",
        ])
        .unwrap();
        assert_eq!(init_admin.config.db, "init.db");
        match init_admin.command {
            Some(CliCommand::InitAdmin {
                user,
                password,
                password_stdin,
                display_name,
            }) => {
                assert_eq!(user, "rootadmin");
                assert_eq!(password.as_deref(), Some("StrongPass#2026"));
                assert!(!password_stdin);
                assert_eq!(display_name, "Root Admin");
            }
            other => panic!("unexpected command: {other:?}"),
        }

        let reset_pw = Cli::try_parse_from([
            "rustdeck",
            "--db",
            "temp.db",
            "reset-password",
            "--user",
            "admin",
            "--password",
            "NewPass123",
        ])
        .unwrap();
        assert_eq!(reset_pw.config.db, "temp.db");
        match reset_pw.command {
            Some(CliCommand::ResetPassword {
                user,
                password,
                password_stdin,
            }) => {
                assert_eq!(user, "admin");
                assert_eq!(password.as_deref(), Some("NewPass123"));
                assert!(!password_stdin);
            }
            other => panic!("unexpected command: {other:?}"),
        }

        let reset_2fa = Cli::try_parse_from([
            "rustdeck",
            "reset-2fa",
            "--db",
            "temp2.db",
            "--user",
            "alice",
        ])
        .unwrap();
        assert_eq!(reset_2fa.config.db, "temp2.db");
        match reset_2fa.command {
            Some(CliCommand::Reset2fa { user }) => assert_eq!(user, "alice"),
            other => panic!("unexpected command: {other:?}"),
        }

        let migrate = Cli::try_parse_from([
            "rustdeck",
            "migrate-data",
            "--from",
            "sqlite://a.db",
            "--to",
            "sqlite://b.db",
            "--clear-target",
        ])
        .unwrap();
        match migrate.command {
            Some(CliCommand::MigrateData {
                from,
                to,
                clear_target,
                allow_empty_source,
                upgrade_source,
            }) => {
                assert_eq!(from, "sqlite://a.db");
                assert_eq!(to, "sqlite://b.db");
                assert!(clear_target);
                assert!(!allow_empty_source);
                assert!(!upgrade_source);
            }
            other => panic!("unexpected command: {other:?}"),
        }

        let hc = Cli::try_parse_from(["rustdeck", "healthcheck"]).unwrap();
        assert!(matches!(
            hc.command,
            Some(CliCommand::Healthcheck {
                url: None,
                timeout_secs: 3
            })
        ));
        assert_eq!(
            resolve_healthcheck_url("0.0.0.0:21114", None),
            "http://127.0.0.1:21114/healthz"
        );
        assert_eq!(
            resolve_healthcheck_url("[::]:8080", None),
            "http://[::1]:8080/healthz"
        );
        assert_eq!(
            resolve_healthcheck_url("127.0.0.2:21114", None),
            "http://127.0.0.2:21114/healthz"
        );
        assert_eq!(
            resolve_healthcheck_url("[2001:db8::1]:9090", None),
            "http://[2001:db8::1]:9090/healthz"
        );
        assert_eq!(
            resolve_healthcheck_url("0.0.0.0:21114", Some("http://127.0.0.1:9999/healthz")),
            "http://127.0.0.1:9999/healthz"
        );
    }
}
