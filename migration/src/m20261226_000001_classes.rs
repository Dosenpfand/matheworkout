use loco_rs::schema::*;
use sea_orm_migration::prelude::*;

#[derive(DeriveMigrationName)]
pub struct Migration;

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        // `user_id` is the teacher who owns the class or assignment.
        create_table(
            m,
            "learning_groups",
            &[
                ("id", ColType::PkAuto),
                ("name", ColType::String),
                ("join_token", ColType::StringUniq),
            ],
            &[("users", "")],
        )
        .await?;
        create_table(
            m,
            "group_members",
            &[("id", ColType::PkAuto)],
            &[("learning_groups", ""), ("users", "")],
        )
        .await?;
        create_table(
            m,
            "assignments",
            &[
                ("id", ColType::PkAuto),
                ("name", ColType::String),
                ("share_token", ColType::StringUniq),
                ("starts_on", ColType::Date),
                ("due_on", ColType::Date),
            ],
            &[("users", ""), ("learning_groups?", "")],
        )
        .await?;
        create_table(
            m,
            "assignment_items",
            &[("id", ColType::PkAuto)],
            &[("assignments", ""), ("items", "")],
        )
        .await?;
        create_table(
            m,
            "videos",
            &[
                ("id", ColType::PkAuto),
                ("name", ColType::String),
                ("category", ColType::String),
                ("youtube_id", ColType::String),
                ("start", ColType::IntegerWithDefault(0)),
            ],
            &[],
        )
        .await?;
        let sql = "
            CREATE INDEX idx_learning_groups_user ON learning_groups (user_id);
            CREATE UNIQUE INDEX idx_group_members ON group_members (learning_group_id, user_id);
            CREATE INDEX idx_group_members_user ON group_members (user_id);
            CREATE INDEX idx_assignments_user ON assignments (user_id);
            CREATE INDEX idx_assignments_group ON assignments (learning_group_id);
            CREATE UNIQUE INDEX idx_assignment_items ON assignment_items (assignment_id, item_id);
            ALTER TABLE items ADD hidden boolean NOT NULL DEFAULT false;
            ALTER TABLE users ADD imported_by bigint;
            CREATE INDEX idx_users_imported_by ON users (imported_by);";
        m.get_connection().execute_unprepared(sql).await?;
        Ok(())
    }

    async fn down(&self, m: &SchemaManager) -> Result<(), DbErr> {
        let sql = "ALTER TABLE users DROP imported_by; ALTER TABLE items DROP hidden;";
        m.get_connection().execute_unprepared(sql).await?;
        for table in [
            "videos",
            "assignment_items",
            "assignments",
            "group_members",
            "learning_groups",
        ] {
            drop_table(m, table).await?;
        }
        Ok(())
    }
}
