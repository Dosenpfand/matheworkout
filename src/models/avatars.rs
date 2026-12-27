//! Profile pictures. Besides the user, their classmates, teachers and opponents in
//! duels get to see them, and admins.
use chrono::Utc;
use loco_rs::prelude::*;
use sea_orm::{sea_query::OnConflict, TransactionTrait};

pub use super::_entities::avatars::{ActiveModel, Column, Entity, Model};
use super::users;
use crate::avatar::Look;

impl ActiveModelBehavior for ActiveModel {}

impl Model {
    /// Stores or replaces the picture of a user.
    ///
    /// # Errors
    /// When a query fails.
    pub async fn store(
        db: &DatabaseConnection,
        user: users::Model,
        look: &Look,
    ) -> ModelResult<()> {
        let look = serde_json::to_value(look).map_err(|e| ModelError::Any(e.into()))?;
        let txn = db.begin().await?;
        let avatar = ActiveModel {
            user_id: ActiveValue::set(user.id),
            look: ActiveValue::set(look),
            ..Default::default()
        };
        Entity::insert(avatar)
            .on_conflict(
                OnConflict::column(Column::UserId)
                    .update_column(Column::Look)
                    .to_owned(),
            )
            .exec_without_returning(&txn)
            .await?;
        let mut user = user.into_active_model();
        user.avatar_at = ActiveValue::set(Some(Utc::now().into()));
        user.update(&txn).await?;
        txn.commit().await?;
        Ok(())
    }

    /// # Errors
    /// When a query fails.
    pub async fn remove(db: &DatabaseConnection, user: users::Model) -> ModelResult<()> {
        let txn = db.begin().await?;
        Entity::delete_many()
            .filter(Column::UserId.eq(user.id))
            .exec(&txn)
            .await?;
        let mut user = user.into_active_model();
        user.avatar_at = ActiveValue::set(None);
        user.update(&txn).await?;
        txn.commit().await?;
        Ok(())
    }

    /// What the user has chosen; the default without a picture.
    ///
    /// # Errors
    /// When the query fails.
    pub async fn look_of(db: &DatabaseConnection, user: &users::Model) -> ModelResult<Look> {
        let avatar = Self::find_visible(db, user, user.id).await?;
        Ok(avatar.map(|a| a.look()).unwrap_or_default())
    }

    #[must_use]
    pub fn look(&self) -> Look {
        serde_json::from_value(self.look.clone()).unwrap_or_default()
    }

    /// The picture of a user, if there is one and `viewer` may see it.
    ///
    /// # Errors
    /// When the query fails.
    pub async fn find_visible(
        db: &DatabaseConnection,
        viewer: &users::Model,
        user_id: i64,
    ) -> ModelResult<Option<Self>> {
        let sql = "
            SELECT * FROM avatars
            WHERE user_id = $1 AND ($1 = $2 OR $3
                OR EXISTS (
                    SELECT FROM group_members m JOIN learning_groups g ON g.id = m.learning_group_id
                    WHERE m.user_id = $1 AND (g.user_id = $2 OR EXISTS (
                        SELECT FROM group_members WHERE learning_group_id = g.id AND user_id = $2)))
                OR EXISTS (
                    SELECT FROM duels WHERE (user_id = $1 AND opponent_id = $2)
                        OR (user_id = $2 AND opponent_id = $1)))";
        let values = [user_id.into(), viewer.id.into(), viewer.is_admin().into()];
        Ok(super::select(db, sql, values).await?.into_iter().next())
    }
}
