//! Exams in Matura mode for a whole class.
use axum::extract::Query;
use loco_rs::{
    auth::session::{CurrentUser, Session},
    prelude::*,
};
use serde::Deserialize;
use serde_json::{json, Value};

use super::roles::Teacher;
use crate::{
    matura::{self, grade_name},
    models::{
        class_exams::{self, Period},
        exams, learning_groups, simulations, users,
    },
    views::layout::{avatar, date, flash, page, today},
};

#[derive(Debug, Deserialize)]
struct NewQuery {
    group: i64,
}

#[derive(Debug, Deserialize)]
struct CreateParams {
    group: i64,
    exam: String,
    starts_on: Date,
    due_on: Date,
    /// A ticked box
    timed: Option<String>,
}

const PERIOD_PROBLEM: &str = "Der letzte Tag kann nicht vor dem ersten liegen.";

fn redirect_with(session: Session, level: &str, text: &str, to: &str) -> Result<Response> {
    Ok((flash(session, level, text)?, format::redirect(to)?).into_response())
}

/// What a student still has to do, for `class_exams/pending.html`.
pub(super) async fn pending(ctx: &AppContext, user: &users::Model) -> Result<Value> {
    let pending = class_exams::Model::pending(&ctx.db, user).await?;
    Ok(pending
        .iter()
        .map(|c| {
            json!({
                "id": c.id,
                "exam": format!("{} {}", c.school.to_uppercase(), exams::title(&c.exam_name)),
                "group": c.group_name,
                "due_on": date(c.due_on),
                "minutes": matura::scheme(&c.school, &c.exam_name)
                    .filter(|_| c.timed)
                    .map(|s| s.minutes),
                "simulation": c.simulation_id,
                "finished": c.finished,
            })
        })
        .collect())
}

#[debug_handler]
async fn new(
    ViewEngine(v): ViewEngine<TeraView>,
    Teacher(user): Teacher,
    session: Session,
    Query(query): Query<NewQuery>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let group = learning_groups::Model::find_owned(&ctx.db, &user, query.group).await?;
    let exams: Vec<_> = exams::Model::with_progress(&ctx.db, &user.school_type, user.id)
        .await?
        .iter()
        .filter(|e| matura::scheme(&e.school, &e.name).is_some())
        .map(|e| json!({ "name": e.name, "title": exams::title(&e.name) }))
        .collect();
    let data = json!({
        "group": { "id": group.id, "name": group.name },
        "exams": exams,
        "today": today(),
        "in_a_week": today() + chrono::Duration::days(7),
    });
    page(&v, session, Some(&user), "class_exams/new.html", data)
}

#[debug_handler]
async fn create(
    Teacher(user): Teacher,
    session: Session,
    State(ctx): State<AppContext>,
    Form(params): Form<CreateParams>,
) -> Result<Response> {
    let group = learning_groups::Model::find_owned(&ctx.db, &user, params.group).await?;
    let exam = exams::Model::find_by_name(&ctx.db, &user.school_type, &params.exam).await?;
    if matura::scheme(&exam.school, &exam.name).is_none() {
        return not_found();
    }
    let period = Period {
        starts_on: params.starts_on,
        due_on: params.due_on,
    };
    if !period.is_valid() {
        let to = format!("/class-exams/new?group={}", group.id);
        return redirect_with(session, "danger", PERIOD_PROBLEM, &to);
    }
    let timed = params.timed.is_some();
    let created = class_exams::Model::create(&ctx.db, &group, &exam, period, timed).await?;
    let text = "Die Probematura ist angelegt. Deine Schüler:innen sehen sie ab dem ersten Tag auf ihrer Startseite.";
    redirect_with(
        session,
        "success",
        text,
        &format!("/class-exams/{}", created.id),
    )
}

#[debug_handler]
async fn show(
    ViewEngine(v): ViewEngine<TeraView>,
    Teacher(user): Teacher,
    session: Session,
    Path(id): Path<i64>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let (class_exam, group) = class_exams::Model::find_owned(&ctx.db, &user, id).await?;
    simulations::Model::finish_expired(&ctx.db, class_exam.id).await?;
    let exam = exams::Entity::find_by_id(class_exam.exam_id)
        .one(&ctx.db)
        .await?
        .ok_or(Error::NotFound)?;
    let results = class_exam.results(&ctx.db).await?;
    let students: Vec<_> = results
        .iter()
        .map(|r| {
            json!({
                "avatar": avatar(r.user_id, &r.first_name, &r.last_name, r.avatar_at),
                "name": format!("{} {}", r.last_name, r.first_name),
                "started": r.started,
                "finished_on": r.finished_on.map(date),
                "points": r.points,
                "max": r.max_points,
                "grade": r.grade.and_then(|g| u8::try_from(g).ok()).map(grade_name),
            })
        })
        .collect();
    let points: Vec<_> = results.iter().filter_map(|r| r.points).collect();
    let count = i32::try_from(points.len()).unwrap_or(i32::MAX);
    let average = (count > 0).then(|| {
        let average = f64::from(points.iter().sum::<i32>()) / f64::from(count);
        format!("{average:.1}").replace('.', ",")
    });
    let grades: Vec<_> = (1..=5u8)
        .map(|grade| {
            let count = results
                .iter()
                .filter(|r| r.grade == Some(i32::from(grade)))
                .count();
            json!({ "name": grade_name(grade), "count": count })
        })
        .collect();
    let topics: Vec<_> = class_exam
        .weak_topics(&ctx.db)
        .await?
        .iter()
        .map(|t| json!({ "id": t.id, "code": t.code, "name": t.name, "failed": t.failed, "total": t.total }))
        .collect();
    let tasks: Vec<_> = class_exam
        .task_results(&ctx.db)
        .await?
        .iter()
        .map(|t| {
            json!({
                "key": t.key,
                "number": t.number,
                "title": t.title,
                "percent": t.points * 100 / t.max.max(1),
            })
        })
        .collect();
    let data = json!({
        "id": id,
        "exam": format!("{} {}", exam.school.to_uppercase(), exams::title(&exam.name)),
        "group": { "id": group.id, "name": group.name },
        "starts_on": class_exam.starts_on,
        "due_on": class_exam.due_on,
        "period": format!("{} bis {}", date(class_exam.starts_on), date(class_exam.due_on)),
        "timed": class_exam.timed,
        "students": students,
        "finished": results.iter().filter(|r| r.finished_on.is_some()).count(),
        "max": results.iter().find_map(|r| r.max_points),
        "average": average,
        "grades": grades,
        "has_grades": results.iter().any(|r| r.grade.is_some()),
        "topics": topics,
        "tasks": tasks,
    });
    page(&v, session, Some(&user), "class_exams/show.html", data)
}

#[debug_handler]
async fn change(
    Teacher(user): Teacher,
    session: Session,
    Path(id): Path<i64>,
    State(ctx): State<AppContext>,
    Form(period): Form<Period>,
) -> Result<Response> {
    let (class_exam, _) = class_exams::Model::find_owned(&ctx.db, &user, id).await?;
    let here = format!("/class-exams/{id}");
    if !period.is_valid() {
        return redirect_with(session, "danger", PERIOD_PROBLEM, &here);
    }
    class_exam
        .into_active_model()
        .change_period(&ctx.db, period)
        .await?;
    redirect_with(session, "success", "Gespeichert.", &here)
}

#[debug_handler]
async fn delete(
    Teacher(user): Teacher,
    session: Session,
    Path(id): Path<i64>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let (class_exam, group) = class_exams::Model::find_owned(&ctx.db, &user, id).await?;
    class_exam.delete(&ctx.db).await?;
    let to = format!("/groups/{}", group.id);
    redirect_with(session, "success", "Die Probematura ist gelöscht.", &to)
}

/// A student begins.
#[debug_handler]
async fn start(
    CurrentUser(user): CurrentUser<users::Model>,
    session: Session,
    Path(id): Path<i64>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    if let Some(own) = simulations::Model::of_class_exam(&ctx.db, &user, id).await? {
        return format::redirect(&format!("/simulations/{}", own.id));
    }
    let class_exam = class_exams::Model::find_open(&ctx.db, &user, id).await?;
    super::simulations::close_expired(&ctx, &user).await?;
    let exam = exams::Entity::find_by_id(class_exam.exam_id)
        .one(&ctx.db)
        .await?
        .ok_or(Error::NotFound)?;
    let (timed, class_exam) = (class_exam.timed, Some(class_exam.id));
    match simulations::Model::start(&ctx.db, &user, &exam, timed, class_exam).await {
        Ok(simulation) => format::redirect(&format!("/simulations/{}/1", simulation.id)),
        Err(ModelError::EntityAlreadyExists) => redirect_with(
            session,
            "warning",
            super::simulations::STILL_RUNNING,
            "/simulations",
        ),
        Err(err) => Err(err.into()),
    }
}

pub fn routes() -> Routes {
    Routes::new()
        .add("/class-exams/new", get(new))
        .add("/class-exams", post(create))
        .add("/class-exams/{id}", get(show))
        .add("/class-exams/{id}", post(change))
        .add("/class-exams/{id}/delete", post(delete))
        .add("/class-exams/{id}/start", post(start))
}
