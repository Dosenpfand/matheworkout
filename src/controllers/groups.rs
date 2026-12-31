//! Classes: teachers manage them, students join them by link.
use axum::extract::Multipart;
use loco_rs::{
    auth::session::{CurrentUser, Session},
    prelude::*,
};
use sea_orm::TransactionTrait;
use serde::Deserialize;
use serde_json::json;

use super::roles::Teacher;
use crate::{
    mailers::auth::AuthMailer,
    models::{
        assignments, attempts, class_exams, exams,
        learning_groups::{self, Listed},
        users::{self, ImportRow},
    },
    settings::Settings,
    spreadsheet,
    views::layout::{assignment_rows, avatar, date, flash, page},
};

const MAX_IMPORTS_PER_DAY: usize = 50;
const MAX_NAME_LENGTH: usize = 150;

#[derive(Debug, Deserialize)]
struct NameParams {
    name: String,
}

/// Where to go back to: the class, or the import page without one.
#[derive(Debug, Deserialize)]
struct DeleteStudentParams {
    group: Option<i64>,
}

impl NameParams {
    fn is_valid(&self) -> bool {
        (1..=MAX_NAME_LENGTH).contains(&self.name.trim().chars().count())
    }
}

const NAME_PROBLEM: &str = "Bitte gib einen Namen mit höchstens 150 Zeichen an.";

fn redirect_with(session: Session, level: &str, text: &str, to: &str) -> Result<Response> {
    Ok((flash(session, level, text)?, format::redirect(to)?).into_response())
}

#[debug_handler]
async fn index(
    ViewEngine(v): ViewEngine<TeraView>,
    Teacher(user): Teacher,
    session: Session,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let groups = learning_groups::Model::list(&ctx.db, Some(&user)).await?;
    let groups: Vec<_> = groups
        .iter()
        .map(
            |Listed {
                 id, name, members, ..
             }| json!({ "id": id, "name": name, "members": members }),
        )
        .collect();
    page(
        &v,
        session,
        Some(&user),
        "groups/index.html",
        json!({ "groups": groups }),
    )
}

#[debug_handler]
async fn create(
    Teacher(user): Teacher,
    session: Session,
    State(ctx): State<AppContext>,
    Form(params): Form<NameParams>,
) -> Result<Response> {
    if !params.is_valid() {
        return redirect_with(session, "danger", NAME_PROBLEM, "/groups");
    }
    let group = learning_groups::Model::create(&ctx.db, &user, &params.name).await?;
    format::redirect(&format!("/groups/{}", group.id))
}

#[debug_handler]
async fn show(
    ViewEngine(v): ViewEngine<TeraView>,
    Teacher(user): Teacher,
    session: Session,
    Path(id): Path<i64>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let group = learning_groups::Model::find_owned(&ctx.db, &user, id).await?;
    let members: Vec<_> = group
        .members(&ctx.db)
        .await?
        .iter()
        .map(|m| {
            json!({
                "id": m.id,
                "avatar": avatar(m.id, &m.first_name, &m.last_name, m.avatar_at),
                "name": format!("{} {}", m.last_name, m.first_name),
                "email": m.email,
                "unused": m.unused,
                "correct": m.correct,
            })
        })
        .collect();
    let class_exams: Vec<_> = class_exams::Model::list(&ctx.db, &group)
        .await?
        .iter()
        .map(|c| {
            json!({
                "id": c.id,
                "exam": exams::title(&c.exam_name),
                "starts_on": date(c.starts_on),
                "due_on": date(c.due_on),
                "current": c.current,
                "finished": c.finished,
            })
        })
        .collect();
    let assignments: Vec<_> = assignments::Model::owned_by(&ctx.db, &user)
        .await?
        .into_iter()
        .filter(|a| a.group_id == Some(group.id))
        .collect();
    let data = json!({
        "group": { "id": group.id, "name": group.name },
        "join_url": Settings::load(&ctx)?.url(&format!("/join/{}", group.join_token)),
        "members": members,
        "assignments": assignment_rows(&assignments),
        "class_exams": class_exams,
    });
    page(&v, session, Some(&user), "groups/show.html", data)
}

#[debug_handler]
async fn rename(
    Teacher(user): Teacher,
    session: Session,
    Path(id): Path<i64>,
    State(ctx): State<AppContext>,
    Form(params): Form<NameParams>,
) -> Result<Response> {
    let group = learning_groups::Model::find_owned(&ctx.db, &user, id).await?;
    let here = format!("/groups/{id}");
    if !params.is_valid() {
        return redirect_with(session, "danger", NAME_PROBLEM, &here);
    }
    group
        .into_active_model()
        .rename(&ctx.db, &params.name)
        .await?;
    format::redirect(&here)
}

#[debug_handler]
async fn renew_link(
    Teacher(user): Teacher,
    session: Session,
    Path(id): Path<i64>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let group = learning_groups::Model::find_owned(&ctx.db, &user, id).await?;
    group.into_active_model().renew_link(&ctx.db).await?;
    let text = "Das ist der neue Beitrittslink. Der alte funktioniert nicht mehr.";
    redirect_with(session, "success", text, &format!("/groups/{id}"))
}

#[debug_handler]
async fn delete_group(
    Teacher(user): Teacher,
    session: Session,
    Path(id): Path<i64>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let group = learning_groups::Model::find_owned(&ctx.db, &user, id).await?;
    let text = format!("Die Klasse „{}“ ist gelöscht.", group.name);
    group.delete(&ctx.db).await?;
    redirect_with(session, "success", &text, "/groups")
}

#[debug_handler]
async fn remove_member(
    Teacher(user): Teacher,
    Path((id, member_id)): Path<(i64, i64)>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let group = learning_groups::Model::find_owned(&ctx.db, &user, id).await?;
    group.remove_member(&ctx.db, member_id).await?;
    format::redirect(&format!("/groups/{id}"))
}

// ---------------------------------------------------------------------------
// Joining

const UNKNOWN_LINK: &str =
    "Diesen Beitrittslink gibt es nicht. Bitte frag nach dem aktuellen Link.";

#[debug_handler]
async fn join_form(
    ViewEngine(v): ViewEngine<TeraView>,
    CurrentUser(user): CurrentUser<users::Model>,
    session: Session,
    Path(token): Path<String>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let group = match learning_groups::Model::find_by_token(&ctx.db, &token).await {
        Ok(group) => group,
        Err(ModelError::EntityNotFound) => {
            return redirect_with(session, "danger", UNKNOWN_LINK, "/")
        }
        Err(err) => return Err(err.into()),
    };
    if group.user_id == user.id {
        let text = "Das ist deine eigene Klasse. Schick diesen Link an deine Schüler:innen.";
        return redirect_with(session, "info", text, &format!("/groups/{}", group.id));
    }
    let owner = users::Entity::find_by_id(group.user_id)
        .one(&ctx.db)
        .await?
        .ok_or(Error::NotFound)?;
    let data = json!({
        "group": group.name,
        "owner": format!("{} {}", owner.first_name, owner.last_name),
    });
    page(&v, session, Some(&user), "groups/join.html", data)
}

#[debug_handler]
async fn join(
    CurrentUser(user): CurrentUser<users::Model>,
    session: Session,
    Path(token): Path<String>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let group = learning_groups::Model::find_by_token(&ctx.db, &token).await?;
    if group.user_id == user.id {
        return format::redirect(&format!("/groups/{}", group.id));
    }
    let text = if group.add_member(&ctx.db, user.id).await? {
        format!("Du bist jetzt in der Klasse „{}“.", group.name)
    } else {
        format!("Du bist schon in der Klasse „{}“.", group.name)
    };
    redirect_with(session, "success", &text, "/")
}

#[debug_handler]
async fn leave(
    CurrentUser(user): CurrentUser<users::Model>,
    session: Session,
    Path(id): Path<i64>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let group = learning_groups::Entity::find_by_id(id)
        .one(&ctx.db)
        .await?
        .ok_or(Error::NotFound)?;
    group.remove_member(&ctx.db, user.id).await?;
    redirect_with(
        session,
        "success",
        "Du hast die Klasse verlassen.",
        "/account",
    )
}

// ---------------------------------------------------------------------------
// Importing students

async fn unused_imports(ctx: &AppContext, teacher: &users::Model) -> Result<serde_json::Value> {
    let students = teacher.never_signed_in(&ctx.db).await?;
    Ok(students
        .iter()
        .map(|s| {
            json!({
                "id": s.id,
                "name": format!("{} {}", s.last_name, s.first_name),
                "email": s.email,
            })
        })
        .collect())
}

/// Only imported students who never signed in; everyone else deletes their
/// account themselves.
#[debug_handler]
async fn delete_student(
    Teacher(user): Teacher,
    session: Session,
    Path(id): Path<i64>,
    State(ctx): State<AppContext>,
    Form(params): Form<DeleteStudentParams>,
) -> Result<Response> {
    let (level, text) = match user.delete_unused_import(&ctx.db, id).await {
        Ok(()) => ("success", "Das Konto ist gelöscht."),
        Err(ModelError::EntityNotFound) => (
            "danger",
            "Dieses Konto kannst du nicht löschen. Vielleicht hat sich die Person inzwischen angemeldet.",
        ),
        Err(err) => return Err(err.into()),
    };
    let to = params.group.map_or_else(
        || "/groups/import".to_string(),
        |group| format!("/groups/{group}"),
    );
    redirect_with(session, level, text, &to)
}

#[debug_handler]
async fn import_form(
    ViewEngine(v): ViewEngine<TeraView>,
    Teacher(user): Teacher,
    session: Session,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let data = json!({
        "limit": MAX_IMPORTS_PER_DAY,
        "unused": unused_imports(&ctx, &user).await?,
    });
    page(&v, session, Some(&user), "groups/import.html", data)
}

/// Creates the account, puts it into the class and sends the activation mail.
async fn import_student(
    ctx: &AppContext,
    teacher: &users::Model,
    row: &ImportRow,
) -> Result<(), String> {
    if let Err(errors) = validator::Validate::validate(row) {
        let messages: Vec<_> = errors
            .field_errors()
            .values()
            .flat_map(|list| list.iter().filter_map(|e| e.message.as_deref()))
            .map(ToString::to_string)
            .collect();
        return Err(messages.join(", "));
    }
    let create = async {
        let txn = ctx.db.begin().await?;
        let student = users::Model::import(&txn, teacher, row).await?;
        let group = learning_groups::Model::find_or_create(&txn, teacher, &row.group).await?;
        group.add_member(&txn, student.id).await?;
        txn.commit().await?;
        ModelResult::Ok(student)
    };
    let student = create.await.map_err(|err| match err {
        ModelError::EntityAlreadyExists => {
            "hat schon ein Konto. Schick der Person stattdessen den Beitrittslink der Klasse."
                .to_string()
        }
        err => {
            tracing::error!(error = %err, "student import failed");
            "konnte nicht angelegt werden".to_string()
        }
    })?;
    AuthMailer::send_activation(ctx, &student, teacher)
        .await
        .map_err(|err| {
            tracing::error!(error = %err, "activation mail failed");
            "ist angelegt, aber die E-Mail konnte nicht verschickt werden. Über „Passwort vergessen“ kommt ein neuer Link.".to_string()
        })
}

#[debug_handler]
async fn import(
    ViewEngine(v): ViewEngine<TeraView>,
    Teacher(user): Teacher,
    session: Session,
    State(ctx): State<AppContext>,
    mut form: Multipart,
) -> Result<Response> {
    let mut file = Vec::new();
    while let Some(field) = form.next_field().await.or_err("upload")? {
        if field.name() == Some("file") {
            file = field.bytes().await.or_err("upload")?.to_vec();
        }
    }
    let fail = |text: &str| redirect_with(session.clone(), "danger", text, "/groups/import");
    if user.email_verified_at.is_none() {
        return fail("Bitte bestätige zuerst deine eigene E-Mail-Adresse. Einen neuen Link bekommst du unter „Mein Konto“.");
    }
    let rows = match spreadsheet::read_students(&file) {
        Ok(rows) => rows,
        Err(problem) => return fail(&problem),
    };
    if rows.is_empty() {
        return fail("In der Datei stehen keine Schüler:innen.");
    }
    // They survive deleting the student, so that the limit on mails holds.
    let reserved =
        attempts::Model::reserve_imports(&ctx.db, &user, rows.len(), MAX_IMPORTS_PER_DAY).await?;
    let reserved = match reserved {
        Ok(reserved) => reserved,
        Err(today) => {
            return fail(&format!(
                "Innerhalb von 24 Stunden sind {MAX_IMPORTS_PER_DAY} Schüler:innen möglich. Bisher waren es {today}, in der Datei stehen {}.",
                rows.len()
            ))
        }
    };
    let mut imported = 0;
    let mut problems = Vec::new();
    for (row, attempt) in rows.iter().zip(reserved) {
        match import_student(&ctx, &user, row).await {
            Ok(()) => imported += 1,
            Err(problem) => {
                attempt.delete(&ctx.db).await?;
                problems.push(json!({
                    "name": format!("{} {}", row.first_name, row.last_name),
                    "email": row.email,
                    "problem": problem,
                }));
            }
        }
    }
    let data = json!({
        "limit": MAX_IMPORTS_PER_DAY,
        "done": true,
        "imported": imported,
        "problems": problems,
        "unused": unused_imports(&ctx, &user).await?,
    });
    page(&v, session, Some(&user), "groups/import.html", data)
}

pub fn routes() -> Routes {
    Routes::new()
        .add("/groups", get(index))
        .add("/groups", post(create))
        .add("/groups/import", get(import_form))
        .add("/groups/import", post(import))
        .add("/students/{id}/delete", post(delete_student))
        .add("/groups/{id}", get(show))
        .add("/groups/{id}", post(rename))
        .add("/groups/{id}/delete", post(delete_group))
        .add("/groups/{id}/renew-link", post(renew_link))
        .add("/groups/{id}/leave", post(leave))
        .add(
            "/groups/{id}/members/{member_id}/remove",
            post(remove_member),
        )
        .add("/join/{token}", get(join_form))
        .add("/join/{token}", post(join))
}
