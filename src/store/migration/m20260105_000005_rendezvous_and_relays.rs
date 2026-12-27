use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

pub(crate) fn table_statements() -> Vec<TableCreateStatement> {
    vec![
        // 1. Built-in Rendezvous peer registry (persists peer UUID & Curve25519 PK across restarts)
        Table::create()
            .table(RendezvousPeers::Table)
            .if_not_exists()
            .col(
                ColumnDef::new(RendezvousPeers::PeerId)
                    .string_len(191)
                    .not_null()
                    .primary_key(),
            )
            .col(
                ColumnDef::new(RendezvousPeers::UuidB64)
                    .string_len(255)
                    .not_null(),
            )
            .col(
                ColumnDef::new(RendezvousPeers::PkB64)
                    .string_len(255)
                    .not_null(),
            )
            .col(
                ColumnDef::new(RendezvousPeers::LastIp)
                    .string_len(128)
                    .not_null()
                    .default(""),
            )
            .col(
                ColumnDef::new(RendezvousPeers::UpdatedAt)
                    .big_integer()
                    .not_null(),
            )
            .to_owned(),
        // 2. Managed multi-hbbr relay node pool (health-probed, CIDR & group routable)
        Table::create()
            .table(RelayNodes::Table)
            .if_not_exists()
            .col(
                ColumnDef::new(RelayNodes::Id)
                    .big_integer()
                    .not_null()
                    .auto_increment()
                    .primary_key(),
            )
            .col(
                ColumnDef::new(RelayNodes::Name)
                    .string_len(128)
                    .not_null()
                    .unique_key(),
            )
            .col(ColumnDef::new(RelayNodes::Host).string_len(255).not_null())
            .col(
                ColumnDef::new(RelayNodes::Region)
                    .string_len(64)
                    .not_null()
                    .default(""),
            )
            .col(
                ColumnDef::new(RelayNodes::CidrRules)
                    .string_len(1024)
                    .not_null()
                    .default(""),
            )
            .col(
                ColumnDef::new(RelayNodes::Weight)
                    .integer()
                    .not_null()
                    .default(100),
            )
            .col(
                ColumnDef::new(RelayNodes::Enabled)
                    .integer()
                    .not_null()
                    .default(1),
            )
            .col(
                ColumnDef::new(RelayNodes::IsDefault)
                    .integer()
                    .not_null()
                    .default(0),
            )
            .col(
                ColumnDef::new(RelayNodes::Healthy)
                    .integer()
                    .not_null()
                    .default(1),
            )
            .col(ColumnDef::new(RelayNodes::LastLatencyMs).integer().null())
            .col(
                ColumnDef::new(RelayNodes::LastCheckedAt)
                    .big_integer()
                    .null(),
            )
            .col(
                ColumnDef::new(RelayNodes::Notes)
                    .string_len(512)
                    .not_null()
                    .default(""),
            )
            .col(
                ColumnDef::new(RelayNodes::CreatedAt)
                    .big_integer()
                    .not_null(),
            )
            .col(
                ColumnDef::new(RelayNodes::UpdatedAt)
                    .big_integer()
                    .not_null(),
            )
            .to_owned(),
    ]
}

pub(crate) fn alter_statements() -> Vec<(&'static str, &'static str, TableAlterStatement)> {
    vec![(
        "device_groups",
        "relay_node_id",
        Table::alter()
            .table(DeviceGroups::Table)
            .add_column(
                ColumnDef::new(DeviceGroups::RelayNodeId)
                    .big_integer()
                    .null(),
            )
            .to_owned(),
    )]
}

pub(crate) fn index_statements() -> Vec<(&'static str, &'static str, IndexCreateStatement)> {
    vec![
        (
            "rendezvous_peers",
            "idx_rendezvous_peers_updated_at",
            Index::create()
                .name("idx_rendezvous_peers_updated_at")
                .table(RendezvousPeers::Table)
                .col(RendezvousPeers::UpdatedAt)
                .to_owned(),
        ),
        (
            "device_groups",
            "idx_device_groups_relay_node_id",
            Index::create()
                .name("idx_device_groups_relay_node_id")
                .table(DeviceGroups::Table)
                .col(DeviceGroups::RelayNodeId)
                .to_owned(),
        ),
    ]
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        for table in table_statements() {
            manager.create_table(table).await?;
        }
        for (table_name, col_name, stmt) in alter_statements() {
            if !manager.has_column(table_name, col_name).await? {
                manager.alter_table(stmt).await?;
            }
        }
        for (table_name, index_name, stmt) in index_statements() {
            if !manager.has_index(table_name, index_name).await? {
                manager.create_index(stmt).await?;
            }
        }
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let idx = "idx_device_groups_relay_node_id";
        if manager.has_index("device_groups", idx).await? {
            manager
                .drop_index(
                    Index::drop()
                        .table(DeviceGroups::Table)
                        .name(idx)
                        .to_owned(),
                )
                .await?;
        }
        if manager.has_column("device_groups", "relay_node_id").await? {
            manager
                .alter_table(
                    Table::alter()
                        .table(DeviceGroups::Table)
                        .drop_column(DeviceGroups::RelayNodeId)
                        .to_owned(),
                )
                .await?;
        }
        for table in [
            RelayNodes::Table.into_iden(),
            RendezvousPeers::Table.into_iden(),
        ] {
            manager
                .drop_table(Table::drop().table(table).if_exists().to_owned())
                .await?;
        }
        Ok(())
    }
}

#[derive(DeriveIden)]
enum RendezvousPeers {
    Table,
    PeerId,
    UuidB64,
    PkB64,
    LastIp,
    UpdatedAt,
}

#[derive(DeriveIden)]
enum RelayNodes {
    Table,
    Id,
    Name,
    Host,
    Region,
    CidrRules,
    Weight,
    Enabled,
    IsDefault,
    Healthy,
    LastLatencyMs,
    LastCheckedAt,
    Notes,
    CreatedAt,
    UpdatedAt,
}

#[derive(DeriveIden)]
enum DeviceGroups {
    Table,
    RelayNodeId,
}
