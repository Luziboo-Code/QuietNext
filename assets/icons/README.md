# Interface icon style

Every icon under `assets/icons/` follows one style. `tools/branding/normalize_ui_icons.py`
enforces the mechanical parts; run it with `--write` after adding an icon.

## The rules

| Property | Value | Why |
|---|---|---|
| Canvas | `viewBox="0 0 18 18"` | One grid, so glyphs share optical weight. |
| Primary stroke | `1.5` | The outline of every shape. |
| Detail stroke | `1.4` | Inner lines only (text rules, MD lettering, list markers). |
| Caps and joins | `round` | Set on the root `<svg>`, inherited by every path. |
| Fill | `none` on outlines, `currentColor` on solid marks | The shell tints each SVG as an alpha mask, so the geometry carries the look. A literal colour would not tint. |
| Ink | one colour | No two-tone, no gradients, no shadows. |
| Visual weight | 68–78 % of the canvas | Keeps a consistent margin across the set. |

Two stroke weights, not one, because collapsing 1.4 to 1.5 thickens small glyphs
such as `doc-md`'s lettering past legibility. Anything below 1.45 is detail.

## Checklist for a new icon

1. Draw on the 18 px grid, centred, inside a 2.4–15.6 box.
2. Start from a root `<svg>` that sets `stroke="currentColor"`, `stroke-width="1.5"`,
   `stroke-linecap="round"`, `stroke-linejoin="round"`, `fill="none"`.
3. Mark detail paths with `stroke-width="1.4"`; leave everything else to inherit 1.5.
4. Add the `<!-- Project artwork (MIT). <semantic>: <what it is>. -->` header.
5. Run `python tools/branding/normalize_ui_icons.py` and confirm it reports nothing.
6. Render the contact sheet (`target/icon_sheet.py`) and check 18, 24 and 64 px.
7. Update counts in `THIRD_PARTY.md` if the set size changed.
