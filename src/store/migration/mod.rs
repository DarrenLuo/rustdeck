pub mod legacy_sqlite;
mod m20260101_000001_initial_schema;
mod m20260102_000002_webhooks_and_wol;
mod m20260103_000003_shares_oidc_and_roles;
mod m20260104_000004_pat_and_device_events;
mod m20260105_000005_rendezvous_and_relays;
mod m20260106_000006_security_and_integrity;
mod m20260107_000007_ab_peers_order_index;

use sea_orm_migration::prelude::*;

pub struct Migrator;

#[async_trait::async_trait]
impl MigratorTrait for Migrator {
    fn migrations() -> Vec<Box<dyn MigrationTrait>> {
        vec![
            Box::new(m20260101_000001_initial_schema::Migration),
            Box::new(m20260102_000002_webhooks_and_wol::Migration),
            Box::new(m20260103_000003_shares_oidc_and_roles::Migration),
            Box::new(m20260104_000004_pat_and_device_events::Migration),
            Box::new(m20260105_000005_rendezvous_and_relays::Migration),
            Box::new(m20260106_000006_security_and_integrity::Migration),
            Box::new(m20260107_000007_ab_peers_order_index::Migration),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::m20260101_000001_initial_schema::{index_statements, table_statements};
    use super::m20260102_000002_webhooks_and_wol::{
        device_alter_statements, table_statements as v2_table_statements,
    };
    use super::m20260103_000003_shares_oidc_and_roles::{
        alter_statements as v3_alter_statements, index_statements as v3_index_statements,
        table_statements as v3_table_statements,
    };
    use super::m20260104_000004_pat_and_device_events::{
        index_statements as v4_index_statements, table_statements as v4_table_statements,
    };
    use super::m20260105_000005_rendezvous_and_relays::{
        alter_statements as v5_alter_statements, index_statements as v5_index_statements,
        table_statements as v5_table_statements,
    };
    use super::m20260106_000006_security_and_integrity as v6;
    use super::m20260107_000007_ab_peers_order_index as v7;
    use sea_orm_migration::prelude::{MysqlQueryBuilder, PostgresQueryBuilder, SqliteQueryBuilder};
    use std::collections::HashSet;

    #[test]
    fn migration_ddl_compiles_for_sqlite_postgres_and_mysql() {
        let mut tables = table_statements();
        assert_eq!(tables.len(), 12, "expected 12 initial schema tables");
        let v2_tables = v2_table_statements();
        assert_eq!(
            v2_tables.len(),
            1,
            "expected 1 v2 migration table (webhook_configs)"
        );
        tables.extend(v2_tables);
        let v3_tables = v3_table_statements();
        assert_eq!(
            v3_tables.len(),
            3,
            "expected 3 v3 migration tables (remote_shares, oidc_providers, oidc_user_links)"
        );
        tables.extend(v3_tables);
        let v4_tables = v4_table_statements();
        assert_eq!(
            v4_tables.len(),
            2,
            "expected 2 v4 migration tables (api_tokens, device_status_events)"
        );
        tables.extend(v4_tables);
        let v5_tables = v5_table_statements();
        assert_eq!(
            v5_tables.len(),
            2,
            "expected 2 v5 migration tables (rendezvous_peers, relay_nodes)"
        );
        tables.extend(v5_tables);
        assert_eq!(tables.len(), 20, "expected 20 total schema tables");

        tables.push(v6::guard_table());
        let mut indexes: Vec<_> = index_statements().into_iter().map(|(_, _, s)| s).collect();
        indexes.extend(v3_index_statements().into_iter().map(|(_, _, s)| s));
        indexes.extend(v4_index_statements().into_iter().map(|(_, _, s)| s));
        indexes.extend(v5_index_statements().into_iter().map(|(_, _, s)| s));
        indexes.extend(v6::index_statements().into_iter().map(|(_, _, s)| s));
        indexes.push(v7::index());
        assert!(!indexes.is_empty(), "expected non-empty index list");

        // Track TEXT columns per table on MySQL so we can verify neither PRIMARY KEY,
        // UNIQUE, nor CREATE INDEX touches any TEXT column.
        let mut mysql_text_cols: HashSet<(String, String)> = HashSet::new();

        for stmt in &tables {
            let sqlite_sql = stmt.to_string(SqliteQueryBuilder);
            let pg_sql = stmt.to_string(PostgresQueryBuilder);
            let mysql_sql = stmt.to_string(MysqlQueryBuilder);

            assert!(!sqlite_sql.is_empty());
            assert!(!pg_sql.is_empty());
            assert!(!mysql_sql.is_empty());
            assert!(
                mysql_sql
                    .to_uppercase()
                    .starts_with("CREATE TABLE IF NOT EXISTS"),
                "Unexpected MySQL CREATE TABLE: {mysql_sql}"
            );

            // Extract table name from `CREATE TABLE IF NOT EXISTS \`name\` (...)`
            let table_name = mysql_sql
                .split('`')
                .nth(1)
                .expect("MySQL table name quoted with backticks")
                .to_lowercase();

            // Inspect body inside top-level parentheses
            let open_paren = mysql_sql.find('(').expect("opening paren");
            let close_paren = mysql_sql.rfind(')').expect("closing paren");
            let body = &mysql_sql[open_paren + 1..close_paren];

            let mut table_text_cols = Vec::new();
            for clause in split_top_level_commas(body) {
                let trimmed = clause.trim();
                let upper = trimmed.to_uppercase();

                // Column definitions start with a backtick-quoted column name
                if let Some(after_first_tick) = trimmed.strip_prefix('`') {
                    if let Some((col_name, rest)) = after_first_tick.split_once('`') {
                        let rest_upper = rest.trim().to_uppercase();
                        let is_text_col = rest_upper == "TEXT"
                            || rest_upper.starts_with("TEXT ")
                            || rest_upper.contains(" LONGTEXT")
                            || rest_upper.contains(" MEDIUMTEXT")
                            || rest_upper.contains(" TINYTEXT");
                        if is_text_col {
                            assert!(
                                !rest_upper.contains("DEFAULT"),
                                "MySQL rejects DEFAULT on TEXT column `{table_name}`.`{col_name}`: {trimmed}"
                            );
                            assert!(
                                !rest_upper.contains("PRIMARY KEY"),
                                "MySQL rejects PRIMARY KEY on TEXT column `{table_name}`.`{col_name}`: {trimmed}"
                            );
                            assert!(
                                !rest_upper.contains("UNIQUE"),
                                "MySQL rejects UNIQUE on unbounded TEXT column `{table_name}`.`{col_name}`: {trimmed}"
                            );
                            table_text_cols.push(col_name.to_lowercase());
                            mysql_text_cols.insert((table_name.clone(), col_name.to_lowercase()));
                        }
                    }
                } else if upper.starts_with("PRIMARY KEY") {
                    for text_col in &table_text_cols {
                        let needle = format!("`{text_col}`");
                        assert!(
                            !trimmed.to_lowercase().contains(&needle),
                            "MySQL composite PRIMARY KEY references TEXT column `{table_name}`.`{text_col}`: {trimmed}"
                        );
                    }
                }
            }
        }

        // Verify v2 + v3 ALTER TABLE statements across all 3 dialects.
        let mut alters = device_alter_statements();
        assert_eq!(alters.len(), 3, "expected 3 v2 device alter statements");
        let v3_alters = v3_alter_statements();
        assert_eq!(v3_alters.len(), 2, "expected 2 v3 alter statements");
        alters.extend(v3_alters.into_iter().map(|(_, col, stmt)| (col, stmt)));
        let v5_alters = v5_alter_statements();
        assert_eq!(v5_alters.len(), 1, "expected 1 v5 alter statement");
        alters.extend(v5_alters.into_iter().map(|(_, col, stmt)| (col, stmt)));
        alters.extend(
            v6::alter_statements()
                .into_iter()
                .map(|(_, col, s)| (col, s)),
        );
        for (table, col, stmt) in v6::widen_secrets() {
            let mysql = stmt.to_string(MysqlQueryBuilder).to_uppercase();
            assert!(
                mysql.contains("MODIFY") && mysql.contains("TEXT") && !mysql.contains("DEFAULT"),
                "{mysql}"
            );
            assert!(
                stmt.to_string(PostgresQueryBuilder)
                    .to_uppercase()
                    .contains("TYPE TEXT")
            );
            mysql_text_cols.insert((table.into(), col.into()));
        }
        for (col_name, stmt) in &alters {
            let sqlite_sql = stmt.to_string(SqliteQueryBuilder);
            let pg_sql = stmt.to_string(PostgresQueryBuilder);
            let mysql_sql = stmt.to_string(MysqlQueryBuilder);

            assert!(
                sqlite_sql.to_uppercase().starts_with("ALTER TABLE"),
                "Unexpected SQLite ALTER TABLE for {col_name}: {sqlite_sql}"
            );
            assert!(
                pg_sql.to_uppercase().starts_with("ALTER TABLE"),
                "Unexpected Postgres ALTER TABLE for {col_name}: {pg_sql}"
            );
            assert!(
                mysql_sql.to_uppercase().starts_with("ALTER TABLE"),
                "Unexpected MySQL ALTER TABLE for {col_name}: {mysql_sql}"
            );
            assert!(
                sqlite_sql.contains(col_name),
                "SQLite alter missing {col_name}"
            );
            assert!(
                pg_sql.contains(col_name),
                "Postgres alter missing {col_name}"
            );
            assert!(
                mysql_sql.contains(col_name),
                "MySQL alter missing {col_name}"
            );
            let mysql_upper = mysql_sql.to_uppercase();
            assert!(
                !(mysql_upper.contains(" TEXT") && mysql_upper.contains("DEFAULT")),
                "MySQL rejects DEFAULT on TEXT column in ALTER TABLE: {mysql_sql}"
            );
        }

        for stmt in &indexes {
            let sqlite_sql = stmt.to_string(SqliteQueryBuilder);
            let pg_sql = stmt.to_string(PostgresQueryBuilder);
            let mysql_sql = stmt.to_string(MysqlQueryBuilder);

            assert!(!sqlite_sql.is_empty());
            assert!(!pg_sql.is_empty());
            assert!(!mysql_sql.is_empty());

            let mysql_upper = mysql_sql.to_uppercase();
            assert!(
                !mysql_upper.contains("IF NOT EXISTS"),
                "MySQL 8 does not support CREATE INDEX IF NOT EXISTS: {mysql_sql}"
            );

            // Check that no indexed column in MySQL is a TEXT column
            if let Some(on_idx) = mysql_upper.find(" ON ") {
                let after_on = &mysql_sql[on_idx + 4..];
                let table_name = after_on
                    .split('`')
                    .nth(1)
                    .expect("MySQL index table name")
                    .to_lowercase();
                if let (Some(open), Some(close)) = (after_on.find('('), after_on.rfind(')')) {
                    let cols_part = &after_on[open + 1..close];
                    for part in cols_part.split(',') {
                        if let Some(col_name) = part.split('`').nth(1) {
                            assert!(
                                !mysql_text_cols
                                    .contains(&(table_name.clone(), col_name.to_lowercase())),
                                "MySQL rejects index on unbounded TEXT column `{table_name}`.`{col_name}`: {mysql_sql}"
                            );
                        }
                    }
                }
            }
        }
    }

    fn split_top_level_commas(input: &str) -> Vec<&str> {
        let mut parts = Vec::new();
        let mut depth = 0usize;
        let mut start = 0usize;
        let mut in_single_quote = false;
        let bytes = input.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            match bytes[i] {
                b'\'' => in_single_quote = !in_single_quote,
                b'(' if !in_single_quote => depth += 1,
                b')' if !in_single_quote => depth = depth.saturating_sub(1),
                b',' if !in_single_quote && depth == 0 => {
                    parts.push(&input[start..i]);
                    start = i + 1;
                }
                _ => {}
            }
            i += 1;
        }
        if start <= input.len() {
            parts.push(&input[start..]);
        }
        parts
    }
}
