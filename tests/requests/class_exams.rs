use axum::http::StatusCode;
use loco_rs::{app::AppContext, TestServer};
use matheworkout::{
    models::{
        answers, class_exams, learning_groups,
        simulations::{self, Judgement},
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

/// First and last day, counted from today.
async fn set_period(ctx: &AppContext, first: i32, last: i32) {
    let today = "(now() AT TIME ZONE 'Europe/Vienna')::date";
    let sql =
        format!("UPDATE class_exams SET starts_on = {today} + {first}, due_on = {today} + {last}");
    ctx.db.execute_unprepared(&sql).await.unwrap();
}

/// A signed-in teacher with an exam for a class of two.
async fn setup(
    request: &TestServer,
    ctx: &AppContext,
) -> (users::Model, [users::Model; 2], class_exams::Model) {
    import(&ctx.db, false).await.unwrap();
    let teacher = register_user(ctx, "teacher@example.com", "teacher").await;
    let students = [
        register_user(ctx, "one@example.com", "student").await,
        register_user(ctx, "two@example.com", "student").await,
    ];
    let group = learning_groups::Model::create(&ctx.db, &teacher, "8B")
        .await
        .unwrap();
    for student in &students {
        group.add_member(&ctx.db, student.id).await.unwrap();
    }
    sign_in(request, &teacher).await;
    let group_id = group.id.to_string();
    let form = visit(request, &format!("/class-exams/new?group={group_id}")).await;
    assert!(form.contains("2026-pt1"));
    let form = |starts, due, exam| {
        [
            ("group", group_id.clone()),
            ("exam", exam),
            ("starts_on", starts),
            ("due_on", due),
            ("timed", "1".to_string()),
        ]
    };
    let count = || async { class_exams::Entity::find().count(&ctx.db).await.unwrap() };
    let bad = form("2026-02-02".into(), "2026-02-01".into(), "2026-pt1".into());
    request.post("/class-exams").form(&bad).await;
    assert_eq!(count().await, 0);
    let good = form("2020-01-01".into(), "2099-01-01".into(), "2026-pt1".into());
    request.post("/class-exams").form(&good).await;
    assert_eq!(count().await, 1);
    let found = class_exams::Entity::find().one(&ctx.db).await.unwrap();
    (teacher, students, found.unwrap())
}

#[tokio::test]
async fn a_class_takes_an_exam() {
    with_app(|request, ctx| async move {
        let (teacher, [one, _], exam) = setup(&request, &ctx).await;
        let path = format!("/class-exams/{}", exam.id);
        let start = format!("{path}/start");
        let page = visit(&request, &path).await;
        assert_eq!(page.matches("noch nicht begonnen").count(), 2);
        let group = format!("/groups/{}", exam.learning_group_id);
        assert!(visit(&request, &group).await.contains("0 von 2"));

        sign_in(&request, &one).await;
        for page in ["/", "/simulations"] {
            assert!(visit(&request, page).await.contains(&start), "{page}");
        }
        post(&request, &start, &[]).await;
        let own = simulations::Model::of_class_exam(&ctx.db, &one, exam.id)
            .await
            .unwrap()
            .expect("begun");
        assert!(own.seconds_left().is_some());
        // Again leads to the same one, and there is no way to get rid of it.
        post(&request, &start, &[]).await;
        let here = format!("/simulations/{}", own.id);
        assert!(!visit(&request, &here).await.contains("Abbrechen"));
        post(&request, &format!("{here}/delete"), &[]).await;
        post(&request, "/account/statistics/delete", &[]).await;
        assert_eq!(simulations::Entity::find().count(&ctx.db).await.unwrap(), 1);

        sign_in(&request, &teacher).await;
        assert!(visit(&request, &path).await.contains("arbeitet noch"));
        // The time runs out and the student never comes back; the teacher sees it anyway.
        ctx.db
            .execute_unprepared("UPDATE simulations SET ends_at = now() - interval '2 minutes'")
            .await
            .unwrap();
        assert!(visit(&request, &path)
            .await
            .contains("bewertet die Aufgaben"));

        let tasks = own.tasks(&ctx.db).await.unwrap();
        let judgements = tasks
            .iter()
            .flat_map(|(_, entries)| entries)
            .map(|e| (e.row.id, Judgement::Right))
            .collect();
        let own = simulations::Model::find_owned(&ctx.db, &one, own.id)
            .await
            .unwrap();
        own.judge(&ctx.db, &one, &judgements).await.unwrap();
        let own = simulations::Model::find_owned(&ctx.db, &one, own.id)
            .await
            .unwrap();
        let points = own.points.expect("a result");
        assert!(points > 0);
        let page = visit(&request, &path).await;
        for text in [
            format!("{points} von 36"),
            format!("{points},0"),
            "Nicht genügend".to_string(),
            "Schwächste Themen".to_string(),
            "Antworten falsch".to_string(),
            "100&nbsp;%".to_string(),
        ] {
            assert!(page.contains(&text), "{text}");
        }
        assert!(visit(&request, &group).await.contains("1 von 2"));

        // Done: gone from the start page, still in the student's list.
        sign_in(&request, &one).await;
        assert!(!visit(&request, "/")
            .await
            .contains("Probematura deiner Klasse"));
        assert!(visit(&request, "/simulations").await.contains(&here));

        // Whoever leaves the class takes the result along.
        post(&request, &format!("{group}/leave"), &[]).await;
        sign_in(&request, &teacher).await;
        let page = visit(&request, &path).await;
        assert!(!page.contains("von 36") && !page.contains("Schwächste Themen"));

        // Deleting it leaves the student's own result.
        post(&request, &format!("{path}/delete"), &[]).await;
        let own = simulations::Model::find_owned(&ctx.db, &one, own.id)
            .await
            .unwrap();
        assert_eq!((own.class_exam_id, own.points), (None, Some(points)));
        assert!(answers::Entity::find().count(&ctx.db).await.unwrap() > 0);
    })
    .await;
}

#[tokio::test]
async fn only_the_class_and_only_in_time() {
    with_app(|request, ctx| async move {
        let (_, [one, two], exam) = setup(&request, &ctx).await;
        let path = format!("/class-exams/{}", exam.id);
        let start = format!("{path}/start");
        let begun = || async { simulations::Entity::find().count(&ctx.db).await.unwrap() };
        let refused = async || {
            let status = request.post(&start).await.status_code();
            assert_eq!(status, StatusCode::NOT_FOUND);
            assert!(!visit(&request, "/").await.contains(&start));
        };

        let period = [("starts_on", "2020-01-01"), ("due_on", "2020-01-02")];
        post(&request, &path, &period).await;
        assert!(visit(&request, &path).await.contains("02.01.2020"));

        let other = register_user(&ctx, "other@example.com", "teacher").await;
        sign_in(&request, &other).await;
        set_period(&ctx, 0, 0).await;
        refused().await;
        assert_eq!(
            request.get(&path).await.status_code(),
            StatusCode::NOT_FOUND
        );
        for path in [path.clone(), format!("{path}/delete")] {
            let status = request.post(&path).form(&period).await.status_code();
            assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        }
        let group = exam.learning_group_id;
        let new = format!("/class-exams/new?group={group}");
        assert_eq!(request.get(&new).await.status_code(), StatusCode::NOT_FOUND);

        sign_in(&request, &one).await;
        for path in [path.clone(), new] {
            assert_eq!(
                request.get(&path).await.status_code(),
                StatusCode::FORBIDDEN
            );
        }
        set_period(&ctx, 1, 2).await;
        refused().await;
        set_period(&ctx, -2, -1).await;
        refused().await;
        assert_eq!(begun().await, 0);
        set_period(&ctx, 0, 0).await;
        post(&request, &start, &[]).await;
        assert_eq!(begun().await, 1);
        // Whoever began can go on after the last day.
        set_period(&ctx, -2, -1).await;
        assert!(visit(&request, "/").await.contains("Fortsetzen"));

        // Another one in Matura mode has to be handed in first.
        sign_in(&request, &two).await;
        set_period(&ctx, 0, 0).await;
        post(&request, "/simulations", &[("exam", "2025-pt1")]).await;
        assert_eq!(begun().await, 2);
        post(&request, &start, &[]).await;
        assert_eq!(begun().await, 2);
        assert!(visit(&request, "/simulations")
            .await
            .contains("noch eine Matura offen"));
    })
    .await;
}
