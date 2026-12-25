use loco_rs::{
    auth::session::{MaybeCurrentUser, Session},
    prelude::*,
};
use serde_json::{json, Value};

use crate::{
    models::{
        answers, assignments, items, learning_groups, topics,
        user_achievements::{self, ACHIEVEMENTS},
        users,
        videos::{self, CATEGORIES},
    },
    views::layout::{assignment_rows, page},
};

const WEAK_TOPICS_SHOWN: usize = 5;

/// Examples for visitors; what the others take stays a surprise.
const ACHIEVEMENTS_SHOWN: [&str; 6] = [
    "beginner",
    "nth-root",
    "night-owl",
    "speed",
    "infinity-rat",
    "board",
];

/// Rows for `home/bars.html`, scaled to the longest bar.
fn bars(rows: Vec<(Value, i64, i64)>) -> Value {
    let longest = rows.iter().map(|(_, c, w)| c + w).max().unwrap_or(1).max(1);
    let rows: Vec<_> = rows
        .into_iter()
        .map(|(mut row, correct, wrong)| {
            row["correct"] = json!(correct);
            row["wrong"] = json!(wrong);
            row["correct_width"] = json!(correct * 100 / longest);
            row["wrong_width"] = json!(wrong * 100 / longest);
            row
        })
        .collect();
    json!(rows)
}

/// Rows for `home/areas.html`: solved, wrong and open questions per subject area.
fn areas(topics: &[topics::Progress]) -> Value {
    let mut areas: Vec<(&str, i64, i64, i64)> = Vec::new();
    for topic in topics {
        let name = topics::area(&topic.code);
        let at = areas.iter().position(|a| a.0 == name).unwrap_or_else(|| {
            areas.push((name, 0, 0, 0));
            areas.len() - 1
        });
        areas[at].1 += topic.solved;
        areas[at].2 += topic.failed;
        areas[at].3 += topic.total;
    }
    let rows: Vec<_> = areas
        .into_iter()
        .map(|(name, solved, failed, total)| area_row(name, solved, failed, total))
        .collect();
    json!(rows)
}

fn area_row(name: &str, solved: i64, failed: i64, total: i64) -> Value {
    json!({ "name": name, "solved": solved, "failed": failed, "total": total })
}

/// The topics with the most questions that were tried but never solved.
fn weak_topics(mut topics: Vec<topics::Progress>) -> Value {
    topics.retain(|t| t.failed > 0);
    topics.sort_by_key(|t| std::cmp::Reverse(t.failed));
    let rows: Vec<_> = topics
        .iter()
        .take(WEAK_TOPICS_SHOWN)
        .map(|t| {
            json!({
                "name": t.name,
                "code": t.code,
                "failed": t.failed,
                "url": format!("/random?topic={}", t.id),
            })
        })
        .collect();
    json!(rows)
}

async fn dashboard(ctx: &AppContext, user: &users::Model) -> Result<Value> {
    let answers::Totals { correct, total } = answers::Model::totals(&ctx.db, user.id).await?;
    let topics = topics::Model::with_progress(&ctx.db, &user.school_type, user.id).await?;
    let weeks = answers::Model::by_week(&ctx.db, user.id).await?;
    let names = user_achievements::Model::names(&ctx.db, user.id).await?;
    let earned: Vec<_> = ACHIEVEMENTS
        .iter()
        .filter(|a| names.iter().any(|name| name == a.name))
        .collect();
    let memberships = learning_groups::Model::memberships(&ctx.db, user.id).await?;
    let current: Vec<_> = assignments::Model::for_student(&ctx.db, user)
        .await?
        .into_iter()
        .filter(|a| a.current)
        .collect();
    let week_rows = weeks
        .into_iter()
        .map(|w| {
            let label = w.start.format("%d.%m.").to_string();
            (json!({ "label": label }), w.correct, w.wrong)
        })
        .collect();
    Ok(json!({
        "total": total,
        "correct": correct,
        "percent": if total == 0 { 0 } else { correct * 100 / total },
        "weeks": bars(week_rows),
        "areas": areas(&topics),
        "solved": topics.iter().map(|t| t.solved).sum::<i64>(),
        "questions": topics.iter().map(|t| t.total).sum::<i64>(),
        "weak_topics": weak_topics(topics),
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
        let examples: Vec<_> = ACHIEVEMENTS
            .iter()
            .filter(|a| ACHIEVEMENTS_SHOWN.contains(&a.name))
            .collect();
        let data = json!({
            "ahs": count("ahs"),
            "bhs": count("bhs"),
            "areas": [
                area_row("Algebra und Geometrie", 41, 9, 84),
                area_row("Funktionale Abhängigkeiten", 58, 12, 110),
                area_row("Analysis", 22, 17, 78),
                area_row("Wahrscheinlichkeit und Statistik", 35, 6, 72),
            ],
            "weak_topics": [
                { "name": "Ableitungsfunktion und Stammfunktion", "code": "AN 3.1", "failed": 6 },
                { "name": "Änderungsraten im Kontext", "code": "AN 1.3", "failed": 4 },
                { "name": "Lineare Gleichungssysteme", "code": "AG 2.5", "failed": 3 },
            ],
            "achievements": examples,
            "achievements_total": ACHIEVEMENTS.len(),
        });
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
