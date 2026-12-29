use axum::http::StatusCode;
use loco_rs::{app::AppContext, TestServer};
use matheworkout::{
    avatar::Look,
    models::{answers, avatars, items, learning_groups, users},
    tasks::content_import::import,
    views::layout::{season, today},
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
async fn admins_manage_users_and_questions() {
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

#[tokio::test]
async fn pictures_are_only_for_people_the_user_knows() {
    with_app(|request, ctx| async move {
        let student = setup(&request, &ctx, "student").await;
        let teacher = register_user(&ctx, "teacher@example.com", "teacher").await;
        let other = register_user(&ctx, "other@example.com", "teacher").await;
        let admin = register_user(&ctx, "admin@example.com", "teacher").await;
        let admin = admin.into_active_model();
        admin.change_role(&ctx.db, "admin").await.unwrap();
        let classmate = register_user(&ctx, "classmate@example.com", "student").await;
        let stranger = register_user(&ctx, "stranger@example.com", "student").await;
        for (owner, joins) in [(&teacher, true), (&other, false)] {
            let group = learning_groups::Model::create(&ctx.db, owner, "7A")
                .await
                .unwrap();
            if joins {
                group.add_member(&ctx.db, student.id).await.unwrap();
            }
            let member = if joins { &classmate } else { &stranger };
            group.add_member(&ctx.db, member.id).await.unwrap();
        }
        let path = format!("/avatars/{}", student.id);

        assert!(!visit(&request, "/account").await.contains(&path));
        // Choosing alone does not save.
        let editor = visit(&request, "/account/avatar?hair=bob&glasses=round").await;
        for chosen in ["hair-bob", "glasses-round", "beard-none"] {
            let radio = editor
                .split("<input")
                .find(|i| i.contains(&format!("avatar-{chosen}\"")));
            assert!(radio.unwrap().contains(" checked"), "{chosen}");
        }
        assert_eq!(
            request.get(&path).await.status_code(),
            StatusCode::NOT_FOUND
        );

        // Twice: the second one replaces the first.
        for hair in ["afro", "bob"] {
            post(&request, "/account/avatar", &[("hair", hair)]).await;
        }
        assert!(visit(&request, "/account").await.contains(&path));
        let res = request.get(&path).await;
        assert_eq!(res.header("content-type"), "image/svg+xml");
        let bob = [("hair".to_string(), "bob".to_string())];
        assert_eq!(res.text(), Look::new(&bob.into()).svg());
        assert!(visit(&request, "/account/export")
            .await
            .contains("\"hair\": \"bob\""));

        // Headwear of another season cannot be picked, but stays once it is saved.
        let headwear = match season(today()) {
            Some("pride") => "santa",
            _ => "rainbow_beanie",
        };
        let look = |hair: &str| {
            let chosen = [("hair", hair), ("headwear", headwear)];
            Look::new(&chosen.map(|(k, v)| (k.to_string(), v.to_string())).into())
        };
        let wear = [("hair", "bob"), ("headwear", headwear)];
        post(&request, "/account/avatar", &wear).await;
        assert_eq!(request.get(&path).await.text(), res.text());
        let user = reload(&ctx, &student).await.unwrap();
        avatars::Model::store(&ctx.db, user, &look("afro"))
            .await
            .unwrap();
        let editor = visit(&request, "/account/avatar").await;
        assert!(editor.contains(&format!("avatar-headwear-{headwear}\"")));
        post(&request, "/account/avatar", &wear).await;
        assert_eq!(request.get(&path).await.text(), look("bob").svg());

        for (email, sees) in [
            ("teacher", true),
            ("other", false),
            ("admin", true),
            ("classmate", true),
            ("stranger", false),
        ] {
            sign_in(&request, &format!("{email}@example.com"), "sehr-geheim-1").await;
            let status = request.get(&path).await.status_code();
            assert_eq!(status == StatusCode::OK, sees, "{email}: {status}");
        }
        sign_in(&request, "ada@example.com", "sehr-geheim-1").await;
        post(&request, "/account/avatar/delete", &[]).await;
        assert_eq!(
            request.get(&path).await.status_code(),
            StatusCode::NOT_FOUND
        );
        assert!(reload(&ctx, &student).await.unwrap().avatar_at.is_none());

        // Deleting the account also deletes the picture.
        post(&request, "/account/avatar", &[("hair", "bob")]).await;
        assert_eq!(avatars::Entity::find().count(&ctx.db).await.unwrap(), 1);
        post(&request, "/account/delete", &[("current", "sehr-geheim-1")]).await;
        assert_eq!(avatars::Entity::find().count(&ctx.db).await.unwrap(), 0);
    })
    .await;
}

#[tokio::test]
async fn unconfirmed_users_get_a_new_link_and_correct_their_address() {
    with_app(|request, ctx| async move {
        register_user(&ctx, "eve@example.com", "student").await;
        let user = setup(&request, &ctx, "teacher").await;
        let mails = || ctx.mailer.as_ref().unwrap().deliveries();
        let change = |email: &'static str, current: &'static str| {
            let form = [("email", email), ("current", current)];
            request.post("/account/email").form(&form)
        };
        assert!(visit(&request, "/account")
            .await
            .contains("/account/email/resend"));

        post(&request, "/account/email/resend", &[]).await;
        assert_eq!(mails().count, 1);
        let first = reload(&ctx, &user).await.unwrap();
        // Whoever has the wrong address may have asked for a new password.
        let first = first
            .into_active_model()
            .set_forgot_password_sent(&ctx.db)
            .await
            .unwrap();

        for (email, password, problem) in [
            ("neu@example.com", "falsch", "Passwort ist falsch"),
            ("keine-adresse", "sehr-geheim-1", "gültige E-Mail-Adresse"),
            ("Eve@example.com", "sehr-geheim-1", "bereits ein Konto"),
        ] {
            change(email, password).await;
            assert!(visit(&request, "/account").await.contains(problem));
        }
        assert_eq!(mails().count, 1);
        assert_eq!(reload(&ctx, &user).await.unwrap().email, "ada@example.com");

        change(" Neu@example.com ", "sehr-geheim-1").await;
        assert_eq!(mails().count, 2);
        assert!(mails().messages[1].contains("neu@example.com"));
        let changed = reload(&ctx, &user).await.unwrap();
        assert_eq!(changed.email, "neu@example.com");
        assert!(changed.email_verified_at.is_none() && changed.reset_token.is_none());

        let old = first.email_verification_token.unwrap();
        request.get(&format!("/verify/{old}")).await;
        let user = reload(&ctx, &user).await.unwrap();
        assert!(user.email_verified_at.is_none());
        let new = changed.email_verification_token.unwrap();
        request.get(&format!("/verify/{new}")).await;
        let user = reload(&ctx, &user).await.unwrap();
        assert!(user.email_verified_at.is_some());

        // Afterwards the address is fixed.
        change("noch@example.com", "sehr-geheim-1").await;
        post(&request, "/account/email/resend", &[]).await;
        assert_eq!(mails().count, 2);
        assert_eq!(reload(&ctx, &user).await.unwrap().email, "neu@example.com");
        assert!(!visit(&request, "/account")
            .await
            .contains("/account/email/resend"));
    })
    .await;
}

#[tokio::test]
async fn links_to_confirm_the_address_are_limited() {
    with_app(|request, ctx| async move {
        setup(&request, &ctx, "student").await;
        for _ in 0..7 {
            post(&request, "/account/email/resend", &[]).await;
        }
        assert_eq!(ctx.mailer.as_ref().unwrap().deliveries().count, 5);
        assert!(visit(&request, "/account").await.contains("zu viele"));
    })
    .await;
}
