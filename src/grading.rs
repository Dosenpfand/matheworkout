//! Compares a submitted answer with the solution of an item.
use std::collections::{BTreeSet, HashMap};

use serde::Serialize;

use crate::{
    content::{Answer, Range},
    math_input,
};

/// The submitted form fields of one item, as strings.
#[derive(Debug, Default)]
pub struct Submission(HashMap<String, Vec<String>>);

impl Submission {
    #[must_use]
    pub fn new(fields: Vec<(String, String)>) -> Self {
        let mut map: HashMap<String, Vec<String>> = HashMap::new();
        for (name, value) in fields {
            map.entry(name).or_default().push(value);
        }
        Self(map)
    }

    fn all(&self, name: &str) -> &[String] {
        self.0.get(name).map_or(&[], Vec::as_slice)
    }

    fn one(&self, name: &str) -> &str {
        self.all(name).first().map_or("", |value| value.trim())
    }

    /// Selected option per gap or row, 0 where nothing is selected.
    fn positions(&self, count: usize) -> Vec<usize> {
        (1..=count)
            .map(|n| self.one(&n.to_string()).parse().unwrap_or(0))
            .collect()
    }
}

/// What was submitted, for showing the form again.
#[derive(Debug, Default, Serialize, PartialEq, Eq)]
pub struct Given {
    /// Ticked options, or the selected option per gap or row (0 for none)
    pub chosen: Vec<usize>,
    pub numbers: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Not an answer yet; says what is missing. Neither recorded nor resolved.
    Incomplete(String),
    /// Show the solution and ask the student to judge their own work.
    Reveal,
    Graded(bool),
}

/// How far an answer is, without a word on whether it is right.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Progress {
    Open,
    /// Something is missing or cannot be read
    Partial,
    Done,
    /// Solved on paper
    Paper,
}

fn incomplete(text: &str) -> Verdict {
    Verdict::Incomplete(text.to_string())
}

impl Range {
    fn contains(&self, value: f64) -> bool {
        // Room for floating point errors only: 0,1+0,2 is 0,3.
        let within = |(min, max): (f64, f64)| {
            let slack = 1e-9 * min.abs().max(max.abs()).max(1e-3);
            (min - slack..=max + slack).contains(&value)
        };
        if self.not.is_some_and(|not| within((not, not))) {
            return false;
        }
        within((self.min, self.max)) || self.or.is_some_and(within)
    }
}

impl Answer {
    #[must_use]
    pub fn grade(&self, submission: &Submission) -> (Given, Verdict) {
        let mut given = Given::default();
        let verdict = match self {
            Self::Choice {
                pick,
                correct,
                options,
            } => {
                let chosen: BTreeSet<usize> = submission
                    .all("choice")
                    .iter()
                    .filter_map(|value| value.parse().ok())
                    .filter(|n| (1..=options.len()).contains(n))
                    .collect();
                given.chosen = chosen.iter().copied().collect();
                match pick {
                    Some(1) if chosen.len() != 1 => incomplete("Bitte wähle eine Antwort aus."),
                    Some(n) if chosen.len() != *n => {
                        Verdict::Incomplete(format!("Bitte wähle genau {n} Antworten aus."))
                    }
                    None if chosen.is_empty() => {
                        incomplete("Bitte wähle mindestens eine Antwort aus.")
                    }
                    _ => Verdict::Graded(chosen == correct.iter().copied().collect()),
                }
            }
            Self::Gaps { correct, .. } | Self::Match { correct, .. } => {
                given.chosen = submission.positions(correct.len());
                if given.chosen.contains(&0) {
                    incomplete(if matches!(self, Self::Gaps { .. }) {
                        "Bitte wähle für jede Lücke eine Antwort aus."
                    } else {
                        "Bitte ordne jeder Zeile einen Buchstaben zu."
                    })
                } else {
                    Verdict::Graded(given.chosen == *correct)
                }
            }
            Self::Number { sentence, correct } => {
                given.numbers = (1..=correct.len())
                    .map(|n| submission.one(&n.to_string()).to_string())
                    .collect();
                grade_numbers(sentence, correct, &given.numbers)
            }
            Self::SelfAssessed => match submission.one("verdict") {
                "correct" => Verdict::Graded(true),
                "wrong" => Verdict::Graded(false),
                _ => Verdict::Reveal,
            },
        };
        (given, verdict)
    }
}

impl Answer {
    #[must_use]
    pub fn progress(&self, given: &Given) -> Progress {
        let (filled, complete) = match self {
            Self::SelfAssessed => return Progress::Paper,
            Self::Choice { pick, .. } => (
                !given.chosen.is_empty(),
                pick.is_none_or(|pick| pick == given.chosen.len()),
            ),
            Self::Gaps { .. } | Self::Match { .. } => (
                given.chosen.iter().any(|n| *n > 0),
                !given.chosen.contains(&0),
            ),
            Self::Number { .. } => {
                let readable =
                    |text: &String| math_input::evaluate(text.trim_end_matches('%')).is_some();
                (
                    given.numbers.iter().any(|n| !n.is_empty()),
                    given.numbers.iter().all(readable),
                )
            }
        };
        match (filled, complete) {
            (false, _) => Progress::Open,
            (true, false) => Progress::Partial,
            (true, true) => Progress::Done,
        }
    }
}

fn grade_numbers(sentence: &str, correct: &[Range], texts: &[String]) -> Verdict {
    if texts.iter().any(String::is_empty) {
        return incomplete("Bitte fülle alle Felder aus.");
    }
    let mut all_correct = true;
    for (n, (range, text)) in (1..).zip(correct.iter().zip(texts)) {
        // With the unit % behind the field, `46` and `46 %` mean the same.
        let in_percent = sentence
            .split_once(&format!("__{n}__"))
            .is_some_and(|(_, after)| after.trim_start().starts_with('%'));
        let text = match text.strip_suffix('%') {
            Some(number) if in_percent => number,
            _ => text,
        };
        let Some(value) = math_input::evaluate(text) else {
            return Verdict::Incomplete(format!(
                "„{text}“ können wir nicht als Zahl lesen. Möglich sind zum Beispiel 3,5 oder 7/2 oder 2^3."
            ));
        };
        if !range.contains(value) {
            if !in_percent
                && range.min >= -1.0
                && range.max <= 1.0
                && value.abs() > 1.0
                && range.contains(value / 100.0)
            {
                return Verdict::Incomplete(format!(
                    "Meinst du {text} %? Dann gib bitte auch das Prozentzeichen ein."
                ));
            }
            // `2.430` can be read both ways; `2430` and `2,43` cannot.
            if text.contains('.') && !text.contains(',') && range.contains(value * 1000.0) {
                let plain = text.replace('.', "");
                if math_input::evaluate(&plain).is_some_and(|v| range.contains(v)) {
                    return Verdict::Incomplete(format!(
                        "Meinst du {plain}? Dann gib die Zahl bitte ohne Punkt ein."
                    ));
                }
            }
            all_correct = false;
        }
    }
    Verdict::Graded(all_correct)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::{self, Exam};

    fn grade(answer: &Answer, fields: &[(&str, &str)]) -> Verdict {
        let fields = fields
            .iter()
            .map(|(name, value)| ((*name).to_string(), (*value).to_string()))
            .collect();
        answer.grade(&Submission::new(fields)).1
    }

    fn options(count: usize) -> Vec<String> {
        vec![String::new(); count]
    }

    fn is_incomplete(verdict: &Verdict) -> bool {
        matches!(verdict, Verdict::Incomplete(_))
    }

    #[test]
    fn choice() {
        let two = Answer::Choice {
            pick: Some(2),
            options: options(5),
            correct: vec![2, 5],
        };
        let ticks = |a, b| grade(&two, &[("choice", a), ("choice", b)]);
        assert_eq!(ticks("5", "2"), Verdict::Graded(true));
        assert_eq!(ticks("1", "2"), Verdict::Graded(false));
        assert!(is_incomplete(&ticks("2", "2")));
        assert!(is_incomplete(&ticks("2", "9")));

        let any = Answer::Choice {
            pick: None,
            options: options(5),
            correct: vec![1, 2, 3],
        };
        assert_eq!(grade(&any, &[("choice", "1")]), Verdict::Graded(false));
        assert!(is_incomplete(&grade(&any, &[])));
    }

    #[test]
    fn gaps_and_match() {
        let gaps = Answer::Gaps {
            sentence: String::new(),
            options: vec![options(3), options(3)],
            correct: vec![2, 1],
        };
        assert_eq!(
            grade(&gaps, &[("1", "2"), ("2", "1")]),
            Verdict::Graded(true)
        );
        assert_eq!(
            grade(&gaps, &[("1", "1"), ("2", "2")]),
            Verdict::Graded(false)
        );
        assert!(is_incomplete(&grade(&gaps, &[("1", "2")])));

        let rows = Answer::Match {
            rows: options(2),
            options: options(4),
            correct: vec![4, 1],
        };
        assert_eq!(
            grade(&rows, &[("1", "4"), ("2", "1")]),
            Verdict::Graded(true)
        );
        assert!(is_incomplete(&grade(&rows, &[("1", "4"), ("2", "")])));
    }

    fn number(sentence: &str, min: f64, max: f64, text: &str) -> Verdict {
        let answer = Answer::Number {
            sentence: sentence.to_string(),
            correct: vec![Range {
                min,
                max,
                or: None,
                not: None,
            }],
        };
        grade(&answer, &[("1", text)])
    }

    #[test]
    fn numbers() {
        for text in ["0,2448", "24,48 %", "180/735", "12/49"] {
            assert_eq!(
                number("__1__", 0.24, 0.245, text),
                Verdict::Graded(true),
                "{text}"
            );
        }
        assert_eq!(number("__1__", 0.24, 0.245, "0,3"), Verdict::Graded(false));
        assert_eq!(number("__1__", 0.24, 0.245, "30"), Verdict::Graded(false));
        assert_eq!(number("__1__", 0.3, 0.3, "0,1+0,2"), Verdict::Graded(true));
        assert_eq!(number("__1__", 0.0, 0.0, "0"), Verdict::Graded(true));
        // Right, but the percent sign is missing.
        assert!(is_incomplete(&number("__1__", 0.24, 0.245, "24,48")));
        assert!(is_incomplete(&number("__1__", -0.604, -0.6, "-60,3")));
        assert!(is_incomplete(&number("__1__", 0.24, 0.245, "viel")));
        assert!(is_incomplete(&number("__1__", 0.24, 0.245, " ")));
    }

    #[test]
    fn numbers_with_two_right_values() {
        let range = Range {
            min: 0.38,
            max: 0.39,
            or: Some((-45.1, -45.1)),
            not: None,
        };
        assert_eq!(range.to_string(), "0,38 bis 0,39 oder -45,1");
        assert!(range.contains(0.385) && range.contains(-45.1));
        assert!(!range.contains(0.4) && !range.contains(45.1));
    }

    #[test]
    fn points_between_thousands() {
        for text in ["2430", "2.430,00", "2 430"] {
            assert_eq!(
                number("__1__ €", 2430.0, 2430.0, text),
                Verdict::Graded(true),
                "{text}"
            );
        }
        assert!(is_incomplete(&number("__1__ €", 2430.0, 2430.0, "2.430")));
        assert_eq!(number("__1__", 2.43, 2.43, "2.430"), Verdict::Graded(true));
        assert_eq!(
            number("__1__", 1.5e6, 1.5e6, "1.500.000"),
            Verdict::Graded(true)
        );
        assert_eq!(number("__1__", 3.0, 3.0, "2.4"), Verdict::Graded(false));
    }

    #[test]
    fn huge_numbers() {
        let range = Range {
            min: 1e26,
            max: 1e26,
            or: None,
            not: None,
        };
        assert_eq!(range.to_string(), "1 · 10^26");
        for text in ["10^26", "1 · 10^26", "1*10^26"] {
            assert_eq!(
                number("__1__", 1e26, 1e26, text),
                Verdict::Graded(true),
                "{text}"
            );
        }
    }

    #[test]
    fn any_number_but_one() {
        let range = Range {
            min: -1e12,
            max: 1e12,
            or: None,
            not: Some(-6.0),
        };
        assert_eq!(range.to_string(), "jede Zahl außer -6");
        assert!(range.contains(0.0) && range.contains(-5.9) && !range.contains(-6.0));
    }

    #[test]
    fn numbers_with_percent_as_unit() {
        for text in ["46", "46 %", "46%"] {
            assert_eq!(
                number("rund __1__ %", 46.0, 46.4, text),
                Verdict::Graded(true)
            );
        }
        assert_eq!(
            number("rund __1__ %", 46.0, 46.4, "0,46"),
            Verdict::Graded(false)
        );
    }

    /// Every question in `content/` can be answered correctly.
    #[test]
    fn official_solutions_are_correct() {
        for (school, name) in content::exam_names().unwrap() {
            let exam = Exam::load(&school, &name).unwrap();
            for (task, item) in exam
                .tasks
                .iter()
                .flat_map(|t| t.items.iter().map(move |i| (t.number, i)))
            {
                let numbered = |values: Vec<String>| {
                    (1..)
                        .zip(values)
                        .map(|(n, value)| (n.to_string(), value))
                        .collect()
                };
                let fields: Vec<(String, String)> = match &item.answer {
                    Answer::Choice { correct, .. } => correct
                        .iter()
                        .map(|c| ("choice".to_string(), c.to_string()))
                        .collect(),
                    Answer::Gaps { correct, .. } | Answer::Match { correct, .. } => {
                        numbered(correct.iter().map(ToString::to_string).collect())
                    }
                    Answer::Number { correct, .. } => numbered(
                        correct
                            .iter()
                            .map(|r| r.max.to_string().replace('.', ","))
                            .collect(),
                    ),
                    Answer::SelfAssessed => continue,
                };
                let (_, verdict) = item.answer.grade(&Submission::new(fields));
                assert_eq!(
                    verdict,
                    Verdict::Graded(true),
                    "{school} {name} {task} {:?}",
                    item.id
                );
            }
        }
    }

    #[test]
    fn self_assessed() {
        let verdict = |text| grade(&Answer::SelfAssessed, &[("verdict", text)]);
        assert_eq!(verdict(""), Verdict::Reveal);
        assert_eq!(verdict("correct"), Verdict::Graded(true));
        assert_eq!(verdict("wrong"), Verdict::Graded(false));
    }
}
