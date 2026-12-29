use chrono::{Duration, Utc};
use loco_rs::prelude::*;
use sea_orm::{
    DatabaseTransaction, DbBackend, FromQueryResult, QuerySelect, Statement, TransactionTrait,
};

pub use super::_entities::answers::{ActiveModel, Column, Entity, Model};
use super::{
    items,
    user_achievements::{self, Achievement},
    users,
};

/// The same question counts again only after this time.
pub const RETRY_MINUTES: i64 = 5;
/// Including the current one
const WEEKS_SHOWN: i32 = 12;

impl ActiveModelBehavior for ActiveModel {}

#[derive(Debug)]
pub enum Recorded {
    Counted(Vec<&'static Achievement>),
    TooSoon,
}

#[derive(Debug, Clone, FromQueryResult)]
pub struct Day {
    pub date: Date,
    pub answers: i64,
}

/// Answers to a topic in the last 30 days and in the 30 days before.
#[derive(Debug, FromQueryResult)]
pub struct Recent {
    pub code: String,
    pub correct: i64,
    pub total: i64,
    pub correct_before: i64,
    pub total_before: i64,
}

#[derive(Debug, Default, FromQueryResult)]
pub struct Totals {
    pub correct: i64,
    pub total: i64,
}

/// An answer in the data export.
#[derive(Debug, FromQueryResult)]
pub struct Exported {
    pub key: String,
    pub correct: bool,
    pub created_at: DateTimeWithTimeZone,
}

impl Model {
    /// All answers of a user, oldest first.
    ///
    /// # Errors
    /// When the query fails.
    pub async fn export(db: &DatabaseConnection, user_id: i64) -> ModelResult<Vec<Exported>> {
        let sql = "SELECT i.key, a.correct, a.created_at FROM answers a
            JOIN items i ON i.id = a.item_id WHERE a.user_id = $1 ORDER BY a.id";
        super::select(db, sql, [user_id.into()]).await
    }

    /// Stores the answer and hands out the achievements it earns.
    ///
    /// # Errors
    /// When a query fails.
    pub async fn record(
        db: &DatabaseConnection,
        user: &users::Model,
        item: &items::Model,
        correct: bool,
    ) -> ModelResult<Recorded> {
        let txn = db.begin().await?;
        let recorded = Self::store(&txn, user, item, correct).await?;
        txn.commit().await?;
        Ok(recorded)
    }

    /// Like [`Self::record`], as part of something larger.
    ///
    /// # Errors
    /// When a query fails.
    pub async fn store(
        txn: &DatabaseTransaction,
        user: &users::Model,
        item: &items::Model,
        correct: bool,
    ) -> ModelResult<Recorded> {
        // One answer at a time per student, or a double click counts twice.
        users::Entity::find_by_id(user.id)
            .lock_exclusive()
            .one(txn)
            .await?;
        let recent = Entity::find()
            .filter(Column::UserId.eq(user.id))
            .filter(Column::ItemId.eq(item.id))
            .filter(Column::CreatedAt.gt(Utc::now() - Duration::minutes(RETRY_MINUTES)))
            .one(txn)
            .await?;
        if recent.is_some() {
            return Ok(Recorded::TooSoon);
        }
        ActiveModel {
            user_id: ActiveValue::set(user.id),
            item_id: ActiveValue::set(item.id),
            correct: ActiveValue::set(correct),
            ..Default::default()
        }
        .insert(txn)
        .await?;
        let earned = user_achievements::Model::award(txn, user, item).await?;
        Ok(Recorded::Counted(earned))
    }

    /// Every day from a Monday some weeks ago until today.
    ///
    /// # Errors
    /// When the query fails.
    pub async fn by_day(db: &DatabaseConnection, user_id: i64) -> ModelResult<Vec<Day>> {
        let sql = "
            WITH this AS (SELECT (now() AT TIME ZONE 'Europe/Vienna')::date::timestamp AS today)
            SELECT d.day::date AS date, count(a.id) AS answers
            FROM this
            CROSS JOIN generate_series(
                date_trunc('week', today) - ($2 - 1) * interval '1 week', today, interval '1 day'
            ) AS d(day)
            LEFT JOIN answers a ON a.user_id = $1
                AND (a.created_at AT TIME ZONE 'Europe/Vienna')::date = d.day::date
            GROUP BY d.day ORDER BY d.day";
        super::select(db, sql, [user_id.into(), WEEKS_SHOWN.into()]).await
    }

    /// Weeks in a row with at least one answer. The current week counts once
    /// there is one, but does not end the row before.
    ///
    /// # Errors
    /// When the query fails.
    pub async fn weeks_in_a_row(db: &impl ConnectionTrait, user_id: i64) -> ModelResult<i64> {
        // Consecutive weeks share the same `island`.
        let sql = "
            WITH weeks AS (
                SELECT DISTINCT date_trunc('week', created_at AT TIME ZONE 'Europe/Vienna') AS week
                FROM answers WHERE user_id = $1
            ), numbered AS (
                SELECT week, week + row_number() OVER (ORDER BY week DESC) * interval '1 week' AS island
                FROM weeks
            )
            SELECT count(*) AS weeks FROM numbered
            WHERE island = (SELECT island FROM numbered ORDER BY week DESC LIMIT 1)
                AND (SELECT max(week) FROM weeks)
                    >= date_trunc('week', now() AT TIME ZONE 'Europe/Vienna') - interval '1 week'";
        let statement = Statement::from_sql_and_values(DbBackend::Postgres, sql, [user_id.into()]);
        let row = db.query_one_raw(statement).await?;
        Ok(row
            .map(|row| row.try_get("", "weeks"))
            .transpose()?
            .unwrap_or(0))
    }

    /// The last 60 days per topic of a school type, in catalogue order.
    ///
    /// # Errors
    /// When the query fails.
    pub async fn recent(
        db: &DatabaseConnection,
        user_id: i64,
        school: &str,
    ) -> ModelResult<Vec<Recent>> {
        let sql = "
            SELECT p.code,
                count(*) FILTER (WHERE new AND correct) AS correct,
                count(*) FILTER (WHERE new) AS total,
                count(*) FILTER (WHERE NOT new AND correct) AS correct_before,
                count(*) FILTER (WHERE NOT new) AS total_before
            FROM (SELECT item_id, correct, created_at > now() - interval '30 days' AS new
                FROM answers WHERE user_id = $1 AND created_at > now() - interval '60 days') a
            JOIN items i ON i.id = a.item_id
            JOIN topics p ON p.id = i.topic_id
            WHERE p.school = $2
            GROUP BY p.id ORDER BY p.position";
        super::select(db, sql, [user_id.into(), school.into()]).await
    }

    /// How many answers were right and how many there are, with those on the
    /// previous site.
    ///
    /// # Errors
    /// When the query fails.
    pub async fn totals(db: &DatabaseConnection, user_id: i64) -> ModelResult<Totals> {
        let sql = "SELECT u.earlier_correct + count(a.id) FILTER (WHERE a.correct) AS correct,
                u.earlier_answers + count(a.id) AS total
            FROM users u LEFT JOIN answers a ON a.user_id = u.id WHERE u.id = $1 GROUP BY u.id";
        let statement = Statement::from_sql_and_values(DbBackend::Postgres, sql, [user_id.into()]);
        let totals = Totals::find_by_statement(statement).one(db).await?;
        Ok(totals.unwrap_or_default())
    }
}
