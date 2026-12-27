use axum::http::StatusCode;
use loco_rs::{app::AppContext, testing::prelude::*, TestServer};
use matheworkout::{
    models::{
        answers,
        items::{self, Scope},
        tasks, user_achievements, users,
    },
    tasks::content_import::{import, Report},
};
use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, PaginatorTrait, QueryFilter};

use super::{register_user, with_app};

const QUESTION: &str = "ahs-2026-pt1-20";

/// Imports all content and signs a student in.
async fn setup(request: &mut TestServer, ctx: &AppContext) -> users::Model {
    import(&ctx.db, false).await.unwrap();
    let user = register_user(ctx, "ada@example.com", "student").await;
    sign_in(request, ctx, user.pid.to_string()).await.unwrap();
    user
}

async fn answer(request: &TestServer, path: &str, fields: &[(&str, &str)]) -> String {
    let res = request
        .post(&format!("/items/{path}"))
        .add_header("hx-request", "true")
        .form(fields)
        .await;
    assert_eq!(res.status_code(), StatusCode::OK, "{path}");
    res.text()
}

async fn count(ctx: &AppContext) -> u64 {
    answers::Entity::find().count(&ctx.db).await.unwrap()
}

/// Lets the time for a retry pass.
async fn age_answers(ctx: &AppContext) {
    let sql = "UPDATE answers SET created_at = created_at - interval '6 minutes'";
    ctx.db.execute_unprepared(sql).await.unwrap();
}

#[tokio::test]
async fn import_is_repeatable_and_keeps_answers() {
    with_app(|mut request, ctx| async move {
        // Nothing is imported in production without a review.
        let report = import(&ctx.db, true).await.unwrap();
        let approved = report.items;
        let report = import(&ctx.db, false).await.unwrap();
        assert!(approved + report.items >= 106, "{report:?}");
        let again = import(&ctx.db, false).await.unwrap();
        assert_eq!(again, Report::default());

        let user = register_user(&ctx, "ada@example.com", "student").await;
        sign_in(&mut request, &ctx, user.pid.to_string())
            .await
            .unwrap();
        // A question that is gone from the files disappears, its answers stay.
        let sql = "INSERT INTO items (key, position, kind, content, task_id, topic_id)
            SELECT 'gone', 9, kind, content, task_id, topic_id FROM items WHERE key = 'ahs-2026-pt1-20';
            INSERT INTO answers (correct, user_id, item_id)
            SELECT true, users.id, items.id FROM users, items WHERE key = 'gone'";
        ctx.db.execute_unprepared(sql).await.unwrap();
        let page = request.get("/tasks/ahs-2026-pt1-20").await.text();
        assert!(page.contains("id=\"gone\""));
        assert_eq!(import(&ctx.db, false).await.unwrap().deactivated, 1);
        let page = request.get("/tasks/ahs-2026-pt1-20").await.text();
        assert!(!page.contains("id=\"gone\""));
        assert_eq!(count(&ctx).await, 1);
        // Hiding it and showing it again does not bring it back.
        let gone = items::Entity::find()
            .filter(items::Column::Key.eq("gone"))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        for hidden in [true, false] {
            let item = items::Model::set_hidden(&ctx.db, gone.id, hidden).await;
            assert!(!item.unwrap().active);
        }
    })
    .await;
}

#[tokio::test]
async fn pages_need_a_sign_in() {
    with_app(|request, ctx| async move {
        import(&ctx.db, false).await.unwrap();
        for path in [
            "/tasks/ahs-2026-pt1-20",
            "/exams",
            "/topics",
            "/random",
            "/answered/wrong",
            "/achievements",
        ] {
            let res = request.get(path).add_header("accept", "text/html").await;
            assert!(res.status_code().is_redirection(), "{path}");
        }
        let res = request
            .post("/items/ahs-2026-pt1-20/answer")
            .form(&[("1", "0,2448")])
            .await;
        assert!(!res.status_code().is_success());
        assert_eq!(count(&ctx).await, 0);
    })
    .await;
}

#[tokio::test]
async fn every_task_renders_without_its_solution() {
    with_app(|mut request, ctx| async move {
        setup(&mut request, &ctx).await;
        for task in tasks::Entity::find().all(&ctx.db).await.unwrap() {
            let res = request.get(&format!("/tasks/{}", task.key)).await;
            assert_eq!(res.status_code(), StatusCode::OK, "{}", task.key);
            let page = res.text();
            for trace in [
                "is-correct",
                "is-wrong",
                " checked",
                " selected",
                "class=\"solution",
                "-loesung",
            ] {
                assert!(!page.contains(trace), "{}: {trace}", task.key);
            }
        }
    })
    .await;
}

#[tokio::test]
async fn answers_are_graded_and_counted_once() {
    with_app(|mut request, ctx| async move {
        let user = setup(&mut request, &ctx).await;
        let path = "ahs-2026-pt1-20/answer";

        // Not an answer yet: nothing recorded, no solution shown.
        for text in ["", "viel", "24,48"] {
            let html = answer(&request, path, &[("1", text)]).await;
            assert!(html.contains("alert-warning"), "{text}");
            assert!(!html.contains("class=\"solution"), "{text}");
        }
        assert_eq!(count(&ctx).await, 0);

        let html = answer(&request, path, &[("1", "0,5")]).await;
        assert!(html.contains("Leider falsch") && html.contains("class=\"solution"));
        assert_eq!(count(&ctx).await, 1);
        let wrong = request.get("/answered/wrong").await.text();
        assert!(wrong.contains("Falsche Alarme"));

        let html = answer(&request, path, &[("1", "24,48 %")]).await;
        assert!(html.contains("Richtig!") && html.contains("zählt nicht"));
        assert_eq!(count(&ctx).await, 1, "too soon");

        age_answers(&ctx).await;
        let html = answer(&request, path, &[("1", "24,48 %")]).await;
        assert!(html.contains("Volksschule"), "first right answer");
        assert_eq!(count(&ctx).await, 2);
        let wrong = request.get("/answered/wrong").await.text();
        assert!(!wrong.contains("Falsche Alarme"));
        let correct = request.get("/answered/correct").await.text();
        assert!(correct.contains("Falsche Alarme"));

        let home = request.get("/").await.text();
        assert!(home.contains(">2</div>Fragen beantwortet") && home.contains("50&nbsp;%"));
        assert!(home.contains("Volksschule"));
        let names = user_achievements::Model::names(&ctx.db, user.id)
            .await
            .unwrap();
        assert!(names.contains(&"nth-root".to_string()), "{names:?}");
    })
    .await;
}

#[tokio::test]
async fn a_double_click_counts_once() {
    with_app(|mut request, ctx| async move {
        let user = setup(&mut request, &ctx).await;
        let item = items::Model::find_active_by_key(&ctx.db, "ahs-2026-pt1-20")
            .await
            .unwrap();
        let record = || answers::Model::record(&ctx.db, &user, &item, true);
        let (a, b, c) = tokio::join!(record(), record(), record());
        assert!(a.is_ok() && b.is_ok() && c.is_ok());
        assert_eq!(count(&ctx).await, 1);
    })
    .await;
}

#[tokio::test]
async fn self_assessment_is_recorded_only_after_the_verdict() {
    with_app(|mut request, ctx| async move {
        setup(&mut request, &ctx).await;
        let path = "ahs-2026-pt1-04/answer";
        let html = answer(&request, path, &[]).await;
        assert!(html.contains("class=\"solution") && html.contains("War sie richtig?"));
        assert_eq!(count(&ctx).await, 0);
        let html = answer(&request, path, &[("verdict", "correct")]).await;
        assert!(html.contains("Richtig!"));
        assert_eq!(count(&ctx).await, 1);
    })
    .await;
}

#[tokio::test]
async fn works_without_javascript() {
    with_app(|mut request, ctx| async move {
        setup(&mut request, &ctx).await;
        let post = |value: &'static str| {
            request
                .post("/items/ahs-2026-pt1-26-b1/answer")
                .form(&[("choice", "2"), ("choice", value)])
        };
        let res = post("2").await;
        assert_eq!(res.status_code(), StatusCode::UNPROCESSABLE_ENTITY);
        let res = post("5").await;
        assert_eq!(res.status_code(), StatusCode::OK);
        let page = res.text();
        assert!(page.contains("<html") && page.contains("Richtig!"));
        assert_eq!(page.matches("class=\"solution").count(), 0, "b1 has none");
        assert!(
            page.contains("id=\"ahs-2026-pt1-26-a1\""),
            "the whole task is there"
        );
    })
    .await;
}

#[tokio::test]
async fn topics_show_only_their_questions_and_lead_on() {
    with_app(|mut request, ctx| async move {
        let user = setup(&mut request, &ctx).await;
        let topic = items::Model::find_active_by_key(&ctx.db, "ahs-2026-pt1-26-b1")
            .await
            .unwrap()
            .topic_id;
        let listed = items::Model::list(&ctx.db, user.id, Scope::Topic(topic))
            .await
            .unwrap();
        assert!(listed.len() > 1);

        let set = format!("?set=topic-{topic}");
        let page = request
            .get(&format!("/tasks/ahs-2026-pt1-26{set}"))
            .await
            .text();
        assert!(page.contains("/items/ahs-2026-pt1-26-b1/answer"));
        assert!(!page.contains("/items/ahs-2026-pt1-26-a1/answer"));

        // Following "next" visits every task of the topic once.
        let mut keys: Vec<_> = listed.iter().map(|l| l.task_key.clone()).collect();
        keys.dedup();
        for pair in keys.windows(2) {
            let page = request
                .get(&format!("/tasks/{}{set}", pair[0]))
                .await
                .text();
            assert!(
                page.contains(&format!("href=\"/tasks/{}{set}\"", pair[1])),
                "{pair:?}"
            );
        }

        // A question outside of the set is not answered through it.
        let res = request
            .post(&format!(
                "/items/ahs-2026-pt1-20/answer?set=topic-{}",
                999_999
            ))
            .form(&[("1", "0,2448")])
            .await;
        assert_eq!(res.status_code(), StatusCode::NOT_FOUND);
    })
    .await;
}

#[tokio::test]
async fn lists_and_random_tasks() {
    with_app(|mut request, ctx| async move {
        setup(&mut request, &ctx).await;
        let exams = request.get("/exams").await.text();
        assert!(exams.contains("Haupttermin 2026") && exams.contains("0 von 40 gelöst"));
        assert!(!exams.contains("/exams/bhs"), "only the own school type");
        for path in [
            "/exams/ahs/2026-pt1",
            "/exams/bhs/2024-pt1",
            "/topics",
            "/achievements",
            "/answered/correct",
        ] {
            assert_eq!(
                request.get(path).await.status_code(),
                StatusCode::OK,
                "{path}"
            );
        }
        for path in [
            "/exams/ahs/1999",
            "/topics/999999",
            "/answered/x",
            "/tasks/x",
        ] {
            assert_eq!(
                request.get(path).await.status_code(),
                StatusCode::NOT_FOUND,
                "{path}"
            );
        }
        let res = request.get("/random").await;
        let location = res.header("location").to_str().unwrap().to_string();
        assert!(location.starts_with("/tasks/ahs-") && location.ends_with("?set=random"));
        assert_eq!(request.get(&location).await.status_code(), StatusCode::OK);
        let res = request.get("/random?topic=999999").await;
        assert_eq!(res.header("location"), "/");
    })
    .await;
}

#[tokio::test]
async fn the_start_page_leads_on() {
    with_app(|mut request, ctx| async move {
        let user = setup(&mut request, &ctx).await;
        let home = request.get("/").await.text();
        assert!(!home.contains("Weiterüben") && !home.contains("/answered/repeat"));

        // One question somewhere in an exam is not going through it, two tasks in a row are.
        answer(&request, "ahs-2026-pt1-20/answer", &[("1", "0,2448")]).await;
        assert!(!request.get("/").await.text().contains("Weiterüben"));
        let next = items::Model::find_active_by_key(&ctx.db, "ahs-2026-pt1-21")
            .await
            .unwrap();
        answers::Model::record(&ctx.db, &user, &next, false)
            .await
            .unwrap();
        let home = request.get("/").await.text();
        assert!(home.contains("href=\"/tasks/ahs-2026-pt1-22\""));
        assert!(home.contains("Aufgabe 22 von 28"));

        // Solved long ago, or wrong: time to repeat.
        let sql = "UPDATE answers SET created_at = created_at - interval '40 days'";
        ctx.db.execute_unprepared(sql).await.unwrap();
        assert!(request.get("/").await.text().contains("/answered/repeat"));
        let list = request.get("/answered/repeat").await.text();
        assert!(
            list.contains("ahs-2026-pt1-20?set=repeat") && list.contains("ahs-2026-pt1-21?set")
        );
        assert_eq!(
            answers::Model::weeks_in_a_row(&ctx.db, user.id)
                .await
                .unwrap(),
            0
        );
        answer(
            &request,
            "ahs-2026-pt1-20/answer?set=repeat",
            &[("1", "0,2448")],
        )
        .await;
        assert!(request.get("/").await.text().contains("1 von 2 geschafft"));
        assert_eq!(
            answers::Model::weeks_in_a_row(&ctx.db, user.id)
                .await
                .unwrap(),
            1
        );

        let sql = "INSERT INTO answers (correct, user_id, item_id, created_at)
            SELECT true, user_id, item_id, now() - weeks * interval '7 days'
            FROM (SELECT * FROM answers LIMIT 1) a, unnest(ARRAY[1, 2, 4]) AS weeks";
        ctx.db.execute_unprepared(sql).await.unwrap();
        assert_eq!(
            answers::Model::weeks_in_a_row(&ctx.db, user.id)
                .await
                .unwrap(),
            3
        );
        let days = answers::Model::by_day(&ctx.db, user.id).await.unwrap();
        assert!((78..=84).contains(&days.len()));
        assert_eq!(days.last().unwrap().answers, 1);
    })
    .await;
}

/// The questions in the set for today, by number, with today's result.
async fn repeats(ctx: &AppContext, user: &users::Model) -> Vec<(i32, Option<bool>)> {
    let listed = items::Model::list(&ctx.db, user.id, Scope::Repeat).await;
    listed
        .unwrap()
        .iter()
        .map(|l| (l.number, l.solved))
        .collect()
}

#[tokio::test]
async fn questions_come_back_in_growing_intervals() {
    with_app(|mut request, ctx| async move {
        let user = setup(&mut request, &ctx).await;
        // Answers as (days ago, right), oldest first, and whether it is due.
        type Case = (&'static [(i32, bool)], bool);
        let cases: [Case; 14] = [
            (&[(1, false)], false),
            (&[(2, false)], true),
            (&[(6, true)], false),
            (&[(29, true)], false),
            (&[(30, true)], true),
            (&[(130, true), (90, true)], true),
            (&[(230, true), (190, true), (95, true)], false),
            (&[(10, false), (6, true)], false),
            (&[(10, false), (7, true)], true),
            // Twice on the same day is one step.
            (&[(10, false), (7, true), (7, true)], true),
            (&[(20, false), (18, true), (8, true)], false),
            (&[(60, false), (50, true), (30, true)], true),
            (&[(200, false), (180, true), (150, true), (89, true)], false),
            // Known by now
            (
                &[
                    (900, false),
                    (800, true),
                    (700, true),
                    (600, true),
                    (400, true),
                ],
                false,
            ),
        ];
        for (number, (history, due)) in (1..).zip(cases) {
            for (days, correct) in history {
                let sql = format!(
                    "INSERT INTO answers (user_id, item_id, correct, created_at)
                    SELECT {}, id, {correct}, now() - interval '{days} days'
                    FROM items WHERE key = 'ahs-2026-pt1-{number:02}'",
                    user.id
                );
                ctx.db.execute_unprepared(&sql).await.unwrap();
            }
            let found = repeats(&ctx, &user).await.iter().any(|(n, _)| *n == number);
            assert_eq!(found, due, "{history:?}");
        }
        assert_eq!(repeats(&ctx, &user).await.len(), 6);
    })
    .await;
}

#[tokio::test]
async fn the_daily_set_stays_the_same_all_day() {
    with_app(|mut request, ctx| async move {
        let user = setup(&mut request, &ctx).await;
        let sql = format!(
            "INSERT INTO answers (user_id, item_id, correct, created_at)
            SELECT {}, i.id, false, now() - interval '3 days' - t.number * interval '1 day'
            FROM items i JOIN tasks t ON t.id = i.task_id WHERE t.key LIKE 'ahs-2026-pt1-%' AND t.number <= 24",
            user.id
        );
        ctx.db.execute_unprepared(&sql).await.unwrap();
        // Those waiting longest come first.
        let before = repeats(&ctx, &user).await;
        assert_eq!(before, (15..=24).map(|n| (n, None)).collect::<Vec<_>>());
        let home = request.get("/").await.text();
        assert!(home.contains("10 Fragen zum Wiederholen") && home.contains("ahs-2026-pt1-15?set=repeat"));

        answer(&request, "ahs-2026-pt1-20/answer?set=repeat", &[("1", "0,2448")]).await;
        let after = repeats(&ctx, &user).await;
        assert_eq!(after.len(), 10);
        assert_eq!(after[5], (20, Some(true)));
        assert!(request.get("/").await.text().contains("1 von 10 geschafft"));
        let page = request.get("/tasks/ahs-2026-pt1-20?set=repeat").await.text();
        assert!(page.contains("6 von 10") && page.contains("Heute wiederholen"));

        // What is not in the set leads to the exam, and an answer still counts.
        let res = request.get("/tasks/ahs-2026-pt1-01?set=repeat").await;
        assert_eq!(res.header("location"), "/tasks/ahs-2026-pt1-01");
        ctx.db
            .execute_unprepared("DELETE FROM answers WHERE created_at < now() - interval '1 day'")
            .await
            .unwrap();
        // Midnight: the set is empty, the open page can still be sent off.
        age_answers(&ctx).await;
        answer(&request, "ahs-2026-pt1-20/answer?set=repeat", &[("1", "0,2448")]).await;
        assert!(!request.get("/").await.text().contains("/answered/repeat"));
    })
    .await;
}

#[tokio::test]
async fn persistence_earns_achievements() {
    with_app(|_, ctx| async move {
        import(&ctx.db, false).await.unwrap();
        let last = items::Model::find_active_by_key(&ctx.db, QUESTION).await.unwrap();
        // `answers` lists (item, right, days ago); the last answer is given for real.
        let earned = async |email: &str, given: &str, last_correct: bool| {
            let user = register_user(&ctx, email, "student").await;
            let sql = format!(
                "INSERT INTO answers (user_id, item_id, correct, created_at)
                SELECT {}, id, correct, now() - days * interval '1 day'
                FROM ({given}) x (id, correct, days) ORDER BY days DESC",
                user.id
            );
            ctx.db.execute_unprepared(&sql).await.unwrap();
            answers::Model::record(&ctx.db, &user, &last, last_correct).await.unwrap();
            user_achievements::Model::names(&ctx.db, user.id).await.unwrap()
        };
        let has = |names: &[String], name: &str| names.iter().any(|n| n == name);
        // Other questions than the last one
        let some = |n: i32| {
            format!("(SELECT id FROM items WHERE active AND key <> '{QUESTION}' ORDER BY id LIMIT {n}) i")
        };

        let twice = |n, first: &str, second: &str, gap: i32| {
            format!(
                "SELECT i.id, v.* FROM {}, (VALUES ({first}, {}), ({second}, 1)) v",
                some(n),
                gap + 1
            )
        };
        let names = earned("a@example.com", &twice(10, "false", "true", 1), false).await;
        assert!(has(&names, "second-try"));
        let names = earned("b@example.com", &twice(9, "false", "true", 1), false).await;
        assert!(!has(&names, "second-try"));
        // First right, then wrong is no recovery.
        let names = earned("c@example.com", &twice(12, "true", "false", 1), false).await;
        assert!(!has(&names, "second-try"));

        let names = earned("d@example.com", &twice(25, "true", "true", 90), false).await;
        assert!(has(&names, "elephant"));
        let names = earned("e@example.com", &twice(25, "true", "true", 89), false).await;
        assert!(!has(&names, "elephant"));
        let names = earned("f@example.com", &twice(25, "false", "true", 95), false).await;
        assert!(!has(&names, "elephant"), "not still, but at last");

        let weeks = |n: i32| {
            format!("SELECT i.id, false, w * 7 FROM {}, generate_series(1, {n}) w", some(1))
        };
        assert!(has(&earned("g@example.com", &weeks(9), false).await, "continuous"));
        assert!(!has(&earned("h@example.com", &weeks(8), false).await, "continuous"));

        // One question of every topic but that of the last answer
        let topics = |but: &str| {
            format!(
                "SELECT min(i.id), true, 3 FROM items i JOIN topics p ON p.id = i.topic_id
                WHERE i.active AND p.school = 'ahs' AND p.id <> {} {but} GROUP BY p.id",
                last.topic_id
            )
        };
        assert!(has(&earned("i@example.com", &topics(""), true).await, "domain"));
        assert!(!has(&earned("j@example.com", &topics(""), false).await, "domain"));
        let but = "AND p.id <> (SELECT max(topic_id) FROM items JOIN topics ON topics.id = topic_id WHERE active AND school = 'ahs')";
        assert!(!has(&earned("k@example.com", &topics(but), true).await, "domain"));
    })
    .await;
}
