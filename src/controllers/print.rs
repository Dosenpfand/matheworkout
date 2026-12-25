//! Whole exams, topics and assignments on paper, for teachers.
use axum::extract::Query;
use loco_rs::{auth::session::Session, prelude::*};
use serde::Deserialize;
use serde_json::json;

use super::roles::Teacher;
use crate::{
    content::Renderer,
    models::{
        assignments, exams,
        items::{self, Scope},
        tasks, topics,
    },
    views::layout::page,
};

#[derive(Debug, Deserialize)]
struct PrintQuery {
    exam: Option<i64>,
    topic: Option<i64>,
    assignment: Option<i64>,
    #[serde(default)]
    solutions: bool,
}

#[debug_handler]
async fn show(
    ViewEngine(v): ViewEngine<TeraView>,
    Teacher(user): Teacher,
    session: Session,
    Query(query): Query<PrintQuery>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let (scope, heading, link) = if let Some(id) = query.assignment {
        let assignment = assignments::Model::find_owned(&ctx.db, &user, id).await?;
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
        for model in &items {
            let item = model.content()?;
            let active = listed.iter().any(|l| l.id == model.id);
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
    let data = json!({
        "heading": heading,
        "tasks": rows,
        "solutions": query.solutions,
        "link": link,
    });
    page(&v, session, Some(&user), "print/show.html", data)
}

pub fn routes() -> Routes {
    Routes::new().add("/print", get(show))
}
