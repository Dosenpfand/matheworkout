use loco_rs::{app::AppContext, TestServer};
use matheworkout::models::{attempts, users};
use sea_orm::{ConnectionTrait, EntityTrait, PaginatorTrait};

use super::with_app;

const EMAIL: &str = "Ada@Example.com";
const PASSWORD: &str = "sehr-geheim-1";

fn registration(role: &str) -> Vec<(&'static str, String)> {
    vec![
        ("first_name", "Ada".into()),
        ("last_name", "Lovelace".into()),
        ("email", EMAIL.into()),
        ("password", PASSWORD.into()),
        ("password_confirmation", PASSWORD.into()),
        ("role", role.into()),
        ("school_type", "ahs".into()),
    ]
}

async fn register(request: &TestServer) {
    let res = request
        .post("/register")
        .form(&registration("student"))
        .await;
    assert_eq!(res.status_code(), 303, "{}", res.text());
}

async fn login(request: &TestServer, password: &str) -> u16 {
    let res = request
        .post("/login")
        .form(&[("email", EMAIL), ("password", password), ("return_to", "/")])
        .await;
    res.status_code().as_u16()
}

async fn user(ctx: &AppContext) -> users::Model {
    users::Model::find_by_email(&ctx.db, EMAIL).await.unwrap()
}

#[tokio::test]
async fn register_verify_logout_login() {
    with_app(|request, ctx| async move {
        register(&request).await;
        let home = request.get("/").await.text();
        assert!(home.contains("Hallo Ada"), "signed in after registering");
        assert!(
            home.contains("bestätige noch deine E-Mail"),
            "flash is shown"
        );
        assert!(
            !request.get("/").await.text().contains("bestätige noch"),
            "flash is shown only once"
        );

        let created = user(&ctx).await;
        assert_eq!(created.email, "ada@example.com");
        let token = created.email_verification_token.clone().unwrap();
        let mails = ctx.mailer.as_ref().unwrap().deliveries();
        assert_eq!(mails.count, 1);
        assert!(created.email_verified_at.is_none());
        request.get(&format!("/verify/{token}")).await;
        assert!(user(&ctx).await.email_verified_at.is_some());

        request.post("/logout").await;
        assert!(!request.get("/").await.text().contains("Hallo Ada"));
        assert_eq!(login(&request, "falsch-falsch").await, 422);
        assert_eq!(login(&request, PASSWORD).await, 303);
        assert!(request.get("/").await.text().contains("Hallo Ada"));
    })
    .await;
}

#[tokio::test]
async fn password_reset_changes_password_and_ends_sessions() {
    with_app(|mut request, ctx| async move {
        register(&request).await;
        request.clear_cookies();

        let unknown = request.post("/forgot").form(&[("email", "x@y.at")]).await;
        let known = request.post("/forgot").form(&[("email", EMAIL)]).await;
        assert_eq!(unknown.status_code(), known.status_code());
        assert_eq!(unknown.header("location"), known.header("location"));

        // Another device, signed in with the old password.
        request.clear_cookies();
        let other = request
            .post("/login")
            .form(&[("email", EMAIL), ("password", PASSWORD)])
            .await
            .cookies();
        request.clear_cookies();
        request.add_cookies(other.clone());
        assert!(request.get("/").await.text().contains("Hallo Ada"));
        request.clear_cookies();
        let token = user(&ctx).await.reset_token.unwrap();
        let path = format!("/reset/{token}");
        assert!(request.get(&path).await.text().contains("Neues Passwort"));
        let short = request
            .post(&path)
            .form(&[("password", "kurz"), ("password_confirmation", "kurz")])
            .await;
        assert_eq!(short.status_code(), 422);
        let new = [
            ("password", "ganz-neu-123"),
            ("password_confirmation", "ganz-neu-123"),
        ];
        assert_eq!(request.post(&path).form(&new).await.status_code(), 303);
        request.clear_cookies();
        request.add_cookies(other);
        assert!(
            !request.get("/").await.text().contains("Hallo Ada"),
            "the reset ends sessions on other devices"
        );

        assert_eq!(login(&request, PASSWORD).await, 422, "old password is dead");
        assert_eq!(login(&request, "ganz-neu-123").await, 303);
        // Used up.
        let again = request.post(&path).form(&new).await;
        assert_eq!(again.header("location"), "/forgot");
    })
    .await;
}

#[tokio::test]
async fn registration_rejects_bad_input() {
    with_app(|request, ctx| async move {
        let admin = request.post("/register").form(&registration("admin")).await;
        assert_eq!(admin.status_code(), 422, "nobody can register as admin");
        assert!(users::Model::find_by_email(&ctx.db, EMAIL).await.is_err());

        register(&request).await;
        let twice = request
            .post("/register")
            .form(&registration("student"))
            .await;
        assert_eq!(twice.status_code(), 422);
        assert!(twice.text().contains("bereits ein Konto"));
    })
    .await;
}

#[tokio::test]
async fn cross_site_posts_are_refused() {
    with_app(|request, _ctx| async move {
        let res = request
            .post("/login")
            .add_header("sec-fetch-site", "cross-site")
            .form(&[("email", EMAIL), ("password", PASSWORD)])
            .await;
        assert_eq!(res.status_code(), 403);
    })
    .await;
}

#[tokio::test]
async fn passwords_cannot_be_guessed_endlessly() {
    with_app(|request, ctx| async move {
        register(&request).await;
        request.post("/logout").await;
        // Signing in starts the count again.
        for _ in 0..9 {
            assert_eq!(login(&request, "falsch-falsch").await, 422);
        }
        assert_eq!(login(&request, PASSWORD).await, 303);
        request.post("/logout").await;
        for _ in 0..10 {
            assert_eq!(login(&request, "falsch-falsch").await, 422);
        }
        assert_eq!(login(&request, "falsch-falsch").await, 429);
        assert_eq!(login(&request, PASSWORD).await, 429, "even the right one");

        // A new password ends the wait, and so does time.
        let count = attempts::Entity::find().count(&ctx.db).await.unwrap();
        assert_eq!(count, 10, "refused attempts do not prolong it");
        request.post("/forgot").form(&[("email", EMAIL)]).await;
        let token = user(&ctx).await.reset_token.unwrap();
        let new = [("password", PASSWORD), ("password_confirmation", PASSWORD)];
        request.post(&format!("/reset/{token}")).form(&new).await;
        assert_eq!(login(&request, PASSWORD).await, 303);
    })
    .await;
}

#[tokio::test]
async fn reset_mails_are_limited() {
    with_app(|request, ctx| async move {
        register(&request).await;
        request.post("/logout").await;
        let ask = |email: &'static str, ip: &'static str| {
            request
                .post("/forgot")
                .add_header("x-forwarded-for", ip)
                .form(&[("email", email)])
        };
        // Accounts that do not exist answer the same way.
        for email in [EMAIL, "x@y.at"] {
            for _ in 0..3 {
                assert_eq!(ask(email, "203.0.113.7").await.status_code(), 303);
            }
        }
        let token = user(&ctx).await.reset_token;
        for email in [EMAIL, "x@y.at"] {
            // Neither another address nor another spelling helps.
            let refused = ask(email, "203.0.113.8").await;
            assert_eq!(refused.status_code(), 429);
            assert!(refused.text().contains("zu viele Anfragen"));
        }
        assert_eq!(
            ask(" ADA@Example.com ", "203.0.113.8").await.status_code(),
            429
        );
        assert_eq!(
            user(&ctx).await.reset_token,
            token,
            "the last link still works"
        );

        let later = "UPDATE attempts SET created_at = now() - interval '61 minutes'";
        ctx.db.execute_unprepared(later).await.unwrap();
        assert_eq!(ask(EMAIL, "203.0.113.7").await.status_code(), 303);
        assert_ne!(user(&ctx).await.reset_token, token);

        let sql = "INSERT INTO attempts (kind, key) SELECT 'reset-ip', '203.0.113.9'
            FROM generate_series(1, 50)";
        ctx.db.execute_unprepared(sql).await.unwrap();
        assert_eq!(ask("new@y.at", "203.0.113.9").await.status_code(), 429);
        assert_eq!(ask("new@y.at", "203.0.113.10").await.status_code(), 303);
    })
    .await;
}

#[tokio::test]
async fn one_address_cannot_try_many_accounts() {
    with_app(|request, ctx| async move {
        register(&request).await;
        request.post("/logout").await;
        let from = |ip: &'static str| {
            request
                .post("/login")
                .add_header("x-forwarded-for", ip)
                .form(&[("email", EMAIL), ("password", PASSWORD)])
        };
        let sql = "INSERT INTO attempts (kind, key) SELECT 'login-ip', '203.0.113.7'
            FROM generate_series(1, 100)";
        ctx.db.execute_unprepared(sql).await.unwrap();
        assert_eq!(from("203.0.113.7").await.status_code(), 429);
        assert_eq!(from("203.0.113.8").await.status_code(), 303);
        ctx.db
            .execute_unprepared("UPDATE attempts SET created_at = now() - interval '16 minutes'")
            .await
            .unwrap();
        assert_eq!(from("203.0.113.7").await.status_code(), 303);
    })
    .await;
}
