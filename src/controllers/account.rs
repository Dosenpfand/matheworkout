//! The user's own data: change, export, delete.
use std::collections::BTreeMap;

use axum::http::header;
use loco_rs::{
    auth::{
        session::{CurrentUser, Session},
        session_store::sign_out_everywhere,
    },
    prelude::*,
};
use serde::Deserialize;
use serde_json::json;

use crate::{
    avatar::Look,
    mailers::auth::AuthMailer,
    models::{
        answers, attempts, avatars, duels, learning_groups, reports, simulations,
        user_achievements::{self, ACHIEVEMENTS},
        users::{self, ProfileParams, MIN_PASSWORD_LENGTH},
    },
    views::layout::{flash, page, season, today},
};

#[derive(Debug, Deserialize)]
struct PasswordParams {
    current: String,
    password: String,
    password_confirmation: String,
}

#[derive(Debug, Deserialize)]
struct EmailParams {
    email: String,
    current: String,
}

#[derive(Debug, Deserialize)]
struct DeleteParams {
    current: String,
}

/// Empty fields remove the date or the goal.
#[derive(Debug, Deserialize)]
struct GoalParams {
    matura_on: String,
    weekly_goal: String,
}

const MAX_WEEKLY_GOAL: i32 = 500;
const MAX_VERIFICATIONS_PER_DAY: usize = 5;
const TOO_MANY_VERIFICATIONS: &str =
    "Das waren zu viele E-Mails. Schau bitte auch im Spam-Ordner nach oder probiere es morgen wieder.";
const ALREADY_VERIFIED: &str = "Deine E-Mail-Adresse ist schon bestätigt.";

fn back(session: Session, level: &str, text: &str) -> Result<Response> {
    let session = flash(session, level, text)?;
    Ok((session, format::redirect("/account")?).into_response())
}

#[debug_handler]
async fn show(
    ViewEngine(v): ViewEngine<TeraView>,
    CurrentUser(user): CurrentUser<users::Model>,
    session: Session,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let groups: Vec<_> = learning_groups::Model::memberships(&ctx.db, user.id)
        .await?
        .iter()
        .map(|g| json!({ "id": g.id, "name": g.name }))
        .collect();
    let data = json!({ "groups": groups });
    page(&v, session, Some(&user), "account/show.html", data)
}

#[debug_handler]
async fn update(
    CurrentUser(user): CurrentUser<users::Model>,
    session: Session,
    State(ctx): State<AppContext>,
    Form(params): Form<ProfileParams>,
) -> Result<Response> {
    if validator::Validate::validate(&params).is_err() {
        return back(session, "danger", "Bitte gib Vor- und Nachnamen an.");
    }
    user.into_active_model()
        .change_profile(&ctx.db, &params)
        .await?;
    back(session, "success", "Gespeichert.")
}

/// The form for this is on the start page.
#[debug_handler]
async fn set_goal(
    CurrentUser(user): CurrentUser<users::Model>,
    session: Session,
    State(ctx): State<AppContext>,
    Form(params): Form<GoalParams>,
) -> Result<Response> {
    let matura_on = match params.matura_on.trim() {
        "" => Ok(None),
        text => text.parse::<Date>().map(Some),
    };
    let weekly_goal = match params.weekly_goal.trim() {
        "" => Ok(None),
        text => text.parse::<i32>().map(Some),
    };
    let (level, text) = match (matura_on, weekly_goal) {
        (Ok(Some(date)), _) if date < today() => ("danger", "Dieses Datum ist schon vorbei."),
        (Ok(date), Ok(goal)) if goal.is_none_or(|g| (1..=MAX_WEEKLY_GOAL).contains(&g)) => {
            let user = user.into_active_model();
            user.set_goal(&ctx.db, date, goal).await?;
            ("success", "Gespeichert.")
        }
        (Ok(_), _) => (
            "danger",
            "Das Wochenziel muss zwischen 1 und 500 Fragen liegen.",
        ),
        _ => ("danger", "Bitte gib ein gültiges Datum an."),
    };
    let session = flash(session, level, text)?;
    Ok((session, format::redirect("/")?).into_response())
}

/// Counts a mail to confirm the address; false when there were too many. Counts
/// first and compares afterwards, so that many requests at once do not get around it.
async fn count_verification(ctx: &AppContext, user: &users::Model) -> Result<bool> {
    let by = user.id.to_string();
    let attempt = attempts::Model::add(&ctx.db, attempts::VERIFY, &by).await?;
    if attempts::Model::count(&ctx.db, attempts::VERIFY, &by).await? <= MAX_VERIFICATIONS_PER_DAY {
        return Ok(true);
    }
    // What was refused must not prolong the wait.
    attempt.delete(&ctx.db).await?;
    Ok(false)
}

fn verification_sent(session: Session, user: &users::Model) -> Result<Response> {
    let text = format!(
        "Wir haben einen Bestätigungslink an {} geschickt. Schau bitte auch im Spam-Ordner nach.",
        user.email
    );
    back(session, "success", &text)
}

#[debug_handler]
async fn resend_verification(
    CurrentUser(user): CurrentUser<users::Model>,
    session: Session,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    if user.email_verified_at.is_some() {
        return back(session, "info", ALREADY_VERIFIED);
    }
    if !count_verification(&ctx, &user).await? {
        return back(session, "danger", TOO_MANY_VERIFICATIONS);
    }
    let user = user
        .into_active_model()
        .set_email_verification_sent(&ctx.db)
        .await?;
    AuthMailer::send_welcome(&ctx, &user).await?;
    verification_sent(session, &user)
}

/// For a typo at the registration: only until the address is confirmed.
#[debug_handler]
async fn change_email(
    CurrentUser(user): CurrentUser<users::Model>,
    session: Session,
    State(ctx): State<AppContext>,
    Form(params): Form<EmailParams>,
) -> Result<Response> {
    if user.email_verified_at.is_some() {
        return back(session, "info", ALREADY_VERIFIED);
    }
    if !user.verify_password(&params.current) {
        return back(session, "danger", "Dein Passwort ist falsch.");
    }
    if !validator::ValidateEmail::validate_email(&params.email.trim()) {
        return back(
            session,
            "danger",
            "Bitte gib eine gültige E-Mail-Adresse an.",
        );
    }
    if !count_verification(&ctx, &user).await? {
        return back(session, "danger", TOO_MANY_VERIFICATIONS);
    }
    let changed = user
        .into_active_model()
        .change_email(&ctx.db, &params.email)
        .await;
    let user = match changed {
        Ok(user) => user,
        Err(ModelError::EntityAlreadyExists) => {
            let text = "Mit dieser E-Mail-Adresse gibt es bereits ein Konto.";
            return back(session, "danger", text);
        }
        Err(err) => return Err(err.into()),
    };
    AuthMailer::send_welcome(&ctx, &user).await?;
    verification_sent(session, &user)
}

#[debug_handler]
async fn change_password(
    CurrentUser(user): CurrentUser<users::Model>,
    session: Session,
    State(ctx): State<AppContext>,
    Form(params): Form<PasswordParams>,
) -> Result<Response> {
    if !user.verify_password(&params.current) {
        return back(session, "danger", "Dein bisheriges Passwort ist falsch.");
    }
    if params.password.chars().count() < MIN_PASSWORD_LENGTH {
        let text = "Das neue Passwort muss mindestens 8 Zeichen lang sein.";
        return back(session, "danger", text);
    }
    if params.password != params.password_confirmation {
        return back(session, "danger", "Die Passwörter stimmen nicht überein.");
    }
    let user = user
        .into_active_model()
        .set_password(&ctx.db, &params.password)
        .await?;
    // Other devices have to sign in again, this one stays.
    let pid = user.pid.to_string();
    sign_out_everywhere(&ctx, &pid).await?;
    let session = session.renew().set_user_id(pid);
    back(session, "success", "Dein Passwort ist geändert.")
}

/// The editor. Every change asks for it again with the choices so far.
#[debug_handler]
async fn edit_avatar(
    ViewEngine(v): ViewEngine<TeraView>,
    CurrentUser(user): CurrentUser<users::Model>,
    session: Session,
    State(ctx): State<AppContext>,
    Query(chosen): Query<BTreeMap<String, String>>,
) -> Result<Response> {
    let saved = avatars::Model::look_of(&ctx.db, &user).await?;
    let season = season(today());
    let look = if chosen.is_empty() {
        saved.clone()
    } else {
        Look::pick(&chosen, season, &saved)
    };
    let data = json!({ "picture": look.svg(), "parts": look.options(season, &saved) });
    page(&v, session, Some(&user), "account/avatar.html", data)
}

#[debug_handler]
async fn save_avatar(
    CurrentUser(user): CurrentUser<users::Model>,
    session: Session,
    State(ctx): State<AppContext>,
    Form(chosen): Form<BTreeMap<String, String>>,
) -> Result<Response> {
    let saved = avatars::Model::look_of(&ctx.db, &user).await?;
    let look = Look::pick(&chosen, season(today()), &saved);
    avatars::Model::store(&ctx.db, user, &look).await?;
    back(session, "success", "Dein Profilbild ist gespeichert.")
}

#[debug_handler]
async fn delete_avatar(
    CurrentUser(user): CurrentUser<users::Model>,
    session: Session,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    avatars::Model::remove(&ctx.db, user).await?;
    back(session, "success", "Dein Profilbild ist gelöscht.")
}

#[debug_handler]
async fn show_avatar(
    CurrentUser(user): CurrentUser<users::Model>,
    Path(id): Path<i64>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let avatar = avatars::Model::find_visible(&ctx.db, &user, id)
        .await?
        .ok_or(Error::NotFound)?;
    let headers = [
        (header::CONTENT_TYPE, "image/svg+xml"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::CACHE_CONTROL, "private, max-age=604800"),
    ];
    Ok((headers, avatar.look().svg()).into_response())
}

/// Everything stored about the user, as a file.
#[debug_handler]
async fn export(
    CurrentUser(user): CurrentUser<users::Model>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let member_of = learning_groups::Model::memberships(&ctx.db, user.id).await?;
    let own = learning_groups::Model::owned_by(&ctx.db, &user).await?;
    let names = user_achievements::Model::names(&ctx.db, user.id).await?;
    let answers: Vec<_> = answers::Model::export(&ctx.db, user.id)
        .await?
        .iter()
        .map(|a| json!({ "question": a.key, "correct": a.correct, "answered_at": a.created_at }))
        .collect();
    let reports: Vec<_> = reports::Model::export(&ctx.db, user.id)
        .await?
        .iter()
        .map(|r| {
            json!({ "question": r.key, "kind": r.kind, "text": r.text, "reported_at": r.created_at })
        })
        .collect();
    let mut simulations = Vec::new();
    for listed in simulations::Model::list(&ctx.db, user.id).await? {
        let simulation = simulations::Model::find_owned(&ctx.db, &user, listed.id).await?;
        let given: Vec<_> = simulation
            .tasks(&ctx.db)
            .await?
            .into_iter()
            .flat_map(|(_, entries)| entries)
            .map(|e| json!({ "question": e.model.key, "given": e.row.given, "correct": e.row.correct }))
            .collect();
        simulations.push(json!({
            "exam": format!("{}-{}", listed.school, listed.exam_name),
            "started_at": listed.created_at,
            "finished_at": listed.finished_at,
            "points": listed.points,
            "grade": listed.grade,
            "answers": given,
        }));
    }
    let mut own_duels = Vec::new();
    for listed in duels::Model::list(&ctx.db, user.id).await? {
        own_duels.push(json!({
            "created_at": listed.created_at,
            "started_at": listed.started_at,
            "finished_at": listed.finished_at,
            "points": listed.points,
            "opponent_points": listed.opponent_points,
            "answers": duels::Model::answers_of(&ctx.db, listed.id, user.id).await?.iter()
                .map(|a| json!({ "question": a.key, "given": a.given, "correct": a.correct, "points": a.points }))
                .collect::<Vec<_>>(),
        }));
    }
    let avatar = avatars::Model::find_visible(&ctx.db, &user, user.id)
        .await?
        .map(|a| a.look);
    let data = json!({
        "avatar": avatar,
        "first_name": user.first_name,
        "last_name": user.last_name,
        "email": user.email,
        "role": user.role,
        "school_type": user.school_type,
        "matura_on": user.matura_on,
        "weekly_goal": user.weekly_goal,
        "registered_at": user.created_at,
        "email_verified_at": user.email_verified_at,
        "classes": member_of.iter().map(|g| &g.name).collect::<Vec<_>>(),
        "own_classes": own.iter().map(|g| &g.name).collect::<Vec<_>>(),
        "achievements": ACHIEVEMENTS.iter()
            .filter(|a| names.iter().any(|name| name == a.name))
            .collect::<Vec<_>>(),
        "answers": answers,
        "earlier_answers": user.earlier_answers,
        "earlier_correct": user.earlier_correct,
        "simulations": simulations,
        "duels": own_duels,
        "reports": reports,
    });
    let headers = [
        (header::CONTENT_TYPE, "application/json"),
        (
            header::CONTENT_DISPOSITION,
            "attachment; filename=\"matheworkout.json\"",
        ),
    ];
    Ok((headers, serde_json::to_string_pretty(&data)?).into_response())
}

#[debug_handler]
async fn delete_statistics(
    CurrentUser(user): CurrentUser<users::Model>,
    session: Session,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    user.delete_statistics(&ctx.db).await?;
    back(session, "success", "Deine Statistik ist gelöscht.")
}

#[debug_handler]
async fn delete_account(
    CurrentUser(user): CurrentUser<users::Model>,
    session: Session,
    State(ctx): State<AppContext>,
    Form(params): Form<DeleteParams>,
) -> Result<Response> {
    if !user.verify_password(&params.current) {
        let text = "Das Passwort ist falsch. Dein Konto besteht weiter.";
        return back(session, "danger", text);
    }
    let pid = user.pid.to_string();
    user.delete(&ctx.db).await?;
    sign_out_everywhere(&ctx, &pid).await?;
    let session = flash(
        session.clear(),
        "success",
        "Dein Konto und alle deine Daten sind gelöscht.",
    )?;
    Ok((session, format::redirect("/")?).into_response())
}

pub fn routes() -> Routes {
    Routes::new()
        .add("/account", get(show))
        .add("/account", post(update))
        .add("/account/goal", post(set_goal))
        .add("/account/avatar", get(edit_avatar))
        .add("/account/avatar", post(save_avatar))
        .add("/account/avatar/delete", post(delete_avatar))
        .add("/avatars/{id}", get(show_avatar))
        .add("/account/email", post(change_email))
        .add("/account/email/resend", post(resend_verification))
        .add("/account/password", post(change_password))
        .add("/account/export", get(export))
        .add("/account/statistics/delete", post(delete_statistics))
        .add("/account/delete", post(delete_account))
}
