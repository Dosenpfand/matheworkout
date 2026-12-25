use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        // Whether there really was a mistake
        let sql = "ALTER TABLE reports ADD COLUMN confirmed boolean NOT NULL DEFAULT false;";
        m.get_connection().execute_unprepared(sql).await?;
        Ok(())
    }

    async fn down(&self, m: &SchemaManager) -> Result<(), DbErr> {
        let sql = "ALTER TABLE reports DROP COLUMN confirmed;";
        m.get_connection().execute_unprepared(sql).await?;
        Ok(())
    }
}
