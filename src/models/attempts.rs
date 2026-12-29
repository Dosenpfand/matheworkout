//! Counts what may happen only so often, such as signing in with a wrong password.
use chrono::{Duration, Utc};
use loco_rs::prelude::*;
use sea_orm::QuerySelect;

pub use super::_entities::attempts::{ActiveModel, Column, Entity, Model};
use super::users;

impl ActiveModelBehavior for ActiveModel {}

/// Something to count, and for how long it counts.
#[derive(Debug, Clone, Copy)]
pub struct Kind {
    name: &'static str,
    minutes: i64,
}

/// By e-mail address
pub const LOGIN: Kind = Kind {
    name: "login",
    minutes: 15,
};
/// By IP address
pub const LOGIN_IP: Kind = Kind {
    name: "login-ip",
    minutes: 15,
};
/// Mails with a reset link, by e-mail address
pub const RESET: Kind = Kind {
    name: "reset",
    minutes: 60,
};
/// By IP address
pub const RESET_IP: Kind = Kind {
    name: "reset-ip",
    minutes: 60,
};
/// Mails with a link to confirm the address, by user
pub const VERIFY: Kind = Kind {
    name: "verify",
    minutes: 24 * 60,
};
/// By teacher
pub const IMPORT: Kind = Kind {
    name: "import",
    minutes: 24 * 60,
};
/// Reported mistakes, by user
pub const REPORT: Kind = Kind {
    name: "report",
    minutes: 24 * 60,
};

/// No address is longer; anything else is not worth storing.
const MAX_KEY_LENGTH: usize = 254;

fn shorten(key: &str) -> String {
    key.chars().take(MAX_KEY_LENGTH).collect()
}

impl Model {
    /// # Errors
    /// When a query fails.
    pub async fn add(db: &impl ConnectionTrait, kind: Kind, key: &str) -> ModelResult<Self> {
        // Nothing is kept longer than the longest limit needs.
        Entity::delete_many()
            .filter(Column::CreatedAt.lt(Utc::now() - Duration::minutes(IMPORT.minutes)))
            .exec(db)
            .await?;
        let attempt = ActiveModel {
            kind: ActiveValue::set(kind.name.to_string()),
            key: ActiveValue::set(shorten(key)),
            ..Default::default()
        };
        Ok(attempt.insert(db).await?)
    }

    /// # Errors
    /// When the query fails.
    pub async fn count(db: &impl ConnectionTrait, kind: Kind, key: &str) -> ModelResult<usize> {
        let count = Entity::find()
            .filter(Column::Kind.eq(kind.name))
            .filter(Column::Key.eq(shorten(key)))
            .filter(Column::CreatedAt.gt(Utc::now() - Duration::minutes(kind.minutes)))
            .count(db)
            .await?;
        Ok(usize::try_from(count).unwrap_or(usize::MAX))
    }

    /// Counts `wanted` imports of a teacher before they happen, so that uploads
    /// at the same time cannot exceed `max` together. Without room for all of
    /// them it counts none and returns how many there were before.
    ///
    /// # Errors
    /// When a query fails.
    pub async fn reserve_imports(
        db: &DatabaseConnection,
        teacher: &users::Model,
        wanted: usize,
        max: usize,
    ) -> ModelResult<Result<Vec<Self>, usize>> {
        let txn = db.begin().await?;
        users::Entity::find_by_id(teacher.id)
            .lock_exclusive()
            .one(&txn)
            .await?;
        let key = teacher.id.to_string();
        let before = Self::count(&txn, IMPORT, &key).await?;
        if before.saturating_add(wanted) > max {
            return Ok(Err(before));
        }
        let mut reserved = Vec::with_capacity(wanted);
        for _ in 0..wanted {
            reserved.push(Self::add(&txn, IMPORT, &key).await?);
        }
        txn.commit().await?;
        Ok(Ok(reserved))
    }

    /// # Errors
    /// When the query fails.
    pub async fn clear(db: &DatabaseConnection, kind: Kind, key: &str) -> ModelResult<()> {
        Entity::delete_many()
            .filter(Column::Kind.eq(kind.name))
            .filter(Column::Key.eq(shorten(key)))
            .exec(db)
            .await?;
        Ok(())
    }
}
