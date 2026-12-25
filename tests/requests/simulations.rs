use axum::http::StatusCode;
use loco_rs::{app::AppContext, TestServer};
use matheworkout::{
    content::Answer,
    models::{
        answers, exams, items,
        simulations::{self, Entry, Judgement},
        user_achievements, users,
    },
    tasks::content_import::import,
};
use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, PaginatorTrait, QueryFilter};

use super::{post, register_user, visit, with_app};

const EXAM: &str = "2026-pt1";

async fn sign_in(request: &TestServer, user: &users::Model) {
    let form = [
        ("email", user.email.as_str()),
        ("password", "sehr-geheim-1"),
    ];
    post(request, "/login", &form).await;
}

/// A signed-in student who has just begun.
async fn begin(request: &TestServer, ctx: &AppContext) -> (users::Model, simulations::Model) {
    import(&ctx.db, false).await.unwrap();
    let student = register_user(ctx, "student@example.com", "student").await;
    sign_in(request, &student).await;
    visit(request, "/simulations").await;
    post(request, "/simulations", &[("exam", EXAM), ("timed", "1")]).await;
    (student, running(ctx).await)
}

async fn running(ctx: &AppContext) -> simulations::Model {
    let all = simulations::Entity::find().all(&ctx.db).await.unwrap();
    all.into_iter().max_by_key(|s| s.id).expect("a simulation")
}

async fn names(ctx: &AppContext, user: &users::Model) -> Vec<String> {
    let names = user_achievements::Model::names(&ctx.db, user.id).await;
    names.unwrap()
}

/// The form fields of the right answer.
fn right_answer(entry: &Entry) -> Vec<(String, String)> {
    let row = entry.row.id;
    let numbered = |values: Vec<String>| {
        let fields = (1..).zip(values);
        fields.map(|(n, v)| (format!("{row}.{n}"), v)).collect()
    };
    match &entry.item.answer {
        Answer::Choice { correct, .. } => correct
            .iter()
            .map(|n| (format!("{row}.choice"), n.to_string()))
            .collect(),
        Answer::Gaps { correct, .. } | Answer::Match { correct, .. } => {
            numbered(correct.iter().map(ToString::to_string).collect())
        }
        Answer::Number { correct, .. } => {
            numbered(correct.iter().map(|r| r.min.to_string()).collect())
        }
        Answer::SelfAssessed => vec![],
    }
}

async fn send(request: &TestServer, path: &str, form: &[(String, String)]) -> StatusCode {
    request.post(path).form(&form).await.status_code()
}

#[tokio::test]
async fn a_whole_exam_is_graded_at_the_end() {
    with_app(|request, ctx| async move {
        let (student, simulation) = begin(&request, &ctx).await;
        let base = format!("/simulations/{}", simulation.id);
        assert!(visit(&request, "/").await.contains("Matura fortsetzen"));

        // Everything right, except that task 1 stays empty.
        let tasks = simulation.tasks(&ctx.db).await.unwrap();
        assert_eq!(tasks.len(), 28);
        for (task, entries) in &tasks {
            let path = format!("{base}/{}", task.number);
            let page = visit(&request, &path).await;
            assert!(!page.contains("<strong>Lösung"), "{path}");
            assert!(!page.contains("is-correct"), "{path}");
            if task.number > 1 {
                let mut form: Vec<_> = entries.iter().flat_map(right_answer).collect();
                form.push(("autosave".into(), "1".into()));
                assert_eq!(send(&request, &path, &form).await, StatusCode::NO_CONTENT);
            }
        }
        // Nothing counts before it is handed in.
        let count = || async { answers::Entity::find().count(&ctx.db).await.unwrap() };
        assert_eq!(count().await, 0);
        let page = visit(&request, &base).await;
        assert!(page.contains("Abgeben und auswerten") && page.contains(">offen<"));

        post(&request, &format!("{base}/finish"), &[]).await;
        let on_paper: Vec<_> = tasks
            .iter()
            .flat_map(|(_, entries)| entries)
            .filter(|e| e.is_self_assessed())
            .collect();
        let page = visit(&request, &base).await;
        assert!(page.contains("Was hast du auf Papier gelöst?"));
        assert!(page.contains("<strong>Lösung"));
        assert_eq!(count().await, 40 - 1 - on_paper.len() as u64);
        // Handing in again changes nothing, and it is too late for answers.
        post(&request, &format!("{base}/finish"), &[]).await;
        let late = [("go".to_string(), "2".to_string())];
        assert!(send(&request, &format!("{base}/1"), &late)
            .await
            .is_redirection());
        assert_eq!(count().await, 40 - 1 - on_paper.len() as u64);

        // All on paper right but the first, which was not done.
        let rows: Vec<_> = on_paper.iter().map(|e| e.row.id.to_string()).collect();
        let mut verdicts: Vec<_> = rows.iter().map(|row| (row.as_str(), "right")).collect();
        verdicts[0].1 = "skipped";
        post(&request, &format!("{base}/judge"), &verdicts).await;
        let lost_in_part_1 = on_paper[0].model.key.len() == "ahs-2026-pt1-01".len();
        let done = simulations::Model::find_owned(&ctx.db, &student, simulation.id)
            .await
            .unwrap();
        assert_eq!(done.max_points, Some(36));
        assert_eq!(done.points, Some(if lost_in_part_1 { 34 } else { 35 }));
        assert_eq!(done.grade, Some(1));
        assert_eq!(count().await, 38);
        let page = visit(&request, &base).await;
        assert!(page.contains("Sehr gut") && page.contains("Nicht beantwortet"));
        assert!(visit(&request, "/simulations").await.contains("Sehr gut"));
        let earned = names(&ctx, &student).await;
        for name in ["rehearsal", "ripe", "honours"] {
            assert!(earned.iter().any(|n| n == name), "{name}: {earned:?}");
        }

        // Verdicts count once.
        post(
            &request,
            &format!("{base}/judge"),
            &[(rows[1].as_str(), "wrong")],
        )
        .await;
        assert_eq!(count().await, 38);

        let export = visit(&request, "/account/export").await;
        assert!(export.contains("\"exam\": \"ahs-2026-pt1\""));
        post(&request, "/account/statistics/delete", &[]).await;
        let left = simulations::Entity::find().count(&ctx.db).await.unwrap();
        assert_eq!(left, 0);
    })
    .await;
}

#[tokio::test]
async fn the_time_limit_holds() {
    with_app(|request, ctx| async move {
        let (_, simulation) = begin(&request, &ctx).await;
        let base = format!("/simulations/{}", simulation.id);
        let left = simulation.seconds_left().unwrap();
        assert!((269 * 60..=270 * 60).contains(&left), "{left}");
        let tasks = simulation.tasks(&ctx.db).await.unwrap();
        let (task, entries) = tasks
            .iter()
            .find(|(_, e)| !e[0].is_self_assessed())
            .unwrap();
        let path = format!("{base}/{}", task.number);
        let end = async |sql: &str| {
            let sql = format!("UPDATE simulations SET ends_at = now() - interval '{sql}'");
            ctx.db.execute_unprepared(&sql).await.unwrap();
        };
        // What the clock sends off at the end still arrives.
        end("10 seconds").await;
        let mut form = right_answer(&entries[0]);
        form.push(("autosave".into(), "1".into()));
        assert_eq!(send(&request, &path, &form).await, StatusCode::NO_CONTENT);
        end("2 minutes").await;
        assert!(send(&request, &path, &form).await.is_redirection());
        assert!(request.get(&path).await.status_code().is_redirection());

        // The list hands it in, even when the student never opens it again.
        assert!(running(&ctx).await.finished_at.is_none());
        assert!(visit(&request, "/simulations")
            .await
            .contains("Noch selbst bewerten"));
        assert!(running(&ctx).await.finished_at.is_some());
        assert_eq!(answers::Entity::find().count(&ctx.db).await.unwrap(), 1);
    })
    .await;
}

#[tokio::test]
async fn there_is_one_at_a_time_and_it_is_private() {
    with_app(|request, ctx| async move {
        let (student, simulation) = begin(&request, &ctx).await;
        let base = format!("/simulations/{}", simulation.id);
        let count = || async { simulations::Entity::find().count(&ctx.db).await.unwrap() };
        post(&request, "/simulations", &[("exam", EXAM)]).await;
        assert_eq!(count().await, 1);

        // Fields of other exams and nonsense are ignored.
        let form = [("999999.1", "x"), ("abc", "x"), ("go", "2")];
        post(&request, &format!("{base}/1"), &form).await;

        let other = register_user(&ctx, "other@example.com", "teacher").await;
        sign_in(&request, &other).await;
        for path in [base.clone(), format!("{base}/1")] {
            let status = request.get(&path).await.status_code();
            assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        }
        for action in ["1", "finish", "judge", "delete"] {
            let path = format!("{base}/{action}");
            assert_eq!(
                send(&request, &path, &[]).await,
                StatusCode::NOT_FOUND,
                "{path}"
            );
        }

        sign_in(&request, &student).await;
        post(&request, &format!("{base}/delete"), &[]).await;
        assert_eq!(count().await, 0);

        // Without a time limit, and without a grade when a question is missing.
        ctx.db
            .execute_unprepared("UPDATE items SET active = false WHERE key = 'ahs-2026-pt1-01'")
            .await
            .unwrap();
        post(&request, "/simulations", &[("exam", EXAM)]).await;
        let simulation = running(&ctx).await;
        assert!(simulation.seconds_left().is_none());
        simulation.finish(&ctx.db, &student).await.unwrap();
        let paper = items::Entity::find()
            .filter(items::Column::Kind.eq("self_assessed"))
            .all(&ctx.db)
            .await
            .unwrap();
        assert!(!paper.is_empty());
        let tasks = simulation.tasks(&ctx.db).await.unwrap();
        let judgements = tasks
            .iter()
            .flat_map(|(_, entries)| entries)
            .map(|e| (e.row.id, Judgement::Skipped))
            .collect();
        simulation
            .judge(&ctx.db, &student, &judgements)
            .await
            .unwrap();
        let done = running(&ctx).await;
        assert_eq!(
            (done.points, done.max_points, done.grade),
            (Some(0), Some(35), None)
        );
        let page = visit(&request, &format!("/simulations/{}", done.id)).await;
        assert!(page.contains("Hier fehlen Fragen"));
        // Nothing was worked on, so nothing counts as wrong.
        assert_eq!(answers::Entity::find().count(&ctx.db).await.unwrap(), 0);
    })
    .await;
}

/// Does a whole exam without answering anything in the form. All questions are
/// made self-assessed, so that the verdicts alone decide.
async fn sit(ctx: &AppContext, user: &users::Model, exam: &str, right: usize, skipped: usize) {
    let exam = exams::Model::find_by_name(&ctx.db, "ahs", exam)
        .await
        .unwrap();
    let run = simulations::Model::start(&ctx.db, user, &exam, false, None)
        .await
        .unwrap();
    run.finish(&ctx.db, user).await.unwrap();
    let tasks = run.tasks(&ctx.db).await.unwrap();
    let judgements = tasks
        .iter()
        .flat_map(|(_, entries)| entries)
        .enumerate()
        .map(|(i, e)| {
            let judgement = if i < right {
                Judgement::Right
            } else if i < 40 - skipped {
                Judgement::Wrong
            } else {
                Judgement::Skipped
            };
            (e.row.id, judgement)
        })
        .collect();
    run.judge(&ctx.db, user, &judgements).await.unwrap();
}

#[tokio::test]
async fn exams_earn_achievements() {
    with_app(|_, ctx| async move {
        import(&ctx.db, false).await.unwrap();
        ctx.db
            .execute_unprepared(
                "UPDATE items SET kind = 'self_assessed',
                    content = content || '{\"answer\": {\"type\": \"self_assessed\"}, \"solution\": \"x\"}'
                WHERE key LIKE 'ahs-202%'",
            )
            .await
            .unwrap();
        let has = async |user: &users::Model, name: &str| {
            names(&ctx, user).await.iter().any(|n| n == name)
        };
        let ada = register_user(&ctx, "ada@example.com", "student").await;
        // Hardly tried; the pass mark exactly; better, but the same exam; then two more.
        sit(&ctx, &ada, "2026-pt1", 5, 35).await;
        assert!(!has(&ada, "rehearsal").await);
        sit(&ctx, &ada, "2025-pt1", 17, 0).await;
        assert!(has(&ada, "rehearsal").await && has(&ada, "landing").await);
        assert!(!has(&ada, "ripe").await, "without the time limit");
        sit(&ctx, &ada, "2026-pt1", 20, 0).await;
        assert!(!has(&ada, "increasing").await, "only two different exams");
        sit(&ctx, &ada, "2024-pt1", 23, 0).await;
        assert!(has(&ada, "increasing").await);

        let eva = register_user(&ctx, "eva@example.com", "student").await;
        for (exam, right) in [("2026-pt1", 5), ("2025-pt1", 6), ("2024-pt1", 6)] {
            sit(&ctx, &eva, exam, right, 0).await;
        }
        assert!(!has(&eva, "increasing").await, "the same is not better");
        assert!(!has(&eva, "landing").await && !has(&eva, "honours").await);
    })
    .await;
}
