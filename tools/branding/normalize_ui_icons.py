"""Normalise every interface icon to one style.

The style is documented in assets/icons/README.md:
  - an 18x18 viewBox;
  - two stroke weights only: 1.5 for the primary outline, 1.4 for inner detail;
  - round caps and round joins;
  - a single ink, `currentColor` (the shell tints each SVG as an alpha mask, so
    geometry, not colour, carries the look).

    python tools/branding/normalize_ui_icons.py [--write]

Without --write it only reports. With it, rewrites each SVG in place and prints
what changed, so nothing is normalised silently.
"""
import re
import sys
from pathlib import Path

sys.stdout.reconfigure(encoding="utf-8")
ROOT = Path(__file__).resolve().parents[2]
ICONS = ROOT / "assets" / "icons"
WRITE = "--write" in sys.argv

# Anything below 1.45 is inner detail and settles at 1.4; anything else at 1.5.
# That folds 1.2 / 1.3 / 1.7 / 1.8 / 1.9 into the two documented tiers.
PRIMARY, DETAIL = 1.5, 1.4


def tier(value: float) -> float:
    return DETAIL if value < 1.45 else PRIMARY


def normalize(text: str) -> tuple[str, list[str]]:
    notes: list[str] = []
    svg_at = text.find("<svg")
    if svg_at < 0:
        return text, ["no <svg>"]
    head_end = text.find(">", svg_at) + 1
    head, body = text[svg_at:head_end], text[head_end:]

    # 1. `view-box` is not a real attribute, and 12 icons had no viewBox at all.
    #    Both settle on the same correct form.
    if "view-box=" in head:
        head = head.replace("view-box=", "viewBox=")
        notes.append("view-box -> viewBox")
    if "viewBox=" not in head:
        head = head.replace("<svg ", '<svg viewBox="0 0 18 18" ', 1)
        notes.append("added viewBox")

    # 2. Snap every stroke width to one of the two tiers.
    def snap(m: re.Match) -> str:
        v = float(m.group(1))
        t = tier(v)
        if abs(v - t) > 0.001:
            notes.append(f"{v:g} -> {t:g}")
        return f'stroke-width="{t:g}"'
    head = re.sub(r'stroke-width="([\d.]+)"', snap, head)
    body = re.sub(r'stroke-width="([\d.]+)"', snap, body)

    # 3. Round caps and joins come from the root, so paths inherit them.
    if "stroke-linecap=" not in head and 'stroke="currentColor"' in head:
        head = head.replace('stroke="currentColor"',
                            'stroke="currentColor" stroke-linecap="round" stroke-linejoin="round"', 1)
        notes.append("added round caps")

    # 4. currentColor is the only ink; a literal colour outside white would not tint.
    for m in re.finditer(r'(?:fill|stroke)="(#(?!ffffff["\s])[0-9a-fA-F]{3,8})"', body):
        notes.append(f"literal ink {m.group(1)}")
        body = body.replace(f'fill="{m.group(1)}"', 'fill="currentColor"')
        body = body.replace(f'stroke="{m.group(1)}"', 'stroke="currentColor"')

    return text[:svg_at] + head + body, notes


def main() -> None:
    files = sorted(ICONS.glob("*.svg"))
    changed = 0
    for p in files:
        text = p.read_text(encoding="utf-8")
        out, notes = normalize(text)
        if notes:
            changed += 1
            print(f"{p.stem:22} {', '.join(notes)}")
            if WRITE:
                p.write_text(out, encoding="utf-8", newline="\n")
    print(f"\n{changed} of {len(files)} icons {'rewritten' if WRITE else 'need work'}")


if __name__ == "__main__":
    main()
