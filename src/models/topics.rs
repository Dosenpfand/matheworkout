use loco_rs::prelude::*;
use sea_orm::{DbBackend, FromQueryResult, Statement};

pub use super::_entities::topics::{ActiveModel, Column, Entity, Model};

impl ActiveModelBehavior for ActiveModel {}

/// A topic with one student's progress, counted in scored questions.
#[derive(Debug, FromQueryResult)]
pub struct Progress {
    pub id: i64,
    pub code: String,
    pub name: String,
    pub total: i64,
    pub solved: i64,
    pub failed: i64,
}

impl Model {
    /// # Errors
    /// When there is no such topic or the query fails.
    pub async fn find_by_id(db: &DatabaseConnection, id: i64) -> ModelResult<Self> {
        Entity::find_by_id(id)
            .one(db)
            .await?
            .ok_or_else(|| ModelError::EntityNotFound)
    }

    /// Topics of a school type that have questions, in catalogue order.
    ///
    /// # Errors
    /// When the query fails.
    pub async fn with_progress(
        db: &DatabaseConnection,
        school: &str,
        user_id: i64,
    ) -> ModelResult<Vec<Progress>> {
        let sql = "
            SELECT p.id, p.code, p.name, count(*) AS total,
                count(*) FILTER (WHERE s.solved) AS solved,
                count(*) FILTER (WHERE NOT s.solved) AS failed
            FROM topics p
            JOIN items i ON i.topic_id = p.id AND i.active
            LEFT JOIN (SELECT item_id, bool_or(correct) AS solved FROM answers
                WHERE user_id = $1 GROUP BY item_id) s ON s.item_id = i.id
            WHERE p.school = $2
            GROUP BY p.id ORDER BY p.position";
        let statement = Statement::from_sql_and_values(
            DbBackend::Postgres,
            sql,
            [user_id.into(), school.into()],
        );
        Ok(Progress::find_by_statement(statement).all(db).await?)
    }
}
