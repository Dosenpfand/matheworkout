use loco_rs::{hash, prelude::*};
use sea_orm::{sea_query::OnConflict, FromQueryResult, QueryOrder};

pub use super::_entities::learning_groups::{ActiveModel, Column, Entity, Model};
use super::{_entities::group_members, select, users};

impl ActiveModelBehavior for ActiveModel {}

/// A student in the list of the teacher.
#[derive(Debug, FromQueryResult)]
pub struct Member {
    pub id: i64,
    pub first_name: String,
    pub last_name: String,
    pub email: String,
    pub avatar_at: Option<DateTimeWithTimeZone>,
    /// Imported by the owner of the class and never signed in
    pub unused: bool,
    pub correct: i64,
}

/// A class with its number of students.
#[derive(Debug, FromQueryResult)]
pub struct Listed {
    pub id: i64,
    pub name: String,
    pub owner: String,
    pub members: i64,
}

/// A class of a student, with their place in the ranking by right answers.
#[derive(Debug, FromQueryResult)]
pub struct Membership {
    pub id: i64,
    pub name: String,
    pub position: i64,
    pub members: i64,
}

impl Model {
    /// # Errors
    /// When the insert fails.
    pub async fn create(
        db: &impl ConnectionTrait,
        owner: &users::Model,
        name: &str,
    ) -> ModelResult<Self> {
        Ok(ActiveModel::new(owner.id, name).insert(db).await?)
    }

    /// The teacher's class with this name.
    ///
    /// # Errors
    /// When a query fails.
    pub async fn find_or_create(
        db: &impl ConnectionTrait,
        owner: &users::Model,
        name: &str,
    ) -> ModelResult<Self> {
        let found = Entity::find()
            .filter(Column::UserId.eq(owner.id))
            .filter(Column::Name.eq(name.trim()))
            .order_by_asc(Column::Id)
            .one(db)
            .await?;
        match found {
            Some(group) => Ok(group),
            None => Self::create(db, owner, name).await,
        }
    }

    /// A class of this teacher; other classes count as not found.
    ///
    /// # Errors
    /// When there is no such class or the query fails.
    pub async fn find_owned(
        db: &DatabaseConnection,
        owner: &users::Model,
        id: i64,
    ) -> ModelResult<Self> {
        Entity::find_by_id(id)
            .filter(Column::UserId.eq(owner.id))
            .one(db)
            .await?
            .ok_or_else(|| ModelError::EntityNotFound)
    }

    /// # Errors
    /// When there is no such class or the query fails.
    pub async fn find_by_token(db: &DatabaseConnection, token: &str) -> ModelResult<Self> {
        Entity::find()
            .filter(Column::JoinToken.eq(token))
            .one(db)
            .await?
            .ok_or_else(|| ModelError::EntityNotFound)
    }

    /// # Errors
    /// When the query fails.
    pub async fn owned_by(db: &DatabaseConnection, owner: &users::Model) -> ModelResult<Vec<Self>> {
        Ok(Entity::find()
            .filter(Column::UserId.eq(owner.id))
            .order_by_asc(Column::Name)
            .all(db)
            .await?)
    }

    /// Classes of one teacher, or of everyone.
    ///
    /// # Errors
    /// When the query fails.
    pub async fn list(
        db: &DatabaseConnection,
        owner: Option<&users::Model>,
    ) -> ModelResult<Vec<Listed>> {
        let sql = "
            SELECT g.id, g.name, u.first_name || ' ' || u.last_name AS owner,
                (SELECT count(*) FROM group_members WHERE learning_group_id = g.id) AS members
            FROM learning_groups g JOIN users u ON u.id = g.user_id
            WHERE $1::bigint IS NULL OR g.user_id = $1
            ORDER BY g.name, g.id";
        select(db, sql, [owner.map(|o| o.id).into()]).await
    }

    /// # Errors
    /// When the query fails.
    pub async fn members(&self, db: &DatabaseConnection) -> ModelResult<Vec<Member>> {
        let sql = "
            SELECT u.id, u.first_name, u.last_name, u.email, u.avatar_at,
                coalesce(u.imported_by = $2, false) AND u.password = $3 AS unused,
                u.earlier_correct + (SELECT count(*) FROM answers WHERE user_id = u.id AND correct) AS correct
            FROM users u JOIN group_members m ON m.user_id = u.id
            WHERE m.learning_group_id = $1
            ORDER BY u.last_name, u.first_name, u.id";
        let values = [
            self.id.into(),
            self.user_id.into(),
            users::NO_PASSWORD.into(),
        ];
        select(db, sql, values).await
    }

    /// Returns false when the user was a member already.
    ///
    /// # Errors
    /// When the insert fails.
    pub async fn add_member(&self, db: &impl ConnectionTrait, user_id: i64) -> ModelResult<bool> {
        let inserted = group_members::Entity::insert(group_members::ActiveModel {
            learning_group_id: ActiveValue::set(self.id),
            user_id: ActiveValue::set(user_id),
            ..Default::default()
        })
        .on_conflict(
            OnConflict::columns([
                group_members::Column::LearningGroupId,
                group_members::Column::UserId,
            ])
            .do_nothing()
            .to_owned(),
        )
        .exec_without_returning(db)
        .await?;
        Ok(inserted > 0)
    }

    /// # Errors
    /// When the delete fails.
    pub async fn remove_member(&self, db: &DatabaseConnection, user_id: i64) -> ModelResult<()> {
        group_members::Entity::delete_many()
            .filter(group_members::Column::LearningGroupId.eq(self.id))
            .filter(group_members::Column::UserId.eq(user_id))
            .exec(db)
            .await?;
        Ok(())
    }

    /// Students with the same number of right answers share a place.
    ///
    /// # Errors
    /// When the query fails.
    pub async fn memberships(
        db: &impl ConnectionTrait,
        user_id: i64,
    ) -> ModelResult<Vec<Membership>> {
        let sql = "
            WITH scores AS (
                SELECT m.learning_group_id, m.user_id,
                    u.earlier_correct
                        + (SELECT count(*) FROM answers a WHERE a.user_id = u.id AND a.correct) AS correct
                FROM group_members m JOIN users u ON u.id = m.user_id
                WHERE m.learning_group_id IN
                    (SELECT learning_group_id FROM group_members WHERE user_id = $1)
            ), ranked AS (
                SELECT *, rank() OVER (PARTITION BY learning_group_id ORDER BY correct DESC) AS position,
                    count(*) OVER (PARTITION BY learning_group_id) AS members
                FROM scores
            )
            SELECT g.id, g.name, r.position, r.members
            FROM ranked r JOIN learning_groups g ON g.id = r.learning_group_id
            WHERE r.user_id = $1 ORDER BY g.name, g.id";
        select(db, sql, [user_id.into()]).await
    }
}

impl ActiveModel {
    /// A class with a new link to join.
    #[must_use]
    pub fn new(owner_id: i64, name: &str) -> Self {
        Self {
            name: ActiveValue::set(name.trim().to_string()),
            join_token: ActiveValue::set(hash::random_string(40)),
            user_id: ActiveValue::set(owner_id),
            ..Default::default()
        }
    }

    /// # Errors
    /// When the update fails.
    pub async fn rename(mut self, db: &DatabaseConnection, name: &str) -> ModelResult<Model> {
        self.name = ActiveValue::set(name.trim().to_string());
        Ok(self.update(db).await?)
    }

    /// Replaces the link to join; the old one stops working. Members stay.
    ///
    /// # Errors
    /// When the update fails.
    pub async fn renew_link(mut self, db: &DatabaseConnection) -> ModelResult<Model> {
        self.join_token = ActiveValue::set(hash::random_string(40));
        Ok(self.update(db).await?)
    }
}
