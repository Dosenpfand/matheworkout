use loco_rs::{hash, prelude::*};
use sea_orm::{FromQueryResult, TransactionTrait};
use serde::Deserialize;

pub use super::_entities::assignments::{ActiveModel, Column, Entity, Model};
use super::{
    assignment_items,
    items::{self, Pick},
    learning_groups, select, topics, users,
};

impl ActiveModelBehavior for ActiveModel {}

/// The form for creating and changing an assignment.
#[derive(Debug, Clone, Deserialize)]
pub struct Params {
    pub name: String,
    pub starts_on: Date,
    pub due_on: Date,
    /// Empty for no class
    #[serde(default)]
    pub group: String,
}

/// An assignment in a list. `solved` counts for the student who asks.
#[derive(Debug, FromQueryResult)]
pub struct Listed {
    pub id: i64,
    pub name: String,
    pub group_id: Option<i64>,
    pub group_name: Option<String>,
    pub starts_on: Date,
    pub due_on: Date,
    /// Between the two dates, both included
    pub current: bool,
    pub total: i64,
    pub solved: i64,
}

/// Result of a student for a question: nothing when they never tried.
#[derive(Debug, FromQueryResult)]
pub struct ItemResult {
    pub user_id: i64,
    pub item_id: i64,
    pub solved: bool,
}

/// For SQL; the school day ends at midnight in Austria, not in UTC.
const TODAY: &str = "(now() AT TIME ZONE 'Europe/Vienna')::date";

/// `solved` counts until the due date.
const LIST: &str = "
    SELECT a.id, a.name, g.id AS group_id, g.name AS group_name, a.starts_on, a.due_on,
        (now() AT TIME ZONE 'Europe/Vienna')::date BETWEEN a.starts_on AND a.due_on AS current,
        (SELECT count(*) FROM assignment_items x JOIN items i ON i.id = x.item_id AND i.active
            WHERE x.assignment_id = a.id) AS total,
        (SELECT count(*) FROM assignment_items x JOIN items i ON i.id = x.item_id AND i.active
            WHERE x.assignment_id = a.id AND EXISTS (SELECT FROM answers
                WHERE item_id = i.id AND user_id = $1 AND correct
                    AND (created_at AT TIME ZONE 'Europe/Vienna')::date <= a.due_on)) AS solved
    FROM assignments a LEFT JOIN learning_groups g ON g.id = a.learning_group_id";

impl Params {
    /// The name of the problem, for the teacher.
    #[must_use]
    pub fn problem(&self) -> Option<&'static str> {
        if !(1..=150).contains(&self.name.trim().chars().count()) {
            Some("Bitte gib einen Titel mit höchstens 150 Zeichen an.")
        } else if self.due_on < self.starts_on {
            Some("Die Hausübung kann nicht vor dem Beginn fällig sein.")
        } else {
            None
        }
    }

    /// The chosen class, which has to belong to the teacher.
    ///
    /// # Errors
    /// When the class belongs to someone else or the query fails.
    pub async fn group_id(
        &self,
        db: &DatabaseConnection,
        owner: &users::Model,
    ) -> ModelResult<Option<i64>> {
        if self.group.is_empty() {
            return Ok(None);
        }
        let id = self.group.parse().map_err(|_| ModelError::EntityNotFound)?;
        let group = learning_groups::Model::find_owned(db, owner, id).await?;
        Ok(Some(group.id))
    }
}

impl Model {
    /// # Errors
    /// When the class belongs to someone else or the insert fails.
    pub async fn create(
        db: &DatabaseConnection,
        owner: &users::Model,
        params: &Params,
    ) -> ModelResult<Self> {
        Ok(ActiveModel {
            name: ActiveValue::set(params.name.trim().to_string()),
            starts_on: ActiveValue::set(params.starts_on),
            due_on: ActiveValue::set(params.due_on),
            learning_group_id: ActiveValue::set(params.group_id(db, owner).await?),
            share_token: ActiveValue::set(hash::random_string(40)),
            user_id: ActiveValue::set(owner.id),
            ..Default::default()
        }
        .insert(db)
        .await?)
    }

    /// An assignment of this teacher; others count as not found.
    ///
    /// # Errors
    /// When there is no such assignment or the query fails.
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

    /// An assignment the user may see: their class has it and it has begun, or
    /// it is their own. Others count as not found.
    ///
    /// # Errors
    /// When there is no such assignment or the query fails.
    pub async fn find_visible(
        db: &DatabaseConnection,
        user: &users::Model,
        id: i64,
    ) -> ModelResult<Self> {
        let sql = format!(
            "SELECT a.* FROM assignments a WHERE a.id = $1 AND (a.user_id = $2
            OR a.starts_on <= {TODAY} AND a.learning_group_id IN
                (SELECT learning_group_id FROM group_members WHERE user_id = $2))"
        );
        select::<Self>(db, &sql, [id.into(), user.id.into()])
            .await?
            .pop()
            .ok_or_else(|| ModelError::EntityNotFound)
    }

    /// Whether it is too late for this user; teachers can always try their own.
    ///
    /// # Errors
    /// When the query fails.
    pub async fn is_over(&self, db: &DatabaseConnection, user: &users::Model) -> ModelResult<bool> {
        let sql = format!("SELECT * FROM assignments WHERE id = $1 AND due_on < {TODAY}");
        let over: Vec<Self> = select(db, &sql, [self.id.into()]).await?;
        Ok(!over.is_empty() && self.user_id != user.id)
    }

    /// # Errors
    /// When there is no such assignment or the query fails.
    pub async fn find_by_token(db: &DatabaseConnection, token: &str) -> ModelResult<Self> {
        Entity::find()
            .filter(Column::ShareToken.eq(token))
            .one(db)
            .await?
            .ok_or_else(|| ModelError::EntityNotFound)
    }

    /// Assignments that have begun, of the classes a student is in, the latest due date first.
    ///
    /// # Errors
    /// When the query fails.
    pub async fn for_student(
        db: &DatabaseConnection,
        user: &users::Model,
    ) -> ModelResult<Vec<Listed>> {
        let sql = format!(
            "{LIST} WHERE a.starts_on <= {TODAY} AND a.learning_group_id IN
                (SELECT learning_group_id FROM group_members WHERE user_id = $1)
            ORDER BY a.due_on DESC, a.id DESC"
        );
        select(db, &sql, [user.id.into()]).await
    }

    /// # Errors
    /// When the query fails.
    pub async fn owned_by(
        db: &DatabaseConnection,
        owner: &users::Model,
    ) -> ModelResult<Vec<Listed>> {
        let sql = format!("{LIST} WHERE a.user_id = $1 ORDER BY a.id DESC");
        select(db, &sql, [owner.id.into()]).await
    }

    /// Adds questions; those already in the assignment are skipped. Returns
    /// how many are new.
    ///
    /// # Errors
    /// When the insert fails.
    pub async fn add_items(&self, db: &DatabaseConnection, items: &[i64]) -> ModelResult<u64> {
        let sql = "INSERT INTO assignment_items (assignment_id, item_id)
            SELECT $1, id FROM items WHERE active AND id = ANY(string_to_array($2, ',')::bigint[])
            ON CONFLICT DO NOTHING";
        let ids: Vec<_> = items.iter().map(ToString::to_string).collect();
        let statement = sea_orm::Statement::from_sql_and_values(
            sea_orm::DbBackend::Postgres,
            sql,
            [self.id.into(), ids.join(",").into()],
        );
        Ok(db.execute_raw(statement).await?.rows_affected())
    }

    /// Which questions the assignments of a teacher have.
    ///
    /// # Errors
    /// When the query fails.
    pub async fn contents(
        db: &DatabaseConnection,
        owner: &users::Model,
    ) -> ModelResult<Vec<assignment_items::Model>> {
        let sql = "SELECT x.* FROM assignment_items x JOIN assignments a ON a.id = x.assignment_id
            WHERE a.user_id = $1";
        select(db, sql, [owner.id.into()]).await
    }

    /// Exchanges a question for another one on the same topic. Returns false
    /// when there is none left.
    ///
    /// # Errors
    /// When the question is not in the assignment or a query fails.
    pub async fn swap_item(&self, db: &DatabaseConnection, item_id: i64) -> ModelResult<bool> {
        let entry = assignment_items::Entity::find()
            .filter(assignment_items::Column::AssignmentId.eq(self.id))
            .filter(assignment_items::Column::ItemId.eq(item_id))
            .one(db)
            .await?
            .ok_or_else(|| ModelError::EntityNotFound)?;
        let item = items::Entity::find_by_id(item_id)
            .one(db)
            .await?
            .ok_or_else(|| ModelError::EntityNotFound)?;
        let topic = topics::Model::find_by_id(db, item.topic_id).await?;
        let pick = Pick {
            school: topic.school,
            topics: vec![topic.id],
            group_id: self.learning_group_id,
            assignment_id: Some(self.id),
            graded_only: item.kind != "self_assessed",
            count: 1,
            ..Default::default()
        };
        let Some(new) = items::Model::pick(db, &pick).await?.pop() else {
            return Ok(false);
        };
        let mut entry = entry.into_active_model();
        entry.item_id = ActiveValue::set(new);
        entry.update(db).await?;
        Ok(true)
    }

    /// # Errors
    /// When the delete fails.
    pub async fn remove_item(&self, db: &DatabaseConnection, item_id: i64) -> ModelResult<()> {
        assignment_items::Entity::delete_many()
            .filter(assignment_items::Column::AssignmentId.eq(self.id))
            .filter(assignment_items::Column::ItemId.eq(item_id))
            .exec(db)
            .await?;
        Ok(())
    }

    /// Copies the assignment with its questions for `owner`. The class comes
    /// along only when it is theirs.
    ///
    /// # Errors
    /// When a query fails.
    pub async fn copy(
        &self,
        db: &DatabaseConnection,
        owner: &users::Model,
        name: &str,
    ) -> ModelResult<Self> {
        let txn = db.begin().await?;
        let same_owner = owner.id == self.user_id;
        let copy = ActiveModel {
            name: ActiveValue::set(name.to_string()),
            starts_on: ActiveValue::set(self.starts_on),
            due_on: ActiveValue::set(self.due_on),
            learning_group_id: ActiveValue::set(self.learning_group_id.filter(|_| same_owner)),
            share_token: ActiveValue::set(hash::random_string(40)),
            user_id: ActiveValue::set(owner.id),
            ..Default::default()
        }
        .insert(&txn)
        .await?;
        let sql = "INSERT INTO assignment_items (assignment_id, item_id)
            SELECT $1, item_id FROM assignment_items WHERE assignment_id = $2";
        txn.execute_raw(sea_orm::Statement::from_sql_and_values(
            sea_orm::DbBackend::Postgres,
            sql,
            [copy.id.into(), self.id.into()],
        ))
        .await?;
        txn.commit().await?;
        Ok(copy)
    }

    /// Results of everyone in the class for the questions of the assignment,
    /// from answers until the due date.
    ///
    /// # Errors
    /// When the query fails.
    pub async fn results(&self, db: &DatabaseConnection) -> ModelResult<Vec<ItemResult>> {
        let sql = "
            SELECT a.user_id, a.item_id, bool_or(a.correct) AS solved
            FROM answers a
            JOIN assignment_items x ON x.item_id = a.item_id AND x.assignment_id = $1
            JOIN group_members m ON m.user_id = a.user_id AND m.learning_group_id = $2
            WHERE (a.created_at AT TIME ZONE 'Europe/Vienna')::date <= $3
            GROUP BY a.user_id, a.item_id";
        let values = [
            self.id.into(),
            self.learning_group_id.into(),
            self.due_on.into(),
        ];
        select(db, sql, values).await
    }
}

impl ActiveModel {
    /// # Errors
    /// When the class belongs to someone else or the update fails.
    pub async fn change(
        mut self,
        db: &DatabaseConnection,
        owner: &users::Model,
        params: &Params,
    ) -> ModelResult<Model> {
        self.name = ActiveValue::set(params.name.trim().to_string());
        self.starts_on = ActiveValue::set(params.starts_on);
        self.due_on = ActiveValue::set(params.due_on);
        self.learning_group_id = ActiveValue::set(params.group_id(db, owner).await?);
        Ok(self.update(db).await?)
    }

    /// Replaces the link for colleagues; the old one stops working. Copies stay.
    ///
    /// # Errors
    /// When the update fails.
    pub async fn renew_link(mut self, db: &DatabaseConnection) -> ModelResult<Model> {
        self.share_token = ActiveValue::set(hash::random_string(40));
        Ok(self.update(db).await?)
    }
}
