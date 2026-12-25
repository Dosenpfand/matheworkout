use loco_rs::prelude::*;
use sea_orm::{DbBackend, FromQueryResult, Statement, Value};

pub use super::_entities::items::{ActiveModel, Column, Entity, Model};
use crate::content;

impl ActiveModelBehavior for ActiveModel {}

/// Which questions to list.
#[derive(Debug, Clone, Copy)]
pub enum Scope {
    Exam(i64),
    Topic(i64),
    Assignment(i64),
    /// Answered, but never correctly
    Wrong,
    /// Answered correctly at least once
    Correct,
    /// Solved once, but long ago or wrong the last time
    Repeat,
}

#[derive(Debug, FromQueryResult)]
pub struct SchoolCount {
    pub school: String,
    pub questions: i64,
    pub exams: i64,
}

/// A question in a list, with one student's result.
#[derive(Debug, Clone, FromQueryResult)]
pub struct Listed {
    pub id: i64,
    pub key: String,
    /// `a1`, or nothing when the task has a single question
    pub part: Option<String>,
    pub kind: String,
    pub task_key: String,
    pub number: i32,
    pub title: String,
    pub school: String,
    pub exam_name: String,
    pub date: Date,
    pub topic_code: String,
    pub topic_name: String,
    /// Nothing when never answered
    pub solved: Option<bool>,
}

impl Model {
    /// # Errors
    /// When there is no such question (any more) or the query fails.
    pub async fn find_active_by_key(db: &DatabaseConnection, key: &str) -> ModelResult<Self> {
        Entity::find()
            .filter(Column::Key.eq(key))
            .filter(Column::Active.eq(true))
            .one(db)
            .await?
            .ok_or_else(|| ModelError::EntityNotFound)
    }

    /// Takes a question off the site, or puts it back. Unlike `active`, which
    /// follows `content/`, this survives the next import.
    ///
    /// # Errors
    /// When there is no such question or the update fails.
    pub async fn set_hidden(db: &DatabaseConnection, id: i64, hidden: bool) -> ModelResult<Self> {
        let item = Entity::find_by_id(id)
            .one(db)
            .await?
            .ok_or_else(|| ModelError::EntityNotFound)?;
        let mut item = item.into_active_model();
        item.hidden = ActiveValue::set(hidden);
        item.active = ActiveValue::set(!hidden);
        Ok(item.update(db).await?)
    }

    /// The question itself, as written in `content/`.
    ///
    /// # Errors
    /// When the stored content does not match the format any more.
    pub fn content(&self) -> Result<content::Item> {
        Ok(serde_json::from_value(self.content.clone())?)
    }

    /// How much there is to practise.
    ///
    /// # Errors
    /// When the query fails.
    pub async fn count_by_school(db: &DatabaseConnection) -> ModelResult<Vec<SchoolCount>> {
        let sql = "SELECT e.school, count(*) AS questions, count(DISTINCT e.date) AS exams
            FROM items i JOIN tasks t ON t.id = i.task_id JOIN exams e ON e.id = t.exam_id
            WHERE i.active GROUP BY e.school";
        super::select(db, sql, []).await
    }

    /// Newest exam first, then in the order of the exam.
    ///
    /// # Errors
    /// When the query fails.
    pub async fn list(
        db: &DatabaseConnection,
        user_id: i64,
        scope: Scope,
    ) -> ModelResult<Vec<Listed>> {
        let mut values: Vec<Value> = vec![user_id.into()];
        let condition = match scope {
            Scope::Exam(id) => {
                values.push(id.into());
                "t.exam_id = $2"
            }
            Scope::Topic(id) => {
                values.push(id.into());
                "i.topic_id = $2"
            }
            Scope::Assignment(id) => {
                values.push(id.into());
                "i.id IN (SELECT item_id FROM assignment_items WHERE assignment_id = $2)"
            }
            Scope::Wrong => "NOT s.solved",
            Scope::Correct => "s.solved",
            Scope::Repeat => {
                "s.solved AND (NOT s.last_correct OR s.last_at < now() - interval '30 days')"
            }
        };
        let sql = format!(
            "SELECT i.id, i.key, i.content->>'id' AS part, i.kind, t.key AS task_key, t.number, t.title,
                e.school, e.name AS exam_name, e.date,
                p.code AS topic_code, p.name AS topic_name, s.solved
            FROM items i
            JOIN tasks t ON t.id = i.task_id
            JOIN exams e ON e.id = t.exam_id
            JOIN topics p ON p.id = i.topic_id
            LEFT JOIN (SELECT item_id, bool_or(correct) AS solved, max(created_at) AS last_at,
                    (array_agg(correct ORDER BY id DESC))[1] AS last_correct
                FROM answers WHERE user_id = $1 GROUP BY item_id) s ON s.item_id = i.id
            WHERE i.active AND {condition}
            ORDER BY e.date DESC, e.school, e.name, t.number, i.position"
        );
        let statement = Statement::from_sql_and_values(DbBackend::Postgres, sql, values);
        Ok(Listed::find_by_statement(statement).all(db).await?)
    }

    /// Key of a random task of a school type or topic. What the student has
    /// just answered or already solved comes last.
    ///
    /// # Errors
    /// When the query fails.
    pub async fn random_task(
        db: &DatabaseConnection,
        user_id: i64,
        school: &str,
        topic_id: Option<i64>,
    ) -> ModelResult<Option<String>> {
        let sql = "
            SELECT t.key FROM items i
            JOIN tasks t ON t.id = i.task_id
            JOIN topics p ON p.id = i.topic_id
            LEFT JOIN (SELECT item_id, bool_or(correct) AS solved, max(created_at) AS last_at
                FROM answers WHERE user_id = $1 GROUP BY item_id) s ON s.item_id = i.id
            WHERE i.active AND CASE WHEN $3::bigint IS NULL THEN p.school = $2 ELSE p.id = $3 END
            ORDER BY coalesce(s.last_at > now() - interval '10 minutes', false),
                coalesce(s.solved, false), random()
            LIMIT 1";
        let statement = Statement::from_sql_and_values(
            DbBackend::Postgres,
            sql,
            [user_id.into(), school.into(), topic_id.into()],
        );
        let row = db.query_one_raw(statement).await?;
        Ok(row.map(|row| row.try_get("", "key")).transpose()?)
    }
}
