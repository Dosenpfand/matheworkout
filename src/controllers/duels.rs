//! Duels: a student invites another one by link, then both answer the same
//! questions at the same time.
use axum::{
    extract::Query,
    http::{HeaderMap, StatusCode},
};
use loco_rs::{
    auth::session::{CurrentUser, Session},
    prelude::*,
};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::{
    avatar::Look,
    content::Renderer,
    grading::{Given, Submission},
    models::{
        duels::{self, Ending, Game, Listed, Outcome, Phase, Round, QUESTIONS, SECONDS},
        exams, tasks, users,
    },
    settings::Settings,
    views::layout::{avatar, date, encode, flash, page},
};

/// Results stay open for long; nobody asks for a rematch after this time.
const REMATCH_MINUTES: i64 = 15;

#[derive(Debug, Deserialize)]
struct CreateParams {
    questions: i32,
    seconds: i32,
}

#[derive(Debug, Deserialize)]
struct StateQuery {
    #[serde(default)]
    seen: String,
}

fn redirect_with(session: Session, level: &str, text: &str, to: &str) -> Result<Response> {
    Ok((flash(session, level, text)?, format::redirect(to)?).into_response())
}

fn path(duel: &duels::Model) -> String {
    format!("/duels/{}", duel.id)
}

/// Marks the place in the list of duels.
fn ending_name(ending: Ending) -> &'static str {
    match ending {
        Ending::Won => "won",
        Ending::Lost => "lost",
        Ending::Draw => "draw",
    }
}

// ---------------------------------------------------------------------------
// Before a duel

#[debug_handler]
async fn index(
    ViewEngine(v): ViewEngine<TeraView>,
    CurrentUser(user): CurrentUser<users::Model>,
    session: Session,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    // Ends what both have left in the meantime.
    for listed in duels::Model::list(&ctx.db, user.id).await? {
        if listed.started_at.is_some() && listed.finished_at.is_none() {
            let duel = duels::Model::find_visible(&ctx.db, &user, listed.id).await?;
            Game::current(&ctx.db, duel).await?;
        }
    }
    let (finished, open): (Vec<_>, Vec<_>) = duels::Model::list(&ctx.db, user.id)
        .await?
        .into_iter()
        .partition(|d| d.finished_at.is_some());
    let ending = |d: &Listed| Ending::new(d.points, d.opponent_points, d.gave_up);
    let count = |wanted: Ending| finished.iter().filter(|d| ending(d) == wanted).count();
    let row = |d: &Listed| {
        json!({
            "id": d.id,
            "opponent": d.opponent,
            "date": date(d.created_on),
            "started": d.started_at.is_some(),
            "points": d.points,
            "opponent_points": d.opponent_points,
            "ending": ending_name(ending(d)),
        })
    };
    let data = json!({
        "questions": QUESTIONS,
        "minutes": SECONDS.map(|s| s / 60),
        "open": open.iter().map(row).collect::<Vec<_>>(),
        "finished": finished.iter().map(row).collect::<Vec<_>>(),
        "won": count(Ending::Won),
        "lost": count(Ending::Lost),
        "draw": count(Ending::Draw),
    });
    page(&v, session, Some(&user), "duels/index.html", data)
}

#[debug_handler]
async fn create(
    CurrentUser(user): CurrentUser<users::Model>,
    State(ctx): State<AppContext>,
    Form(params): Form<CreateParams>,
) -> Result<Response> {
    if !QUESTIONS.contains(&params.questions) || !SECONDS.contains(&params.seconds) {
        return bad_request("unknown number of questions or seconds");
    }
    let duel = duels::Model::create(&ctx.db, &user, params.questions, params.seconds).await?;
    format::redirect(&path(&duel))
}

/// Why an invitation cannot be accepted, or the duel when it is one's own.
async fn check_invitation(
    ctx: &AppContext,
    user: &users::Model,
    session: Session,
    token: &str,
) -> Result<Result<(duels::Model, Session), Response>> {
    let duel = match duels::Model::find_by_token(&ctx.db, token).await {
        Ok(duel) => duel,
        Err(ModelError::EntityNotFound) => {
            let text = "Diese Einladung gibt es nicht mehr. Starte einfach selbst ein Duell.";
            return Ok(Err(redirect_with(session, "warning", text, "/duels")?));
        }
        Err(err) => return Err(err.into()),
    };
    if duel.user_id == user.id || duel.opponent_id == Some(user.id) {
        return Ok(Err(format::redirect(&path(&duel))?));
    }
    if duel.opponent_id.is_some() {
        return Ok(Err(taken(session)?));
    }
    Ok(Ok((duel, session)))
}

fn taken(session: Session) -> Result<Response> {
    let text =
        "Diese Einladung hat schon jemand anderer angenommen. Starte einfach selbst ein Duell.";
    redirect_with(session, "warning", text, "/duels")
}

#[debug_handler]
async fn invitation(
    ViewEngine(v): ViewEngine<TeraView>,
    CurrentUser(user): CurrentUser<users::Model>,
    session: Session,
    Path(token): Path<String>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let (duel, session) = match check_invitation(&ctx, &user, session, &token).await? {
        Ok(found) => found,
        Err(response) => return Ok(response),
    };
    let challenger = find_user(&ctx, duel.user_id).await?.first_name;
    let data = json!({
        "challenger": challenger,
        "questions": duel.questions,
        "minutes": duel.seconds / 60,
        "school": duel.school,
    });
    page(&v, session, Some(&user), "duels/invitation.html", data)
}

#[debug_handler]
async fn accept(
    CurrentUser(user): CurrentUser<users::Model>,
    session: Session,
    Path(token): Path<String>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let (duel, session) = match check_invitation(&ctx, &user, session, &token).await? {
        Ok(found) => found,
        Err(response) => return Ok(response),
    };
    if duel.accept(&ctx.db, &user).await? {
        format::redirect(&path(&duel))
    } else {
        taken(session)
    }
}

// ---------------------------------------------------------------------------
// The duel itself

async fn find_user(ctx: &AppContext, user_id: i64) -> Result<users::Model> {
    let user = users::Entity::find_by_id(user_id).one(&ctx.db).await?;
    user.ok_or(Error::NotFound)
}

/// An answer that was not complete, to show the form again.
struct Problem {
    message: String,
    given: Given,
}

/// One question; the solution and both results only come along when `solved`.
async fn round_json(
    ctx: &AppContext,
    round: &Round,
    me: i64,
    other: i64,
    solved: bool,
    problem: Option<&Problem>,
) -> Result<Value> {
    let (model, item) = duels::question(&ctx.db, round).await?;
    let task = tasks::Entity::find_by_id(model.task_id)
        .one(&ctx.db)
        .await?
        .ok_or(Error::NotFound)?;
    let exam = task.exam(&ctx.db).await?;
    let render = Renderer::new(&exam.school, &exam.name, task.number.unsigned_abs());
    let result = |user_id: i64| {
        let answer = round.answer_of(user_id);
        json!({
            "correct": answer.is_some_and(|a| a.correct),
            "points": answer.map_or(0, |a| a.points),
            // Of the most there is for one question, in percent
            "share": answer.map_or(0, |a| i64::from(a.points) * 100 / duels::MAX_POINTS),
        })
    };
    let mut data = json!({
        "position": round.row.position,
        "title": task.title,
        "text": task.text.as_deref().map(|t| render.block(t)),
        "question": item.question(&render, None),
        "given": problem.map(|p| &p.given),
        "message": problem.map(|p| &p.message),
    });
    if solved {
        let submission: Submission = duels::submission(round.answer_of(me));
        data["given"] = json!(item.answer.grade(&submission).0);
        data["solution"] = json!(item.solution(&render));
        data["mine"] = result(me);
        data["theirs"] = result(other);
        data["url"] = json!(format!("/tasks/{}", task.key));
        data["exam"] = json!(format!(
            "{} {}",
            exam.school.to_uppercase(),
            exams::title(&exam.name)
        ));
    }
    Ok(data)
}

/// What a browser shows. `main` changes when everything has to be shown anew,
/// `side` when the two players are enough.
struct Shown {
    main: String,
    side: String,
}

impl Shown {
    fn new(game: &Game, me: i64, rematch: bool) -> Self {
        let other = game.duel.other_id(me);
        let has_answered = |at: usize, id| game.rounds[at].answer_of(id).is_some();
        let (main, side) = match game.phase() {
            Phase::Invited => ("invited".to_string(), false),
            Phase::Ready => (
                "ready".to_string(),
                other.is_some_and(|o| game.duel.is_present(o)),
            ),
            Phase::Countdown => ("countdown".to_string(), false),
            Phase::Question(at) => (
                format!("question-{at}-{}", has_answered(at, me)),
                other.is_some_and(|o| has_answered(at, o)),
            ),
            Phase::Review(at) => (format!("review-{at}"), false),
            Phase::Finished => ("finished".to_string(), rematch),
        };
        Self {
            main,
            side: side.to_string(),
        }
    }

    fn text(&self) -> String {
        format!("{}.{}", self.main, self.side)
    }
}

async fn players_json(ctx: &AppContext, game: &Game, me: &users::Model) -> Result<Value> {
    let duel = &game.duel;
    let phase = game.phase();
    // Points come with the solution, or they would tell too early.
    let points = |id: i64| {
        let open = match phase {
            Phase::Question(at) => game.rounds[at].answer_of(id).map_or(0, |a| a.points),
            _ => 0,
        };
        game.points_of(id) - i64::from(open)
    };
    let player = |user: &users::Model| {
        let id = user.id;
        json!({
            "id": id,
            "name": user.first_name,
            // Opponents only get to know the first name.
            "avatar": avatar(id, &user.first_name, "", user.avatar_at),
            "points": points(id),
            "present": id == me.id || duel.is_present(id),
            "answered": match phase {
                Phase::Question(at) => game.rounds[at].answer_of(id).is_some(),
                _ => false,
            },
        })
    };
    let other = match duel.other_id(me.id) {
        Some(id) => player(&find_user(ctx, id).await?),
        None => Value::Null,
    };
    Ok(json!({ "me": player(me), "other": other }))
}

/// Everything the templates need.
async fn state(
    ctx: &AppContext,
    game: &Game,
    user: &users::Model,
    problem: Option<&Problem>,
) -> Result<Value> {
    let duel = &game.duel;
    let phase = game.phase();
    let other = duel.other_id(user.id).unwrap_or_default();
    let next = duel.next(&ctx.db).await?;
    let mut data = json!({
        "id": duel.id,
        "phase": match phase {
            Phase::Invited => "invited",
            Phase::Ready => "ready",
            Phase::Countdown => "countdown",
            Phase::Question(_) => "question",
            Phase::Review(_) => "review",
            Phase::Finished => "finished",
        },
        "seen": Shown::new(game, user.id, next.is_some()).text(),
        "challenger": duel.user_id == user.id,
        "questions": duel.questions,
        "minutes": duel.seconds / 60,
        "school": duel.school,
        "players": players_json(ctx, game, user).await?,
        "milliseconds": game.milliseconds_left(),
        "length": i64::from(duel.seconds) * 1000,
        "polls": duel.finished_at.is_none_or(|at| {
            chrono::Utc::now() - at.to_utc() < chrono::Duration::minutes(REMATCH_MINUTES)
        }),
    });
    match phase {
        Phase::Invited => {
            let url = Settings::load(ctx)?.url(&format!("/duels/invitation/{}", duel.token));
            data["url"] = json!(url);
        }
        Phase::Ready | Phase::Countdown => {}
        Phase::Question(at) => {
            let round = &game.rounds[at];
            data["count"] = json!(game.rounds.len());
            data["answered"] = json!(round.answer_of(user.id).is_some());
            data["round"] = round_json(ctx, round, user.id, other, false, problem).await?;
        }
        Phase::Review(at) => {
            data["count"] = json!(game.rounds.len());
            data["round"] = round_json(ctx, &game.rounds[at], user.id, other, true, None).await?;
        }
        Phase::Finished => {
            let mut rounds = Vec::new();
            for round in &game.rounds {
                let begun = round
                    .row
                    .started_at
                    .is_some_and(|at| at <= chrono::Utc::now());
                if begun {
                    rounds.push(round_json(ctx, round, user.id, other, true, None).await?);
                }
            }
            data["rounds"] = json!(rounds);
            data["correct"] =
                json!({ "mine": game.correct_of(user.id), "theirs": game.correct_of(other) });
            data["ending"] = json!(ending_name(game.ending(user.id)));
            data["gave_up"] = json!(duel.gave_up_id.map(|id| id == user.id));
            data["rematch"] = json!(next.map(|n| json!({
                "mine": n.user_id == user.id,
                "url": path(&n),
            })));
        }
    }
    Ok(data)
}

/// The whole page, or for HTMX only what changes.
async fn render(
    ctx: &AppContext,
    v: &TeraView,
    session: Session,
    user: &users::Model,
    game: &Game,
    problem: Option<&Problem>,
    fragment: bool,
) -> Result<Response> {
    let mut data = json!({ "duel": state(ctx, game, user, problem).await? });
    if fragment {
        data["fragment"] = json!(true);
        return format::render().view(v, "duels/state.html", data);
    }
    page(v, session, Some(user), "duels/show.html", data)
}

#[debug_handler]
async fn show(
    ViewEngine(v): ViewEngine<TeraView>,
    CurrentUser(user): CurrentUser<users::Model>,
    session: Session,
    Path(id): Path<i64>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let duel = duels::Model::find_visible(&ctx.db, &user, id).await?;
    let game = Game::current(&ctx.db, duel).await?;
    render(&ctx, &v, session, &user, &game, None, false).await
}

/// Browsers ask for this every second. Most of the time nothing is new; what
/// the student is typing stays as long as the question is the same.
#[debug_handler]
async fn news(
    ViewEngine(v): ViewEngine<TeraView>,
    CurrentUser(user): CurrentUser<users::Model>,
    session: Session,
    Path(id): Path<i64>,
    Query(query): Query<StateQuery>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let mut duel = duels::Model::find_visible(&ctx.db, &user, id).await?;
    if duel.started_at.is_none() {
        duel.seen(&ctx.db, &user).await?;
    }
    let game = Game::current(&ctx.db, duel).await?;
    let rematch = game.duel.next(&ctx.db).await?.is_some();
    let shown = Shown::new(&game, user.id, rematch);
    if query.seen == shown.text() {
        return Ok(StatusCode::NO_CONTENT.into_response());
    }
    if query.seen.split('.').next() != Some(shown.main.as_str()) {
        return render(&ctx, &v, session, &user, &game, None, true).await;
    }
    let data = json!({ "duel": state(&ctx, &game, &user, None).await? });
    let body = format::render().view(&v, "duels/players.html", data)?;
    let headers = [("HX-Retarget", "#duel-players"), ("HX-Reswap", "outerHTML")];
    Ok((headers, body).into_response())
}

#[debug_handler]
async fn start(
    CurrentUser(user): CurrentUser<users::Model>,
    session: Session,
    Path(id): Path<i64>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let duel = duels::Model::find_visible(&ctx.db, &user, id).await?;
    if duel.user_id != user.id {
        return Err(Error::NotFound);
    }
    match duel.start(&ctx.db).await {
        Ok(()) => format::redirect(&path(&duel)),
        Err(ModelError::EntityNotFound) => {
            let text = "Für diesen Schultyp gibt es noch keine Fragen.";
            redirect_with(session, "warning", text, &path(&duel))
        }
        Err(err) => Err(err.into()),
    }
}

#[debug_handler]
async fn answer(
    ViewEngine(v): ViewEngine<TeraView>,
    CurrentUser(user): CurrentUser<users::Model>,
    session: Session,
    Path((id, position)): Path<(i64, i32)>,
    headers: HeaderMap,
    State(ctx): State<AppContext>,
    Form(fields): Form<Vec<(String, String)>>,
) -> Result<Response> {
    let duel = duels::Model::find_visible(&ctx.db, &user, id).await?;
    let pass = fields.iter().any(|(name, _)| name == "pass");
    let outcome = duels::answer(&ctx.db, &duel, &user, position, fields, pass).await?;
    let problem = match outcome {
        Outcome::Incomplete(message, given) => Some(Problem { message, given }),
        Outcome::Accepted | Outcome::TooLate => None,
    };
    let game = Game::current(&ctx.db, duel).await?;
    // The question can be over since the answer was looked at.
    let is_same =
        matches!(game.phase(), Phase::Question(at) if game.rounds[at].row.position == position);
    let problem = problem.filter(|_| is_same);
    let fragment = headers.contains_key("hx-request");
    render(&ctx, &v, session, &user, &game, problem.as_ref(), fragment).await
}

#[debug_handler]
async fn give_up(
    CurrentUser(user): CurrentUser<users::Model>,
    session: Session,
    Path(id): Path<i64>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let duel = duels::Model::find_visible(&ctx.db, &user, id).await?;
    if duel.give_up(&ctx.db, &user).await? {
        format::redirect(&path(&duel))
    } else {
        redirect_with(session, "success", "Das Duell ist abgesagt.", "/duels")
    }
}

/// Asks for another duel, or accepts when the other one has asked already.
#[debug_handler]
async fn rematch(
    CurrentUser(user): CurrentUser<users::Model>,
    Path(id): Path<i64>,
    State(ctx): State<AppContext>,
) -> Result<Response> {
    let duel = duels::Model::find_visible(&ctx.db, &user, id).await?;
    let next = duel.rematch(&ctx.db, &user).await?;
    if next.user_id != user.id && next.opponent_id.is_none() {
        next.accept(&ctx.db, &user).await?;
    }
    format::redirect(&path(&next))
}

/// Data for `avatar.html` with a picture that belongs to no user.
fn example_avatar<const N: usize>(parts: [(&str, &str); N]) -> Value {
    let chosen = parts.map(|(part, value)| (part.to_string(), value.to_string()));
    let svg = Look::new(&chosen.into()).svg();
    json!({ "url": format!("data:image/svg+xml,{}", encode(&svg)) })
}

/// A made-up result for the start page, in the shape of [`state`].
#[must_use]
pub fn example() -> Value {
    let rounds = [
        ("Exponentialfunktion", 140, 125),
        ("Boxplot", 125, 0),
        ("Vektoren", 120, 135),
    ];
    let result = |points: i64| json!({ "correct": points > 0, "points": points, "share": points * 100 / duels::MAX_POINTS });
    let lena = example_avatar([
        ("face", "laugh"),
        ("hair", "ponytail"),
        ("hair_color", "ginger"),
        ("glasses", "round"),
        ("shirt", "pi"),
        ("background", "lemon"),
    ]);
    let jakob = example_avatar([
        ("skin", "tan"),
        ("face", "sceptical"),
        ("hair", "curly"),
        ("hair_color", "dark"),
        ("shirt", "hoodie"),
        ("shirt_color", "green"),
        ("background", "sky"),
    ]);
    json!({
        "ending": "won",
        "questions": rounds.len(),
        "correct": { "mine": 3, "theirs": 2 },
        "players": {
            "me": { "name": "Lena", "avatar": lena, "points": 385 },
            "other": { "name": "Jakob", "avatar": jakob, "points": 260 },
        },
        "rounds": (1..).zip(rounds).map(|(position, (title, mine, theirs))| json!({
            "position": position,
            "title": title,
            "mine": result(mine),
            "theirs": result(theirs),
        })).collect::<Vec<_>>(),
    })
}

pub fn routes() -> Routes {
    Routes::new()
        .add("/duels", get(index))
        .add("/duels", post(create))
        .add("/duels/invitation/{token}", get(invitation))
        .add("/duels/invitation/{token}", post(accept))
        .add("/duels/{id}", get(show))
        .add("/duels/{id}/news", get(news))
        .add("/duels/{id}/start", post(start))
        .add("/duels/{id}/answer/{position}", post(answer))
        .add("/duels/{id}/give-up", post(give_up))
        .add("/duels/{id}/rematch", post(rematch))
}
