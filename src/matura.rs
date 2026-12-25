//! How the ministry grades a whole exam, as printed in the booklets.
use serde::Serialize;

/// AHS exams count the best two of these tasks only.
const BEST_OF: [i32; 3] = [26, 27, 28];

#[derive(Debug, PartialEq, Eq)]
pub struct Scheme {
    pub minutes: i64,
    /// The most points that count
    pub points: u32,
    /// Points needed for the grades 1 to 4
    pub grades: [u32; 4],
    best_of: bool,
}

const AHS: Scheme = Scheme {
    minutes: 270,
    points: 36,
    grades: [32, 27, 22, 17],
    best_of: true,
};
const BHS: Scheme = Scheme {
    minutes: 270,
    points: 42,
    grades: [37, 31, 25, 20],
    best_of: false,
};
const BHS_UNTIL_2023: Scheme = Scheme {
    minutes: 270,
    points: 48,
    grades: [44, 38, 31, 23],
    best_of: false,
};

/// What a task brought.
#[derive(Debug, Clone, Copy)]
pub struct TaskPoints {
    pub number: i32,
    pub points: u32,
    pub max: u32,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Score {
    pub points: u32,
    pub max: u32,
    /// The task that does not count
    pub dropped: Option<i32>,
    /// 1 to 5; nothing when questions of the exam are missing here
    pub grade: Option<u8>,
    /// Exactly the points the grade takes
    pub just_enough: bool,
}

/// Nothing for exams before 2021, which were graded in two parts.
#[must_use]
pub fn scheme(school: &str, exam: &str) -> Option<&'static Scheme> {
    let year: i32 = exam.split('-').next()?.parse().ok()?;
    match (school, year) {
        ("ahs", 2021..) => Some(&AHS),
        ("bhs", 2021..=2023) => Some(&BHS_UNTIL_2023),
        ("bhs", 2024..) => Some(&BHS),
        _ => None,
    }
}

#[must_use]
pub const fn grade_name(grade: u8) -> &'static str {
    match grade {
        1 => "Sehr gut",
        2 => "Gut",
        3 => "Befriedigend",
        4 => "Genügend",
        _ => "Nicht genügend",
    }
}

impl Scheme {
    /// Points of all tasks in the booklet, also those that do not count.
    #[must_use]
    pub const fn printed_points(&self) -> u32 {
        if self.best_of {
            self.points + 4
        } else {
            self.points
        }
    }

    #[must_use]
    pub fn score(&self, tasks: &[TaskPoints]) -> Score {
        let dropped = tasks
            .iter()
            .filter(|t| self.best_of && BEST_OF.contains(&t.number))
            .min_by_key(|t| t.points)
            .map(|t| t.number);
        let counted = tasks.iter().filter(|t| Some(t.number) != dropped);
        let (points, max) = counted.fold((0, 0), |(p, m), t| (p + t.points, m + t.max));
        let grade = (1..)
            .zip(self.grades)
            .find(|(_, needed)| points >= *needed)
            .map_or(5, |(grade, _)| grade);
        let complete = max == self.points;
        Score {
            points,
            max,
            dropped,
            grade: complete.then_some(grade),
            just_enough: complete && self.grades.contains(&points),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ahs(part_1: u32, part_2: [u32; 4]) -> Score {
        let mut tasks: Vec<_> = (1..=24)
            .map(|number| TaskPoints {
                number,
                points: u32::from(number.unsigned_abs() <= part_1),
                max: 1,
            })
            .collect();
        tasks.extend((25..).zip(part_2).map(|(number, points)| TaskPoints {
            number,
            points,
            max: 4,
        }));
        scheme("ahs", "2026-pt1").unwrap().score(&tasks)
    }

    #[test]
    fn the_worst_of_three_tasks_does_not_count() {
        let score = ahs(24, [0, 4, 1, 3]);
        assert_eq!((score.points, score.max, score.dropped), (31, 36, Some(27)));
        // Task 25 always counts.
        assert_eq!(ahs(10, [0, 2, 2, 2]).points, 14);
    }

    #[test]
    fn grades_follow_the_key() {
        for (part_1, part_2, grade) in [
            (24, [4, 4, 0, 0], 1),
            (24, [3, 4, 0, 0], 2),
            (22, [0; 4], 3),
            (21, [0; 4], 4),
            (17, [0; 4], 4),
            (16, [0; 4], 5),
        ] {
            assert_eq!(
                ahs(part_1, part_2).grade,
                Some(grade),
                "{part_1} {part_2:?}"
            );
        }
        assert!(ahs(17, [0; 4]).just_enough && !ahs(18, [0; 4]).just_enough);
        let one = [TaskPoints {
            number: 1,
            points: 1,
            max: 1,
        }];
        assert_eq!(scheme("bhs", "2024-pt1").unwrap().score(&one).grade, None);
        assert!(scheme("ahs", "2014-pt1-t1").is_none());
        assert_eq!(scheme("bhs", "2023-pt3").unwrap().points, 48);
    }
}
