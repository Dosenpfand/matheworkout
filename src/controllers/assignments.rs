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
        items::{self, Listed, Pick, Scope},
        learning_groups, topics, users,
    },
    settings::Settings,
    spreadsheet,
    views::layout::{assignment_rows, date, encode, flash, page, today},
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
    let contents = assignments::Model::contents(&ctx.db, user).await?;
    let rows: Vec<_> = assignments
        .iter()
        .map(|a| {
            let items: Vec<_> = contents
                .iter()
                .filter(|x| x.assignment_id == a.id)
                .map(|x| x.item_id)
                .collect();
            json!({ "id": a.id, "name": a.name, "group": a.group_name, "items": items })
        })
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
                "Diese Hausübung kannst du nicht sehen. Entweder hat sie noch nicht begonnen, oder du bist der Klasse noch nicht beigetreten.";
            let session = flash(session, "danger", text)?;
            return Ok((session, format::redirect("/assignments")?).into_response());
        }
        Err(err) => return Err(err.into()),
    };
    let listed = items::Model::list(&ctx.db, user.id, Scope::Assignment(id)).await?;
    let over = assignment.is_over(&ctx.db, &user).await?;
    let data = json!({
        "heading": assignment.name,
        "over": over.then(|| date(assignment.due_on)),
        "note": format!("{} bis {}", date(assignment.starts_on), date(assignment.due_on)),
        "tasks": task_list(&listed),
        "query": if over { String::new() } else { format!("?set=assignment-{id}") },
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

const DEFAULT_COUNT: i64 = 10;
const MAX_COUNT: i64 = 50;

/// The form for an automatic assignment. Topics repeat, so it is read by hand.
struct AutoParams {
    params: Params,
    pick: Pick,
}

impl AutoParams {
    fn new(user: &users::Model) -> Self {
        Self {
            params: Params {
                name: String::new(),
                starts_on: today(),
                due_on: today() + Duration::days(7),
                group: String::new(),
            },
            pick: Pick {
                school: user.school_type.clone(),
                graded_only: true,
                count: DEFAULT_COUNT,
                ..Default::default()
            },
        }
    }

    fn parse(user: &users::Model, fields: Vec<(String, String)>) -> Self {
        let mut auto = Self::new(user);
        auto.pick.graded_only = false;
        for (field, value) in fields {
            match field.as_str() {
                "name" => auto.params.name = value,
                "starts_on" => auto.params.starts_on = value.parse().unwrap_or_default(),
                "due_on" => auto.params.due_on = value.parse().unwrap_or_default(),
                "group" => auto.params.group = value,
                "school" => auto.pick.school = value,
                "topic" => auto.pick.topics.extend(value.parse::<i64>().ok()),
                "count" => auto.pick.count = value.parse().unwrap_or_default(),
                "graded_only" => auto.pick.graded_only = true,
                "weak_first" => auto.pick.weak_first = true,
                _ => {}
            }
        }
        auto
    }

    fn problem(&self) -> Option<&'static str> {
        if !(1..=MAX_COUNT).contains(&self.pick.count) {
            return Some("Möglich sind 1 bis 50 Fragen.");
        }
        if self.pick.weak_first && self.params.group.is_empty() {
            return Some("Wähle eine Klasse, damit die Fragen zu ihren Schwächen passen.");
        }
        self.params.problem()
    }

    async fn page(
        &self,
        ctx: &AppContext,
        v: &TeraView,
        user: &users::Model,
        session: Session,
        problem: Option<&str>,
    ) -> Result<Response> {
        let topics = topics::Model::with_progress(&ctx.db, &self.pick.school, user.id).await?;
        let mut areas: Vec<(&str, Vec<Value>)> = Vec::new();
        for topic in &topics {
            let name = topics::area(&topic.code);
            let at = areas.iter().position(|a| a.0 == name).unwrap_or_else(|| {
                areas.push((name, vec![]));
                areas.len() - 1
            });
            areas[at].1.push(json!({
                "id": topic.id,
                "code": topic.code,
                "name": topic.name,
                "total": topic.total,
                "chosen": self.pick.topics.contains(&topic.id),
            }));
        }
        let mut data = form_data(ctx, user, &self.params, problem).await?;
        data["areas"] = areas
            .iter()
            .map(|(name, topics)| {
                let open = topics.iter().any(|t| t["chosen"] == true);
                json!({ "name": name, "topics": topics, "open": open })
            })
            .collect();
        data["school"] = json!(self.pick.school);
        data["count"] = json!(self.pick.count);
        data["max_count"] = json!(MAX_COUNT);
        data["graded_only"] = json!(self.pick.graded_only);
        data["weak_first"] = json!(self.pick.weak_first);
        page(v, session, Some(user), "assignments/auto.html", data)
    }
}

#[debug_handler]
async fn auto_form(
    ViewEngine(v): ViewEngine<TeraView>,
    Teacher(user): Teacher,
    session: Session,
    axum::extract::Query(query): axum::extract::Query<std::collections::HashMap<String, String>>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let mut auto = AutoParams::new(&user);
    if let Some(school) = query.get("school") {
        auto.pick.school.clone_from(school);
    }
    if let Some(group) = query.get("group") {
        auto.params.group.clone_from(group);
    }
    auto.page(&ctx, &v, &user, session, None).await
}

#[debug_handler]
async fn auto_create(
    ViewEngine(v): ViewEngine<TeraView>,
    Teacher(user): Teacher,
    session: Session,
    State(ctx): State<AppContext>,
    Form(fields): Form<Vec<(String, String)>>,
) -> Result<Response> {
    let mut auto = AutoParams::parse(&user, fields);
    if let Some(problem) = auto.problem() {
        return auto.page(&ctx, &v, &user, session, Some(problem)).await;
    }
    auto.pick.group_id = auto.params.group_id(&ctx.db, &user).await?;
    let picked = items::Model::pick(&ctx.db, &auto.pick).await?;
    if picked.is_empty() {
        let problem = "Dazu gibt es keine Fragen, die diese Klasse noch nicht hatte.";
        return auto.page(&ctx, &v, &user, session, Some(problem)).await;
    }
    let assignment = assignments::Model::create(&ctx.db, &user, &auto.params).await?;
    assignment.add_items(&ctx.db, &picked).await?;
    let session = session.insert(LAST_ASSIGNMENT, &assignment.id)?;
    let found = i64::try_from(picked.len()).unwrap_or(i64::MAX);
    let session = if found < auto.pick.count {
        let text = format!(
            "Es gab nur {found} passende Fragen, die in dieser Klasse noch nicht dran waren."
        );
        flash(session, "warning", &text)?
    } else {
        let text = "Fertig. Fragen, die nicht passen, kannst du unten austauschen oder entfernen.";
        flash(session, "success", text)?
    };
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
    let share_url = settings.url(&format!("/share/{}", assignment.share_token));
    data["share_mail"] = json!(format!(
        "mailto:?subject={}&body={}",
        encode(&format!("Hausübung „{}“", assignment.name)),
        encode(&format!(
            "Hier ist meine Hausübung „{}“ auf matheworkout.at zum Kopieren:\n{share_url}",
            assignment.name
        )),
    ));
    data["share_url"] = json!(share_url);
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
async fn renew_link(
    Teacher(user): Teacher,
    session: Session,
    Path(id): Path<i64>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let assignment = assignments::Model::find_owned(&ctx.db, &user, id).await?;
    assignment.into_active_model().renew_link(&ctx.db).await?;
    let text = "Der Link für Kolleg:innen ist neu. Der alte funktioniert nicht mehr.";
    let session = flash(session, "success", text)?;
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
    let mut chosen = numbers("item");
    chosen.sort_unstable();
    chosen.dedup();
    let added = assignment.add_items(&ctx.db, &chosen).await?;
    let known = chosen.len() - usize::try_from(added).unwrap_or(chosen.len());
    let text = match added {
        0 if chosen.is_empty() => "Du hast keine Frage angehakt.".to_string(),
        0 => format!("Das ist schon alles in „{}“ enthalten.", assignment.name),
        1 => format!("Eine Frage zu „{}“ hinzugefügt.", assignment.name),
        n => format!("{n} Fragen zu „{}“ hinzugefügt.", assignment.name),
    };
    let text = match known {
        _ if added == 0 => text,
        0 => text,
        1 => format!("{text} Eine war schon enthalten."),
        n => format!("{text} {n} waren schon enthalten."),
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
async fn swap_item(
    Teacher(user): Teacher,
    session: Session,
    Path((id, item_id)): Path<(i64, i64)>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let assignment = assignments::Model::find_owned(&ctx.db, &user, id).await?;
    let session = if assignment.swap_item(&ctx.db, item_id).await? {
        session
    } else {
        let text = "Zu diesem Thema gibt es keine weitere Frage.";
        flash(session, "warning", text)?
    };
    let to = format!("/assignments/{id}/edit#fragen");
    Ok((session, format::redirect(&to)?).into_response())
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
        let text = "Das ist deine eigene Hausübung. Schick diesen Link an deine Kolleg:innen.";
        let session = flash(session, "info", text)?;
        let to = format!("/assignments/{}/edit", assignment.id);
        return Ok((session, format::redirect(&to)?).into_response());
    }
    let listed = items::Model::list(&ctx.db, user.id, Scope::Assignment(assignment.id)).await?;
    let questions: Vec<_> = listed
        .iter()
        .map(|q| {
            json!({
                "title": q.title,
                "name": question_name(q),
                "url": format!("/tasks/{}#{}", q.task_key, q.key),
                "topic_name": q.topic_name,
            })
        })
        .collect();
    let data = json!({ "name": assignment.name, "questions": questions });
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
        .add("/assignments/auto", get(auto_form))
        .add("/assignments/auto", post(auto_create))
        .add("/assignments/add", post(add_items))
        .add("/assignments/{id}", get(show))
        .add("/assignments/{id}", post(update))
        .add("/assignments/{id}/edit", get(edit))
        .add("/assignments/{id}/delete", post(delete_assignment))
        .add("/assignments/{id}/duplicate", post(duplicate))
        .add("/assignments/{id}/renew-link", post(renew_link))
        .add("/assignments/{id}/results.csv", get(export))
        .add(
            "/assignments/{id}/items/{item_id}/remove",
            post(remove_item),
        )
        .add("/assignments/{id}/items/{item_id}/swap", post(swap_item))
        .add("/share/{token}", get(share_form))
        .add("/share/{token}", post(share))
}
