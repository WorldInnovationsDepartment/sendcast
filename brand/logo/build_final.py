"""Sendcast logo, final masters (Grain, G1 square grains + signal orange).
Run: python3 build_final.py  -> final/
One rule everywhere: the S is grains on a grid; its top-right grain has moved one pitch up and one pitch right."""
import os

# grain wordmark glyphs: x-height 5 rows (rows 2-6), ascenders above
G = {
 "s": ["", "", ".###", "#...", ".##.", "...#", "###."],
 "e": ["", "", ".##.", "#..#", "####", "#...", ".###"],
 "n": ["", "", "###.", "#..#", "#..#", "#..#", "#..#"],
 "d": ["...#", "...#", ".###", "#..#", "#..#", "#..#", ".###"],
 "c": ["", "", ".###", "#...", "#...", "#...", ".###"],
 "a": ["", "", ".##.", "...#", ".###", "#..#", ".###"],
 "t": ["", ".#..", "###.", ".#..", ".#..", ".#..", "..##"],
}

def grain(x, y, c, col, shape="square"):
    """One grain: a square with soft corners (radius 12% of the grain)."""
    return f'<rect x="{x}" y="{y}" width="{c}" height="{c}" rx="{c*0.12}" fill="{col}"/>'
OUT = os.path.join(os.path.dirname(__file__), "final")

C = dict(wafer="#14181d", sand="#e8dcc2", paper="#f3f0e8", ink="#14181d", signal="#ff6a2b")
S = [".####", "#....", ".###.", "....#", "####."]  # row 0 col 4 is the grain that leaves

def symbol(ink, acc, cell=32, gap=8, ox=12, oy=52):
    p = cell + gap; out = []
    for r, row in enumerate(S):
        for c, ch in enumerate(row):
            if ch == "#" and (r, c) != (0, 4): out.append(grain(ox+c*p, oy+r*p, cell, ink, "square"))
    out.append(grain(ox+5*p, oy-p, cell, acc, "square"))
    return "".join(out)

def word(ink, acc, cell=16, gap=4, ox=0, oy=0, text="sendcast", shed=True):
    p = cell + gap; out = []; x = ox; first_s = True
    for ch in text:
        rows = G[ch]; w = max(len(r) for r in rows if r)
        for r, row in enumerate(rows):
            for c, v in enumerate(row):
                if v != "#": continue
                if shed and ch == "s" and first_s and (r, c) == (2, 3):
                    out.append(grain(x+(c+1)*p, oy+(r-1)*p, cell, acc, "square"))
                else:
                    out.append(grain(x+c*p, oy+r*p, cell, ink, "square"))
        if ch == "s": first_s = False
        x += (w+1)*p
    return "".join(out), x - p - ox - gap  # visual width

def svg(w, h, body, title, bg=None):
    b = f'<rect width="{w}" height="{h}" fill="{bg}"/>' if bg else ""
    return (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}" width="{w}" height="{h}">'
            f'<title>{title}</title>{b}{body}</svg>\n')

def favicon16(ink, acc, bg):
    out = [f'<rect width="16" height="16" fill="{bg}"/>'] if bg else []
    for r, row in enumerate(S):
        for c, ch in enumerate(row):
            if ch == "#" and (r, c) != (0, 4):
                out.append(f'<rect x="{c*3}" y="{2+r*3}" width="2" height="2" fill="{ink}"/>')
    out.append(f'<rect x="14" y="0" width="2" height="2" fill="{acc}"/>')  # one pitch up-right, clipped to the 16 grid
    return (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16" width="16" height="16" '
            f'shape-rendering="crispEdges"><title>Sendcast favicon</title>{"".join(out)}</svg>\n')

def write(name, data):
    open(os.path.join(OUT, name), "w").write(data)

if __name__ == "__main__":
    os.makedirs(OUT, exist_ok=True)
    # symbol
    write("sendcast-symbol-dark.svg", svg(256, 256, symbol(C["sand"], C["signal"]), "Sendcast symbol, for dark backgrounds"))
    write("sendcast-symbol-light.svg", svg(256, 256, symbol(C["ink"], C["signal"]), "Sendcast symbol, for light backgrounds"))
    write("sendcast-symbol-black.svg", svg(256, 256, symbol("#000", "#000"), "Sendcast symbol, one colour"))
    write("sendcast-symbol-white.svg", svg(256, 256, symbol("#fff", "#fff"), "Sendcast symbol, one colour reversed"))
    tile = f'<rect width="256" height="256" rx="56" fill="{C["wafer"]}"/>' + \
           f'<g transform="translate(128 128) scale(0.72) translate(-128 -128)">{symbol(C["sand"], C["signal"])}</g>'
    write("sendcast-app-icon.svg", svg(256, 256, tile, "Sendcast app icon"))
    write("sendcast-avatar.svg", svg(256, 256, f'<g transform="translate(128 128) scale(0.62) translate(-128 -128)">{symbol(C["sand"], C["signal"])}</g>', "Sendcast avatar", C["wafer"]))
    write("sendcast-favicon-16.svg", favicon16(C["sand"], C["signal"], C["wafer"]))
    # wordmark (primary logo): pitch 20, height 7 rows + 1 row for the shed grain headroom
    for mode, ink in (("dark", C["sand"]), ("light", C["ink"])):
        b, w = word(ink, C["signal"])
        H = 7*20 - 4
        write(f"sendcast-wordmark-{mode}.svg", svg(int(w), H, b, f"Sendcast wordmark, for {mode} backgrounds"))
    for mode, ink in (("black", "#000"), ("white", "#fff")):
        b, w = word(ink, ink)
        write(f"sendcast-wordmark-{mode}.svg", svg(int(w), 7*20-4, b, f"Sendcast wordmark, one colour {mode}"))
    # stacked: send / cast
    b1, w1 = word(C["sand"], C["signal"], text="send")
    b2, w2 = word(C["sand"], C["signal"], text="cast", oy=7*20, shed=False)
    write("sendcast-stacked-dark.svg", svg(int(max(w1, w2)), 14*20-4, b1+b2, "Sendcast stacked wordmark"))
    b1, w1 = word(C["ink"], C["signal"], text="send")
    b2, w2 = word(C["ink"], C["signal"], text="cast", oy=7*20, shed=False)
    write("sendcast-stacked-light.svg", svg(int(max(w1, w2)), 14*20-4, b1+b2, "Sendcast stacked wordmark"))
    # README / social header 1280x640
    b, w = word(C["sand"], C["signal"], cell=20, gap=5)
    H = 7*25 - 5
    hdr = f'<g transform="translate({(1280-w)/2:.1f} {(640-H)/2:.1f})">{b}</g>'
    write("sendcast-social-card.svg", svg(1280, 640, hdr, "Sendcast social card", C["wafer"]))
    print("ok")
