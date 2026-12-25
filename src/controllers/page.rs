use loco_rs::{
    auth::session::{MaybeCurrentUser, Session},
    prelude::*,
};
use serde_json::{json, Value};

use crate::{
    models::{
        answers,
        user_achievements::{self, ACHIEVEMENTS},
        users,
    },
    views::layout::page,
};

const TOPICS_SHOWN: usize = 10;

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

async fn dashboard(ctx: &AppContext, user: &users::Model) -> Result<Value> {
    let topics = answers::Model::by_topic(&ctx.db, user.id).await?;
    let weeks = answers::Model::by_week(&ctx.db, user.id).await?;
    let correct: i64 = topics.iter().map(|t| t.correct).sum();
    let total = correct + topics.iter().map(|t| t.wrong).sum::<i64>();
    let names = user_achievements::Model::names(&ctx.db, user.id).await?;
    let earned: Vec<_> = ACHIEVEMENTS
        .iter()
        .filter(|a| names.iter().any(|name| name == a.name))
        .collect();
    let topic_rows = topics
        .into_iter()
        .take(TOPICS_SHOWN)
        .map(|t| {
            let row =
                json!({ "label": t.code, "title": t.name, "url": format!("/topics/{}", t.id) });
            (row, t.correct, t.wrong)
        })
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
        "topics": bars(topic_rows),
        "achievements": earned,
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
        return page(&v, session, None, "home/index.html", json!({}));
    };
    let data = dashboard(&ctx, &user).await?;
    page(&v, session, Some(&user), "home/dashboard.html", data)
}

pub fn routes() -> Routes {
    Routes::new().add("/", get(index))
}
