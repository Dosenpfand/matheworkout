use axum::http::StatusCode;
use loco_rs::TestServer;
use matheworkout::{
    models::{
        reports::{self, KINDS},
        user_achievements, users,
    },
    tasks::content_import::import,
};
use sea_orm::{EntityTrait, PaginatorTrait};

use super::{post, register_user, visit, with_app};

const QUESTION: &str = "ahs-2026-pt1-20";

async fn sign_in(request: &TestServer, user: &users::Model) {
    let form = [
        ("email", user.email.as_str()),
        ("password", "sehr-geheim-1"),
    ];
    post(request, "/login", &form).await;
}

#[tokio::test]
async fn mistakes_reach_the_admins() {
    with_app(|request, ctx| async move {
        import(&ctx.db, false).await.unwrap();
        let student = register_user(&ctx, "student@example.com", "student").await;
        let admin = register_user(&ctx, "admin@example.com", "admin").await;
        sign_in(&request, &student).await;
        let count = || async { reports::Entity::find().count(&ctx.db).await.unwrap() };
        let path = format!("/items/{QUESTION}/report");

        let page = visit(&request, &format!("/tasks/{QUESTION}")).await;
        assert!(page.contains(&path));
        for (kind, label) in KINDS {
            let option = format!("<option value=\"{kind}\">{label}</option>");
            assert!(page.contains(&option), "{option}");
        }

        // The second one replaces the first.
        post(&request, &path, &[("kind", "other"), ("text", "?")]).await;
        assert!(visit(&request, "/")
            .await
            .contains("Danke für deine Meldung"));
        let form = [("kind", "solution"), ("text", " <b>0,3</b> wäre richtig ")];
        let res = request
            .post(&path)
            .add_header("hx-request", "true")
            .form(&form)
            .await;
        assert!(res.text().starts_with("<p") && res.text().contains("Danke"));
        assert_eq!(count().await, 1);

        let fixed = [("confirmed", "true")];
        let bad = request.post(&path).form(&[("kind", "x")]).await;
        assert_eq!(bad.status_code(), StatusCode::BAD_REQUEST);
        let unknown = request.post("/items/x/report").form(&form).await;
        assert_eq!(unknown.status_code(), StatusCode::NOT_FOUND);
        for path in ["/admin/reports", "/admin/reports/1/resolve"] {
            let status = if path.ends_with("resolve") {
                request.post(path).form(&fixed).await.status_code()
            } else {
                request.get(path).await.status_code()
            };
            assert_eq!(status, StatusCode::FORBIDDEN, "{path}");
        }
        let export = visit(&request, "/account/export").await;
        assert!(export.contains("wäre richtig"));

        sign_in(&request, &admin).await;
        assert!(visit(&request, "/")
            .await
            .contains("Eine offene Fehlermeldung"));
        let page = visit(&request, "/admin/reports").await;
        for text in [
            "student@example.com",
            "Die Lösung stimmt nicht",
            "&lt;b&gt;0,3",
            "content/ahs/2026-pt1/20.yaml",
        ] {
            assert!(page.contains(text), "{text}");
        }
        let id = reports::Entity::find()
            .one(&ctx.db)
            .await
            .unwrap()
            .unwrap()
            .id;
        post(&request, &format!("/admin/reports/{id}/resolve"), &fixed).await;
        // A second click changes nothing.
        let wrong = [("confirmed", "false")];
        post(&request, &format!("/admin/reports/{id}/resolve"), &wrong).await;
        let names = user_achievements::Model::names(&ctx.db, student.id).await;
        assert_eq!(names.unwrap(), ["bug-finder"]);
        let page = visit(&request, "/admin/reports").await;
        assert!(page.contains("(behoben)") && !page.contains("student@example.com"));
        assert!(!visit(&request, "/").await.contains("Fehlermeldung"));

        // Not a mistake: nothing for whoever reported it.
        let teacher = register_user(&ctx, "teacher@example.com", "teacher").await;
        sign_in(&request, &teacher).await;
        post(&request, &path, &[("kind", "text")]).await;
        sign_in(&request, &admin).await;
        let open = reports::Model::list(&ctx.db, true).await.unwrap();
        let resolve = format!("/admin/reports/{}/resolve", open[0].id);
        post(&request, &resolve, &wrong).await;
        assert!(visit(&request, "/admin/reports")
            .await
            .contains("(kein Fehler)"));
        let names = user_achievements::Model::names(&ctx.db, teacher.id).await;
        assert!(names.unwrap().is_empty());

        // After that a new one is possible; it survives the account without the name.
        sign_in(&request, &student).await;
        post(&request, &path, &[("kind", "text")]).await;
        assert_eq!(count().await, 3);
        let delete = [("current", "sehr-geheim-1")];
        post(&request, "/account/delete", &delete).await;
        sign_in(&request, &admin).await;
        assert!(visit(&request, "/admin/reports")
            .await
            .contains("Konto gelöscht"));
    })
    .await;
}

#[tokio::test]
async fn nobody_floods_the_admins() {
    with_app(|request, ctx| async move {
        import(&ctx.db, false).await.unwrap();
        let student = register_user(&ctx, "student@example.com", "student").await;
        sign_in(&request, &student).await;
        for number in 1..=18 {
            let path = format!("/items/ahs-2026-pt1-{number:02}/report");
            post(&request, &path, &[("kind", "text")]).await;
            post(&request, &path, &[("kind", "text")]).await;
        }
        let count = reports::Entity::find().count(&ctx.db).await.unwrap();
        assert_eq!(count, 15);
        assert!(visit(&request, "/").await.contains("schon viele Fehler"));
    })
    .await;
}
