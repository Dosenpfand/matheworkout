use loco_rs::prelude::*;
use sea_orm::QueryOrder;

pub use super::_entities::tasks::{ActiveModel, Column, Entity, Model};
use super::{exams, items};

impl ActiveModelBehavior for ActiveModel {}

impl Model {
    /// # Errors
    /// When there is no such task or the query fails.
    pub async fn find_by_key(db: &DatabaseConnection, key: &str) -> ModelResult<Self> {
        Entity::find()
            .filter(Column::Key.eq(key))
            .one(db)
            .await?
            .ok_or_else(|| ModelError::EntityNotFound)
    }

    /// # Errors
    /// When the query fails.
    pub async fn exam(&self, db: &DatabaseConnection) -> ModelResult<exams::Model> {
        exams::Entity::find_by_id(self.exam_id)
            .one(db)
            .await?
            .ok_or_else(|| ModelError::EntityNotFound)
    }

    /// The tasks of the listed questions in the same order, each with all its
    /// active questions.
    ///
    /// # Errors
    /// When a query fails.
    pub async fn load_listed(
        db: &DatabaseConnection,
        listed: &[items::Listed],
    ) -> ModelResult<Vec<(Self, Vec<items::Model>)>> {
        let mut keys: Vec<_> = listed.iter().map(|l| l.task_key.clone()).collect();
        keys.dedup();
        let mut tasks = Entity::find()
            .filter(Column::Key.is_in(keys.clone()))
            .find_with_related(items::Entity)
            .filter(items::Column::Active.eq(true))
            .order_by_asc(items::Column::Position)
            .all(db)
            .await?;
        tasks.sort_by_key(|(task, _)| keys.iter().position(|key| *key == task.key));
        Ok(tasks)
    }

    /// The active questions of the task, in order.
    ///
    /// # Errors
    /// When the query fails.
    pub async fn items(&self, db: &DatabaseConnection) -> ModelResult<Vec<items::Model>> {
        Ok(items::Entity::find()
            .filter(items::Column::TaskId.eq(self.id))
            .filter(items::Column::Active.eq(true))
            .order_by_asc(items::Column::Position)
            .all(db)
            .await?)
    }
}
