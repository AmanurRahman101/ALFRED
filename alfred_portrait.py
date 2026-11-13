from PIL import Image, ImageDraw, ImageFont
import os

W, H = 1024, 1024
# Alfred navy/gold theme
navy = (16, 27, 48)
gold = (201, 162, 75)
cream = (245, 239, 226)

img = Image.new('RGB', (W, H), navy)
draw = ImageDraw.Draw(img)

# Gold border
draw.rectangle([30, 30, W-30, H-30], outline=gold, width=6)
draw.rectangle([50, 50, W-50, H-50], outline=gold, width=2)

# Try to load a nice font, fallback to default
try:
    # Windows fonts
    title_font = ImageFont.truetype("C:/Windows/Fonts/Cinzel-Regular.ttf", 140)
    sub_font = ImageFont.truetype("C:/Windows/Fonts/Cinzel-Regular.ttf", 48)
    body_font = ImageFont.truetype("C:/Windows/Fonts/Calibri.ttf", 36)
except:
    try:
        title_font = ImageFont.truetype("arial.ttf", 140)
        sub_font = ImageFont.truetype("arial.ttf", 48)
        body_font = ImageFont.truetype("arial.ttf", 36)
    except:
        title_font = ImageFont.load_default()
        sub_font = title_font
        body_font = title_font

def center_text(y, text, font, fill):
    bbox = draw.textbbox((0,0), text, font=font)
    tw = bbox[2]-bbox[0]
    draw.text(((W-tw)//2, y), text, font=font, fill=fill)

# Bow tie emblem - simple geometric
cx, cy = W//2, 380
# left triangle
draw.polygon([(cx-110, cy-70), (cx-110, cy+70), (cx-15, cy)], fill=gold)
# right triangle
draw.polygon([(cx+110, cy-70), (cx+110, cy+70), (cx+15, cy)], fill=gold)
# center knot
draw.rounded_rectangle([cx-35, cy-35, cx+35, cy+35], radius=12, fill=cream, outline=gold, width=3)

center_text(560, "ALFRED", title_font, cream)
center_text(710, "AT YOUR SERVICE", sub_font, gold)
center_text(790, "Loyal  •  Precise  •  Unflappable", body_font, cream)

out = os.path.join(os.path.expanduser("~"), "Downloads", "ALFRED-Portrait.png")
# also save in project
img.save(out)
print(out)
