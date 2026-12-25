//! What only the people running the site need.
use axum::extract::Query;
use loco_rs::{auth::session::Session, prelude::*};
use sea_orm::QueryOrder;
use serde::Deserialize;
use serde_json::json;

use super::roles::Admin;
use crate::{
    models::{
        avatars, exams, items, learning_groups, reports, users,
        videos::{self, CATEGORIES},
    },
    views::layout::{date, encode, flash, page},
};

const PER_PAGE: u32 = 50;

#[derive(Debug, Deserialize)]
struct SearchQuery {
    #[serde(default)]
    search: String,
    page: Option<u32>,
}

#[derive(Debug, Deserialize)]
struct RoleParams {
    role: String,
}

#[derive(Debug, Deserialize)]
struct VideoParams {
    name: String,
    category: String,
    url: String,
}

#[derive(Debug, Deserialize)]
struct QuestionQuery {
    #[serde(default)]
    key: String,
}

/// Whether there was a mistake
#[derive(Debug, Deserialize)]
struct ResolveParams {
    confirmed: bool,
}

#[derive(Debug, Deserialize)]
struct HideParams {
    hidden: bool,
}

#[debug_handler]
async fn users_index(
    ViewEngine(v): ViewEngine<TeraView>,
    Admin(user): Admin,
    session: Session,
    Query(query): Query<SearchQuery>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let number = query.page.unwrap_or(1).max(1);
    let users = users::Model::search(&ctx.db, &query.search, number, PER_PAGE).await?;
    let total = users.first().map_or(0, |u| u.total);
    let data = json!({
        "users": users,
        "own_id": user.id,
        "search": query.search,
        "search_encoded": encode(&query.search),
        "page": number,
        "total": total,
        "more": total > i64::from(number) * i64::from(PER_PAGE),
    });
    page(&v, session, Some(&user), "admin/users.html", data)
}

#[debug_handler]
async fn change_role(
    Admin(user): Admin,
    session: Session,
    Path(id): Path<i64>,
    State(ctx): State<AppContext>,
    Form(params): Form<RoleParams>,
) -> Result<Response> {
    let session = if id == user.id {
        // Otherwise the last admin could lock everyone out.
        flash(
            session,
            "danger",
            "Deine eigene Rolle kannst du nicht ändern.",
        )?
    } else {
        let other = users::Entity::find_by_id(id)
            .one(&ctx.db)
            .await?
            .ok_or(Error::NotFound)?;
        let text = format!("Rolle von {} geändert.", other.email);
        other
            .into_active_model()
            .change_role(&ctx.db, &params.role)
            .await?;
        flash(session, "success", &text)?
    };
    Ok((session, format::redirect("/admin/users")?).into_response())
}

/// For pictures that do not belong on the site.
#[debug_handler]
async fn delete_avatar(
    Admin(_user): Admin,
    session: Session,
    Path(id): Path<i64>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let other = users::Entity::find_by_id(id)
        .one(&ctx.db)
        .await?
        .ok_or(Error::NotFound)?;
    let text = format!("Profilbild von {} gelöscht.", other.email);
    avatars::Model::remove(&ctx.db, other).await?;
    let session = flash(session, "success", &text)?;
    Ok((session, format::redirect("/admin/users")?).into_response())
}

#[debug_handler]
async fn groups(
    ViewEngine(v): ViewEngine<TeraView>,
    Admin(user): Admin,
    session: Session,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let groups: Vec<_> = learning_groups::Model::list(&ctx.db, None)
        .await?
        .iter()
        .map(|g| json!({ "name": g.name, "owner": g.owner, "members": g.members }))
        .collect();
    let data = json!({ "groups": groups });
    page(&v, session, Some(&user), "admin/groups.html", data)
}

#[debug_handler]
async fn videos_index(
    ViewEngine(v): ViewEngine<TeraView>,
    Admin(user): Admin,
    session: Session,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let videos: Vec<_> = videos::Model::list(&ctx.db)
        .await?
        .iter()
        .map(|video| {
            let category = CATEGORIES.iter().find(|(key, _)| *key == video.category);
            json!({
                "id": video.id,
                "name": video.name,
                "category": category.map(|(_, title)| title),
                "url": format!("https://youtu.be/{}?t={}", video.youtube_id, video.start),
            })
        })
        .collect();
    let data = json!({ "videos": videos, "categories": CATEGORIES });
    page(&v, session, Some(&user), "admin/videos.html", data)
}

#[debug_handler]
async fn create_video(
    Admin(_user): Admin,
    session: Session,
    State(ctx): State<AppContext>,
    Form(params): Form<VideoParams>,
) -> Result<Response> {
    let created = videos::Model::create(&ctx.db, &params.name, &params.category, &params.url).await;
    let session = match created {
        Ok(video) => flash(
            session,
            "success",
            &format!("„{}“ hinzugefügt.", video.name),
        )?,
        Err(ModelError::Message(problem)) => flash(session, "danger", &problem)?,
        Err(err) => return Err(err.into()),
    };
    Ok((session, format::redirect("/admin/videos")?).into_response())
}

#[debug_handler]
async fn delete_video(
    Admin(_user): Admin,
    session: Session,
    Path(id): Path<i64>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    videos::Entity::delete_by_id(id).exec(&ctx.db).await?;
    let session = flash(session, "success", "Video gelöscht.")?;
    Ok((session, format::redirect("/admin/videos")?).into_response())
}

/// Hidden questions, and those of one task to hide.
#[debug_handler]
async fn questions(
    ViewEngine(v): ViewEngine<TeraView>,
    Admin(user): Admin,
    session: Session,
    Query(query): Query<QuestionQuery>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let key = query.key.trim();
    let row =
        |item: &items::Model| json!({ "id": item.id, "key": item.key, "hidden": item.hidden });
    let hidden = items::Entity::find()
        .filter(items::Column::Hidden.eq(true))
        .order_by_asc(items::Column::Key)
        .all(&ctx.db)
        .await?;
    let found = if key.is_empty() {
        vec![]
    } else {
        items::Entity::find()
            .filter(items::Column::Key.starts_with(key))
            .filter(items::Column::Hidden.eq(false))
            .filter(items::Column::Active.eq(true))
            .order_by_asc(items::Column::Key)
            .limit(50)
            .all(&ctx.db)
            .await?
    };
    let data = json!({
        "key": key,
        "found": found.iter().map(row).collect::<Vec<_>>(),
        "hidden": hidden.iter().map(row).collect::<Vec<_>>(),
    });
    page(&v, session, Some(&user), "admin/questions.html", data)
}

#[debug_handler]
async fn hide_question(
    Admin(_user): Admin,
    session: Session,
    Path(id): Path<i64>,
    State(ctx): State<AppContext>,
    Form(params): Form<HideParams>,
) -> Result<Response> {
    let item = items::Model::set_hidden(&ctx.db, id, params.hidden).await?;
    let state = if params.hidden {
        "ausgeblendet"
    } else {
        "wieder sichtbar"
    };
    let session = flash(session, "success", &format!("{} ist {state}.", item.key))?;
    Ok((session, format::redirect("/admin/questions")?).into_response())
}

/// Mistakes that users reported.
#[debug_handler]
async fn reports_index(
    ViewEngine(v): ViewEngine<TeraView>,
    Admin(user): Admin,
    session: Session,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let row = |r: &reports::Listed| {
        json!({
            "id": r.id,
            "kind": reports::label(&r.kind),
            "text": r.text,
            "date": date(r.created_on),
            "name": r.name,
            "email": r.email,
            "item_key": r.item_key,
            "task_key": r.task_key,
            "title": r.title,
            "exam": format!(
                "{} {}, Aufgabe {}", r.school.to_uppercase(), exams::title(&r.exam_name), r.number
            ),
            // Where to correct it
            "file": format!("content/{}/{}/{:02}.yaml", r.school, r.exam_name, r.number),
            "hidden": r.hidden,
            "confirmed": r.confirmed,
        })
    };
    let open = reports::Model::list(&ctx.db, true).await?;
    let resolved = reports::Model::list(&ctx.db, false).await?;
    let data = json!({
        "open": open.iter().map(row).collect::<Vec<_>>(),
        "resolved": resolved.iter().map(row).collect::<Vec<_>>(),
    });
    page(&v, session, Some(&user), "admin/reports.html", data)
}

#[debug_handler]
async fn resolve_report(
    Admin(_user): Admin,
    session: Session,
    Path(id): Path<i64>,
    State(ctx): State<AppContext>,
    Form(params): Form<ResolveParams>,
) -> Result<Response> {
    reports::Model::resolve(&ctx.db, id, params.confirmed).await?;
    let session = flash(session, "success", "Erledigt.")?;
    Ok((session, format::redirect("/admin/reports")?).into_response())
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("admin")
        .add("/users", get(users_index))
        .add("/users/{id}/role", post(change_role))
        .add("/users/{id}/avatar/delete", post(delete_avatar))
        .add("/groups", get(groups))
        .add("/videos", get(videos_index))
        .add("/videos", post(create_video))
        .add("/videos/{id}/delete", post(delete_video))
        .add("/questions", get(questions))
        .add("/questions/{id}", post(hide_question))
        .add("/reports", get(reports_index))
        .add("/reports/{id}/resolve", post(resolve_report))
}
