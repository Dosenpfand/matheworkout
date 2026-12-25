//! The student's statistics as the templates in `home/` show them, and the
//! example for visitors.
use chrono::{Datelike, Duration};
use loco_rs::prelude::*;
use serde_json::{json, Value};

use crate::models::{
    answers::{Day, Recent},
    topics::{self, Progress},
};

const WEAK_TOPICS_SHOWN: usize = 5;
/// Fewer answers say nothing about a trend.
const TREND_MIN_ANSWERS: i64 = 5;
const MONTHS: [&str; 12] = [
    "Jän", "Feb", "März", "Apr", "Mai", "Juni", "Juli", "Aug", "Sep", "Okt", "Nov", "Dez",
];

/// Sums numbers per subject area, in the order the areas appear.
fn by_area<'a, const N: usize>(
    rows: impl Iterator<Item = (&'a str, [i64; N])>,
) -> Vec<(&'static str, [i64; N])> {
    let mut areas: Vec<(&str, [i64; N])> = Vec::new();
    for (code, numbers) in rows {
        let name = topics::area(code);
        let at = areas.iter().position(|a| a.0 == name).unwrap_or_else(|| {
            areas.push((name, [0; N]));
            areas.len() - 1
        });
        for (sum, number) in areas[at].1.iter_mut().zip(numbers) {
            *sum += number;
        }
    }
    areas
}

/// Rows for `home/areas.html`: solved, wrong and open questions per subject area.
#[must_use]
pub fn areas(topics: &[Progress]) -> Value {
    let rows = topics
        .iter()
        .map(|t| (t.code.as_str(), [t.solved, t.failed, t.total]));
    by_area(rows)
        .into_iter()
        .map(|(name, [solved, failed, total])| area(name, solved, failed, total))
        .collect()
}

fn area(name: &str, solved: i64, failed: i64, total: i64) -> Value {
    json!({ "name": name, "solved": solved, "failed": failed, "total": total })
}

/// Rows for `home/weak.html`: the topics with the most questions that were
/// tried but never solved.
#[must_use]
pub fn weak_topics(topics: &[Progress]) -> Value {
    let mut weak: Vec<_> = topics.iter().filter(|t| t.failed > 0).collect();
    weak.sort_by_key(|t| std::cmp::Reverse(t.failed));
    weak.into_iter()
        .take(WEAK_TOPICS_SHOWN)
        .map(|t| {
            json!({
                "name": t.name,
                "code": t.code,
                "failed": t.failed,
                "url": format!("/random?topic={}", t.id),
            })
        })
        .collect()
}

/// Rows for `home/trend.html`. Nothing when no area has enough answers.
#[must_use]
pub fn trends(recent: &[Recent]) -> Value {
    let rows = recent.iter().map(|r| {
        let numbers = [r.correct, r.total, r.correct_before, r.total_before];
        (r.code.as_str(), numbers)
    });
    let percent =
        |correct: i64, total: i64| (total >= TREND_MIN_ANSWERS).then(|| correct * 100 / total);
    by_area(rows)
        .into_iter()
        .map(|(name, [correct, total, correct_before, total_before])| {
            (
                name,
                percent(correct_before, total_before),
                percent(correct, total),
            )
        })
        .filter(|(_, before, now)| before.is_some() || now.is_some())
        .map(|(name, before, now)| trend(name, before, now))
        .collect()
}

fn trend(name: &str, before: Option<i64>, now: Option<i64>) -> Value {
    let change = before.zip(now).map(|(before, now)| now - before);
    json!({ "name": name, "before": before, "now": now, "change": change })
}

/// Data for `home/calendar.html` from one entry per day, starting on a Monday.
#[must_use]
pub fn calendar(days: &[Day], weeks_in_a_row: i64) -> Value {
    let cells: Vec<_> = days
        .iter()
        .map(|d| {
            let level = match d.answers {
                0 => 0,
                1..=4 => 1,
                5..=9 => 2,
                10..=19 => 3,
                _ => 4,
            };
            json!({ "date": d.date.format("%d.%m.").to_string(), "answers": d.answers, "level": level })
        })
        .collect();
    // A month is named above its first full week.
    let months: Vec<_> = days
        .chunks(7)
        .enumerate()
        .filter(|(_, week)| week[0].date.day() <= 7)
        .map(|(i, week)| json!({ "column": i + 2, "name": MONTHS[week[0].date.month0() as usize] }))
        .collect();
    json!({
        "days": cells,
        "months": months,
        "active_days": days.iter().filter(|d| d.answers > 0).count(),
        "weeks": weeks_in_a_row,
    })
}

/// Data for `home/goal.html`.
#[must_use]
pub fn goal(days: &[Day], matura_on: Option<Date>, weekly_goal: Option<i32>) -> Value {
    let days_left = days
        .last()
        .zip(matura_on)
        .map(|(today, matura)| (matura - today.date).num_days())
        .filter(|left| *left >= 0);
    let this_week: i64 = days
        .chunks(7)
        .last()
        .map_or(0, |week| week.iter().map(|d| d.answers).sum());
    let weekly = weekly_goal.map(i64::from).filter(|goal| *goal > 0);
    json!({
        "days_left": days_left,
        "weekly": weekly,
        "this_week": this_week,
        "percent": weekly.map(|goal| (this_week * 100 / goal).min(100)),
    })
}

/// What the start page shows to visitors: a made-up student a while before the
/// exam. The dates are fixed, so that the parts always fit together.
#[must_use]
pub fn example() -> Value {
    const ANSWERS: [i64; 82] = [
        3, 0, 0, 6, 0, 0, 0, //
        0, 4, 0, 0, 0, 7, 0, //
        5, 0, 2, 0, 0, 0, 0, //
        0, 0, 0, 0, 0, 0, 0, //
        0, 8, 0, 3, 0, 0, 11, //
        4, 0, 0, 12, 0, 0, 0, //
        0, 6, 0, 0, 0, 9, 14, //
        0, 3, 10, 0, 0, 0, 5, //
        7, 0, 0, 13, 0, 0, 22, //
        0, 5, 8, 0, 0, 16, 0, //
        4, 0, 11, 6, 0, 0, 20, //
        0, 5, 0, 6, 3,
    ];
    let monday = Date::from_ymd_opt(2026, 9, 28).unwrap_or_default();
    let days: Vec<_> = (0..)
        .zip(ANSWERS)
        .map(|(i, answers)| Day {
            date: monday + Duration::days(i),
            answers,
        })
        .collect();
    let weak = |name: &str, code: &str, failed: i64| json!({ "name": name, "code": code, "failed": failed });
    json!({
        "areas": [
            area("Algebra und Geometrie", 41, 9, 84),
            area("Funktionale Abhängigkeiten", 58, 12, 110),
            area("Analysis", 22, 17, 78),
            area("Wahrscheinlichkeit und Statistik", 35, 6, 72),
        ],
        "weak_topics": [
            weak("Ableitungsfunktion und Stammfunktion", "AN 3.1", 6),
            weak("Änderungsraten im Kontext", "AN 1.3", 4),
        ],
        "trends": [
            trend("Algebra und Geometrie", Some(58), Some(71)),
            trend("Funktionale Abhängigkeiten", Some(62), Some(64)),
            trend("Analysis", Some(45), Some(41)),
            trend("Wahrscheinlichkeit und Statistik", Some(50), Some(66)),
        ],
        "calendar": calendar(&days, 8),
        "goal": goal(&days, days.last().map(|d| d.date + Duration::days(138)), Some(20)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_example_is_consistent() {
        let example = example();
        assert_eq!(example["goal"]["this_week"], 14);
        assert_eq!(example["goal"]["percent"], 70);
        assert_eq!(example["goal"]["days_left"], 138);
        let names: Vec<_> = example["calendar"]["months"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["Okt", "Nov", "Dez"]);
    }

    #[test]
    fn goals_can_be_missing_or_over() {
        let today = Date::from_ymd_opt(2027, 5, 5).unwrap();
        let day = |answers| Day {
            date: today,
            answers,
        };
        let none = goal(&[day(3)], None, None);
        assert!(none["days_left"].is_null() && none["weekly"].is_null());
        let over = goal(&[day(30)], Some(today - Duration::days(1)), Some(20));
        assert!(over["days_left"].is_null());
        assert_eq!(over["percent"], 100);
    }

    #[test]
    fn trends_need_enough_answers() {
        let recent = |code: &str, numbers: [i64; 4]| Recent {
            code: code.to_string(),
            correct: numbers[0],
            total: numbers[1],
            correct_before: numbers[2],
            total_before: numbers[3],
        };
        let rows = trends(&[
            recent("AG 1.1", [2, 3, 1, 4]),
            recent("AG 2.1", [3, 7, 1, 1]),
            recent("AN 1.1", [4, 4, 4, 4]),
            recent("FA 1.1", [5, 5, 0, 0]),
        ]);
        assert_eq!(rows.as_array().unwrap().len(), 2);
        assert_eq!(rows[0]["change"], 50 - 40);
        assert_eq!(rows[1]["now"], 100);
        assert!(rows[1]["change"].is_null());
    }
}
