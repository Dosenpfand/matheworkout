//! Matura mode: a whole exam against the clock, evaluated at the end.
use std::collections::{BTreeMap, HashMap};

use axum::{extract::Query, http::StatusCode};
use loco_rs::{
    auth::session::{CurrentUser, Session},
    prelude::*,
};
use serde::Deserialize;
use serde_json::{json, Value};

use super::class_exams;
use crate::{
    content::{Item, Renderer},
    grading::Progress,
    matura::{self, grade_name},
    models::{
        exams,
        simulations::{self, Entry, Judgement},
        tasks, topics,
        user_achievements::Achievement,
        users,
    },
    views::layout::{date, flash, page},
};

pub(super) const STILL_RUNNING: &str =
    "Du hast noch eine Matura offen. Gib sie zuerst ab oder brich sie ab.";

type Tasks = Vec<(tasks::Model, Vec<Entry>)>;

#[derive(Debug, Deserialize)]
struct StartQuery {
    #[serde(default)]
    exam: String,
}

#[derive(Debug, Deserialize)]
struct StartParams {
    exam: String,
    /// A ticked box
    timed: Option<String>,
}

fn redirect(session: Session, to: &str) -> Result<Response> {
    Ok((session, format::redirect(to)?).into_response())
}

/// `3 h 05 min`
fn duration(seconds: i64) -> String {
    let minutes = seconds / 60;
    if minutes < 60 {
        format!("{minutes} min")
    } else {
        format!("{} h {:02} min", minutes / 60, minutes % 60)
    }
}

/// Hands in what ran out of time, also when the student did not come back.
pub(super) async fn close_expired(ctx: &AppContext, user: &users::Model) -> Result<()> {
    for listed in simulations::Model::list(&ctx.db, user.id).await? {
        if listed.finished_at.is_none() {
            let simulation = simulations::Model::find_owned(&ctx.db, user, listed.id).await?;
            if !simulation.is_running() {
                simulation.finish(&ctx.db, user).await?;
            }
        }
    }
    Ok(())
}

#[debug_handler]
async fn index(
    ViewEngine(v): ViewEngine<TeraView>,
    CurrentUser(user): CurrentUser<users::Model>,
    session: Session,
    Query(query): Query<StartQuery>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    close_expired(&ctx, &user).await?;
    let (running, finished): (Vec<_>, Vec<_>) = simulations::Model::list(&ctx.db, user.id)
        .await?
        .into_iter()
        .partition(|s| s.finished_at.is_none());
    let done = |name: &str| {
        finished
            .iter()
            .any(|s| s.exam_name == name && s.school == user.school_type)
    };
    let exams: Vec<_> = exams::Model::with_progress(&ctx.db, &user.school_type, user.id)
        .await?
        .iter()
        .filter(|e| matura::scheme(&e.school, &e.name).is_some())
        .map(|e| {
            json!({
                "name": e.name,
                "title": exams::title(&e.name),
                "chosen": e.name == query.exam,
                "done": done(&e.name),
            })
        })
        .collect();
    let row = |s: &simulations::Listed| {
        json!({
            "id": s.id,
            "exam": format!("{} {}", s.school.to_uppercase(), exams::title(&s.exam_name)),
            "date": date(s.started_on),
            "points": s.points,
            "max": s.max_points,
            "grade": s.grade.and_then(|g| u8::try_from(g).ok()).map(grade_name),
        })
    };
    let minutes = exams
        .first()
        .and_then(|e| matura::scheme(&user.school_type, e["name"].as_str()?))
        .map(|s| s.minutes);
    let data = json!({
        "running": running.first().map(row),
        "finished": finished.iter().map(row).collect::<Vec<_>>(),
        "exams": exams,
        "minutes": minutes,
        "class_exams": class_exams::pending(&ctx, &user).await?,
    });
    page(&v, session, Some(&user), "simulations/index.html", data)
}

#[debug_handler]
async fn start(
    CurrentUser(user): CurrentUser<users::Model>,
    session: Session,
    State(ctx): State<AppContext>,
    Form(params): Form<StartParams>,
) -> Result<Response> {
    close_expired(&ctx, &user).await?;
    let exam = exams::Model::find_by_name(&ctx.db, &user.school_type, &params.exam).await?;
    let timed = params.timed.is_some();
    match simulations::Model::start(&ctx.db, &user, &exam, timed, None).await {
        Ok(simulation) => format::redirect(&format!("/simulations/{}/1", simulation.id)),
        Err(ModelError::EntityAlreadyExists) => {
            redirect(flash(session, "warning", STILL_RUNNING)?, "/simulations")
        }
        Err(err) => Err(err.into()),
    }
}

/// How far a task is; questions on paper cannot tell.
fn progress(entries: &[Entry]) -> Progress {
    let all: Vec<_> = entries
        .iter()
        .map(Entry::progress)
        .filter(|p| *p != Progress::Paper)
        .collect();
    if all.is_empty() {
        Progress::Paper
    } else if all.iter().all(|p| *p == Progress::Done) {
        Progress::Done
    } else if all.iter().all(|p| *p == Progress::Open) {
        Progress::Open
    } else {
        Progress::Partial
    }
}

fn overview(tasks: &Tasks) -> Value {
    tasks
        .iter()
        .map(|(task, entries)| {
            json!({ "number": task.number, "title": task.title, "progress": progress(entries) })
        })
        .collect()
}

/// A task with its questions. Solutions only come along when `solved`.
fn task_json(
    exam: &exams::Model,
    task: &tasks::Model,
    entries: &[Entry],
    shown: impl Fn(&Entry) -> bool,
    solved: bool,
) -> Value {
    let render = Renderer::new(&exam.school, &exam.name, task.number.unsigned_abs());
    let mut previous: Option<&Item> = None;
    let mut items = Vec::new();
    for entry in entries {
        let question = entry.item.question(&render, previous);
        previous = Some(&entry.item);
        items.push(json!({
            "row": entry.row.id,
            "key": entry.model.key,
            "question": question,
            "active": shown(entry),
            "max": entry.item.points,
            "points": entry.points(),
            "given": entry.given(),
            "correct": entry.row.correct,
            "skipped": entry.row.skipped,
            "solution": solved.then(|| entry.item.solution(&render)),
        }));
    }
    json!({
        "number": task.number,
        "title": task.title,
        "text": task.text.as_deref().map(|t| render.block(t)),
        "items": items,
    })
}

/// What is left to do, or the result.
#[debug_handler]
async fn show(
    ViewEngine(v): ViewEngine<TeraView>,
    CurrentUser(user): CurrentUser<users::Model>,
    session: Session,
    Path(id): Path<i64>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let simulation = simulations::Model::find_owned(&ctx.db, &user, id).await?;
    if simulation.finished_at.is_none() && !simulation.is_running() {
        let earned = simulation.finish(&ctx.db, &user).await?;
        let text = "Die Zeit ist um. Alles, was du eingegeben hast, ist abgegeben.";
        let session = flash(session, "info", &with_achievements(text, &earned))?;
        return redirect(session, &format!("/simulations/{id}"));
    }
    let exam = simulation.exam(&ctx.db).await?;
    let tasks = simulation.tasks(&ctx.db).await?;
    let mut data = json!({
        "id": id,
        "of_class": simulation.class_exam_id.is_some(),
        "exam": format!("{} {}", exam.school.to_uppercase(), exams::title(&exam.name)),
    });
    if simulation.is_running() {
        data["tasks"] = overview(&tasks);
        data["seconds"] = json!(simulation.seconds_left());
        data["left"] = json!(simulation.seconds_left().map(duration));
        return page(&v, session, Some(&user), "simulations/overview.html", data);
    }
    let open = |entry: &Entry| entry.row.correct.is_none();
    if tasks.iter().any(|(_, entries)| entries.iter().any(open)) {
        data["tasks"] = tasks
            .iter()
            .filter(|(_, entries)| entries.iter().any(open))
            .map(|(task, entries)| task_json(&exam, task, entries, open, true))
            .collect();
        return page(&v, session, Some(&user), "simulations/judge.html", data);
    }
    let data = result(&ctx, &simulation, &exam, &tasks, data).await?;
    page(&v, session, Some(&user), "simulations/result.html", data)
}

/// Right and wrong questions of one subject area or topic.
#[derive(Default)]
struct Tally {
    solved: usize,
    failed: usize,
}

async fn result(
    ctx: &AppContext,
    simulation: &simulations::Model,
    exam: &exams::Model,
    tasks: &Tasks,
    mut data: Value,
) -> Result<Value> {
    let topics: HashMap<i64, topics::Model> = topics::Entity::find()
        .all(&ctx.db)
        .await?
        .into_iter()
        .map(|t| (t.id, t))
        .collect();
    // Areas in the order of the catalogue
    let mut areas: Vec<(&str, i32, Tally)> = Vec::new();
    let mut by_topic: BTreeMap<i64, Tally> = BTreeMap::new();
    for entry in tasks.iter().flat_map(|(_, entries)| entries) {
        let Some(topic) = topics.get(&entry.model.topic_id) else {
            continue;
        };
        let name = topics::area(&topic.code);
        let at = areas.iter().position(|a| a.0 == name).unwrap_or_else(|| {
            areas.push((name, topic.position, Tally::default()));
            areas.len() - 1
        });
        areas[at].1 = areas[at].1.min(topic.position);
        for tally in [&mut areas[at].2, by_topic.entry(topic.id).or_default()] {
            if entry.row.correct == Some(true) {
                tally.solved += 1;
            } else {
                tally.failed += 1;
            }
        }
    }
    areas.sort_by_key(|a| a.1);
    let mut weak: Vec<_> = by_topic.iter().filter(|(_, t)| t.failed > 0).collect();
    weak.sort_by_key(|(id, t)| (std::cmp::Reverse(t.failed), t.solved, topics[id].position));

    let score = simulation.score(&ctx.db, tasks).await?;
    let scheme = matura::scheme(&exam.school, &exam.name);
    let grade = score.as_ref().and_then(|s| s.grade);
    let mut upper = scheme.map_or(0, |s| s.points + 1);
    let key: Vec<_> = (1..)
        .zip(scheme.map(|s| s.grades).into_iter().flatten().chain([0]))
        .map(|(number, from)| {
            let to = upper - 1;
            upper = from;
            json!({ "name": grade_name(number), "from": from, "to": to, "own": grade == Some(number) })
        })
        .collect();
    let points = simulations::task_points(tasks);
    // Only AHS exams have two parts that are worth telling apart.
    let part = |first: bool| {
        let (points, max) = points
            .iter()
            .filter(|t| (t.number <= 24) == first)
            .filter(|t| Some(t.number) != score.as_ref().and_then(|s| s.dropped))
            .fold((0, 0), |(p, m), t| (p + t.points, m + t.max));
        json!({ "points": points, "max": max })
    };
    let used = simulation
        .finished_at
        .map(|end| (end - simulation.created_at).num_seconds());
    data["parts"] = if exam.school == "ahs" {
        json!([part(true), part(false)])
    } else {
        json!([])
    };
    data["score"] = json!(score);
    data["grade"] = json!(grade.map(grade_name));
    data["key"] = json!(key);
    data["used"] = json!(used.map(duration));
    data["timed"] = json!(simulation.ends_at.is_some());
    let listed = simulations::Model::list(&ctx.db, simulation.user_id).await?;
    let started_on = listed.iter().find(|s| s.id == simulation.id);
    data["date"] = json!(started_on.map(|s| date(s.started_on)));
    data["areas"] = areas
        .iter()
        .map(|(name, _, t)| {
            json!({ "name": name, "solved": t.solved, "failed": t.failed, "total": t.solved + t.failed })
        })
        .collect();
    data["weak_topics"] = weak
        .iter()
        .take(5)
        .map(|(id, t)| {
            let topic = &topics[id];
            json!({
                "name": topic.name,
                "code": topic.code,
                "failed": t.failed,
                "url": format!("/topics/{id}"),
            })
        })
        .collect();
    data["tasks"] = tasks
        .iter()
        .zip(&points)
        .map(|((task, entries), points)| {
            let mut data = task_json(exam, task, entries, |_| true, true);
            data["points"] = json!(points.points);
            data["max"] = json!(points.max);
            data
        })
        .collect();
    Ok(data)
}

#[debug_handler]
async fn task(
    ViewEngine(v): ViewEngine<TeraView>,
    CurrentUser(user): CurrentUser<users::Model>,
    session: Session,
    Path((id, number)): Path<(i64, i32)>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let simulation = simulations::Model::find_owned(&ctx.db, &user, id).await?;
    if !simulation.is_running() {
        return format::redirect(&format!("/simulations/{id}"));
    }
    let exam = simulation.exam(&ctx.db).await?;
    let tasks = simulation.tasks(&ctx.db).await?;
    let at = tasks
        .iter()
        .position(|(task, _)| task.number == number)
        .ok_or(Error::NotFound)?;
    let (task, entries) = &tasks[at];
    let number_at = |i: Option<usize>| i.and_then(|i| tasks.get(i)).map(|(t, _)| t.number);
    let data = json!({
        "id": id,
        "exam": format!("{} {}", exam.school.to_uppercase(), exams::title(&exam.name)),
        "task": task_json(&exam, task, entries, |_| true, false),
        "tasks": overview(&tasks),
        "previous": number_at(at.checked_sub(1)),
        "next": number_at(at.checked_add(1)),
        "seconds": simulation.seconds_left(),
        "left": simulation.seconds_left().map(duration),
    });
    page(&v, session, Some(&user), "simulations/task.html", data)
}

/// Keeps the answers of one page. The names of the fields are `row.name`;
/// `go` says which task comes next, `autosave` that the student stays.
#[debug_handler]
async fn save(
    CurrentUser(user): CurrentUser<users::Model>,
    session: Session,
    Path((id, number)): Path<(i64, i32)>,
    State(ctx): State<AppContext>,
    Form(fields): Form<Vec<(String, String)>>,
) -> Result<Response> {
    let simulation = simulations::Model::find_owned(&ctx.db, &user, id).await?;
    let tasks = simulation.tasks(&ctx.db).await?;
    let (_, entries) = tasks
        .iter()
        .find(|(task, _)| task.number == number)
        .ok_or(Error::NotFound)?;
    // Boxes that are not ticked are not sent, so every question gets an entry.
    let mut answers: BTreeMap<i64, Vec<(String, String)>> = entries
        .iter()
        .filter(|e| !e.is_self_assessed())
        .map(|e| (e.row.id, vec![]))
        .collect();
    let (mut go, mut autosave) = (None, false);
    for (name, value) in fields {
        if name == "go" {
            go = value.parse::<i32>().ok();
        } else if name == "autosave" {
            autosave = true;
        } else if let Some((row, name)) = name.split_once('.') {
            if let Some(answer) = row.parse().ok().and_then(|row| answers.get_mut(&row)) {
                answer.push((name.to_string(), value));
            }
        }
    }
    let overview = format!("/simulations/{id}");
    if !simulation.save(&ctx.db, &answers).await? {
        let text = "Diese Matura ist schon abgegeben. Die letzte Eingabe zählt nicht mehr.";
        return redirect(flash(session, "warning", text)?, &overview);
    }
    if autosave {
        return Ok(StatusCode::NO_CONTENT.into_response());
    }
    match go {
        Some(number) => format::redirect(&format!("{overview}/{number}")),
        None => format::redirect(&overview),
    }
}

fn with_achievements(text: &str, earned: &[&Achievement]) -> String {
    let titles: Vec<_> = earned.iter().map(|a| a.title).collect();
    if titles.is_empty() {
        text.to_string()
    } else {
        format!("{text} Neue Errungenschaften: {}.", titles.join(", "))
    }
}

#[debug_handler]
async fn finish(
    CurrentUser(user): CurrentUser<users::Model>,
    session: Session,
    Path(id): Path<i64>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let simulation = simulations::Model::find_owned(&ctx.db, &user, id).await?;
    let earned = simulation.finish(&ctx.db, &user).await?;
    let text = with_achievements("Abgegeben.", &earned);
    redirect(
        flash(session, "success", &text)?,
        &format!("/simulations/{id}"),
    )
}

#[debug_handler]
async fn judge(
    CurrentUser(user): CurrentUser<users::Model>,
    session: Session,
    Path(id): Path<i64>,
    State(ctx): State<AppContext>,
    Form(fields): Form<HashMap<String, String>>,
) -> Result<Response> {
    let simulation = simulations::Model::find_owned(&ctx.db, &user, id).await?;
    let judgements = fields
        .iter()
        .filter_map(|(row, value)| {
            let judgement = match value.as_str() {
                "right" => Judgement::Right,
                "wrong" => Judgement::Wrong,
                "skipped" => Judgement::Skipped,
                _ => return None,
            };
            Some((row.parse().ok()?, judgement))
        })
        .collect();
    let earned = simulation.judge(&ctx.db, &user, &judgements).await?;
    let session = if earned.is_empty() {
        session
    } else {
        flash(session, "success", with_achievements("", &earned).trim())?
    };
    redirect(session, &format!("/simulations/{id}"))
}

#[debug_handler]
async fn delete(
    CurrentUser(user): CurrentUser<users::Model>,
    session: Session,
    Path(id): Path<i64>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let simulation = simulations::Model::find_owned(&ctx.db, &user, id).await?;
    if simulation.class_exam_id.is_some() {
        let text = "Eine Probematura deiner Klasse kannst du nicht löschen.";
        let to = format!("/simulations/{id}");
        return redirect(flash(session, "warning", text)?, &to);
    }
    simulation.delete(&ctx.db).await?;
    redirect(flash(session, "success", "Gelöscht.")?, "/simulations")
}

pub fn routes() -> Routes {
    Routes::new()
        .add("/simulations", get(index))
        .add("/simulations", post(start))
        .add("/simulations/{id}", get(show))
        .add("/simulations/{id}/finish", post(finish))
        .add("/simulations/{id}/judge", post(judge))
        .add("/simulations/{id}/delete", post(delete))
        .add("/simulations/{id}/{number}", get(task))
        .add("/simulations/{id}/{number}", post(save))
}
