//! make_presentation — pure-Rust .pptx generation (OOXML hand-assembled, zipped).
//! 16:9 decks, navy/gold Alfred theme, bullet content slides.

use serde_json::json;
use std::io::Write;

use super::Ctx;

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
      .replace('<', "&lt;")
      .replace('>', "&gt;")
      .replace('"', "&quot;")
      .replace('\'', "&apos;")
}

const EMU_PER_IN: i64 = 914_400;

fn textbox(id: u32, x_in: f64, y_in: f64, w_in: f64, h_in: f64, paras: &[String]) -> String {
    let x = (x_in * EMU_PER_IN as f64) as i64;
    let y = (y_in * EMU_PER_IN as f64) as i64;
    let cx = (w_in * EMU_PER_IN as f64) as i64;
    let cy = (h_in * EMU_PER_IN as f64) as i64;
    let body = paras.join("");
    format!(
        r#"<p:sp><p:nvSpPr><p:cNvPr id="{id}" name="TextBox {id}"/><p:cNvSpPr txBox="1"/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm><a:off x="{x}" y="{y}"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr><p:txBody><a:bodyPr wrap="square" lIns="0" tIns="0" rIns="0" bIns="0"/><a:lstStyle/>{body}</p:txBody></p:sp>"#,
        id = id, x = x, y = y, cx = cx, cy = cy, body = body
    )
}

fn para(text: &str, size_pt: i64, bold: bool, color: &str, bullet: bool, space_after_pt: i64) -> String {
    let sz = format!("sz=\"{}\"", size_pt * 100);
    let b = if bold { " b=\"1\"" } else { "" };
    let bullet_xml = if bullet {
        format!("<a:pPr marL=\"228600\" indent=\"-228600\"><a:buFont typeface=\"Arial\" pitchFamily=\"34\" charset=\"0\"/><a:buChar char=\"•\"/><a:spcAft><a:spcPts val=\"{}\"/></a:spcAft></a:pPr>", space_after_pt * 100)
    } else if space_after_pt > 0 {
        format!("<a:pPr><a:spcAft><a:spcPts val=\"{}\"/></a:spcAft></a:pPr>", space_after_pt * 100)
    } else {
        String::new()
    };
    format!(
        r#"<a:p>{pPr}<a:r><a:rPr lang="en-US" {sz}{b} dirty="0"><a:solidFill><a:srgbClr val="{color}"/></a:solidFill></a:rPr><a:t>{text}</a:t></a:r></a:p>"#,
        pPr = bullet_xml, sz = sz, b = b, color = color, text = xml_escape(text)
    )
}

const SP_TREE_OPEN: &str = r#"<p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/><a:chOff x="0" y="0"/><a:chExt cx="0" cy="0"/></a:xfrm></p:grpSpPr>"#;

fn slide_xml(bg_hex: &str, shapes: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:sld xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"><p:cSld><p:bg><p:bgPr><a:solidFill><a:srgbClr val="{bg}"/></a:solidFill><a:effectLst/></p:bgPr></p:bg><p:spTree>{open}{shapes}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>"#,
        bg = bg_hex, open = SP_TREE_OPEN, shapes = shapes
    )
}

const MASTER_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:sldMaster xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"><p:cSld><p:bg><p:bgRef idx="1001"><a:schemeClr val="bg1"/></p:bgRef></p:bg><p:spTree>OPEN</p:spTree></p:cSld><p:clrMap bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink"/><p:sldLayoutIdLst><p:sldLayoutId id="2147483649" r:id="rId1"/></p:sldLayoutIdLst></p:sldMaster>"#;

const LAYOUT_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:sldLayout xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" type="blank" preserve="1"><p:cSld name="Blank"><p:spTree>OPEN</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>"#;

const THEME_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<a:theme xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" name="Alfred"><a:themeElements><a:clrScheme name="Alfred"><a:dk1><a:sysClr val="windowText" lastClr="000000"/></a:dk1><a:lt1><a:sysClr val="window" lastClr="FFFFFF"/></a:lt1><a:dk2><a:srgbClr val="1B2A4A"/></a:dk2><a:lt2><a:srgbClr val="F8F9FA"/></a:lt2><a:accent1><a:srgbClr val="2F5496"/></a:accent1><a:accent2><a:srgbClr val="C9A227"/></a:accent2><a:accent3><a:srgbClr val="8A93A6"/></a:accent3><a:accent4><a:srgbClr val="44546A"/></a:accent4><a:accent5><a:srgbClr val="5B9BD5"/></a:accent5><a:accent6><a:srgbClr val="70AD47"/></a:accent6><a:hlink><a:srgbClr val="0563C1"/></a:hlink><a:folHlink><a:srgbClr val="954F72"/></a:folHlink></a:clrScheme><a:fontScheme name="Alfred"><a:majorFont><a:latin typeface="Calibri Light"/><a:ea typeface=""/><a:cs typeface=""/></a:majorFont><a:minorFont><a:latin typeface="Calibri"/><a:ea typeface=""/><a:cs typeface=""/></a:minorFont></a:fontScheme><a:fmtScheme name="Alfred"><a:fillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:fillStyleLst><a:lnStyleLst><a:ln w="6350"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:prstDash val="solid"/></a:ln><a:ln w="12700"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:prstDash val="solid"/></a:ln><a:ln w="19050"><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:prstDash val="solid"/></a:ln></a:lnStyleLst><a:effectStyleLst><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle></a:effectStyleLst><a:bgFillStyleLst><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill><a:solidFill><a:schemeClr val="phClr"/></a:solidFill></a:bgFillStyleLst></a:fmtScheme></a:themeElements><a:objectDefaults/><a:extraClrSchemeLst/></a:theme>"#;

fn rels(entries: &[(&str, &str, &str)]) -> String {
    // entries: (rid, type-suffix, target)
    let items: Vec<String> = entries
        .iter()
        .map(|(rid, rtype, target)| {
            format!(
                r#"<Relationship Id="{rid}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/{rtype}" Target="{target}"/>"#,
                rid = rid, rtype = rtype, target = target
            )
        })
        .collect();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{}</Relationships>"#,
        items.join("")
    )
}

pub fn make_presentation(ctx: &Ctx, args: &serde_json::Value) -> Result<serde_json::Value, String> {
    let title = args["title"].as_str().unwrap_or("").trim().to_string();
    if title.is_empty() {
        return Err("A deck title is required.".into());
    }
    let subtitle = args["subtitle"].as_str().unwrap_or("").to_string();
    let slides_arg = &args["slides"];
    if !slides_arg.is_array() || slides_arg.as_array().unwrap().is_empty() {
        return Err("Provide at least one slide: [{\"title\": ..., \"bullets\": [...]}].".into());
    }
    let slides_spec = slides_arg.as_array().unwrap();

    let file_path = args["file_path"].as_str().unwrap_or("");
    if file_path.is_empty() {
        return Err("file_path is required.".into());
    }
    let mut out = std::path::PathBuf::from(file_path);
    if out.extension().map(|e| e.to_string_lossy().to_lowercase() != "pptx").unwrap_or(true) {
        out.set_extension("pptx");
    }
    if let Some(parent) = out.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }

    let n = slides_spec.len();
    // ---------- build slides ----------
    let mut slide_parts: Vec<String> = vec![];

    // title slide
    let mut title_shapes = String::new();
    title_shapes.push_str(&textbox(2, 0.8, 2.6, 11.67, 1.6, &[para(&title, 44, true, "FFFFFF", false, 0)]));
    if !subtitle.is_empty() {
        title_shapes.push_str(&textbox(3, 0.8, 4.3, 11.67, 1.0, &[para(&subtitle, 20, false, "D6DCE5", false, 0)]));
    }
    title_shapes.push_str(&textbox(4, 0.8, 6.7, 6.0, 0.5, &[para("Prepared by ALFRED  >o<", 12, false, "A0AFC3", false, 0)]));
    slide_parts.push(slide_xml("1B2A4A", &title_shapes));

    // content slides
    for (idx, spec) in slides_spec.iter().enumerate() {
        let s_title = spec["title"].as_str().unwrap_or(&format!("Slide {}", idx + 1)).to_string();
        let mut shapes = String::new();
        shapes.push_str(&textbox(2, 0.7, 0.45, 11.93, 1.0, &[para(&s_title, 30, true, "2F5496", false, 0)]));
        let mut body_paras: Vec<String> = vec![];
        if let Some(bullets) = spec["bullets"].as_array() {
            for b in bullets {
                let text = b.as_str().unwrap_or("").to_string();
                if !text.is_empty() {
                    body_paras.push(para(&text, 20, false, "262626", true, 12));
                }
            }
        }
        if body_paras.is_empty() {
            body_paras.push(para(" ", 20, false, "262626", false, 0));
        }
        shapes.push_str(&textbox(3, 0.9, 1.7, 11.53, 5.1, &body_paras));
        slide_parts.push(slide_xml("F8F9FA", &shapes));
    }

    // ---------- package ----------
    let file = std::fs::File::create(&out).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();

    let mut content_types = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/>"#,
    );
    content_types.push_str(r#"<Override PartName="/ppt/presentation.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"/>"#);
    for i in 1..=n + 1 {
        content_types.push_str(&format!(
            r#"<Override PartName="/ppt/slides/slide{}.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slide+xml"/>"#,
            i
        ));
    }
    content_types.push_str(r#"<Override PartName="/ppt/slideMasters/slideMaster1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slideMaster+xml"/>"#);
    content_types.push_str(r#"<Override PartName="/ppt/slideLayouts/slideLayout1.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.slideLayout+xml"/>"#);
    content_types.push_str(r#"<Override PartName="/ppt/theme/theme1.xml" ContentType="application/vnd.openxmlformats-officedocument.theme+xml"/>"#);
    content_types.push_str("</Types>");

    let mut sld_ids = String::new();
    let pres_rels = vec![("rId1", "slideMaster", "slideMasters/slideMaster1.xml")];
    let mut slide_rels = Vec::new();
    for i in 1..=n + 1 {
        let rid = format!("rId{}", i + 1);
        let id = 255 + i as u32;
        sld_ids.push_str(&format!(r#"<p:sldId id="{}" r:id="{}"/>"#, id, rid));
        slide_rels.push((rid.clone(), "slide", format!("slides/slide{}.xml", i)));
    }
    let pres_rel_entries: Vec<(&str, &str, &str)> = pres_rels
        .iter()
        .map(|(a, b, c)| (*a, *b, *c))
        .chain(slide_rels.iter().map(|(a, b, c)| (a.as_str(), *b, c.as_str())))
        .collect();

    let mut add = |name: &str, content: &str| -> Result<(), String> {
        zip.start_file(name, options).map_err(|e| e.to_string())?;
        zip.write_all(content.as_bytes()).map_err(|e| e.to_string())
    };

    add("[Content_Types].xml", &content_types)?;
    add("_rels/.rels", &rels(&[("rId1", "officeDocument", "ppt/presentation.xml")]))?;
    add("ppt/presentation.xml", &format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:presentation xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" saveSubsetFonts="1"><p:sldMasterIdLst><p:sldMasterId id="2147483648" r:id="rId1"/></p:sldMasterIdLst><p:sldIdLst>{}</p:sldIdLst><p:sldSz cx="12192000" cy="6858000"/><p:notesSz cx="6858000" cy="9144000"/><p:defaultTextStyle/></p:presentation>"#,
        sld_ids
    ))?;
    add("ppt/_rels/presentation.xml.rels", &rels(&pres_rel_entries))?;
    add("ppt/theme/theme1.xml", THEME_XML)?;
    add("ppt/slideMasters/slideMaster1.xml", &MASTER_XML.replace("OPEN", SP_TREE_OPEN))?;
    add("ppt/slideMasters/_rels/slideMaster1.xml.rels", &rels(&[
        ("rId1", "slideLayout", "../slideLayouts/slideLayout1.xml"),
        ("rId2", "theme", "../theme/theme1.xml"),
    ]))?;
    add("ppt/slideLayouts/slideLayout1.xml", &LAYOUT_XML.replace("OPEN", SP_TREE_OPEN))?;
    add("ppt/slideLayouts/_rels/slideLayout1.xml.rels", &rels(&[
        ("rId1", "slideMaster", "../slideMasters/slideMaster1.xml"),
    ]))?;
    for (i, sld) in slide_parts.iter().enumerate() {
        add(&format!("ppt/slides/slide{}.xml", i + 1), sld)?;
        add(
            &format!("ppt/slides/_rels/slide{}.xml.rels", i + 1),
            &rels(&[("rId1", "slideLayout", "../slideLayouts/slideLayout1.xml")]),
        )?;
    }

    zip.finish().map_err(|e| e.to_string())?;

    Ok(json!({
        "saved": out.display().to_string(),
        "slides": n + 1,
        "title": title,
        "theme": format!("alfred ({} by {})", "navy", ctx.cfg.provider)
    }))
}

pub fn schema() -> serde_json::Value {
    json!({
        "type": "function",
        "function": {
            "name": "make_presentation",
            "description": "Create a PowerPoint (.pptx) deck from a title and a list of slides. Each slide is {\"title\": str, \"bullets\": [str, ...]}. 16:9, Alfred navy/gold theme.",
            "parameters": {
                "type": "object",
                "properties": {
                    "file_path": {"type": "string", "description": "Where to save the .pptx file."},
                    "title": {"type": "string"},
                    "subtitle": {"type": "string"},
                    "slides": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "title": {"type": "string"},
                                "bullets": {"type": "array", "items": {"type": "string"}}
                            },
                            "required": ["title"]
                        }
                    }
                },
                "required": ["file_path", "title", "slides"]
            }
        }
    })
}

pub fn brief(args: &serde_json::Value) -> String {
    args["title"].as_str().unwrap_or("").to_string()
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
    fn test_deck_schema_and_brief() {
        let s = schema();
        assert_eq!(s["function"]["name"], "make_presentation");
        assert!(s["function"]["parameters"]["required"].as_array().unwrap().contains(&json!("title")));
        let b = brief(&json!({"title": "Q4 Financial Review"}));
        assert_eq!(b, "Q4 Financial Review");
    }

    #[test]
    fn test_make_presentation_validation() {
        let ctx = test_ctx();

        // Empty title
        let res = make_presentation(&ctx, &json!({
            "title": "",
            "file_path": "deck.pptx",
            "slides": [{"title": "Slide 1"}]
        }));
        assert!(res.is_err());
        assert!(res.unwrap_err().contains("title is required"));

        // Missing slides
        let res2 = make_presentation(&ctx, &json!({
            "title": "My Title",
            "file_path": "deck.pptx",
            "slides": []
        }));
        assert!(res2.is_err());
        assert!(res2.unwrap_err().contains("at least one slide"));

        // Missing file_path
        let res3 = make_presentation(&ctx, &json!({
            "title": "My Title",
            "file_path": "",
            "slides": [{"title": "Slide 1"}]
        }));
        assert!(res3.is_err());
        assert!(res3.unwrap_err().contains("file_path is required"));
    }

    #[test]
    fn test_make_presentation_ooxml_zip_generation() {
        let ctx = test_ctx();
        let temp_dir = std::env::temp_dir().join(format!("alfred_deck_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&temp_dir);
        let out_path = temp_dir.join("test_deck.pptx");

        let args = json!({
            "title": "ALFRED Automation",
            "subtitle": "Rust Engine Architecture",
            "file_path": out_path.to_str().unwrap(),
            "slides": [
                {
                    "title": "Executive Summary",
                    "bullets": ["High performance Rust binary", "Sub-millisecond desktop control", "Zero external dependencies"]
                },
                {
                    "title": "Tool Registry",
                    "bullets": ["42 native tools", "Full typed parameters"]
                }
            ]
        });

        let res = make_presentation(&ctx, &args).expect("presentation generation should succeed");
        assert_eq!(res["slides"], 3); // 1 title slide + 2 content slides
        assert_eq!(res["title"], "ALFRED Automation");
        assert!(out_path.exists());
        assert!(std::fs::metadata(&out_path).unwrap().len() > 1000);

        // Verify OOXML zip structure
        let file = std::fs::File::open(&out_path).unwrap();
        let mut archive = zip::ZipArchive::new(file).unwrap();
        assert!(archive.by_name("[Content_Types].xml").is_ok());
        assert!(archive.by_name("_rels/.rels").is_ok());
        assert!(archive.by_name("ppt/presentation.xml").is_ok());
        assert!(archive.by_name("ppt/slides/slide1.xml").is_ok());
        assert!(archive.by_name("ppt/slides/slide2.xml").is_ok());
        assert!(archive.by_name("ppt/slides/slide3.xml").is_ok());
        assert!(archive.by_name("ppt/theme/theme1.xml").is_ok());

        let _ = std::fs::remove_dir_all(&temp_dir);
    }
}



