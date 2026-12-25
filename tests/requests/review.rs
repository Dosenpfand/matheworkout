use matheworkout::content;

use super::with_app;

#[tokio::test]
async fn every_task_can_be_reviewed() {
    with_app(|request, _ctx| async move {
        request.get("/review").await.assert_status_ok();
        for (school, name) in content::exam_names().unwrap() {
            for task in content::Exam::load(&school, &name).unwrap().tasks {
                let path = format!("/review/{school}/{name}/{}", task.number);
                request.get(&path).await.assert_status_ok();
            }
        }
        request
            .get("/review/ahs/none/1")
            .await
            .assert_status_not_found();
    })
    .await;
}
