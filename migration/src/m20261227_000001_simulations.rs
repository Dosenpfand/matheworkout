use loco_rs::schema::*;
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        create_table(
            m,
            "simulations",
            &[
                ("id", ColType::PkAuto),
                // Without a time limit nothing
                ("ends_at", ColType::TimestampWithTimeZoneNull),
                ("finished_at", ColType::TimestampWithTimeZoneNull),
                ("points", ColType::IntegerNull),
                ("max_points", ColType::IntegerNull),
                ("grade", ColType::IntegerNull),
            ],
            &[("users", ""), ("exams", "")],
        )
        .await?;
        create_table(
            m,
            "simulation_items",
            &[
                ("id", ColType::PkAuto),
                ("given", ColType::JsonBinaryNull),
                ("correct", ColType::BooleanNull),
                ("skipped", ColType::BooleanWithDefault(false)),
            ],
            &[("simulations", ""), ("items", "")],
        )
        .await?;
        create_table(
            m,
            "attempts",
            &[
                ("id", ColType::PkAuto),
                ("kind", ColType::String),
                ("key", ColType::String),
            ],
            &[],
        )
        .await?;
        let sql = "
            CREATE UNIQUE INDEX idx_simulations_running ON simulations (user_id) WHERE finished_at IS NULL;
            CREATE INDEX idx_simulations_user ON simulations (user_id);
            CREATE UNIQUE INDEX idx_simulation_items ON simulation_items (simulation_id, item_id);
            CREATE INDEX idx_attempts ON attempts (kind, key, created_at);";
        m.get_connection().execute_unprepared(sql).await?;
        Ok(())
    }

    async fn down(&self, m: &SchemaManager) -> Result<(), DbErr> {
        for table in ["attempts", "simulation_items", "simulations"] {
            drop_table(m, table).await?;
        }
        Ok(())
    }
}
