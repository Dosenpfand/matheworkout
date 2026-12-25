use chrono::{Duration, Utc};
use loco_rs::prelude::*;
use sea_orm::{DbBackend, FromQueryResult, QuerySelect, Statement, TransactionTrait};

pub use super::_entities::answers::{ActiveModel, Column, Entity, Model};
use super::{
    items,
    user_achievements::{self, Achievement},
    users,
};

/// The same question counts again only after this time.
pub const RETRY_MINUTES: i64 = 5;
const WEEKS_SHOWN: i32 = 12;

impl ActiveModelBehavior for ActiveModel {}

#[derive(Debug)]
pub enum Recorded {
    Counted(Vec<&'static Achievement>),
    TooSoon,
}

#[derive(Debug, FromQueryResult)]
pub struct Week {
    /// Monday
    pub start: Date,
    pub correct: i64,
    pub wrong: i64,
}

#[derive(Debug, FromQueryResult)]
pub struct ByTopic {
    pub id: i64,
    pub code: String,
    pub name: String,
    pub correct: i64,
    pub wrong: i64,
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
        // One answer at a time per student, or a double click counts twice.
        users::Entity::find_by_id(user.id)
            .lock_exclusive()
            .one(&txn)
            .await?;
        let recent = Entity::find()
            .filter(Column::UserId.eq(user.id))
            .filter(Column::ItemId.eq(item.id))
            .filter(Column::CreatedAt.gt(Utc::now() - Duration::minutes(RETRY_MINUTES)))
            .one(&txn)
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
        .insert(&txn)
        .await?;
        let earned = user_achievements::Model::award(&txn, user, item).await?;
        txn.commit().await?;
        Ok(Recorded::Counted(earned))
    }

    /// Answers per week, oldest first, without gaps, up to the current week.
    ///
    /// # Errors
    /// When the query fails.
    pub async fn by_week(db: &DatabaseConnection, user_id: i64) -> ModelResult<Vec<Week>> {
        let sql = "
            WITH mine AS (
                SELECT date_trunc('week', created_at AT TIME ZONE 'Europe/Vienna') AS week, correct
                FROM answers WHERE user_id = $1
            ), this AS (SELECT date_trunc('week', now() AT TIME ZONE 'Europe/Vienna') AS week)
            SELECT w.week::date AS start,
                count(*) FILTER (WHERE mine.correct) AS correct,
                count(*) FILTER (WHERE NOT mine.correct) AS wrong
            FROM this, generate_series(
                greatest((SELECT min(week) FROM mine), this.week - ($2 - 1) * interval '1 week'),
                this.week, interval '1 week') AS w(week)
            LEFT JOIN mine ON mine.week = w.week
            WHERE EXISTS (SELECT FROM mine)
            GROUP BY w.week ORDER BY w.week";
        let statement = Statement::from_sql_and_values(
            DbBackend::Postgres,
            sql,
            [user_id.into(), WEEKS_SHOWN.into()],
        );
        Ok(Week::find_by_statement(statement).all(db).await?)
    }

    /// Answers per topic, the most practised first.
    ///
    /// # Errors
    /// When the query fails.
    pub async fn by_topic(db: &DatabaseConnection, user_id: i64) -> ModelResult<Vec<ByTopic>> {
        let sql = "
            SELECT p.id, p.code, p.name,
                count(*) FILTER (WHERE a.correct) AS correct,
                count(*) FILTER (WHERE NOT a.correct) AS wrong
            FROM answers a
            JOIN items i ON i.id = a.item_id
            JOIN topics p ON p.id = i.topic_id
            WHERE a.user_id = $1
            GROUP BY p.id ORDER BY count(*) DESC, p.position";
        let statement = Statement::from_sql_and_values(DbBackend::Postgres, sql, [user_id.into()]);
        Ok(ByTopic::find_by_statement(statement).all(db).await?)
    }
}
