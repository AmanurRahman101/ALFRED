//! make_report — generate executive reports in styled HTML, Markdown, or Word (.docx).

use serde_json::{json, Value};
use std::io::Write;
use std::path::PathBuf;

use super::Ctx;

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub fn make_report(_ctx: &Ctx, args: &Value) -> Result<Value, String> {
    let title = args["title"].as_str().unwrap_or("Executive Report").trim();
    let subtitle = args["subtitle"].as_str().unwrap_or("Prepared by ALFRED").trim();
    let file_path = args["file_path"].as_str().unwrap_or("").trim();
    if file_path.is_empty() {
        return Err("file_path is required (e.g. 'report.html', 'report.md', or 'report.docx').".into());
    }
    let out = PathBuf::from(file_path);
    if let Some(parent) = out.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
    }

    let sections = args["sections"].as_array().cloned().unwrap_or_default();
    let metrics = args["metrics"].as_array().cloned().unwrap_or_default();
    let ext = out
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("html")
        .to_lowercase();

    match ext.as_str() {
        "md" => {
            let mut md = format!(
                "# {}\n\n*{}{} — {}*\n\n---\n\n",
                title,
                subtitle,
                if subtitle.is_empty() { "" } else { "" },
                chrono::Local::now().format("%Y-%m-%d")
            );
            if !metrics.is_empty() {
                md.push_str("## Key Metrics\n\n| Metric | Value |\n|---|---|\n");
                for m in &metrics {
                    md.push_str(&format!(
                        "| {} | **{}** |\n",
                        m["label"].as_str().unwrap_or(""),
                        m["value"].as_str().unwrap_or("")
                    ));
                }
                md.push('\n');
            }
            for sec in &sections {
                md.push_str(&format!("## {}\n\n", sec["heading"].as_str().unwrap_or("Section")));
                if let Some(body) = sec["body"].as_str() {
                    md.push_str(body);
                    md.push_str("\n\n");
                }
                if let Some(bullets) = sec["bullets"].as_array() {
                    for b in bullets {
                        if let Some(s) = b.as_str() {
                            md.push_str(&format!("- {}\n", s));
                        }
                    }
                    md.push('\n');
                }
            }
            std::fs::write(&out, md).map_err(|e| e.to_string())?;
        }
        "docx" => {
            write_docx(&out, title, subtitle, &sections)?;
        }
        _ => {
            let mut kpi_html = String::new();
            if !metrics.is_empty() {
                kpi_html.push_str("<div class=\"metrics\">");
                for m in &metrics {
                    kpi_html.push_str(&format!(
                        "<div class=\"kpi\"><div class=\"kpi-val\">{}</div><div class=\"kpi-lbl\">{}</div></div>",
                        html_escape(m["value"].as_str().unwrap_or("")),
                        html_escape(m["label"].as_str().unwrap_or(""))
                    ));
                }
                kpi_html.push_str("</div>");
            }
            let mut sec_html = String::new();
            for sec in &sections {
                sec_html.push_str("<section class=\"card\">");
                sec_html.push_str(&format!(
                    "<h2>{}</h2>",
                    html_escape(sec["heading"].as_str().unwrap_or("Section"))
                ));
                if let Some(body) = sec["body"].as_str() {
                    if !body.trim().is_empty() {
                        sec_html.push_str(&format!("<p>{}</p>", html_escape(body)));
                    }
                }
                if let Some(bullets) = sec["bullets"].as_array() {
                    if !bullets.is_empty() {
                        sec_html.push_str("<ul>");
                        for b in bullets {
                            if let Some(s) = b.as_str() {
                                sec_html.push_str(&format!("<li>{}</li>", html_escape(s)));
                            }
                        }
                        sec_html.push_str("</ul>");
                    }
                }
                sec_html.push_str("</section>");
            }

            let html = format!(
                r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="UTF-8">
<title>{title}</title>
<style>
  body {{ font-family: 'Segoe UI', Calibri, sans-serif; background: #0f172a; color: #f1f5f9; margin: 0; padding: 2.5rem; }}
  .container {{ max-width: 900px; margin: 0 auto; }}
  header {{ border-bottom: 2px solid #c9a227; padding-bottom: 1.2rem; margin-bottom: 2rem; }}
  h1 {{ color: #f8fafc; margin: 0 0 0.4rem 0; font-size: 2.1rem; }}
  .sub {{ color: #c9a227; font-size: 1rem; letter-spacing: 0.04em; }}
  .metrics {{ display: grid; grid-template-columns: repeat(auto-fit, minmax(180px, 1fr)); gap: 1rem; margin-bottom: 2rem; }}
  .kpi {{ background: #1e293b; border: 1px solid #334155; border-top: 3px solid #c9a227; border-radius: 8px; padding: 1rem 1.2rem; }}
  .kpi-val {{ font-size: 1.6rem; font-weight: 700; color: #f8fafc; }}
  .kpi-lbl {{ font-size: 0.85rem; color: #94a3b8; margin-top: 0.25rem; }}
  .card {{ background: #1e293b; border: 1px solid #334155; border-radius: 8px; padding: 1.4rem 1.6rem; margin-bottom: 1.2rem; }}
  h2 {{ color: #e2e8f0; border-left: 3px solid #c9a227; padding-left: 0.65rem; margin-top: 0; font-size: 1.25rem; }}
  p, li {{ line-height: 1.65; color: #cbd5e1; }}
  footer {{ text-align: right; color: #64748b; font-size: 0.8rem; margin-top: 2rem; }}
  @media print {{ body {{ background: #fff; color: #111; }} .card, .kpi {{ background: #f8fafc; border-color: #cbd5e1; }} h1, h2, .kpi-val {{ color: #0f172a; }} p, li {{ color: #334155; }} }}
</style>
</head>
<body>
<div class="container">
  <header>
    <h1>{title}</h1>
    <div class="sub">{sub} · {date}</div>
  </header>
  {kpis}
  {secs}
  <footer>Generated by ALFRED</footer>
</div>
</body>
</html>"#,
                title = html_escape(title),
                sub = html_escape(subtitle),
                date = chrono::Local::now().format("%B %d, %Y"),
                kpis = kpi_html,
                secs = sec_html
            );
            std::fs::write(&out, html).map_err(|e| e.to_string())?;
        }
    }

    Ok(json!({
        "saved": out.display().to_string(),
        "format": ext,
        "sections": sections.len(),
    }))
}

fn write_docx(out: &PathBuf, title: &str, subtitle: &str, sections: &[Value]) -> Result<(), String> {
    let file = std::fs::File::create(out).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);

    let ct = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>
  <Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>
</Types>"#;
    zip.start_file("[Content_Types].xml", opts).map_err(|e| e.to_string())?;
    zip.write_all(ct.as_bytes()).map_err(|e| e.to_string())?;

    let rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>
</Relationships>"#;
    zip.start_file("_rels/.rels", opts).map_err(|e| e.to_string())?;
    zip.write_all(rels.as_bytes()).map_err(|e| e.to_string())?;

    let w_para = |text: &str, bold: bool, sz_half_pt: u32| -> String {
        format!(
            r#"<w:p><w:r><w:rPr>{}<w:sz w:val="{}"/></w:rPr><w:t>{}</w:t></w:r></w:p>"#,
            if bold { "<w:b/>" } else { "" },
            sz_half_pt,
            html_escape(text)
        )
    };

    let mut body = String::new();
    body.push_str(&w_para(title, true, 40));
    if !subtitle.is_empty() {
        body.push_str(&w_para(subtitle, false, 24));
    }
    for sec in sections {
        body.push_str(&w_para(sec["heading"].as_str().unwrap_or("Section"), true, 28));
        if let Some(b) = sec["body"].as_str() {
            body.push_str(&w_para(b, false, 22));
        }
        if let Some(bullets) = sec["bullets"].as_array() {
            for item in bullets {
                if let Some(s) = item.as_str() {
                    body.push_str(&w_para(&format!("• {}", s), false, 22));
                }
            }
        }
    }

    let doc = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>{}<w:sectPr/></w:body>
</w:document>"#,
        body
    );
    zip.start_file("word/document.xml", opts).map_err(|e| e.to_string())?;
    zip.write_all(doc.as_bytes()).map_err(|e| e.to_string())?;
    zip.finish().map_err(|e| e.to_string())?;
    Ok(())
}

pub fn schema() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": "make_report",
            "description": "Generate a polished executive report in standalone styled HTML (.html), Markdown (.md), or Microsoft Word (.docx) with KPI metric cards, sections, and bullet points.",
            "parameters": {
                "type": "object",
                "properties": {
                    "file_path": {"type": "string", "description": "Output path ending in .html, .md, or .docx"},
                    "title": {"type": "string", "description": "Report title"},
                    "subtitle": {"type": "string", "description": "Optional subtitle"},
                    "metrics": {
                        "type": "array",
                        "description": "Optional KPI metric cards: [{\"label\": \"...\", \"value\": \"...\"}]",
                        "items": {"type": "object"}
                    },
                    "sections": {
                        "type": "array",
                        "description": "Report sections: [{\"heading\": \"...\", \"body\": \"...\", \"bullets\": [\"...\"]}]",
                        "items": {"type": "object"}
                    }
                },
                "required": ["file_path", "title", "sections"]
            }
        }
    })
}

pub fn brief(args: &Value) -> String {
    args["file_path"].as_str().unwrap_or("report.html").to_string()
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
    fn test_report_schema_and_brief() {
        let s = schema();
        assert_eq!(s["function"]["name"], "make_report");
        let b = brief(&json!({"file_path": "audit_findings.html"}));
        assert_eq!(b, "audit_findings.html");
    }

    #[test]
    fn test_make_report_validation() {
        let ctx = test_ctx();
        let res = make_report(&ctx, &json!({"file_path": ""}));
        assert!(res.is_err());
        assert!(res.unwrap_err().contains("file_path is required"));
    }

    #[test]
    fn test_make_report_markdown() {
        let ctx = test_ctx();
        let temp_dir = std::env::temp_dir().join(format!("alfred_report_md_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&temp_dir);
        let out_path = temp_dir.join("report.md");

        let args = json!({
            "file_path": out_path.to_str().unwrap(),
            "title": "Quarterly Security Audit",
            "subtitle": "Confidential",
            "metrics": [{"label": "Open Vulnerabilities", "value": "0"}, {"label": "Pass Rate", "value": "100%"}],
            "sections": [
                {
                    "heading": "Scope",
                    "body": "Full penetration test of all endpoints.",
                    "bullets": ["Win32 APIs checked", "Pipe buffers verified"]
                }
            ]
        });

        let res = make_report(&ctx, &args).expect("markdown report should succeed");
        assert_eq!(res["format"], "md");
        assert!(out_path.exists());
        let content = std::fs::read_to_string(&out_path).unwrap();
        assert!(content.contains("# Quarterly Security Audit"));
        assert!(content.contains("| Open Vulnerabilities | **0** |"));
        assert!(content.contains("## Scope"));
        assert!(content.contains("- Win32 APIs checked"));

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_make_report_html() {
        let ctx = test_ctx();
        let temp_dir = std::env::temp_dir().join(format!("alfred_report_html_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&temp_dir);
        let out_path = temp_dir.join("report.html");

        let args = json!({
            "file_path": out_path.to_str().unwrap(),
            "title": "Fleet Command Status",
            "metrics": [{"label": "Agents Online", "value": "8"}],
            "sections": [
                {
                    "heading": "Cluster Overview",
                    "body": "All worker nodes responding normally."
                }
            ]
        });

        let res = make_report(&ctx, &args).expect("html report should succeed");
        assert_eq!(res["format"], "html");
        assert!(out_path.exists());
        let content = std::fs::read_to_string(&out_path).unwrap();
        assert!(content.contains("<!DOCTYPE html>"));
        assert!(content.contains("Fleet Command Status"));
        assert!(content.contains("Agents Online"));
        assert!(content.contains("Cluster Overview"));

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_make_report_docx() {
        let ctx = test_ctx();
        let temp_dir = std::env::temp_dir().join(format!("alfred_report_docx_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&temp_dir);
        let out_path = temp_dir.join("report.docx");

        let args = json!({
            "file_path": out_path.to_str().unwrap(),
            "title": "Word Document Report",
            "subtitle": "Generated natively",
            "sections": [
                {
                    "heading": "Introduction",
                    "body": "This report was generated using pure Rust OOXML zip packaging.",
                    "bullets": ["Point 1", "Point 2"]
                }
            ]
        });

        let res = make_report(&ctx, &args).expect("docx report should succeed");
        assert_eq!(res["format"], "docx");
        assert!(out_path.exists());

        let file = std::fs::File::open(&out_path).unwrap();
        let mut archive = zip::ZipArchive::new(file).unwrap();
        assert!(archive.by_name("[Content_Types].xml").is_ok());
        assert!(archive.by_name("_rels/.rels").is_ok());
        assert!(archive.by_name("word/document.xml").is_ok());

        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}

