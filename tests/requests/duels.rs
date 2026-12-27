use axum::http::StatusCode;
use loco_rs::{app::AppContext, TestServer};
use matheworkout::{
    content::Answer,
    models::{
        answers, duel_rounds,
        duels::{self, Game, Phase, Round},
        users,
    },
    tasks::content_import::import,
};
use sea_orm::{ConnectionTrait, EntityTrait, PaginatorTrait};

use super::{post, register_user, visit, with_app};

async fn sign_in(request: &TestServer, user: &users::Model) {
    let form = [
        ("email", user.email.as_str()),
        ("password", "sehr-geheim-1"),
    ];
    post(request, "/login", &form).await;
}

async fn newest(ctx: &AppContext) -> duels::Model {
    let all = duels::Entity::find().all(&ctx.db).await.unwrap();
    all.into_iter().max_by_key(|d| d.id).expect("a duel")
}

async fn game(ctx: &AppContext) -> Game {
    Game::current(&ctx.db, newest(ctx).await).await.unwrap()
}

/// Ada has invited Bob, who has accepted and is signed in.
async fn accepted(request: &TestServer, ctx: &AppContext) -> (users::Model, users::Model, String) {
    import(&ctx.db, false).await.unwrap();
    let ada = register_user(ctx, "ada@example.com", "student").await;
    let bob = register_user(ctx, "bob@example.com", "student").await;
    sign_in(request, &ada).await;
    let form = [("questions", "3"), ("seconds", "60")];
    post(request, "/duels", &form).await;
    let duel = newest(ctx).await;
    let base = format!("/duels/{}", duel.id);
    let invitation = format!("/duels/invitation/{}", duel.token);
    let page = visit(request, &base).await;
    assert!(page.contains(&invitation));
    assert!(page.contains("data-share-text=\"Ich fordere dich zum Mathe-Duell!\""));
    assert!(request
        .get(&invitation)
        .await
        .status_code()
        .is_redirection());

    sign_in(request, &bob).await;
    let status = request.get(&base).await.status_code();
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(visit(request, &invitation).await.contains("fordert dich"));
    post(request, &invitation, &[]).await;
    (ada, bob, base)
}

/// Moves everything that has a time into the past.
async fn pass_time(ctx: &AppContext, seconds: i32) {
    let sql = format!(
        "UPDATE duel_rounds SET started_at = started_at - interval '{seconds} seconds',
            closed_at = closed_at - interval '{seconds} seconds';
        UPDATE duel_answers SET created_at = created_at - interval '{seconds} seconds';"
    );
    ctx.db.execute_unprepared(&sql).await.unwrap();
}

/// The form fields of an answer that is right.
async fn right_answer(ctx: &AppContext, round: &Round) -> Vec<(String, String)> {
    let numbered = |values: Vec<String>| (1..).map(|n: i32| n.to_string()).zip(values).collect();
    let (_, item) = duels::question(&ctx.db, round).await.unwrap();
    match item.answer {
        Answer::Choice { correct, .. } => correct
            .iter()
            .map(|n| ("choice".to_string(), n.to_string()))
            .collect(),
        Answer::Gaps { correct, .. } | Answer::Match { correct, .. } => {
            numbered(correct.iter().map(ToString::to_string).collect())
        }
        Answer::Number { correct, .. } => {
            numbered(correct.iter().map(|r| r.min.to_string()).collect())
        }
        Answer::SelfAssessed => panic!("cannot be graded"),
    }
}

/// Answers like HTMX does, and returns the new state.
async fn send(request: &TestServer, path: &str, form: &[(String, String)]) -> String {
    let res = request
        .post(path)
        .add_header("hx-request", "true")
        .form(&form)
        .await;
    assert_eq!(res.status_code(), 200, "{path}: {}", res.text());
    res.text()
}

fn pass() -> Vec<(String, String)> {
    vec![("pass".to_string(), "1".to_string())]
}

#[tokio::test]
async fn two_students_play_a_duel() {
    with_app(|request, ctx| async move {
        let (ada, bob, base) = accepted(&request, &ctx).await;
        // Only the challenger starts.
        let start = format!("{base}/start");
        let status = request.post(&start).await.status_code();
        assert_eq!(status, StatusCode::NOT_FOUND);
        sign_in(&request, &ada).await;
        assert!(visit(&request, &base).await.contains("ist da"));
        post(&request, &start, &[]).await;
        assert_eq!(game(&ctx).await.phase(), Phase::Countdown);
        assert!(visit(&request, &base).await.contains("Gleich geht es los"));
        // Too early for an answer
        let first = format!("{base}/answer/1");
        send(&request, &first, &pass()).await;
        assert!(game(&ctx).await.rounds[0].answers.is_empty());

        pass_time(&ctx, 5).await;
        let now = game(&ctx).await;
        assert_eq!(now.phase(), Phase::Question(0));
        assert_eq!(now.rounds.len(), 3);
        // Nothing missing, nothing given away
        let body = send(&request, &first, &[]).await;
        assert!(body.contains("Bitte"), "{body}");
        let right = right_answer(&ctx, &now.rounds[0]).await;
        let body = send(&request, &first, &right).await;
        assert!(body.contains("ist abgegeben") && !body.contains("Lösung</strong>"));
        assert!(!body.contains("is-right") && body.contains("<span class=\"duel-points\">0<"));
        // Only the first answer counts.
        send(&request, &first, &pass()).await;

        // Bob sees that Ada has answered, but keeps his form.
        sign_in(&request, &bob).await;
        let news = |seen: &str| format!("{base}/news?seen={seen}");
        let res = request.get(&news("question-0-false.false")).await;
        assert_eq!(res.header("hx-retarget"), "#duel-players");
        assert!(res.text().contains("hat geantwortet"));
        let res = request.get(&news("question-0-false.true")).await;
        assert_eq!(res.status_code(), StatusCode::NO_CONTENT);
        let body = send(&request, &first, &pass()).await;
        assert!(body.contains("Diesmal keine Punkte"), "{body}");
        let now = game(&ctx).await;
        assert_eq!(now.phase(), Phase::Review(0));
        assert!((100..=150).contains(&now.points_of(ada.id)));
        assert_eq!(now.points_of(bob.id), 0);

        // The second one nobody answers, in the third Ada gives up.
        pass_time(&ctx, 10).await;
        assert_eq!(game(&ctx).await.phase(), Phase::Question(1));
        // An answer to the question before
        send(&request, &first, &pass()).await;
        assert!(game(&ctx).await.rounds[1].answers.is_empty());
        pass_time(&ctx, 63).await;
        assert_eq!(game(&ctx).await.phase(), Phase::Review(1));
        pass_time(&ctx, 10).await;
        assert_eq!(game(&ctx).await.phase(), Phase::Question(2));
        sign_in(&request, &ada).await;
        post(&request, &format!("{base}/give-up"), &[]).await;
        assert!(visit(&request, &base).await.contains("Du hast aufgegeben"));
        assert!(visit(&request, "/duels").await.contains("1 verloren"));
        sign_in(&request, &bob).await;
        assert!(visit(&request, &base).await.contains("Gewonnen!"));

        // Only what was answered counts for the statistics.
        assert_eq!(answers::Entity::find().count(&ctx.db).await.unwrap(), 1);
        assert!(visit(&request, "/account/export")
            .await
            .contains("\"opponent_points\""));

        // Both want a rematch, which is one duel.
        post(&request, &format!("{base}/rematch"), &[]).await;
        sign_in(&request, &ada).await;
        assert!(visit(&request, &base).await.contains("will eine Revanche"));
        post(&request, &format!("{base}/rematch"), &[]).await;
        assert_eq!(duels::Entity::find().count(&ctx.db).await.unwrap(), 2);
        let next = newest(&ctx).await;
        assert_eq!((next.user_id, next.opponent_id), (bob.id, Some(ada.id)));

        post(&request, "/account/statistics/delete", &[]).await;
        assert_eq!(duels::Entity::find().count(&ctx.db).await.unwrap(), 0);
    })
    .await;
}

#[tokio::test]
async fn opponents_see_each_others_pictures() {
    with_app(|request, ctx| async move {
        let (ada, bob, base) = accepted(&request, &ctx).await;
        let stranger = register_user(&ctx, "eve@example.com", "student").await;
        for (user, other) in [(&ada, &bob), (&bob, &ada)] {
            sign_in(&request, user).await;
            post(&request, "/account/avatar", &[("hair", "bob")]).await;
            let path = format!("/avatars/{}", user.id);
            sign_in(&request, other).await;
            assert!(visit(&request, &base).await.contains(&path));
            visit(&request, &path).await;
            sign_in(&request, &stranger).await;
            let status = request.get(&path).await.status_code();
            assert_eq!(status, StatusCode::NOT_FOUND);
        }
    })
    .await;
}

#[tokio::test]
async fn an_invitation_is_for_one() {
    with_app(|request, ctx| async move {
        let (ada, _, base) = accepted(&request, &ctx).await;
        let duel = newest(&ctx).await;
        let invitation = format!("/duels/invitation/{}", duel.token);
        let eve = register_user(&ctx, "eve@example.com", "student").await;
        sign_in(&request, &eve).await;
        post(&request, &invitation, &[]).await;
        assert!(visit(&request, "/duels").await.contains("jemand anderer"));
        for path in [base.clone(), format!("{base}/news")] {
            let status = request.get(&path).await.status_code();
            assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        }
        for action in ["start", "answer/1", "give-up", "rematch"] {
            let res = request
                .post(&format!("{base}/{action}"))
                .form(&pass())
                .await;
            assert_eq!(res.status_code(), StatusCode::NOT_FOUND, "{action}");
        }

        // Called off before the start
        sign_in(&request, &ada).await;
        post(&request, &format!("{base}/give-up"), &[]).await;
        assert_eq!(duels::Entity::find().count(&ctx.db).await.unwrap(), 0);

        let strange = [("questions", "1000"), ("seconds", "1")];
        let res = request.post("/duels").form(&strange).await;
        assert_eq!(res.status_code(), StatusCode::BAD_REQUEST);
        post(&request, "/duels", &[("questions", "3"), ("seconds", "60")]).await;
        let old = "UPDATE duels SET created_at = now() - interval '25 hours'";
        ctx.db.execute_unprepared(old).await.unwrap();
        let token = newest(&ctx).await.token;
        sign_in(&request, &eve).await;
        post(&request, &format!("/duels/invitation/{token}"), &[]).await;
        assert!(newest(&ctx).await.opponent_id.is_none());
    })
    .await;
}

#[tokio::test]
async fn an_accepted_duel_does_not_expire_with_its_invitation() {
    with_app(|request, ctx| async move {
        let (_, _, base) = accepted(&request, &ctx).await;
        let old = "UPDATE duels SET created_at = now() - interval '25 hours'";
        ctx.db.execute_unprepared(old).await.unwrap();
        // Creating one cleans up.
        let eve = register_user(&ctx, "eve@example.com", "student").await;
        duels::Model::create(&ctx.db, &eve, 3, 60).await.unwrap();
        assert!(visit(&request, "/duels").await.contains(&base));
        visit(&request, &base).await;

        // The opponent never came back.
        let gone = "UPDATE duels SET opponent_seen_at = now() - interval '25 hours'";
        ctx.db.execute_unprepared(gone).await.unwrap();
        assert!(!visit(&request, "/duels").await.contains(&base));
        duels::Model::create(&ctx.db, &eve, 3, 60).await.unwrap();
        let status = request.get(&base).await.status_code();
        assert_eq!(status, StatusCode::NOT_FOUND);
    })
    .await;
}

#[tokio::test]
async fn every_question_can_be_shown() {
    with_app(|request, ctx| async move {
        let (ada, _, base) = accepted(&request, &ctx).await;
        // One of every kind
        sign_in(&request, &ada).await;
        post(&request, &format!("{base}/start"), &[]).await;
        pass_time(&ctx, 5).await;
        for kind in ["choice", "gaps", "match", "number"] {
            let sql = format!(
                "UPDATE duel_rounds SET item_id = (SELECT id FROM items WHERE kind = '{kind}' AND active LIMIT 1)"
            );
            ctx.db.execute_unprepared(&sql).await.unwrap();
            assert!(visit(&request, &base).await.contains("data-duel-answer"));
        }
        // Left by both, it ends on its own. Nothing was answered.
        pass_time(&ctx, 1000).await;
        assert!(visit(&request, "/duels").await.contains("1 unentschieden"));
        for kind in ["choice", "gaps", "match", "number"] {
            let sql = format!(
                "UPDATE duel_rounds SET item_id = (SELECT id FROM items WHERE kind = '{kind}' AND active LIMIT 1)"
            );
            ctx.db.execute_unprepared(&sql).await.unwrap();
            assert!(visit(&request, &base).await.contains("Unentschieden!"));
        }
        let rounds = duel_rounds::Entity::find().all(&ctx.db).await.unwrap();
        assert!(rounds.iter().all(|r| r.closed_at.is_some()));
    })
    .await;
}
