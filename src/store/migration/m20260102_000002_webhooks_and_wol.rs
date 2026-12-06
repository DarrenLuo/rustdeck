use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        for table in table_statements() {
            manager.create_table(table).await?;
        }
        for (col_name, stmt) in device_alter_statements() {
            if !manager.has_column("devices", col_name).await? {
                manager.alter_table(stmt).await?;
            }
        }
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(
                Table::drop()
                    .table(WebhookConfigs::Table)
                    .if_exists()
                    .to_owned(),
            )
            .await?;

        for (col_name, col_iden) in [
            ("watch_offline", Devices::WatchOffline),
            ("wol_broadcast", Devices::WolBroadcast),
            ("mac_address", Devices::MacAddress),
        ] {
            if manager.has_column("devices", col_name).await? {
                manager
                    .alter_table(
                        Table::alter()
                            .table(Devices::Table)
                            .drop_column(col_iden)
                            .to_owned(),
                    )
                    .await?;
            }
        }
        Ok(())
    }
}

pub(crate) fn table_statements() -> Vec<TableCreateStatement> {
    vec![
        Table::create()
            .table(WebhookConfigs::Table)
            .if_not_exists()
            .col(
                ColumnDef::new(WebhookConfigs::Id)
                    .big_integer()
                    .not_null()
                    .auto_increment()
                    .primary_key(),
            )
            .col(
                ColumnDef::new(WebhookConfigs::Name)
                    .string_len(191)
                    .not_null(),
            )
            .col(
                ColumnDef::new(WebhookConfigs::Provider)
                    .string_len(32)
                    .not_null(),
            )
            .col(ColumnDef::new(WebhookConfigs::Url).text().not_null())
            .col(
                ColumnDef::new(WebhookConfigs::Secret)
                    .string_len(255)
                    .not_null()
                    .default(""),
            )
            .col(ColumnDef::new(WebhookConfigs::EventsJson).text().not_null())
            .col(
                ColumnDef::new(WebhookConfigs::Enabled)
                    .integer()
                    .not_null()
                    .default(1),
            )
            .col(
                ColumnDef::new(WebhookConfigs::CreatedAt)
                    .big_integer()
                    .not_null(),
            )
            .col(
                ColumnDef::new(WebhookConfigs::UpdatedAt)
                    .big_integer()
                    .not_null(),
            )
            .to_owned(),
    ]
}

pub(crate) fn device_alter_statements() -> Vec<(&'static str, TableAlterStatement)> {
    vec![
        (
            "mac_address",
            Table::alter()
                .table(Devices::Table)
                .add_column(
                    ColumnDef::new(Devices::MacAddress)
                        .string_len(32)
                        .not_null()
                        .default(""),
                )
                .to_owned(),
        ),
        (
            "wol_broadcast",
            Table::alter()
                .table(Devices::Table)
                .add_column(
                    ColumnDef::new(Devices::WolBroadcast)
                        .string_len(64)
                        .not_null()
                        .default(""),
                )
                .to_owned(),
        ),
        (
            "watch_offline",
            Table::alter()
                .table(Devices::Table)
                .add_column(
                    ColumnDef::new(Devices::WatchOffline)
                        .integer()
                        .not_null()
                        .default(0),
                )
                .to_owned(),
        ),
    ]
}

#[derive(DeriveIden)]
enum WebhookConfigs {
    Table,
    Id,
    Name,
    Provider,
    Url,
    Secret,
    EventsJson,
    Enabled,
    CreatedAt,
    UpdatedAt,
}

#[derive(DeriveIden)]
enum Devices {
    Table,
    MacAddress,
    WolBroadcast,
    WatchOffline,
}
