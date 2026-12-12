## Paint rules (AnnotationCanvas.cpp drawAnnot ~2337, image px, DPR 1)
- default stroke #FF4757, width 4 (m_strokeWidth), stepSize 22
- Highlight: colour auto-flips to rgb(255,234,112) when the tool is picked and the user never picked a colour; back to #FF4757 on leaving
- pen QPen(color, w, Round cap, Round join), no brush
- Pen: polyline; 1 point = filled dot r = max(w,1)/2. Drag sampling: append when dist >= max(0.75, w/3); release point always appended
- Line: rect.topLeft -> bottomRight, round caps
- Arrow: headLen = max(12, 4.5w); head = filled triangle tip, tip+rot(+-26deg) of unit(tail-tip)*headLen.
  Shaft only if len > headLen*0.9: flat cap from tail to tip - unit*headLen*0.82
- Rect: drawRoundedRect(normalized, 2, 2) stroke, round join
- Ellipse: drawEllipse(normalized) stroke
- Highlight (overlay: no OCR so text mode = freehand points): Multiply composition, alpha forced 255,
  stroke width max(1,w) round cap/join; 1 point = dot r=max(w,1)/2
- Step: click places; r = max(14, stepSize*0.9); circle fill colour + pen white a230 width 2;
  number = ++stepCounter, bold font pixelSize int(r), white, centred in circle
- Drag tiny: non-freehand with |topLeft-bottomRight| < 3 is discarded
- Undo: snapshot {items, stepCounter} pushed before each add, cap 100, redo cleared on push

## Toolbar (OverlayWindow.qml 687-900, ToolCatalog.qml)
- overlay tools in order (id/key/line icon): select(-, select-rectangular, not hideable) edit V line-edit,
  pen P line-pen, [shapes group: line L line-line, arrow A line-arrow, measure M line-ruler, rect R line-rect,
  ellipse O line-ellipse, callout D line-callout], text T line-text, highlight H line-highlight,
  blur B line-blur, pixelate X line-pixelate, smarterase E line-eraser, magnify Z line-magnify,
  spotlight S line-spotlight, eyedropper I line-eyedropper, step N line-step
- main row = tools with group collapsed into one "shapes" chip at the first member's place, then undo, redo,
  divider (1x28 in a 40 tall slot, DIVIDER), [scroll chevron-down iconbtn 15], Capture UButton compact
  filled checkmark, cancel UIconButton close 15. Shapes chip toggles: active -> tool None, else last shape (default rect)
- shortcut picks tool (group member also becomes currentShape). Ctrl+Z undo, Ctrl+Y redo
- sub row (visible if shapes group active or tool has props): shape chips, divider 1x28, ToolPropsBar
- ToolChip 40x40 radiusM, active bg ACCENT + icon TEXT_ON_ACCENT, hover ACCENT a0.18, disabled opacity 0.35;
  overlay icon size 24, style custom (line-* icons); no hover tips (user rule)
- pill: radius 27, gradient lighter(PRIMARY,1.25) -> PRIMARY, opacity 0.97, border 1 DIVIDER,
  shadow SHADOW y5 blur, opacity 0.6. Size = column + 24 wide, + 14 tall. Column spacing 4, rows spacing 5
- maxBarWidth = max(200, screenW - 40); flow wraps at min(natural, max - capture - cancel - 2*5)
- placement (follow, default): x = clampX(selCx - w/2); y = sel.bottom+12 if fits (<= H-8),
  else sel.top - h - 12 if >= 8, else clampY(H - h - 8). clamp = [8, size - bar - 8]
- hidden while a selection drag is in progress? (QML: visible = hasSelection && !confirmOnRelease)
