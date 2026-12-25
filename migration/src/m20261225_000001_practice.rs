use loco_rs::schema::*;
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        create_table(
            m,
            "exams",
            &[
                ("id", ColType::PkAuto),
                ("school", ColType::String),
                ("name", ColType::String),
                ("date", ColType::Date),
            ],
            &[],
        )
        .await?;
        create_table(
            m,
            "topics",
            &[
                ("id", ColType::PkAuto),
                ("school", ColType::String),
                ("code", ColType::String),
                ("name", ColType::String),
                ("position", ColType::Integer),
            ],
            &[],
        )
        .await?;
        create_table(
            m,
            "tasks",
            &[
                ("id", ColType::PkAuto),
                ("key", ColType::StringUniq),
                ("number", ColType::Integer),
                ("title", ColType::String),
                ("text", ColType::TextNull),
            ],
            &[("exams", "")],
        )
        .await?;
        create_table(
            m,
            "items",
            &[
                ("id", ColType::PkAuto),
                ("key", ColType::StringUniq),
                ("position", ColType::Integer),
                ("kind", ColType::String),
                ("content", ColType::JsonBinary),
                // Never deleted, so that answers to it survive
                ("active", ColType::BooleanWithDefault(true)),
            ],
            &[("tasks", ""), ("topics", "")],
        )
        .await?;
        create_table(
            m,
            "answers",
            &[("id", ColType::PkAuto), ("correct", ColType::Boolean)],
            &[("users", ""), ("items", "")],
        )
        .await?;
        create_table(
            m,
            "user_achievements",
            &[("id", ColType::PkAuto), ("name", ColType::String)],
            &[("users", "")],
        )
        .await?;
        let indexes = "
            CREATE UNIQUE INDEX idx_exams_school_name ON exams (school, name);
            CREATE UNIQUE INDEX idx_topics_school_code ON topics (school, code);
            CREATE INDEX idx_tasks_exam ON tasks (exam_id);
            CREATE INDEX idx_items_task ON items (task_id);
            CREATE INDEX idx_items_topic ON items (topic_id);
            CREATE INDEX idx_answers_user_item ON answers (user_id, item_id);
            CREATE INDEX idx_answers_item ON answers (item_id);
            CREATE UNIQUE INDEX idx_user_achievements ON user_achievements (user_id, name);";
        m.get_connection().execute_unprepared(indexes).await?;
        Ok(())
    }

    async fn down(&self, m: &SchemaManager) -> Result<(), DbErr> {
        for table in [
            "user_achievements",
            "answers",
            "items",
            "tasks",
            "topics",
            "exams",
        ] {
            drop_table(m, table).await?;
        }
        Ok(())
    }
}
