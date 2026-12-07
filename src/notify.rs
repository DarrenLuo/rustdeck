use crate::error::{AppError, AppResult};
use crate::store::{Store, WebhookConfig};
use serde_json::{Value, json};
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

fn http_client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .timeout(Duration::from_secs(8))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent("rustdeck")
            .build()
            .unwrap_or_else(|_| reqwest::Client::new())
    })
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
) -> AppResult<u16> {
    let url = wh.url.trim();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(AppError::bad_request(
            "Webhook URL must start with http:// or https://",
        ));
    }

    let payload = build_webhook_payload(&wh.provider, event, title, message, &wh.secret, &data);
    let mut req = http_client().post(url).json(&payload);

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
    if status.is_success() {
        Ok(code)
    } else {
        let mut buf = Vec::new();
        while let Ok(Some(chunk)) = resp.chunk().await {
            let remaining = MAX_WEBHOOK_ERROR_BODY_BYTES.saturating_sub(buf.len());
            if remaining == 0 {
                break;
            }
            let take = chunk.len().min(remaining);
            buf.extend_from_slice(&chunk[..take]);
            if buf.len() >= MAX_WEBHOOK_ERROR_BODY_BYTES {
                break;
            }
        }
        let body_text = String::from_utf8_lossy(&buf);
        let snippet: String = body_text.trim().chars().take(200).collect();
        if snippet.is_empty() {
            Err(AppError::bad_request(format!(
                "Webhook returned HTTP {code}"
            )))
        } else {
            Err(AppError::bad_request(format!(
                "Webhook returned HTTP {code}: {snippet}"
            )))
        }
    }
}

/// Asynchronously dispatches an event to all enabled Webhooks subscribed to `event`
/// on a bounded detached Tokio task so callers are never blocked by outbound HTTP latency.
pub fn dispatch_event(
    store: Store,
    event: &'static str,
    title: String,
    message: String,
    data: Value,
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
            match send_single_webhook(&wh, event, &title, &message, data.clone()).await {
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
