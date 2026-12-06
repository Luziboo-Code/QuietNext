"""Render the app icon master to PNG + ICO.

The master is a flat two-colour SVG; Chrome rasterises it (the same engine the
app draws SVGs with), and Pillow writes the PNG set and the multi-size ICO.

    python tools/branding/build_app_icon.py

Writes assets/branding/app-icon.png (1024, transparent corners),
assets/branding/app-icon.ico (16-256 frames) and a sizes/ preview folder.
"""
import subprocess
import sys
from pathlib import Path

from PIL import Image

ROOT = Path(__file__).resolve().parents[2]
SVG = ROOT / "assets/branding/app-icon.svg"
PNG = ROOT / "assets/branding/app-icon.png"
ICO = ROOT / "assets/branding/app-icon.ico"
SIZES = ROOT / "target/icon-sheet/app-icon-sizes"
CHROME = Path(r"C:\Program Files\Google\Chrome\Application\chrome.exe")
# Windows draws the ICO at these sizes; 256 is the shell's largest.
ICO_SIZES = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256]


def render(path: Path, size: int) -> Image.Image:
    """Chrome screenshot of the SVG at `size`, cropped to the square."""
    out = path.with_suffix(f".{size}.png")
    subprocess.run(
        [CHROME, "--headless=new", "--disable-gpu", "--hide-scrollbars",
         # Screenshots are opaque white by default; the icon's corners must stay clear.
         "--default-background-color=00000000",
         "--force-device-scale-factor=1", f"--screenshot={out}",
         f"--window-size={size},{size}", SVG.as_uri() + f"?s={size}"],
        capture_output=True, text=True, check=False,
    )
    img = Image.open(out).convert("RGBA")
    out.unlink(missing_ok=True)
    return img.crop((0, 0, size, size))


def main() -> None:
    if not CHROME.exists():
        sys.exit(f"Chrome not found at {CHROME}")
    big = render(ROOT / "target/icon-sheet/master", 1024)
    # The SVG's own rounded square leaves transparent corners; keep them.
    big.save(PNG, optimize=True)
    print("wrote", PNG.relative_to(ROOT), big.size)

    SIZES.mkdir(parents=True, exist_ok=True)
    frames = []
    for s in ICO_SIZES:
        f = big.resize((s, s), Image.LANCZOS)
        f.save(SIZES / f"icon-{s}.png")
        frames.append(f)
    frames.sort(key=lambda im: im.size[0])
    frames[-1].save(ICO, format="ICO", sizes=[(s, s) for s in ICO_SIZES])
    print("wrote", ICO.relative_to(ROOT), f"{len(ICO_SIZES)} frames")


if __name__ == "__main__":
    main()
