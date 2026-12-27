use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        // Pictures are put together from parts now; uploaded ones are gone.
        let sql = "
            DELETE FROM avatars;
            UPDATE users SET avatar_at = NULL;
            ALTER TABLE avatars DROP COLUMN image, ADD COLUMN look jsonb NOT NULL;";
        m.get_connection().execute_unprepared(sql).await?;
        Ok(())
    }

    async fn down(&self, m: &SchemaManager) -> Result<(), DbErr> {
        let sql = "
            DELETE FROM avatars;
            UPDATE users SET avatar_at = NULL;
            ALTER TABLE avatars DROP COLUMN look, ADD COLUMN image bytea NOT NULL;";
        m.get_connection().execute_unprepared(sql).await?;
        Ok(())
    }
}
