//! An exam in Matura mode that a teacher sets for a class.
use loco_rs::prelude::*;
use sea_orm::FromQueryResult;
use serde::Deserialize;

pub use super::_entities::class_exams::{ActiveModel, Column, Entity, Model};
use super::{exams, learning_groups, select, users};

impl ActiveModelBehavior for ActiveModel {}

/// First and last day on which students can begin.
#[derive(Debug, Clone, Copy, Deserialize)]
pub struct Period {
    pub starts_on: Date,
    pub due_on: Date,
}

impl Period {
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.starts_on <= self.due_on
    }
}

/// In the list of a class.
#[derive(Debug, FromQueryResult)]
pub struct Listed {
    pub id: i64,
    pub exam_name: String,
    pub starts_on: Date,
    pub due_on: Date,
    pub current: bool,
    pub finished: i64,
}

/// What a student still has to do.
#[derive(Debug, FromQueryResult)]
pub struct Pending {
    pub id: i64,
    pub school: String,
    pub exam_name: String,
    pub group_name: String,
    pub due_on: Date,
    pub timed: bool,
    pub simulation_id: Option<i64>,
    pub finished: bool,
}

/// How far a member of the class is.
#[derive(Debug, FromQueryResult)]
pub struct ClassResult {
    pub user_id: i64,
    pub first_name: String,
    pub last_name: String,
    pub avatar_at: Option<DateTimeWithTimeZone>,
    pub started: bool,
    pub finished_on: Option<Date>,
    /// Only once the student has assessed the work on paper
    pub points: Option<i32>,
    pub max_points: Option<i32>,
    pub grade: Option<i32>,
}

/// All results of the class for one task.
#[derive(Debug, FromQueryResult)]
pub struct TaskResult {
    pub key: String,
    pub number: i32,
    pub title: String,
    pub points: i64,
    pub max: i64,
}

#[derive(Debug, FromQueryResult)]
pub struct TopicResult {
    pub id: i64,
    pub code: String,
    pub name: String,
    pub failed: i64,
    pub total: i64,
}

/// Results that count: complete, and of students who still are in the class.
const COMPLETE: &str = "
    FROM simulations s JOIN class_exams c ON c.id = s.class_exam_id
    JOIN group_members m ON m.learning_group_id = c.learning_group_id AND m.user_id = s.user_id
    JOIN simulation_items x ON x.simulation_id = s.id
    JOIN items i ON i.id = x.item_id
    WHERE c.id = $1 AND s.points IS NOT NULL";

impl Model {
    /// # Errors
    /// When the insert fails.
    pub async fn create(
        db: &DatabaseConnection,
        group: &learning_groups::Model,
        exam: &exams::Model,
        period: Period,
        timed: bool,
    ) -> ModelResult<Self> {
        Ok(ActiveModel {
            starts_on: ActiveValue::set(period.starts_on),
            due_on: ActiveValue::set(period.due_on),
            timed: ActiveValue::set(timed),
            learning_group_id: ActiveValue::set(group.id),
            exam_id: ActiveValue::set(exam.id),
            ..Default::default()
        }
        .insert(db)
        .await?)
    }

    /// Of a class of this teacher, with the class; others count as not found.
    ///
    /// # Errors
    /// When there is none or the query fails.
    pub async fn find_owned(
        db: &DatabaseConnection,
        owner: &users::Model,
        id: i64,
    ) -> ModelResult<(Self, learning_groups::Model)> {
        let found = Entity::find_by_id(id)
            .one(db)
            .await?
            .ok_or_else(|| ModelError::EntityNotFound)?;
        let group = learning_groups::Model::find_owned(db, owner, found.learning_group_id).await?;
        Ok((found, group))
    }

    /// One that a member of the class can begin today.
    ///
    /// # Errors
    /// When there is none or the query fails.
    pub async fn find_open(
        db: &DatabaseConnection,
        user: &users::Model,
        id: i64,
    ) -> ModelResult<Self> {
        let sql = "SELECT c.* FROM class_exams c
            JOIN group_members m ON m.learning_group_id = c.learning_group_id AND m.user_id = $2
            WHERE c.id = $1
                AND (now() AT TIME ZONE 'Europe/Vienna')::date BETWEEN c.starts_on AND c.due_on";
        select::<Self>(db, sql, [id.into(), user.id.into()])
            .await?
            .pop()
            .ok_or_else(|| ModelError::EntityNotFound)
    }

    /// # Errors
    /// When the query fails.
    pub async fn list(
        db: &DatabaseConnection,
        group: &learning_groups::Model,
    ) -> ModelResult<Vec<Listed>> {
        let sql = "
            SELECT c.id, e.name AS exam_name, c.starts_on, c.due_on,
                (now() AT TIME ZONE 'Europe/Vienna')::date BETWEEN c.starts_on AND c.due_on AS current,
                (SELECT count(*) FROM simulations s JOIN group_members m
                    ON m.user_id = s.user_id AND m.learning_group_id = c.learning_group_id
                    WHERE s.class_exam_id = c.id AND s.finished_at IS NOT NULL) AS finished
            FROM class_exams c JOIN exams e ON e.id = c.exam_id
            WHERE c.learning_group_id = $1 ORDER BY c.due_on DESC, c.id DESC";
        select(db, sql, [group.id.into()]).await
    }

    /// Open ones of the student's classes, and those begun but not yet complete.
    ///
    /// # Errors
    /// When the query fails.
    pub async fn pending(
        db: &DatabaseConnection,
        user: &users::Model,
    ) -> ModelResult<Vec<Pending>> {
        let sql = "
            SELECT c.id, e.school, e.name AS exam_name, g.name AS group_name, c.due_on, c.timed,
                s.id AS simulation_id, s.finished_at IS NOT NULL AS finished
            FROM class_exams c JOIN exams e ON e.id = c.exam_id
            JOIN learning_groups g ON g.id = c.learning_group_id
            JOIN group_members m ON m.learning_group_id = g.id AND m.user_id = $1
            LEFT JOIN simulations s ON s.class_exam_id = c.id AND s.user_id = $1
            WHERE s.points IS NULL AND (s.id IS NOT NULL
                OR (now() AT TIME ZONE 'Europe/Vienna')::date BETWEEN c.starts_on AND c.due_on)
            ORDER BY c.due_on, c.id";
        select(db, sql, [user.id.into()]).await
    }

    /// Everyone in the class, in alphabetical order.
    ///
    /// # Errors
    /// When the query fails.
    pub async fn results(&self, db: &DatabaseConnection) -> ModelResult<Vec<ClassResult>> {
        let sql = "
            SELECT u.id AS user_id, u.first_name, u.last_name, u.avatar_at,
                s.id IS NOT NULL AS started,
                (s.finished_at AT TIME ZONE 'Europe/Vienna')::date AS finished_on,
                s.points, s.max_points, s.grade
            FROM group_members m JOIN users u ON u.id = m.user_id
            LEFT JOIN simulations s ON s.user_id = u.id AND s.class_exam_id = $2
            WHERE m.learning_group_id = $1 ORDER BY u.last_name, u.first_name, u.id";
        select(db, sql, [self.learning_group_id.into(), self.id.into()]).await
    }

    /// # Errors
    /// When the query fails.
    pub async fn task_results(&self, db: &DatabaseConnection) -> ModelResult<Vec<TaskResult>> {
        let sql = format!(
            "SELECT t.key, t.number, t.title, sum(r.max) AS max,
                coalesce(sum(r.max) FILTER (WHERE r.correct), 0) AS points
            FROM (SELECT i.task_id, x.correct,
                coalesce((i.content->>'points')::int, 1) AS max {COMPLETE}) r
            JOIN tasks t ON t.id = r.task_id GROUP BY t.id ORDER BY t.number"
        );
        select(db, &sql, [self.id.into()]).await
    }

    /// The topics the class got wrong most.
    ///
    /// # Errors
    /// When the query fails.
    pub async fn weak_topics(&self, db: &DatabaseConnection) -> ModelResult<Vec<TopicResult>> {
        let sql = format!(
            "SELECT p.id, p.code, p.name, count(*) AS total,
                count(*) FILTER (WHERE NOT r.correct) AS failed
            FROM (SELECT i.topic_id, x.correct {COMPLETE}) r JOIN topics p ON p.id = r.topic_id
            GROUP BY p.id HAVING bool_or(NOT r.correct)
            ORDER BY count(*) FILTER (WHERE NOT r.correct)::float / count(*) DESC,
                count(*) DESC, p.position
            LIMIT 5"
        );
        select(db, &sql, [self.id.into()]).await
    }
}

impl ActiveModel {
    /// # Errors
    /// When the update fails.
    pub async fn change_period(
        mut self,
        db: &DatabaseConnection,
        period: Period,
    ) -> ModelResult<Model> {
        self.starts_on = ActiveValue::set(period.starts_on);
        self.due_on = ActiveValue::set(period.due_on);
        Ok(self.update(db).await?)
    }
}
