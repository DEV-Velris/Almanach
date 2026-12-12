"""Génère le logo d'Almanach (un A doré en perspective + une feuille) dans toutes les tailles utiles.

Usage : python3 -I tools/make_logo.py            (écrit dans app/assets/icon/ et le DDS du mod)
Dépendance : Pillow (installé dans ~/toolchains/pylib).

Sorties (app/assets/icon/) :
  logo_1024.png            maître (carré arrondi, fond vert profond)
  icon_{16,24,32,48,64,128,256}.png   (64 = barre latérale, 256 = fenêtre et notifications)
  almanach.ico             16..256 (PNG dans l'ICO), pour l'exe et le raccourci
Et : mod/FS25_FarmExport/icon_farmExport.dds (512×512 BGRA non compressé, comme l'ancien).

Les couleurs viennent du thème de l'app (theme.rs : fond 0E1410, accent F0C43C, vert 4FBF73).
Les petites tailles (≤ 32 px) sont redessinées sans liseré ni ombre et avec le A agrandi : sinon il devient illisible.
"""
import math
import os
import struct
import sys

sys.path.insert(0, os.path.expanduser("~/toolchains/pylib"))
from PIL import Image, ImageChops, ImageDraw, ImageFilter, ImageOps  # noqa: E402

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
OUT = os.path.join(ROOT, "app", "assets", "icon")
MOD_DDS = os.path.join(ROOT, "mod", "FS25_FarmExport", "icon_farmExport.dds")

GOLD_TOP, GOLD_BOTTOM = "#ffe27a", "#e2a02a"
LEAF_TOP, LEAF_BOTTOM = "#b4f7a0", "#4fbf73"
BG_TOP, BG_BOTTOM = "#274d33", "#0c140f"
RING = "#6fcf8c"
SS = 2  # suréchantillonnage du maître


def rgb(h):
    h = h.lstrip("#")
    return tuple(int(h[i:i + 2], 16) for i in (0, 2, 4))


def vgrad(size, top, bottom):
    g = Image.linear_gradient("L").resize((size, size))
    return ImageOps.colorize(g, black=rgb(top), white=rgb(bottom)).convert("RGBA")


def paint(size, mask, top, bottom):
    layer = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    layer.paste(vgrad(size, top, bottom), (0, 0), mask)
    return layer


def shadow(mask, size, dy, blur, alpha):
    off = Image.new("L", (size, size), 0)
    off.paste(mask, (0, int(dy)))
    black = Image.new("RGBA", (size, size), (0, 0, 0, alpha))
    out = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    out.paste(black, (0, 0), off.filter(ImageFilter.GaussianBlur(blur)))
    return out


def squircle(size, margin, radius):
    m = Image.new("L", (size, size), 0)
    ImageDraw.Draw(m).rounded_rectangle([margin, margin, size - margin, size - margin], radius=radius, fill=255)
    return m


def background(size, ring=True, full_bleed=False):
    """full_bleed : fond opaque jusqu'aux bords (icône du mod : le jeu applique lui-même son arrondi)"""
    out = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    if full_bleed:
        return vgrad(size, BG_TOP, BG_BOTTOM)
    out.paste(vgrad(size, BG_TOP, BG_BOTTOM), (0, 0), squircle(size, int(size * 0.04), int(size * 0.215)))
    if ring:
        ImageDraw.Draw(out).rounded_rectangle(
            [size * 0.04, size * 0.04, size * 0.96, size * 0.96], radius=int(size * 0.215),
            outline=rgb(RING) + (70,), width=max(2, size // 170))
    return out


def a_mask(size, dy):
    """A en perspective : les jambes s'élargissent vers le bas comme des sillons. Coordonnées d'un canevas 1024."""
    s = size / 1024
    X = lambda x: x * s
    Y = lambda y: (y + dy) * s
    outer = Image.new("L", (size, size), 0)
    ImageDraw.Draw(outer).polygon([(X(457), Y(330)), (X(567), Y(330)), (X(800), Y(830)), (X(224), Y(830))], fill=255)
    hole = Image.new("L", (size, size), 0)
    hd = ImageDraw.Draw(hole)
    k, apex, y1, y2 = 0.408, 455, 640, 725
    hd.polygon([(X(512), Y(apex)), (X(512 - k * (y1 - apex)), Y(y1)), (X(512 + k * (y1 - apex)), Y(y1))], fill=255)
    hd.polygon([(X(512 - k * (y2 - apex)), Y(y2)), (X(512 + k * (y2 - apex)), Y(y2)), (X(700), Y(840)), (X(324), Y(840))], fill=255)
    m = ImageChops.subtract(outer, hole)
    # coins légèrement arrondis : flou puis seuil, puis un peu de flou pour l'anticrénelage
    return m.filter(ImageFilter.GaussianBlur(5 * s)).point(lambda v: 255 if v > 128 else 0).filter(ImageFilter.GaussianBlur(1.2 * s))


def leaf_points(cx, cy, tx, ty, width, n=48):
    """feuille en goutte : base étroite en (cx,cy), pointe en (tx,ty), renflement vers la base"""
    dx, dy = tx - cx, ty - cy
    L = math.hypot(dx, dy)
    ux, uy = dx / L, dy / L
    nx, ny = -uy, ux

    def w(t):
        return math.sin(math.pi * t ** 0.8) ** 0.9 * width / 2

    side_a = [(cx + dx * t / n + nx * w(t / n), cy + dy * t / n + ny * w(t / n)) for t in range(n + 1)]
    side_b = [(cx + dx * t / n - nx * w(t / n), cy + dy * t / n - ny * w(t / n)) for t in range(n, -1, -1)]
    return side_a + side_b


def foreground(size, shadows=True, vein=True):
    """A + feuille sur fond transparent (ombres portées comprises), canevas `size`."""
    s = size / 1024
    dy = 70
    fg = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    am = a_mask(size, dy)
    if shadows:
        fg.alpha_composite(shadow(am, size, 14 * s, 18 * s, 120))
    fg.alpha_composite(paint(size, am, GOLD_TOP, GOLD_BOTTOM))
    bx, by = 538, 345 + dy
    tx, ty = bx + 150, by - 215
    lm = Image.new("L", (size, size), 0)
    ImageDraw.Draw(lm).polygon([(x * s, y * s) for x, y in leaf_points(bx, by + 6, tx, ty, 124)], fill=255)
    lm = lm.filter(ImageFilter.GaussianBlur(1.0 * s))
    if shadows:
        fg.alpha_composite(shadow(lm, size, 8 * s, 10 * s, 90))
    fg.alpha_composite(paint(size, lm, LEAF_TOP, LEAF_BOTTOM))
    if vein:
        d = ImageDraw.Draw(fg)
        w = max(2, int(7 * s))
        p0, p1 = (bx * s, (by + 4) * s), ((bx + 128) * s, (by - 190) * s)
        d.line([p0, p1], fill=rgb("#2e7d46") + (170,), width=w)
    return fg


def compose(size, zoom=1.0, ring=True, shadows=True, vein=True, ss=SS, full_bleed=False):
    big = size * ss
    img = background(big, ring, full_bleed)
    fg = foreground(big, shadows, vein)
    if zoom != 1.0:
        # agrandit le A + la feuille autour du centre visuel (≈ 512, 500), pour les petites tailles
        c = big * 0.5
        w = int(big * zoom)
        fg = fg.resize((w, w), Image.LANCZOS)
        shifted = Image.new("RGBA", (big, big), (0, 0, 0, 0))
        shifted.paste(fg, (int(c - w * 0.5), int(c - w * 0.49)))
        fg = shifted
    img.alpha_composite(fg)
    return img.resize((size, size), Image.LANCZOS)


def png_bytes(img):
    import io
    b = io.BytesIO()
    img.save(b, "PNG", optimize=True)
    return b.getvalue()


def write_ico(path, images):
    """ICO avec des PNG (Vista+), une entrée par image carrée."""
    entries = [(im.size[0], png_bytes(im)) for im in images]
    head = struct.pack("<HHH", 0, 1, len(entries))
    offset = 6 + 16 * len(entries)
    table, blobs = b"", b""
    for sz, data in entries:
        table += struct.pack("<BBBBHHII", sz % 256, sz % 256, 0, 0, 1, 32, len(data), offset + len(blobs))
        blobs += data
    with open(path, "wb") as f:
        f.write(head + table + blobs)


def write_dds(path, img):
    """DDS non compressé BGRA 32 bits, sans mipmaps : même format que l'ancienne icône du mod (512×512)."""
    w, h = img.size
    flags = 0x1 | 0x2 | 0x4 | 0x8 | 0x1000  # CAPS HEIGHT WIDTH PITCH PIXELFORMAT
    header = b"DDS " + struct.pack("<7I", 124, flags, h, w, w * 4, 0, 0) + b"\0" * 44
    header += struct.pack("<8I", 32, 0x41, 0, 32, 0x00FF0000, 0x0000FF00, 0x000000FF, 0xFF000000)
    header += struct.pack("<5I", 0x1000, 0, 0, 0, 0)
    r, g, b, a = img.convert("RGBA").split()
    bgra = Image.merge("RGBA", (b, g, r, a)).tobytes()
    assert len(header) == 128, len(header)
    with open(path, "wb") as f:
        f.write(header + bgra)


def main():
    os.makedirs(OUT, exist_ok=True)
    sizes = [16, 24, 32, 48, 64, 128, 256]
    ims = {}
    for sz in sizes:
        small = sz <= 32
        ims[sz] = compose(sz, zoom=1.22 if small else 1.0, ring=not small, shadows=not small, vein=sz >= 64, ss=8 if small else 4)
        ims[sz].save(os.path.join(OUT, f"icon_{sz}.png"), optimize=True)
    master = compose(1024, ss=2)
    master.save(os.path.join(OUT, "logo_1024.png"), optimize=True)
    write_ico(os.path.join(OUT, "almanach.ico"), [ims[s] for s in sizes])
    write_dds(MOD_DDS, compose(512, ss=2, full_bleed=True, zoom=0.92))
    print("ok :", ", ".join(sorted(os.listdir(OUT))))


if __name__ == "__main__":
    main()
