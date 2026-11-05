//! Normalization for the `ask_user` clarification tool.
//!
//! The tool accepts either a single legacy `question` (plus `options`) or a
//! `questions` array with up to five entries. Each entry may offer options and
//! allow several selections. Keeping this in one place means the runtime,
//! approval API and tests agree on the shape that is stored in
//! `approvals.action_json`.

use serde_json::{Value, json};

use crate::db::status::ApprovalStatus;

pub const MAX_QUESTIONS: usize = 5;
pub const MAX_OPTIONS: usize = 10;
pub const MAX_QUESTION_CHARS: usize = 2_000;
pub const MAX_OPTION_CHARS: usize = 200;
pub const DEFAULT_TIMEOUT_SECONDS: u64 = 1_800;
pub const MAX_TIMEOUT_SECONDS: u64 = 1_800;

#[derive(Clone, Debug)]
pub struct Clarification {
    /// Normalized questions: `{question, options, multi_select}`.
    pub questions: Vec<Value>,
    pub allow_skip: bool,
    pub timeout_seconds: u64,
}

impl Clarification {
    pub fn is_multi(&self) -> bool {
        self.questions.len() > 1
    }

    pub fn prompt(&self) -> String {
        let mut prompt = self
            .questions
            .first()
            .and_then(|question| question.get("question"))
            .and_then(Value::as_str)
            .unwrap_or("Clarification required")
            .to_string();
        if self.is_multi() {
            prompt.push_str(&format!(" (and {} more)", self.questions.len() - 1));
        }
        prompt
    }
}

fn clean_text(value: &str, limit: usize) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(trimmed.chars().take(limit).collect())
}

fn normalize_options(value: Option<&Value>) -> Result<Vec<String>, String> {
    let Some(value) = value else {
        return Ok(vec![]);
    };
    let array = value
        .as_array()
        .ok_or("options must be an array of strings")?;
    if array.len() > MAX_OPTIONS {
        return Err(format!("at most {MAX_OPTIONS} options are allowed"));
    }
    let mut options = vec![];
    for option in array {
        let option = option
            .as_str()
            .and_then(|value| clean_text(value, MAX_OPTION_CHARS))
            .ok_or("options must be non-empty strings")?;
        if !options.iter().any(|existing| existing == &option) {
            options.push(option);
        }
    }
    Ok(options)
}

fn normalize_question(question: &Value) -> Result<Value, String> {
    let text = question
        .get("question")
        .and_then(Value::as_str)
        .and_then(|value| clean_text(value, MAX_QUESTION_CHARS))
        .ok_or("each question must have non-empty 'question' text")?;
    let options = normalize_options(question.get("options"))?;
    let multi_select = question
        .get("multi_select")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if multi_select && options.is_empty() {
        return Err("multi_select requires options".into());
    }
    Ok(json!({
        "question": text,
        "options": options,
        "multi_select": multi_select,
    }))
}

/// Validate and canonicalize an `ask_user` tool call.
pub fn normalize(arguments: &Value) -> Result<Clarification, String> {
    let allow_skip = arguments
        .get("allow_skip")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    let timeout_seconds = arguments
        .get("timeout_seconds")
        .and_then(Value::as_u64)
        .unwrap_or(DEFAULT_TIMEOUT_SECONDS)
        .clamp(5, MAX_TIMEOUT_SECONDS);

    let questions = if let Some(value) = arguments.get("questions") {
        let array = value
            .as_array()
            .ok_or("questions must be an array of objects")?;
        if array.is_empty() {
            return Err("questions must not be empty".into());
        }
        if array.len() > MAX_QUESTIONS {
            return Err(format!("at most {MAX_QUESTIONS} questions are allowed"));
        }
        array
            .iter()
            .map(normalize_question)
            .collect::<Result<Vec<_>, _>>()?
    } else {
        let text = arguments
            .get("question")
            .and_then(Value::as_str)
            .and_then(|value| clean_text(value, MAX_QUESTION_CHARS))
            .ok_or("question or questions is required")?;
        let options = normalize_options(arguments.get("options"))?;
        vec![json!({
            "question": text,
            "options": options,
            "multi_select": false,
        })]
    };

    Ok(Clarification {
        questions,
        allow_skip,
        timeout_seconds,
    })
}

/// Build the tool result returned to the model from a resolved approval.
///
/// Plain string answers keep the historical `{"answer": "..."}` shape. JSON
/// objects and arrays are returned under `answers`, which is what clients use
/// when they answer several questions at once.
pub fn answer_result(answer: Option<&str>, status: ApprovalStatus) -> Value {
    if matches!(
        status,
        ApprovalStatus::Skipped | ApprovalStatus::Expired | ApprovalStatus::Cancelled
    ) {
        return json!({
            "skipped": true,
            "reason": match status {
                ApprovalStatus::Expired => "the user did not answer before the timeout",
                ApprovalStatus::Cancelled => "the clarification was cancelled",
                _ => "the user skipped this question",
            },
        });
    }
    let answer = answer.unwrap_or_default().trim();
    match serde_json::from_str::<Value>(answer) {
        // Clients may send either the raw answers array/object or an
        // `{"answers": ...}` envelope. Do not wrap the envelope twice.
        Ok(Value::Object(map)) if map.contains_key("answers") => Value::Object(map),
        Ok(value @ (Value::Object(_) | Value::Array(_))) => json!({"answers": value}),
        _ => json!({"answer": answer}),
    }
}

fn check_answer_entries(entries: &[Value], clarification: &Clarification) -> Result<(), String> {
    if entries.len() > clarification.questions.len() {
        return Err("answers contains more entries than questions".into());
    }
    for (entry, question) in entries.iter().zip(clarification.questions.iter()) {
        let multi = question
            .get("multi_select")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if multi && !entry.is_array() && !entry.is_null() {
            return Err("multi_select answers must be arrays".into());
        }
    }
    Ok(())
}

/// Validate a client-supplied answer against the stored question shape.
/// Answers may be a plain string (single question) or JSON for multi-question
/// responses. The check is intentionally structural rather than semantic:
/// clients can still use free-form text for any question.
pub fn check_answer(arguments: &Value, answer: &str) -> Result<(), String> {
    if answer.chars().count() > 20_000 {
        return Err("answer is too long".into());
    }
    let clarification = normalize(arguments)?;
    if clarification.questions.len() <= 1 {
        return Ok(());
    }
    if answer.trim().is_empty() {
        return Err("answer is required".into());
    }
    let Ok(value) = serde_json::from_str::<Value>(answer) else {
        // A free-form string is a valid answer to the first question; the
        // remaining questions are considered skipped.
        return Ok(());
    };
    if let Some(entries) = value.get("answers").and_then(Value::as_array) {
        return check_answer_entries(entries, &clarification);
    }
    // A bare array is accepted as shorthand for `{"answers": [...]}`, so it
    // must satisfy the same entry-count and multi-select constraints.
    if let Some(entries) = value.as_array() {
        return check_answer_entries(entries, &clarification);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_legacy_and_multi_question_shapes() {
        let legacy = normalize(&json!({"question": "City?", "options": ["A", "B"]})).unwrap();
        assert_eq!(legacy.questions.len(), 1);
        assert_eq!(legacy.questions[0]["question"], "City?");
        assert!(legacy.allow_skip);
        assert_eq!(legacy.timeout_seconds, DEFAULT_TIMEOUT_SECONDS);

        let multi = normalize(&json!({
            "questions": [
                {"question": "Which?", "options": ["a", "b"], "multi_select": true},
                {"question": "Why?"}
            ],
            "allow_skip": false,
            "timeout_seconds": 60
        }))
        .unwrap();
        assert_eq!(multi.questions.len(), 2);
        assert_eq!(multi.questions[0]["multi_select"], true);
        assert!(!multi.allow_skip);
        assert_eq!(multi.timeout_seconds, 60);
        assert!(multi.prompt().contains("and 1 more"));
    }

    #[test]
    fn rejects_malformed_questions() {
        assert!(normalize(&json!({})).is_err());
        assert!(normalize(&json!({"questions": []})).is_err());
        assert!(
            normalize(&json!({"questions": [{"question": "x", "multi_select": true}]})).is_err()
        );
        let six = json!({
            "questions": [
                {"question": "a"}, {"question": "b"}, {"question": "c"},
                {"question": "d"}, {"question": "e"}, {"question": "f"}
            ]
        });
        assert!(normalize(&six).is_err());
    }

    #[test]
    fn parses_answers_without_losing_legacy_shape() {
        assert_eq!(
            answer_result(Some("Tokyo"), ApprovalStatus::Allowed),
            json!({"answer": "Tokyo"})
        );
        assert_eq!(
            answer_result(Some(r#"{"answers":["a","b"]}"#), ApprovalStatus::Allowed),
            json!({"answers": ["a", "b"]})
        );
        assert_eq!(
            answer_result(None, ApprovalStatus::Skipped)["skipped"],
            true
        );
        assert_eq!(
            answer_result(None, ApprovalStatus::Expired)["skipped"],
            true
        );
    }

    #[test]
    fn answer_check_rejects_oversized_multi_select() {
        let arguments = json!({
            "questions": [
                {"question": "Pick", "options": ["a"], "multi_select": true},
                {"question": "Why"}
            ]
        });
        assert!(check_answer(&arguments, "a").is_ok());
        assert!(check_answer(&arguments, r#"{"answers":["a"]}"#).is_err());
        assert!(check_answer(&arguments, r#"{"answers":[["a"],"because"]}"#).is_ok());
        assert!(check_answer(&arguments, r#"{"answers":[["a"],"because","extra"]}"#).is_err());
        // A bare array gets the same validation as the envelope form.
        assert!(check_answer(&arguments, r#"[["a"],"because"]"#).is_ok());
        assert!(check_answer(&arguments, r#"["a","because"]"#).is_err());
        assert!(check_answer(&arguments, r#"[["a"],"because","extra"]"#).is_err());
    }
}
