use sea_orm::{ConnectionTrait, DatabaseBackend};
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

pub(crate) fn guard_table() -> TableCreateStatement {
    Table::create()
        .table("store_guards")
        .if_not_exists()
        .col(ColumnDef::new("id").integer().not_null().primary_key())
        .col(ColumnDef::new("revision").big_integer().not_null())
        .to_owned()
}

pub(crate) fn alter_statements() -> Vec<(&'static str, &'static str, TableAlterStatement)> {
    [
        (
            "oidc_user_links",
            "provider_id",
            ColumnDef::new("provider_id")
                .big_integer()
                .null()
                .to_owned(),
        ),
        (
            "oidc_user_links",
            "issuer",
            ColumnDef::new("issuer")
                .string_len(512)
                .not_null()
                .default("")
                .to_owned(),
        ),
        (
            "strategies",
            "revision",
            ColumnDef::new("revision")
                .big_integer()
                .not_null()
                .default(0)
                .to_owned(),
        ),
        (
            "rendezvous_peers",
            "last_seen_at",
            ColumnDef::new("last_seen_at")
                .big_integer()
                .not_null()
                .default(0)
                .to_owned(),
        ),
    ]
    .into_iter()
    .map(|(table, name, column)| {
        (
            table,
            name,
            Table::alter().table(table).add_column(column).to_owned(),
        )
    })
    .collect()
}

pub(crate) fn widen_secrets() -> Vec<(&'static str, &'static str, TableAlterStatement)> {
    [
        ("ab_peers", "password"),
        ("webhook_configs", "secret"),
        ("oidc_providers", "client_secret"),
    ]
    .into_iter()
    .map(|(table, name)| {
        (
            table,
            name,
            Table::alter()
                .table(table)
                .modify_column(ColumnDef::new(name).text().not_null())
                .to_owned(),
        )
    })
    .collect()
}

pub(crate) fn index_statements() -> Vec<(&'static str, &'static str, IndexCreateStatement)> {
    [
        (
            "oidc_user_links",
            "idx_oidc_user_links_provider_id_sub",
            "provider_id",
        ),
        (
            "remote_shares",
            "idx_remote_shares_created_by_user_id",
            "created_by_user_id",
        ),
        ("api_tokens", "idx_api_tokens_expires_at", "expires_at"),
        (
            "rendezvous_peers",
            "idx_rendezvous_peers_last_seen_at",
            "last_seen_at",
        ),
    ]
    .into_iter()
    .map(|(table, name, col)| {
        let mut idx = Index::create();
        idx.name(name).table(table).col(col);
        if table == "oidc_user_links" {
            idx.col("subject");
        }
        (table, name, idx)
    })
    .collect()
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let db = manager.get_connection();
        manager.create_table(guard_table()).await?;
        // These rows let independent processes serialize writers even when the
        // protected tables are empty. No application data lives here.
        for id in 1..=5 {
            db.execute_unprepared(&format!("INSERT INTO store_guards (id, revision) SELECT {id}, 0 WHERE NOT EXISTS (SELECT 1 FROM store_guards WHERE id={id})")).await?;
        }
        for (table, name, stmt) in alter_statements() {
            if !manager.has_column(table, name).await? {
                manager.alter_table(stmt).await?;
            }
        }
        // SQLite already gives VARCHAR unbounded TEXT affinity.
        if db.get_database_backend() != DatabaseBackend::Sqlite {
            for (_, _, stmt) in widen_secrets() {
                manager.alter_table(stmt).await?;
            }
        }
        db.execute_unprepared("UPDATE strategies SET revision=updated_at WHERE revision=0")
            .await?;
        db.execute_unprepared(
            "UPDATE rendezvous_peers SET last_seen_at=updated_at WHERE last_seen_at=0",
        )
        .await?;
        let issuer = match db.get_database_backend() {
            DatabaseBackend::Sqlite => "rtrim(trim(p.issuer), '/')",
            _ => "TRIM(TRAILING '/' FROM TRIM(p.issuer))",
        };
        db.execute_unprepared(&format!(
            "UPDATE oidc_user_links SET
             provider_id=(SELECT p.id FROM oidc_providers p WHERE p.name=oidc_user_links.provider_name),
             issuer=COALESCE((SELECT {issuer} FROM oidc_providers p WHERE p.name=oidc_user_links.provider_name),'')
             WHERE provider_id IS NULL"
        )).await?;
        for (table, name, stmt) in index_statements() {
            if !manager.has_index(table, name).await? {
                manager.create_index(stmt).await?;
            }
        }
        Ok(())
    }
    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        for (table, name, _) in index_statements() {
            if manager.has_index(table, name).await? {
                manager
                    .drop_index(Index::drop().table(table).name(name).to_owned())
                    .await?;
            }
        }
        for (table, name, _) in alter_statements() {
            if manager.has_column(table, name).await? {
                manager
                    .alter_table(Table::alter().table(table).drop_column(name).to_owned())
                    .await?;
            }
        }
        // Keep widened columns to avoid truncating ciphertext on rollback.
        manager
            .drop_table(Table::drop().table("store_guards").if_exists().to_owned())
            .await?;
        Ok(())
    }
}
