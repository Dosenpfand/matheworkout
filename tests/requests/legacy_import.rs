use loco_rs::{app::AppContext, TestServer};
use matheworkout::{
    models::{answers, learning_groups, user_achievements, users},
    tasks::legacy_import::import,
};
use sea_orm::{ConnectionTrait, EntityTrait, PaginatorTrait};

use super::{post, register_user, visit, with_app};

/// Hashes of `sehr-geheim-ä1`, made with Werkzeug
const SCRYPT: &str = "scrypt:32768:8:1$uM2XuHN5QxRAU89K$33a0ae1b1dd0c97ceabe4075ccfdb0f2d57adf8d1fb99e00a79d8aa1092dec3e8124709bfffd135bb77274475ebb10859dc209698ad32e81d9b6dfc444a22894";
const PBKDF2: &str = "pbkdf2:sha256:1000$RVzVxvyswoShcW2P$9c1aec3bf415749e336f5d32c7faa27e921e977fff0a298917496a866333003e";

/// The tables of the previous site, next to the new ones: no name is used twice.
/// A teacher (2) with a class of 3 (many answers), 4 (none) and 5 (never signed in).
async fn previous_site(ctx: &AppContext) {
    let sql = format!(
        "CREATE TYPE schooltype AS ENUM ('ahs', 'bhs');
        CREATE TABLE ab_user (id integer PRIMARY KEY, first_name varchar(64), last_name varchar(64),
            username varchar(64), password varchar(256), active boolean, email varchar(320),
            created_on timestamp, created_by_fk integer, email_confirmation_token varchar(255),
            school_type schooltype NOT NULL);
        CREATE TABLE ab_role (id integer PRIMARY KEY, name varchar(64));
        CREATE TABLE ab_user_role (id integer PRIMARY KEY, user_id integer, role_id integer);
        CREATE TABLE learning_group (id integer PRIMARY KEY, name varchar(150), join_token varchar(255),
            created_by_fk integer);
        CREATE TABLE assoc_user_learning_group (user_id integer, learning_group_id integer);
        CREATE TABLE assoc_user_question (id serial PRIMARY KEY, user_id integer, question_id integer,
            created_on timestamp, is_answer_correct boolean);
        CREATE TABLE achievement (id integer PRIMARY KEY, name varchar(255));
        CREATE TABLE assoc_user_achievement (user_id integer, achievement_id integer);
        INSERT INTO ab_role VALUES (1, 'Admin'), (3, 'Student'), (4, 'Teacher');
        INSERT INTO ab_user VALUES
            (1, 'Ad', 'Min', 'admin', '{SCRYPT}', true, 'admin@example.com', '2020-01-01', NULL, NULL, 'ahs'),
            (2, 'Tea', 'Cher', 't', '{SCRYPT}', true, 'Teacher@Example.com', '2021-01-01', NULL, NULL, 'bhs'),
            (3, 'Zoë', 'Müller', 'z', '{PBKDF2}', true, 'zoe@example.com', '2022-01-01', NULL, NULL, 'ahs'),
            (4, 'Bob', 'B', 'b', 'md5$x$y', true, 'bob@example.com', NULL, NULL, 'token', 'ahs'),
            (5, 'Im', 'Port', 'i', 'NO_PASSWORD_IMPORTED_USER', true, 'port@example.com', '2023-01-01', 2, NULL, 'bhs'),
            (6, 'In', 'Active', 'x', '{SCRYPT}', false, 'ZOE@example.com', '2023-01-01', NULL, NULL, 'ahs'),
            (70, 'No', 'Mail', 'n', '{SCRYPT}', true, '', '2023-01-01', NULL, NULL, 'ahs');
        INSERT INTO ab_user_role VALUES (1, 1, 1), (2, 1, 3), (3, 2, 4), (4, 3, 3), (5, 5, 3);
        INSERT INTO learning_group VALUES (7, '8B', 'same', 2), (8, 'Leer', 'same', 2),
            (9, 'Weg', 'same', 6), (10, 'Niemand', 'same', NULL);
        INSERT INTO assoc_user_learning_group VALUES (3, 7), (4, 7), (5, 7), (6, 7), (3, 9);
        INSERT INTO assoc_user_question (user_id, question_id, is_answer_correct)
            SELECT 3, n, n <= 95 FROM generate_series(1, 120) n;
        INSERT INTO assoc_user_question (user_id, question_id, is_answer_correct) VALUES (6, 1, true);
        INSERT INTO achievement VALUES (1, 'beginner'), (2, 'unknown');
        INSERT INTO assoc_user_achievement VALUES (3, 1), (3, 2), (6, 1);"
    );
    ctx.db.execute_unprepared(&sql).await.unwrap();
}

async fn sign_in(request: &TestServer, email: &str) {
    let form = [("email", email), ("password", "sehr-geheim-ä1")];
    post(request, "/login", &form).await;
}

async fn user(ctx: &AppContext, id: i64) -> users::Model {
    let found = users::Entity::find_by_id(id).one(&ctx.db).await.unwrap();
    found.expect("a user")
}

#[tokio::test]
async fn accounts_classes_and_counts_are_taken_over() {
    with_app(|request, ctx| async move {
        previous_site(&ctx).await;
        let dry = import(&ctx.db, &ctx.db, true).await.unwrap();
        assert_eq!(users::Entity::find().count(&ctx.db).await.unwrap(), 0);
        let report = import(&ctx.db, &ctx.db, false).await.unwrap();
        assert_eq!(report, dry);
        let roles: Vec<_> = report.users_by_role.into_iter().collect();
        let expected = [("admin", 1), ("student", 3), ("teacher", 1)];
        assert_eq!(roles, expected.map(|(role, n)| (role.to_string(), n)));
        assert_eq!((report.answers, report.correct), (120, 95));
        assert_eq!((report.groups, report.members), (2, 3));
        assert_eq!(report.groups_without_owner, [9, 10]);
        assert_eq!(report.users_with_unknown_hash, [4]);
        assert_eq!(report.users_without_email, [70]);
        assert_eq!((report.inactive_users, report.achievements), (1, 1));

        // The old password works, and is hashed anew.
        sign_in(&request, "teacher@example.com").await;
        let teacher = user(&ctx, 2).await;
        assert!(teacher.password.starts_with("$argon2"));
        assert_eq!(
            (teacher.role.as_str(), teacher.school_type.as_str()),
            ("teacher", "bhs")
        );
        assert!(teacher.email_verified_at.is_some());
        assert_eq!(teacher.created_at.to_rfc3339(), "2021-01-01T00:00:00+00:00");
        let page = visit(&request, "/groups/7").await;
        assert!(
            page.contains("Müller Zoë") && page.contains("<td class=\"member-correct\">95</td>")
        );
        assert!(page.contains("noch nie angemeldet"));
        let groups = learning_groups::Entity::find().all(&ctx.db).await.unwrap();
        assert_ne!(groups[0].join_token, groups[1].join_token);
        assert_eq!(user(&ctx, 5).await.imported_by, Some(2));
        assert!(user(&ctx, 4).await.email_verified_at.is_none());
        sign_in(&request, "teacher@example.com").await;

        // The counts go on from the old ones.
        sign_in(&request, "zoe@example.com").await;
        assert!(visit(&request, "/").await.contains("Platz 1"));
        let zoe = user(&ctx, 3).await;
        let totals = answers::Model::totals(&ctx.db, zoe.id).await.unwrap();
        assert_eq!((totals.correct, totals.total), (95, 120));
        assert_eq!(
            user_achievements::Model::names(&ctx.db, 3).await.unwrap(),
            ["beginner"]
        );
        let export = visit(&request, "/account/export").await;
        let export: serde_json::Value = serde_json::from_str(&export).unwrap();
        assert_eq!(export["earlier_answers"], 120);
        post(&request, "/account/statistics/delete", &[]).await;
        let totals = answers::Model::totals(&ctx.db, zoe.id).await.unwrap();
        assert_eq!((totals.correct, totals.total), (0, 0));

        // Ids go on after the old ones, and there is no second time.
        assert!(register_user(&ctx, "new@example.com", "student").await.id > 5);
        assert!(import(&ctx.db, &ctx.db, false).await.is_err());
        assert_eq!(users::Entity::find().count(&ctx.db).await.unwrap(), 6);
    })
    .await;
}

#[tokio::test]
async fn nothing_is_imported_when_an_address_is_not_unique() {
    with_app(|_request, ctx| async move {
        previous_site(&ctx).await;
        let sql = "UPDATE ab_user SET active = true WHERE id = 6";
        ctx.db.execute_unprepared(sql).await.unwrap();
        let error = import(&ctx.db, &ctx.db, false).await.unwrap_err();
        assert!(error.to_string().contains("[[3, 6]]"), "{error}");
        assert_eq!(users::Entity::find().count(&ctx.db).await.unwrap(), 0);
    })
    .await;
}
