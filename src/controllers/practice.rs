//! Answering questions: a page per task, a form per question.
use std::cmp::Reverse;

use axum::{
    extract::Query,
    http::{HeaderMap, StatusCode},
};
use loco_rs::{
    auth::session::{CurrentUser, Session},
    prelude::*,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::{
    content::{Item, Question, Renderer, Solution},
    grading::{Given, Submission, Verdict},
    models::{
        answers::{self, Recorded},
        assignments, attempts, exams,
        items::{self, Listed, Scope},
        reports, tasks, topics,
        user_achievements::Achievement,
        users,
    },
    views::layout::{date, flash, page},
};

/// What the student is working through; decides what comes next. In URLs
/// `?set=topic-12`; without it the exam.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Set {
    Exam,
    Topic(i64),
    Assignment(i64),
    Wrong,
    Repeat,
    Random(Option<i64>),
}

impl Set {
    fn parse(text: &str) -> Self {
        let (kind, id) = text.split_once('-').unwrap_or((text, ""));
        match (kind, id.parse().ok()) {
            ("topic", Some(id)) => Self::Topic(id),
            ("assignment", Some(id)) => Self::Assignment(id),
            ("wrong", _) => Self::Wrong,
            ("repeat", _) => Self::Repeat,
            ("random", id) => Self::Random(id),
            _ => Self::Exam,
        }
    }

    fn query(self) -> String {
        match self {
            Self::Exam => String::new(),
            Self::Topic(id) => format!("?set=topic-{id}"),
            Self::Assignment(id) => format!("?set=assignment-{id}"),
            Self::Wrong => "?set=wrong".to_string(),
            Self::Repeat => "?set=repeat".to_string(),
            Self::Random(None) => "?set=random".to_string(),
            Self::Random(Some(id)) => format!("?set=random-{id}"),
        }
    }

    /// Whether this is an assignment that can no longer be done.
    async fn is_over(self, ctx: &AppContext, user: &users::Model) -> Result<bool> {
        let Self::Assignment(id) = self else {
            return Ok(false);
        };
        let assignment = assignments::Model::find_visible(&ctx.db, user, id).await?;
        Ok(assignment.is_over(&ctx.db, user).await?)
    }

    /// The questions of a task that can be answered; the others are context.
    const fn scope(self, exam_id: i64) -> Scope {
        match self {
            Self::Topic(id) | Self::Random(Some(id)) => Scope::Topic(id),
            Self::Assignment(id) => Scope::Assignment(id),
            Self::Repeat => Scope::Repeat,
            _ => Scope::Exam(exam_id),
        }
    }
}

#[derive(Debug, Deserialize)]
struct SetQuery {
    #[serde(default)]
    set: String,
}

#[derive(Debug, Deserialize)]
struct RandomQuery {
    topic: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct ReportParams {
    kind: String,
    #[serde(default)]
    text: String,
}

const MAX_REPORTS_PER_DAY: usize = 30;

/// One question as shown on the page.
#[derive(Serialize)]
struct ItemView {
    key: String,
    question: Question,
    active: bool,
    solved: Option<bool>,
    /// `correct`, `wrong` or `reveal` once answered
    outcome: Option<&'static str>,
    message: Option<String>,
    given: Option<Given>,
    /// Only ever set together with `outcome`
    solution: Option<Solution>,
    achievements: Vec<&'static Achievement>,
}

/// A task with everything needed to show it.
struct Loaded {
    exam: exams::Model,
    task: tasks::Model,
    items: Vec<(items::Model, Item)>,
    /// The questions of `Set::scope`
    listed: Vec<Listed>,
}

impl Loaded {
    async fn new(ctx: &AppContext, user: &users::Model, key: &str, set: Set) -> Result<Self> {
        let task = tasks::Model::find_by_key(&ctx.db, key).await?;
        Self::for_task(ctx, user, task, set).await
    }

    async fn for_task(
        ctx: &AppContext,
        user: &users::Model,
        task: tasks::Model,
        set: Set,
    ) -> Result<Self> {
        if let Set::Assignment(id) = set {
            assignments::Model::find_visible(&ctx.db, user, id).await?;
        }
        let exam = task.exam(&ctx.db).await?;
        let items = task
            .items(&ctx.db)
            .await?
            .into_iter()
            .map(|model| model.content().map(|item| (model, item)))
            .collect::<Result<Vec<_>>>()?;
        let listed = items::Model::list(&ctx.db, user.id, set.scope(exam.id)).await?;
        let loaded = Self {
            exam,
            task,
            items,
            listed,
        };
        if loaded.items.iter().any(|(model, _)| loaded.lists(model)) {
            Ok(loaded)
        } else {
            Err(Error::NotFound)
        }
    }

    fn lists(&self, item: &items::Model) -> bool {
        self.listed.iter().any(|l| l.key == item.key)
    }

    fn renderer(&self) -> Renderer {
        let number = self.task.number.unsigned_abs();
        Renderer::new(&self.exam.school, &self.exam.name, number)
    }

    fn views(&self) -> Vec<ItemView> {
        let render = self.renderer();
        let mut previous = None;
        let mut views = Vec::new();
        for (model, item) in &self.items {
            let listed = self.listed.iter().find(|l| l.key == model.key);
            views.push(ItemView {
                key: model.key.clone(),
                question: item.question(&render, previous),
                active: listed.is_some(),
                solved: listed.and_then(|l| l.solved),
                outcome: None,
                message: None,
                given: None,
                solution: None,
                achievements: vec![],
            });
            previous = Some(item);
        }
        views
    }

    /// Where the student is in the set and where to go next.
    async fn navigation(&self, ctx: &AppContext, user: &users::Model, set: Set) -> Result<Value> {
        let order = |l: &Listed| {
            (
                Reverse(l.date),
                l.school.clone(),
                l.exam_name.clone(),
                l.number,
            )
        };
        let here = (
            Reverse(self.exam.date),
            self.exam.school.clone(),
            self.exam.name.clone(),
            self.task.number,
        );
        let exam_title = exams::title(&self.exam.name);
        let topic = match set {
            Set::Topic(id) | Set::Random(Some(id)) => {
                Some(topics::Model::find_by_id(&ctx.db, id).await?)
            }
            _ => None,
        };
        let (label, up) = match (set, &topic) {
            (Set::Wrong, _) => (
                "Falsch beantwortete Aufgaben".to_string(),
                Some("/answered/wrong".to_string()),
            ),
            (Set::Repeat, _) => (
                "Heute wiederholen".to_string(),
                Some("/answered/repeat".to_string()),
            ),
            (Set::Assignment(id), _) => (
                assignments::Model::find_visible(&ctx.db, user, id)
                    .await?
                    .name,
                Some(format!("/assignments/{id}")),
            ),
            (_, Some(topic)) => (
                format!("{} {}", topic.code, topic.name),
                Some(format!("/topics/{}", topic.id)),
            ),
            (Set::Random(_), None) => ("Zufallsaufgabe".to_string(), None),
            _ => (
                exam_title.clone(),
                Some(format!("/exams/{}/{}", self.exam.school, self.exam.name)),
            ),
        };
        if let Set::Random(topic_id) = set {
            let next = topic_id.map_or_else(String::new, |id| format!("?topic={id}"));
            return Ok(json!({
                "label": label, "up": up, "next": format!("/random{next}"), "random": true,
            }));
        }
        // Answered questions leave this list, so there is no progress to show.
        let shrinking = set == Set::Wrong;
        let current;
        let listed = if shrinking {
            current = items::Model::list(&ctx.db, user.id, Scope::Wrong).await?;
            &current
        } else {
            &self.listed
        };
        let mut all: Vec<_> = listed.iter().map(|l| (order(l), &l.task_key)).collect();
        all.dedup();
        let link = |key: &str| format!("/tasks/{key}{}", set.query());
        let position = all.iter().filter(|(o, _)| *o <= here).count();
        let total = (!shrinking).then_some(all.len());
        Ok(json!({
            "label": label,
            "up": up,
            "previous": all.iter().rfind(|(o, _)| *o < here).map(|(_, key)| link(key)),
            "next": all.iter().find(|(o, _)| *o > here).map(|(_, key)| link(key)),
            "position": position,
            "total": total,
        }))
    }

    async fn page(
        &self,
        ctx: &AppContext,
        v: &TeraView,
        session: Session,
        user: &users::Model,
        set: Set,
        views: Vec<ItemView>,
    ) -> Result<Response> {
        let data = json!({
            "exam": {
                "school": self.exam.school,
                "title": exams::title(&self.exam.name),
                "date": date(self.exam.date),
            },
            "key": self.task.key,
            "number": self.task.number,
            "title": self.task.title,
            "text": self.task.text.as_deref().map(|t| self.renderer().block(t)),
            "whole_task": views.iter().any(|view| !view.active)
                .then(|| format!("/tasks/{}", self.task.key)),
            "items": views,
            "query": set.query(),
            "nav": self.navigation(ctx, user, set).await?,
        });
        page(v, session, Some(user), "practice/show.html", data)
    }
}

#[debug_handler]
async fn show(
    ViewEngine(v): ViewEngine<TeraView>,
    CurrentUser(user): CurrentUser<users::Model>,
    session: Session,
    Path(key): Path<String>,
    Query(query): Query<SetQuery>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let set = Set::parse(&query.set);
    let loaded = match Loaded::new(&ctx, &user, &key, set).await {
        // Yesterday's page
        Err(Error::NotFound) if set == Set::Repeat => {
            return format::redirect(&format!("/tasks/{key}"));
        }
        loaded => loaded?,
    };
    if set.is_over(&ctx, &user).await? {
        // The page of the assignment explains it.
        return format::redirect(&format!(
            "/{}",
            set.query().replace("?set=assignment-", "assignments/")
        ));
    }
    let views = loaded.views();
    loaded.page(&ctx, &v, session, &user, set, views).await
}

/// Grades one question. HTMX gets that question back, a browser without
/// JavaScript the whole page.
#[allow(clippy::too_many_arguments)]
#[debug_handler]
async fn answer(
    ViewEngine(v): ViewEngine<TeraView>,
    CurrentUser(user): CurrentUser<users::Model>,
    session: Session,
    Path(key): Path<String>,
    Query(query): Query<SetQuery>,
    headers: HeaderMap,
    State(ctx): State<AppContext>,
    Form(fields): Form<Vec<(String, String)>>,
) -> Result<Response> {
    let mut set = Set::parse(&query.set);
    let model = items::Model::find_active_by_key(&ctx.db, &key).await?;
    let item = model.content()?;
    let (given, mut verdict) = item.answer.grade(&Submission::new(fields));
    let task = tasks::Entity::find_by_id(model.task_id)
        .one(&ctx.db)
        .await?
        .ok_or(Error::NotFound)?;
    let loaded = match Loaded::for_task(&ctx, &user, task.clone(), set).await {
        // At midnight the set changes, but the answer still counts.
        Err(Error::NotFound) if set == Set::Repeat => {
            set = Set::Exam;
            Loaded::for_task(&ctx, &user, task, set).await?
        }
        loaded => loaded?,
    };
    let mut views = loaded.views();
    let view = views
        .iter_mut()
        .find(|view| view.key == key)
        .filter(|view| view.active)
        .ok_or(Error::NotFound)?;
    if set.is_over(&ctx, &user).await? {
        let text = "Diese Hausübung ist nicht mehr offen, deine Antwort zählt nicht.";
        verdict = Verdict::Incomplete(text.to_string());
    }
    let recorded = match verdict {
        Verdict::Graded(correct) => {
            Some(answers::Model::record(&ctx.db, &user, &model, correct).await?)
        }
        _ => None,
    };
    view.given = Some(given);
    let mut status = StatusCode::OK;
    match verdict {
        Verdict::Incomplete(message) => {
            view.message = Some(message);
            status = StatusCode::UNPROCESSABLE_ENTITY;
        }
        Verdict::Reveal => view.outcome = Some("reveal"),
        Verdict::Graded(true) => view.outcome = Some("correct"),
        Verdict::Graded(false) => view.outcome = Some("wrong"),
    }
    if view.outcome.is_some() {
        view.solution = Some(item.solution(&loaded.renderer()));
    }
    match recorded {
        Some(Recorded::Counted(earned)) => view.achievements = earned,
        Some(Recorded::TooSoon) => {
            view.message = Some(format!(
                "Diese Antwort zählt nicht: Zwischen zwei Versuchen bei derselben Frage müssen {} Minuten liegen.",
                answers::RETRY_MINUTES
            ));
        }
        None => {}
    }

    if headers.contains_key("hx-request") {
        let data = json!({ "item": view, "query": set.query() });
        return format::render().view(&v, "practice/item.html", data);
    }
    let body = loaded.page(&ctx, &v, session, &user, set, views).await?;
    Ok((status, body).into_response())
}

/// A mistake in a question. HTMX gets a short answer in place of the form.
#[debug_handler]
async fn report(
    CurrentUser(user): CurrentUser<users::Model>,
    session: Session,
    Path(key): Path<String>,
    headers: HeaderMap,
    State(ctx): State<AppContext>,
    Form(params): Form<ReportParams>,
) -> Result<Response> {
    let item = items::Model::find_active_by_key(&ctx.db, &key).await?;
    let by = user.id.to_string();
    let today = attempts::Model::count(&ctx.db, attempts::REPORT, &by).await?;
    let (level, text) = if today >= MAX_REPORTS_PER_DAY {
        let text = "Du hast heute schon viele Fehler gemeldet. Probiere es bitte morgen wieder.";
        ("warning", text)
    } else {
        match reports::Model::file(&ctx.db, &user, &item, &params.kind, &params.text).await {
            Ok(_) => {}
            Err(ModelError::Message(problem)) => return bad_request(problem),
            Err(err) => return Err(err.into()),
        }
        attempts::Model::add(&ctx.db, attempts::REPORT, &by).await?;
        (
            "success",
            "Danke für deine Meldung! Wir sehen uns die Frage an.",
        )
    };
    if headers.contains_key("hx-request") {
        let html = format!("<p class=\"alert alert-{level} report\" role=\"status\">{text}</p>");
        return format::html(&html);
    }
    let task = tasks::Entity::find_by_id(item.task_id)
        .one(&ctx.db)
        .await?
        .ok_or(Error::NotFound)?;
    let to = format::redirect(&format!("/tasks/{}", task.key))?;
    Ok((flash(session, level, text)?, to).into_response())
}

#[debug_handler]
async fn random(
    CurrentUser(user): CurrentUser<users::Model>,
    session: Session,
    Query(query): Query<RandomQuery>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let key = items::Model::random_task(&ctx.db, user.id, &user.school_type, query.topic).await?;
    if let Some(key) = key {
        let set = Set::Random(query.topic);
        return format::redirect(&format!("/tasks/{key}{}", set.query()));
    }
    let session = flash(session, "warning", "Keine Aufgabe gefunden.")?;
    Ok((session, format::redirect("/")?).into_response())
}

pub fn routes() -> Routes {
    Routes::new()
        .add("/tasks/{key}", get(show))
        .add("/items/{key}/answer", post(answer))
        .add("/items/{key}/report", post(report))
        .add("/random", get(random))
}

#[cfg(test)]
mod tests {
    use super::Set;

    #[test]
    fn sets_survive_the_url() {
        for set in [
            Set::Exam,
            Set::Topic(12),
            Set::Assignment(7),
            Set::Wrong,
            Set::Repeat,
            Set::Random(None),
            Set::Random(Some(3)),
        ] {
            let query = set.query();
            assert_eq!(Set::parse(query.trim_start_matches("?set=")), set);
        }
        assert_eq!(Set::parse("topic-x"), Set::Exam);
    }
}
