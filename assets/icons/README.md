# Interface icon style

Every icon under `assets/icons/` and `assets/editor-icons/` is a single-ink linear
glyph taken from iconfont line sets (the SVG header names the collection, id
and original name), re-inked to `currentColor`. The shell tints each SVG as an
alpha mask, so the geometry carries the look; a literal colour would not tint.

## Sources

- 线性图标库 — iconfont collection `43593` (微钉科技集团, free): primary set for
  interface and editor icons.
- Ant Design 官方图标库 — iconfont collection `9402` (typography, tables, file
  types, alignment, arrows, folders, files).
- Rookie 3.0 官方图标库 — iconfont collection `7077` (keyboard, history, todo
  list, palette, check boxes and radio marks).
- 阿里巴巴国际站官方图标库 — iconfont collection `19238` (editor cells, text
  fields).
- 阿里云控制台官方图标库 — iconfont collection `11607` (drag handle, misc).
- 阿里妈妈图标库 — iconfont collection `20` (crop, plugins nav icon).
- 手机淘宝图标库 — iconfont collection `33` (subtitle plugin icon).
- A few glyphs no iconfont set offers (H1–H6, quote marks, sidebar toggles,
  table header toggles, button variants, baseline, wrap-text, swatch-none,
  slash overlays, dot) are project line artwork.

## The rules

| Property | Value | Why |
|---|---|---|
| Canvas | `viewBox="0 0 1024 1024"` for iconfont artwork | Source geometry is kept intact; GPUI scales it to the requested size. |
| Line weight | about 42–56 units on 1024 | Matches iconfont's line sets, roughly 0.75–1.0 px at an 18 px display size — light, not heavy. |
| Project line artwork | `viewBox="0 0 24 24"`, `stroke-width="1.05"`, round caps and joins | Same optical weight as the iconfont line sets. |
| Fill | `currentColor` (iconfont glyphs are filled outlines; project artwork uses stroke `currentColor` with `fill="none"`) | One ink only: no two-tone, gradients or shadows. Faint dual-tone paths from Ant Design are dropped. |

## Checklist for a new icon

1. Pick a linear glyph from the iconfont collections above; avoid filled (`-fill`) variants.
2. Update the header comment: `<!-- iconfont <cid> · <id> · <name> -->`. For project
   artwork use a short `<!-- Project artwork (MIT)... -->` line instead.
3. Keep the geometry in its original viewBox; strip `class`/`style` and replace
   any literal `fill`/`stroke` colour with `currentColor`.
4. Render the contact sheet and check 18, 24 and 64 px before committing.
5. Update counts in `THIRD_PARTY.md` if the set size changed.
