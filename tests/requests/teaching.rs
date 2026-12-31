use axum::http::StatusCode;
use loco_rs::{app::AppContext, prelude::IntoActiveModel, TestServer};
use matheworkout::{
    models::{
        answers, assignment_items, assignments, attempts, group_members, items, learning_groups,
        users,
    },
    tasks::content_import::import,
};
use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, PaginatorTrait, QueryFilter};

use super::{post, register_user, visit, with_app};

const QUESTION: &str = "ahs-2026-pt1-20";

async fn group(ctx: &AppContext) -> learning_groups::Model {
    let found = learning_groups::Entity::find().one(&ctx.db).await;
    found.unwrap().expect("a class")
}

async fn assignment(ctx: &AppContext) -> assignments::Model {
    let found = assignments::Entity::find().one(&ctx.db).await;
    found.unwrap().expect("an assignment")
}

/// A teacher with a class and an assignment that has one question.
/// The teacher is signed in.
async fn setup(request: &TestServer, ctx: &AppContext) -> (users::Model, items::Model) {
    import(&ctx.db, false).await.unwrap();
    let teacher = register_user(ctx, "teacher@example.com", "teacher").await;
    sign_in_as(request, &teacher).await;
    post(request, "/groups", &[("name", "7A")]).await;
    let group_id = group(ctx).await.id.to_string();
    let form = [
        ("name", "Übung"),
        ("starts_on", "2020-01-01"),
        ("due_on", "2099-01-01"),
        ("group", group_id.as_str()),
    ];
    post(request, "/assignments", &form).await;
    let item = items::Model::find_active_by_key(&ctx.db, QUESTION)
        .await
        .unwrap();
    let (id, item_id) = (assignment(ctx).await.id.to_string(), item.id.to_string());
    let form = [("assignment", id.as_str()), ("item", item_id.as_str())];
    post(request, "/assignments/add", &form).await;
    // Adding it again changes nothing.
    post(request, "/assignments/add", &form).await;
    let count = assignment_items::Entity::find().count(&ctx.db).await;
    assert_eq!(count.unwrap(), 1);
    (teacher, item)
}

/// Signs in through the form, so that switching users works in one test.
async fn sign_in_as(request: &TestServer, user: &users::Model) {
    let form = [
        ("email", user.email.as_str()),
        ("password", "sehr-geheim-1"),
    ];
    post(request, "/login", &form).await;
}

#[tokio::test]
async fn students_join_practise_and_are_evaluated() {
    with_app(|request, ctx| async move {
        let (teacher, _) = setup(&request, &ctx).await;
        let id = assignment(&ctx).await.id;
        let set = format!("/tasks/{QUESTION}?set=assignment-{id}");
        let student = register_user(&ctx, "student@example.com", "student").await;
        sign_in_as(&request, &student).await;

        // Before joining the assignment stays closed.
        assert_eq!(request.get(&set).await.status_code(), StatusCode::NOT_FOUND);
        assert!(!visit(&request, "/assignments").await.contains("Übung"));

        let join = format!("/join/{}", group(&ctx).await.join_token);
        assert!(visit(&request, &join).await.contains("7A"));
        // Looking at the link does not join yet.
        let members = || async { group_members::Entity::find().count(&ctx.db).await.unwrap() };
        assert_eq!(members().await, 0);
        post(&request, &join, &[]).await;
        post(&request, &join, &[]).await;
        assert_eq!(members().await, 1);

        assert!(visit(&request, "/").await.contains("Übung"));
        assert!(visit(&request, &format!("/assignments/{id}"))
            .await
            .contains(QUESTION));
        assert_eq!(request.get(&set).await.status_code(), StatusCode::OK);
        let answer = format!("/items/{QUESTION}/answer?set=assignment-{id}");
        let res = request.post(&answer).form(&[("1", "0,2448")]).await;
        assert_eq!(res.status_code(), StatusCode::OK);

        sign_in_as(&request, &teacher).await;
        let page = visit(&request, &format!("/assignments/{id}/edit")).await;
        assert!(page.contains("1 von 1"));
        assert!(page.contains("data-share-text=\"Hier ist eure Mathe-Hausübung „Übung“:\""));
        assert!(page.contains("data-share-text=\"Hier ist meine Hausübung „Übung“ auf"));
        let group_page = format!("/groups/{}", group(&ctx).await.id);
        assert!(visit(&request, &group_page)
            .await
            .contains("data-share-text=\"Tritt meiner Klasse „7A“"));
        let csv = visit(&request, &format!("/assignments/{id}/results.csv")).await;
        assert!(csv.contains("Lovelace Ada;RICHTIG"), "{csv}");
    })
    .await;
}

#[tokio::test]
async fn students_cannot_open_teacher_or_admin_pages() {
    with_app(|request, ctx| async move {
        setup(&request, &ctx).await;
        let id = assignment(&ctx).await.id;
        let group_id = group(&ctx).await.id;
        let token = assignment(&ctx).await.share_token;
        let student = register_user(&ctx, "student@example.com", "student").await;
        sign_in_as(&request, &student).await;
        for path in [
            "/groups".to_string(),
            "/groups/import".to_string(),
            format!("/groups/{group_id}"),
            "/assignments/new".to_string(),
            format!("/assignments/{id}/edit"),
            format!("/assignments/{id}/results.csv"),
            format!("/share/{token}"),
            format!("/print?assignment={id}"),
            "/print?exam=1".to_string(),
            "/admin/users".to_string(),
            "/admin/groups".to_string(),
            "/admin/questions".to_string(),
        ] {
            let status = request.get(&path).await.status_code();
            assert_eq!(status, StatusCode::FORBIDDEN, "{path}");
        }
        for path in [
            "/groups".to_string(),
            format!("/groups/{group_id}/delete"),
            format!("/assignments/{id}/delete"),
            format!("/admin/users/{}/role", student.id),
        ] {
            let form = [("name", "x"), ("role", "admin")];
            let status = request.post(&path).form(&form).await.status_code();
            assert_eq!(status, StatusCode::FORBIDDEN, "{path}");
        }
    })
    .await;
}

#[tokio::test]
async fn teachers_cannot_touch_what_belongs_to_others() {
    with_app(|request, ctx| async move {
        let (_, item) = setup(&request, &ctx).await;
        let (a, g) = (assignment(&ctx).await, group(&ctx).await);
        let other = register_user(&ctx, "other@example.com", "teacher").await;
        sign_in_as(&request, &other).await;
        for path in [
            format!("/groups/{}", g.id),
            format!("/assignments/{}/edit", a.id),
            format!("/assignments/{}/results.csv", a.id),
            format!("/print?assignment={}", a.id),
        ] {
            let status = request.get(&path).await.status_code();
            assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        }
        let (a_id, g_id, i_id) = (a.id.to_string(), g.id.to_string(), item.id.to_string());
        let form = [
            ("name", "geklaut"),
            ("starts_on", "2020-01-01"),
            ("due_on", "2099-01-01"),
            ("group", g_id.as_str()),
            ("assignment", a_id.as_str()),
            ("item", i_id.as_str()),
        ];
        for path in [
            format!("/groups/{g_id}"),
            format!("/groups/{g_id}/delete"),
            format!("/groups/{g_id}/renew-link"),
            format!("/groups/{g_id}/members/1/remove"),
            format!("/assignments/{a_id}"),
            format!("/assignments/{a_id}/delete"),
            format!("/assignments/{a_id}/duplicate"),
            format!("/assignments/{a_id}/renew-link"),
            format!("/assignments/{a_id}/items/{i_id}/remove"),
            format!("/assignments/{a_id}/items/{i_id}/swap"),
            "/assignments/add".to_string(),
            // An own assignment for the class of someone else
            "/assignments".to_string(),
        ] {
            let status = request.post(&path).form(&form).await.status_code();
            assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        }
        assert_eq!(assignment(&ctx).await, a);
        assert_eq!(group(&ctx).await, g);
        let count = assignment_items::Entity::find().count(&ctx.db).await;
        assert_eq!(count.unwrap(), 1);
    })
    .await;
}

#[tokio::test]
async fn renewing_a_link_replaces_the_old_one() {
    with_app(|request, ctx| async move {
        let (teacher, _) = setup(&request, &ctx).await;
        let (a, g) = (assignment(&ctx).await, group(&ctx).await);
        let student = register_user(&ctx, "student@example.com", "student").await;
        let old_join = format!("/join/{}", g.join_token);
        sign_in_as(&request, &student).await;
        post(&request, &old_join, &[]).await;

        sign_in_as(&request, &teacher).await;
        post(&request, &format!("/groups/{}/renew-link", g.id), &[]).await;
        post(&request, &format!("/assignments/{}/renew-link", a.id), &[]).await;
        let new_join = format!("/join/{}", group(&ctx).await.join_token);
        let new_share = format!("/share/{}", assignment(&ctx).await.share_token);
        let page = visit(&request, &format!("/groups/{}", g.id)).await;
        assert!(page.contains(&new_join) && !page.contains(&old_join));
        let page = visit(&request, &format!("/assignments/{}/edit", a.id)).await;
        assert!(page.contains(&new_share) && !page.contains(&a.share_token));
        // Whoever joined before stays.
        let members = group_members::Entity::find().count(&ctx.db).await;
        assert_eq!(members.unwrap(), 1);

        let other = register_user(&ctx, "other@example.com", "teacher").await;
        sign_in_as(&request, &other).await;
        for path in [old_join, format!("/share/{}", a.share_token)] {
            let status = request.post(&path).await.status_code();
            assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        }
        assert!(visit(&request, &new_join).await.contains("7A"));
        assert!(visit(&request, &new_share).await.contains("einer Frage"));
    })
    .await;
}

#[tokio::test]
async fn sharing_makes_an_independent_copy() {
    with_app(|request, ctx| async move {
        setup(&request, &ctx).await;
        let original = assignment(&ctx).await;
        post(
            &request,
            &format!("/assignments/{}/duplicate", original.id),
            &[],
        )
        .await;
        let other = register_user(&ctx, "other@example.com", "teacher").await;
        let share = format!("/share/{}", original.share_token);
        post(&request, "/logout", &[]).await;
        let preview = visit(&request, &format!("/login?return_to={share}")).await;
        assert!(preview.contains("content=\"Hausübung „Übung“ zum Kopieren\""));
        sign_in_as(&request, &other).await;
        assert!(visit(&request, &share).await.contains("einer Frage"));
        post(&request, &share, &[]).await;

        let all = assignments::Entity::find().all(&ctx.db).await.unwrap();
        assert_eq!(all.len(), 3);
        let tokens: std::collections::HashSet<_> = all.iter().map(|a| &a.share_token).collect();
        assert_eq!(tokens.len(), 3);
        let copy = all.iter().find(|a| a.user_id == other.id).unwrap();
        assert_eq!(copy.learning_group_id, None);
        let duplicate = all.iter().find(|a| a.name == "Übung (Duplikat)").unwrap();
        assert_eq!(duplicate.learning_group_id, original.learning_group_id);
        for a in [copy, duplicate] {
            let count = assignment_items::Entity::find()
                .filter(assignment_items::Column::AssignmentId.eq(a.id))
                .count(&ctx.db)
                .await;
            assert_eq!(count.unwrap(), 1);
        }
    })
    .await;
}

#[tokio::test]
async fn wrong_dates_are_refused_and_deleting_a_class_keeps_the_assignment() {
    with_app(|request, ctx| async move {
        setup(&request, &ctx).await;
        let before = assignment(&ctx).await;
        let form = [
            ("name", "Neu"),
            ("starts_on", "2030-01-02"),
            ("due_on", "2030-01-01"),
            ("group", ""),
        ];
        let page = request.post("/assignments").form(&form).await.text();
        assert!(page.contains("nicht vor dem Beginn"));
        post(&request, &format!("/assignments/{}", before.id), &form).await;
        assert_eq!(assignment(&ctx).await, before);

        post(
            &request,
            &format!("/groups/{}/delete", group(&ctx).await.id),
            &[],
        )
        .await;
        assert_eq!(assignment(&ctx).await.learning_group_id, None);
    })
    .await;
}

#[tokio::test]
async fn print_view_shows_solutions_only_on_request() {
    with_app(|request, ctx| async move {
        setup(&request, &ctx).await;
        let id = assignment(&ctx).await.id;
        for path in [
            format!("/print?assignment={id}"),
            "/print?exam=1".to_string(),
            "/print?exam=2".to_string(),
            "/print?exam=3".to_string(),
        ] {
            let plain = visit(&request, &path).await;
            assert!(plain.contains("print-task"), "{path}");
            assert!(!plain.contains("is-correct"), "{path}");
            assert!(!plain.contains("class=\"solution\""), "{path}");
            let solved = visit(&request, &format!("{path}&solutions=true")).await;
            assert_ne!(plain.len(), solved.len(), "{path}");
        }
    })
    .await;
}

#[tokio::test]
async fn word_files_for_teachers() {
    with_app(|request, ctx| async move {
        setup(&request, &ctx).await;
        let id = assignment(&ctx).await.id;
        ctx.db
            .execute_unprepared("UPDATE assignments SET name = 'Übung <1> & \"2\"'")
            .await
            .unwrap();
        let mut sizes = vec![];
        for path in [
            format!("/print.docx?assignment={id}"),
            format!("/print.docx?assignment={id}&solutions=true"),
            "/print.docx?exam=1".to_string(),
        ] {
            let res = request.get(&path).await;
            assert_eq!(res.status_code(), StatusCode::OK, "{path}");
            // A zip archive, as every docx is
            assert!(res.as_bytes().starts_with(b"PK"), "{path}");
            sizes.push(res.as_bytes().len());
        }
        assert_ne!(sizes[0], sizes[1]);
        let res = request
            .get(&format!("/print.docx?assignment={id}&solutions=true"))
            .await;
        let name = res.header("content-disposition");
        let name = name.to_str().unwrap();
        assert!(
            name.ends_with("''%C3%9Cbung%20%3C1%3E%20%26%20%222%22%2C%20L%C3%B6sungen.docx"),
            "{name}"
        );

        let other = register_user(&ctx, "other@example.com", "teacher").await;
        let student = register_user(&ctx, "student@example.com", "student").await;
        for user in [&other, &student] {
            sign_in_as(&request, user).await;
            let res = request.get(&format!("/print.docx?assignment={id}")).await;
            assert_ne!(res.status_code(), StatusCode::OK);
        }
    })
    .await;
}

async fn upload(request: &TestServer, csv: String) -> String {
    let body = format!(
        "--XX\r\nContent-Disposition: form-data; name=\"file\"; filename=\"klasse.csv\"\r\n\
         Content-Type: text/csv\r\n\r\n{csv}\r\n--XX--\r\n"
    );
    let res = request
        .post("/groups/import")
        .bytes(body.into_bytes().into())
        .content_type("multipart/form-data; boundary=XX")
        .await;
    if res.status_code().is_redirection() {
        return visit(request, "/groups/import").await;
    }
    assert_eq!(res.status_code(), StatusCode::OK);
    res.text()
}

#[tokio::test]
async fn teachers_import_students_who_choose_a_password() {
    with_app(|request, ctx| async move {
        let (teacher, _) = setup(&request, &ctx).await;
        let header = "Vorname;Nachname;E-Mail-Adresse;Klasse\n";
        let file = format!(
            "{header}Zoë;Neu;Zoe@Example.com;8B\nAda;L;teacher@example.com;8B\nOhne;Adresse;x;8B\n"
        );
        let page = upload(&request, file.clone()).await;
        assert!(page.contains("bestätige zuerst"), "{page}");
        ctx.db
            .execute_unprepared("UPDATE users SET email_verified_at = now()")
            .await
            .unwrap();
        let page = upload(&request, file).await;
        assert!(page.contains("1 Schüler:innen importiert"), "{page}");
        assert!(page.contains("hat schon ein Konto"));
        assert!(page.contains("ungültige E-Mail-Adresse"));

        let zoe = users::Model::find_by_email(&ctx.db, "zoe@example.com")
            .await
            .unwrap();
        assert_eq!(zoe.imported_by, Some(teacher.id));
        assert!(zoe.email_verified_at.is_none());
        let member = group_members::Entity::find().one(&ctx.db).await.unwrap();
        assert_eq!(member.unwrap().user_id, zoe.id);
        assert_eq!(ctx.mailer.as_ref().unwrap().deliveries().count, 1);

        // 1 + 50 are more than a day allows; none of them is created.
        let rows: String = (0..50)
            .map(|n| format!("A;B;s{n}@example.com;8B\n"))
            .collect();
        let page = upload(&request, format!("{header}{rows}")).await;
        assert!(page.contains("Innerhalb von 24 Stunden sind 50"));
        assert_eq!(users::Entity::find().count(&ctx.db).await.unwrap(), 2);

        // The marker instead of a password opens nothing; the link works for days.
        let login = |password: &'static str| {
            let form = [("email", "zoe@example.com"), ("password", password)];
            request.post("/login").form(&form)
        };
        assert_eq!(
            login("!").await.status_code(),
            StatusCode::UNPROCESSABLE_ENTITY
        );
        ctx.db
            .execute_unprepared("UPDATE users SET reset_sent_at = now() - interval '6 days'")
            .await
            .unwrap();
        let form = [
            ("password", "sehr-geheim-2"),
            ("password_confirmation", "sehr-geheim-2"),
        ];
        let reset = format!("/reset/{}", zoe.reset_token.unwrap());
        post(&request, &reset, &form).await;
        assert!(login("sehr-geheim-2").await.status_code().is_redirection());
        let zoe = users::Model::find_by_email(&ctx.db, "zoe@example.com")
            .await
            .unwrap();
        assert!(zoe.email_verified_at.is_some());
    })
    .await;
}

#[tokio::test]
async fn uploads_at_the_same_time_share_the_limit() {
    with_app(|_request, ctx| async move {
        let teacher = register_user(&ctx, "teacher@example.com", "teacher").await;
        // On the one connection of a test they would wait for each other anyway.
        let reserve = || async {
            let db = loco_rs::db::connect(&ctx.config.database).await.unwrap();
            let reserved = attempts::Model::reserve_imports(&db, &teacher, 30, 50).await;
            db.close().await.unwrap();
            reserved.unwrap().is_ok()
        };
        let granted = tokio::join!(reserve(), reserve(), reserve());
        let granted = [granted.0, granted.1, granted.2];
        assert_eq!(granted.iter().filter(|ok| **ok).count(), 1);
        assert_eq!(attempts::Entity::find().count(&ctx.db).await.unwrap(), 30);
    })
    .await;
}

#[tokio::test]
async fn names_are_escaped_in_mails() {
    with_app(|request, ctx| async move {
        setup(&request, &ctx).await;
        let sql = "UPDATE users SET email_verified_at = now(), last_name = '<a href=x>Klick</a>'";
        ctx.db.execute_unprepared(sql).await.unwrap();
        let file = "Vorname;Nachname;E-Mail-Adresse;Klasse\n<b>Z</b>;Neu;zoe@example.com;8B\n";
        upload(&request, file.to_string()).await;
        let mails = ctx.mailer.as_ref().unwrap().deliveries().messages;
        let (_, html) = mails[0].split_once("text/html").expect("an HTML part");
        assert!(html.contains("&lt;a href") && html.contains("&lt;b&gt;Z"));
        assert!(!html.contains("<a href=3Dx") && !html.contains("<b>"));
    })
    .await;
}

#[tokio::test]
async fn class_rank_awards_achievements() {
    with_app(|request, ctx| async move {
        setup(&request, &ctx).await;
        let join = format!("/join/{}", group(&ctx).await.join_token);
        let student = register_user(&ctx, "student@example.com", "student").await;
        sign_in_as(&request, &student).await;
        post(&request, &join, &[]).await;
        let path = format!("/items/{QUESTION}/answer");
        request.post(&path).form(&[("1", "0,2448")]).await;
        assert_eq!(answers::Entity::find().count(&ctx.db).await.unwrap(), 1);
        let names = matheworkout::models::user_achievements::Model::names(&ctx.db, student.id)
            .await
            .unwrap();
        assert!(names.iter().any(|name| name == "first"), "{names:?}");
        assert!(visit(&request, "/").await.contains("Platz 1"));
    })
    .await;
}

/// The questions of an assignment.
async fn contents(ctx: &AppContext, assignment_id: i64) -> Vec<items::Model> {
    let ids: Vec<_> = assignment_items::Entity::find()
        .filter(assignment_items::Column::AssignmentId.eq(assignment_id))
        .all(&ctx.db)
        .await
        .unwrap()
        .iter()
        .map(|x| x.item_id)
        .collect();
    items::Entity::find()
        .filter(items::Column::Id.is_in(ids))
        .all(&ctx.db)
        .await
        .unwrap()
}

#[tokio::test]
async fn teachers_see_which_questions_an_assignment_has() {
    with_app(|request, ctx| async move {
        let (_, item) = setup(&request, &ctx).await;
        let id = assignment(&ctx).await.id.to_string();
        let page = visit(&request, "/exams/ahs/2026-pt1").await;
        assert!(page.contains(&format!("data-items=\"{} \"", item.id)));

        let other = items::Model::find_active_by_key(&ctx.db, "ahs-2026-pt1-21")
            .await
            .unwrap();
        let (known, new) = (item.id.to_string(), other.id.to_string());
        let mut form = vec![
            ("assignment", id.as_str()),
            ("item", &known),
            ("item", &known),
        ];
        post(&request, "/assignments/add", &form).await;
        assert!(visit(&request, "/assignments")
            .await
            .contains("schon alles in"));
        form.push(("item", &new));
        post(&request, "/assignments/add", &form).await;
        let page = visit(&request, "/assignments").await;
        assert!(page.contains("Eine Frage zu") && page.contains("Eine war schon enthalten"));
    })
    .await;
}

#[tokio::test]
async fn assignments_are_put_together_automatically() {
    with_app(|request, ctx| async move {
        let (_, first) = setup(&request, &ctx).await;
        let group = group(&ctx).await;
        let group_id = group.id.to_string();
        visit(&request, &format!("/assignments/auto?group={group_id}")).await;
        assert!(visit(&request, "/assignments/auto?school=bhs")
            .await
            .contains("BHS-Themen"));

        let create = async |more: &[(&str, &str)]| {
            let mut form = vec![
                ("name", "Auto"),
                ("starts_on", "2030-01-01"),
                ("due_on", "2030-01-08"),
                ("school", "ahs"),
            ];
            form.extend(more);
            let res = request.post("/assignments/auto").form(&form).await;
            if !res.status_code().is_redirection() {
                return Err(res.text());
            }
            let newest = assignments::Entity::find().all(&ctx.db).await.unwrap();
            let newest = newest.into_iter().max_by_key(|a| a.id).unwrap();
            Ok((contents(&ctx, newest.id).await, newest))
        };

        // From all topics: as many different ones as there are questions.
        let class = ("group", group_id.as_str());
        let (picked, _) = create(&[class, ("count", "12"), ("graded_only", "1")])
            .await
            .unwrap();
        assert_eq!(picked.len(), 12);
        let topics: std::collections::HashSet<_> = picked.iter().map(|i| i.topic_id).collect();
        assert_eq!(topics.len(), 12);
        assert!(picked
            .iter()
            .all(|i| i.kind != "self_assessed" && i.id != first.id));

        // A single topic runs out, and the class never gets a question twice.
        let topic = first.topic_id.to_string();
        let one_topic = [class, ("count", "50"), ("topic", topic.as_str())];
        let (rest, _) = create(&one_topic).await.unwrap();
        assert!(rest
            .iter()
            .all(|i| i.topic_id == first.topic_id && i.id != first.id));
        assert!(!rest.iter().any(|i| picked.iter().any(|p| p.id == i.id)));
        assert!(create(&one_topic)
            .await
            .unwrap_err()
            .contains("noch nicht hatte"));

        // Without a class nothing is left out, and questions can be exchanged.
        let topic_only = [("count", "2"), ("topic", topic.as_str())];
        let (two, auto) = create(&topic_only).await.unwrap();
        let swap = format!("/assignments/{}/items/{}/swap", auto.id, two[0].id);
        post(&request, &swap, &[]).await;
        let after = contents(&ctx, auto.id).await;
        assert_eq!(after.len(), 2);
        assert!(after
            .iter()
            .all(|i| i.id != two[0].id && i.topic_id == first.topic_id));

        // What the class gets wrong comes first.
        let student = register_user(&ctx, "student@example.com", "student").await;
        group.add_member(&ctx.db, student.id).await.unwrap();
        let weak = items::Entity::find().filter(items::Column::Key.eq("ahs-2026-pt1-05"));
        let weak = weak.one(&ctx.db).await.unwrap().unwrap();
        answers::Model::record(&ctx.db, &student, &weak, false)
            .await
            .unwrap();
        let (picked, _) = create(&[class, ("count", "1"), ("weak_first", "1")])
            .await
            .unwrap();
        assert_eq!(picked[0].topic_id, weak.topic_id);

        for (field, value) in [
            ("count", "0"),
            ("count", "51"),
            ("weak_first", "1"),
            ("name", ""),
        ] {
            assert!(create(&[(field, value)]).await.is_err(), "{field}={value}");
        }

        let student_page = async |path: &str| request.get(path).await.status_code();
        sign_in_as(&request, &student).await;
        assert_eq!(
            student_page("/assignments/auto").await,
            StatusCode::FORBIDDEN
        );
        assert_eq!(
            request.post(&swap).await.status_code(),
            StatusCode::FORBIDDEN
        );
    })
    .await;
}

#[tokio::test]
async fn print_view_leaves_out_parts_that_were_not_chosen() {
    with_app(|request, ctx| async move {
        setup(&request, &ctx).await;
        let id = assignment(&ctx).await.id;
        let item = items::Entity::find()
            .filter(items::Column::Key.like("ahs-2026-pt1-26-b%"))
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap();
        let (a, i) = (id.to_string(), item.id.to_string());
        post(
            &request,
            "/assignments/add",
            &[("assignment", &a), ("item", &i)],
        )
        .await;
        let page = visit(&request, &format!("/print?assignment={id}")).await;
        assert!(page.contains(">b)</h3>"), "{page}");
        assert!(!page.contains(">a)</h3>") && !page.contains(">c)</h3>"));
    })
    .await;
}

#[tokio::test]
async fn assignments_open_and_close_on_their_dates() {
    with_app(|request, ctx| async move {
        let (teacher, _) = setup(&request, &ctx).await;
        let id = assignment(&ctx).await.id;
        let student = register_user(&ctx, "student@example.com", "student").await;
        let group = group(&ctx).await;
        group.add_member(&ctx.db, student.id).await.unwrap();
        let dates = async |starts: i32, due: i32| {
            let today = "(now() AT TIME ZONE 'Europe/Vienna')::date";
            let sql = format!(
                "UPDATE assignments SET starts_on = {today} + {starts}, due_on = {today} + {due}"
            );
            ctx.db.execute_unprepared(&sql).await.unwrap();
        };
        let page = format!("/assignments/{id}");
        let task = format!("/tasks/{QUESTION}?set=assignment-{id}");
        let answer = format!("/items/{QUESTION}/answer?set=assignment-{id}");
        let send = || request.post(&answer).form(&[("1", "0,2448")]);
        let solved = async || {
            let results = assignment(&ctx).await.results(&ctx.db).await.unwrap();
            results.iter().filter(|r| r.solved).count()
        };

        // Not yet: nothing to be seen anywhere.
        dates(1, 2).await;
        visit(&request, &task).await; // the teacher can
        sign_in_as(&request, &student).await;
        assert!(!visit(&request, "/assignments").await.contains("Übung"));
        assert!(!visit(&request, "/").await.contains("Aktuelle Hausübungen"));
        assert!(request.get(&page).await.status_code().is_redirection());
        assert_eq!(
            request.get(&task).await.status_code(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(send().await.status_code(), StatusCode::NOT_FOUND);

        // Over: still to be seen, but answers do not count any more.
        dates(-2, -1).await;
        let over = visit(&request, &page).await;
        assert!(over.contains("fällig") && !over.contains("?set=assignment"));
        assert_eq!(request.get(&task).await.header("location"), page);
        let late = send().await;
        assert_eq!(late.status_code(), StatusCode::UNPROCESSABLE_ENTITY);
        assert!(
            late.text().contains("nicht mehr offen") && !late.text().contains("<strong>Lösung")
        );
        assert_eq!(answers::Entity::find().count(&ctx.db).await.unwrap(), 0);
        let practice = format!("/items/{QUESTION}/answer");
        request.post(&practice).form(&[("1", "0,2448")]).await;
        assert_eq!(answers::Entity::find().count(&ctx.db).await.unwrap(), 1);
        assert_eq!(solved().await, 0);
        assert!(visit(&request, "/assignments").await.contains("0 von 1"));

        // The first and the last day belong to it.
        dates(0, 0).await;
        assert_eq!(request.get(&task).await.status_code(), StatusCode::OK);
        assert_eq!(solved().await, 1);
        dates(-2, -1).await;
        sign_in_as(&request, &teacher).await;
        visit(&request, &task).await;
    })
    .await;
}

#[tokio::test]
async fn teachers_delete_only_students_who_never_signed_in() {
    with_app(|request, ctx| async move {
        let (teacher, _) = setup(&request, &ctx).await;
        ctx.db
            .execute_unprepared("UPDATE users SET email_verified_at = now()")
            .await
            .unwrap();
        let rows = "Vorname;Nachname;E-Mail-Adresse;Klasse\nZoë;Neu;zoe@example.com;7A\nMax;Alt;max@example.com;7A\n";
        upload(&request, rows.to_string()).await;
        let find = async |email: &str| users::Model::find_by_email(&ctx.db, email).await;
        let (zoe, max) = (
            find("zoe@example.com").await.unwrap(),
            find("max@example.com").await.unwrap(),
        );
        // One has chosen a password, a third one registered without the teacher.
        let max = max.into_active_model();
        let max = max.reset_password(&ctx.db, "sehr-geheim-1").await.unwrap();
        let eva = register_user(&ctx, "eva@example.com", "student").await;
        let group = group(&ctx).await;
        group.add_member(&ctx.db, eva.id).await.unwrap();

        let path = format!("/groups/{}", group.id);
        let page = visit(&request, &path).await;
        for email in ["zoe@example.com", "max@example.com", "eva@example.com"] {
            assert!(page.contains(email), "{email}");
        }
        let delete = |id: i64| format!("/students/{id}/delete");
        assert!(page.contains(&delete(zoe.id)));
        assert!(!page.contains(&delete(max.id)) && !page.contains(&delete(eva.id)));
        assert!(visit(&request, "/groups/import").await.contains(&delete(zoe.id)));

        let other = register_user(&ctx, "other@example.com", "teacher").await;
        sign_in_as(&request, &other).await;
        post(&request, &delete(zoe.id), &[]).await;
        sign_in_as(&request, &eva).await;
        let status = request.post(&delete(zoe.id)).await.status_code();
        assert_eq!(status, StatusCode::FORBIDDEN);
        sign_in_as(&request, &teacher).await;
        for id in [max.id, eva.id, teacher.id] {
            post(&request, &delete(id), &[]).await;
        }
        assert_eq!(users::Entity::find().count(&ctx.db).await.unwrap(), 5);

        let group_id = group.id.to_string();
        post(&request, &delete(zoe.id), &[("group", &group_id)]).await;
        assert!(find("zoe@example.com").await.is_err());
        assert_eq!(group.members(&ctx.db).await.unwrap().len(), 2);
        // Deleting does not make room for more mails.
        let key = teacher.id.to_string();
        let count = attempts::Model::count(&ctx.db, attempts::IMPORT, &key);
        assert_eq!(count.await.unwrap(), 2);
    })
    .await;
}
