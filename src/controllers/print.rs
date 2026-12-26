//! Whole exams, topics and assignments on paper or as a Word file, for teachers.
use axum::{extract::Query, http::header};
use loco_rs::{auth::session::Session, prelude::*};
use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
use serde::Deserialize;
use serde_json::{json, Value};

use super::roles::Teacher;
use crate::{
    content::{Item, Renderer},
    models::{
        assignments, exams,
        items::{self, Scope},
        tasks, topics, users,
    },
    views::layout::page,
    word,
};

#[derive(Debug, Deserialize)]
struct PrintQuery {
    exam: Option<i64>,
    topic: Option<i64>,
    assignment: Option<i64>,
    #[serde(default)]
    solutions: bool,
}

/// Everything the page and the Word file show.
async fn load(ctx: &AppContext, user: &users::Model, query: &PrintQuery) -> Result<Value> {
    let (scope, heading, link) = if let Some(id) = query.assignment {
        let assignment = assignments::Model::find_owned(&ctx.db, user, id).await?;
        (
            Scope::Assignment(id),
            assignment.name,
            format!("assignment={id}"),
        )
    } else if let Some(id) = query.topic {
        let topic = topics::Model::find_by_id(&ctx.db, id).await?;
        (Scope::Topic(id), topic.name, format!("topic={id}"))
    } else {
        let id = query.exam.ok_or(Error::NotFound)?;
        let exam = exams::Entity::find_by_id(id)
            .one(&ctx.db)
            .await?
            .ok_or(Error::NotFound)?;
        (
            Scope::Exam(id),
            exams::title(&exam.name),
            format!("exam={id}"),
        )
    };
    let listed = items::Model::list(&ctx.db, user.id, scope).await?;
    let mut rows = Vec::new();
    for (task, items) in tasks::Model::load_listed(&ctx.db, &listed).await? {
        let Some(first) = listed.iter().find(|l| l.task_key == task.key) else {
            continue;
        };
        let render = Renderer::new(&first.school, &first.exam_name, task.number.unsigned_abs());
        let mut views = Vec::new();
        let mut previous = None;
        let is_listed = |model: &items::Model| listed.iter().any(|l| l.id == model.id);
        let mut contents = Vec::new();
        for model in &items {
            contents.push((is_listed(model), model.content()?));
        }
        // The parts a, b, c of a task do not build on each other, but b2 may on b1.
        let letter = |item: &Item| item.id.as_ref().and_then(|id| id.chars().next());
        let needed: Vec<_> = contents
            .iter()
            .filter(|(active, _)| *active)
            .map(|(_, item)| letter(item))
            .collect();
        contents.retain(|(_, item)| needed.contains(&letter(item)));
        for (active, item) in contents {
            views.push(json!({
                "question": item.question(&render, previous.as_ref()),
                "active": active,
                "solution": (query.solutions && active).then(|| item.solution(&render)),
            }));
            previous = Some(item);
        }
        rows.push(json!({
            "key": task.key,
            "title": task.title,
            "exam": exams::title(&first.exam_name),
            "number": task.number,
            "text": task.text.as_deref().map(|t| render.block(t)),
            "items": views,
        }));
    }
    Ok(json!({
        "heading": heading,
        "tasks": rows,
        "solutions": query.solutions,
        "link": link,
    }))
}

#[debug_handler]
async fn show(
    ViewEngine(v): ViewEngine<TeraView>,
    Teacher(user): Teacher,
    session: Session,
    Query(query): Query<PrintQuery>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let data = load(&ctx, &user, &query).await?;
    page(&v, session, Some(&user), "print/show.html", data)
}

#[debug_handler]
async fn download(
    ViewEngine(v): ViewEngine<TeraView>,
    Teacher(user): Teacher,
    Query(query): Query<PrintQuery>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let data = load(&ctx, &user, &query).await?;
    let file = word::from_html(&v.render("print/word.html", &data)?).await?;
    let mut name = data["heading"].as_str().unwrap_or_default().to_string();
    if query.solutions {
        name.push_str(", Lösungen");
    }
    let name = utf8_percent_encode(&name, NON_ALPHANUMERIC);
    let headers = [
        (header::CONTENT_TYPE, word::CONTENT_TYPE.to_string()),
        (
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"aufgaben.docx\"; filename*=UTF-8''{name}.docx"),
        ),
    ];
    Ok((headers, file).into_response())
}

pub fn routes() -> Routes {
    Routes::new()
        .add("/print", get(show))
        .add("/print.docx", get(download))
}
