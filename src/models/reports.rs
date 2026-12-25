//! Mistakes in questions that users found.
use loco_rs::prelude::*;
use sea_orm::{FromQueryResult, TransactionTrait};

pub use super::_entities::reports::{ActiveModel, Column, Entity, Model};
use super::{items, select, user_achievements, users};

impl ActiveModelBehavior for ActiveModel {}

/// `kind` with its label, as `items/report.html` offers them.
pub const KINDS: [(&str, &str); 4] = [
    ("solution", "Die Lösung stimmt nicht"),
    ("text", "Text oder Formel stimmt nicht"),
    ("figure", "Die Abbildung stimmt nicht"),
    ("other", "Etwas anderes"),
];
pub const MAX_TEXT_LENGTH: usize = 1000;
const RESOLVED_SHOWN: i64 = 20;

/// A report in the list of the admins.
#[derive(Debug, FromQueryResult)]
pub struct Listed {
    pub id: i64,
    pub kind: String,
    pub text: String,
    pub created_on: Date,
    /// Nothing once the account is deleted
    pub name: Option<String>,
    pub email: Option<String>,
    pub item_key: String,
    pub task_key: String,
    pub title: String,
    pub school: String,
    pub exam_name: String,
    pub number: i32,
    pub hidden: bool,
    pub confirmed: bool,
}

/// A report in the data export.
#[derive(Debug, FromQueryResult)]
pub struct Exported {
    pub key: String,
    pub kind: String,
    pub text: String,
    pub created_at: DateTimeWithTimeZone,
}

#[must_use]
pub fn label(kind: &str) -> &'static str {
    KINDS
        .iter()
        .find(|(key, _)| *key == kind)
        .map_or("", |(_, label)| label)
}

impl Model {
    /// Stores a report; a second one by the same user replaces the first as
    /// long as nobody has dealt with it.
    ///
    /// # Errors
    /// When the kind is unknown or the query fails.
    pub async fn file(
        db: &DatabaseConnection,
        user: &users::Model,
        item: &items::Model,
        kind: &str,
        text: &str,
    ) -> ModelResult<Self> {
        if label(kind).is_empty() {
            return Err(ModelError::Message(format!("unknown kind {kind}")));
        }
        let text: String = text.trim().chars().take(MAX_TEXT_LENGTH).collect();
        let sql = "INSERT INTO reports (kind, text, user_id, item_id) VALUES ($1, $2, $3, $4)
            ON CONFLICT (user_id, item_id) WHERE resolved_at IS NULL
            DO UPDATE SET kind = $1, text = $2, updated_at = now()
            RETURNING *";
        let values = [kind.into(), text.into(), user.id.into(), item.id.into()];
        select::<Self>(db, sql, values)
            .await?
            .pop()
            .ok_or_else(|| ModelError::EntityNotFound)
    }

    /// Open ones, the questions with the most reports first, or the ones dealt
    /// with last.
    ///
    /// # Errors
    /// When the query fails.
    pub async fn list(db: &DatabaseConnection, open: bool) -> ModelResult<Vec<Listed>> {
        let sql = "
            SELECT r.id, r.kind, r.text, r.confirmed, (r.created_at AT TIME ZONE 'Europe/Vienna')::date AS created_on,
                u.first_name || ' ' || u.last_name AS name, u.email,
                i.key AS item_key, i.hidden, t.key AS task_key, t.title, t.number,
                e.school, e.name AS exam_name
            FROM reports r JOIN items i ON i.id = r.item_id JOIN tasks t ON t.id = i.task_id
            JOIN exams e ON e.id = t.exam_id LEFT JOIN users u ON u.id = r.user_id
            WHERE (r.resolved_at IS NULL) = $1
            ORDER BY r.resolved_at DESC, count(*) OVER (PARTITION BY r.item_id) DESC, i.key, r.id
            LIMIT CASE WHEN $1 THEN NULL ELSE $2 END";
        select(db, sql, [open.into(), RESOLVED_SHOWN.into()]).await
    }

    /// # Errors
    /// When the query fails.
    pub async fn count_open(db: &DatabaseConnection) -> ModelResult<u64> {
        Ok(Entity::find()
            .filter(Column::ResolvedAt.is_null())
            .count(db)
            .await?)
    }

    /// # Errors
    /// When the query fails.
    pub async fn export(db: &DatabaseConnection, user_id: i64) -> ModelResult<Vec<Exported>> {
        let sql = "SELECT i.key, r.kind, r.text, r.created_at FROM reports r
            JOIN items i ON i.id = r.item_id WHERE r.user_id = $1 ORDER BY r.id";
        select(db, sql, [user_id.into()]).await
    }

    /// Marks a report as dealt with. If there was a mistake, whoever found it
    /// gets an achievement. Only the first verdict counts.
    ///
    /// # Errors
    /// When the query fails.
    pub async fn resolve(db: &DatabaseConnection, id: i64, confirmed: bool) -> ModelResult<()> {
        let txn = db.begin().await?;
        let sql = "UPDATE reports SET resolved_at = now(), updated_at = now(), confirmed = $2
            WHERE id = $1 AND resolved_at IS NULL RETURNING *";
        let resolved = select::<Self>(&txn, sql, [id.into(), confirmed.into()]).await?;
        let finder = resolved.first().and_then(|report| report.user_id);
        if let Some(user_id) = finder.filter(|_| confirmed) {
            user_achievements::Model::award_report(&txn, user_id).await?;
        }
        txn.commit().await?;
        Ok(())
    }
}
