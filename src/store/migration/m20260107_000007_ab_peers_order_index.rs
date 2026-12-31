use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

const NAME: &str = "idx_ab_peers_guid_created_peer";

pub(super) fn index() -> IndexCreateStatement {
    Index::create()
        .name(NAME)
        .table("ab_peers")
        .col("ab_guid")
        .col("created_at")
        .col("peer_id")
        .to_owned()
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        if !manager.has_index("ab_peers", NAME).await? {
            manager.create_index(index()).await?;
        }
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        if manager.has_index("ab_peers", NAME).await? {
            manager
                .drop_index(Index::drop().table("ab_peers").name(NAME).to_owned())
                .await?;
        }
        Ok(())
    }
}
