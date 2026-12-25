//! Comparing the transcribed tasks with the exam PDFs. Development only: it
//! shows solutions to anyone and writes `review.yaml` files.
use std::{collections::BTreeMap, path::Path as FilePath};

use axum::http::header;
use loco_rs::{
    auth::session::{MaybeCurrentUser, Session},
    prelude::*,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::{
    content::{self, Exam, Question, Renderer, ReviewStatus, Solution, Suggested},
    models::users,
    views::layout::page,
};

/// Written by `tools/extract/prepare.py`.
const WORK_DIR: &str = ".work";

#[derive(Debug, Deserialize)]
pub struct ReviewParams {
    approved: bool,
    #[serde(default)]
    note: String,
}

#[derive(Serialize)]
struct ReviewItem {
    question: Question,
    solution: Solution,
    topic: String,
    topic_name: String,
    topic_suggested: bool,
    range_suggested: bool,
}

fn overview(exam: &Exam) -> Result<Value> {
    let reviews = exam.reviews()?;
    let tasks: Vec<_> = exam
        .tasks
        .iter()
        .map(|t| {
            json!({
                "number": t.number,
                "title": t.title,
                "status": t.review_status(&reviews),
                "note": reviews.get(&t.number).map(|r| &r.note),
            })
        })
        .collect();
    Ok(json!({
        "school": exam.school,
        "name": exam.name,
        "date": exam.date.format("%d.%m.%Y").to_string(),
        "tasks": tasks,
    }))
}

#[debug_handler]
async fn index(
    ViewEngine(v): ViewEngine<TeraView>,
    MaybeCurrentUser(user): MaybeCurrentUser<users::Model>,
    session: Session,
    State(_ctx): State<AppContext>,
) -> Result<Response> {
    // A malformed exam is among the problems.
    let exams: Vec<_> = content::exam_names()?
        .iter()
        .filter_map(|(school, name)| Exam::load(school, name).ok())
        .map(|exam| overview(&exam))
        .collect::<Result<_>>()?;
    let data = json!({ "exams": exams, "problems": content::check()? });
    page(&v, session, user.as_ref(), "review/index.html", data)
}

#[debug_handler]
async fn show(
    ViewEngine(v): ViewEngine<TeraView>,
    MaybeCurrentUser(user): MaybeCurrentUser<users::Model>,
    session: Session,
    Path((school, name, number)): Path<(String, String, u32)>,
    State(_ctx): State<AppContext>,
) -> Result<Response> {
    let exam = Exam::load(&school, &name)?;
    let task = exam.task(number)?;
    let reviews = exam.reviews()?;
    let topics = content::topics()?;
    let render = Renderer::new(&school, &name, number);

    let mut previous = None;
    let mut items = Vec::new();
    for item in &task.items {
        items.push(ReviewItem {
            question: item.question(&render, previous),
            solution: item.solution(&render),
            topic: item.topic.clone(),
            topic_name: topics[&school]
                .get(&item.topic)
                .cloned()
                .unwrap_or_default(),
            topic_suggested: item.suggested.contains(&Suggested::Topic),
            range_suggested: item.suggested.contains(&Suggested::Range),
        });
        previous = Some(item);
    }

    let pages = FilePath::new(WORK_DIR).join(exam.key()).join("pages.json");
    let pages: BTreeMap<u32, Vec<String>> = std::fs::read_to_string(pages)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();

    let data = json!({
        "exam": overview(&exam)?,
        "number": number,
        "title": task.title,
        "text": task.text.as_deref().map(|t| render.block(t)),
        "items": items,
        "status": task.review_status(&reviews),
        "note": reviews.get(&number).map(|r| &r.note),
        "pages": pages.get(&number),
    });
    page(&v, session, user.as_ref(), "review/show.html", data)
}

#[debug_handler]
async fn update(
    Path((school, name, number)): Path<(String, String, u32)>,
    State(_ctx): State<AppContext>,
    Form(params): Form<ReviewParams>,
) -> Result<Response> {
    let exam = Exam::load(&school, &name)?;
    exam.save_review(number, params.approved, &params.note)?;
    // On to the next task that still needs a look, from here to the end first.
    let reviews = exam.reviews()?;
    let next = exam
        .tasks
        .iter()
        .filter(|t| {
            matches!(
                t.review_status(&reviews),
                ReviewStatus::Open | ReviewStatus::Changed
            )
        })
        .min_by_key(|t| (t.number < number, t.number));
    next.map_or_else(
        || format::redirect("/review"),
        |t| format::redirect(&format!("/review/{school}/{name}/{}", t.number)),
    )
}

/// A page of the PDF.
#[debug_handler]
async fn pdf_page(
    Path((school, name, file)): Path<(String, String, String)>,
    State(_ctx): State<AppContext>,
) -> Result<Response> {
    let exam = Exam::load(&school, &name)?;
    if !file
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "-.".contains(c))
    {
        return not_found();
    }
    let path = FilePath::new(WORK_DIR)
        .join(exam.key())
        .join("pages")
        .join(file);
    let image = std::fs::read(path).map_err(|_| Error::NotFound)?;
    Ok(([(header::CONTENT_TYPE, "image/png")], image).into_response())
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("review")
        .add("/", get(index))
        .add("/{school}/{name}/{number}", get(show))
        .add("/{school}/{name}/{number}", post(update))
        .add("/{school}/{name}/pages/{file}", get(pdf_page))
}
