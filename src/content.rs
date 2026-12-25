//! The questions, as files under `content/`: one folder per exam, one YAML
//! file per task. This module reads, validates and renders them; the format
//! is described in `.claude/skills/extract-exam/SKILL.md`.
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

use chrono::{Datelike, NaiveDate};
use loco_rs::{Error, Result};
use pulldown_cmark::{html, CowStr, Event, Options, Parser, Tag, TagEnd};
use serde::{de::DeserializeOwned, Deserialize, Serialize};

use crate::matura;

pub const CONTENT_DIR: &str = "content";
const FIGURES_DIR: &str = "assets/static/figures";
const UNITS: [&str; 16] = [
    "mm", "cm", "dm", "m", "km", "g", "dag", "kg", "t", "ml", "L", "s", "min", "h", "km²", "m²",
];
const SCHOOLS: [&str; 2] = ["ahs", "bhs"];

pub type Topics = BTreeMap<String, BTreeMap<String, String>>;

#[derive(Debug, Clone)]
pub struct Exam {
    /// `ahs` or `bhs`
    pub school: String,
    /// Folder name: `2026-pt1`, or `2014-pt1-t1` when an exam had two booklets
    pub name: String,
    pub date: NaiveDate,
    pub tasks: Vec<Task>,
}

#[derive(Debug, Clone)]
pub struct Task {
    pub number: u32,
    /// Changes whenever the file does, so that a review applies to what was seen
    pub fingerprint: String,
    pub title: String,
    pub text: Option<String>,
    pub figures: BTreeSet<String>,
    pub items: Vec<Item>,
}

/// One scored question. Also stored as JSON in `items.content`.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Item {
    /// `a1`, or nothing when the task has a single question
    pub id: Option<String>,
    pub text: Option<String>,
    pub prompt: String,
    pub answer: Answer,
    pub solution: Option<String>,
    pub topic: String,
    /// What the exam does not state and a human should look at
    pub suggested: Vec<Suggested>,
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub points: u32,
}

const fn one() -> u32 {
    1
}

#[allow(clippy::trivially_copy_pass_by_ref)] // the signature serde wants
const fn is_one(points: &u32) -> bool {
    *points == 1
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Answer {
    /// Without `pick` any number of options can be correct.
    Choice {
        pick: Option<usize>,
        options: Vec<String>,
        correct: Vec<usize>,
    },
    Gaps {
        sentence: String,
        options: Vec<Vec<String>>,
        correct: Vec<usize>,
    },
    Match {
        rows: Vec<String>,
        options: Vec<String>,
        correct: Vec<usize>,
    },
    Number {
        sentence: String,
        correct: Vec<Range>,
    },
    SelfAssessed,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
pub struct Range {
    pub min: f64,
    pub max: f64,
    /// A second range that is right as well, e.g. for the other standard deviation
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub or: Option<(f64, f64)>,
    /// Every number is right except this one
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub not: Option<f64>,
}

impl std::fmt::Display for Range {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let german = |n: f64| {
            // 10^26 instead of a row of zeros
            let text = if n.abs() >= 1e15 {
                format!("{n:e}").replace('e', " · 10^")
            } else {
                n.to_string()
            };
            text.replace('.', ",")
        };
        if let Some(not) = self.not {
            return write!(f, "jede Zahl außer {}", german(not));
        }
        f.write_str(&german(self.min))?;
        if self.max > self.min {
            write!(f, " bis {}", german(self.max))?;
        }
        if let Some((min, max)) = self.or {
            write!(
                f,
                " oder {}",
                Self {
                    min,
                    max,
                    or: None,
                    not: None
                }
            )?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Suggested {
    Topic,
    Range,
}

// ---------------------------------------------------------------------------
// The files as written

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExamFile {
    date: NaiveDate,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TaskFile {
    title: String,
    text: Option<String>,
    /// Page and box are for `tools/extract/figures.py`; only the names matter here.
    #[serde(default)]
    figures: BTreeMap<String, serde_yaml_ng::Value>,
    items: Vec<ItemFile>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ItemFile {
    id: Option<String>,
    text: Option<String>,
    prompt: String,
    r#type: Kind,
    pick: Option<usize>,
    sentence: Option<String>,
    rows: Option<Vec<String>>,
    options: Option<OptionsFile>,
    #[serde(default)]
    correct: Vec<Scalar>,
    solution: Option<String>,
    topic: String,
    #[serde(default)]
    suggested: Vec<Suggested>,
    #[serde(default = "one")]
    points: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Choice,
    Gaps,
    Match,
    Number,
    SelfAssessed,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum OptionsFile {
    One(Vec<String>),
    PerGap(Vec<Vec<String>>),
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Scalar {
    Number(f64),
    Text(String),
}

impl Scalar {
    /// A position counted from 1.
    fn position(&self) -> Option<usize> {
        match self {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            Self::Number(n) if *n >= 1.0 && n.fract() == 0.0 => Some(*n as usize),
            _ => None,
        }
    }

    /// A letter as position: A is 1.
    fn letter(&self) -> Option<usize> {
        match self {
            Self::Text(t) => match t.as_bytes() {
                [c @ b'A'..=b'Z'] => Some(usize::from(c - b'A') + 1),
                _ => None,
            },
            Self::Number(_) => None,
        }
    }

    /// `8`, `1.66..1.67`, two of them: `45.1 or -45.1`, or any other number: `not -6`
    fn range(&self) -> Option<Range> {
        if let Self::Text(t) = self {
            if let Some(not) = t.strip_prefix("not ") {
                return Some(Range {
                    min: -1e12,
                    max: 1e12,
                    or: None,
                    not: Some(not.trim().parse().ok()?),
                });
            }
        }
        let one = |text: &str| -> Option<(f64, f64)> {
            let (min, max) = text.split_once("..").unwrap_or((text, text));
            let (min, max) = (min.trim().parse().ok()?, max.trim().parse().ok()?);
            (min <= max).then_some((min, max))
        };
        let ((min, max), or) = match self {
            Self::Number(n) => ((*n, *n), None),
            Self::Text(t) => match t.split_once(" or ") {
                Some((first, second)) => (one(first)?, Some(one(second)?)),
                None => (one(t)?, None),
            },
        };
        Some(Range {
            min,
            max,
            or,
            not: None,
        })
    }
}

fn all<T>(scalars: &[Scalar], read: impl Fn(&Scalar) -> Option<T>) -> Result<Vec<T>, String> {
    scalars
        .iter()
        .map(|s| read(s).ok_or_else(|| "`correct` has an unreadable entry".to_string()))
        .collect()
}

impl TryFrom<ItemFile> for Item {
    type Error = String;

    fn try_from(file: ItemFile) -> Result<Self, String> {
        let used: &[&str] = match file.r#type {
            Kind::Choice => &["pick", "options", "correct"],
            Kind::Gaps => &["sentence", "options", "correct"],
            Kind::Match => &["rows", "options", "correct"],
            Kind::Number => &["sentence", "correct"],
            Kind::SelfAssessed => &[],
        };
        for (field, given) in [
            ("pick", file.pick.is_some()),
            ("sentence", file.sentence.is_some()),
            ("rows", file.rows.is_some()),
            ("options", file.options.is_some()),
            ("correct", !file.correct.is_empty()),
        ] {
            if given && !used.contains(&field) {
                return Err(format!("`{field}` does not belong to this type"));
            }
        }
        let one = |options| match options {
            Some(OptionsFile::One(list)) => Ok(list),
            _ => Err("needs a list of `options`".to_string()),
        };
        let sentence = file.sentence.ok_or("needs a `sentence`");
        let answer = match file.r#type {
            Kind::Choice => Answer::Choice {
                pick: file.pick,
                options: one(file.options)?,
                correct: all(&file.correct, Scalar::position)?,
            },
            Kind::Gaps => Answer::Gaps {
                sentence: sentence?,
                options: match file.options {
                    Some(OptionsFile::PerGap(lists)) => lists,
                    _ => return Err("needs a list of `options` per gap".to_string()),
                },
                correct: all(&file.correct, Scalar::position)?,
            },
            Kind::Match => Answer::Match {
                rows: file.rows.ok_or("needs `rows`")?,
                options: one(file.options)?,
                correct: all(&file.correct, Scalar::letter)?,
            },
            Kind::Number => Answer::Number {
                sentence: sentence?,
                correct: all(&file.correct, Scalar::range)?,
            },
            Kind::SelfAssessed => Answer::SelfAssessed,
        };
        Ok(Self {
            id: file.id,
            text: file.text,
            prompt: file.prompt,
            answer,
            solution: file.solution,
            topic: file.topic,
            suggested: file.suggested,
            points: file.points,
        })
    }
}

// ---------------------------------------------------------------------------
// Reading

fn read<T: DeserializeOwned>(path: &Path) -> Result<T> {
    let text =
        fs::read_to_string(path).map_err(|e| Error::string(&format!("{}: {e}", path.display())))?;
    serde_yaml_ng::from_str(&text).map_err(|e| Error::string(&format!("{}: {e}", path.display())))
}

fn sorted_entries(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut paths = fs::read_dir(dir)?
        .map(|entry| entry.map(|e| e.path()))
        .collect::<Result<Vec<_>, _>>()?;
    paths.sort();
    Ok(paths)
}

/// Competence code to name, per school.
///
/// # Errors
/// When the file is missing or malformed.
pub fn topics() -> Result<Topics> {
    read(&Path::new(CONTENT_DIR).join("topics.yaml"))
}

/// `(school, name)` of every exam, newest first.
///
/// # Errors
/// When the folder cannot be read.
pub fn exam_names() -> Result<Vec<(String, String)>> {
    let mut names = Vec::new();
    for school in SCHOOLS {
        let dir = Path::new(CONTENT_DIR).join(school);
        if dir.is_dir() {
            for path in sorted_entries(&dir)? {
                if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                    names.push((school.to_string(), name.to_string()));
                }
            }
        }
    }
    names.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    Ok(names)
}

/// FNV-1a: small, and stable across Rust versions unlike the std hasher.
fn fingerprint(text: &str) -> String {
    let hash = text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    format!("{hash:016x}")
}

impl Exam {
    #[must_use]
    pub fn key(&self) -> String {
        format!("{}-{}", self.school, self.name)
    }

    #[must_use]
    pub fn dir(&self) -> PathBuf {
        Path::new(CONTENT_DIR).join(&self.school).join(&self.name)
    }

    /// # Errors
    /// `NotFound` when there is no such exam; otherwise the first malformed file.
    pub fn load(school: &str, name: &str) -> Result<Self> {
        let (exam, mut errors) = Self::read(school, name)?;
        if errors.is_empty() {
            Ok(exam)
        } else {
            Err(errors.swap_remove(0))
        }
    }

    /// What can be read, and an error for every file that cannot.
    fn read(school: &str, name: &str) -> Result<(Self, Vec<Error>)> {
        // Both can come from a URL.
        if !exam_names()?.iter().any(|(s, n)| s == school && n == name) {
            return Err(Error::NotFound);
        }
        let dir = Path::new(CONTENT_DIR).join(school).join(name);
        let mut errors = Vec::new();
        let date = read(&dir.join("exam.yaml")).map_or_else(
            |error| {
                errors.push(error);
                NaiveDate::default()
            },
            |file: ExamFile| file.date,
        );
        let mut tasks = Vec::new();
        for path in sorted_entries(&dir)? {
            let number = path
                .file_stem()
                .and_then(|s| s.to_str())
                .and_then(|s| s.parse().ok());
            let known = ["exam.yaml", "review.yaml"]
                .iter()
                .any(|f| path.ends_with(f));
            match number {
                Some(number) if path.ends_with(format!("{number:02}.yaml")) => {
                    match Task::load(number, &path) {
                        Ok(task) => tasks.push(task),
                        Err(error) => errors.push(error),
                    }
                }
                _ if known => {}
                _ => errors.push(Error::string(&format!(
                    "{}: tasks are called 01.yaml, 02.yaml …",
                    path.display()
                ))),
            }
        }
        let exam = Self {
            school: school.to_string(),
            name: name.to_string(),
            date,
            tasks,
        };
        Ok((exam, errors))
    }

    /// Everything wrong with the exam that can be seen without the PDF.
    #[must_use]
    pub fn problems(&self, topics: &Topics) -> Vec<String> {
        let mut problems = self.problems_of_exam();
        for (expected, task) in (1..).zip(&self.tasks) {
            let mut report =
                |text: String| problems.push(format!("{} {}: {text}", self.key(), task.number));
            if task.number != expected {
                report(format!("task {expected} is missing"));
            }
            for problem in task.problems() {
                report(problem);
            }
            for name in task.figures.symmetric_difference(&task.used_figures()) {
                report(format!("figure `{name}` is not both defined and used"));
            }
            for name in &task.figures {
                let file = Path::new(FIGURES_DIR)
                    .join(&self.school)
                    .join(&self.name)
                    .join(format!("{:02}-{name}.svg", task.number));
                if !file.is_file() {
                    report(format!("{} is missing", file.display()));
                }
            }
            let ids: BTreeSet<_> = task.items.iter().map(|i| i.id.as_deref()).collect();
            if ids.len() != task.items.len() || (ids.len() > 1 && ids.contains(&None)) {
                report("items need distinct ids".to_string());
            }
            for item in &task.items {
                let id = item.id.as_deref().unwrap_or("-");
                if !topics
                    .get(&self.school)
                    .is_some_and(|t| t.contains_key(&item.topic))
                {
                    report(format!("{id}: unknown topic {}", item.topic));
                }
                for problem in item.problems() {
                    report(format!("{id}: {problem}"));
                }
            }
        }
        problems
    }

    /// Whether the exam as a whole is complete.
    fn problems_of_exam(&self) -> Vec<String> {
        let mut problems = Vec::new();
        let mut report = |text: String| problems.push(format!("{}: {text}", self.key()));
        if crate::models::exams::title(&self.name) == self.name {
            report("the folder has to be called like 2026-pt1".to_string());
        }
        // The last date of a school year is in January.
        let year = self.name.split('-').next().and_then(|y| y.parse().ok());
        if !year.is_some_and(|year: i32| (year..=year + 1).contains(&self.date.year())) {
            report(format!(
                "the date {} is not in the year of the exam",
                self.date
            ));
        }
        if self.tasks.is_empty() {
            report("has no tasks".to_string());
        }
        let points: u32 = self
            .tasks
            .iter()
            .flat_map(|t| &t.items)
            .map(|i| i.points)
            .sum();
        if let Some(scheme) = matura::scheme(&self.school, &self.name) {
            let expected = scheme.printed_points();
            if points != expected {
                report(format!(
                    "has {points} points instead of {expected}, is a question missing?"
                ));
            }
        }
        problems
    }
}

impl Task {
    fn problems(&self) -> Vec<String> {
        let mut problems = Vec::new();
        if self.title.trim().is_empty() {
            problems.push("`title` is empty".to_string());
        }
        if self.items.is_empty() {
            problems.push("has no `items`".to_string());
        }
        for figure in &self.undescribed_figures() {
            problems.push(format!("figure `{figure}` needs a description"));
        }
        problems
    }

    /// Everything that is shown as Markdown.
    fn texts(&self) -> Vec<&str> {
        let mut texts: Vec<&str> = self.text.as_deref().into_iter().collect();
        for item in &self.items {
            texts.extend(item.text.as_deref());
            texts.push(&item.prompt);
            texts.extend(item.solution.as_deref());
            texts.extend(item.answer.choices().into_iter().map(String::as_str));
        }
        texts
    }

    /// Figures without a text for those who cannot see them.
    fn undescribed_figures(&self) -> Vec<String> {
        let mut found = Vec::new();
        for text in self.texts() {
            let mut open: Option<(String, bool)> = None;
            for event in Parser::new_ext(text, options()) {
                match event {
                    Event::Start(Tag::Image { dest_url, .. }) => {
                        open = Some((dest_url.trim_start_matches("fig:").to_string(), false));
                    }
                    Event::End(TagEnd::Image) => {
                        found.extend(open.take().filter(|(_, described)| !described).map(|f| f.0));
                    }
                    Event::Text(text) => {
                        if let Some(figure) = &mut open {
                            figure.1 |= !text.trim().is_empty();
                        }
                    }
                    Event::InlineMath(_) => {
                        if let Some(figure) = &mut open {
                            figure.1 = true;
                        }
                    }
                    _ => {}
                }
            }
        }
        found
    }

    fn load(number: u32, path: &Path) -> Result<Self> {
        let file: TaskFile = read(path)?;
        let items = file
            .items
            .into_iter()
            .map(|item| {
                let id = item.id.clone().unwrap_or_else(|| "-".to_string());
                Item::try_from(item).map_err(|e| format!("{id}: {e}"))
            })
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| Error::string(&format!("{}: {e}", path.display())))?;
        Ok(Self {
            number,
            fingerprint: fingerprint(&fs::read_to_string(path)?),
            title: file.title,
            text: file.text,
            figures: file.figures.into_keys().collect(),
            items,
        })
    }

    fn used_figures(&self) -> BTreeSet<String> {
        let mut used = BTreeSet::new();
        let mut scan = |text: &str| {
            for event in Parser::new_ext(text, options()) {
                if let Event::Start(Tag::Image { dest_url, .. }) = event {
                    used.insert(dest_url.trim_start_matches("fig:").to_string());
                }
            }
        };
        for text in self.texts() {
            scan(text);
        }
        used
    }
}

impl Item {
    fn text_of_sentence(&self) -> &str {
        match &self.answer {
            Answer::Gaps { sentence, .. } | Answer::Number { sentence, .. } => sentence,
            _ => "",
        }
    }

    fn problems(&self) -> Vec<String> {
        let mut problems = Vec::new();
        let mut require = |ok: bool, text: &str| {
            if !ok {
                problems.push(text.to_string());
            }
        };
        let distinct = |list: &[usize]| list.iter().collect::<BTreeSet<_>>().len() == list.len();
        // Invisible in the browser, but readable in the source of the page.
        let hides_nothing = [self.text.as_deref(), Some(self.prompt.as_str())]
            .into_iter()
            .flatten()
            .flat_map(|text| text.split("\\phantom{").skip(1))
            .all(|rest| rest.starts_with("mm}"));
        let choices = self.answer.choices();
        require(!self.prompt.trim().is_empty(), "`prompt` is empty");
        require(
            choices.iter().all(|c| !c.trim().is_empty()),
            "a row or an option is empty",
        );
        require(self.points > 0, "`points` has to be at least 1");
        require(
            self.solution.as_ref().is_none_or(|s| !s.trim().is_empty()),
            "`solution` is empty",
        );
        require(
            self.id.as_ref().is_none_or(|id| {
                let id = id.as_bytes();
                id.len() == 2 && id[0].is_ascii_lowercase() && id[1].is_ascii_digit()
            }),
            "`id` has to look like a1",
        );
        let markup = choices
            .into_iter()
            .map(String::as_str)
            .chain([self.text_of_sentence()])
            .any(|text| {
                Parser::new_ext(text, options())
                    .any(|event| matches!(event, Event::Start(Tag::List(_) | Tag::Heading { .. })))
            });
        require(
            !markup,
            "a line of the `sentence` or an option starts like a list or heading (write `1\\.`)",
        );
        require(hides_nothing, "write empty boxes as `\\phantom{mm}`");
        let gaps_match = |sentence: &str, count: usize| {
            (1..=count).all(|n| sentence.matches(&marker(n)).count() == 1)
                && !sentence.contains(&marker(count + 1))
        };
        match &self.answer {
            Answer::Choice {
                pick,
                options,
                correct,
            } => {
                require(
                    pick.is_none_or(|p| p == correct.len()),
                    "`pick` does not match the number of correct options",
                );
                require(options.len() > 1, "needs at least two `options`");
                require(!correct.is_empty(), "no correct option");
                require(distinct(correct), "correct option given twice");
                require(
                    correct.iter().all(|c| *c <= options.len()),
                    "correct option does not exist",
                );
            }
            Answer::Gaps {
                sentence,
                options,
                correct,
            } => {
                require(
                    !options.is_empty() && options.iter().all(|o| o.len() > 1),
                    "needs at least two `options` per gap",
                );
                require(
                    gaps_match(sentence, options.len()),
                    "`sentence` needs __1__, __2__ … once each",
                );
                require(
                    options.len() == correct.len()
                        && options.iter().zip(correct).all(|(o, c)| *c <= o.len()),
                    "`correct` does not match the gaps",
                );
            }
            Answer::Match {
                rows,
                options,
                correct,
            } => {
                require(!rows.is_empty(), "needs `rows`");
                require(rows.len() == correct.len(), "one letter per row needed");
                require(distinct(correct), "letter used twice");
                require(
                    correct.iter().all(|c| *c <= options.len()),
                    "letter does not exist",
                );
            }
            Answer::Number { sentence, correct } => {
                require(!correct.is_empty(), "no correct number");
                require(
                    gaps_match(sentence, correct.len()),
                    "`sentence` needs __1__, __2__ … once each",
                );
            }
            Answer::SelfAssessed => {
                require(self.solution.is_some(), "needs a `solution`");
            }
        }
        require(
            !self.suggested.contains(&Suggested::Range)
                || matches!(self.answer, Answer::Number { .. }),
            "only numbers have a range",
        );
        problems
    }
}

/// Problems of all exams, malformed files included.
///
/// # Errors
/// When the topics or the folders cannot be read.
pub fn check() -> Result<Vec<String>> {
    let topics = topics()?;
    let mut problems = Vec::new();
    for (school, name) in exam_names()? {
        let (exam, errors) = Exam::read(&school, &name)?;
        if errors.is_empty() {
            problems.extend(exam.problems(&topics));
        } else {
            problems.extend(errors.iter().map(ToString::to_string));
        }
    }
    Ok(problems)
}

// ---------------------------------------------------------------------------
// Reviews

/// Someone's verdict on a task, kept in `review.yaml` next to the tasks.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Review {
    pub approved: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// Fingerprint of the file that was looked at
    pub content: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewStatus {
    Open,
    Approved,
    Flagged,
    /// Changed since it was approved or flagged
    Changed,
}

pub type Reviews = BTreeMap<u32, Review>;

impl Exam {
    /// # Errors
    /// When the file is malformed.
    pub fn reviews(&self) -> Result<Reviews> {
        let path = self.dir().join("review.yaml");
        if path.is_file() {
            read(&path)
        } else {
            Ok(Reviews::new())
        }
    }

    /// # Errors
    /// `NotFound` when there is no such task, or when the file cannot be written.
    pub fn save_review(&self, number: u32, approved: bool, note: &str) -> Result<()> {
        let task = self.task(number)?;
        let mut reviews = self.reviews()?;
        reviews.insert(
            number,
            Review {
                approved,
                note: note.trim().to_string(),
                content: task.fingerprint.clone(),
            },
        );
        let text = serde_yaml_ng::to_string(&reviews).map_err(Error::wrap)?;
        Ok(fs::write(self.dir().join("review.yaml"), text)?)
    }

    /// # Errors
    /// `NotFound` when there is no such task.
    pub fn task(&self, number: u32) -> Result<&Task> {
        self.tasks
            .iter()
            .find(|t| t.number == number)
            .ok_or(Error::NotFound)
    }
}

impl Task {
    #[must_use]
    pub fn review_status(&self, reviews: &Reviews) -> ReviewStatus {
        match reviews.get(&self.number) {
            None => ReviewStatus::Open,
            Some(r) if r.content != self.fingerprint => ReviewStatus::Changed,
            Some(r) if r.approved => ReviewStatus::Approved,
            Some(_) => ReviewStatus::Flagged,
        }
    }
}

// ---------------------------------------------------------------------------
// Rendering

fn marker(n: usize) -> String {
    format!("__{n}__")
}

fn options() -> Options {
    Options::ENABLE_TABLES | Options::ENABLE_MATH
}

/// `0,5` as a decimal: LaTeX puts a space after a comma unless it is braced.
fn decimal_commas(tex: &str) -> String {
    let chars: Vec<char> = tex.chars().collect();
    let digit = |i: Option<usize>| {
        i.and_then(|i| chars.get(i))
            .is_some_and(char::is_ascii_digit)
    };
    let mut out = String::with_capacity(tex.len());
    for (i, c) in chars.iter().enumerate() {
        // `2,\dot{4}` is a decimal too, `0,\ a` is a list.
        let periodic = chars[i + 1..].starts_with(&['\\', 'd', 'o', 't']);
        if *c == ',' && digit(i.checked_sub(1)) && (digit(Some(i + 1)) || periodic) {
            out.push_str("{,}");
        } else {
            out.push(*c);
        }
    }
    out
}

/// Keeps `12 680`, `44 %` and `4,5 m` on one line.
fn hold_numbers_together(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once(' ') {
        out.push_str(before);
        let unit = after
            .split(|c: char| !c.is_alphanumeric())
            .next()
            .is_some_and(|word| UNITS.contains(&word));
        let digits = after.bytes().take_while(u8::is_ascii_digit).count();
        let joined = before.ends_with(|c: char| c.is_ascii_digit())
            && (digits == 3 || unit || after.starts_with('%'));
        out.push(if joined { '\u{a0}' } else { ' ' });
        rest = after;
    }
    out + rest
}

/// Renders the texts of one task to HTML.
pub struct Renderer {
    figures: String,
}

impl Renderer {
    #[must_use]
    pub fn new(school: &str, exam: &str, task: u32) -> Self {
        Self {
            figures: format!("/static/figures/{school}/{exam}/{task:02}-"),
        }
    }

    /// Markdown to HTML. Line breaks are kept, `$…$` is left for KaTeX in the
    /// browser, raw HTML is shown as text.
    #[must_use]
    pub fn block(&self, text: &str) -> String {
        let events = Parser::new_ext(text, options()).map(|event| match event {
            Event::SoftBreak => Event::HardBreak,
            Event::Html(raw) | Event::InlineHtml(raw) => Event::Text(raw),
            Event::Text(text) => Event::Text(hold_numbers_together(&text).into()),
            Event::InlineMath(tex) => Event::InlineMath(decimal_commas(&tex).into()),
            Event::DisplayMath(tex) => Event::DisplayMath(decimal_commas(&tex).into()),
            Event::Start(Tag::Image {
                link_type,
                dest_url,
                title,
                id,
            }) => Event::Start(Tag::Image {
                link_type,
                dest_url: CowStr::from(format!(
                    "{}{}.svg",
                    self.figures,
                    dest_url.trim_start_matches("fig:")
                )),
                title,
                id,
            }),
            other => other,
        });
        let mut out = String::new();
        html::push_html(&mut out, events);
        out
    }

    /// Like [`Self::block`], without the paragraph around a single line.
    #[must_use]
    pub fn inline(&self, text: &str) -> String {
        let html = self.block(text);
        html.trim()
            .strip_prefix("<p>")
            .and_then(|h| h.strip_suffix("</p>"))
            .filter(|h| !h.contains("<p>"))
            .map_or_else(|| html.clone(), str::to_string)
    }

    fn list(&self, texts: &[String]) -> Vec<String> {
        texts.iter().map(|t| self.inline(t)).collect()
    }

    /// Splits a sentence at its gaps: text, gap 1, text, gap 2, text.
    fn sentence(&self, sentence: &str, gaps: usize) -> Vec<String> {
        // `__1__` would be bold in Markdown, so it travels as a control character.
        const GAP: char = '\u{1}';
        let marked = (1..=gaps).fold(sentence.trim().to_string(), |s, n| {
            s.replace(&marker(n), &GAP.to_string())
        });
        self.inline(&marked)
            .split(GAP)
            .map(str::to_string)
            .collect()
    }
}

/// What a student may see of an item before answering. The solution is a
/// separate type, so that it cannot slip into a page by accident.
#[derive(Debug, Serialize)]
pub struct Question {
    /// `a` when the item starts part a) of the task
    pub part: Option<String>,
    /// `1` in `a1`
    pub number: Option<String>,
    pub text: Option<String>,
    pub prompt: String,
    pub kind: &'static str,
    pub pick: Option<usize>,
    /// Text around the gaps; always one more than there are gaps
    pub sentence: Vec<String>,
    pub rows: Vec<String>,
    /// One list, or one per gap
    pub options: Vec<Vec<String>>,
}

#[derive(Debug, Serialize)]
pub struct Solution {
    /// Correct positions, counted from 1: per option list, or per row
    pub correct: Vec<usize>,
    /// Accepted numbers: `8` or `1,66 bis 1,67`
    pub ranges: Vec<String>,
    pub text: Option<String>,
}

impl Item {
    #[must_use]
    pub fn question(&self, render: &Renderer, previous: Option<&Self>) -> Question {
        let split = |item: &Self| {
            item.id
                .as_deref()
                .and_then(|id| id.split_at_checked(1))
                .map(|(part, number)| (part.to_string(), number.to_string()))
        };
        let (part, number) = split(self).unzip();
        let same_part = previous.and_then(split).map(|(p, _)| p) == part;
        let (pick, sentence, rows, options) = match &self.answer {
            Answer::Choice { pick, options, .. } => {
                (*pick, vec![], vec![], vec![render.list(options)])
            }
            Answer::Gaps {
                sentence, options, ..
            } => (
                None,
                render.sentence(sentence, options.len()),
                vec![],
                options.iter().map(|o| render.list(o)).collect(),
            ),
            Answer::Match { rows, options, .. } => {
                (None, vec![], render.list(rows), vec![render.list(options)])
            }
            Answer::Number { sentence, correct } => (
                None,
                render.sentence(sentence, correct.len()),
                vec![],
                vec![],
            ),
            Answer::SelfAssessed => (None, vec![], vec![], vec![]),
        };
        Question {
            part: part.filter(|_| !same_part),
            number,
            text: self.text.as_deref().map(|t| render.block(t)),
            prompt: render.block(&self.prompt),
            kind: self.answer.kind(),
            pick,
            sentence,
            rows,
            options,
        }
    }

    #[must_use]
    pub fn solution(&self, render: &Renderer) -> Solution {
        let (correct, ranges) = match &self.answer {
            Answer::Choice { correct, .. }
            | Answer::Gaps { correct, .. }
            | Answer::Match { correct, .. } => (correct.clone(), vec![]),
            Answer::Number { correct, .. } => {
                (vec![], correct.iter().map(ToString::to_string).collect())
            }
            Answer::SelfAssessed => (vec![], vec![]),
        };
        Solution {
            correct,
            ranges,
            text: self.solution.as_deref().map(|t| render.block(t)),
        }
    }
}

impl Answer {
    /// Everything there is to choose from.
    fn choices(&self) -> Vec<&String> {
        match self {
            Self::Choice { options, .. } => options.iter().collect(),
            Self::Gaps { options, .. } => options.iter().flatten().collect(),
            Self::Match { rows, options, .. } => rows.iter().chain(options).collect(),
            Self::Number { .. } | Self::SelfAssessed => Vec::new(),
        }
    }

    #[must_use]
    pub const fn kind(&self) -> &'static str {
        match self {
            Self::Choice { .. } => "choice",
            Self::Gaps { .. } => "gaps",
            Self::Match { .. } => "match",
            Self::Number { .. } => "number",
            Self::SelfAssessed => "self_assessed",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render() -> Renderer {
        Renderer::new("ahs", "2026-pt1", 6)
    }

    fn item(yaml: &str) -> Result<Item, String> {
        serde_yaml_ng::from_str::<ItemFile>(yaml)
            .map_err(|e| e.to_string())?
            .try_into()
    }

    #[test]
    fn all_content_is_valid() {
        assert_eq!(check().unwrap(), Vec::<String>::new());
    }

    #[test]
    fn math_survives_markdown() {
        assert_eq!(
            render().inline("$a_1 * b_2 * 0,5 < c$"),
            r#"<span class="math math-inline">a_1 * b_2 * 0{,}5 &lt; c</span>"#
        );
        assert_eq!(decimal_commas(r"2,\dot{4} 0,\ a"), r"2{,}\dot{4} 0,\ a");
        assert_eq!(decimal_commas("(a, b) = (1,5; 2)"), "(a, b) = (1{,}5; 2)");
    }

    #[test]
    fn numbers_do_not_break() {
        assert_eq!(
            hold_numbers_together("um 44 % bei 12 680 von 10 Tagen, 4,5 m."),
            "um 44\u{a0}% bei 12\u{a0}680 von 10 Tagen, 4,5\u{a0}m."
        );
    }

    #[test]
    fn html_is_escaped_and_figures_get_their_path() {
        assert_eq!(render().inline("<b>x</b>"), "&lt;b&gt;x&lt;/b&gt;");
        assert_eq!(
            render().inline("![Kreis](fig:kreis)"),
            r#"<img src="/static/figures/ahs/2026-pt1/06-kreis.svg" alt="Kreis" />"#
        );
    }

    #[test]
    fn sentences_split_at_gaps() {
        assert_eq!(
            render().sentence("$a =$ __1__ m\n__2__ %", 2),
            [
                r#"<span class="math math-inline">a =</span> "#,
                " m<br />\n",
                " %"
            ]
        );
    }

    #[test]
    fn wrong_answers_are_reported() {
        let base = "prompt: x\ntopic: AG 1.1\n";
        let choice = item(&format!(
            "{base}type: choice\npick: 2\noptions: [a, b]\ncorrect: [1]"
        ));
        assert_eq!(choice.unwrap().problems().len(), 1);
        let number = item(&format!(
            "{base}type: number\nsentence: __1__\ncorrect: [1.5..2, 3]"
        ));
        assert_eq!(number.unwrap().problems().len(), 1);
        assert!(item(&format!(
            "{base}type: number\nsentence: __1__\ncorrect: [2..1]"
        ))
        .is_err());
        assert!(item(&format!("{base}type: self_assessed\nsugested: []")).is_err());
        let stray = item(&format!("{base}type: self_assessed\ncorrect: [1]"));
        assert!(stray.unwrap_err().contains("does not belong"));
    }

    #[test]
    fn missing_parts_are_reported() {
        let missing = item("topic: AG 1.1\ntype: self_assessed");
        assert!(missing.unwrap_err().contains("missing field `prompt`"));
        let empty =
            item("prompt: ' '\ntopic: AG 1.1\ntype: choice\noptions: [a, '']\ncorrect: [1]");
        assert_eq!(empty.unwrap().problems().len(), 2);

        let mut exam = Exam::load("ahs", "2026-pt1").unwrap();
        let topics = topics().unwrap();
        assert!(exam.problems(&topics).is_empty());
        exam.tasks[0].title.clear();
        exam.tasks[1].text = Some("![](fig:x)".to_string());
        exam.tasks[2].items.clear();
        exam.tasks.pop();
        let problems = exam.problems(&topics).join("\n");
        for part in [
            "1: `title` is empty",
            "2: figure `x` needs a description",
            "3: has no `items`",
            "35 points instead of 40",
        ] {
            assert!(problems.contains(part), "{part}: {problems}");
        }
    }
}
