"""Verify a Rust-generated .pptx is structurally valid by loading it with python-pptx."""
import sys
from pptx import Presentation
from pptx.util import Emu

path = sys.argv[1] if len(sys.argv) > 1 else r"%TEMP%\alfred-selftest\decks\alfred-demo.pptx"
prs = Presentation(path)
print(f"opened: {path}")
print(f"slide size: {prs.slide_width} x {prs.slide_height} EMU "
      f"({Emu(prs.slide_width).inches:.2f} x {Emu(prs.slide_height).inches:.2f} in)")
print(f"slides: {len(prs.slides)}")
for i, slide in enumerate(prs.slides, 1):
    texts = []
    for shape in slide.shapes:
        if shape.has_text_frame:
            t = shape.text_frame.text.strip().replace("\n", " | ")
            if t:
                texts.append(t[:80])
    print(f"  slide {i}: {' ;; '.join(texts) if texts else '(empty)'}")
print("VALID — python-pptx parsed every part and relationship.")
