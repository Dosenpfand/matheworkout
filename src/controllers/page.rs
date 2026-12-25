use loco_rs::{
    auth::session::{MaybeCurrentUser, Session},
    prelude::*,
};
use serde_json::{json, Value};

use super::class_exams;
use crate::{
    models::{
        answers, assignments, exams,
        items::{self, Scope},
        learning_groups, reports, simulations, topics,
        user_achievements::{self, ACHIEVEMENTS},
        users,
        videos::{self, CATEGORIES},
    },
    views::{
        layout::{assignment_rows, page},
        statistics,
    },
};

/// Shown with their description; what the others take stays a surprise.
const ACHIEVEMENTS_SHOWN: [&str; 6] = [
    "beginner",
    "nth-root",
    "night-owl",
    "speed",
    "infinity-rat",
    "board",
];

async fn dashboard(ctx: &AppContext, user: &users::Model) -> Result<Value> {
    let (db, school) = (&ctx.db, user.school_type.as_str());
    let answers::Totals { correct, total } = answers::Model::totals(db, user.id).await?;
    let topics = topics::Model::with_progress(db, school, user.id).await?;
    let exams = exams::Model::with_progress(db, school, user.id).await?;
    let unfinished = exams::Model::unfinished(db, school, user.id).await?;
    let days = answers::Model::by_day(db, user.id).await?;
    let weeks_in_a_row = answers::Model::weeks_in_a_row(db, user.id).await?;
    let recent = answers::Model::recent(db, user.id, school).await?;
    let repeat = items::Model::list(db, user.id, Scope::Repeat).await?;
    let names = user_achievements::Model::names(db, user.id).await?;
    let earned: Vec<_> = ACHIEVEMENTS
        .iter()
        .filter(|a| names.iter().any(|name| name == a.name))
        .collect();
    let memberships = learning_groups::Model::memberships(db, user.id).await?;
    let running = simulations::Model::list(db, user.id)
        .await?
        .into_iter()
        .find(|s| s.finished_at.is_none());
    let current: Vec<_> = assignments::Model::for_student(db, user)
        .await?
        .into_iter()
        .filter(|a| a.current)
        .collect();
    Ok(json!({
        "total": total,
        "correct": correct,
        "percent": if total == 0 { 0 } else { correct * 100 / total },
        "resume": unfinished.map(|u| json!({
            "url": format!("/tasks/{}", u.task_key),
            "exam": exams::title(&u.exam_name),
            "number": u.number,
            "tasks": u.tasks,
        })),
        "running": running.map(|s| json!({ "id": s.id, "exam": exams::title(&s.exam_name) })),
        "reports": if user.is_admin() { reports::Model::count_open(db).await? } else { 0 },
        "class_exams": class_exams::pending(ctx, user).await?,
        "goal": statistics::goal(&days, user.matura_on, user.weekly_goal),
        "matura_on": user.matura_on,
        "today": days.last().map(|d| d.date),
        "calendar": statistics::calendar(&days, weeks_in_a_row),
        "trends": statistics::trends(&recent),
        "areas": statistics::areas(&topics),
        "weak_topics": statistics::weak_topics(&topics),
        "solved": topics.iter().map(|t| t.solved).sum::<i64>(),
        "questions": topics.iter().map(|t| t.total).sum::<i64>(),
        "repeat": {
            "total": repeat.len(),
            "done": repeat.iter().filter(|l| l.solved.is_some()).count(),
            "next": repeat.iter().find(|l| l.solved.is_none())
                .map(|l| format!("/tasks/{}?set=repeat#{}", l.task_key, l.key)),
        },
        "exams": exams.iter().map(|e| json!({
            "url": format!("/exams/{}/{}", e.school, e.name),
            "title": exams::title(&e.name),
            "total": e.total,
            "solved": e.solved,
            "failed": e.failed,
        })).collect::<Vec<_>>(),
        "achievements": earned,
        "assignments": assignment_rows(&current),
        "groups": memberships.iter().map(|g| json!({
            "name": g.name,
            "position": g.position,
            "members": g.members,
        })).collect::<Vec<_>>(),
    }))
}

#[debug_handler]
async fn index(
    ViewEngine(v): ViewEngine<TeraView>,
    MaybeCurrentUser(user): MaybeCurrentUser<users::Model>,
    session: Session,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let Some(user) = user else {
        let counts = items::Model::count_by_school(&ctx.db).await?;
        let count = |school: &str| {
            let found = counts.iter().find(|c| c.school == school);
            json!({
                "questions": found.map_or(0, |c| c.questions),
                "exams": found.map_or(0, |c| c.exams),
            })
        };
        let (shown, more): (Vec<_>, Vec<_>) = ACHIEVEMENTS
            .iter()
            .partition(|a| ACHIEVEMENTS_SHOWN.contains(&a.name));
        let mut data = statistics::example();
        data["ahs"] = count("ahs");
        data["bhs"] = count("bhs");
        data["achievements"] = json!(shown);
        data["more_achievements"] = more.iter().map(|a| a.name).collect();
        return page(&v, session, None, "home/index.html", data);
    };
    let data = dashboard(&ctx, &user).await?;
    page(&v, session, Some(&user), "home/dashboard.html", data)
}

#[debug_handler]
async fn videos_index(
    ViewEngine(v): ViewEngine<TeraView>,
    MaybeCurrentUser(user): MaybeCurrentUser<users::Model>,
    session: Session,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let videos = videos::Model::list(&ctx.db).await?;
    let categories: Vec<_> = CATEGORIES
        .iter()
        .map(|(key, title)| {
            let videos: Vec<_> = videos
                .iter()
                .filter(|video| video.category == *key)
                .map(|video| {
                    json!({
                        "name": video.name,
                        "embed": format!("{}?start={}", video.youtube_id, video.start),
                    })
                })
                .collect();
            json!({ "key": key, "title": title, "videos": videos })
        })
        .collect();
    let data = json!({ "categories": categories });
    page(&v, session, user.as_ref(), "pages/videos.html", data)
}

/// A page without data of its own.
macro_rules! text_page {
    ($name:ident, $template:literal) => {
        #[debug_handler]
        async fn $name(
            ViewEngine(v): ViewEngine<TeraView>,
            MaybeCurrentUser(user): MaybeCurrentUser<users::Model>,
            session: Session,
            State(_ctx): State<AppContext>,
        ) -> Result<Response> {
            page(&v, session, user.as_ref(), $template, json!({}))
        }
    };
}
text_page!(calculators, "pages/calculators.html");
text_page!(support, "pages/support.html");
text_page!(imprint, "pages/imprint.html");
text_page!(data_protection, "pages/data_protection.html");

pub fn routes() -> Routes {
    Routes::new()
        .add("/", get(index))
        .add("/videos", get(videos_index))
        // Paths of the previous site, which others link to
        .add("/taschenrechner", get(calculators))
        .add("/support", get(support))
        .add("/imprint", get(imprint))
        .add("/data_protection", get(data_protection))
}
