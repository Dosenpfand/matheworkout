use loco_rs::schema::*;
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        create_table(
            m,
            "duels",
            &[
                ("id", ColType::PkAuto),
                ("token", ColType::StringUniq),
                ("school", ColType::String),
                ("questions", ColType::Integer),
                // Per question
                ("seconds", ColType::Integer),
                ("started_at", ColType::TimestampWithTimeZoneNull),
                ("finished_at", ColType::TimestampWithTimeZoneNull),
                // When their browsers last asked for news, before the start
                ("seen_at", ColType::TimestampWithTimeZoneNull),
                ("opponent_seen_at", ColType::TimestampWithTimeZoneNull),
            ],
            &[("users", "")],
        )
        .await?;
        create_table(
            m,
            "duel_rounds",
            &[
                ("id", ColType::PkAuto),
                ("position", ColType::Integer),
                ("started_at", ColType::TimestampWithTimeZoneNull),
                ("closed_at", ColType::TimestampWithTimeZoneNull),
            ],
            &[("duels", ""), ("items", "")],
        )
        .await?;
        create_table(
            m,
            "duel_answers",
            &[
                ("id", ColType::PkAuto),
                ("given", ColType::JsonBinary),
                ("correct", ColType::Boolean),
                ("points", ColType::Integer),
            ],
            &[("duel_rounds", ""), ("users", "")],
        )
        .await?;
        let sql = "
            ALTER TABLE duels
                ADD COLUMN opponent_id bigint REFERENCES users (id) ON DELETE CASCADE,
                ADD COLUMN gave_up_id bigint REFERENCES users (id) ON DELETE CASCADE,
                ADD COLUMN rematch_id bigint REFERENCES duels (id) ON DELETE SET NULL;
            CREATE INDEX idx_duels_user ON duels (user_id);
            CREATE INDEX idx_duels_opponent ON duels (opponent_id);
            CREATE UNIQUE INDEX idx_duel_rounds ON duel_rounds (duel_id, position);
            CREATE UNIQUE INDEX idx_duel_answers ON duel_answers (duel_round_id, user_id);";
        m.get_connection().execute_unprepared(sql).await?;
        Ok(())
    }

    async fn down(&self, m: &SchemaManager) -> Result<(), DbErr> {
        for table in ["duel_answers", "duel_rounds", "duels"] {
            drop_table(m, table).await?;
        }
        Ok(())
    }
}
