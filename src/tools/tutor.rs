//! teach_topic — interactive tutoring & study-guide builder.

use serde_json::{json, Value};
use std::path::PathBuf;

use super::Ctx;

pub fn teach_topic(ctx: &Ctx, args: &Value) -> Result<Value, String> {
    let topic = args["topic"].as_str().unwrap_or("").trim();
    if topic.is_empty() {
        return Err("topic is required.".into());
    }
    let summary = args["mental_model"].as_str().unwrap_or("").trim();
    let diagram = args["diagram"].as_str().unwrap_or("").trim();
    let steps = args["steps"].as_array().cloned().unwrap_or_default();
    let exercises = args["exercises"].as_array().cloned().unwrap_or_default();
    let save_path = args["save_path"].as_str().unwrap_or("").trim();

    let mut guide = format!("# Lesson: {}\n\n", topic);
    if !summary.is_empty() {
        guide.push_str(&format!("## Core Mental Model\n{}\n\n", summary));
    }
    if !diagram.is_empty() {
        guide.push_str(&format!("## Architecture / Flow\n```text\n{}\n```\n\n", diagram));
    }
    if !steps.is_empty() {
        guide.push_str("## Step-by-Step Breakdown\n");
        for (i, s) in steps.iter().enumerate() {
            if let Some(txt) = s.as_str() {
                guide.push_str(&format!("{}. {}\n", i + 1, txt));
            }
        }
        guide.push('\n');
    }
    if !exercises.is_empty() {
        guide.push_str("## Practice Checkpoints\n");
        for (i, ex) in exercises.iter().enumerate() {
            if let Some(txt) = ex.as_str() {
                guide.push_str(&format!("- **Q{}**: {}\n", i + 1, txt));
            }
        }
    }

    let mut saved_file = String::new();
    if !save_path.is_empty() {
        let p = PathBuf::from(save_path);
        if let Some(parent) = p.parent() {
            if !parent.as_os_str().is_empty() {
                let _ = std::fs::create_dir_all(parent);
            }
        }
        std::fs::write(&p, &guide).map_err(|e| e.to_string())?;
        saved_file = p.display().to_string();
    }

    // Record learning topic in Alfred's persistent memory
    if let Ok(mut mem) = ctx.memory.lock() {
        let key = format!("studied:{}", topic.to_lowercase());
        let _ = mem.remember(
            &key,
            &format!("Studied on {}", chrono::Local::now().format("%Y-%m-%d")),
            "learning",
        );
    }

    Ok(json!({
        "topic": topic,
        "lesson_markdown": guide,
        "saved_to": saved_file,
        "recorded_in_memory": true,
    }))
}

pub fn schema() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": "teach_topic",
            "description": "Create a structured interactive lesson on any programming, math, system design, or general topic — with a core mental model, ASCII/Mermaid diagram, step-by-step explanation, and practice exercises. Automatically tracks progress in Alfred's learning memory.",
            "parameters": {
                "type": "object",
                "properties": {
                    "topic": {"type": "string", "description": "Subject or concept to teach."},
                    "mental_model": {"type": "string", "description": "1-paragraph intuition / mental model."},
                    "diagram": {"type": "string", "description": "ASCII or Mermaid diagram illustrating the concept."},
                    "steps": {"type": "array", "items": {"type": "string"}, "description": "Progressive concepts or code steps."},
                    "exercises": {"type": "array", "items": {"type": "string"}, "description": "Comprehension questions or hands-on mini challenges."},
                    "save_path": {"type": "string", "description": "Optional .md file path to save the study guide."}
                },
                "required": ["topic", "mental_model", "steps"]
            }
        }
    })
}

pub fn brief(args: &Value) -> String {
    args["topic"].as_str().unwrap_or("lesson").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::core::{Event, Sink};
    use crate::memory::Memory;
    use crate::tools::Jobs;
    use std::sync::{Arc, Mutex};

    struct DummySink;
    impl Sink for DummySink {
        fn emit(&self, _event: Event) {}
        fn approve(&self, _prompt: &str) -> bool {
            true
        }
    }

    fn test_ctx() -> Ctx {
        Ctx {
            cfg: Config::default(),
            memory: Arc::new(Mutex::new(Memory { facts: vec![] })),
            jobs: Jobs::new(),
            sink: Arc::new(DummySink),
        }
    }

    #[test]
    fn test_tutor_schema_and_brief() {
        let s = schema();
        assert_eq!(s["function"]["name"], "teach_topic");
        let b = brief(&json!({"topic": "Rust Concurrency"}));
        assert_eq!(b, "Rust Concurrency");
    }

    #[test]
    fn test_teach_topic_validation() {
        let ctx = test_ctx();
        let res = teach_topic(&ctx, &json!({"topic": ""}));
        assert!(res.is_err());
        assert!(res.unwrap_err().contains("topic is required"));
    }

    #[test]
    fn test_teach_topic_structure_and_memory_persistence() {
        let ctx = test_ctx();
        let temp_dir = std::env::temp_dir().join(format!("alfred_tutor_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&temp_dir);
        let save_file = temp_dir.join("rust_lifetimes.md");

        let args = json!({
            "topic": "Rust Lifetimes",
            "mental_model": "Lifetimes prevent dangling references at compile time without a GC.",
            "diagram": "┌─── Owner 'a ───┐\n│ &Ref 'b (b <= a) │\n└────────────────┘",
            "steps": ["Named lifetime parameters 'a", "Elision rules in functions", "Structs with references"],
            "exercises": ["Add lifetime to function taking two string slices and returning the longest"],
            "save_path": save_file.to_str().unwrap()
        });

        let res = teach_topic(&ctx, &args).expect("teach_topic should succeed");
        assert_eq!(res["topic"], "Rust Lifetimes");
        assert_eq!(res["recorded_in_memory"], true);
        assert_eq!(res["saved_to"], save_file.display().to_string());

        // Verify markdown file content
        assert!(save_file.exists());
        let md = std::fs::read_to_string(&save_file).unwrap();
        assert!(md.contains("# Lesson: Rust Lifetimes"));
        assert!(md.contains("## Core Mental Model"));
        assert!(md.contains("## Architecture / Flow"));
        assert!(md.contains("## Step-by-Step Breakdown"));
        assert!(md.contains("1. Named lifetime parameters 'a"));
        assert!(md.contains("## Practice Checkpoints"));

        // Verify memory persistence
        let mem = ctx.memory.lock().unwrap();
        let facts = mem.recall("studied:rust lifetimes", 5);
        assert!(!facts.is_empty(), "expected lesson to be recorded in memory");
        assert_eq!(facts[0].category, "learning");

        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}

