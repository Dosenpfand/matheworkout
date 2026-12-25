use loco_rs::schema::*;
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        create_table(
            m,
            "class_exams",
            &[
                ("id", ColType::PkAuto),
                ("starts_on", ColType::Date),
                ("due_on", ColType::Date),
                ("timed", ColType::Boolean),
            ],
            &[("learning_groups", ""), ("exams", "")],
        )
        .await?;
        // Without the class exam it is one of the student's own.
        let sql = "
            CREATE INDEX idx_class_exams_group ON class_exams (learning_group_id);
            ALTER TABLE simulations ADD COLUMN class_exam_id bigint
                REFERENCES class_exams (id) ON DELETE SET NULL;
            CREATE UNIQUE INDEX idx_simulations_class_exam ON simulations (class_exam_id, user_id);";
        m.get_connection().execute_unprepared(sql).await?;
        Ok(())
    }

    async fn down(&self, m: &SchemaManager) -> Result<(), DbErr> {
        let sql = "ALTER TABLE simulations DROP COLUMN class_exam_id;";
        m.get_connection().execute_unprepared(sql).await?;
        drop_table(m, "class_exams").await
    }
}
