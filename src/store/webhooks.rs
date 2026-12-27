use crate::crypto::{PURPOSE_WEBHOOK_SECRET, SecretCipher};
use crate::error::{AppError, AppResult};
use crate::store::entities::webhook_config;
use crate::store::{Store, now_ts};
use sea_orm::{
    ActiveModelTrait, ActiveValue::NotSet, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, Set,
};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub const VALID_WEBHOOK_PROVIDERS: &[&str] =
    &["generic", "bark", "telegram", "feishu", "dingtalk", "wecom"];

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebhookConfig {
    pub id: i64,
    pub name: String,
    pub provider: String,
    pub url: String,
    pub secret: String,
    pub events: Vec<String>,
    pub enabled: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct WebhookPublicView {
    pub id: i64,
    pub name: String,
    pub provider: String,
    pub url: String,
    pub has_secret: bool,
    pub events: Vec<String>,
    pub enabled: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

impl WebhookConfig {
    pub fn public_view(&self) -> WebhookPublicView {
        WebhookPublicView {
            id: self.id,
            name: self.name.clone(),
            provider: self.provider.clone(),
            url: self.url.clone(),
            has_secret: !self.secret.is_empty(),
            events: self.events.clone(),
            enabled: self.enabled,
            created_at: self.created_at,
            updated_at: self.updated_at,
        }
    }
}

fn optional_secret<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(Option::<String>::deserialize(d)?.unwrap_or_default())
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpsertWebhookInput {
    pub name: String,
    pub provider: String,
    pub url: String,
    #[serde(default, deserialize_with = "optional_secret")]
    pub secret: String,
    #[serde(default)]
    pub events: Vec<String>,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

pub(crate) struct NormalizedWebhook {
    pub name: String,
    pub provider: String,
    pub url: String,
    pub secret: String,
    pub events_json: String,
    pub enabled: i32,
}

pub(crate) fn validate_and_normalize_webhook(
    name: &str,
    provider: &str,
    url: &str,
    secret: &str,
    events: &[String],
    enabled: bool,
) -> AppResult<NormalizedWebhook> {
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err(AppError::bad_request("Webhook name is required"));
    }

    let provider = provider.trim().to_lowercase();
    if !VALID_WEBHOOK_PROVIDERS.contains(&provider.as_str()) {
        return Err(AppError::bad_request(
            "Invalid webhook provider (supported: generic, bark, telegram, feishu, dingtalk, wecom)",
        ));
    }

    let url = url.trim().to_string();
    let valid_url = (url.starts_with("http://") && url.len() > "http://".len())
        || (url.starts_with("https://") && url.len() > "https://".len());
    if !valid_url {
        return Err(AppError::bad_request(
            "Webhook URL must start with http:// or https://",
        ));
    }

    let secret = secret.trim().to_string();

    let mut seen = HashSet::new();
    let mut clean_events = Vec::new();
    for ev in events {
        let trimmed = ev.trim();
        if !trimmed.is_empty() && seen.insert(trimmed.to_string()) {
            clean_events.push(trimmed.to_string());
        }
    }
    let events_json = serde_json::to_string(&clean_events).unwrap_or_else(|_| "[]".to_string());

    Ok(NormalizedWebhook {
        name,
        provider,
        url,
        secret,
        events_json,
        enabled: if enabled { 1 } else { 0 },
    })
}

fn model_to_webhook(m: webhook_config::Model, cipher: &SecretCipher) -> AppResult<WebhookConfig> {
    let events: Vec<String> = serde_json::from_str(&m.events_json).unwrap_or_default();
    let secret = cipher.decrypt(PURPOSE_WEBHOOK_SECRET, &m.secret)?;
    Ok(WebhookConfig {
        id: m.id,
        name: m.name,
        provider: m.provider,
        url: m.url,
        secret,
        events,
        enabled: m.enabled != 0,
        created_at: m.created_at,
        updated_at: m.updated_at,
    })
}

impl Store {
    pub async fn list_webhooks(&self) -> AppResult<Vec<WebhookConfig>> {
        let models = webhook_config::Entity::find()
            .order_by_asc(webhook_config::Column::Id)
            .all(self.db())
            .await?;
        models
            .into_iter()
            .map(|m| model_to_webhook(m, self.cipher()))
            .collect()
    }

    pub async fn get_webhook(&self, id: i64) -> AppResult<WebhookConfig> {
        let model = webhook_config::Entity::find_by_id(id)
            .one(self.db())
            .await?
            .ok_or_else(|| AppError::not_found("Webhook not found"))?;
        model_to_webhook(model, self.cipher())
    }

    pub async fn create_webhook(&self, input: UpsertWebhookInput) -> AppResult<WebhookConfig> {
        let norm = validate_and_normalize_webhook(
            &input.name,
            &input.provider,
            &input.url,
            &input.secret,
            &input.events,
            input.enabled,
        )?;
        let now = now_ts();
        let stored_secret = self
            .cipher()
            .encrypt(PURPOSE_WEBHOOK_SECRET, &norm.secret)?;

        let active = webhook_config::ActiveModel {
            id: NotSet,
            name: Set(norm.name),
            provider: Set(norm.provider),
            url: Set(norm.url),
            secret: Set(stored_secret),
            events_json: Set(norm.events_json),
            enabled: Set(norm.enabled),
            created_at: Set(now),
            updated_at: Set(now),
        };
        let created = active.insert(self.db()).await?;
        model_to_webhook(created, self.cipher())
    }

    pub async fn update_webhook(
        &self,
        id: i64,
        input: UpsertWebhookInput,
    ) -> AppResult<WebhookConfig> {
        self.update_webhook_with_options(id, input, false).await
    }
    pub async fn update_webhook_with_options(
        &self,
        id: i64,
        input: UpsertWebhookInput,
        clear_secret: bool,
    ) -> AppResult<WebhookConfig> {
        let norm = validate_and_normalize_webhook(
            &input.name,
            &input.provider,
            &input.url,
            &input.secret,
            &input.events,
            input.enabled,
        )?;
        let existing = webhook_config::Entity::find_by_id(id)
            .one(self.db())
            .await?
            .ok_or_else(|| AppError::not_found("Webhook not found"))?;

        let stored_secret = self
            .cipher()
            .encrypt(PURPOSE_WEBHOOK_SECRET, &norm.secret)?;
        let mut active: webhook_config::ActiveModel = existing.into();
        active.name = Set(norm.name);
        active.provider = Set(norm.provider);
        active.url = Set(norm.url);
        if clear_secret {
            active.secret = Set(String::new());
        } else if !norm.secret.is_empty() {
            active.secret = Set(stored_secret);
        }
        active.events_json = Set(norm.events_json);
        active.enabled = Set(norm.enabled);
        active.updated_at = Set(now_ts());
        let updated = active.update(self.db()).await?;
        model_to_webhook(updated, self.cipher())
    }

    pub async fn delete_webhook(&self, id: i64) -> AppResult<()> {
        let res = webhook_config::Entity::delete_by_id(id)
            .exec(self.db())
            .await?;
        if res.rows_affected == 0 {
            return Err(AppError::not_found("Webhook not found"));
        }
        Ok(())
    }

    pub async fn list_enabled_webhooks_for_event(
        &self,
        event: &str,
    ) -> AppResult<Vec<WebhookConfig>> {
        let event = event.trim();
        if event.is_empty() {
            return Ok(Vec::new());
        }
        let models = webhook_config::Entity::find()
            .filter(webhook_config::Column::Enabled.ne(0))
            .order_by_asc(webhook_config::Column::Id)
            .all(self.db())
            .await?;
        let mut out = Vec::with_capacity(models.len());
        for m in models {
            let wh = model_to_webhook(m, self.cipher())?;
            if wh.events.iter().any(|e| e == event || e == "*") {
                out.push(wh);
            }
        }
        Ok(out)
    }
}
