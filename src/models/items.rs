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
    /// The questions to repeat today; `solved` is about today's answers only
    Repeat,
}

/// The set for today, `daily`. It follows from the answers before today, so
/// it stays the same all day.
///
/// `step` counts the days with a right answer since the last wrong one. A
/// question that was never wrong is one step ahead. After the last step the
/// student knows it.
const REPEAT: &str = "
    WITH clock AS (SELECT (now() AT TIME ZONE 'Europe/Vienna')::date AS today),
    history AS (
        SELECT id, item_id, correct, (created_at AT TIME ZONE 'Europe/Vienna')::date AS day
        FROM answers WHERE user_id = $1
    ), earlier AS (
        SELECT history.*, max(id) FILTER (WHERE NOT correct) OVER (PARTITION BY item_id) AS wrong_id
        FROM history, clock WHERE day < today
    ), steps AS (
        SELECT item_id, max(day) AS last_day, (count(DISTINCT day) FILTER (
                WHERE correct AND id > coalesce(wrong_id, 0)
            ) + (wrong_id IS NULL)::int)::int AS step
        FROM earlier GROUP BY item_id, wrong_id
    ), due AS (
        SELECT item_id, step, last_day + (ARRAY[2, 7, 30, 90])[step + 1] AS due_on FROM steps
    ), daily AS (
        SELECT d.item_id, (SELECT bool_or(correct) FROM history h
                WHERE h.item_id = d.item_id AND h.day = today) AS today
        FROM due d JOIN items i ON i.id = d.item_id AND i.active, clock
        WHERE d.due_on <= today
        ORDER BY d.step, d.due_on, d.item_id LIMIT 10
    )";

#[derive(Debug, FromQueryResult)]
pub struct SchoolCount {
    pub school: String,
    pub tasks: i64,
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

/// What an automatic assignment is made of.
#[derive(Debug, Clone, Default)]
pub struct Pick {
    pub school: String,
    /// Empty for all
    pub topics: Vec<i64>,
    /// Leaves out what this class had in an assignment before
    pub group_id: Option<i64>,
    /// Leaves out what is in this assignment
    pub assignment_id: Option<i64>,
    /// Leaves out questions that students assess themselves
    pub graded_only: bool,
    /// Starts with the topics the class gets wrong most
    pub weak_first: bool,
    pub count: i64,
}

#[derive(Debug, FromQueryResult)]
struct Picked {
    id: i64,
}

impl Model {
    /// Random questions, spread over as many topics as possible.
    ///
    /// # Errors
    /// When the query fails.
    pub async fn pick(db: &DatabaseConnection, pick: &Pick) -> ModelResult<Vec<i64>> {
        // A topic nobody tried counts like one with 20 % wrong answers.
        let sql = "
            WITH results AS (
                SELECT a.user_id, i.topic_id, bool_or(a.correct) AS solved
                FROM answers a JOIN items i ON i.id = a.item_id
                JOIN group_members m ON m.user_id = a.user_id AND m.learning_group_id = $3
                WHERE $6 GROUP BY a.user_id, a.item_id, i.topic_id
            ), weakness AS (
                SELECT topic_id,
                    (count(*) FILTER (WHERE NOT solved) + 0.2) / (count(*) + 1) AS share
                FROM results GROUP BY topic_id
            ), candidates AS (
                SELECT i.id, i.topic_id,
                    row_number() OVER (PARTITION BY i.topic_id ORDER BY random()) AS nr
                FROM items i JOIN topics p ON p.id = i.topic_id
                WHERE i.active AND p.school = $1
                    AND ($2 = '' OR p.id = ANY(string_to_array(nullif($2, ''), ',')::bigint[]))
                    AND NOT ($5 AND i.kind = 'self_assessed')
                    AND NOT EXISTS (SELECT FROM assignment_items x
                        JOIN assignments a ON a.id = x.assignment_id
                        WHERE x.item_id = i.id AND (a.id = $4 OR a.learning_group_id = $3))
            )
            SELECT c.id FROM candidates c LEFT JOIN weakness w ON w.topic_id = c.topic_id
            ORDER BY c.nr, coalesce(w.share, 0.2) DESC, random()
            LIMIT $7";
        let topics: Vec<_> = pick.topics.iter().map(ToString::to_string).collect();
        let values = [
            pick.school.as_str().into(),
            topics.join(",").into(),
            pick.group_id.into(),
            pick.assignment_id.into(),
            pick.graded_only.into(),
            pick.weak_first.into(),
            pick.count.into(),
        ];
        let rows: Vec<Picked> = super::select(db, sql, values).await?;
        Ok(rows.into_iter().map(|row| row.id).collect())
    }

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
        let sql = "SELECT e.school, count(DISTINCT t.id) AS tasks, count(*) AS questions,
                count(DISTINCT e.date) AS exams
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
            Scope::Repeat => "true",
        };
        let (with, results) = if matches!(scope, Scope::Repeat) {
            let results = "JOIN (SELECT item_id, today AS solved FROM daily)";
            (REPEAT, results)
        } else {
            let results = "LEFT JOIN (SELECT item_id, bool_or(correct) AS solved
                FROM answers WHERE user_id = $1 GROUP BY item_id)";
            ("", results)
        };
        let sql = format!(
            "{with} SELECT i.id, i.key, i.content->>'id' AS part, i.kind, t.key AS task_key, t.number, t.title,
                e.school, e.name AS exam_name, e.date,
                p.code AS topic_code, p.name AS topic_name, s.solved
            FROM items i
            JOIN tasks t ON t.id = i.task_id
            JOIN exams e ON e.id = t.exam_id
            JOIN topics p ON p.id = i.topic_id
            {results} s ON s.item_id = i.id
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
