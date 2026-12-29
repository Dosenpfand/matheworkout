//! Registration, sign-in, e-mail confirmation and password reset as HTML forms.
use std::collections::BTreeMap;

use axum::{extract::Query, http::StatusCode};
use loco_rs::{
    auth::{
        session::{MaybeCurrentUser, Session},
        session_store::sign_out_everywhere,
    },
    controller::middleware::remote_ip::RemoteIP,
    prelude::*,
};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::{
    mailers::auth::AuthMailer,
    models::{
        attempts,
        users::{self, RegisterParams, MIN_PASSWORD_LENGTH},
    },
    settings::Settings,
    views::{
        layout::{encode, flash, page},
        preview,
    },
};

#[derive(Debug, Deserialize)]
struct LoginParams {
    email: String,
    password: String,
    #[serde(default)]
    return_to: String,
}

#[derive(Debug, Deserialize)]
struct LoginQuery {
    #[serde(default)]
    return_to: String,
}

#[derive(Debug, Deserialize)]
struct RegistrationForm {
    #[serde(flatten)]
    user: RegisterParams,
    #[serde(default)]
    return_to: String,
    #[serde(default, rename = "h-captcha-response")]
    captcha: String,
}

#[derive(Debug, Deserialize)]
struct ForgotParams {
    email: String,
}

#[derive(Debug, Deserialize)]
struct ResetParams {
    password: String,
    password_confirmation: String,
}

/// Only paths on this site; anything else could send people to a phishing page.
fn safe_path(path: &str) -> &str {
    let local = path.starts_with('/')
        && !path.starts_with("//")
        && !path.contains('\\')
        && !path.chars().any(char::is_control);
    if local {
        path
    } else {
        "/"
    }
}

fn field_errors(errors: &validator::ValidationErrors) -> Value {
    let messages: BTreeMap<String, String> = errors
        .field_errors()
        .iter()
        .filter_map(|(field, errors)| {
            let message = errors.first()?.message.as_ref()?;
            Some((field.to_string(), message.to_string()))
        })
        .collect();
    json!(messages)
}

#[debug_handler]
async fn login_form(
    ViewEngine(v): ViewEngine<TeraView>,
    MaybeCurrentUser(user): MaybeCurrentUser<users::Model>,
    session: Session,
    Query(query): Query<LoginQuery>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    if user.is_some() {
        return format::redirect(safe_path(&query.return_to));
    }
    let return_to = safe_path(&query.return_to);
    let data = json!({
        "return_to": return_to,
        "return_to_encoded": encode(return_to),
        "preview": preview::of_link(&ctx, return_to).await?,
    });
    page(&v, session, None, "auth/login.html", data)
}

/// Within 15 minutes. A whole school can share an IP address.
const MAX_LOGINS: usize = 10;
const MAX_LOGINS_PER_IP: usize = 100;
/// Within an hour.
const MAX_RESETS: usize = 3;
const MAX_RESETS_PER_IP: usize = 50;

/// Counts first and compares afterwards, so that many requests at once do not
/// get around the limit. Nothing when there were too many.
async fn count_attempt(
    ctx: &AppContext,
    ip: RemoteIP,
    by_email: (attempts::Kind, &str, usize),
    by_ip: (attempts::Kind, usize),
) -> Result<Option<Vec<attempts::Model>>> {
    let (kind, email, max) = by_email;
    let mut keys = vec![(kind, email.to_string(), max)];
    // Without a proxy that names the client there is only the proxy's own address.
    if let RemoteIP::Forwarded(ip) = ip {
        keys.push((by_ip.0, ip.to_string(), by_ip.1));
    }
    let mut added = Vec::new();
    let mut too_many = false;
    for (kind, key, max) in keys {
        added.push(attempts::Model::add(&ctx.db, kind, &key).await?);
        too_many |= attempts::Model::count(&ctx.db, kind, &key).await? > max;
    }
    if !too_many {
        return Ok(Some(added));
    }
    // What was refused must not prolong the wait.
    for attempt in added {
        attempt.delete(&ctx.db).await?;
    }
    Ok(None)
}

/// Nothing when there were too many attempts.
async fn check_login(
    ctx: &AppContext,
    ip: RemoteIP,
    params: &LoginParams,
) -> Result<Option<Result<users::Model, ()>>> {
    let email = users::normalize_email(&params.email);
    let by_email = (attempts::LOGIN, email.as_str(), MAX_LOGINS);
    let by_ip = (attempts::LOGIN_IP, MAX_LOGINS_PER_IP);
    let Some(added) = count_attempt(ctx, ip, by_email, by_ip).await? else {
        return Ok(None);
    };
    let user = users::Model::find_by_email(&ctx.db, &email)
        .await
        .ok()
        .filter(|user| user.verify_password(&params.password));
    if let Some(user) = user {
        for attempt in added {
            attempt.delete(&ctx.db).await?;
        }
        attempts::Model::clear(&ctx.db, attempts::LOGIN, &email).await?;
        let user = user.renew_password_hash(&ctx.db, &params.password).await?;
        return Ok(Some(Ok(user)));
    }
    Ok(Some(Err(())))
}

#[debug_handler]
async fn login(
    ViewEngine(v): ViewEngine<TeraView>,
    session: Session,
    ip: RemoteIP,
    State(ctx): State<AppContext>,
    Form(params): Form<LoginParams>,
) -> Result<Response> {
    let (status, error) = match check_login(&ctx, ip, &params).await? {
        Some(Ok(user)) => {
            let session = session.renew().set_user_id(user.pid.to_string());
            let to = format::redirect(safe_path(&params.return_to))?;
            return Ok((session, to).into_response());
        }
        Some(Err(())) => (
            StatusCode::UNPROCESSABLE_ENTITY,
            "E-Mail-Adresse oder Passwort ist falsch.",
        ),
        None => (
            StatusCode::TOO_MANY_REQUESTS,
            "Das waren zu viele Versuche. Probiere es in 15 Minuten noch einmal oder setze dein Passwort zurück.",
        ),
    };
    let data = json!({
        "email": params.email,
        "return_to": safe_path(&params.return_to),
        "return_to_encoded": encode(safe_path(&params.return_to)),
        "error": error,
    });
    let body = page(&v, session, None, "auth/login.html", data)?;
    Ok((status, body).into_response())
}

#[debug_handler]
async fn logout(session: Session, State(_ctx): State<AppContext>) -> Result<Response> {
    Ok((session.clear(), format::redirect("/")?).into_response())
}

#[debug_handler]
async fn register_form(
    ViewEngine(v): ViewEngine<TeraView>,
    MaybeCurrentUser(user): MaybeCurrentUser<users::Model>,
    session: Session,
    Query(query): Query<LoginQuery>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    if user.is_some() {
        return format::redirect(safe_path(&query.return_to));
    }
    let data = json!({
        "form": {},
        "errors": {},
        "return_to": safe_path(&query.return_to),
        "captcha": Settings::load(&ctx)?.hcaptcha.map(|h| h.site_key),
    });
    page(&v, session, None, "auth/register.html", data)
}

#[debug_handler]
async fn register(
    ViewEngine(v): ViewEngine<TeraView>,
    session: Session,
    State(ctx): State<AppContext>,
    Form(form): Form<RegistrationForm>,
) -> Result<Response> {
    let params = form.user;
    let hcaptcha = Settings::load(&ctx)?.hcaptcha;
    let solved = match &hcaptcha {
        Some(hcaptcha) => hcaptcha.verify(&form.captcha).await?,
        None => true,
    };
    let errors = match validator::Validate::validate(&params) {
        Err(errors) => field_errors(&errors),
        Ok(()) if !solved => {
            json!({ "captcha": "Bitte bestätige, dass du ein Mensch bist." })
        }
        Ok(()) => match users::Model::register(&ctx.db, &params).await {
            Ok(user) => {
                let user = user
                    .into_active_model()
                    .set_email_verification_sent(&ctx.db)
                    .await?;
                AuthMailer::send_welcome(&ctx, &user).await?;
                let session = session.renew().set_user_id(user.pid.to_string());
                let session = flash(
                    session,
                    "success",
                    "Willkommen! Bitte bestätige noch deine E-Mail-Adresse über den Link, den wir dir geschickt haben.",
                )?;
                let to = safe_path(&form.return_to);
                return Ok((session, format::redirect(to)?).into_response());
            }
            Err(ModelError::EntityAlreadyExists) => {
                json!({ "email": "Mit dieser E-Mail-Adresse gibt es bereits ein Konto." })
            }
            Err(err) => return Err(err.into()),
        },
    };
    // Passwords are deliberately not sent back.
    let data = json!({
        "form": {
            "first_name": params.first_name,
            "last_name": params.last_name,
            "email": params.email,
            "role": params.role,
            "school_type": params.school_type,
        },
        "errors": errors,
        "return_to": safe_path(&form.return_to),
        "captcha": hcaptcha.map(|h| h.site_key),
    });
    let body = page(&v, session, None, "auth/register.html", data)?;
    Ok((StatusCode::UNPROCESSABLE_ENTITY, body).into_response())
}

#[debug_handler]
async fn verify(
    session: Session,
    Path(token): Path<String>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let session = match users::Model::find_by_verification_token(&ctx.db, &token).await {
        Ok(user) => {
            user.into_active_model().verified(&ctx.db).await?;
            flash(session, "success", "Deine E-Mail-Adresse ist bestätigt.")?
        }
        Err(ModelError::EntityNotFound) => flash(
            session,
            "danger",
            "Dieser Bestätigungslink ist ungültig oder wurde schon verwendet.",
        )?,
        Err(err) => return Err(err.into()),
    };
    Ok((session, format::redirect("/")?).into_response())
}

#[debug_handler]
async fn forgot_form(
    ViewEngine(v): ViewEngine<TeraView>,
    session: Session,
    State(_ctx): State<AppContext>,
) -> Result<Response> {
    page(&v, session, None, "auth/forgot.html", json!({}))
}

/// Answers the same way whether or not the account exists, also when there
/// were too many requests.
#[debug_handler]
async fn forgot(
    ViewEngine(v): ViewEngine<TeraView>,
    session: Session,
    ip: RemoteIP,
    State(ctx): State<AppContext>,
    Form(params): Form<ForgotParams>,
) -> Result<Response> {
    let email = users::normalize_email(&params.email);
    let by_email = (attempts::RESET, email.as_str(), MAX_RESETS);
    let by_ip = (attempts::RESET_IP, MAX_RESETS_PER_IP);
    if count_attempt(&ctx, ip, by_email, by_ip).await?.is_none() {
        let data = json!({
            "email": params.email,
            "error": "Das waren zu viele Anfragen. Schau bitte auch im Spam-Ordner nach, es gilt der Link aus der neuesten E-Mail. In einer Stunde kannst du wieder einen anfordern.",
        });
        let body = page(&v, session, None, "auth/forgot.html", data)?;
        return Ok((StatusCode::TOO_MANY_REQUESTS, body).into_response());
    }
    match users::Model::find_by_email(&ctx.db, &email).await {
        Ok(user) => {
            let user = user
                .into_active_model()
                .set_forgot_password_sent(&ctx.db)
                .await?;
            AuthMailer::forgot_password(&ctx, &user).await?;
        }
        Err(ModelError::EntityNotFound) => {}
        Err(err) => return Err(err.into()),
    }
    let session = flash(
        session,
        "info",
        "Falls es ein Konto mit dieser E-Mail-Adresse gibt, haben wir dir einen Link zum Zurücksetzen geschickt. Schau bitte auch im Spam-Ordner nach.",
    )?;
    Ok((session, format::redirect("/login")?).into_response())
}

fn expired_reset_link(session: Session) -> Result<Response> {
    let session = flash(
        session,
        "danger",
        "Dieser Link ist ungültig oder abgelaufen. Du kannst hier einen neuen anfordern.",
    )?;
    Ok((session, format::redirect("/forgot")?).into_response())
}

#[debug_handler]
async fn reset_form(
    ViewEngine(v): ViewEngine<TeraView>,
    session: Session,
    Path(token): Path<String>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    match users::Model::find_by_reset_token(&ctx.db, &token).await {
        Ok(_) => page(&v, session, None, "auth/reset.html", json!({})),
        Err(ModelError::EntityNotFound) => expired_reset_link(session),
        Err(err) => Err(err.into()),
    }
}

#[debug_handler]
async fn reset(
    ViewEngine(v): ViewEngine<TeraView>,
    session: Session,
    Path(token): Path<String>,
    State(ctx): State<AppContext>,
    Form(params): Form<ResetParams>,
) -> Result<Response> {
    let user = match users::Model::find_by_reset_token(&ctx.db, &token).await {
        Ok(user) => user,
        Err(ModelError::EntityNotFound) => return expired_reset_link(session),
        Err(err) => return Err(err.into()),
    };
    let error = if params.password.chars().count() < MIN_PASSWORD_LENGTH {
        Some("Das Passwort muss mindestens 8 Zeichen lang sein.")
    } else if params.password != params.password_confirmation {
        Some("Die Passwörter stimmen nicht überein.")
    } else {
        None
    };
    if let Some(error) = error {
        let body = page(
            &v,
            session,
            None,
            "auth/reset.html",
            json!({ "error": error }),
        )?;
        return Ok((StatusCode::UNPROCESSABLE_ENTITY, body).into_response());
    }
    let user = user
        .into_active_model()
        .reset_password(&ctx.db, &params.password)
        .await?;
    attempts::Model::clear(&ctx.db, attempts::LOGIN, &user.email).await?;
    // Whoever knew the old password must not stay signed in.
    sign_out_everywhere(&ctx, &user.pid.to_string()).await?;
    let session = flash(
        session.renew(),
        "success",
        "Dein Passwort ist geändert. Du kannst dich jetzt damit anmelden.",
    )?;
    Ok((session, format::redirect("/login")?).into_response())
}

pub fn routes() -> Routes {
    Routes::new()
        .add("/login", get(login_form))
        .add("/login", post(login))
        .add("/logout", post(logout))
        .add("/register", get(register_form))
        .add("/register", post(register))
        .add("/verify/{token}", get(verify))
        .add("/forgot", get(forgot_form))
        .add("/forgot", post(forgot))
        .add("/reset/{token}", get(reset_form))
        .add("/reset/{token}", post(reset))
}

#[cfg(test)]
mod tests {
    use super::safe_path;

    #[test]
    fn return_to_stays_on_this_site() {
        assert_eq!(safe_path("/exams?page=2"), "/exams?page=2");
        for bad in [
            "",
            "https://evil.at",
            "//evil.at",
            "/\\evil.at",
            "/\t/evil.at",
        ] {
            assert_eq!(safe_path(bad), "/", "{bad:?}");
        }
    }
}
