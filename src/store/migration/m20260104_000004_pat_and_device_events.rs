use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

pub fn table_statements() -> Vec<TableCreateStatement> {
    vec![
        // 1. Scoped Personal Access Tokens (PATs) for automation & Prometheus scraping
        Table::create()
            .table(ApiTokens::Table)
            .if_not_exists()
            .col(
                ColumnDef::new(ApiTokens::Id)
                    .big_integer()
                    .not_null()
                    .auto_increment()
                    .primary_key(),
            )
            .col(ColumnDef::new(ApiTokens::UserId).big_integer().not_null())
            .col(
                ColumnDef::new(ApiTokens::Name)
                    .string_len(128)
                    .not_null()
                    .default(""),
            )
            .col(
                ColumnDef::new(ApiTokens::TokenPrefix)
                    .string_len(32)
                    .not_null(),
            )
            .col(
                ColumnDef::new(ApiTokens::TokenHash)
                    .string_len(128)
                    .not_null()
                    .unique_key(),
            )
            .col(
                ColumnDef::new(ApiTokens::Scopes)
                    .string_len(512)
                    .not_null()
                    .default(""),
            )
            .col(
                ColumnDef::new(ApiTokens::ExpiresAt)
                    .big_integer()
                    .not_null()
                    .default(0),
            )
            .col(
                ColumnDef::new(ApiTokens::LastUsedAt)
                    .big_integer()
                    .not_null()
                    .default(0),
            )
            .col(
                ColumnDef::new(ApiTokens::LastUsedIp)
                    .string_len(128)
                    .not_null()
                    .default(""),
            )
            .col(
                ColumnDef::new(ApiTokens::Revoked)
                    .integer()
                    .not_null()
                    .default(0),
            )
            .col(
                ColumnDef::new(ApiTokens::CreatedAt)
                    .big_integer()
                    .not_null(),
            )
            .foreign_key(
                ForeignKey::create()
                    .from(ApiTokens::Table, ApiTokens::UserId)
                    .to(Users::Table, Users::Id)
                    .on_delete(ForeignKeyAction::Cascade),
            )
            .to_owned(),
        // 2. Device online/offline transition events for availability timeline & SLA tracking
        Table::create()
            .table(DeviceStatusEvents::Table)
            .if_not_exists()
            .col(
                ColumnDef::new(DeviceStatusEvents::Id)
                    .big_integer()
                    .not_null()
                    .auto_increment()
                    .primary_key(),
            )
            .col(
                ColumnDef::new(DeviceStatusEvents::DeviceId)
                    .string_len(128)
                    .not_null(),
            )
            .col(
                ColumnDef::new(DeviceStatusEvents::Status)
                    .string_len(16)
                    .not_null(),
            )
            .col(
                ColumnDef::new(DeviceStatusEvents::Ip)
                    .string_len(128)
                    .not_null()
                    .default(""),
            )
            .col(
                ColumnDef::new(DeviceStatusEvents::RecordedAt)
                    .big_integer()
                    .not_null(),
            )
            .to_owned(),
    ]
}

pub fn index_statements() -> Vec<(&'static str, &'static str, IndexCreateStatement)> {
    vec![
        (
            "api_tokens",
            "idx_api_tokens_user_id",
            Index::create()
                .name("idx_api_tokens_user_id")
                .table(ApiTokens::Table)
                .col(ApiTokens::UserId)
                .to_owned(),
        ),
        (
            "device_status_events",
            "idx_device_status_events_device_time",
            Index::create()
                .name("idx_device_status_events_device_time")
                .table(DeviceStatusEvents::Table)
                .col(DeviceStatusEvents::DeviceId)
                .col(DeviceStatusEvents::RecordedAt)
                .to_owned(),
        ),
        (
            "device_status_events",
            "idx_device_status_events_recorded_at",
            Index::create()
                .name("idx_device_status_events_recorded_at")
                .table(DeviceStatusEvents::Table)
                .col(DeviceStatusEvents::RecordedAt)
                .to_owned(),
        ),
    ]
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        for stmt in table_statements() {
            manager.create_table(stmt).await?;
        }
        for (table, index_name, stmt) in index_statements() {
            if !manager.has_index(table, index_name).await? {
                manager.create_index(stmt).await?;
            }
        }
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(
                Table::drop()
                    .table(DeviceStatusEvents::Table)
                    .if_exists()
                    .to_owned(),
            )
            .await?;
        manager
            .drop_table(Table::drop().table(ApiTokens::Table).if_exists().to_owned())
            .await?;
        Ok(())
    }
}

#[derive(DeriveIden)]
enum Users {
    Table,
    Id,
}

#[derive(DeriveIden)]
enum ApiTokens {
    Table,
    Id,
    UserId,
    Name,
    TokenPrefix,
    TokenHash,
    Scopes,
    ExpiresAt,
    LastUsedAt,
    LastUsedIp,
    Revoked,
    CreatedAt,
}

#[derive(DeriveIden)]
enum DeviceStatusEvents {
    Table,
    Id,
    DeviceId,
    Status,
    Ip,
    RecordedAt,
}
