//! Assignments: teachers put questions together, their classes practise them.
use axum::http::header;
use chrono::Duration;
use loco_rs::{
    auth::session::{CurrentUser, Session},
    prelude::*,
};
use serde_json::{json, Value};

use super::{browse::task_list, roles::Teacher};
use crate::{
    models::{
        assignments::{self, Params},
        exams,
        items::{self, Listed, Scope},
        learning_groups, users,
    },
    settings::Settings,
    spreadsheet,
    views::layout::{assignment_rows, date, flash, page, today},
};

/// Session key: the assignment that questions were last added to.
const LAST_ASSIGNMENT: &str = "last_assignment";

/// `Haupttermin 2026, 26 a1`
fn question_name(item: &Listed) -> String {
    let part = item.part.as_deref().map(|p| format!(" {p}"));
    let exam = exams::title(&item.exam_name);
    format!("{exam}, {}{}", item.number, part.unwrap_or_default())
}

/// The teacher's assignments for the "add to" menu, the last used one first.
pub(super) async fn choices(
    ctx: &AppContext,
    user: &users::Model,
    session: &Session,
) -> Result<Value> {
    let last: Option<i64> = session.get(LAST_ASSIGNMENT);
    let mut assignments = assignments::Model::owned_by(&ctx.db, user).await?;
    assignments.sort_by_key(|a| Some(a.id) != last);
    let rows: Vec<_> = assignments
        .iter()
        .map(|a| json!({ "id": a.id, "name": a.name, "group": a.group_name }))
        .collect();
    Ok(json!(rows))
}

#[debug_handler]
async fn index(
    ViewEngine(v): ViewEngine<TeraView>,
    CurrentUser(user): CurrentUser<users::Model>,
    session: Session,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let received = assignments::Model::for_student(&ctx.db, &user).await?;
    let own = if user.can_teach() {
        assignments::Model::owned_by(&ctx.db, &user).await?
    } else {
        vec![]
    };
    let data = json!({
        "received": assignment_rows(&received),
        "own": assignment_rows(&own),
    });
    page(&v, session, Some(&user), "assignments/index.html", data)
}

/// What students see; for the teacher a preview.
#[debug_handler]
async fn show(
    ViewEngine(v): ViewEngine<TeraView>,
    CurrentUser(user): CurrentUser<users::Model>,
    session: Session,
    Path(id): Path<i64>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let assignment = match assignments::Model::find_visible(&ctx.db, &user, id).await {
        Ok(assignment) => assignment,
        Err(ModelError::EntityNotFound) => {
            let text =
                "Diese Hausübung kannst du nicht sehen. Bist du der Klasse schon beigetreten?";
            let session = flash(session, "danger", text)?;
            return Ok((session, format::redirect("/assignments")?).into_response());
        }
        Err(err) => return Err(err.into()),
    };
    let listed = items::Model::list(&ctx.db, user.id, Scope::Assignment(id)).await?;
    let data = json!({
        "heading": assignment.name,
        "note": format!("{} bis {}", date(assignment.starts_on), date(assignment.due_on)),
        "tasks": task_list(&listed),
        "query": format!("?set=assignment-{id}"),
        "manage": (assignment.user_id == user.id).then(|| format!("/assignments/{id}/edit")),
        "show_exam": true,
    });
    page(&v, session, Some(&user), "browse/tasks.html", data)
}

async fn form_data(
    ctx: &AppContext,
    user: &users::Model,
    params: &Params,
    problem: Option<&str>,
) -> Result<Value> {
    let groups: Vec<_> = learning_groups::Model::owned_by(&ctx.db, user)
        .await?
        .iter()
        .map(|g| json!({ "id": g.id.to_string(), "name": g.name }))
        .collect();
    Ok(json!({
        "form": {
            "name": params.name,
            "starts_on": params.starts_on,
            "due_on": params.due_on,
            "group": params.group,
        },
        "problem": problem,
        "groups": groups,
    }))
}

#[debug_handler]
async fn new(
    ViewEngine(v): ViewEngine<TeraView>,
    Teacher(user): Teacher,
    session: Session,
    axum::extract::Query(query): axum::extract::Query<std::collections::HashMap<String, String>>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let params = Params {
        name: String::new(),
        starts_on: today(),
        due_on: today() + Duration::days(7),
        group: query.get("group").cloned().unwrap_or_default(),
    };
    let data = form_data(&ctx, &user, &params, None).await?;
    page(&v, session, Some(&user), "assignments/new.html", data)
}

#[debug_handler]
async fn create(
    ViewEngine(v): ViewEngine<TeraView>,
    Teacher(user): Teacher,
    session: Session,
    State(ctx): State<AppContext>,
    Form(params): Form<Params>,
) -> Result<Response> {
    if let Some(problem) = params.problem() {
        let data = form_data(&ctx, &user, &params, Some(problem)).await?;
        return page(&v, session, Some(&user), "assignments/new.html", data);
    }
    let assignment = assignments::Model::create(&ctx.db, &user, &params).await?;
    let session = session.insert(LAST_ASSIGNMENT, &assignment.id)?;
    let to = format!("/assignments/{}/edit", assignment.id);
    Ok((session, format::redirect(&to)?).into_response())
}

/// Questions as columns, students as rows, for the page and the file.
struct Evaluation {
    questions: Vec<Listed>,
    /// Name, and per question nothing (not tried), wrong or right
    students: Vec<(String, Vec<Option<bool>>)>,
}

impl Evaluation {
    async fn load(
        ctx: &AppContext,
        user: &users::Model,
        assignment: &assignments::Model,
    ) -> Result<Self> {
        let scope = Scope::Assignment(assignment.id);
        let questions = items::Model::list(&ctx.db, user.id, scope).await?;
        let mut students = Vec::new();
        if let Some(group_id) = assignment.learning_group_id {
            let group = learning_groups::Model::find_owned(&ctx.db, user, group_id).await?;
            let results: std::collections::HashMap<_, _> = assignment
                .results(&ctx.db)
                .await?
                .iter()
                .map(|r| ((r.user_id, r.item_id), r.solved))
                .collect();
            for member in group.members(&ctx.db).await? {
                let cells = questions
                    .iter()
                    .map(|q| results.get(&(member.id, q.id)).copied())
                    .collect();
                let name = format!("{} {}", member.last_name, member.first_name);
                students.push((name, cells));
            }
        }
        Ok(Self {
            questions,
            students,
        })
    }
}

#[debug_handler]
async fn edit(
    ViewEngine(v): ViewEngine<TeraView>,
    Teacher(user): Teacher,
    session: Session,
    Path(id): Path<i64>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let assignment = assignments::Model::find_owned(&ctx.db, &user, id).await?;
    let evaluation = Evaluation::load(&ctx, &user, &assignment).await?;
    let settings = Settings::load(&ctx)?;
    let params = Params {
        name: assignment.name.clone(),
        starts_on: assignment.starts_on,
        due_on: assignment.due_on,
        group: assignment
            .learning_group_id
            .map_or_else(String::new, |id| id.to_string()),
    };
    let questions: Vec<_> = evaluation
        .questions
        .iter()
        .map(|q| {
            json!({
                "id": q.id,
                "name": question_name(q),
                "title": q.title,
                "url": format!("/tasks/{}#{}", q.task_key, q.key),
                "topic_code": q.topic_code,
                "topic_name": q.topic_name,
            })
        })
        .collect();
    let students: Vec<_> = evaluation
        .students
        .iter()
        .map(|(name, cells)| {
            let solved = cells.iter().filter(|c| **c == Some(true)).count();
            json!({ "name": name, "cells": cells, "solved": solved })
        })
        .collect();
    let mut data = form_data(&ctx, &user, &params, None).await?;
    data["id"] = json!(id);
    data["questions"] = json!(questions);
    data["students"] = json!(students);
    data["student_url"] = json!(settings.url(&format!("/assignments/{id}")));
    data["share_url"] = json!(settings.url(&format!("/share/{}", assignment.share_token)));
    let session = session.insert(LAST_ASSIGNMENT, &id)?;
    page(&v, session, Some(&user), "assignments/edit.html", data)
}

#[debug_handler]
async fn update(
    Teacher(user): Teacher,
    session: Session,
    Path(id): Path<i64>,
    State(ctx): State<AppContext>,
    Form(params): Form<Params>,
) -> Result<Response> {
    let assignment = assignments::Model::find_owned(&ctx.db, &user, id).await?;
    let session = if let Some(problem) = params.problem() {
        flash(session, "danger", problem)?
    } else {
        assignment
            .into_active_model()
            .change(&ctx.db, &user, &params)
            .await?;
        flash(session, "success", "Gespeichert.")?
    };
    let to = format!("/assignments/{id}/edit");
    Ok((session, format::redirect(&to)?).into_response())
}

#[debug_handler]
async fn delete_assignment(
    Teacher(user): Teacher,
    session: Session,
    Path(id): Path<i64>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let assignment = assignments::Model::find_owned(&ctx.db, &user, id).await?;
    let text = format!("Die Hausübung „{}“ ist gelöscht.", assignment.name);
    assignment.delete(&ctx.db).await?;
    let session = flash(session, "success", &text)?;
    Ok((session, format::redirect("/assignments")?).into_response())
}

#[debug_handler]
async fn duplicate(
    Teacher(user): Teacher,
    session: Session,
    Path(id): Path<i64>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let assignment = assignments::Model::find_owned(&ctx.db, &user, id).await?;
    let name: String = assignment.name.chars().take(130).collect();
    let copy = assignment
        .copy(&ctx.db, &user, &format!("{name} (Duplikat)"))
        .await?;
    let session = flash(session, "success", "Das ist das Duplikat.")?;
    let to = format!("/assignments/{}/edit", copy.id);
    Ok((session, format::redirect(&to)?).into_response())
}

/// Adds the ticked questions of a list to the chosen assignment.
#[debug_handler]
async fn add_items(
    Teacher(user): Teacher,
    session: Session,
    State(ctx): State<AppContext>,
    Form(fields): Form<Vec<(String, String)>>,
) -> Result<Response> {
    let numbers = |name: &str| -> Vec<i64> {
        fields
            .iter()
            .filter(|(field, _)| field == name)
            .filter_map(|(_, value)| value.parse().ok())
            .collect()
    };
    let id = *numbers("assignment").first().ok_or(Error::NotFound)?;
    let assignment = assignments::Model::find_owned(&ctx.db, &user, id).await?;
    let added = assignment.add_items(&ctx.db, &numbers("item")).await?;
    let text = match added {
        0 => "Es kam keine neue Frage dazu.".to_string(),
        1 => format!("Eine Frage zu „{}“ hinzugefügt.", assignment.name),
        n => format!("{n} Fragen zu „{}“ hinzugefügt.", assignment.name),
    };
    let session = flash(
        session,
        if added == 0 { "warning" } else { "success" },
        &text,
    )?;
    let to = format!("/assignments/{id}/edit");
    Ok((session, format::redirect(&to)?).into_response())
}

#[debug_handler]
async fn remove_item(
    Teacher(user): Teacher,
    Path((id, item_id)): Path<(i64, i64)>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let assignment = assignments::Model::find_owned(&ctx.db, &user, id).await?;
    assignment.remove_item(&ctx.db, item_id).await?;
    format::redirect(&format!("/assignments/{id}/edit"))
}

#[debug_handler]
async fn export(
    Teacher(user): Teacher,
    Path(id): Path<i64>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let assignment = assignments::Model::find_owned(&ctx.db, &user, id).await?;
    let evaluation = Evaluation::load(&ctx, &user, &assignment).await?;
    let mut header = vec!["Schüler:in".to_string()];
    header.extend(evaluation.questions.iter().map(question_name));
    let mut rows = vec![header];
    for (name, cells) in evaluation.students {
        let mut row = vec![name];
        row.extend(cells.iter().map(|cell| {
            match cell {
                Some(true) => "RICHTIG",
                Some(false) => "FALSCH",
                None => "KEIN VERSUCH",
            }
            .to_string()
        }));
        rows.push(row);
    }
    let headers = [
        (header::CONTENT_TYPE, "text/csv; charset=utf-8".to_string()),
        (
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"auswertung-{id}.csv\""),
        ),
    ];
    Ok((headers, spreadsheet::write(&rows)).into_response())
}

#[debug_handler]
async fn share_form(
    ViewEngine(v): ViewEngine<TeraView>,
    Teacher(user): Teacher,
    session: Session,
    Path(token): Path<String>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let assignment = assignments::Model::find_by_token(&ctx.db, &token).await?;
    if assignment.user_id == user.id {
        let text = "Das ist deine eigene Hausübung. Schick diesen Link an eine Kollegin oder einen Kollegen.";
        let session = flash(session, "info", text)?;
        let to = format!("/assignments/{}/edit", assignment.id);
        return Ok((session, format::redirect(&to)?).into_response());
    }
    let listed = items::Model::list(&ctx.db, user.id, Scope::Assignment(assignment.id)).await?;
    let data = json!({ "name": assignment.name, "count": listed.len() });
    page(&v, session, Some(&user), "assignments/share.html", data)
}

#[debug_handler]
async fn share(
    Teacher(user): Teacher,
    session: Session,
    Path(token): Path<String>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let assignment = assignments::Model::find_by_token(&ctx.db, &token).await?;
    let copy = assignment.copy(&ctx.db, &user, &assignment.name).await?;
    let text = "Die Hausübung gehört jetzt auch dir. Du kannst sie ändern und einer Klasse geben.";
    let session = flash(session, "success", text)?;
    let to = format!("/assignments/{}/edit", copy.id);
    Ok((session, format::redirect(&to)?).into_response())
}

pub fn routes() -> Routes {
    Routes::new()
        .add("/assignments", get(index))
        .add("/assignments", post(create))
        .add("/assignments/new", get(new))
        .add("/assignments/add", post(add_items))
        .add("/assignments/{id}", get(show))
        .add("/assignments/{id}", post(update))
        .add("/assignments/{id}/edit", get(edit))
        .add("/assignments/{id}/delete", post(delete_assignment))
        .add("/assignments/{id}/duplicate", post(duplicate))
        .add("/assignments/{id}/results.csv", get(export))
        .add(
            "/assignments/{id}/items/{item_id}/remove",
            post(remove_item),
        )
        .add("/share/{token}", get(share_form))
        .add("/share/{token}", post(share))
}
