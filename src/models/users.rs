use async_trait::async_trait;
use chrono::{offset::Local, Duration};
use loco_rs::{auth::session::SessionUser, hash, prelude::*};
use serde::Deserialize;
use uuid::Uuid;

pub use super::_entities::users::{self, ActiveModel, Entity, Model};

pub const RESET_TOKEN_EXPIRATION_MIN: i64 = 60;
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
            sent_at + Duration::minutes(RESET_TOKEN_EXPIRATION_MIN) >= Local::now()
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
    pub async fn register(db: &DatabaseConnection, params: &RegisterParams) -> ModelResult<Self> {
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

impl ActiveModel {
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

    /// # Errors
    /// When the update fails.
    pub async fn set_forgot_password_sent(mut self, db: &DatabaseConnection) -> ModelResult<Model> {
        self.reset_sent_at = ActiveValue::set(Some(Local::now().into()));
        self.reset_token = ActiveValue::Set(Some(hash::random_string(40)));
        Ok(self.update(db).await?)
    }

    /// # Errors
    /// When the update fails.
    pub async fn verified(mut self, db: &DatabaseConnection) -> ModelResult<Model> {
        self.email_verified_at = ActiveValue::set(Some(Local::now().into()));
        self.email_verification_token = ActiveValue::Set(None);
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
        self.reset_token = ActiveValue::Set(None);
        self.reset_sent_at = ActiveValue::Set(None);
        Ok(self.update(db).await?)
    }
}
