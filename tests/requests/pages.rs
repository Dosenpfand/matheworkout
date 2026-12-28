use axum::http::StatusCode;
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
