# Region tools: working notes (deleted in the last commit)

Run helper: /tmp/tools3-run.sh NAME "DRAW" [REGION] -> /tmp/tools3/NAME.png

## Facts from the original (AnnotationCanvas.cpp)
- Shift (shiftConstrainedPoint, l.3565): point snapped to an 8 px image grid first; line/arrow/measure
  keep their length and round the angle to 45 degrees; rect/ellipse/callout/magnify/spotlight get
  side = max(|dx|,|dy|) with the signs of dx,dy. Pen: Shift = straight segment (separate path).
- Alt: rect.topLeft = 2*start - endpoint (press point is the centre). Applies to every rect-drag tool.
- Draw starts after a 4 px drag threshold (PendingDraw).

## Done
1. Long step markers: Shape::Step{at,n,source}; tapered wedge leader; click (<4 px) = no leader.
   DRAW grammar: `step drag x,y x,y`.
2. Shift/Alt: annotate::constrain + Item::drag_to(start, p, Mods). DRAW words `shift`, `alt`.
   Not ported: Pen+Shift straight segments.
3. Blur/pixelate/spotlight/magnify in raster/effects.rs. Facts: blur = base region smooth-scaled
   to 1/10, 1/5, full (no params, rect must be > 4 px); pixelate cell = max(8, int(width)*3), nearest;
   spotlight = one shared dim rgba(0,0,0,150) under all marks, holes united, rect or ellipse
   (spotlightShape, two ToolChips in the props bar); magnify = drag picks source (dashed frame), placed
   loupe is 2x centred on source clamped to bounds, nearest when enlarging, halo rgba(0,0,0,90)
   width+2 under a colour border, miter. Effects read the picture without marks (m_base).
   Difference: our base is the selection crop, so an effect at the selection's edge sees nothing outside.
   DRAW word `round`. Props: blur none, pixelate width, magnify stroke+width, spotlight shape.
4. Text and callout: annotate/src/text.rs (usvg draw + measure, wrap, fit). Item has size (22) and fill.
   Facts: text = bold default family 22 px, origin top-left, baseline at top+size, line = lineSpacing,
   shadow rgba(0,0,0,160) at +1.5,+1.5; callout path = rounded rect r=min(12, min(w,h)/4) + tail
   (tailW = clamp(0.24w,12,42), tailH = clamp(0.25h,10,42), tip at baseLeft-0.42*tailW), text box inset
   10+width/2, centred word wrap, font shrinks to >= 8 px in <= 6 passes; click places 150+2pad wide,
   max(64, 2.6*size) high bubble above the click; calloutFittedRect grows up/right to a 2.5:1 block.
   Editing: Drawing.editing, keys through edit_key (key_char), caret = typed '|' in the preview only.
   Not ported: font family/size/bold/italic/underline/outline/background props, caret movement, IME.
   DRAW: quoted text at the end of a text/callout entry.
5. Measure (Shape::Measure{boxed}; font max(12, int(4w)) bold, plate rgba(23,21,59,220) r4 pad 5x3,
   ticks max(8, 2.5w), label "N px · A°" at mid - half*1.8 or "W × H" centred; DRAW word \`box\`),
   eyedropper (click sets Drawing.color from the frozen image), smart eraser (Shape::Erase, effects.rs
   erase_patch: ring medians 3x5, MAD outlier bridging, Coons patch <= 192 px, stretched smooth).
   Eraser: the Coons formula is the textbook one (the original's lines 3745+ were not read), and
   there is no fast 1-row variant during the drag.
6a. Edit tool: Item::{bounds,hit,handles,handle_at,resize,move_by}, Annotations::{hit,edit,remove};
   Drawing.selected/grab; chrome painted by region.rs (dashed ACCENT box + dots), not in the layer.
   Delete/Backspace removes. DRAW: `edit x,y x,y [delete]`. works() removed: every tool works.
   Not ported: rotation grip, marquee/multi-select, Shift/Alt on resize, props applied to the selection,
   double-click to retype a text, cursors over handles.
