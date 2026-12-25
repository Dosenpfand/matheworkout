//! The user's own data: change, export, delete.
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
    models::{
        answers, learning_groups,
        user_achievements::{self, ACHIEVEMENTS},
        users::{self, ProfileParams, MIN_PASSWORD_LENGTH},
    },
    views::layout::{flash, page, today},
};

#[derive(Debug, Deserialize)]
struct PasswordParams {
    current: String,
    password: String,
    password_confirmation: String,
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
    let data = json!({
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
        .add("/account/password", post(change_password))
        .add("/account/export", get(export))
        .add("/account/statistics/delete", post(delete_statistics))
        .add("/account/delete", post(delete_account))
}
