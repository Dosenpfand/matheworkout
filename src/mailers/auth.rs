// auth mailer
#![allow(non_upper_case_globals)]

use loco_rs::prelude::*;
use serde_json::json;

use crate::{models::users, settings::Settings};

static welcome: Dir<'_> = include_dir!("src/mailers/auth/welcome");
static activation: Dir<'_> = include_dir!("src/mailers/auth/activation");
static forgot: Dir<'_> = include_dir!("src/mailers/auth/forgot");

#[allow(clippy::module_name_repetitions)]
pub struct AuthMailer {}
impl Mailer for AuthMailer {}
impl AuthMailer {
    /// Sending welcome email the the given user
    ///
    /// # Errors
    ///
    /// When email sending is failed
    pub async fn send_welcome(ctx: &AppContext, user: &users::Model) -> Result<()> {
        Self::mail_template(
            ctx,
            &welcome,
            mailer::Args {
                to: user.email.clone(),
                locals: json!({
                  "name": user.first_name,
                  "verifyToken": user.email_verification_token,
                  "host": Settings::load(ctx)?.url("")
                }),
                ..Default::default()
            },
        )
        .await?;

        Ok(())
    }

    /// Tells a student that a teacher created an account for them.
    ///
    /// # Errors
    ///
    /// When email sending is failed
    pub async fn send_activation(
        ctx: &AppContext,
        user: &users::Model,
        teacher: &users::Model,
    ) -> Result<()> {
        Self::mail_template(
            ctx,
            &activation,
            mailer::Args {
                to: user.email.clone(),
                locals: json!({
                  "name": user.first_name,
                  "teacher": format!("{} {}", teacher.first_name, teacher.last_name),
                  "email": user.email,
                  "resetToken": user.reset_token,
                  "host": Settings::load(ctx)?.url("")
                }),
                ..Default::default()
            },
        )
        .await?;

        Ok(())
    }

    /// Sending forgot password email
    ///
    /// # Errors
    ///
    /// When email sending is failed
    pub async fn forgot_password(ctx: &AppContext, user: &users::Model) -> Result<()> {
        Self::mail_template(
            ctx,
            &forgot,
            mailer::Args {
                to: user.email.clone(),
                locals: json!({
                  "name": user.first_name,
                  "resetToken": user.reset_token,
                  "host": Settings::load(ctx)?.url("")
                }),
                ..Default::default()
            },
        )
        .await?;

        Ok(())
    }
}
