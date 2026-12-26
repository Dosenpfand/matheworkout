use std::collections::BTreeMap;

use loco_rs::{environment::Environment, prelude::*};
use sea_orm::{DatabaseTransaction, DbBackend, Statement, TransactionTrait, Value};

use crate::{
    content::{self, Exam, ReviewStatus, Topics},
    settings::Settings,
};

pub struct ContentImport;

#[async_trait]
impl Task for ContentImport {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: "content_import".to_string(),
            detail: "Copy the questions from content/ to the database. \
                In production only what was approved at /review, except on a demo"
                .to_string(),
        }
    }

    async fn run(&self, ctx: &AppContext, _vars: &task::Vars) -> Result<()> {
        let approved_only =
            ctx.environment == Environment::Production && !Settings::load(ctx)?.import_unapproved;
        let report = import(&ctx.db, approved_only).await?;
        println!("{report:?}");
        Ok(())
    }
}

/// Number of rows changed. All zero when the database was up to date.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    pub topics: u64,
    pub exams: u64,
    pub tasks: u64,
    pub items: u64,
    pub deactivated: u64,
}

async fn execute<const N: usize>(
    txn: &DatabaseTransaction,
    sql: &str,
    values: [Value; N],
) -> Result<u64> {
    let statement = Statement::from_sql_and_values(DbBackend::Postgres, sql, values);
    Ok(txn.execute_raw(statement).await?.rows_affected())
}

fn number(n: impl TryInto<i32>) -> Result<Value> {
    n.try_into()
        .map(Value::from)
        .map_err(|_| Error::string("number too large"))
}

/// Brings the database in line with `content/`: all or nothing. Questions that
/// were flagged or are gone are deactivated, never deleted, so that the
/// answers to them survive. With `approved_only`, a task that waits for a
/// review stays as it is in the database.
///
/// # Errors
/// When the content is invalid or a query fails.
pub async fn import(db: &DatabaseConnection, approved_only: bool) -> Result<Report> {
    let problems = content::check()?;
    if !problems.is_empty() {
        return Err(Error::string(&problems.join("\n")));
    }
    let txn = db.begin().await?;
    let mut report = Report {
        topics: import_topics(&txn, &content::topics()?).await?,
        ..Report::default()
    };
    let mut keep = Vec::new();
    for (school, name) in content::exam_names()? {
        let exam = Exam::load(&school, &name)?;
        import_exam(&txn, &exam, approved_only, &mut report, &mut keep).await?;
    }
    report.deactivated = execute(
        &txn,
        "UPDATE items SET active = false, updated_at = now()
        WHERE active AND NOT (key = ANY(string_to_array($1, ',')))",
        [keep.join(",").into()],
    )
    .await?;
    txn.commit().await?;
    Ok(report)
}

/// `AG 2.10` after `AG 2.9`
fn catalogue_order(code: &str) -> Vec<(String, u32)> {
    code.split([' ', '.', '_'])
        .map(|part| (part.to_string(), part.parse().unwrap_or(0)))
        .map(|(text, n)| if n > 0 { (String::new(), n) } else { (text, 0) })
        .collect()
}

async fn import_topics(txn: &DatabaseTransaction, topics: &Topics) -> Result<u64> {
    let mut changed = 0;
    for (school, names) in topics {
        let sorted: BTreeMap<_, _> = names
            .iter()
            .map(|(code, name)| (catalogue_order(code), (code, name)))
            .collect();
        for (position, (code, name)) in (1..).zip(sorted.into_values()) {
            changed += execute(
                txn,
                "INSERT INTO topics (school, code, name, position) VALUES ($1, $2, $3, $4)
                ON CONFLICT (school, code) DO UPDATE
                SET name = excluded.name, position = excluded.position, updated_at = now()
                WHERE (topics.name, topics.position) IS DISTINCT FROM (excluded.name, excluded.position)",
                [
                    school.clone().into(),
                    code.clone().into(),
                    name.clone().into(),
                    Value::from(position),
                ],
            )
            .await?;
        }
    }
    Ok(changed)
}

async fn import_exam(
    txn: &DatabaseTransaction,
    exam: &Exam,
    approved_only: bool,
    report: &mut Report,
    keep: &mut Vec<String>,
) -> Result<()> {
    let reviews = exam.reviews()?;
    report.exams += execute(
        txn,
        "INSERT INTO exams (school, name, date) VALUES ($1, $2, $3)
        ON CONFLICT (school, name) DO UPDATE SET date = excluded.date, updated_at = now()
        WHERE exams.date <> excluded.date",
        [
            exam.school.clone().into(),
            exam.name.clone().into(),
            exam.date.into(),
        ],
    )
    .await?;

    for task in &exam.tasks {
        let status = task.review_status(&reviews);
        if status == ReviewStatus::Flagged {
            continue;
        }
        let task_key = format!("{}-{:02}", exam.key(), task.number);
        let item_key = |item: &content::Item| {
            item.id
                .as_ref()
                .map_or_else(|| task_key.clone(), |id| format!("{task_key}-{id}"))
        };
        keep.extend(task.items.iter().map(item_key));
        if approved_only && status != ReviewStatus::Approved {
            continue;
        }
        report.tasks += execute(
            txn,
            "INSERT INTO tasks (key, number, title, text, exam_id)
            SELECT $1, $2, $3, $4, id FROM exams WHERE school = $5 AND name = $6
            ON CONFLICT (key) DO UPDATE
            SET title = excluded.title, text = excluded.text, updated_at = now()
            WHERE (tasks.title, tasks.text) IS DISTINCT FROM (excluded.title, excluded.text)",
            [
                task_key.clone().into(),
                number(task.number)?,
                task.title.clone().into(),
                task.text.clone().into(),
                exam.school.clone().into(),
                exam.name.clone().into(),
            ],
        )
        .await?;
        for (position, item) in (1..).zip(&task.items) {
            report.items += execute(
                txn,
                "INSERT INTO items (key, position, kind, content, active, task_id, topic_id)
                SELECT $1, $2, $3, $4, true, t.id, p.id FROM tasks t, topics p
                WHERE t.key = $5 AND p.school = $6 AND p.code = $7
                ON CONFLICT (key) DO UPDATE
                SET position = excluded.position, kind = excluded.kind, content = excluded.content,
                    active = NOT items.hidden, topic_id = excluded.topic_id, updated_at = now()
                WHERE (items.position, items.kind, items.content, items.active, items.topic_id)
                    IS DISTINCT FROM (excluded.position, excluded.kind, excluded.content, NOT items.hidden, excluded.topic_id)",
                [
                    item_key(item).into(),
                    Value::from(position),
                    item.answer.kind().into(),
                    serde_json::to_value(item)?.into(),
                    task_key.clone().into(),
                    exam.school.clone().into(),
                    item.topic.clone().into(),
                ],
            )
            .await?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::catalogue_order;

    #[test]
    fn topics_sort_by_number() {
        assert!(catalogue_order("2.9") < catalogue_order("2.10"));
        assert!(catalogue_order("AG 4.2") < catalogue_order("FA 1.1"));
    }
}
