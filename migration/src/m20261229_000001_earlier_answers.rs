use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        // Answers on the previous site, to questions that do not exist here
        let sql = "ALTER TABLE users
            ADD COLUMN earlier_answers integer NOT NULL DEFAULT 0,
            ADD COLUMN earlier_correct integer NOT NULL DEFAULT 0;";
        m.get_connection().execute_unprepared(sql).await?;
        Ok(())
    }

    async fn down(&self, m: &SchemaManager) -> Result<(), DbErr> {
        let sql = "ALTER TABLE users DROP COLUMN earlier_answers, DROP COLUMN earlier_correct;";
        m.get_connection().execute_unprepared(sql).await?;
        Ok(())
    }
}
