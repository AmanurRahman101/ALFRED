//! make_spreadsheet — pure-Rust .xlsx Excel workbook generator (OOXML + zip).
//!
//! Supports multiple worksheets, Alfred Navy/Gold styled header rows, numeric
//! cells, Excel formulas (`=SUM(B2:B10)`), and auto-fitted column widths.

use serde_json::{json, Value};
use std::io::Write;
use std::path::PathBuf;

use super::Ctx;

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// Convert 0-based column index to Excel column letters (0 -> A, 25 -> Z, 26 -> AA).
fn col_letter(mut idx: usize) -> String {
    let mut chars = vec![];
    loop {
        chars.push((b'A' + (idx % 26) as u8) as char);
        if idx < 26 {
            break;
        }
        idx = idx / 26 - 1;
    }
    chars.into_iter().rev().collect()
}

const CONTENT_TYPES_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>
  <Default Extension="xml" ContentType="application/xml"/>
  <Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>
  <Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>
  SHEET_OVERRIDES
</Types>"#;

const ROOT_RELS_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>
</Relationships>"#;

const STYLES_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <fonts count="3">
    <font><sz val="11"/><color rgb="FF111111"/><name val="Calibri"/></font>
    <font><b/><sz val="11"/><color rgb="FFF5EFE2"/><name val="Calibri"/></font>
    <font><b/><sz val="11"/><color rgb="FF1B2A4A"/><name val="Calibri"/></font>
  </fonts>
  <fills count="4">
    <fill><patternFill patternType="none"/></fill>
    <fill><patternFill patternType="gray125"/></fill>
    <fill><patternFill patternType="solid"><fgColor rgb="FF1B2A4A"/></patternFill></fill>
    <fill><patternFill patternType="solid"><fgColor rgb="FFF4F6F9"/></patternFill></fill>
  </fills>
  <borders count="2">
    <border><left/><right/><top/><bottom/><diagonal/></border>
    <border>
      <left style="thin"><color rgb="FFD0D7DE"/></left>
      <right style="thin"><color rgb="FFD0D7DE"/></right>
      <top style="thin"><color rgb="FFD0D7DE"/></top>
      <bottom style="thin"><color rgb="FFC9A227"/></bottom>
    </border>
  </borders>
  <cellStyleXfs count="1">
    <xf numFmtId="0" fontId="0" fillId="0" borderId="0"/>
  </cellStyleXfs>
  <cellXfs count="4">
    <xf numFmtId="0" fontId="0" fillId="0" borderId="0" xfId="0"/>
    <xf numFmtId="0" fontId="1" fillId="2" borderId="1" xfId="0" applyFont="1" applyFill="1" applyBorder="1"/>
    <xf numFmtId="0" fontId="0" fillId="0" borderId="1" xfId="0" applyBorder="1"/>
    <xf numFmtId="0" fontId="2" fillId="3" borderId="1" xfId="0" applyFont="1" applyFill="1" applyBorder="1"/>
  </cellXfs>
</styleSheet>"#;

struct SheetSpec {
    name: String,
    headers: Vec<String>,
    rows: Vec<Vec<Value>>,
}

fn build_sheet_xml(spec: &SheetSpec) -> String {
    let col_count = spec
        .headers
        .len()
        .max(spec.rows.iter().map(|r| r.len()).max().unwrap_or(0))
        .max(1);

    let mut widths = vec![12usize; col_count];
    for (c, h) in spec.headers.iter().enumerate() {
        widths[c] = widths[c].max(h.chars().count() + 4);
    }
    for row in &spec.rows {
        for (c, val) in row.iter().enumerate() {
            let s = match val {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            widths[c] = widths[c].max(s.chars().count().min(42) + 3);
        }
    }

    let mut cols_xml = String::from("<cols>");
    for (i, w) in widths.iter().enumerate() {
        let col_idx = i + 1;
        cols_xml.push_str(&format!(
            r#"<col min="{c}" max="{c}" width="{w}" customWidth="1"/>"#,
            c = col_idx,
            w = w
        ));
    }
    cols_xml.push_str("</cols>");

    let mut rows_xml = String::new();
    let mut row_num = 1usize;

    // Header row (style s="1" — Navy & Gold/Cream bold)
    if !spec.headers.is_empty() {
        rows_xml.push_str(&format!(r#"<row r="{}" ht="22" customHeight="1">"#, row_num));
        for (c, h) in spec.headers.iter().enumerate() {
            let cell_ref = format!("{}{}", col_letter(c), row_num);
            rows_xml.push_str(&format!(
                r#"<c r="{r}" s="1" t="inlineStr"><is><t>{t}</t></is></c>"#,
                r = cell_ref,
                t = xml_escape(h)
            ));
        }
        rows_xml.push_str("</row>");
        row_num += 1;
    }

    // Data & formula rows
    for row in &spec.rows {
        rows_xml.push_str(&format!(r#"<row r="{}">"#, row_num));
        for (c, v) in row.iter().enumerate() {
            let cell_ref = format!("{}{}", col_letter(c), row_num);
            match v {
                Value::Number(n) => {
                    rows_xml.push_str(&format!(
                        r#"<c r="{r}" s="2" t="n"><v>{v}</v></c>"#,
                        r = cell_ref,
                        v = n
                    ));
                }
                Value::Bool(b) => {
                    rows_xml.push_str(&format!(
                        r#"<c r="{r}" s="2" t="b"><v>{v}</v></c>"#,
                        r = cell_ref,
                        v = if *b { 1 } else { 0 }
                    ));
                }
                Value::String(s) => {
                    let trimmed = s.trim();
                    if let Some(formula) = trimmed.strip_prefix('=') {
                        rows_xml.push_str(&format!(
                            r#"<c r="{r}" s="3"><f>{f}</f></c>"#,
                            r = cell_ref,
                            f = xml_escape(formula)
                        ));
                    } else if let Ok(num) = trimmed.parse::<f64>() {
                        rows_xml.push_str(&format!(
                            r#"<c r="{r}" s="2" t="n"><v>{v}</v></c>"#,
                            r = cell_ref,
                            v = num
                        ));
                    } else {
                        rows_xml.push_str(&format!(
                            r#"<c r="{r}" s="2" t="inlineStr"><is><t>{t}</t></is></c>"#,
                            r = cell_ref,
                            t = xml_escape(s)
                        ));
                    }
                }
                other => {
                    rows_xml.push_str(&format!(
                        r#"<c r="{r}" s="2" t="inlineStr"><is><t>{t}</t></is></c>"#,
                        r = cell_ref,
                        t = xml_escape(&other.to_string())
                    ));
                }
            }
        }
        rows_xml.push_str("</row>");
        row_num += 1;
    }

    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  {cols}
  <sheetData>{rows}</sheetData>
</worksheet>"#,
        cols = cols_xml,
        rows = rows_xml
    )
}

pub fn make_spreadsheet(_ctx: &Ctx, args: &Value) -> Result<Value, String> {
    let file_path = args["file_path"].as_str().unwrap_or("").trim();
    if file_path.is_empty() {
        return Err("file_path is required (e.g. 'budget.xlsx').".into());
    }
    let mut out = PathBuf::from(file_path);
    if out.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase() != "xlsx" {
        out.set_extension("xlsx");
    }
    if let Some(parent) = out.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
    }

    let mut specs: Vec<SheetSpec> = vec![];
    if let Some(sheets_arr) = args.get("sheets").and_then(|v| v.as_array()) {
        for (idx, sh) in sheets_arr.iter().enumerate() {
            let name = sh["name"]
                .as_str()
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("Sheet{}", idx + 1));
            let headers = sh["headers"]
                .as_array()
                .map(|a| a.iter().map(|v| v.as_str().unwrap_or("").to_string()).collect())
                .unwrap_or_default();
            let rows = sh["rows"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .map(|r| r.as_array().cloned().unwrap_or_default())
                        .collect()
                })
                .unwrap_or_default();
            specs.push(SheetSpec { name, headers, rows });
        }
    } else {
        let name = args["sheet_name"].as_str().unwrap_or("Sheet1").to_string();
        let headers = args["headers"]
            .as_array()
            .map(|a| a.iter().map(|v| v.as_str().unwrap_or("").to_string()).collect())
            .unwrap_or_default();
        let rows = args["rows"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|r| r.as_array().cloned().unwrap_or_default())
                    .collect()
            })
            .unwrap_or_default();
        specs.push(SheetSpec { name, headers, rows });
    }

    if specs.is_empty() {
        return Err("Provide at least one sheet or headers/rows.".into());
    }

    let file = std::fs::File::create(&out).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipWriter::new(file);
    let opts = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);

    let mut overrides = String::new();
    let mut wb_sheets = String::new();
    let mut wb_rels = String::from(
        r#"<Relationship Id="rIdStyles" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>"#,
    );

    for (i, sp) in specs.iter().enumerate() {
        let n = i + 1;
        overrides.push_str(&format!(
            r#"<Override PartName="/xl/worksheets/sheet{n}.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>"#,
            n = n
        ));
        let clean_name: String = sp
            .name
            .chars()
            .filter(|c| !matches!(c, '\\' | '/' | '?' | '*' | '[' | ']' | ':'))
            .take(31)
            .collect();
        wb_sheets.push_str(&format!(
            r#"<sheet name="{name}" sheetId="{n}" r:id="rId{n}"/>"#,
            name = xml_escape(if clean_name.is_empty() { "Sheet" } else { &clean_name }),
            n = n
        ));
        wb_rels.push_str(&format!(
            r#"<Relationship Id="rId{n}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet{n}.xml"/>"#,
            n = n
        ));

        let sheet_xml = build_sheet_xml(sp);
        zip.start_file(format!("xl/worksheets/sheet{}.xml", n), opts)
            .map_err(|e| e.to_string())?;
        zip.write_all(sheet_xml.as_bytes()).map_err(|e| e.to_string())?;
    }

    let ct = CONTENT_TYPES_XML.replace("SHEET_OVERRIDES", &overrides);
    zip.start_file("[Content_Types].xml", opts).map_err(|e| e.to_string())?;
    zip.write_all(ct.as_bytes()).map_err(|e| e.to_string())?;

    zip.start_file("_rels/.rels", opts).map_err(|e| e.to_string())?;
    zip.write_all(ROOT_RELS_XML.as_bytes()).map_err(|e| e.to_string())?;

    let workbook_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <sheets>{}</sheets>
</workbook>"#,
        wb_sheets
    );
    zip.start_file("xl/workbook.xml", opts).map_err(|e| e.to_string())?;
    zip.write_all(workbook_xml.as_bytes()).map_err(|e| e.to_string())?;

    let wb_rels_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{}</Relationships>"#,
        wb_rels
    );
    zip.start_file("xl/_rels/workbook.xml.rels", opts).map_err(|e| e.to_string())?;
    zip.write_all(wb_rels_xml.as_bytes()).map_err(|e| e.to_string())?;

    zip.start_file("xl/styles.xml", opts).map_err(|e| e.to_string())?;
    zip.write_all(STYLES_XML.as_bytes()).map_err(|e| e.to_string())?;

    zip.finish().map_err(|e| e.to_string())?;

    let total_rows: usize = specs.iter().map(|s| s.rows.len()).sum();
    Ok(json!({
        "saved": out.display().to_string(),
        "sheets": specs.len(),
        "total_rows": total_rows,
    }))
}

pub fn schema() -> Value {
    json!({
        "type": "function",
        "function": {
            "name": "make_spreadsheet",
            "description": "Create an Excel (.xlsx) workbook with styled Alfred Navy/Gold headers, multiple worksheets, typed numbers, and live Excel formulas (such as '=SUM(B2:B10)' or '=AVERAGE(C2:C10)').",
            "parameters": {
                "type": "object",
                "properties": {
                    "file_path": {"type": "string", "description": "Output .xlsx path."},
                    "sheet_name": {"type": "string", "description": "Worksheet name (for single-sheet mode)."},
                    "headers": {"type": "array", "items": {"type": "string"}, "description": "Column header titles."},
                    "rows": {
                        "type": "array",
                        "items": {"type": "array", "items": {}},
                        "description": "2D array of cell values (numbers, strings, or '=FORMULA' strings)."
                    },
                    "sheets": {
                        "type": "array",
                        "description": "Optional multi-sheet array: [{\"name\": \"...\", \"headers\": [...], \"rows\": [[...]]}]",
                        "items": {"type": "object"}
                    }
                },
                "required": ["file_path"]
            }
        }
    })
}

pub fn brief(args: &Value) -> String {
    args["file_path"].as_str().unwrap_or("workbook.xlsx").to_string()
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
    fn test_col_letter_conversion() {
        assert_eq!(col_letter(0), "A");
        assert_eq!(col_letter(1), "B");
        assert_eq!(col_letter(25), "Z");
        assert_eq!(col_letter(26), "AA");
        assert_eq!(col_letter(27), "AB");
        assert_eq!(col_letter(51), "AZ");
        assert_eq!(col_letter(52), "BA");
    }

    #[test]
    fn test_excel_schema_and_brief() {
        let s = schema();
        assert_eq!(s["function"]["name"], "make_spreadsheet");
        let b = brief(&json!({"file_path": "finances/budget.xlsx"}));
        assert_eq!(b, "finances/budget.xlsx");
    }

    #[test]
    fn test_make_spreadsheet_validation() {
        let ctx = test_ctx();
        let res = make_spreadsheet(&ctx, &json!({"file_path": ""}));
        assert!(res.is_err());
        assert!(res.unwrap_err().contains("file_path is required"));
    }

    #[test]
    fn test_make_spreadsheet_single_sheet_with_formulas() {
        let ctx = test_ctx();
        let temp_dir = std::env::temp_dir().join(format!("alfred_excel_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&temp_dir);
        let out_path = temp_dir.join("test_sheet.xlsx");

        let args = json!({
            "file_path": out_path.to_str().unwrap(),
            "sheet_name": "Sales",
            "headers": ["Product", "Q1", "Q2", "Total"],
            "rows": [
                ["Widgets", 1500, 2300, "=SUM(B2:C2)"],
                ["Gadgets", 4200, 3100, "=SUM(B3:C3)"],
                ["Total", "=SUM(B2:B3)", "=SUM(C2:C3)", "=SUM(D2:D3)"]
            ]
        });

        let res = make_spreadsheet(&ctx, &args).expect("spreadsheet generation should succeed");
        assert_eq!(res["sheets"], 1);
        assert_eq!(res["total_rows"], 3);
        assert!(out_path.exists());
        assert!(std::fs::metadata(&out_path).unwrap().len() > 1000);

        // Verify OOXML zip structure
        let file = std::fs::File::open(&out_path).unwrap();
        let mut archive = zip::ZipArchive::new(file).unwrap();
        assert!(archive.by_name("[Content_Types].xml").is_ok());
        assert!(archive.by_name("_rels/.rels").is_ok());
        assert!(archive.by_name("xl/workbook.xml").is_ok());
        assert!(archive.by_name("xl/_rels/workbook.xml.rels").is_ok());
        assert!(archive.by_name("xl/styles.xml").is_ok());
        assert!(archive.by_name("xl/worksheets/sheet1.xml").is_ok());

        let _ = std::fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn test_make_spreadsheet_multi_sheet() {
        let ctx = test_ctx();
        let temp_dir = std::env::temp_dir().join(format!("alfred_excel_multi_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&temp_dir);
        let out_path = temp_dir.join("multi_sheet.xlsx");

        let args = json!({
            "file_path": out_path.to_str().unwrap(),
            "sheets": [
                {
                    "name": "Summary",
                    "headers": ["Metric", "Value"],
                    "rows": [["Revenue", 100000], ["Profit", 25000]]
                },
                {
                    "name": "Details",
                    "headers": ["Department", "Headcount"],
                    "rows": [["Engineering", 42], ["Marketing", 15]]
                }
            ]
        });

        let res = make_spreadsheet(&ctx, &args).expect("multi-sheet generation should succeed");
        assert_eq!(res["sheets"], 2);
        assert_eq!(res["total_rows"], 4);

        let file = std::fs::File::open(&out_path).unwrap();
        let mut archive = zip::ZipArchive::new(file).unwrap();
        assert!(archive.by_name("xl/worksheets/sheet1.xml").is_ok());
        assert!(archive.by_name("xl/worksheets/sheet2.xml").is_ok());

        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}

