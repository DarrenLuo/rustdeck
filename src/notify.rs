use crate::error::{AppError, AppResult};
use crate::store::{Store, WebhookConfig};
use serde_json::{Value, json};
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::Semaphore;
use tracing::{debug, warn};

const MAX_WEBHOOK_ERROR_BODY_BYTES: usize = 4096;
const MAX_CONCURRENT_WEBHOOK_DISPATCHES: usize = 32;

pub const EVENT_CONN_INCOMING: &str = "conn_incoming";
pub const EVENT_LOGIN_SUCCESS: &str = "login_success";
pub const EVENT_LOGIN_RATE_LIMITED: &str = "login_rate_limited";
pub const EVENT_DEVICE_OFFLINE: &str = "device_offline";
pub const EVENT_DEVICE_ONLINE: &str = "device_online";
pub const EVENT_TEST: &str = "test";

fn restricted_address(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => {
            let [a, b, ..] = ip.octets();
            ip.is_loopback()
                || ip.is_unspecified()
                || ip.is_link_local()
                || ip.is_private()
                || ip.is_multicast()
                || ip.is_documentation()
                || a == 0
                || a >= 240
                || (a == 100 && (64..=127).contains(&b))
                || (a == 198 && (18..=19).contains(&b))
        }
        IpAddr::V6(ip) => {
            let [a, b, ..] = ip.segments();
            ip.is_loopback()
                || ip.is_unspecified()
                || ip.is_multicast()
                || ip.is_unicast_link_local()
                || ip.is_unique_local()
                || (a == 0x2001 && b == 0xdb8)
                || (a & 0xfff0 == 0x3ff0)
                || ip.to_ipv4().is_some()
        }
    }
}

pub(crate) struct OutboundTarget {
    url: reqwest::Url,
    addresses: Vec<SocketAddr>,
}

impl OutboundTarget {
    /// Pin checked DNS answers for this request, preserving the original Host and TLS name.
    pub(crate) fn client(
        &self,
        builder: reqwest::ClientBuilder,
    ) -> Result<reqwest::Client, String> {
        let mut builder = builder
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none());
        if let Some(domain) = self.url.domain()
            && !self.addresses.is_empty()
        {
            builder = builder.resolve_to_addrs(domain, &self.addresses);
        }
        builder
            .build()
            .map_err(|_| "Failed to initialize outbound HTTP client".to_owned())
    }
}

pub(crate) async fn validate_outbound_url(
    raw: &str,
    allow_private: bool,
) -> Result<OutboundTarget, String> {
    let url = reqwest::Url::parse(raw.trim()).map_err(|_| "Invalid outbound URL")?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err("Expected an HTTP(S) URL without embedded credentials".into());
    }
    let host = url.host_str().ok_or("Missing outbound host")?;
    let port = url.port_or_known_default().ok_or("Missing outbound port")?;
    let mut addresses = Vec::new();
    if !allow_private {
        let host = host.trim_start_matches('[').trim_end_matches(']');
        addresses = tokio::time::timeout(
            Duration::from_secs(5),
            tokio::net::lookup_host((host, port)),
        )
        .await
        .map_err(|_| "Outbound DNS lookup timed out")?
        .map_err(|_| "Failed to resolve outbound host")?
        .collect();
        if addresses.is_empty() || addresses.iter().any(|addr| restricted_address(addr.ip())) {
            return Err("Outbound address is not allowed by server policy".into());
        }
    }
    Ok(OutboundTarget { url, addresses })
}

fn dispatch_semaphore() -> &'static Arc<Semaphore> {
    static SEM: OnceLock<Arc<Semaphore>> = OnceLock::new();
    SEM.get_or_init(|| Arc::new(Semaphore::new(MAX_CONCURRENT_WEBHOOK_DISPATCHES)))
}

fn now_unix_ts() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Builds the JSON payload tailored to each supported Webhook provider.
pub fn build_webhook_payload(
    provider: &str,
    event: &str,
    title: &str,
    message: &str,
    secret: &str,
    data: &Value,
) -> Value {
    match provider.trim().to_ascii_lowercase().as_str() {
        "bark" => json!({
            "title": title,
            "body": message,
            "group": "RustDeck",
        }),
        "feishu" => json!({
            "msg_type": "text",
            "content": {
                "text": format!("[RustDeck] {title}\n{message}"),
            },
        }),
        "dingtalk" => json!({
            "msgtype": "text",
            "text": {
                "content": format!("[RustDeck] {title}\n{message}"),
            },
        }),
        "wecom" => json!({
            "msgtype": "text",
            "text": {
                "content": format!("[RustDeck] {title}\n{message}"),
            },
        }),
        "telegram" => json!({
            "chat_id": secret,
            "text": format!("[RustDeck] {title}\n{message}"),
        }),
        _ => json!({
            "event": event,
            "title": title,
            "message": message,
            "timestamp": now_unix_ts(),
            "data": data,
        }),
    }
}

/// Sends a single Webhook POST notification and returns the HTTP status code on 2xx success.
pub async fn send_single_webhook(
    wh: &WebhookConfig,
    event: &str,
    title: &str,
    message: &str,
    data: Value,
    allow_private: bool,
) -> AppResult<u16> {
    let target = validate_outbound_url(&wh.url, allow_private)
        .await
        .map_err(AppError::bad_request)?;
    let client = target
        .client(
            reqwest::Client::builder()
                .timeout(Duration::from_secs(8))
                .user_agent("rustdeck"),
        )
        .map_err(AppError::bad_request)?;

    let payload = build_webhook_payload(&wh.provider, event, title, message, &wh.secret, &data);
    let mut req = client.post(target.url).json(&payload);

    let secret = wh.secret.trim();
    if !secret.is_empty() && !wh.provider.trim().eq_ignore_ascii_case("telegram") {
        req = req.header("X-Webhook-Secret", secret);
    }

    let mut resp = req.send().await.map_err(|e| {
        // Strip URL from reqwest error so bot tokens embedded in webhook URLs never leak.
        AppError::bad_request(format!("Webhook request failed: {}", e.without_url()))
    })?;

    let status = resp.status();
    let code = status.as_u16();
    let provider = wh.provider.trim().to_ascii_lowercase();
    let field = match provider.as_str() {
        "wecom" | "dingtalk" => "errcode",
        "feishu" => "code",
        "telegram" => "ok",
        _ if status.is_success() => return Ok(code),
        _ => "",
    };
    let mut buf = Vec::new();
    while buf.len() < MAX_WEBHOOK_ERROR_BODY_BYTES {
        let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|_| AppError::bad_request("Webhook response interrupted"))?
        else {
            break;
        };
        let take = chunk.len().min(MAX_WEBHOOK_ERROR_BODY_BYTES - buf.len());
        buf.extend_from_slice(&chunk[..take]);
    }
    if !status.is_success() {
        let snippet: String = String::from_utf8_lossy(&buf)
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(200)
            .collect();
        return Err(AppError::bad_request(format!(
            "Webhook returned HTTP {code}: {snippet}"
        )));
    }

    let body: Value = serde_json::from_slice(&buf).map_err(|_| {
        AppError::bad_request(format!("Invalid or oversized {provider} webhook response"))
    })?;
    let result = &body[field];
    let ok = if field == "ok" {
        result == true
    } else {
        result == 0 || result == "0"
    };
    if !ok {
        let detail: String = result.to_string().chars().take(64).collect();
        return Err(AppError::bad_request(format!(
            "{provider} webhook delivery failed ({field}={detail})"
        )));
    }
    Ok(code)
}

/// Background and remote session callers only have a Store. Use the same
/// process settings as the server, failing closed outside the server CLI.
pub fn dispatch_event(
    store: Store,
    event: &'static str,
    title: String,
    message: String,
    data: Value,
) {
    use clap::Parser;
    static ALLOW_PRIVATE: OnceLock<bool> = OnceLock::new();
    let allow_private = *ALLOW_PRIVATE.get_or_init(|| {
        crate::cli::Cli::try_parse().is_ok_and(|cli| cli.config.allow_private_outbound)
    });
    dispatch_event_with_options(store, event, title, message, data, allow_private);
}

/// Asynchronously dispatches an event to all enabled Webhooks subscribed to `event`
/// on a bounded detached Tokio task so callers are never blocked by outbound HTTP latency.
pub(crate) fn dispatch_event_with_options(
    store: Store,
    event: &'static str,
    title: String,
    message: String,
    data: Value,
    allow_private: bool,
) {
    let Ok(permit) = dispatch_semaphore().clone().try_acquire_owned() else {
        warn!(
            event,
            "Skipping webhook dispatch: maximum concurrent webhook deliveries reached"
        );
        return;
    };

    tokio::spawn(async move {
        let _permit = permit;
        let webhooks = match store.list_enabled_webhooks_for_event(event).await {
            Ok(list) => list,
            Err(err) => {
                warn!(event, error = %err, "Failed to query webhooks for event");
                return;
            }
        };

        for wh in webhooks {
            match send_single_webhook(&wh, event, &title, &message, data.clone(), allow_private)
                .await
            {
                Ok(status) => {
                    debug!(
                        webhook_id = wh.id,
                        webhook_name = %wh.name,
                        provider = %wh.provider,
                        event,
                        status,
                        "Webhook notification delivered"
                    );
                }
                Err(err) => {
                    warn!(
                        webhook_id = wh.id,
                        webhook_name = %wh.name,
                        provider = %wh.provider,
                        event,
                        error = %err,
                        "Webhook notification delivery failed"
                    );
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn outbound_policy_blocks_special_addresses_and_invalid_schemes() {
        for host in [
            "127.1.2.3",
            "127.1",
            "0.0.0.0",
            "10.1.2.3",
            "172.31.1.1",
            "192.168.1.2",
            "100.64.0.1",
            "169.254.169.254",
            "192.0.2.1",
            "224.1.1.1",
            "[::]",
            "[::1]",
            "[::ffff:127.0.0.1]",
            "[fd00:ec2::254]",
            "[fe80::1]",
            "[ff02::2]",
            "[2001:db8::1]",
            "localhost",
        ] {
            let url = format!("http://{host}/");
            assert!(validate_outbound_url(&url, false).await.is_err(), "{host}");
            assert!(validate_outbound_url(&url, true).await.is_ok(), "{host}");
        }
        assert!(
            validate_outbound_url("https://1.1.1.1", false)
                .await
                .is_ok()
        );
        assert!(
            validate_outbound_url("ftp://example.org", true)
                .await
                .is_err()
        );
    }

    #[test]
    fn payload_formats_for_all_six_providers() {
        let data = json!({ "device_id": "123456789" });

        let bark =
            build_webhook_payload("bark", EVENT_CONN_INCOMING, "Title", "Body", "sec", &data);
        assert_eq!(bark["title"], "Title");
        assert_eq!(bark["body"], "Body");
        assert_eq!(bark["group"], "RustDeck");

        let feishu =
            build_webhook_payload("feishu", EVENT_CONN_INCOMING, "Title", "Body", "sec", &data);
        assert_eq!(feishu["msg_type"], "text");
        assert_eq!(feishu["content"]["text"], "[RustDeck] Title\nBody");

        let dingtalk = build_webhook_payload(
            "dingtalk",
            EVENT_LOGIN_SUCCESS,
            "Title",
            "Body",
            "sec",
            &data,
        );
        assert_eq!(dingtalk["msgtype"], "text");
        assert_eq!(dingtalk["text"]["content"], "[RustDeck] Title\nBody");

        let wecom =
            build_webhook_payload("wecom", EVENT_DEVICE_OFFLINE, "Title", "Body", "sec", &data);
        assert_eq!(wecom["msgtype"], "text");
        assert_eq!(wecom["text"]["content"], "[RustDeck] Title\nBody");

        let telegram = build_webhook_payload(
            "telegram",
            EVENT_DEVICE_ONLINE,
            "Title",
            "Body",
            "987654321",
            &data,
        );
        assert_eq!(telegram["chat_id"], "987654321");
        assert_eq!(telegram["text"], "[RustDeck] Title\nBody");

        let generic = build_webhook_payload("generic", EVENT_TEST, "Title", "Body", "sec", &data);
        assert_eq!(generic["event"], EVENT_TEST);
        assert_eq!(generic["title"], "Title");
        assert_eq!(generic["message"], "Body");
        assert_eq!(generic["data"], data);
        assert!(generic["timestamp"].as_i64().unwrap_or(0) > 0);
    }
}
