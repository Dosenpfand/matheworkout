use async_trait::async_trait;
use axum::{
    http::{header::ACCEPT, request::Parts, HeaderValue, Method},
    response::Response,
};
use chrono::{offset::Local, Duration};
use loco_rs::{
    auth::session::{signed_out, SessionUser},
    hash,
    prelude::*,
};
use sea_orm::{Condition, FromQueryResult, QueryOrder, TransactionTrait};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub use super::_entities::users::{self, ActiveModel, Entity, Model};
use super::{answers, duels, select, simulations, user_achievements};
use crate::legacy_password;

pub const RESET_TOKEN_EXPIRATION_MIN: i64 = 60;
/// Imported students choose their password within this time.
pub const ACTIVATION_EXPIRATION_MIN: i64 = 7 * 24 * 60;
/// Not a hash, so nobody can sign in with it.
pub(crate) const NO_PASSWORD: &str = "!";
pub const MIN_PASSWORD_LENGTH: usize = 8;

pub const ROLE_STUDENT: &str = "student";
pub const ROLE_TEACHER: &str = "teacher";
pub const ROLE_ADMIN: &str = "admin";

/// The registration form. Admins are never created through it.
#[derive(Debug, Deserialize, Validate)]
pub struct RegisterParams {
    #[validate(length(min = 1, max = 100, message = "Bitte gib deinen Vornamen an."))]
    pub first_name: String,
    #[validate(length(min = 1, max = 100, message = "Bitte gib deinen Nachnamen an."))]
    pub last_name: String,
    #[validate(email(message = "Bitte gib eine gültige E-Mail-Adresse an."))]
    pub email: String,
    #[validate(length(min = 8, message = "Das Passwort muss mindestens 8 Zeichen lang sein."))]
    pub password: String,
    #[validate(must_match(other = "password", message = "Die Passwörter stimmen nicht überein."))]
    pub password_confirmation: String,
    #[validate(custom(function = "valid_public_role"))]
    pub role: String,
    #[validate(custom(function = "valid_school_type"))]
    pub school_type: String,
}

fn valid_public_role(role: &str) -> Result<(), validator::ValidationError> {
    if [ROLE_STUDENT, ROLE_TEACHER].contains(&role) {
        return Ok(());
    }
    Err(validator::ValidationError::new("role").with_message("Bitte wähle eine Rolle.".into()))
}

fn valid_school_type(school_type: &str) -> Result<(), validator::ValidationError> {
    if ["ahs", "bhs"].contains(&school_type) {
        return Ok(());
    }
    Err(validator::ValidationError::new("school_type")
        .with_message("Bitte wähle einen Schultyp.".into()))
}

/// E-mail addresses are compared and stored in lower case.
#[must_use]
pub fn normalize_email(email: &str) -> String {
    email.trim().to_lowercase()
}

#[async_trait::async_trait]
impl ActiveModelBehavior for super::_entities::users::ActiveModel {
    async fn before_save<C>(mut self, _db: &C, insert: bool) -> Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        if insert {
            self.pid = ActiveValue::Set(Uuid::new_v4());
        }
        Ok(self)
    }
}

#[async_trait]
impl SessionUser for Model {
    async fn find_by_session_id(ctx: &AppContext, id: &str) -> Result<Option<Self>> {
        match Self::find_by_pid(&ctx.db, id).await {
            Ok(user) => Ok(Some(user)),
            Err(ModelError::EntityNotFound) => Ok(None),
            Err(err) => Err(err.into()),
        }
    }

    /// Messengers that fetch a shared link for its preview accept anything instead of asking for
    /// HTML. They go to the sign-in page like browsers do; HTMX gets its 401, see `app.js`.
    async fn on_signed_out(ctx: &AppContext, parts: &Parts) -> Response {
        let accepts_anything = parts.headers.get(ACCEPT).is_none_or(|accept| {
            accept.is_empty() || accept.to_str().is_ok_and(|a| a.contains("*/*"))
        });
        let is_page = [Method::GET, Method::HEAD].contains(&parts.method)
            && !parts.headers.contains_key("hx-request");
        if !(is_page && accepts_anything) {
            return signed_out(parts, ctx);
        }
        let mut parts = parts.clone();
        parts
            .headers
            .insert(ACCEPT, HeaderValue::from_static("text/html"));
        signed_out(&parts, ctx)
    }
}

impl Model {
    async fn find_one_by(
        db: &DatabaseConnection,
        column: users::Column,
        value: impl Into<sea_orm::Value>,
    ) -> ModelResult<Self> {
        Entity::find()
            .filter(column.eq(value))
            .one(db)
            .await?
            .ok_or_else(|| ModelError::EntityNotFound)
    }

    /// # Errors
    /// When there is no such user or the query fails.
    pub async fn find_by_email(db: &DatabaseConnection, email: &str) -> ModelResult<Self> {
        Self::find_one_by(db, users::Column::Email, normalize_email(email)).await
    }

    /// # Errors
    /// When there is no such user or the query fails.
    pub async fn find_by_pid(db: &DatabaseConnection, pid: &str) -> ModelResult<Self> {
        let pid = Uuid::parse_str(pid).map_err(|_| ModelError::EntityNotFound)?;
        Self::find_one_by(db, users::Column::Pid, pid).await
    }

    /// # Errors
    /// When the token is unknown or the query fails.
    pub async fn find_by_verification_token(
        db: &DatabaseConnection,
        token: &str,
    ) -> ModelResult<Self> {
        Self::find_one_by(db, users::Column::EmailVerificationToken, token).await
    }

    /// # Errors
    /// When the token is unknown or expired, or the query fails.
    pub async fn find_by_reset_token(db: &DatabaseConnection, token: &str) -> ModelResult<Self> {
        let user = Self::find_one_by(db, users::Column::ResetToken, token).await?;
        let valid = user.reset_sent_at.is_some_and(|sent_at| {
            let minutes = if user.password == NO_PASSWORD {
                ACTIVATION_EXPIRATION_MIN
            } else {
                RESET_TOKEN_EXPIRATION_MIN
            };
            sent_at + Duration::minutes(minutes) >= Local::now()
        });
        if valid {
            Ok(user)
        } else {
            Err(ModelError::EntityNotFound)
        }
    }

    #[must_use]
    pub fn verify_password(&self, password: &str) -> bool {
        hash::verify_password(password, &self.password)
            || legacy_password::verify(password, &self.password)
    }

    /// Replaces a hash of the previous site, now that the password is known.
    /// A link to reset it stays valid.
    ///
    /// # Errors
    /// When hashing or the update fails.
    pub async fn renew_password_hash(
        self,
        db: &DatabaseConnection,
        password: &str,
    ) -> ModelResult<Self> {
        if !legacy_password::is_legacy(&self.password) {
            return Ok(self);
        }
        let hashed = hash::hash_password(password).map_err(|e| ModelError::Any(e.into()))?;
        let mut user = self.into_active_model();
        user.password = ActiveValue::set(hashed);
        Ok(user.update(db).await?)
    }

    #[must_use]
    pub fn is_teacher(&self) -> bool {
        self.role == ROLE_TEACHER
    }

    #[must_use]
    pub fn is_admin(&self) -> bool {
        self.role == ROLE_ADMIN
    }

    /// # Errors
    /// `EntityAlreadyExists` when the address is taken, or when the insert fails.
    pub async fn register(db: &impl ConnectionTrait, params: &RegisterParams) -> ModelResult<Self> {
        let password =
            hash::hash_password(&params.password).map_err(|e| ModelError::Any(e.into()))?;
        // The unique index decides, so two simultaneous sign-ups cannot both win.
        ActiveModel {
            email: ActiveValue::set(normalize_email(&params.email)),
            password: ActiveValue::set(password),
            first_name: ActiveValue::set(params.first_name.trim().to_owned()),
            last_name: ActiveValue::set(params.last_name.trim().to_owned()),
            role: ActiveValue::set(params.role.clone()),
            school_type: ActiveValue::set(params.school_type.clone()),
            ..Default::default()
        }
        .insert(db)
        .await
        .map_err(|err| match err.sql_err() {
            Some(sea_orm::SqlErr::UniqueConstraintViolation(_)) => ModelError::EntityAlreadyExists,
            _ => err.into(),
        })
    }
}

/// The fields users can change themselves.
#[derive(Debug, Deserialize, Validate)]
pub struct ProfileParams {
    #[validate(length(min = 1, max = 100, message = "Bitte gib deinen Vornamen an."))]
    pub first_name: String,
    #[validate(length(min = 1, max = 100, message = "Bitte gib deinen Nachnamen an."))]
    pub last_name: String,
    #[validate(custom(function = "valid_school_type"))]
    pub school_type: String,
}

/// A student from the file of a teacher.
#[derive(Debug, Clone, Deserialize, Validate, PartialEq, Eq)]
pub struct ImportRow {
    #[serde(rename = "Vorname")]
    #[validate(length(min = 1, max = 100, message = "Vorname fehlt"))]
    pub first_name: String,
    #[serde(rename = "Nachname")]
    #[validate(length(min = 1, max = 100, message = "Nachname fehlt"))]
    pub last_name: String,
    #[serde(rename = "E-Mail-Adresse")]
    #[validate(email(message = "ungültige E-Mail-Adresse"))]
    pub email: String,
    #[serde(rename = "Klasse")]
    #[validate(length(min = 1, max = 150, message = "Klasse fehlt"))]
    pub group: String,
}

/// A user in the list of the admin.
#[derive(Debug, FromQueryResult, Serialize)]
pub struct Listed {
    pub id: i64,
    pub first_name: String,
    pub last_name: String,
    pub email: String,
    pub role: String,
    pub school_type: String,
    pub verified: bool,
    pub answers: i64,
    /// Of all pages
    pub total: i64,
}

impl Model {
    /// Teachers and admins; admins can do everything teachers can.
    #[must_use]
    pub fn can_teach(&self) -> bool {
        self.is_teacher() || self.is_admin()
    }

    /// Creates a student without a password; the activation mail leads to one.
    ///
    /// # Errors
    /// `EntityAlreadyExists` when the address is taken, or when the insert fails.
    pub async fn import(
        db: &impl ConnectionTrait,
        teacher: &Self,
        row: &ImportRow,
    ) -> ModelResult<Self> {
        ActiveModel {
            email: ActiveValue::set(normalize_email(&row.email)),
            password: ActiveValue::set(NO_PASSWORD.to_string()),
            first_name: ActiveValue::set(row.first_name.trim().to_owned()),
            last_name: ActiveValue::set(row.last_name.trim().to_owned()),
            role: ActiveValue::set(ROLE_STUDENT.to_string()),
            school_type: ActiveValue::set(teacher.school_type.clone()),
            imported_by: ActiveValue::set(Some(teacher.id)),
            reset_sent_at: ActiveValue::set(Some(Local::now().into())),
            reset_token: ActiveValue::Set(Some(hash::random_string(40))),
            ..Default::default()
        }
        .insert(db)
        .await
        .map_err(|err| match err.sql_err() {
            Some(sea_orm::SqlErr::UniqueConstraintViolation(_)) => ModelError::EntityAlreadyExists,
            _ => err.into(),
        })
    }

    fn unused_imports(&self) -> sea_orm::Condition {
        sea_orm::Condition::all()
            .add(users::Column::ImportedBy.eq(self.id))
            // Whoever signed in has chosen a password before.
            .add(users::Column::Password.eq(NO_PASSWORD))
    }

    /// Students this teacher imported who never signed in.
    ///
    /// # Errors
    /// When the query fails.
    pub async fn never_signed_in(&self, db: &DatabaseConnection) -> ModelResult<Vec<Self>> {
        Ok(Entity::find()
            .filter(self.unused_imports())
            .order_by_asc(users::Column::LastName)
            .order_by_asc(users::Column::FirstName)
            .all(db)
            .await?)
    }

    /// Deletes such a student. Everyone else counts as not found.
    ///
    /// # Errors
    /// When there is no such student or the query fails.
    pub async fn delete_unused_import(&self, db: &DatabaseConnection, id: i64) -> ModelResult<()> {
        let deleted = Entity::delete_many()
            .filter(self.unused_imports())
            .filter(users::Column::Id.eq(id))
            .exec(db)
            .await?;
        if deleted.rows_affected == 0 {
            return Err(ModelError::EntityNotFound);
        }
        Ok(())
    }

    /// Users whose name or address contains `search`, newest first.
    ///
    /// # Errors
    /// When the query fails.
    pub async fn search(
        db: &DatabaseConnection,
        search: &str,
        page: u32,
        per_page: u32,
    ) -> ModelResult<Vec<Listed>> {
        let sql = "
            SELECT id, first_name, last_name, email, role, school_type,
                email_verified_at IS NOT NULL AS verified,
                earlier_answers + (SELECT count(*) FROM answers WHERE user_id = users.id) AS answers,
                count(*) OVER () AS total
            FROM users
            WHERE strpos(lower(first_name || ' ' || last_name || ' ' || email), lower($1)) > 0
            ORDER BY users.id DESC LIMIT $2 OFFSET $3";
        let offset = i64::from(page.saturating_sub(1)) * i64::from(per_page);
        let values = [
            search.trim().into(),
            i64::from(per_page).into(),
            offset.into(),
        ];
        select(db, sql, values).await
    }

    /// Forgets all answers, exams in Matura mode, duels and achievements. The
    /// exams of a class stay: there is only one attempt.
    ///
    /// # Errors
    /// When a query fails.
    pub async fn delete_statistics(&self, db: &DatabaseConnection) -> ModelResult<()> {
        let txn = db.begin().await?;
        answers::Entity::delete_many()
            .filter(answers::Column::UserId.eq(self.id))
            .exec(&txn)
            .await?;
        simulations::Entity::delete_many()
            .filter(simulations::Column::UserId.eq(self.id))
            .filter(simulations::Column::ClassExamId.is_null())
            .exec(&txn)
            .await?;
        // For the other one they are gone as well.
        duels::Entity::delete_many()
            .filter(
                Condition::any()
                    .add(duels::Column::UserId.eq(self.id))
                    .add(duels::Column::OpponentId.eq(self.id)),
            )
            .exec(&txn)
            .await?;
        user_achievements::Entity::delete_many()
            .filter(user_achievements::Column::UserId.eq(self.id))
            .exec(&txn)
            .await?;
        let mut user = self.clone().into_active_model();
        user.earlier_answers = ActiveValue::set(0);
        user.earlier_correct = ActiveValue::set(0);
        user.update(&txn).await?;
        txn.commit().await?;
        Ok(())
    }
}

impl ActiveModel {
    /// # Errors
    /// When the update fails.
    pub async fn change_profile(
        mut self,
        db: &DatabaseConnection,
        params: &ProfileParams,
    ) -> ModelResult<Model> {
        self.first_name = ActiveValue::set(params.first_name.trim().to_string());
        self.last_name = ActiveValue::set(params.last_name.trim().to_string());
        self.school_type = ActiveValue::set(params.school_type.clone());
        Ok(self.update(db).await?)
    }

    /// The date of the exam and the number of questions per week, both optional.
    ///
    /// # Errors
    /// When the update fails.
    pub async fn set_goal(
        mut self,
        db: &DatabaseConnection,
        matura_on: Option<Date>,
        weekly_goal: Option<i32>,
    ) -> ModelResult<Model> {
        self.matura_on = ActiveValue::set(matura_on);
        self.weekly_goal = ActiveValue::set(weekly_goal);
        Ok(self.update(db).await?)
    }

    /// # Errors
    /// `ModelError::Message` for an unknown role, or when the update fails.
    pub async fn change_role(mut self, db: &DatabaseConnection, role: &str) -> ModelResult<Model> {
        if ![ROLE_STUDENT, ROLE_TEACHER, ROLE_ADMIN].contains(&role) {
            return Err(ModelError::Message(format!("unknown role {role}")));
        }
        self.role = ActiveValue::set(role.to_string());
        Ok(self.update(db).await?)
    }

    /// # Errors
    /// When the update fails.
    pub async fn set_email_verification_sent(
        mut self,
        db: &DatabaseConnection,
    ) -> ModelResult<Model> {
        self.email_verification_sent_at = ActiveValue::set(Some(Local::now().into()));
        self.email_verification_token = ActiveValue::Set(Some(hash::random_string(40)));
        Ok(self.update(db).await?)
    }

    /// Another address, with a new link to confirm it. Links sent to the
    /// old one stop working, whoever reads mail there must not get in.
    ///
    /// # Errors
    /// `EntityAlreadyExists` when the address is taken, or when the update fails.
    pub async fn change_email(
        mut self,
        db: &DatabaseConnection,
        email: &str,
    ) -> ModelResult<Model> {
        self.email = ActiveValue::set(normalize_email(email));
        self.email_verified_at = ActiveValue::set(None);
        self.reset_token = ActiveValue::set(None);
        self.reset_sent_at = ActiveValue::set(None);
        self.set_email_verification_sent(db)
            .await
            .map_err(|err| match err {
                ModelError::DbErr(err)
                    if matches!(
                        err.sql_err(),
                        Some(sea_orm::SqlErr::UniqueConstraintViolation(_))
                    ) =>
                {
                    ModelError::EntityAlreadyExists
                }
                err => err,
            })
    }

    /// # Errors
    /// When the update fails.
    pub async fn set_forgot_password_sent(mut self, db: &DatabaseConnection) -> ModelResult<Model> {
        self.reset_sent_at = ActiveValue::set(Some(Local::now().into()));
        self.reset_token = ActiveValue::Set(Some(hash::random_string(40)));
        Ok(self.update(db).await?)
    }

    /// # Errors
    /// When the update fails.
    pub async fn verified(mut self, db: &impl ConnectionTrait) -> ModelResult<Model> {
        self.email_verified_at = ActiveValue::set(Some(Local::now().into()));
        self.email_verification_token = ActiveValue::Set(None);
        Ok(self.update(db).await?)
    }

    /// # Errors
    /// When hashing or the update fails.
    pub async fn set_password(
        mut self,
        db: &DatabaseConnection,
        password: &str,
    ) -> ModelResult<Model> {
        let hashed = hash::hash_password(password).map_err(|e| ModelError::Any(e.into()))?;
        self.password = ActiveValue::set(hashed);
        self.reset_token = ActiveValue::Set(None);
        Ok(self.update(db).await?)
    }

    /// Sets a new password and uses up the reset token.
    ///
    /// # Errors
    /// When hashing or the update fails.
    pub async fn reset_password(
        mut self,
        db: &DatabaseConnection,
        password: &str,
    ) -> ModelResult<Model> {
        let hashed = hash::hash_password(password).map_err(|e| ModelError::Any(e.into()))?;
        self.password = ActiveValue::set(hashed);
        // The link came by e-mail, so the address works.
        if self.email_verified_at.as_ref().is_none() {
            self.email_verified_at = ActiveValue::set(Some(Local::now().into()));
            self.email_verification_token = ActiveValue::Set(None);
        }
        self.reset_token = ActiveValue::Set(None);
        self.reset_sent_at = ActiveValue::Set(None);
        Ok(self.update(db).await?)
    }
}
