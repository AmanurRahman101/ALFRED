"""make_presentation — generate .pptx decks (python-pptx, lazy import)."""
from __future__ import annotations

import json
from pathlib import Path

SLIDE_W = 13.333  # inches (16:9)
SLIDE_H = 7.5

ACCENT = (47, 84, 150)      # deep blue
TEXT_DARK = (38, 38, 38)
BG_LIGHT = (248, 249, 250)


def make_presentation(file_path: str, title: str, slides: list, subtitle: str = "") -> dict:
    try:
        from pptx import Presentation
        from pptx.dml.color import RGBColor
        from pptx.util import Inches, Pt
    except ImportError:
        return {
            "error": "python-pptx is not installed. Ask the user to run: pip install python-pptx",
        }

    if not title:
        return {"error": "A deck title is required."}
    if not slides:
        return {"error": "Provide at least one slide: [{\"title\": ..., \"bullets\": [...]}]."}
    if isinstance(slides, str):
        try:
            slides = json.loads(slides)
        except Exception:
            return {"error": "slides must be a list of {title, bullets} objects."}

    out = Path(file_path).expanduser()
    if out.suffix.lower() != ".pptx":
        out = out.with_suffix(".pptx")
    out.parent.mkdir(parents=True, exist_ok=True)

    prs = Presentation()
    prs.slide_width = Inches(SLIDE_W)
    prs.slide_height = Inches(SLIDE_H)

    # --- title slide -------------------------------------------------------
    slide = prs.slides.add_slide(prs.slide_layouts[6])  # blank
    bg = slide.background
    bg.fill.solid()
    bg.fill.fore_color.rgb = RGBColor(*ACCENT)

    def textbox(sld, left, top, width, height, text, size, color, bold=False):
        box = sld.shapes.add_textbox(Inches(left), Inches(top), Inches(width), Inches(height))
        tf = box.text_frame
        tf.word_wrap = True
        para = tf.paragraphs[0]
        run = para.add_run()
        run.text = text
        run.font.size = Pt(size)
        run.font.bold = bold
        run.font.color.rgb = RGBColor(*color)
        return box

    textbox(slide, 0.8, 2.6, SLIDE_W - 1.6, 1.6, title, 44, (255, 255, 255), bold=True)
    if subtitle:
        textbox(slide, 0.8, 4.3, SLIDE_W - 1.6, 1.0, subtitle, 20, (214, 220, 229))
    textbox(slide, 0.8, 6.7, 6.0, 0.5, "Prepared by ALFRED", 12, (160, 175, 195))

    # --- content slides ----------------------------------------------------
    for idx, spec in enumerate(slides, start=1):
        if isinstance(spec, str):
            spec = {"title": spec, "bullets": []}
        s = prs.slides.add_slide(prs.slide_layouts[6])
        bg = s.background
        bg.fill.solid()
        bg.fill.fore_color.rgb = RGBColor(*BG_LIGHT)

        textbox(s, 0.7, 0.45, SLIDE_W - 1.4, 1.0, str(spec.get("title", f"Slide {idx}")), 30, ACCENT, bold=True)
        # accent underline
        bar = s.shapes.add_textbox(Inches(0.75), Inches(1.28), Inches(2.2), Inches(0.06))
        bar.text_frame.paragraphs[0].add_run()

        bullets = spec.get("bullets") or []
        body = s.shapes.add_textbox(Inches(0.9), Inches(1.7), SLIDE_W - 1.8, SLIDE_H - 2.4)
        tf = body.text_frame
        tf.word_wrap = True
        for b_idx, bullet in enumerate(bullets):
            para = tf.paragraphs[0] if b_idx == 0 else tf.add_paragraph()
            para.text = f"• {bullet}"
            para.font.size = Pt(20)
            para.font.color.rgb = RGBColor(*TEXT_DARK)
            para.space_after = Pt(12)

        notes = spec.get("notes")
        if notes:
            s.notes_slide.notes_text_frame.text = str(notes)

    prs.save(str(out))
    return {"saved": str(out), "slides": len(slides) + 1, "title": title}


SCHEMA = {
    "type": "function",
    "function": {
        "name": "make_presentation",
        "description": (
            "Create a PowerPoint (.pptx) deck from a title and a list of slides. "
            "Each slide is {\"title\": str, \"bullets\": [str, ...], \"notes\": str (optional)}."
        ),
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
                            "bullets": {"type": "array", "items": {"type": "string"}},
                            "notes": {"type": "string"},
                        },
                        "required": ["title"],
                    },
                },
            },
            "required": ["file_path", "title", "slides"],
        },
    },
}
