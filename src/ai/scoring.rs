//! Turning a model's raw text into a validated analysis. The model is never trusted:
//! JSON is extracted defensively, numbers are clamped, enums fall back, lists are bounded and the
//! verdict is recomputed from the score. Unusable answers are errors, never invented scores.
use crate::verdict::Verdict;
use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

const MAX_ITEMS: usize = 6;
const MAX_ITEM_CHARS: usize = 240;
const MAX_SUMMARY_CHARS: usize = 500;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Analysis {
    pub score: i64,
    pub verdict: String,
    pub summary: String,
    pub pros: Vec<String>,
    pub risks: Vec<String>,
    pub hidden_costs: Vec<String>,
    pub cost_level: String,
    pub confidence: f64,
    pub analyzed_at: String,
    pub model: String,
}

impl Analysis {
    /// Everything written in words.
    pub fn texts(&self) -> String {
        [&self.pros, &self.risks, &self.hidden_costs].into_iter().flatten().fold(self.summary.clone(), |a, t| a + " " + t)
    }
}

/// Find the first balanced `{ ... }` object in free text (models like to wrap JSON in prose or fences).
pub fn extract_json_object(text: &str) -> Option<&str> {
    let bytes = text.as_bytes();
    let start = text.find('{')?;
    let (mut depth, mut in_str, mut esc) = (0usize, false, false);
    for (i, &b) in bytes.iter().enumerate().skip(start) {
        if in_str {
            match (esc, b) {
                (true, _) => esc = false,
                (false, b'\\') => esc = true,
                (false, b'"') => in_str = false,
                _ => {}
            }
            continue;
        }
        match b {
            b'"' => in_str = true,
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&text[start..=i]);
                }
            }
            _ => {}
        }
    }
    None
}

/// Trimmed, bounded, without empty or repeated items (weak models like to repeat themselves).
fn clean_list(v: Option<&Value>) -> Vec<String> {
    let Some(arr) = v.and_then(Value::as_array) else { return vec![] };
    let mut seen = std::collections::HashSet::new();
    arr.iter()
        .filter_map(Value::as_str)
        .map(|s| s.trim().chars().take(MAX_ITEM_CHARS).collect::<String>())
        .filter(|s| !s.is_empty() && seen.insert(s.to_lowercase()))
        .take(MAX_ITEMS)
        .collect()
}

/// Accepts the target schema (`pros`/`hidden_costs`/`cost_level`) as well as olx-monitor's
/// `strengths`/`hidden_cost_risk` spelling.
pub fn validate(raw_text: &str, model: &str, now: &str) -> Result<Analysis> {
    let snippet = || raw_text.trim().chars().take(120).collect::<String>().replace('\n', " ");
    let json = extract_json_object(raw_text).ok_or_else(|| anyhow!("{}", crate::i18n::trf("в ответе модели нет JSON-объекта: «{0}»", &[&snippet()])))?;
    let v: Value = serde_json::from_str(json).map_err(|e| anyhow!("{}", crate::i18n::trf("ответ модели — невалидный JSON ({0}): «{1}»", &[&e, &snippet()])))?;
    let score = match v.get("score") {
        Some(Value::Number(n)) => n.as_f64().ok_or_else(|| anyhow!("{}", crate::i18n::tr("score не число")))?,
        Some(Value::String(s)) => s.trim().parse::<f64>().map_err(|_| anyhow!("{}", crate::i18n::tr("score не число")))?,
        _ => bail!("{}", crate::i18n::tr("в ответе модели нет поля score")),
    };
    if !score.is_finite() {
        bail!("{}", crate::i18n::tr("score не является конечным числом"));
    }
    let score = score.round().clamp(0.0, 100.0) as i64;
    let summary: String = v.get("summary").and_then(Value::as_str).unwrap_or("").trim().chars().take(MAX_SUMMARY_CHARS).collect();
    let cost_raw = v.get("cost_level").or_else(|| v.get("hidden_cost_risk")).and_then(Value::as_str).unwrap_or("").to_lowercase();
    let cost_level = if matches!(cost_raw.as_str(), "low" | "medium" | "high") { cost_raw } else { "medium".to_string() };
    let confidence = v.get("confidence").and_then(Value::as_f64).filter(|c| c.is_finite()).unwrap_or(0.5).clamp(0.0, 1.0);
    Ok(Analysis {
        score,
        verdict: Verdict::from_score(score).key().to_string(),
        summary,
        pros: clean_list(v.get("pros").or_else(|| v.get("strengths"))),
        risks: clean_list(v.get("risks")),
        hidden_costs: clean_list(v.get("hidden_costs")),
        cost_level,
        confidence,
        analyzed_at: now.to_string(),
        model: model.to_string(),
    })
}

/// A bounded string list. The bounds matter: with a grammar-constrained schema they make it impossible
/// for a small model to loop on one list item until the token limit (seen on a local Qwen model).
fn list_schema(description: &str) -> Value {
    serde_json::json!({
        "type": "array", "maxItems": MAX_ITEMS,
        "items": {"type": "string", "maxLength": MAX_ITEM_CHARS},
        "description": description
    })
}

/// JSON Schema for providers that can enforce structured output.
pub fn response_schema() -> Value {
    let language = super::answer_language(crate::i18n::lang());
    serde_json::json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["score", "summary", "pros", "risks", "hidden_costs", "cost_level", "confidence"],
        "properties": {
            "score": {"type": "integer", "minimum": 0, "maximum": 100},
            "summary": {"type": "string", "maxLength": MAX_SUMMARY_CHARS, "description": format!("Short verdict in {language}")},
            "pros": list_schema(&format!("Advantages, in {language}")),
            "risks": list_schema(&format!("Risks, in {language}")),
            "hidden_costs": list_schema(&format!("Possible hidden costs, in {language}")),
            "cost_level": {"type": "string", "enum": ["low", "medium", "high"]},
            "confidence": {"type": "number", "minimum": 0, "maximum": 1}
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    const NOW: &str = "2026-12-25T00:00:00Z";

    #[test]
    fn extracts_object_from_prose_and_fences() {
        assert_eq!(extract_json_object("Sure!\n```json\n{\"a\": {\"b\": 1}}\n```\nbye"), Some("{\"a\": {\"b\": 1}}"));
        assert_eq!(extract_json_object(r#"x {"s": "brace } in string \" quote"} y"#), Some(r#"{"s": "brace } in string \" quote"}"#));
        assert_eq!(extract_json_object("no json"), None);
        assert_eq!(extract_json_object("{unbalanced"), None);
    }

    #[test]
    fn valid_answer_is_normalised_and_verdict_comes_from_score() {
        let raw = r#"```json
        {"score": 87.6, "verdict": "terrible", "summary": " Хорошее предложение ", "pros": ["Цена ниже рынка", "", "  "],
         "risks": ["Нет гарантии"], "hidden_costs": ["Доставка"], "cost_level": "HIGH", "confidence": 1.7}
        ```"#;
        let a = validate(raw, "m1", NOW).unwrap();
        assert_eq!(a.score, 88);
        assert_eq!(a.verdict, "good", "model's own verdict is ignored");
        assert_eq!(a.summary, "Хорошее предложение");
        assert_eq!(a.pros, vec!["Цена ниже рынка"]);
        assert_eq!((a.cost_level.as_str(), a.confidence), ("high", 1.0));
        assert_eq!((a.model.as_str(), a.analyzed_at.as_str()), ("m1", NOW));
    }

    #[test]
    fn clamps_defaults_and_alias_fields() {
        let a = validate(r#"{"score": 250, "strengths": ["a"], "hidden_cost_risk": "weird"}"#, "m", NOW).unwrap();
        assert_eq!((a.score, a.verdict.as_str()), (100, "very_good"));
        assert_eq!((a.cost_level.as_str(), a.confidence), ("medium", 0.5));
        assert_eq!(a.pros, vec!["a"]);
        assert_eq!(validate(r#"{"score": "42"}"#, "m", NOW).unwrap().score, 42);
        assert_eq!(validate(r#"{"score": -5}"#, "m", NOW).unwrap().verdict, "high_risk");
        let many: Vec<String> = (0..20).map(|i| format!("r{i}")).collect();
        assert_eq!(validate(&serde_json::json!({"score": 1, "risks": many}).to_string(), "m", NOW).unwrap().risks.len(), MAX_ITEMS);
    }

    #[test]
    fn repeated_list_items_are_collapsed() {
        let raw = r#"{"score": 40, "risks": ["Нет гарантии", "нет гарантии", "Нет гарантии ", "Другой риск", "НЕТ ГАРАНТИИ"]}"#;
        assert_eq!(validate(raw, "m", NOW).unwrap().risks, vec!["Нет гарантии", "Другой риск"]);
    }

    #[test]
    fn unusable_answers_are_errors_not_made_up_scores() {
        let e = validate("Извините, я не могу помочь с этим запросом.", "m", NOW).unwrap_err().to_string();
        assert!(e.contains("нет JSON-объекта") && e.contains("Извините"), "the error shows what the model said: {e}");
        for bad in ["", "I cannot help", "{}", r#"{"score": null}"#, r#"{"score": "high"}"#, r#"{"score": 5"#, "{\"score\": NaN}"] {
            assert!(validate(bad, "m", NOW).is_err(), "should reject: {bad}");
        }
    }

    #[test]
    fn schema_lists_required_fields() {
        let s = response_schema();
        assert!(s["required"].as_array().unwrap().iter().any(|v| v == "score"));
        assert_eq!(s["properties"]["score"]["maximum"], 100);
        for f in ["pros", "risks", "hidden_costs"] {
            assert_eq!(s["properties"][f]["maxItems"], MAX_ITEMS, "{f}: lists are bounded so a model cannot loop forever");
            assert_eq!(s["properties"][f]["items"]["maxLength"], MAX_ITEM_CHARS);
        }
        assert_eq!(s["properties"]["summary"]["maxLength"], MAX_SUMMARY_CHARS);
    }
}
