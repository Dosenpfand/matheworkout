use axum::http::StatusCode;
use loco_rs::{app::AppContext, TestServer};
use matheworkout::{
    models::{answers, avatars, items, learning_groups, users, videos},
    tasks::content_import::import,
};
use sea_orm::{ActiveModelTrait, EntityTrait, IntoActiveModel, PaginatorTrait};

use super::{post, register_user, visit, with_app};

const QUESTION: &str = "ahs-2026-pt1-20";

async fn sign_in(request: &TestServer, email: &str, password: &str) -> StatusCode {
    let form = [("email", email), ("password", password)];
    request.post("/login").form(&form).await.status_code()
}

async fn setup(request: &TestServer, ctx: &AppContext, role: &str) -> users::Model {
    let user = register_user(ctx, "ada@example.com", role).await;
    let status = sign_in(request, "ada@example.com", "sehr-geheim-1").await;
    assert!(status.is_redirection());
    user
}

async fn reload(ctx: &AppContext, user: &users::Model) -> Option<users::Model> {
    users::Entity::find_by_id(user.id)
        .one(&ctx.db)
        .await
        .unwrap()
}

#[tokio::test]
async fn users_change_their_data_and_password() {
    with_app(|request, ctx| async move {
        let user = setup(&request, &ctx, "student").await;
        let form = [
            ("first_name", "Grace"),
            ("last_name", "Hopper"),
            ("school_type", "bhs"),
            // Not theirs to change
            ("role", "admin"),
        ];
        post(&request, "/account", &form).await;
        let user = reload(&ctx, &user).await.unwrap();
        assert_eq!(
            (user.first_name.as_str(), user.school_type.as_str()),
            ("Grace", "bhs")
        );
        assert_eq!(user.role, "student");

        let change = |current: &'static str| {
            let form = [
                ("current", current),
                ("password", "sehr-geheim-2"),
                ("password_confirmation", "sehr-geheim-2"),
            ];
            request.post("/account/password").form(&form)
        };
        change("falsch").await;
        assert_eq!(reload(&ctx, &user).await.unwrap().password, user.password);
        change("sehr-geheim-1").await;
        // This device stays signed in.
        assert!(visit(&request, "/account").await.contains("ist geändert"));
        request.post("/logout").await;
        let old = sign_in(&request, "ada@example.com", "sehr-geheim-1").await;
        assert_eq!(old, StatusCode::UNPROCESSABLE_ENTITY);
        let new = sign_in(&request, "ada@example.com", "sehr-geheim-2").await;
        assert!(new.is_redirection());
    })
    .await;
}

#[tokio::test]
async fn users_export_and_delete_their_data() {
    with_app(|request, ctx| async move {
        import(&ctx.db, false).await.unwrap();
        let user = setup(&request, &ctx, "teacher").await;
        post(&request, "/groups", &[("name", "7A")]).await;
        let answer = format!("/items/{QUESTION}/answer");
        request.post(&answer).form(&[("1", "0,2448")]).await;

        let export = visit(&request, "/account/export").await;
        let data: serde_json::Value = serde_json::from_str(&export).unwrap();
        assert_eq!(data["email"], "ada@example.com");
        assert_eq!(data["answers"][0]["question"], QUESTION);
        assert_eq!(data["own_classes"][0], "7A");
        assert!(!export.contains("$argon2") && !export.contains("token"));

        let answers = || async { answers::Entity::find().count(&ctx.db).await.unwrap() };
        assert_eq!(answers().await, 1);
        post(&request, "/account/statistics/delete", &[]).await;
        assert_eq!(answers().await, 0);

        post(&request, "/account/delete", &[("current", "falsch")]).await;
        assert!(reload(&ctx, &user).await.is_some());
        post(&request, "/account/delete", &[("current", "sehr-geheim-1")]).await;
        assert!(reload(&ctx, &user).await.is_none());
        let groups = learning_groups::Entity::find().count(&ctx.db).await;
        assert_eq!(groups.unwrap(), 0);
        assert!(visit(&request, "/").await.contains("Registrieren"));
    })
    .await;
}

#[tokio::test]
async fn new_users_return_to_the_invitation() {
    with_app(|request, _ctx| async move {
        let page = visit(&request, "/register?return_to=/join/abc").await;
        assert!(page.contains("value=\"/join/abc\"") || page.contains("&#x2F;join&#x2F;abc"));
        let form = [
            ("first_name", "Ada"),
            ("last_name", "Lovelace"),
            ("email", "ada@example.com"),
            ("password", "sehr-geheim-1"),
            ("password_confirmation", "sehr-geheim-1"),
            ("role", "student"),
            ("school_type", "ahs"),
            ("return_to", "/join/abc"),
        ];
        let res = request.post("/register").form(&form).await;
        assert_eq!(res.header("location"), "/join/abc");
    })
    .await;
}

#[tokio::test]
async fn admins_manage_users_videos_and_questions() {
    with_app(|request, ctx| async move {
        import(&ctx.db, false).await.unwrap();
        let admin = setup(&request, &ctx, "student").await;
        let admin = admin
            .into_active_model()
            .change_role(&ctx.db, "admin")
            .await
            .unwrap();
        let other = register_user(&ctx, "eve@example.com", "student").await;

        let found = visit(&request, "/admin/users?search=EVE@").await;
        assert!(found.contains("eve@example.com") && !found.contains("ada@example.com"));
        for (user, expected) in [(&other, "teacher"), (&admin, "admin")] {
            let path = format!("/admin/users/{}/role", user.id);
            post(&request, &path, &[("role", "teacher")]).await;
            assert_eq!(reload(&ctx, user).await.unwrap().role, expected);
        }
        visit(&request, "/admin/groups").await;

        let video = |url: &'static str| {
            let form = [("name", "Ableiten"), ("category", "nspire"), ("url", url)];
            request.post("/admin/videos").form(&form)
        };
        video("https://example.com/abc").await;
        video("https://youtu.be/abc?t=9").await;
        let videos = videos::Entity::find().all(&ctx.db).await.unwrap();
        assert_eq!(videos.len(), 1);
        assert!(visit(&request, "/videos").await.contains("abc?start=9"));
        post(
            &request,
            &format!("/admin/videos/{}/delete", videos[0].id),
            &[],
        )
        .await;
        assert!(!visit(&request, "/videos").await.contains("abc?start=9"));

        // A hidden question stays hidden when the content is imported again.
        let item = items::Model::find_active_by_key(&ctx.db, QUESTION)
            .await
            .unwrap();
        let path = format!("/admin/questions/{}", item.id);
        post(&request, &path, &[("hidden", "true")]).await;
        let mut edited = item.clone().into_active_model();
        edited.kind = sea_orm::ActiveValue::Set("changed".into());
        edited.update(&ctx.db).await.unwrap();
        import(&ctx.db, false).await.unwrap();
        let active = || async {
            items::Model::find_active_by_key(&ctx.db, QUESTION)
                .await
                .is_ok()
        };
        assert!(!active().await);
        assert!(visit(&request, "/admin/questions").await.contains(QUESTION));
        post(&request, &path, &[("hidden", "false")]).await;
        assert!(active().await);
    })
    .await;
}

#[tokio::test]
async fn public_pages_need_no_account() {
    with_app(|request, _ctx| async move {
        for path in [
            "/",
            "/videos",
            "/taschenrechner",
            "/support",
            "/imprint",
            "/data_protection",
            "/login",
            "/register",
        ] {
            let page = visit(&request, path).await;
            assert!(!page.contains("<iframe"), "{path}");
        }
    })
    .await;
}

#[tokio::test]
async fn students_set_a_date_and_a_weekly_goal() {
    with_app(|request, ctx| async move {
        let user = setup(&request, &ctx, "student").await;
        let set = async |matura_on: &str, weekly_goal: &str| {
            let form = [("matura_on", matura_on), ("weekly_goal", weekly_goal)];
            post(&request, "/account/goal", &form).await;
            let user = reload(&ctx, &user).await.unwrap();
            (user.matura_on.map(|d| d.to_string()), user.weekly_goal)
        };
        let date = Some("2099-05-05".to_string());
        assert_eq!(set("2099-05-05", "20").await, (date.clone(), Some(20)));
        let home = visit(&request, "/").await;
        assert!(home.contains("Tage bis zur Matura") && home.contains("von 20 Fragen diese Woche"));
        // Nothing changes when a value makes no sense.
        for (matura_on, goal) in [
            ("2001-01-01", "20"),
            ("morgen", "20"),
            ("", "0"),
            ("", "viele"),
        ] {
            assert_eq!(set(matura_on, goal).await, (date.clone(), Some(20)));
        }
        assert_eq!(set("", "").await, (None, None));
        assert!(visit(&request, "/").await.contains("Wochenziel festlegen"));
    })
    .await;
}

async fn upload_avatar(request: &TestServer, file: &[u8]) {
    let head = "--XX\r\nContent-Disposition: form-data; name=\"file\"; filename=\"ich.png\"\r\n\
        Content-Type: image/png\r\n\r\n";
    let body = [head.as_bytes(), file, b"\r\n--XX--\r\n"].concat();
    let res = request
        .post("/account/avatar")
        .bytes(body.into())
        .content_type("multipart/form-data; boundary=XX")
        .await;
    assert!(res.status_code().is_redirection(), "{}", res.text());
}

#[tokio::test]
async fn pictures_are_only_for_the_user_and_their_teachers() {
    with_app(|request, ctx| async move {
        let student = setup(&request, &ctx, "student").await;
        let teacher = register_user(&ctx, "teacher@example.com", "teacher").await;
        let other = register_user(&ctx, "other@example.com", "teacher").await;
        let admin = register_user(&ctx, "admin@example.com", "teacher").await;
        let admin = admin.into_active_model();
        admin.change_role(&ctx.db, "admin").await.unwrap();
        for (owner, joins) in [(&teacher, true), (&other, false)] {
            let group = learning_groups::Model::create(&ctx.db, owner, "7A")
                .await
                .unwrap();
            if joins {
                group.add_member(&ctx.db, student.id).await.unwrap();
            }
        }
        let path = format!("/avatars/{}", student.id);

        upload_avatar(&request, b"kein Bild").await;
        assert!(visit(&request, "/account").await.contains("nicht lesen"));
        assert_eq!(
            request.get(&path).await.status_code(),
            StatusCode::NOT_FOUND
        );

        let logo = std::fs::read("assets/static/apple-touch-icon.png").unwrap();
        // Twice: the second one replaces the first.
        for _ in 0..2 {
            upload_avatar(&request, &logo).await;
        }
        assert!(visit(&request, "/account").await.contains(&path));
        let res = request.get(&path).await;
        assert_eq!(res.header("content-type"), "image/jpeg");
        assert!(res.as_bytes().starts_with(&[0xff, 0xd8]));
        assert!(visit(&request, "/account/export")
            .await
            .contains("data:image/jpeg;base64,"));

        for (email, sees) in [("teacher", true), ("other", false), ("admin", true)] {
            sign_in(&request, &format!("{email}@example.com"), "sehr-geheim-1").await;
            let status = request.get(&path).await.status_code();
            assert_eq!(status == StatusCode::OK, sees, "{email}: {status}");
        }
        assert!(visit(&request, "/admin/users").await.contains(&path));
        post(
            &request,
            &format!("/admin/users/{}/avatar/delete", student.id),
            &[],
        )
        .await;
        assert_eq!(
            request.get(&path).await.status_code(),
            StatusCode::NOT_FOUND
        );
        assert!(reload(&ctx, &student).await.unwrap().avatar_at.is_none());

        // Deleting the account also deletes the picture.
        sign_in(&request, "ada@example.com", "sehr-geheim-1").await;
        upload_avatar(&request, &logo).await;
        assert_eq!(avatars::Entity::find().count(&ctx.db).await.unwrap(), 1);
        post(&request, "/account/delete", &[("current", "sehr-geheim-1")]).await;
        assert_eq!(avatars::Entity::find().count(&ctx.db).await.unwrap(), 0);
    })
    .await;
}
