//! Memory tools: let the model store and retrieve facts about the user.

use serde_json::json;

use super::Ctx;

pub fn remember_fact(ctx: &Ctx, args: &serde_json::Value) -> Result<serde_json::Value, String> {
    let key = args["key"].as_str().unwrap_or("").trim().to_string();
    let value = args["value"].as_str().unwrap_or("").trim().to_string();
    let category = args["category"].as_str().unwrap_or("general").to_string();
    if key.is_empty() || value.is_empty() {
        return Err("Both key and value are required.".into());
    }
    let mut mem = ctx.memory.lock().map_err(|_| "memory poisoned".to_string())?;
    mem.remember(&key, &value, &category).map_err(|e| e.to_string())?;
    Ok(json!({"remembered": {"key": key, "value": value, "category": category}}))
}

pub fn recall_facts(ctx: &Ctx, args: &serde_json::Value) -> Result<serde_json::Value, String> {
    let query = args["query"].as_str().unwrap_or("");
    let mem = ctx.memory.lock().map_err(|_| "memory poisoned".to_string())?;
    let facts = mem.recall(query, 20);
    let list: Vec<serde_json::Value> = facts
        .iter()
        .map(|f| json!({"key": f.key, "value": f.value, "category": f.category}))
        .collect();
    Ok(json!({"facts": list, "count": list.len()}))
}

pub fn forget_fact(ctx: &Ctx, args: &serde_json::Value) -> Result<serde_json::Value, String> {
    let key = args["key"].as_str().unwrap_or("").trim().to_string();
    let mut mem = ctx.memory.lock().map_err(|_| "memory poisoned".to_string())?;
    let removed = mem.forget(&key).map_err(|e| e.to_string())?;
    Ok(json!({"forgotten": if removed { json!(key) } else { serde_json::Value::Null }, "found": removed}))
}

pub fn schemas() -> Vec<serde_json::Value> {
    vec![
        json!({
            "type": "function",
            "function": {
                "name": "remember_fact",
                "description": "Persist a durable fact about the user or their setup (preferences, ongoing projects, names). Use whenever the user shares something worth remembering long-term.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "key": {"type": "string", "description": "Short slug, e.g. 'favorite-editor'."},
                        "value": {"type": "string"},
                        "category": {"type": "string", "description": "e.g. preferences, projects, people."}
                    },
                    "required": ["key", "value"]
                }
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "recall_facts",
                "description": "Retrieve stored facts. Empty query returns the most recent ones.",
                "parameters": {"type": "object", "properties": {"query": {"type": "string"}}}
            }
        }),
        json!({
            "type": "function",
            "function": {
                "name": "forget_fact",
                "description": "Delete a stored fact by its key.",
                "parameters": {"type": "object", "properties": {"key": {"type": "string"}}, "required": ["key"]}
            }
        }),
    ]
}

pub fn brief_remember(args: &serde_json::Value) -> String {
    format!("{} = {}", args["key"].as_str().unwrap_or(""), args["value"].as_str().unwrap_or(""))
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
    fn test_memory_tools_schemas_and_brief() {
        let s = schemas();
        assert_eq!(s.len(), 3);
        assert_eq!(s[0]["function"]["name"], "remember_fact");
        assert_eq!(s[1]["function"]["name"], "recall_facts");
        assert_eq!(s[2]["function"]["name"], "forget_fact");

        let b = brief_remember(&json!({"key": "favorite_color", "value": "navy"}));
        assert_eq!(b, "favorite_color = navy");
    }

    #[test]
    fn test_memory_tools_validation() {
        let ctx = test_ctx();

        // Empty key or value
        let res = remember_fact(&ctx, &json!({"key": "", "value": "val"}));
        assert!(res.is_err());
        let res2 = remember_fact(&ctx, &json!({"key": "k", "value": ""}));
        assert!(res2.is_err());
    }

    #[test]
    fn test_remember_recall_forget_lifecycle() {
        let ctx = test_ctx();

        // 1. Remember facts
        let r1 = remember_fact(&ctx, &json!({
            "key": "editor",
            "value": "neovim",
            "category": "preferences"
        })).expect("remember editor");
        assert_eq!(r1["remembered"]["key"], "editor");
        assert_eq!(r1["remembered"]["value"], "neovim");

        let r2 = remember_fact(&ctx, &json!({
            "key": "os",
            "value": "windows 11",
            "category": "environment"
        })).expect("remember os");
        assert_eq!(r2["remembered"]["key"], "os");

        // 2. Recall all facts (empty query)
        let rec_all = recall_facts(&ctx, &json!({})).expect("recall all");
        assert_eq!(rec_all["count"], 2);

        // 3. Recall with filter
        let rec_filtered = recall_facts(&ctx, &json!({"query": "neovim"})).expect("recall filtered");
        assert_eq!(rec_filtered["count"], 1);
        assert_eq!(rec_filtered["facts"][0]["key"], "editor");

        let rec_category = recall_facts(&ctx, &json!({"query": "environment"})).expect("recall category");
        assert_eq!(rec_category["count"], 1);
        assert_eq!(rec_category["facts"][0]["key"], "os");

        // 4. Forget fact
        let forg = forget_fact(&ctx, &json!({"key": "editor"})).expect("forget editor");
        assert_eq!(forg["found"], true);
        assert_eq!(forg["forgotten"], "editor");

        // 5. Verify forgotten fact is gone
        let rec_after = recall_facts(&ctx, &json!({"query": "editor"})).expect("recall after forget");
        assert_eq!(rec_after["count"], 0);

        // 6. Forget non-existent fact returns found=false
        let forg_missing = forget_fact(&ctx, &json!({"key": "non_existent"})).expect("forget missing");
        assert_eq!(forg_missing["found"], false);
    }
}


