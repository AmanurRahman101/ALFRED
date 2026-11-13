from PIL import Image, ImageDraw, ImageFont
import os

W, H = 1024, 1024
navy = (16, 27, 48)
dark = (8, 12, 24)
gold = (201, 162, 75)
cream = (245, 239, 226)
black = (5, 7, 14)

img = Image.new('RGB', (W, H), dark)
draw = ImageDraw.Draw(img)

# vertical gradient dark -> navy
for y in range(H):
    t = y / H
    r = int(dark[0]*(1-t) + navy[0]*t)
    g = int(dark[1]*(1-t) + navy[1]*t)
    b = int(dark[2]*(1-t) + navy[2]*t)
    draw.line([(0, y), (W, y)], fill=(r, g, b))

# Full moon - Gotham moon
moon_cx, moon_cy, moon_r = 760, 220, 130
draw.ellipse([moon_cx-moon_r, moon_cy-moon_r, moon_cx+moon_r, moon_cy+moon_r], fill=cream)
draw.ellipse([moon_cx-moon_r+12, moon_cy-moon_r+12, moon_cx+moon_r-12, moon_cy+moon_r-12], outline=(220, 210, 180), width=2)
# craters
draw.ellipse([moon_cx-60, moon_cy-30, moon_cx-20, moon_cy+10], fill=(225, 215, 190))
draw.ellipse([moon_cx+10, moon_cy+30, moon_cx+50, moon_cy+70], fill=(225, 215, 190))
draw.ellipse([moon_cx-10, moon_cy-70, moon_cx+30, moon_cy-30], fill=(228, 218, 192))

# Bat-Signal beam from bottom-left
draw.polygon([(120, 1024), (300, 1024), (700, 280), (560, 220)], fill=(201, 162, 75, 40))
# use semi-transparent effect via lighter navy-gold mix
for i in range(4):
    pass

# Gotham skyline silhouette
buildings = [
    (0, 720, 110, 1024), (90, 680, 190, 1024), (180, 740, 280, 1024),
    (270, 650, 370, 1024), (360, 710, 450, 1024), (440, 620, 540, 1024),
    (530, 700, 630, 1024), (620, 660, 720, 1024), (710, 730, 810, 1024),
    (800, 670, 900, 1024), (890, 720, 1024, 1024),
]
for x0, y0, x1, y1 in buildings:
    draw.rectangle([x0, y0, x1, y1], fill=black)
    # antenna
    if (x1-x0) > 80:
        mx = (x0+x1)//2
        draw.line([(mx, y0), (mx, y0-50)], fill=black, width=4)
        draw.ellipse([mx-5, y0-65, mx+5, y0-55], fill=(255, 80, 80))
# lit windows - small gold dots
import random
random.seed(7)
for x0, y0, x1, y1 in buildings:
    for wx in range(x0+12, x1-12, 24):
        for wy in range(y0+20, 1000, 36):
            if random.random() < 0.35:
                draw.rectangle([wx, wy, wx+10, wy+14], fill=gold)

# Bat emblem - gold oval + black bat
ecx, ecy = W//2, 400
ew, eh = 380, 190
draw.ellipse([ecx-ew//2-8, ecy-eh//2-8, ecx+ew//2+8, ecy+eh//2+8], fill=cream)
draw.ellipse([ecx-ew//2, ecy-eh//2, ecx+ew//2, ecy+eh//2], fill=gold)

def draw_bat(cx, cy, w, fill):
    pts = [
        (cx-w/2, cy-10),
        (cx-w*0.35, cy-25),
        (cx-w*0.25, cy-5),
        (cx-w*0.15, cy-25),
        (cx-w*0.05, cy-5),
        (cx-10, cy-20),
        (cx-8, cy-38),
        (cx, cy-26),
        (cx+8, cy-38),
        (cx+10, cy-20),
        (cx+w*0.05, cy-5),
        (cx+w*0.15, cy-25),
        (cx+w*0.25, cy-5),
        (cx+w*0.35, cy-25),
        (cx+w/2, cy-10),
        (cx+w*0.30, cy+20),
        (cx+w*0.15, cy+10),
        (cx, cy+28),
        (cx-w*0.15, cy+10),
        (cx-w*0.30, cy+20),
    ]
    draw.polygon(pts, fill=fill)

draw_bat(ecx, ecy, 320, black)

# tiny bow tie under emblem - butler touch
bx, by = ecx, ecy+135
draw.polygon([(bx-42, by-22), (bx-42, by+22), (bx-6, by)], fill=gold)
draw.polygon([(bx+42, by-22), (bx+42, by+22), (bx+6, by)], fill=gold)
draw.rounded_rectangle([bx-13, by-13, bx+13, by+13], radius=5, fill=black, outline=cream, width=2)

# Gold border - Gotham frame
draw.rectangle([30, 30, W-30, H-30], outline=gold, width=6)
draw.rectangle([50, 50, W-50, H-50], outline=gold, width=2)

try:
    title_font = ImageFont.truetype("C:/Windows/Fonts/Cinzel-Regular.ttf", 130)
    sub_font = ImageFont.truetype("C:/Windows/Fonts/Cinzel-Regular.ttf", 44)
    body_font = ImageFont.truetype("C:/Windows/Fonts/Calibri.ttf", 34)
except:
    try:
        title_font = ImageFont.truetype("arial.ttf", 130)
        sub_font = ImageFont.truetype("arial.ttf", 44)
        body_font = ImageFont.truetype("arial.ttf", 34)
    except:
        title_font = ImageFont.load_default()
        sub_font = title_font
        body_font = title_font

def center_text(y, text, font, fill):
    bbox = draw.textbbox((0,0), text, font=font)
    tw = bbox[2]-bbox[0]
    draw.text(((W-tw)//2, y), text, font=font, fill=fill)

center_text(600, "ALFRED", title_font, cream)
center_text(725, "THE BUTLER OF GOTHAM", sub_font, gold)
center_text(790, "Loyal  •  Precise  •  Unflappable", body_font, cream)

out = os.path.join(os.path.expanduser("~"), "Downloads", "ALFRED-Portrait.png")
img.save(out)
print(out)
