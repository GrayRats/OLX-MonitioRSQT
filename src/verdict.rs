//! AI score → verdict mapping (fixed table from the spec; the model's own verdict is never trusted).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    VeryGood,
    Good,
    Interesting,
    Neutral,
    Doubtful,
    HighRisk,
}

impl Verdict {
    pub fn from_score(score: i64) -> Self {
        match score.clamp(0, 100) {
            90..=100 => Verdict::VeryGood,
            80..=89 => Verdict::Good,
            60..=79 => Verdict::Interesting,
            40..=59 => Verdict::Neutral,
            20..=39 => Verdict::Doubtful,
            _ => Verdict::HighRisk,
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            Verdict::VeryGood => "very_good",
            Verdict::Good => "good",
            Verdict::Interesting => "interesting",
            Verdict::Neutral => "neutral",
            Verdict::Doubtful => "doubtful",
            Verdict::HighRisk => "high_risk",
        }
    }
    /// Label in the interface language.
    pub fn label(self) -> String {
        crate::i18n::tr(match self {
            Verdict::VeryGood => "Очень выгодное",
            Verdict::Good => "Выгодное",
            Verdict::Interesting => "Потенциально интересное",
            Verdict::Neutral => "Нейтральное",
            Verdict::Doubtful => "Сомнительное",
            Verdict::HighRisk => "Высокий риск",
        })
    }
    /// The verdict in one word for short messages: a mark and «положительная / нейтральная / отрицательная».
    pub fn tone(self) -> (&'static str, String) {
        let (mark, text) = match self {
            Verdict::VeryGood | Verdict::Good | Verdict::Interesting => ("🟢", "положительная"),
            Verdict::Neutral => ("🟡", "нейтральная"),
            Verdict::Doubtful | Verdict::HighRisk => ("🔴", "отрицательная"),
        };
        (mark, crate::i18n::tr(text))
    }
    /// Inclusive score range of a verdict key (used by the quick filter).
    pub fn range_of(key: &str) -> Option<(i64, i64)> {
        Some(match key {
            "very_good" => (90, 100),
            "good" => (80, 89),
            "interesting" => (60, 79),
            "neutral" => (40, 59),
            "doubtful" => (20, 39),
            "high_risk" => (0, 19),
            _ => return None,
        })
    }
}

/// Score ≥ 80 counts as a "rated" (short-list) offer.
pub const SHORTLIST_MIN: i64 = 80;

pub fn cost_level_label(level: &str) -> String {
    crate::i18n::tr(match level {
        "low" => "Низкие",
        "medium" => "Средние",
        "high" => "Высокие",
        _ => "—",
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn table_from_spec() {
        for (s, k) in [(100, "very_good"), (90, "very_good"), (89, "good"), (80, "good"), (79, "interesting"), (60, "interesting"), (59, "neutral"), (40, "neutral"), (39, "doubtful"), (20, "doubtful"), (19, "high_risk"), (0, "high_risk")] {
            assert_eq!(Verdict::from_score(s).key(), k, "score {s}");
            let (lo, hi) = Verdict::range_of(k).unwrap();
            assert!((lo..=hi).contains(&s));
        }
        assert_eq!(Verdict::from_score(250), Verdict::VeryGood);
        assert_eq!(Verdict::from_score(-5), Verdict::HighRisk);
        assert!(Verdict::range_of("nope").is_none());
    }
}
