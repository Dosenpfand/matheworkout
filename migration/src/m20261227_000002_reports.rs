use loco_rs::schema::*;
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        // A report outlives the account it came from, without the name.
        create_table(
            m,
            "reports",
            &[
                ("id", ColType::PkAuto),
                ("kind", ColType::String),
                ("text", ColType::Text),
                ("resolved_at", ColType::TimestampWithTimeZoneNull),
            ],
            &[("users?", ""), ("items", "")],
        )
        .await?;
        let sql = "CREATE UNIQUE INDEX idx_reports_open ON reports (user_id, item_id)
            WHERE resolved_at IS NULL;";
        m.get_connection().execute_unprepared(sql).await?;
        Ok(())
    }

    async fn down(&self, m: &SchemaManager) -> Result<(), DbErr> {
        drop_table(m, "reports").await
    }
}
