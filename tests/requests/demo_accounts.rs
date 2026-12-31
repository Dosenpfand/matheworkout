use matheworkout::{
    models::{learning_groups, users},
    tasks::demo_accounts::create,
};
use sea_orm::{EntityTrait, PaginatorTrait};

use super::{post, register_user, visit, with_app};

#[tokio::test]
async fn demo_accounts_can_sign_in() {
    with_app(|request, ctx| async move {
        let accounts = create(&ctx.db).await.unwrap();
        let passwords: std::collections::HashSet<_> =
            accounts.iter().map(|a| &a.password).collect();
        assert_eq!((accounts.len(), passwords.len()), (10, 10));

        for (role, path) in [("admin", "/admin/users"), ("teacher", "/groups")] {
            let account = accounts.iter().find(|a| a.user.role == role).unwrap();
            assert!(account.user.email_verified_at.is_some());
            assert!(account.to_string().contains(&account.password));
            let form = [
                ("email", account.user.email.as_str()),
                ("password", account.password.as_str()),
            ];
            post(&request, "/login", &form).await;
            visit(&request, path).await;
        }
        let classes = learning_groups::Model::list(&ctx.db, None).await.unwrap();
        let classes: Vec<_> = classes
            .iter()
            .map(|c| (c.name.as_str(), c.members))
            .collect();
        assert_eq!(classes, [("7A", 4), ("8B", 4)]);

        // The next start changes nothing.
        assert!(create(&ctx.db).await.unwrap().is_empty());
        assert_eq!(users::Entity::find().count(&ctx.db).await.unwrap(), 10);
    })
    .await;
}

#[tokio::test]
async fn a_site_with_users_gets_no_demo_accounts() {
    with_app(|_request, ctx| async move {
        register_user(&ctx, "ada@example.com", "student").await;
        assert!(create(&ctx.db).await.unwrap().is_empty());
        assert_eq!(users::Entity::find().count(&ctx.db).await.unwrap(), 1);
    })
    .await;
}
