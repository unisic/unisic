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
