//! Matura mode: a whole exam in one go, graded at the end.
use std::collections::{BTreeMap, HashMap};

use chrono::{Duration, Utc};
use loco_rs::prelude::*;
use sea_orm::{
    DatabaseTransaction, DbBackend, FromQueryResult, QuerySelect, Statement, TransactionTrait,
};

pub use super::_entities::simulations::{ActiveModel, Column, Entity, Model};
use super::{
    answers::{self, Recorded},
    exams, items, select, simulation_items, tasks,
    user_achievements::{self, Achievement, ExamFacts},
    users,
};
use crate::{
    content::{Answer, Item},
    grading::{Given, Progress, Submission, Verdict},
    matura::{self, Score, TaskPoints},
};

/// For what is on its way when the time is up.
const GRACE_SECONDS: i32 = 60;
const MAX_FIELDS: usize = 20;
const MAX_FIELD_LENGTH: usize = 200;

impl ActiveModelBehavior for ActiveModel {}

/// A question of a simulation with what the student did.
#[derive(Debug)]
pub struct Entry {
    pub row: simulation_items::Model,
    pub model: items::Model,
    pub item: Item,
}

/// A finished or running one in a list.
#[derive(Debug, FromQueryResult)]
pub struct Listed {
    pub id: i64,
    pub school: String,
    pub exam_name: String,
    pub started_on: Date,
    pub created_at: DateTimeWithTimeZone,
    pub finished_at: Option<DateTimeWithTimeZone>,
    pub points: Option<i32>,
    pub max_points: Option<i32>,
    pub grade: Option<i32>,
}

/// What students say about their work on paper.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Judgement {
    Right,
    Wrong,
    Skipped,
}

impl Entry {
    #[must_use]
    pub fn submission(&self) -> Submission {
        let fields = self.row.given.clone();
        Submission::new(
            fields
                .and_then(|json| serde_json::from_value(json).ok())
                .unwrap_or_default(),
        )
    }

    #[must_use]
    pub fn given(&self) -> Given {
        self.item.answer.grade(&self.submission()).0
    }

    #[must_use]
    pub fn progress(&self) -> Progress {
        self.item.answer.progress(&self.given())
    }

    #[must_use]
    pub const fn is_self_assessed(&self) -> bool {
        matches!(self.item.answer, Answer::SelfAssessed)
    }

    #[must_use]
    pub const fn points(&self) -> u32 {
        if matches!(self.row.correct, Some(true)) {
            self.item.points
        } else {
            0
        }
    }
}

/// Points per task, for the grading scheme.
#[must_use]
pub fn task_points(tasks: &[(tasks::Model, Vec<Entry>)]) -> Vec<TaskPoints> {
    tasks
        .iter()
        .map(|(task, entries)| TaskPoints {
            number: task.number,
            points: entries.iter().map(Entry::points).sum(),
            max: entries.iter().map(|e| e.item.points).sum(),
        })
        .collect()
}

impl Model {
    /// Begins an exam. `EntityAlreadyExists` when another one is running, or
    /// the student has done the one of the class before.
    ///
    /// # Errors
    /// When there is no key for the exam or a query fails.
    pub async fn start(
        db: &DatabaseConnection,
        user: &users::Model,
        exam: &exams::Model,
        timed: bool,
        class_exam_id: Option<i64>,
    ) -> ModelResult<Self> {
        let scheme =
            matura::scheme(&exam.school, &exam.name).ok_or_else(|| ModelError::EntityNotFound)?;
        let txn = db.begin().await?;
        let simulation = ActiveModel {
            user_id: ActiveValue::set(user.id),
            exam_id: ActiveValue::set(exam.id),
            class_exam_id: ActiveValue::set(class_exam_id),
            ends_at: ActiveValue::set(
                timed.then(|| (Utc::now() + Duration::minutes(scheme.minutes)).into()),
            ),
            ..Default::default()
        }
        .insert(&txn)
        .await
        .map_err(|err| match err.sql_err() {
            Some(sea_orm::SqlErr::UniqueConstraintViolation(_)) => ModelError::EntityAlreadyExists,
            _ => err.into(),
        })?;
        // From now on it has these questions, even if some are hidden later.
        let sql = "INSERT INTO simulation_items (simulation_id, item_id)
            SELECT $1, i.id FROM items i JOIN tasks t ON t.id = i.task_id
            WHERE t.exam_id = $2 AND i.active ORDER BY t.number, i.position";
        txn.execute_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            sql,
            [simulation.id.into(), exam.id.into()],
        ))
        .await?;
        txn.commit().await?;
        Ok(simulation)
    }

    /// Those of others count as not found.
    ///
    /// # Errors
    /// When there is none or the query fails.
    pub async fn find_owned(
        db: &DatabaseConnection,
        user: &users::Model,
        id: i64,
    ) -> ModelResult<Self> {
        Entity::find_by_id(id)
            .filter(Column::UserId.eq(user.id))
            .one(db)
            .await?
            .ok_or_else(|| ModelError::EntityNotFound)
    }

    /// The one this student did for a class.
    ///
    /// # Errors
    /// When the query fails.
    pub async fn of_class_exam(
        db: &DatabaseConnection,
        user: &users::Model,
        class_exam_id: i64,
    ) -> ModelResult<Option<Self>> {
        Ok(Entity::find()
            .filter(Column::ClassExamId.eq(class_exam_id))
            .filter(Column::UserId.eq(user.id))
            .one(db)
            .await?)
    }

    /// Hands in what ran out of time in a class.
    ///
    /// # Errors
    /// When a query fails.
    pub async fn finish_expired(db: &DatabaseConnection, class_exam_id: i64) -> ModelResult<()> {
        let end = Utc::now() - Duration::seconds(GRACE_SECONDS.into());
        let expired = Entity::find()
            .filter(Column::ClassExamId.eq(class_exam_id))
            .filter(Column::FinishedAt.is_null())
            .filter(Column::EndsAt.lt(end))
            .find_also_related(users::Entity)
            .all(db)
            .await?;
        for (simulation, user) in expired {
            if let Some(user) = user {
                simulation.finish(db, &user).await?;
            }
        }
        Ok(())
    }

    /// Newest first.
    ///
    /// # Errors
    /// When the query fails.
    pub async fn list(db: &DatabaseConnection, user_id: i64) -> ModelResult<Vec<Listed>> {
        let sql = "SELECT s.id, e.school, e.name AS exam_name, s.created_at,
                (s.created_at AT TIME ZONE 'Europe/Vienna')::date AS started_on, s.finished_at,
                s.points, s.max_points, s.grade
            FROM simulations s JOIN exams e ON e.id = s.exam_id
            WHERE s.user_id = $1 ORDER BY s.id DESC";
        select(db, sql, [user_id.into()]).await
    }

    /// Seconds until the end; nothing without a time limit.
    #[must_use]
    pub fn seconds_left(&self) -> Option<i64> {
        self.ends_at
            .map(|end| (end.to_utc() - Utc::now()).num_seconds().max(0))
    }

    #[must_use]
    pub fn is_running(&self) -> bool {
        self.finished_at.is_none() && self.seconds_left() != Some(0)
    }

    /// The tasks with their questions, in order.
    ///
    /// # Errors
    /// When a query fails or a question is malformed.
    pub async fn tasks(
        &self,
        db: &impl ConnectionTrait,
    ) -> ModelResult<Vec<(tasks::Model, Vec<Entry>)>> {
        let rows = simulation_items::Entity::find()
            .filter(simulation_items::Column::SimulationId.eq(self.id))
            .find_also_related(items::Entity)
            .all(db)
            .await?;
        let mut by_task: HashMap<i64, Vec<Entry>> = HashMap::new();
        for (row, model) in rows {
            let model = model.ok_or_else(|| ModelError::EntityNotFound)?;
            let item = model.content().map_err(|e| ModelError::Any(e.into()))?;
            let entry = Entry { row, model, item };
            by_task.entry(entry.model.task_id).or_default().push(entry);
        }
        let mut tasks: Vec<_> = tasks::Entity::find()
            .filter(tasks::Column::Id.is_in(by_task.keys().copied()))
            .all(db)
            .await?
            .into_iter()
            .map(|task| {
                let mut entries = by_task.remove(&task.id).unwrap_or_default();
                entries.sort_by_key(|e| e.model.position);
                (task, entries)
            })
            .collect();
        tasks.sort_by_key(|(task, _)| task.number);
        Ok(tasks)
    }

    /// Keeps the answers to some questions, given as form fields by row id.
    /// Returns false when it is too late.
    ///
    /// # Errors
    /// When a query fails.
    pub async fn save(
        &self,
        db: &DatabaseConnection,
        answers: &BTreeMap<i64, Vec<(String, String)>>,
    ) -> ModelResult<bool> {
        let sql = "UPDATE simulation_items x SET given = $3, updated_at = now() FROM simulations s
            WHERE x.id = $1 AND x.simulation_id = $2 AND s.id = $2 AND s.finished_at IS NULL
                AND (s.ends_at IS NULL OR s.ends_at + $4 * interval '1 second' > now())";
        for (id, fields) in answers {
            let fields: Vec<_> = fields
                .iter()
                .filter(|(name, _)| name == "choice" || name.parse::<u8>().is_ok())
                .take(MAX_FIELDS)
                .map(|(name, value)| {
                    let value: String = value.chars().take(MAX_FIELD_LENGTH).collect();
                    (name, value)
                })
                .collect();
            let given = serde_json::to_value(fields).map_err(|e| ModelError::Any(e.into()))?;
            let values = [
                (*id).into(),
                self.id.into(),
                given.into(),
                GRACE_SECONDS.into(),
            ];
            let statement = Statement::from_sql_and_values(DbBackend::Postgres, sql, values);
            if db.execute_raw(statement).await?.rows_affected() == 0 {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Grades everything that can be graded automatically. Does nothing when
    /// it is finished already.
    ///
    /// # Errors
    /// When a query fails.
    pub async fn finish(
        &self,
        db: &DatabaseConnection,
        user: &users::Model,
    ) -> ModelResult<Vec<&'static Achievement>> {
        let txn = db.begin().await?;
        let Some(current) = self.lock(&txn).await?.filter(|s| s.finished_at.is_none()) else {
            return Ok(vec![]);
        };
        let now = Utc::now().fixed_offset();
        let mut finished = current.clone().into_active_model();
        finished.finished_at =
            ActiveValue::set(Some(current.ends_at.map_or(now, |end| end.min(now))));
        let current = finished.update(&txn).await?;

        let mut earned = Vec::new();
        for (_, entries) in current.tasks(&txn).await? {
            for entry in entries {
                if entry.is_self_assessed() {
                    continue;
                }
                let (_, verdict) = entry.item.answer.grade(&entry.submission());
                let judgement = match verdict {
                    Verdict::Graded(true) => Judgement::Right,
                    _ if entry.progress() == Progress::Open => Judgement::Skipped,
                    _ => Judgement::Wrong,
                };
                earned.extend(settle(&txn, user, entry, judgement).await?);
            }
        }
        earned.extend(current.complete(&txn).await?);
        txn.commit().await?;
        Ok(earned)
    }

    /// Takes the student's own verdicts, by row id. Each counts once.
    ///
    /// # Errors
    /// When a query fails.
    pub async fn judge(
        &self,
        db: &DatabaseConnection,
        user: &users::Model,
        judgements: &HashMap<i64, Judgement>,
    ) -> ModelResult<Vec<&'static Achievement>> {
        let txn = db.begin().await?;
        let Some(current) = self.lock(&txn).await?.filter(|s| s.finished_at.is_some()) else {
            return Ok(vec![]);
        };
        let mut earned = Vec::new();
        for (_, entries) in current.tasks(&txn).await? {
            for entry in entries {
                let judgement = judgements.get(&entry.row.id).copied();
                let open = entry.is_self_assessed() && entry.row.correct.is_none();
                if let Some(judgement) = judgement.filter(|_| open) {
                    earned.extend(settle(&txn, user, entry, judgement).await?);
                }
            }
        }
        earned.extend(current.complete(&txn).await?);
        txn.commit().await?;
        Ok(earned)
    }

    async fn lock(&self, txn: &DatabaseTransaction) -> ModelResult<Option<Self>> {
        Ok(Entity::find_by_id(self.id)
            .lock_exclusive()
            .one(txn)
            .await?)
    }

    /// Stores the result once every question has a verdict.
    async fn complete(self, txn: &DatabaseTransaction) -> ModelResult<Vec<&'static Achievement>> {
        let tasks = self.tasks(txn).await?;
        let open = tasks
            .iter()
            .flat_map(|(_, entries)| entries)
            .any(|e| e.row.correct.is_none());
        if open || self.points.is_some() {
            return Ok(vec![]);
        }
        let Some(score) = self.score(txn, &tasks).await? else {
            return Ok(vec![]);
        };
        // Achievements are handed out one at a time per student.
        users::Entity::find_by_id(self.user_id)
            .lock_exclusive()
            .one(txn)
            .await?;
        let (user_id, timed) = (self.user_id, self.ends_at.is_some());
        let mut done = self.into_active_model();
        done.points = ActiveValue::set(i32::try_from(score.points).ok());
        done.max_points = ActiveValue::set(i32::try_from(score.max).ok());
        done.grade = ActiveValue::set(score.grade.map(i32::from));
        done.update(txn).await?;

        let rows: Vec<_> = tasks.iter().flat_map(|(_, entries)| entries).collect();
        let skipped = rows.iter().filter(|e| e.row.skipped).count();
        let facts = ExamFacts {
            timed,
            grade: score.grade,
            just_enough: score.just_enough,
            worked_on: skipped * 2 <= rows.len(),
            rising: Self::is_rising(txn, user_id).await?,
        };
        user_achievements::Model::award_exam(txn, user_id, facts).await
    }

    /// Whether three exams in a row, all different, got better each time. Not
    /// all have the same number of points, so shares are compared.
    async fn is_rising(txn: &DatabaseTransaction, user_id: i64) -> ModelResult<bool> {
        let sql = "
            SELECT s.* FROM (
                SELECT id, exam_id, points::bigint AS points, max_points::bigint AS max,
                    lag(exam_id) OVER runs AS exam_1, lag(exam_id, 2) OVER runs AS exam_2,
                    lag(points::bigint) OVER runs AS points_1, lag(points::bigint, 2) OVER runs AS points_2,
                    lag(max_points::bigint) OVER runs AS max_1, lag(max_points::bigint, 2) OVER runs AS max_2
                FROM simulations WHERE user_id = $1 AND points IS NOT NULL
                WINDOW runs AS (ORDER BY finished_at, id)
            ) r JOIN simulations s ON s.id = r.id
            WHERE r.exam_id <> exam_1 AND r.exam_id <> exam_2 AND exam_1 <> exam_2
                AND r.points * max_1 > points_1 * max AND points_1 * max_2 > points_2 * max_1
            LIMIT 1";
        let found: Vec<Self> = select(txn, sql, [user_id.into()]).await?;
        Ok(!found.is_empty())
    }

    /// # Errors
    /// When the query fails.
    pub async fn exam(&self, db: &impl ConnectionTrait) -> ModelResult<exams::Model> {
        exams::Entity::find_by_id(self.exam_id)
            .one(db)
            .await?
            .ok_or_else(|| ModelError::EntityNotFound)
    }

    /// # Errors
    /// When the query fails.
    pub async fn score(
        &self,
        db: &impl ConnectionTrait,
        tasks: &[(tasks::Model, Vec<Entry>)],
    ) -> ModelResult<Option<Score>> {
        let exam = self.exam(db).await?;
        Ok(matura::scheme(&exam.school, &exam.name).map(|s| s.score(&task_points(tasks))))
    }
}

/// Stores the verdict on a question. What was worked on counts for the
/// statistics like any other answer.
async fn settle(
    txn: &DatabaseTransaction,
    user: &users::Model,
    entry: Entry,
    judgement: Judgement,
) -> ModelResult<Vec<&'static Achievement>> {
    let correct = judgement == Judgement::Right;
    let mut row = entry.row.into_active_model();
    row.correct = ActiveValue::set(Some(correct));
    row.skipped = ActiveValue::set(judgement == Judgement::Skipped);
    row.update(txn).await?;
    if judgement == Judgement::Skipped {
        return Ok(vec![]);
    }
    match answers::Model::store(txn, user, &entry.model, correct).await? {
        Recorded::Counted(earned) => Ok(earned),
        Recorded::TooSoon => Ok(vec![]),
    }
}
