//! create_project — scaffold a fresh project, ready to build on.

use serde_json::json;
use std::process::Command;

use super::Ctx;

const TEMPLATES: &[&str] = &["python", "node", "rust", "static_web", "fullstack", "empty"];

fn readme(name: &str, getting_started: &str) -> String {
    format!(
        "# {name}\n\nCreated by ALFRED on {date}.\n\n## Getting started\n\n{gs}\n",
        name = name,
        date = chrono::Local::now().format("%Y-%m-%d"),
        gs = getting_started
    )
}

pub fn create_project(ctx: &Ctx, args: &serde_json::Value) -> Result<serde_json::Value, String> {
    let name = args["name"].as_str().unwrap_or("").trim().to_string();
    if name.is_empty() {
        return Err("Project name is required.".into());
    }
    let template = args["template"].as_str().unwrap_or("python").trim().to_lowercase();
    if !TEMPLATES.contains(&template.as_str()) {
        return Ok(json!({"error": format!("Unknown template '{}'. Options: {}", template, TEMPLATES.join(", "))}));
    }
    let path = args["path"].as_str().unwrap_or("");
    let base = if path.is_empty() {
        ctx.working_dir()?
    } else {
        ctx.resolve_path(path)?
    };
    let root = base.join(&name);
    if root.exists() {
        return Ok(json!({"error": format!("'{}' already exists — pick another name or path.", root.display())}));
    }
    std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;

    let mut created: Vec<String> = vec![];
    let mut w = |rel: &str, content: &str| -> Result<(), String> {
        let target = root.join(rel);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::write(&target, content).map_err(|e| e.to_string())?;
        created.push(target.display().to_string());
        Ok(())
    };

    let result = (|| -> Result<(), String> {
        match template.as_str() {
            "python" => {
                w("main.py", &format!("def main() -> None:\n    print(\"Hello from {}!\")\n\n\nif __name__ == \"__main__\":\n    main()\n", name))?;
                w("requirements.txt", "")?;
                w(".gitignore", "__pycache__/\n*.pyc\n.venv/\nvenv/\n.env\n*.egg-info/\ndist/\nbuild/\n")?;
                w("README.md", &readme(&name, "```\npython -m venv .venv\n.venv\\Scripts\\activate\npip install -r requirements.txt\npython main.py\n```"))?;
            }
            "node" => {
                let pkg = serde_json::json!({
                    "name": name,
                    "version": "0.1.0",
                    "type": "commonjs",
                    "scripts": {"start": "node index.js"},
                    "dependencies": {}
                });
                w("package.json", &(serde_json::to_string_pretty(&pkg).unwrap() + "\n"))?;
                w("index.js", &format!("console.log(\"Hello from {}!\");\n", name))?;
                w(".gitignore", "node_modules/\n.env\ndist/\ncoverage/\n")?;
                w("README.md", &readme(&name, "```\nnpm install\nnpm start\n```"))?;
            }
            "static_web" => {
                w("index.html", &format!(
                    "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n  <meta charset=\"UTF-8\">\n  <title>{}</title>\n  <link rel=\"stylesheet\" href=\"style.css\">\n</head>\n<body>\n  <main>\n    <h1>{}</h1>\n    <p>Scaffolded by ALFRED.</p>\n  </main>\n  <script src=\"script.js\"></script>\n</body>\n</html>\n",
                    name, name
                ))?;
                w("style.css", "body {\n  font-family: system-ui, sans-serif;\n  margin: 3rem auto;\n  max-width: 42rem;\n}\n")?;
                w("script.js", &format!("console.log(\"{} ready\");\n", name))?;
                w("README.md", &readme(&name, "Open index.html in a browser."))?;
            }
            "rust" => {
                w("Cargo.toml", &format!("[package]\nname = \"{}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\n", name.to_lowercase().replace(' ', "-")))?;
                w("src/main.rs", &format!("fn main() {{\n    println!(\"Hello from {}!\");\n}}\n", name))?;
                w(".gitignore", "/target\nCargo.lock\n")?;
                w("README.md", &readme(&name, "```\ncargo run\ncargo test\n```"))?;
            }
            "fullstack" => {
                w("backend/main.py", "from http.server import HTTPServer, SimpleHTTPRequestHandler\n\nif __name__ == '__main__':\n    print('Server on http://localhost:8000')\n    HTTPServer(('0.0.0.0', 8000), SimpleHTTPRequestHandler).serve_forever()\n")?;
                w("frontend/index.html", &format!("<!DOCTYPE html>\n<html><head><meta charset=\"UTF-8\"><title>{}</title></head><body><h1>{}</h1></body></html>\n", name, name))?;
                w(".gitignore", "__pycache__/\nnode_modules/\n.env\n")?;
                w("README.md", &readme(&name, "```\npython backend/main.py\n```"))?;
            }
            _ => {
                w(".gitkeep", "")?;
                w("README.md", &readme(&name, "A blank canvas."))?;
            }
        }
        Ok(())
    })();

    result.map_err(|e| e)?;

    let mut git_result = String::new();
    if args["git_init"].as_bool().unwrap_or(true) {
        let init = || -> Result<(), String> {
            for cmd_args in [
                vec!["init", "-q"],
                vec!["add", "-A"],
                vec!["commit", "-q", "-m", "Initial commit (by ALFRED)"],
            ] {
                let mut c = Command::new("git");
                c.args(&cmd_args).current_dir(&root);
                let out = c.output().map_err(|e| e.to_string())?;
                if !out.status.success() {
                    return Err(format!("git {:?} failed", cmd_args));
                }
            }
            Ok(())
        };
        git_result = match init() {
            Ok(_) => "initialized with an initial commit".into(),
            Err(e) => format!("git init skipped ({})", e),
        };
    }

    crate::workspaces::register_workspace(&root);

    Ok(json!({
        "project_root": root.display().to_string(),
        "template": template,
        "created": created,
        "git": git_result
    }))
}

pub fn schema() -> serde_json::Value {
    json!({
        "type": "function",
        "function": {
            "name": "create_project",
            "description": "Scaffold a new project folder with starter files and (optionally) git. Templates: python (main.py + venv instructions), node (package.json + index.js), static_web (html/css/js), empty.",
            "parameters": {
                "type": "object",
                "properties": {
                    "name": {"type": "string", "description": "Project / folder name."},
                    "template": {"type": "string", "enum": TEMPLATES},
                    "path": {"type": "string", "description": "Parent folder (default: current directory)."},
                    "git_init": {"type": "boolean", "description": "Run git init + initial commit (default true)."}
                },
                "required": ["name"]
            }
        }
    })
}

pub fn brief(args: &serde_json::Value) -> String {
    format!(
        "{} ({})",
        args["name"].as_str().unwrap_or(""),
        args["template"].as_str().unwrap_or("python")
    )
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
    fn test_projects_schema_and_brief() {
        let s = schema();
        assert_eq!(s["function"]["name"], "create_project");
        let b = brief(&json!({"name": "my_api", "template": "rust"}));
        assert_eq!(b, "my_api (rust)");
    }

    #[test]
    fn test_create_project_validation() {
        let ctx = test_ctx();

        // Empty name
        let res = create_project(&ctx, &json!({"name": ""}));
        assert!(res.is_err());
        assert!(res.unwrap_err().contains("Project name is required"));

        // Unknown template
        let res_tmpl = create_project(&ctx, &json!({"name": "foo", "template": "cobol"})).unwrap();
        assert!(res_tmpl["error"].as_str().unwrap().contains("Unknown template"));
    }

    #[test]
    fn test_create_project_scaffolding_templates() {
        let ctx = test_ctx();
        let temp_dir = std::env::temp_dir().join(format!("alfred_proj_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&temp_dir);

        // 1. Python template
        let res_py = create_project(&ctx, &json!({
            "name": "py_app",
            "template": "python",
            "path": temp_dir.to_str().unwrap(),
            "git_init": false
        })).unwrap();
        assert!(res_py["project_root"].is_string());
        let py_root = temp_dir.join("py_app");
        assert!(py_root.join("main.py").exists());
        assert!(py_root.join("requirements.txt").exists());
        assert!(py_root.join(".gitignore").exists());
        assert!(py_root.join("README.md").exists());

        // 2. Rust template
        let res_rs = create_project(&ctx, &json!({
            "name": "rust_service",
            "template": "rust",
            "path": temp_dir.to_str().unwrap(),
            "git_init": false
        })).unwrap();
        assert!(res_rs["project_root"].is_string());
        let rs_root = temp_dir.join("rust_service");
        assert!(rs_root.join("Cargo.toml").exists());
        assert!(rs_root.join("src/main.rs").exists());

        // 3. Static Web template
        let res_web = create_project(&ctx, &json!({
            "name": "landing_page",
            "template": "static_web",
            "path": temp_dir.to_str().unwrap(),
            "git_init": false
        })).unwrap();
        assert!(res_web["project_root"].is_string());
        let web_root = temp_dir.join("landing_page");
        assert!(web_root.join("index.html").exists());
        assert!(web_root.join("style.css").exists());
        assert!(web_root.join("script.js").exists());

        // 4. Collision check: creating py_app again returns error
        let res_col = create_project(&ctx, &json!({
            "name": "py_app",
            "template": "python",
            "path": temp_dir.to_str().unwrap(),
            "git_init": false
        })).unwrap();
        assert!(res_col["error"].as_str().unwrap().contains("already exists"));

        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}


