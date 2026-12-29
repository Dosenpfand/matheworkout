use axum::http::StatusCode;
use loco_rs::TestServer;
use matheworkout::models::{duels, learning_groups};
use serde_json::Value;

use super::{post, register_user, visit, with_app};

#[tokio::test]
async fn site_can_be_installed() {
    with_app(|request, _ctx| async move {
        let home = request.get("/").await.text();
        assert!(home.contains(r#"<link rel="manifest" href="/static/manifest.webmanifest">"#));

        let res = request.get("/static/manifest.webmanifest").await;
        assert_eq!(res.status_code(), StatusCode::OK);
        assert_eq!(res.header("content-type"), "application/manifest+json");
        let manifest: Value = serde_json::from_str(&res.text()).unwrap();
        assert!(manifest["name"].is_string());
        assert_eq!(manifest["start_url"], "/");
        assert_eq!(manifest["scope"], "/");
        assert_eq!(manifest["display"], "standalone");

        let icons = manifest["icons"].as_array().unwrap();
        assert!(icons.iter().any(|icon| icon["purpose"] == "maskable"));
        for icon in icons {
            let src = icon["src"].as_str().unwrap();
            let res = request.get(&format!("/static/{src}")).await;
            assert_eq!(res.status_code(), StatusCode::OK, "{src}");
            assert_eq!(res.header("content-type"), "image/png", "{src}");
        }
    })
    .await;
}

#[tokio::test]
async fn start_page_and_dashboard_can_offer_the_installation() {
    with_app(|request, ctx| async move {
        // Hidden until the browser says that it is possible.
        let home = visit(&request, "/").await;
        assert!(home.contains(r#"<div class="install-button" data-install hidden>"#));

        register_user(&ctx, "ada@example.com", "student").await;
        let login = [("email", "ada@example.com"), ("password", "sehr-geheim-1")];
        post(&request, "/login", &login).await;
        let home = visit(&request, "/").await;
        assert!(home.contains(r#"<div class="mb-4" data-install hidden>"#));
    })
    .await;
}

#[tokio::test]
async fn example_duel_shows_avatars() {
    with_app(|request, _ctx| async move {
        let home = request.get("/").await.text();
        let pictures = home.matches(r#"<img class="avatar" src="data:image/svg"#);
        assert_eq!(pictures.count(), 2);
    })
    .await;
}

/// Fetches a page like the preview of a messenger does: signed out, accepting anything, and
/// following a redirect.
async fn preview(request: &TestServer, path: &str) -> String {
    let res = request.get(path).add_header("accept", "*/*").await;
    if res.status_code() == StatusCode::OK {
        return res.text();
    }
    assert_eq!(res.status_code(), StatusCode::SEE_OTHER, "{path}");
    let to = res.header("location").to_str().unwrap().to_string();
    visit(request, &to).await
}

fn og(page: &str, property: &str) -> String {
    let start = format!(r#"<meta property="og:{property}" content=""#);
    let (_, rest) = page.split_once(&start).expect(property);
    rest.split_once('"').unwrap().0.to_string()
}

#[tokio::test]
async fn links_have_a_preview() {
    with_app(|request, ctx| async move {
        let ada = register_user(&ctx, "ada@example.com", "teacher").await;
        let group = learning_groups::Model::create(&ctx.db, &ada, "7A <b>")
            .await
            .unwrap();
        let duel = duels::Model::create(&ctx.db, &ada, 5, 60).await.unwrap();
        let general = "Übe für die Mathematik-Matura";
        for (path, title) in [
            ("/".to_string(), general),
            ("/exams".into(), general),
            ("/join/unknown".into(), general),
            (
                format!("/join/{}", group.join_token),
                "Tritt der Klasse „7A &lt;b&gt;“ bei",
            ),
            (
                format!("/duels/invitation/{}", duel.token),
                "Du bist zum Mathe-Duell herausgefordert!",
            ),
            ("/assignments/1".into(), "Deine Mathe-Hausübung"),
        ] {
            let page = preview(&request, &path).await;
            assert_eq!(og(&page, "title"), title, "{path}");
            assert!(!page.contains("Lovelace"), "{path}");
            // Messengers want a complete address and a picture that is not too large.
            let image = og(&page, "image");
            let image = image.strip_prefix("http://localhost:5150").unwrap();
            let res = request.get(image).await;
            assert_eq!(res.status_code(), StatusCode::OK, "{image}");
            assert_eq!(res.header("content-type"), "image/png");
            assert!(res.as_bytes().len() < 300_000, "{image}");
        }

        // `app.js` reloads the page when HTMX gets a 401.
        let res = request
            .get("/exams")
            .add_header("accept", "*/*")
            .add_header("hx-request", "true")
            .await;
        assert_eq!(res.status_code(), StatusCode::UNAUTHORIZED);
    })
    .await;
}
