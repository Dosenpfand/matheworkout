use loco_rs::schema::*;
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        // A table of its own, so that the picture is not loaded with the user.
        create_table(
            m,
            "avatars",
            &[("id", ColType::PkAuto), ("image", ColType::Blob)],
            &[("users", "")],
        )
        .await?;
        let sql = "
            CREATE UNIQUE INDEX idx_avatars_user ON avatars (user_id);
            ALTER TABLE users ADD avatar_at timestamptz;";
        m.get_connection().execute_unprepared(sql).await?;
        Ok(())
    }

    async fn down(&self, m: &SchemaManager) -> Result<(), DbErr> {
        remove_column(m, "users", "avatar_at").await?;
        drop_table(m, "avatars").await
    }
}
