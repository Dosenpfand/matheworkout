//! Lists of questions, with the student's progress, and the achievements.
use std::collections::HashSet;

use loco_rs::{
    auth::session::{CurrentUser, Session},
    prelude::*,
};
use serde_json::{json, Value};

use super::assignments;
use crate::{
    matura,
    models::{
        exams,
        items::{self, Listed, Scope},
        topics,
        user_achievements::{self, ACHIEVEMENTS},
        users,
    },
    views::layout::{date, page},
};

/// Questions grouped by task, as `practice/list.html` shows them.
pub(super) fn task_list(listed: &[Listed]) -> Value {
    let tasks: Vec<_> = listed
        .chunk_by(|a, b| a.task_key == b.task_key)
        .map(|items| {
            let task = &items[0];
            json!({
                "key": task.task_key,
                "number": task.number,
                "title": task.title,
                "exam": exams::title(&task.exam_name),
                "items": items.iter().map(|item| json!({
                    "id": item.id,
                    "key": item.key,
                    "part": item.part,
                    "topic_code": item.topic_code,
                    "topic_name": item.topic_name,
                    "solved": item.solved,
                })).collect::<Vec<_>>(),
            })
        })
        .collect();
    json!(tasks)
}

/// Teachers can add questions of a list to an assignment.
async fn assignment_choices(
    ctx: &AppContext,
    user: &users::Model,
    session: &Session,
) -> Result<Option<Value>> {
    if user.can_teach() {
        Ok(Some(assignments::choices(ctx, user, session).await?))
    } else {
        Ok(None)
    }
}

#[debug_handler]
async fn exam_index(
    ViewEngine(v): ViewEngine<TeraView>,
    CurrentUser(user): CurrentUser<users::Model>,
    session: Session,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let exams = exams::Model::with_progress(&ctx.db, &user.school_type, user.id).await?;
    let rows: Vec<_> = exams
        .iter()
        .map(|exam| {
            json!({
                "url": format!("/exams/{}/{}", exam.school, exam.name),
                "title": exams::title(&exam.name),
                "note": date(exam.date),
                "total": exam.total,
                "solved": exam.solved,
                "failed": exam.failed,
            })
        })
        .collect();
    let data = json!({ "heading": "Maturaprüfungen", "rows": rows });
    page(&v, session, Some(&user), "browse/progress.html", data)
}

#[debug_handler]
async fn topic_index(
    ViewEngine(v): ViewEngine<TeraView>,
    CurrentUser(user): CurrentUser<users::Model>,
    session: Session,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let mut topics = topics::Model::with_progress(&ctx.db, &user.school_type, user.id).await?;
    // Part B of the BHS catalogue goes to the areas of part A.
    let mut areas: Vec<&str> = topics.iter().map(|t| topics::area(&t.code)).collect();
    let mut seen = HashSet::new();
    areas.retain(|area| seen.insert(*area));
    topics.sort_by_key(|t| areas.iter().position(|a| *a == topics::area(&t.code)));
    let rows: Vec<_> = topics
        .iter()
        .map(|topic| {
            json!({
                "url": format!("/topics/{}", topic.id),
                "title": topic.name,
                "note": topic.code,
                "area": topics::area(&topic.code),
                "total": topic.total,
                "solved": topic.solved,
                "failed": topic.failed,
            })
        })
        .collect();
    let data = json!({ "heading": "Themen", "rows": rows });
    page(&v, session, Some(&user), "browse/progress.html", data)
}

#[debug_handler]
async fn exam(
    ViewEngine(v): ViewEngine<TeraView>,
    CurrentUser(user): CurrentUser<users::Model>,
    session: Session,
    Path((school, name)): Path<(String, String)>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let exam = exams::Model::find_by_name(&ctx.db, &school, &name).await?;
    let listed = items::Model::list(&ctx.db, user.id, Scope::Exam(exam.id)).await?;
    let data = json!({
        "heading": exams::title(&exam.name),
        "note": format!("{} · {}", exam.school.to_uppercase(), date(exam.date)),
        "tasks": task_list(&listed),
        "query": "",
        "show_topic": true,
        "simulation": (exam.school == user.school_type
            && matura::scheme(&exam.school, &exam.name).is_some())
        .then(|| format!("/simulations?exam={}", exam.name)),
        "print": user.can_teach().then(|| format!("/print?exam={}", exam.id)),
        "assignments": assignment_choices(&ctx, &user, &session).await?,
    });
    page(&v, session, Some(&user), "browse/tasks.html", data)
}

#[debug_handler]
async fn topic(
    ViewEngine(v): ViewEngine<TeraView>,
    CurrentUser(user): CurrentUser<users::Model>,
    session: Session,
    Path(id): Path<i64>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let topic = topics::Model::find_by_id(&ctx.db, id).await?;
    let listed = items::Model::list(&ctx.db, user.id, Scope::Topic(id)).await?;
    let data = json!({
        "heading": topic.name,
        "note": format!("{} · {}", topic.school.to_uppercase(), topic.code),
        "tasks": task_list(&listed),
        "query": format!("?set=topic-{id}"),
        "random": format!("/random?topic={id}"),
        "show_exam": true,
        "print": user.can_teach().then(|| format!("/print?topic={id}")),
        "assignments": assignment_choices(&ctx, &user, &session).await?,
    });
    page(&v, session, Some(&user), "browse/tasks.html", data)
}

#[debug_handler]
async fn answered(
    ViewEngine(v): ViewEngine<TeraView>,
    CurrentUser(user): CurrentUser<users::Model>,
    session: Session,
    Path(result): Path<String>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let (scope, heading, query) = match result.as_str() {
        "wrong" => (Scope::Wrong, "Falsch beantwortete Aufgaben", "?set=wrong"),
        "correct" => (Scope::Correct, "Richtig beantwortete Aufgaben", ""),
        "repeat" => (Scope::Repeat, "Heute wiederholen", "?set=repeat"),
        _ => return not_found(),
    };
    let listed = items::Model::list(&ctx.db, user.id, scope).await?;
    let data = json!({
        "heading": heading,
        "note": matches!(scope, Scope::Repeat).then_some(
            "Bis zu 10 Fragen am Tag. Falsch beantwortete kommen nach 2 Tagen wieder, danach in immer größeren Abständen: nach 7, 30 und 90 Tagen."
        ),
        "tasks": task_list(&listed),
        "query": query,
        "show_exam": true,
        "show_topic": true,
    });
    page(&v, session, Some(&user), "browse/tasks.html", data)
}

#[debug_handler]
async fn achievements(
    ViewEngine(v): ViewEngine<TeraView>,
    CurrentUser(user): CurrentUser<users::Model>,
    session: Session,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let names = user_achievements::Model::names(&ctx.db, user.id).await?;
    let data = json!({ "achievements": ACHIEVEMENTS, "earned": names });
    page(&v, session, Some(&user), "browse/achievements.html", data)
}

pub fn routes() -> Routes {
    Routes::new()
        .add("/exams", get(exam_index))
        .add("/exams/{school}/{name}", get(exam))
        .add("/topics", get(topic_index))
        .add("/topics/{id}", get(topic))
        .add("/answered/{result}", get(answered))
        .add("/achievements", get(achievements))
}
