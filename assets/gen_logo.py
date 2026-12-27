import math
from pathlib import Path
from PIL import Image, ImageDraw, ImageFilter

SIZE = 1024
OUT_DIR = Path(__file__).resolve().parent

def lerp_color(c1, c2, t):
    t = max(0.0, min(1.0, t))
    return tuple(int(c1[i] + (c2[i] - c1[i]) * t) for i in range(len(c1)))

def multi_grad(t, stops):
    for i in range(len(stops) - 1):
        p0, c0 = stops[i]
        p1, c1 = stops[i + 1]
        if t <= p1:
            return lerp_color(c0, c1, (t - p0) / max(1e-6, p1 - p0))
    return stops[-1][1]

def squircle_mask(size, radius_ratio=0.22):
    mask = Image.new("L", (size, size), 0)
    d = ImageDraw.Draw(mask)
    pad = int(size * 0.04)
    r = int(size * radius_ratio)
    d.rounded_rectangle([pad, pad, size - pad, size - pad], radius=r, fill=255)
    return mask

def make_gradient_bg(size):
    img = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    px = img.load()
    cx, cy = size * 0.5, size * 0.38
    for y in range(size):
        ty = y / (size - 1)
        for x in range(size):
            tx = x / (size - 1)
            # Base obsidian-navy gradient
            base = lerp_color((10, 14, 24), (16, 20, 36), ty * 0.7 + tx * 0.3)
            # Soft cyan top-left radial glow
            d1 = math.hypot((x - size * 0.25) / (size * 0.55), (y - size * 0.22) / (size * 0.55))
            g1 = max(0.0, 1.0 - d1) ** 2.2
            # Soft violet bottom-right radial glow
            d2 = math.hypot((x - size * 0.78) / (size * 0.60), (y - size * 0.80) / (size * 0.60))
            g2 = max(0.0, 1.0 - d2) ** 2.0
            r = int(min(255, base[0] + g1 * 12 + g2 * 56))
            g = int(min(255, base[1] + g1 * 62 + g2 * 22))
            b = int(min(255, base[2] + g1 * 90 + g2 * 105))
            px[x, y] = (r, g, b, 255)
    # Apply subtle inner radial vignette
    return img

def draw_glyph(size):
    layer = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    d = ImageDraw.Draw(layer)

    def draw_capsule(x0, y0, x1, y1, w, fill):
        r = w / 2.0
        dx, dy = x1 - x0, y1 - y0
        length = math.hypot(dx, dy)
        if length < 1e-3:
            d.ellipse([x0 - r, y0 - r, x0 + r, y0 + r], fill=fill)
            return
        nx, ny = -dy / length * r, dx / length * r
        poly = [(x0 + nx, y0 + ny), (x1 + nx, y1 + ny), (x1 - nx, y1 - ny), (x0 - nx, y0 - ny)]
        d.polygon(poly, fill=fill)
        d.ellipse([x0 - r, y0 - r, x0 + r, y0 + r], fill=fill)
        d.ellipse([x1 - r, y1 - r, x1 + r, y1 + r], fill=fill)

    s = size
    # Left H pillar (slightly lower, acoustic wave rhythm)
    draw_capsule(s * 0.30, s * 0.32, s * 0.30, s * 0.72, s * 0.088, (255, 255, 255, 255))
    # Right H pillar (rises higher -> "Up")
    draw_capsule(s * 0.70, s * 0.25, s * 0.70, s * 0.72, s * 0.088, (255, 255, 255, 255))
    # Ascending chevron crossbar (forms both H bridge and sharp UP arrow)
    draw_capsule(s * 0.30, s * 0.56, s * 0.50, s * 0.36, s * 0.084, (255, 255, 255, 255))
    draw_capsule(s * 0.50, s * 0.36, s * 0.70, s * 0.56, s * 0.084, (255, 255, 255, 255))
    # Center rising harmonic spine / spark inside the chevron
    draw_capsule(s * 0.50, s * 0.57, s * 0.50, s * 0.75, s * 0.068, (255, 255, 255, 255))
    # Tiny upward floating dot above apex (signal peak)
    dr = s * 0.040
    cx, cy = s * 0.50, s * 0.215
    d.ellipse([cx - dr, cy - dr, cx + dr, cy + dr], fill=(255, 255, 255, 255))
    # Flanking mini acoustic harmonic bars
    draw_capsule(s * 0.175, s * 0.45, s * 0.175, s * 0.61, s * 0.050, (255, 255, 255, 235))
    draw_capsule(s * 0.825, s * 0.39, s * 0.825, s * 0.61, s * 0.050, (255, 255, 255, 235))

    # Colorize with diagonal electric sonic gradient (Mint/Cyan -> Sky -> Violet -> Magenta tip)
    stops = [
        (0.00, (0, 245, 212)),
        (0.32, (0, 212, 255)),
        (0.68, (124, 92, 255)),
        (1.00, (217, 70, 239)),
    ]
    grad = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    gp = grad.load()
    lp = layer.load()
    for y in range(size):
        ty = y / (size - 1)
        for x in range(size):
            a = lp[x, y][3]
            if a > 0:
                tx = x / (size - 1)
                t = max(0.0, min(1.0, (tx * 0.68 + (1.0 - ty) * 0.12 + ty * 0.20) * 1.18 - 0.08))
                rgb = multi_grad(t, stops)
                # Smooth radial highlight at the rising apex & peak dot
                dist_apex = math.hypot((tx - 0.50) / 0.14, (ty - 0.26) / 0.18)
                if dist_apex < 1.0:
                    rgb = lerp_color(rgb, (225, 255, 252), 0.34 * ((1.0 - dist_apex) ** 2.0))
                gp[x, y] = (rgb[0], rgb[1], rgb[2], a)
    return grad

def draw_rim(size):
    rim = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    d = ImageDraw.Draw(rim)
    pad = int(size * 0.04) + 3
    r = int(size * 0.22) - 2
    d.rounded_rectangle([pad, pad, size - pad, size - pad], radius=r, outline=(255, 255, 255, 255), width=6)
    stops = [(0.0, (0, 240, 255, 190)), (0.5, (120, 140, 255, 75)), (1.0, (192, 80, 255, 175))]
    rp = rim.load()
    for y in range(size):
        for x in range(size):
            if rp[x, y][3] > 0:
                t = (x / size) * 0.45 + (y / size) * 0.55
                c = multi_grad(t, stops)
                rp[x, y] = c
    return rim

def main():
    bg = make_gradient_bg(SIZE)
    mask = squircle_mask(SIZE)
    badge = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    badge.paste(bg, (0, 0), mask)

    # Subtle glass sheen arc on upper portion
    sheen = Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0))
    sd = ImageDraw.Draw(sheen)
    sd.ellipse([-SIZE * 0.15, -SIZE * 0.55, SIZE * 1.15, SIZE * 0.42], fill=(255, 255, 255, 16))
    badge.alpha_composite(Image.composite(sheen, Image.new("RGBA", (SIZE, SIZE), (0, 0, 0, 0)), mask))

    # Crisp rim
    badge.alpha_composite(draw_rim(SIZE))

    # Glyph + layered neon bloom
    glyph = draw_glyph(SIZE)
    glow_wide = glyph.filter(ImageFilter.GaussianBlur(radius=42))
    glow_tight = glyph.filter(ImageFilter.GaussianBlur(radius=14))
    glow_wide.putalpha(glow_wide.getchannel("A").point(lambda a: int(a * 0.55)))
    glow_tight.putalpha(glow_tight.getchannel("A").point(lambda a: int(a * 0.65)))
    badge.alpha_composite(glow_wide)
    badge.alpha_composite(glow_tight)
    badge.alpha_composite(glyph)

    # Save master mark (transparent) & rounded icon
    mark_out = glyph.resize((256, 256), Image.Resampling.LANCZOS)
    mark_out.save(OUT_DIR / "hadup_mark.png")

    icon_256 = badge.resize((256, 256), Image.Resampling.LANCZOS)
    icon_256.save(OUT_DIR / "hadup_icon.png")

    # Save multi-size Windows ICO
    sizes = [(16, 16), (24, 24), (32, 32), (48, 48), (64, 64), (128, 128), (256, 256)]
    badge.save(OUT_DIR / "hadup.ico", format="ICO", sizes=sizes)
    print("Generated HadUp logo assets successfully.")

if __name__ == "__main__":
    main()
