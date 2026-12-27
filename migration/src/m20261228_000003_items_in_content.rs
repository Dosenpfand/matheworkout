use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        // `active` follows from the two reasons for a question not to be shown.
        // Which of the hidden ones are gone, the next import finds out.
        let sql = "
            ALTER TABLE items ADD COLUMN in_content boolean NOT NULL DEFAULT true;
            UPDATE items SET in_content = active OR hidden;
            ALTER TABLE items DROP COLUMN active;
            ALTER TABLE items ADD COLUMN active boolean NOT NULL
                GENERATED ALWAYS AS (in_content AND NOT hidden) STORED;";
        m.get_connection().execute_unprepared(sql).await?;
        Ok(())
    }

    async fn down(&self, m: &SchemaManager) -> Result<(), DbErr> {
        let sql = "
            ALTER TABLE items ALTER COLUMN active DROP EXPRESSION;
            ALTER TABLE items ALTER COLUMN active SET DEFAULT true, DROP COLUMN in_content;";
        m.get_connection().execute_unprepared(sql).await?;
        Ok(())
    }
}
