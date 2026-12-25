use loco_rs::schema::*;
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        add_column(m, "users", "matura_on", ColType::DateNull).await?;
        add_column(m, "users", "weekly_goal", ColType::IntegerNull).await
    }

    async fn down(&self, m: &SchemaManager) -> Result<(), DbErr> {
        remove_column(m, "users", "weekly_goal").await?;
        remove_column(m, "users", "matura_on").await
    }
}
