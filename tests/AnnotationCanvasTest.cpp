#include "AnnotationCanvas.h"
#include "ImageEffects.h"
#include "SensitiveText.h"

#include <QGuiApplication>
#include <QClipboard>
#include <QFontMetrics>
#include <QImageReader>
#include <QMap>
#include <QMouseEvent>
#include <QPainter>
#include <QSignalSpy>
#include <QTemporaryDir>
#include <QTest>

class TestAnnotationCanvas final : public AnnotationCanvas
{
public:
    using AnnotationCanvas::mouseMoveEvent;
    using AnnotationCanvas::mousePressEvent;
    using AnnotationCanvas::mouseReleaseEvent;
    using AnnotationCanvas::hoverMoveEvent;
    using AnnotationCanvas::wheelEvent;
};

class AnnotationCanvasTest : public QObject
{
    Q_OBJECT

private slots:
    void penStrokeKeepsReleaseEndpoint();
    void penTapRendersDot();
    void penModifierClickDrawsStraightLine();
    void deselectRestoresStrokeStyle();
    void selectionAnnouncedBeforeStyleSeeding();
    void editShapesSelectMoveDelete();
    void drawToolClickSelectsAndMoves();
    void rotateGripTurnsShapeAndHitTest();
    void captureOnReleaseConfirms();
    void selectionSnapsToWholePixels();
    void ocrSelectionCreatesLineBatchedAnnotations();
    void ocrCaretSelectionIsCharacterPrecise();
    void autoRedactCoversFindingsAndToggles();
    void autoRedactStopsAtAColumnGap();
    void autoRedactTightLinesStayApart();
    void autoRedactWordsOutliveTheScan();
    void sensitiveTextFindsWhatToCover();
    void ocrLineSplitsAtWideGap();
    void measureRulerModesAndCopy();
    void textHighlightPenSnapsToLineTextHeight();
    void pasteClipboardCreatesTextAndImage();
    void shiftSnapsLineAngleAndRectangleRatio();
    void watermarkStampsAndPreservesBaseDimensions();
    void watermarkPatternsCoverTheirOwnArea();
    void watermarkSizeScalesTheStamp();
    void mockCaptureCarriesLightAndDarkAreas();
    void calloutRendersTailAndCanBeSelected();
    void calloutCarriesItsOwnText();
    void calloutClickPlacesAndFitsItsText();
    void calloutGrowsWhileTyping();
    void calloutTypingUndoRestoresOldText();
    void staleTextEditDoesNotTouchUndo();
    void arrowAndMeasureRenderAndCanBeSelected();
    void smartEraseRebuildsFlatBackground();
    void smartEraseFollowsGradientBackground();
    void smartEraseOverlappingStrokesStayOnBackground();
    void magnifyPlacesCentredTwoXLoupe();
    void spotlightDimsOutsideSharedHoles();
    void spotlightBlursOutside();
    void spotlightOptionsRestyleDrawnOnes();
    void stepDragGrowsPointer();
    void underlineHighlightDrawsUnderText();
    void rotateFlipScaleWholeImage();
    void cutOutRemovesStripAndJoins();
    void stickersStampDragAndInsertFile();
    void stickerArtComesFromBundledFiles();
    void stickerCatalogDrawsEveryEmoji();
    void pixelLoupeFollowsHoverAndZooms();
    void partialRepaintMatchesFullRender();
    void multiSelectGroupEdits();
    void arrangeAndDuplicate();
    void rightClickShapeMenu();
    void shapeListSelects();
    void blurPreviewIsSmoothWhileDragging();
    void figmaModifiersResizeMoveDraw();
    void ctrlHandleCropsPicture();
};

// Convenience: full press→(move)→release cycle at item coordinates.
// Package builds (OBS, the AUR) run the suite in containers with no font at all,
// where text draws nothing; a check that needs glyphs on screen skips there.
static bool haveFonts()
{
    // families() still lists fontconfig's aliases there; only a real glyph tells.
    return QFontMetrics(QFont()).inFont(QLatin1Char('A'));
}

static void click(TestAnnotationCanvas &c, const QPointF &at,
                  Qt::KeyboardModifiers mods = Qt::NoModifier)
{
    QMouseEvent p(QEvent::MouseButtonPress, at, at, Qt::LeftButton, Qt::LeftButton, mods);
    c.mousePressEvent(&p);
    QMouseEvent r(QEvent::MouseButtonRelease, at, at, Qt::LeftButton, Qt::NoButton, mods);
    c.mouseReleaseEvent(&r);
}
static void drag(TestAnnotationCanvas &c, const QPointF &from, const QPointF &to,
                 Qt::KeyboardModifiers mods = Qt::NoModifier)
{
    QMouseEvent p(QEvent::MouseButtonPress, from, from, Qt::LeftButton, Qt::LeftButton, mods);
    c.mousePressEvent(&p);
    QMouseEvent m(QEvent::MouseMove, to, to, Qt::NoButton, Qt::LeftButton, mods);
    c.mouseMoveEvent(&m);
    QMouseEvent r(QEvent::MouseButtonRelease, to, to, Qt::LeftButton, Qt::NoButton, mods);
    c.mouseReleaseEvent(&r);
}

void AnnotationCanvasTest::penStrokeKeepsReleaseEndpoint()
{
    TestAnnotationCanvas canvas;
    canvas.setWidth(100);
    canvas.setHeight(100);

    QImage image(100, 100, QImage::Format_ARGB32_Premultiplied);
    image.fill(Qt::white);
    canvas.setImage(image);
    canvas.setTool(AnnotationCanvas::Pen);
    canvas.setStrokeColor(Qt::black);
    canvas.setStrokeWidth(4);

    QMouseEvent press(QEvent::MouseButtonPress, QPointF(10, 50), QPointF(10, 50),
                      Qt::LeftButton, Qt::LeftButton, Qt::NoModifier);
    canvas.mousePressEvent(&press);

    QMouseEvent nearDuplicate(QEvent::MouseMove, QPointF(10.2, 50), QPointF(10.2, 50),
                              Qt::NoButton, Qt::LeftButton, Qt::NoModifier);
    canvas.mouseMoveEvent(&nearDuplicate);

    QMouseEvent release(QEvent::MouseButtonRelease, QPointF(90, 50), QPointF(90, 50),
                        Qt::LeftButton, Qt::NoButton, Qt::NoModifier);
    canvas.mouseReleaseEvent(&release);

    const QColor endpoint = canvas.rendered().pixelColor(85, 50);
    QVERIFY2(endpoint.lightness() < 80, "the rendered pen path must include its release endpoint");
}

// A pen TAP (press+release, no drag) is a deliberate dot. A 1-point path has
// no segments, so it must be rendered as a filled dot — not an invisible
// annotation that only a puzzling Ctrl+Z removes.
void AnnotationCanvasTest::penTapRendersDot()
{
    TestAnnotationCanvas canvas;
    canvas.setWidth(100);
    canvas.setHeight(100);
    QImage image(100, 100, QImage::Format_ARGB32_Premultiplied);
    image.fill(Qt::white);
    canvas.setImage(image);
    canvas.setTool(AnnotationCanvas::Pen);
    canvas.setStrokeColor(Qt::black);
    canvas.setStrokeWidth(12);

    click(canvas, QPointF(50, 50)); // tap in place, no movement
    QCOMPARE(canvas.annotCount(), 1);
    QVERIFY2(canvas.rendered().pixelColor(50, 50).lightness() < 80,
             "a pen tap must render a visible dot at the tap point");
}

// Shift+click and Ctrl+click with the pen join the last stroke's end to the
// click with a straight line, and chain. A plain click stays a dot. Dragged
// with the modifier, the line runs from the press instead.
void AnnotationCanvasTest::penModifierClickDrawsStraightLine()
{
    TestAnnotationCanvas canvas;
    canvas.setWidth(100);
    canvas.setHeight(100);
    QImage image(100, 100, QImage::Format_ARGB32_Premultiplied);
    image.fill(Qt::white);
    canvas.setImage(image);
    canvas.setTool(AnnotationCanvas::Pen);
    canvas.setStrokeColor(Qt::black);
    canvas.setStrokeWidth(4);

    drag(canvas, QPointF(10, 20), QPointF(40, 20));
    QCOMPARE(canvas.annotCount(), 1);

    click(canvas, QPointF(40, 80), Qt::ShiftModifier);
    QCOMPARE(canvas.annotCount(), 2);
    QVERIFY2(canvas.rendered().pixelColor(40, 50).lightness() < 80,
             "Shift+click must draw a line from the previous stroke's end");

    click(canvas, QPointF(80, 80), Qt::ControlModifier);
    QCOMPARE(canvas.annotCount(), 3);
    QVERIFY2(canvas.rendered().pixelColor(60, 80).lightness() < 80,
             "Ctrl+click must chain on from the line Shift+click drew");

    click(canvas, QPointF(80, 20));
    QCOMPARE(canvas.annotCount(), 4);
    QVERIFY2(canvas.rendered().pixelColor(80, 50).lightness() > 200,
             "a plain click must stay a dot, not join the strokes");

    canvas.undo();
    canvas.undo();
    click(canvas, QPointF(10, 80), Qt::ShiftModifier);
    QVERIFY2(canvas.rendered().pixelColor(25, 80).lightness() < 80,
             "after undo the line must start from the stroke still there");

    // Dragged with the modifier held, the line starts at the press, not at the
    // last stroke's end: the bend through (60, 70) stays freehand ink, never
    // a jump from (10, 80).
    QMouseEvent p(QEvent::MouseButtonPress, QPointF(60, 40), QPointF(60, 40),
                  Qt::LeftButton, Qt::LeftButton, Qt::ControlModifier);
    canvas.mousePressEvent(&p);
    for (const QPointF at : {QPointF(70, 50), QPointF(85, 30), QPointF(90, 60)}) {
        QMouseEvent m(QEvent::MouseMove, at, at, Qt::NoButton, Qt::LeftButton, Qt::ControlModifier);
        canvas.mouseMoveEvent(&m);
    }
    QMouseEvent r(QEvent::MouseButtonRelease, QPointF(90, 60), QPointF(90, 60),
                  Qt::LeftButton, Qt::NoButton, Qt::ControlModifier);
    canvas.mouseReleaseEvent(&r);
    const QImage out = canvas.rendered();
    QVERIFY2(out.pixelColor(75, 50).lightness() < 80,
             "Ctrl+drag must draw one straight line from the press to the release");
    QVERIFY2(out.pixelColor(85, 30).lightness() > 200,
             "Ctrl+drag must not keep the freehand path it passed through");
    QVERIFY2(out.pixelColor(35, 60).lightness() > 200,
             "Ctrl+drag must not start from the previous stroke's end");
}

// Selecting a shape seeds the props bar from that shape's style; deselecting via
// ANY path (click-empty, delete, …) must hand the user their own pre-selection
// style back, or the clicked shape's colour leaks into the next drawn shape.
void AnnotationCanvasTest::deselectRestoresStrokeStyle()
{
    TestAnnotationCanvas canvas;
    canvas.setWidth(200);
    canvas.setHeight(200);
    QImage image(200, 200, QImage::Format_ARGB32_Premultiplied);
    image.fill(Qt::white);
    canvas.setImage(image);

    canvas.setTool(AnnotationCanvas::Rect);
    canvas.setShapeFillEnabled(true);
    canvas.setStrokeColor(Qt::red);
    drag(canvas, QPointF(50, 50), QPointF(150, 150)); // a red shape
    // A drawn rectangle stays selected (its rotation grip is the point), and a
    // style change with a selection restyles it. Deselect first: this test is
    // about what a later CLICK-selection does to the props bar.
    canvas.clearAnnotSelection();

    canvas.setStrokeColor(Qt::blue); // the user's own current pick
    click(canvas, QPointF(100, 100)); // select the red shape
    QVERIFY(canvas.hasAnnotSelection());
    QCOMPARE(canvas.strokeColor(), QColor(Qt::red)); // props bar shows the shape's colour

    click(canvas, QPointF(5, 5)); // deselect on empty space
    QVERIFY(!canvas.hasAnnotSelection());
    QCOMPARE(canvas.strokeColor(), QColor(Qt::blue)); // restored, not leaked

    // The delete path used to skip the restore entirely — verify it too.
    click(canvas, QPointF(100, 100));
    QCOMPARE(canvas.strokeColor(), QColor(Qt::red));
    canvas.removeSelectedAnnot();
    QCOMPARE(canvas.strokeColor(), QColor(Qt::blue));
}

// The QML persist-defaults guards (persistColors/persistTools) are bound to
// hasAnnotSelection, whose only NOTIFY is selectedAnnotChanged. selectAnnot must
// emit selectedAnnotChanged BEFORE its style-seeding setters fire their own
// NOTIFYs — otherwise those guards read a stale pre-selection value and the
// clicked shape's style leaks into the saved drawing defaults. Pin the ordering.
void AnnotationCanvasTest::selectionAnnouncedBeforeStyleSeeding()
{
    TestAnnotationCanvas canvas;
    canvas.setWidth(200);
    canvas.setHeight(200);
    QImage image(200, 200, QImage::Format_ARGB32_Premultiplied);
    image.fill(Qt::white);
    canvas.setImage(image);

    // A filled red 4px rectangle, then move the live pen away from its style so
    // selecting it must actually re-seed a different width and colour.
    canvas.setTool(AnnotationCanvas::Rect);
    canvas.setShapeFillEnabled(true);
    canvas.setStrokeColor(Qt::red);
    canvas.setStrokeWidth(4);
    drag(canvas, QPointF(50, 50), QPointF(150, 150));
    canvas.clearAnnotSelection(); // a drawn rect stays selected; style edits would hit it
    canvas.setStrokeColor(Qt::blue);
    canvas.setStrokeWidth(12);

    canvas.setTool(AnnotationCanvas::EditShapes);

    // Record the emission order across the selection signal and the style NOTIFYs.
    QStringList order;
    QObject::connect(&canvas, &AnnotationCanvas::selectedAnnotChanged,
                     &canvas, [&] { order << QStringLiteral("selection"); });
    QObject::connect(&canvas, &AnnotationCanvas::strokeWidthChanged,
                     &canvas, [&] { order << QStringLiteral("width"); });
    QObject::connect(&canvas, &AnnotationCanvas::strokeColorChanged,
                     &canvas, [&] { order << QStringLiteral("color"); });

    canvas.selectAnnotAt(100, 100);

    QVERIFY(canvas.hasAnnotSelection());
    QVERIFY2(order.contains(QStringLiteral("width")),
             "the seeding setters must have fired (pen 12 -> shape 4)");
    QVERIFY2(!order.isEmpty() && order.first() == QStringLiteral("selection"),
             "selectAnnot must emit selectedAnnotChanged before the style NOTIFYs");
}

void AnnotationCanvasTest::editShapesSelectMoveDelete()
{
    TestAnnotationCanvas canvas;
    canvas.setWidth(200);
    canvas.setHeight(200);
    QImage image(200, 200, QImage::Format_ARGB32_Premultiplied);
    image.fill(Qt::white);
    canvas.setImage(image);

    // Draw a filled rectangle (50,50)-(150,150) with the Rect tool.
    canvas.setTool(AnnotationCanvas::Rect);
    canvas.setShapeFillEnabled(true);
    QMouseEvent p1(QEvent::MouseButtonPress, QPointF(50, 50), QPointF(50, 50),
                   Qt::LeftButton, Qt::LeftButton, Qt::NoModifier);
    canvas.mousePressEvent(&p1);
    QMouseEvent m1(QEvent::MouseMove, QPointF(150, 150), QPointF(150, 150),
                   Qt::NoButton, Qt::LeftButton, Qt::NoModifier);
    canvas.mouseMoveEvent(&m1);
    QMouseEvent r1(QEvent::MouseButtonRelease, QPointF(150, 150), QPointF(150, 150),
                   Qt::LeftButton, Qt::NoButton, Qt::NoModifier);
    canvas.mouseReleaseEvent(&r1);
    QCOMPARE(canvas.annotCount(), 1);

    // Edit tool: click inside selects it.
    canvas.setTool(AnnotationCanvas::EditShapes);
    canvas.selectAnnotAt(100, 100);
    QVERIFY(canvas.hasAnnotSelection());
    QCOMPARE(canvas.selectedAnnotTool(), int(AnnotationCanvas::Rect));

    // Drag from inside the shape moves it right by 20 px.
    QMouseEvent p2(QEvent::MouseButtonPress, QPointF(100, 100), QPointF(100, 100),
                   Qt::LeftButton, Qt::LeftButton, Qt::NoModifier);
    canvas.mousePressEvent(&p2);
    QMouseEvent m2(QEvent::MouseMove, QPointF(120, 100), QPointF(120, 100),
                   Qt::NoButton, Qt::LeftButton, Qt::NoModifier);
    canvas.mouseMoveEvent(&m2);
    QMouseEvent r2(QEvent::MouseButtonRelease, QPointF(120, 100), QPointF(120, 100),
                   Qt::LeftButton, Qt::NoButton, Qt::NoModifier);
    canvas.mouseReleaseEvent(&r2);
    // The shape's left edge (was 50) should have moved toward 70; sample a
    // pixel that is now inside but was outside the original rect.
    QVERIFY2(canvas.rendered().pixelColor(165, 100).lightness() < 250,
             "the moved rectangle should cover pixels past its original right edge");

    // Delete removes it; undo brings it back.
    canvas.removeSelectedAnnot();
    QCOMPARE(canvas.annotCount(), 0);
    canvas.undo();
    QCOMPARE(canvas.annotCount(), 1);
}

// Direct manipulation WITHOUT the Edit tool: with the Rect tool still active,
// a plain click on a placed shape selects it, dragging its body moves it,
// dragging empty space draws a NEW shape, and a click on empty deselects.
void AnnotationCanvasTest::drawToolClickSelectsAndMoves()
{
    TestAnnotationCanvas canvas;
    canvas.setWidth(200);
    canvas.setHeight(200);
    QImage image(200, 200, QImage::Format_ARGB32_Premultiplied);
    image.fill(Qt::white);
    canvas.setImage(image);

    canvas.setTool(AnnotationCanvas::Rect);
    canvas.setShapeFillEnabled(true);
    drag(canvas, QPointF(50, 50), QPointF(150, 150));
    QCOMPARE(canvas.annotCount(), 1);

    // Still the Rect tool: click inside the shape → selected.
    click(canvas, QPointF(100, 100));
    QVERIFY2(canvas.hasAnnotSelection(), "click with the Rect tool must select the shape");
    QCOMPARE(canvas.selectedAnnotTool(), int(AnnotationCanvas::Rect));

    // Drag the selected body → moves (no new shape drawn).
    drag(canvas, QPointF(100, 100), QPointF(120, 100));
    QCOMPARE(canvas.annotCount(), 1);
    QVERIFY2(canvas.rendered().pixelColor(165, 100).lightness() < 250,
             "dragging the selected shape's body must move it, not draw a new one");

    // Drag on empty space → draws a second shape.
    drag(canvas, QPointF(10, 160), QPointF(40, 190));
    QCOMPARE(canvas.annotCount(), 2);

    // Click empty space → deselects.
    click(canvas, QPointF(5, 5));
    QVERIFY(!canvas.hasAnnotSelection());

    // UNFILLED rect: clicking its INTERIOR (not the outline) must select too —
    // that is where users click, only the border actually paints.
    canvas.undo(); // drop shape 2
    canvas.undo(); // undo the body move
    canvas.undo(); // drop shape 1
    QCOMPARE(canvas.annotCount(), 0);
    canvas.setShapeFillEnabled(false);
    drag(canvas, QPointF(50, 50), QPointF(150, 150));
    QCOMPARE(canvas.annotCount(), 1);
    click(canvas, QPointF(100, 100)); // dead center, far from the outline
    QVERIFY2(canvas.hasAnnotSelection(),
             "clicking the interior of an unfilled rect must select it");
    drag(canvas, QPointF(100, 100), QPointF(130, 100));
    QCOMPARE(canvas.annotCount(), 1); // moved, not drawn over
}

// A rectangle a drag just placed stays selected and carries a rotation grip on a
// stalk above its top edge. Dragging that grip turns the shape, and everything
// downstream must follow: the render, the hit test, and rotateSelectedAnnot()
// (the Developer-pane / smoke-test entry point). Falsified by hit-testing in
// un-rotated space - the shape would paint turned but only select where it used
// to be.
void AnnotationCanvasTest::rotateGripTurnsShapeAndHitTest()
{
    TestAnnotationCanvas canvas;
    canvas.setWidth(300);
    canvas.setHeight(300);
    QImage image(300, 300, QImage::Format_ARGB32_Premultiplied);
    image.fill(Qt::white);
    canvas.setImage(image);

    canvas.setTool(AnnotationCanvas::Rect);
    canvas.setShapeFillEnabled(true);
    canvas.setShapeFillColor(Qt::black);
    canvas.setStrokeColor(Qt::black);

    drag(canvas, QPointF(60, 120), QPointF(240, 180)); // 180x60 about (150,150)
    QCOMPARE(canvas.annotCount(), 1);
    QVERIFY2(canvas.hasAnnotSelection(),
             "a drawn rectangle must stay selected, so its grip is usable at once");

    // The grip sits 32 image px above the top-centre handle (renderScale is 1
    // here); dragging it level with the centre is a quarter turn.
    drag(canvas, QPointF(150, 88), QPointF(240, 150));
    QCOMPARE(canvas.annotCount(), 1); // the grip drag must not draw a new shape

    QVERIFY2(canvas.rendered().pixelColor(150, 220).lightness() < 80,
             "the turned rectangle must paint over its new, rotated area");
    QVERIFY2(canvas.rendered().pixelColor(230, 150).lightness() > 200,
             "and must no longer paint the area it turned out of");

    canvas.selectAnnotAt(150, 220);
    QVERIFY2(canvas.hasAnnotSelection(), "the hit test must follow the rotation");
    canvas.selectAnnotAt(230, 150);
    QVERIFY2(!canvas.hasAnnotSelection(), "and must miss where the shape no longer is");

    canvas.selectAnnotAt(150, 220);
    canvas.rotateSelectedAnnot(-90);
    canvas.selectAnnotAt(230, 150);
    QVERIFY2(canvas.hasAnnotSelection(), "rotateSelectedAnnot must turn the shape back");
}

void AnnotationCanvasTest::captureOnReleaseConfirms()
{
    TestAnnotationCanvas canvas;
    canvas.setWidth(100);
    canvas.setHeight(100);
    QImage image(100, 100, QImage::Format_ARGB32_Premultiplied);
    image.fill(Qt::white);
    canvas.setImage(image);
    canvas.setSelectionMode(true);
    canvas.setConfirmOnRelease(true);

    QSignalSpy confirmed(&canvas, &AnnotationCanvas::selectionConfirmed);

    // Releasing a selection drag confirms exactly once.
    drag(canvas, QPointF(10, 10), QPointF(80, 60));
    QVERIFY(canvas.hasSelection());
    QCOMPARE(confirmed.count(), 1);

    // Toggle off: a fresh drag (outside the old rect) selects but never confirms.
    canvas.setConfirmOnRelease(false);
    drag(canvas, QPointF(85, 80), QPointF(95, 95));
    QVERIFY(canvas.hasSelection());
    QCOMPARE(confirmed.count(), 1);
}

// A fractional drag (1.5x screen, editor zoom) used to save a file 1 px bigger
// than the rounded W x H readout: the crop takes toAlignedRect().
void AnnotationCanvasTest::selectionSnapsToWholePixels()
{
    TestAnnotationCanvas canvas;
    canvas.setWidth(100);
    canvas.setHeight(100);
    QImage image(100, 100, QImage::Format_ARGB32_Premultiplied);
    image.fill(Qt::white);
    canvas.setImage(image);
    canvas.setSelectionMode(true);

    drag(canvas, QPointF(10.4, 10.4), QPointF(40.3, 30.3));
    QCOMPARE(canvas.selectionRect(), QRectF(10, 10, 30, 20));
    QCOMPARE(canvas.renderedSelection().size(), QSize(30, 20));
}

// OCR selection is letter-granular, but exported highlight/redaction must be
// one continuous bar per text line and undo as a single user action.
// The Measure ruler: a plain drag places a measurement, each remembers its own
// mode (distance line / size box), several are retained at once, and Ctrl+C's
// copy text lists every one in the requested format. Falsified by dropping the
// per-annot mode flag (a size box would report as a distance).
void AnnotationCanvasTest::measureRulerModesAndCopy()
{
    TestAnnotationCanvas canvas;
    canvas.setWidth(300);
    canvas.setHeight(200);
    QImage image(300, 200, QImage::Format_ARGB32_Premultiplied);
    image.fill(Qt::white);
    canvas.setImage(image);
    canvas.setTool(AnnotationCanvas::Measure);

    // Distance mode: a 200px horizontal line, placed by a plain drag.
    canvas.setMeasureMode(0);
    drag(canvas, {20, 40}, {220, 40});
    QCOMPARE(canvas.annotCount(), 1);
    QCOMPARE(canvas.measuresText(QStringLiteral("readable")), QStringLiteral("200 px"));
    QCOMPARE(canvas.measuresText(QStringLiteral("plain")), QStringLiteral("200"));

    // Size mode: a 200×60 box — a second retained measurement with its own mode.
    canvas.setMeasureMode(1);
    drag(canvas, {20, 40}, {220, 100});
    QCOMPARE(canvas.annotCount(), 2);
    const QString readable = canvas.measuresText(QStringLiteral("readable"));
    QCOMPARE(readable.section('\n', 0, 0), QStringLiteral("200 px"));      // first stays a distance
    QCOMPARE(readable.section('\n', 1, 1), QStringLiteral("200 × 60"));    // second is a size box
    QCOMPARE(canvas.measuresText(QStringLiteral("css")).section('\n', 1, 1),
             QStringLiteral("width: 200px; height: 60px"));

    // Restyling a selected size box keeps it a size box: the mode lives in the
    // same field a fill toggle writes for real shapes.
    canvas.setTool(AnnotationCanvas::EditShapes);
    canvas.selectAnnotAt(120, 70);
    QVERIFY(canvas.hasAnnotSelection());
    canvas.setStrokeColor(QColor(30, 200, 40));
    QCOMPARE(canvas.measuresText(QStringLiteral("readable")).section('\n', 1, 1),
             QStringLiteral("200 × 60"));
}

// Auto-redact blacks out the findings and NOTHING else. Two matches on one
// text line must stay two bars: the batch groups a run per text line, so without
// the index-gap break they would merge into a single bar swallowing the
// untouched word between them, which on a real screenshot silently destroys
// content the user never asked to hide. An uncovered finding leaves the export
// and comes back with undo; a second run adds nothing it already covers.
void AnnotationCanvasTest::autoRedactCoversFindingsAndToggles()
{
    TestAnnotationCanvas canvas;
    canvas.setWidth(200);
    canvas.setHeight(60);
    QImage image(200, 60, QImage::Format_ARGB32_Premultiplied);
    image.fill(Qt::white);
    canvas.setImage(image);

    // "a@b.co z c@d.eu" on one line: two e-mails with a plain word between
    // them. Glyph i sits at x = 10 + i*12, so the gap word is at 82..92.
    const QStringList glyphs{QStringLiteral("a"), QStringLiteral("@"), QStringLiteral("b"),
                             QStringLiteral("."), QStringLiteral("c"), QStringLiteral("o"),
                             QStringLiteral("z"),
                             QStringLiteral("c"), QStringLiteral("@"), QStringLiteral("d"),
                             QStringLiteral("."), QStringLiteral("e"), QStringLiteral("u")};
    QVector<OcrWord> words;
    for (int i = 0; i < glyphs.size(); ++i) {
        OcrWord w;
        w.rect = QRect(10 + i * 12, 20, 10, 18);
        w.text = glyphs.at(i);
        w.line = 0;
        w.confidence = 100.f;
        w.spaceBefore = (i == 6 || i == 7); // " z" and " c@d.eu"
        words.append(w);
    }
    canvas.setOcrMode(true);
    QCOMPARE(canvas.autoRedact(), 0); // no words yet: nothing, no crash
    canvas.setOcrWords(words);

    // No selection is made: that is the whole point of auto-redaction.
    QVERIFY(!canvas.hasOcrSelection());
    QCOMPARE(canvas.autoRedact(), 2);
    QCOMPARE(canvas.annotCount(), 2); // one bar per match, NOT one per line

    QImage out = canvas.rendered();
    QCOMPARE(out.size(), image.size());
    QCOMPARE(out.pixelColor(15, 29), QColor(Qt::black));
    QCOMPARE(out.pixelColor(99, 29), QColor(Qt::black));
    QCOMPARE(out.pixelColor(87, 29), QColor(Qt::white));
    // The bar reaches past the 20..38 glyph band and the first glyph's left
    // edge at 10 (descenders and overhangs a tight OCR box cut off), by a
    // fifth of the band's height and no further.
    QCOMPARE(out.pixelColor(15, 17), QColor(Qt::black));
    QCOMPARE(out.pixelColor(15, 40), QColor(Qt::black));
    QCOMPARE(out.pixelColor(8, 29), QColor(Qt::black));
    QCOMPARE(out.pixelColor(15, 12), QColor(Qt::white));
    QCOMPARE(out.pixelColor(15, 45), QColor(Qt::white));
    QCOMPARE(out.pixelColor(3, 29), QColor(Qt::white));

    QVariantList found = canvas.redactions();
    QCOMPARE(found.size(), 2);
    QCOMPARE(found[0].toMap().value("kind").toString(), QStringLiteral("email"));
    QCOMPARE(found[0].toMap().value("text").toString(), QStringLiteral("a@b.co"));
    QCOMPARE(found[1].toMap().value("text").toString(), QStringLiteral("c@d.eu"));
    QVERIFY(found[0].toMap().value("covered").toBool());

    // Already covered: a second run must not stack a second bar.
    QCOMPARE(canvas.autoRedact(), 0);
    QCOMPARE(canvas.annotCount(), 2);

    // Uncover the first: gone from the export, still listed, the other stays.
    const int g0 = found[0].toMap().value("group").toInt();
    canvas.setRedactionCovered(g0, false);
    out = canvas.rendered();
    QCOMPARE(out.pixelColor(15, 29), QColor(Qt::white));
    QCOMPARE(out.pixelColor(99, 29), QColor(Qt::black));
    found = canvas.redactions();
    QCOMPARE(found.size(), 2);
    QVERIFY(!found[0].toMap().value("covered").toBool());
    // An uncovered finding still counts as found: no second bar on a re-run.
    QCOMPARE(canvas.autoRedact(), 0);
    QCOMPARE(canvas.annotCount(), 2);

    canvas.undo(); // the toggle
    QCOMPARE(canvas.rendered().pixelColor(15, 29), QColor(Qt::black));
    canvas.undo(); // the whole batch is one step
    QCOMPARE(canvas.annotCount(), 0);
    QVERIFY(canvas.redactions().isEmpty());
    canvas.redo();
    QCOMPARE(canvas.annotCount(), 2);

    // A bar deleted by hand is not "already covered": the next run puts it back.
    canvas.selectAnnotIndex(0);
    canvas.removeSelectedAnnot();
    QCOMPARE(canvas.annotCount(), 1);
    out = canvas.rendered();
    QVERIFY(out.pixelColor(15, 29) == QColor(Qt::white) || out.pixelColor(99, 29) == QColor(Qt::white));
    QCOMPARE(canvas.autoRedact(), 1);
    QCOMPARE(canvas.annotCount(), 2);
    out = canvas.rendered();
    QCOMPARE(out.pixelColor(15, 29), QColor(Qt::black));
    QCOMPARE(out.pixelColor(99, 29), QColor(Qt::black));
}

// Auto-redact's scan leaves OCR mode once the words are in, so a click or
// Ctrl+A acts on the shapes while the review stays open. Its kinds keep
// working from the kept words, and the words stop counting once the picture
// they were read from is gone (rotated here), and count again after undo.
void AnnotationCanvasTest::autoRedactWordsOutliveTheScan()
{
    TestAnnotationCanvas canvas;
    canvas.setWidth(200);
    canvas.setHeight(60);
    QImage image(200, 60, QImage::Format_ARGB32_Premultiplied);
    image.fill(Qt::white);
    canvas.setImage(image);
    const QString glyphs = QStringLiteral("a@b.cozc@d.eu");
    QVector<OcrWord> words;
    for (int i = 0; i < glyphs.size(); ++i)
        words.append({QRect(10 + i * 12, 20, 10, 18), QString(glyphs.at(i)), 0, 100.f, i == 6 || i == 7});
    canvas.setOcrMode(true);
    canvas.setOcrWords(words);
    canvas.leaveOcrModeKeepingWords();

    QVERIFY(!canvas.ocrMode());
    QVERIFY(canvas.hasOcrWords());
    QCOMPARE(canvas.sensitiveCounts().value(QStringLiteral("email")).toInt(), 2);
    QCOMPARE(canvas.autoRedact({QStringLiteral("email")}), 2);
    QCOMPARE(canvas.annotCount(), 2);

    canvas.selectAnnotAt(15, 29);
    QCOMPARE(canvas.selectedCount(), 1);
    canvas.selectAllAnnots();
    QCOMPARE(canvas.selectedCount(), 2);
    QCOMPARE(canvas.redactions().size(), 2);
    QCOMPARE(canvas.sensitiveCounts().value(QStringLiteral("email")).toInt(), 2);
    QCOMPARE(canvas.removeRedactions(QStringLiteral("email")), 2);
    QCOMPARE(canvas.autoRedact({QStringLiteral("email")}), 2);

    canvas.rotateImage(true);
    QVERIFY(!canvas.hasOcrWords());
    QVERIFY(canvas.sensitiveCounts().isEmpty());
    QCOMPARE(canvas.autoRedact(), 0);
    canvas.undo();
    QVERIFY(canvas.hasOcrWords());
}

// Bars grow past their line, so on lines 2 px apart the IP bar reaches into
// the e-mail line below. That must not count the e-mail as already covered.
void AnnotationCanvasTest::autoRedactTightLinesStayApart()
{
    TestAnnotationCanvas canvas;
    canvas.setWidth(200);
    canvas.setHeight(80);
    QImage image(200, 80, QImage::Format_ARGB32_Premultiplied);
    image.fill(Qt::white);
    canvas.setImage(image);
    const QString lines[] = {QStringLiteral("10.0.0.1"), QStringLiteral("a@b.co")};
    QVector<OcrWord> words;
    for (int l = 0; l < 2; ++l)
        for (int i = 0; i < lines[l].size(); ++i)
            words.append({QRect(10 + i * 12, 20 + l * 20, 10, 18), QString(lines[l].at(i)), l, 100.f, false});
    canvas.setOcrMode(true);
    canvas.setOcrWords(words);
    QCOMPARE(canvas.autoRedact({QStringLiteral("ip")}), 1);
    QCOMPARE(canvas.autoRedact({QStringLiteral("email")}), 1);
    QCOMPARE(canvas.redactions().size(), 2);
}

// Tesseract reports two table columns as one text line. The canvas splits it at
// the wide gap, and the detector must see that split too: "12345" and "6789"
// joined by one space read as a nine-digit phone number nobody wrote.
void AnnotationCanvasTest::autoRedactStopsAtAColumnGap()
{
    TestAnnotationCanvas canvas;
    canvas.setWidth(600);
    canvas.setHeight(60);
    QImage image(600, 60, QImage::Format_ARGB32_Premultiplied);
    image.fill(Qt::white);
    canvas.setImage(image);

    const QString left = QStringLiteral("12345");
    const QString right = QStringLiteral("6789");
    QVector<OcrWord> words;
    auto add = [&](const QString &run, int x0) {
        for (int i = 0; i < run.size(); ++i) {
            OcrWord w;
            w.rect = QRect(x0 + i * 12, 20, 10, 18);
            w.text = run.mid(i, 1);
            w.line = 0;
            w.confidence = 100.f;
            w.spaceBefore = (i == 0 && x0 > 10);
            words.append(w);
        }
    };
    add(left, 10);
    add(right, 400);
    canvas.setOcrMode(true);
    canvas.setOcrWords(words);
    QCOMPARE(canvas.autoRedact(), 0);
    QCOMPARE(canvas.annotCount(), 0);

    // The same digits one word space apart are one number.
    words.clear();
    add(left, 10);
    add(right, 82);
    canvas.setOcrWords(words);
    QCOMPARE(canvas.autoRedact(), 1);
}

void AnnotationCanvasTest::sensitiveTextFindsWhatToCover()
{
    // Each input lists what must be covered, as "kind:text", in order.
    const QList<QPair<QString, QStringList>> cases{
        {QStringLiteral("mail me: jan.kowalski@example.com now"),
         {QStringLiteral("email:jan.kowalski@example.com")}},
        {QStringLiteral("server 192.168.1.20 and 10.0.0.1/24"),
         {QStringLiteral("ip:192.168.1.20"), QStringLiteral("ip:10.0.0.1/24")}},
        // As OCR reads them: a misread digit past 255, a space split off.
        {QStringLiteral("89.193.132.262 and 166 .66.122.127"),
         {QStringLiteral("ip:89.193.132.262"), QStringLiteral("ip:166 .66.122.127")}},
        {QStringLiteral("build 1.2.3.4.5"), {}},
        {QStringLiteral("link fe80::1ff:fe23:4567:890a up"), {QStringLiteral("ip:fe80::1ff:fe23:4567:890a")}},
        {QStringLiteral("at 12:30:05 and 2026-11-09 01:46:37"), {}},
        {QStringLiteral("ether aa:bb:cc:dd:ee:ff"), {QStringLiteral("mac:aa:bb:cc:dd:ee:ff")}},
        {QStringLiteral("card 4111 1111 1111 1111"), {QStringLiteral("card:4111 1111 1111 1111")}},
        // Fails Luhn: still covered, as a long number.
        {QStringLiteral("card 4111 1111 1111 1112"), {QStringLiteral("number:4111 1111 1111 1112")}},
        {QStringLiteral("IBAN PL61 1090 1014 0000 0712 1981 2874"),
         {QStringLiteral("iban:PL61 1090 1014 0000 0712 1981 2874")}},
        // A currency after it is not part of the number.
        {QStringLiteral("IBAN PL61 1090 1014 0000 0712 1981 2874 PLN"),
         {QStringLiteral("iban:PL61 1090 1014 0000 0712 1981 2874")}},
        // A Polish account number written without the country code: all 26
        // digits, never only the card-length start of it.
        {QStringLiteral("nr 61 1090 1014 0000 0712 1981 2874"),
         {QStringLiteral("number:61 1090 1014 0000 0712 1981 2874")}},
        {QStringLiteral("call +48 123 456 789"), {QStringLiteral("number:+48 123 456 789")}},
        {QStringLiteral("code 1234 5678"), {}},
        {QStringLiteral("password: hunter22"), {QStringLiteral("secret:hunter22")}},
        {QStringLiteral("https://bob:s3cret@host.example/x"), {QStringLiteral("secret:s3cret")}},
        {QStringLiteral("token ghp_abcdefghijklmnopqrstuvwxyz0123456789"),
         {QStringLiteral("secret:ghp_abcdefghijklmnopqrstuvwxyz0123456789")}},
        {QStringLiteral("commit 3f2a9c1e5b7d4f6a8c0e2b4d6f8a0c2e4b6d8f0a"), {}},
        {QStringLiteral("key AbCdEf0123456789GhIjKlMnOpQrStUv"),
         {QStringLiteral("secret:AbCdEf0123456789GhIjKlMnOpQrStUv")}},
        // Unlabeled generator passwords, the first as both OCR models read
        // Bitwarden's generator (the box is the icon beside it).
        {QStringLiteral("&r^K58W&41j#0Fz7mqtBN63# \u53e3"),
         {QStringLiteral("secret:&r^K58W&41j#0Fz7mqtBN63#")}},
        {QStringLiteral("Xk3mP9qLw2Rt7v"), {QStringLiteral("secret:Xk3mP9qLw2Rt7v")}},
        {QStringLiteral("pin q7#Rt2!vL9@x ok"), {QStringLiteral("secret:q7#Rt2!vL9@x")}},
        // The same password as Tesseract reads it, split at a misread glyph:
        // the piece joins it, the button beside it does not.
        {QStringLiteral("&rK58W&41j20Fz7 MqtBN63= Copy"),
         {QStringLiteral("secret:&rK58W&41j20Fz7 MqtBN63=")}},
        {QStringLiteral("(copied) &rK5 8W&41j20Fz7MqtBN63="),
         {QStringLiteral("secret:&rK5 8W&41j20Fz7MqtBN63=")}},
        // Ordinary tokens of the same length stay visible.
        {QStringLiteral("Ctrl+Shift+F12 m_ocrWordsBaseKey AppContext2 iPhone15Pro --lang=en-US"), {}},
        {QStringLiteral("2026-11-15T23:16:22 x86_64-linux-gnu v1.2.3-beta4 qt6-qtbase-devel"), {}},
        {QStringLiteral("/home/dean/Projects/unisic IMG_20240512_1234.jpg unisic-0.8.10-x86_64.AppImage"), {}},
        {QStringLiteral("color \"#C8ACD6\", A-Z a-z 0-9 !@#$%^&*"), {}},
    };
    for (const auto &c : cases) {
        QStringList got;
        for (const SensitiveMatch &m : findSensitiveText(c.first))
            got << m.kind + QLatin1Char(':') + c.first.mid(m.start, m.length);
        QCOMPARE(got, c.second);
    }
}

// Tesseract joins a heading and the buttons at the far end of a toolbar into
// one text line. The box drawn around it, a click on it and a bar over it
// must stop at the text, not span the empty space between.
void AnnotationCanvasTest::ocrLineSplitsAtWideGap()
{
    TestAnnotationCanvas canvas;
    canvas.setWidth(400);
    canvas.setHeight(60);
    QImage image(400, 60, QImage::Format_ARGB32_Premultiplied);
    image.fill(Qt::white);
    canvas.setImage(image);
    // "ab cd" at the left (a normal word space), "xy" at the far right.
    QVector<OcrWord> words;
    const int xs[] = {10, 22, 40, 52, 330, 342};
    const char *ts[] = {"a", "b", "c", "d", "x", "y"};
    for (int i = 0; i < 6; ++i)
        words.append({QRect(xs[i], 20, 10, 18), QString::fromLatin1(ts[i]), 0, 100.f, i == 2 || i == 4});
    canvas.setOcrMode(true);
    canvas.setOcrWords(words);
    canvas.ocrSelectAll();
    // Copying keeps it one line of text.
    QCOMPARE(canvas.ocrSelectedText(), QStringLiteral("ab cd xy"));
    QVERIFY(canvas.redactOcrSelection(false));
    QCOMPARE(canvas.annotCount(), 2); // "ab cd" and "xy", not one bar across
    const QImage out = canvas.rendered();
    QCOMPARE(out.pixelColor(45, 29), QColor(Qt::black)); // the word space stays covered
    QCOMPARE(out.pixelColor(200, 29), QColor(Qt::white));
    QCOMPARE(out.pixelColor(335, 29), QColor(Qt::black));
}

void AnnotationCanvasTest::ocrSelectionCreatesLineBatchedAnnotations()
{
    TestAnnotationCanvas canvas;
    canvas.setWidth(160);
    canvas.setHeight(100);
    QImage image(160, 100, QImage::Format_ARGB32_Premultiplied);
    image.fill(Qt::white);
    // Give each glyph box detail for blur/pixelate to alter; a flat white base
    // would correctly render a redaction as identical white pixels.
    {
        QPainter painter(&image);
        painter.fillRect(QRect(11, 14, 2, 12), Qt::black);
        painter.fillRect(QRect(23, 14, 2, 12), Qt::black);
        painter.fillRect(QRect(11, 50, 2, 12), Qt::black);
        painter.fillRect(QRect(23, 50, 2, 12), Qt::black);
    }
    canvas.setImage(image);
    const QVector<OcrWord> words{
        {QRect(10, 12, 10, 18), QStringLiteral("A"), 0, 100.f, false},
        {QRect(22, 12, 10, 18), QStringLiteral("B"), 0, 100.f, false},
        {QRect(10, 48, 10, 18), QStringLiteral("C"), 1, 100.f, false},
        {QRect(22, 48, 10, 18), QStringLiteral("D"), 1, 100.f, false},
    };
    // Each OCR action (highlight/redact) turns the transient selection into
    // permanent marks and LEAVES OCR mode, so re-enter + reselect before each
    // one — exactly what the UI does for a fresh selection.
    const auto reselect = [&] {
        canvas.setOcrMode(true);
        canvas.setOcrWords(words);
        canvas.ocrSelectAll();
    };

    reselect();
    QVERIFY(canvas.highlightOcrSelection());
    QCOMPARE(canvas.annotCount(), 2); // one bar for each OCR line, not glyph
    canvas.undo();
    QCOMPARE(canvas.annotCount(), 0); // the whole batch is one undo step
    canvas.redo();
    QCOMPARE(canvas.annotCount(), 2);

    reselect();
    QVERIFY(canvas.redactOcrSelection(false));
    QCOMPARE(canvas.annotCount(), 4);
    reselect();
    QVERIFY(canvas.redactOcrSelection(true));
    QCOMPARE(canvas.annotCount(), 6);
    QVERIFY(canvas.rendered() != image);
}

// Windows-Snipping-style text selection: a drag selects a CHARACTER-precise
// caret range constrained to the line under the cursor (not the whole line, not
// a nearest-glyph guess across the whole image); a bare click selects the whole
// line; a click away from text keeps the current pick.
void AnnotationCanvasTest::ocrCaretSelectionIsCharacterPrecise()
{
    TestAnnotationCanvas canvas;
    canvas.setWidth(160);
    canvas.setHeight(100);
    QImage image(160, 100, QImage::Format_ARGB32_Premultiplied);
    image.fill(Qt::white);
    canvas.setImage(image);
    // Two lines, two glyphs each; B and D start a word (spaceBefore) so a copied
    // range keeps its spacing.
    const QVector<OcrWord> words{
        {QRect(10, 12, 10, 18), QStringLiteral("A"), 0, 100.f, false},
        {QRect(22, 12, 10, 18), QStringLiteral("B"), 0, 100.f, true},
        {QRect(10, 48, 10, 18), QStringLiteral("C"), 1, 100.f, false},
        {QRect(22, 48, 10, 18), QStringLiteral("D"), 1, 100.f, true},
    };
    canvas.setOcrMode(true);
    canvas.setOcrWords(words);

    // Drag ending between the two glyphs of line 0 selects ONLY the first glyph.
    drag(canvas, QPointF(6, 21), QPointF(21, 21));
    QVERIFY(canvas.hasOcrSelection());
    QCOMPARE(canvas.ocrSelectedText(), QStringLiteral("A"));

    // Dragging past the last glyph takes the whole line (with the word space).
    drag(canvas, QPointF(6, 21), QPointF(60, 21));
    QCOMPARE(canvas.ocrSelectedText(), QStringLiteral("A B"));

    // A cross-line drag keeps reading order and a newline between lines.
    drag(canvas, QPointF(6, 21), QPointF(60, 57));
    QCOMPARE(canvas.ocrSelectedText(), QStringLiteral("A B\nC D"));

    // A bare click selects the whole line under the cursor.
    click(canvas, QPointF(15, 21));
    QCOMPARE(canvas.ocrSelectedText(), QStringLiteral("A B"));

    // A click far from any text must NOT wipe a careful selection.
    click(canvas, QPointF(140, 92));
    QCOMPARE(canvas.ocrSelectedText(), QStringLiteral("A B"));
}

// The text-mode highlighter is a PEN: a freehand swipe over text snaps to the
// glyph lines it crosses, and each band takes that LINE's own text height (like
// a PDF highlighter) — never a fixed size or the stroke's bounding box.
void AnnotationCanvasTest::textHighlightPenSnapsToLineTextHeight()
{
    TestAnnotationCanvas canvas;
    canvas.setWidth(200);
    canvas.setHeight(160);
    QImage image(200, 160, QImage::Format_ARGB32_Premultiplied);
    image.fill(Qt::white);
    canvas.setImage(image);

    // Two lines of DIFFERENT text heights: line 0 is 16px tall, line 1 is 28px.
    canvas.setGlyphBoxes({
        {QRect(20, 50, 20, 16), QStringLiteral("a"), 0, 100.f, false},
        {QRect(40, 50, 20, 16), QStringLiteral("b"), 0, 100.f, false},
        {QRect(60, 50, 20, 16), QStringLiteral("c"), 0, 100.f, false},
        {QRect(80, 50, 20, 16), QStringLiteral("d"), 0, 100.f, false},
        {QRect(20, 100, 20, 28), QStringLiteral("e"), 1, 100.f, false},
        {QRect(40, 100, 20, 28), QStringLiteral("f"), 1, 100.f, false},
        {QRect(60, 100, 20, 28), QStringLiteral("g"), 1, 100.f, false},
        {QRect(80, 100, 20, 28), QStringLiteral("h"), 1, 100.f, false},
    });
    canvas.setTool(AnnotationCanvas::Highlight);
    canvas.setHighlightMode(AnnotationCanvas::HlText);
    canvas.setStrokeColor(QColor(255, 234, 112)); // yellow marker
    canvas.setStrokeWidth(8);

    // Swipe the pen across line 0 only (through the glyphs' vertical middle).
    drag(canvas, QPointF(25, 58), QPointF(95, 58));
    QCOMPARE(canvas.annotCount(), 1); // ONE band for the swiped line, not per glyph

    const QImage r1 = canvas.rendered();
    // Multiply of yellow over white leaves a low blue channel; white stays 255.
    QVERIFY2(r1.pixelColor(60, 58).blue() < 200, "the swiped text line must be highlighted");
    // 6px above the 16px text (y=44 < 50): a text-sized band stops at the glyph
    // top, so this pixel must stay white. A fixed/oversized box would bleed here.
    QVERIFY2(r1.pixelColor(60, 44).blue() > 240, "band must not extend above the text height");
    QVERIFY2(r1.pixelColor(60, 112).blue() > 240, "an un-swiped line must stay untouched");

    // Swipe the taller line 1. Its band must reach the full 28px text height.
    drag(canvas, QPointF(25, 112), QPointF(95, 112));
    QCOMPARE(canvas.annotCount(), 2);
    const QImage r2 = canvas.rendered();
    QVERIFY2(r2.pixelColor(60, 120).blue() < 200, "the second swiped line must be highlighted");
    // y=125 is inside the 28px line (100..128) but would be BELOW a 16px band —
    // proves the band is sized to this line's own, taller, text.
    QVERIFY2(r2.pixelColor(60, 125).blue() < 200,
             "the band must hug the taller line's full text height");
}

void AnnotationCanvasTest::pasteClipboardCreatesTextAndImage()
{
    TestAnnotationCanvas canvas;
    canvas.setWidth(200);
    canvas.setHeight(120);
    QImage image(200, 120, QImage::Format_ARGB32_Premultiplied);
    image.fill(Qt::white);
    canvas.setImage(image);

    QGuiApplication::clipboard()->setText(QStringLiteral("paste"));
    QVERIFY(canvas.pasteClipboard(20, 20));
    QCOMPARE(canvas.annotCount(), 1);

    QImage stamp(24, 16, QImage::Format_ARGB32_Premultiplied);
    stamp.fill(Qt::black);
    QGuiApplication::clipboard()->setImage(stamp);
    QVERIFY(canvas.pasteClipboard(100, 60));
    QCOMPARE(canvas.annotCount(), 2);
    QVERIFY(canvas.rendered() != image);
}

void AnnotationCanvasTest::watermarkStampsAndPreservesBaseDimensions()
{
    QImage base(300, 180, QImage::Format_ARGB32_Premultiplied);
    base.fill(Qt::black);
    const QImage stamped = UnisicImageEffects::watermarkText(
        base, QStringLiteral("Unisic"), 100, QStringLiteral("bottom-right"),
        QStringLiteral("single"));
    QCOMPARE(stamped.size(), base.size());
    QVERIFY(stamped != base);
    QCOMPARE(UnisicImageEffects::watermarkText(base, {}, 80, QStringLiteral("bottom-right"),
                                               QStringLiteral("single")), base);

    QImage logo(80, 40, QImage::Format_ARGB32_Premultiplied);
    logo.fill(Qt::transparent);
    {
        QPainter painter(&logo);
        painter.fillRect(QRect(5, 5, 70, 30), Qt::white);
    }
    const QImage logoStamped = UnisicImageEffects::watermarkImage(
        base, logo, 65, QStringLiteral("top-left"), QStringLiteral("single"));
    QCOMPARE(logoStamped.size(), base.size());
    QVERIFY(logoStamped != base);
    QCOMPARE(UnisicImageEffects::watermarkImage(base, {}, 65, QStringLiteral("top-left"),
                                                QStringLiteral("single")), base);
}

// Counts opaque pixels: the only way to tell "covers the whole capture" from
// "put one mark in a corner" without pinning an exact rendering.
static int markedPixels(const QImage &stamped, const QImage &base)
{
    int n = 0;
    for (int y = 0; y < base.height(); ++y)
        for (int x = 0; x < base.width(); ++x)
            if (stamped.pixel(x, y) != base.pixel(x, y))
                ++n;
    return n;
}

void AnnotationCanvasTest::watermarkSizeScalesTheStamp()
{
    QImage base(400, 260, QImage::Format_ARGB32_Premultiplied);
    base.fill(Qt::black);
    const QString text = QStringLiteral("Unisic");

    auto stamped = [&](const QString &pattern, int scale) {
        return UnisicImageEffects::watermarkText(base, text, 100,
                                                 QStringLiteral("bottom-right"),
                                                 pattern, scale);
    };

    for (const QString &pattern : { QStringLiteral("single"), QStringLiteral("tile"),
                                    QStringLiteral("diagonal"), QStringLiteral("corners"),
                                    QStringLiteral("band") }) {
        const QImage small = stamped(pattern, 50);
        const QImage normal = stamped(pattern, 100);
        const QImage large = stamped(pattern, 200);
        QCOMPARE(small.size(), base.size());
        QCOMPARE(large.size(), base.size());
        const int a = markedPixels(small, base);
        const int b = markedPixels(normal, base);
        const int c = markedPixels(large, base);
        if (pattern == QLatin1String("tile") || pattern == QLatin1String("diagonal")) {
            // Measured, not assumed: the two tiling patterns are the ones whose
            // covered AREA does not follow the size setting. tile() steps by a
            // fixed multiple of the stamp, so a stamp twice as wide is laid down
            // a quarter as often and the ink cancels out; what is left is
            // clipping at the edges (and, for the diagonal one, the rotation
            // deciding how much of each edge stamp falls off the picture), which
            // moves the count either way and by however much the font in use
            // makes it. It went up here and down on a build image with different
            // fonts (7987/6430/5823), so the direction is not a property of the
            // code. What must hold is that the size setting reaches it at all.
            QVERIFY(a > 0 && b > 0 && c > 0);
            QVERIFY(small != normal && normal != large);
            continue;
        }
        QVERIFY2(a < b && b < c,
                 qPrintable(QStringLiteral("%1: %2 / %3 / %4").arg(pattern)
                                .arg(a).arg(b).arg(c)));
    }

    // 100 must be bit-for-bit the pattern's own size: the setting was added
    // after the fact and must not move any existing user's watermark.
    QCOMPARE(stamped(QStringLiteral("tile"), 100),
             UnisicImageEffects::watermarkText(base, text, 100,
                                               QStringLiteral("bottom-right"),
                                               QStringLiteral("tile")));

    // A hand-edited config cannot ask for a stamp that is not an image: absurd
    // values clamp instead of allocating, and the capture keeps its size. The
    // ink assertion is what caught the clamp floor being 4 px: that renders as
    // literally nothing on a font set with no real font (an Arch build chroot,
    // where this test failed while passing on a desktop), so the floor is 8.
    for (int scale : { -500, 0, 1, 100000 }) {
        const QImage out = stamped(QStringLiteral("band"), scale);
        QCOMPARE(out.size(), base.size());
        QVERIFY2(markedPixels(out, base) > 0, qPrintable(QString::number(scale)));
    }

    // The same for a logo, which is scaled from a file rather than laid out.
    QImage logo(40, 20, QImage::Format_ARGB32_Premultiplied);
    logo.fill(Qt::white);
    const QImage smallLogo = UnisicImageEffects::watermarkImage(
        base, logo, 100, QStringLiteral("top-left"), QStringLiteral("single"), 50);
    const QImage bigLogo = UnisicImageEffects::watermarkImage(
        base, logo, 100, QStringLiteral("top-left"), QStringLiteral("single"), 200);
    QCOMPARE(bigLogo.size(), base.size());
    QVERIFY(markedPixels(bigLogo, base) > markedPixels(smallLogo, base));
}

void AnnotationCanvasTest::mockCaptureCarriesLightAndDarkAreas()
{
    const QSize want(440, 260);
    const QImage mock = UnisicImageEffects::mockCapture(want);
    QCOMPARE(mock.size(), want);

    // A degenerate or absurd request from a QML binding must still produce a
    // picture: the preview element would otherwise show a broken-image icon.
    QVERIFY(!UnisicImageEffects::mockCapture(QSize(0, 0)).isNull());
    QVERIFY(!UnisicImageEffects::mockCapture(QSize(-5, 100000)).isNull());

    // The whole reason this is not a flat fill: opacity and size decide whether
    // a mark survives over light content or over dark, so both have to be here
    // in quantity. A tenth of the frame each is a floor, not a target.
    int light = 0;
    int dark = 0;
    for (int y = 0; y < mock.height(); ++y) {
        for (int x = 0; x < mock.width(); ++x) {
            const int l = QColor(mock.pixel(x, y)).lightness();
            if (l > 200)
                ++light;
            else if (l < 60)
                ++dark;
        }
    }
    const int total = mock.width() * mock.height();
    QVERIFY2(light > total / 10 && dark > total / 10,
             qPrintable(QStringLiteral("light %1 dark %2 of %3").arg(light).arg(dark).arg(total)));

    // And a tiled mark has to land on both halves, not just the light one.
    const QImage stamped = UnisicImageEffects::watermarkText(
        mock, QStringLiteral("Unisic"), 100, QStringLiteral("center"),
        QStringLiteral("tile"));
    const QRect top(0, 0, mock.width(), mock.height() / 2);
    const QRect bottom(0, mock.height() / 2, mock.width(), mock.height() - mock.height() / 2);
    QVERIFY(markedPixels(stamped.copy(top), mock.copy(top)) > 0);
    QVERIFY(markedPixels(stamped.copy(bottom), mock.copy(bottom)) > 0);
}

void AnnotationCanvasTest::watermarkPatternsCoverTheirOwnArea()
{
    QImage base(400, 260, QImage::Format_ARGB32_Premultiplied);
    base.fill(Qt::black);
    const QString text = QStringLiteral("Unisic");

    // Every preset must actually mark the picture and must not resize it - a
    // watermark that silently changed the capture's dimensions would break the
    // editor, the thumbnail and every consumer downstream of it.
    QMap<QString, int> painted;
    for (const QString &pattern : { QStringLiteral("single"), QStringLiteral("tile"),
                                    QStringLiteral("diagonal"), QStringLiteral("corners"),
                                    QStringLiteral("band") }) {
        const QImage out = UnisicImageEffects::watermarkText(base, text, 100,
                                                             QStringLiteral("bottom-right"),
                                                             pattern);
        QCOMPARE(out.size(), base.size());
        const int n = markedPixels(out, base);
        QVERIFY2(n > 0, qPrintable(pattern));
        painted.insert(pattern, n);
    }
    // The whole point of the tiled presets: far more of the picture is covered
    // than one stamp covers, so cropping the mark out is not a corner snip.
    QVERIFY2(painted[QStringLiteral("tile")] > 3 * painted[QStringLiteral("single")],
             qPrintable(QStringLiteral("tile %1 vs single %2")
                            .arg(painted[QStringLiteral("tile")])
                            .arg(painted[QStringLiteral("single")])));
    QVERIFY(painted[QStringLiteral("diagonal")] > 3 * painted[QStringLiteral("single")]);
    // Four corners is four of the same stamp, so it lands near four times one -
    // generous bounds, since the corner stamp is sized differently on purpose.
    QVERIFY(painted[QStringLiteral("corners")] > painted[QStringLiteral("single")]);
    // An unknown pattern (a hand-edited config) must fall back to one stamp
    // rather than to nothing at all.
    const QImage odd = UnisicImageEffects::watermarkText(base, text, 100,
                                                         QStringLiteral("bottom-right"),
                                                         QStringLiteral("nonsense"));
    QCOMPARE(markedPixels(odd, base), painted[QStringLiteral("single")]);

    // Opacity 0 stays a no-op for every pattern, and so does empty text.
    for (const QString &pattern : { QStringLiteral("tile"), QStringLiteral("band") }) {
        QCOMPARE(UnisicImageEffects::watermarkText(base, text, 0,
                                                   QStringLiteral("center"), pattern), base);
        QCOMPARE(UnisicImageEffects::watermarkText(base, QStringLiteral("   "), 100,
                                                   QStringLiteral("center"), pattern), base);
    }

    // A logo tiles the same way, and a tiny logo must not turn into an
    // unbounded number of blits.
    QImage logo(24, 12, QImage::Format_ARGB32_Premultiplied);
    logo.fill(Qt::white);
    const QImage tiledLogo = UnisicImageEffects::watermarkImage(
        base, logo, 100, QStringLiteral("center"), QStringLiteral("diagonal"));
    QCOMPARE(tiledLogo.size(), base.size());
    QVERIFY(markedPixels(tiledLogo, base) > 0);
}

void AnnotationCanvasTest::calloutRendersTailAndCanBeSelected()
{
    TestAnnotationCanvas canvas;
    canvas.setWidth(220);
    canvas.setHeight(160);
    QImage base(220, 160, QImage::Format_ARGB32_Premultiplied);
    base.fill(Qt::white);
    canvas.setImage(base);
    canvas.setTool(AnnotationCanvas::Callout);
    canvas.setStrokeColor(Qt::black);
    canvas.setShapeFillColor(Qt::black);
    canvas.setShapeFillEnabled(true);
    drag(canvas, QPointF(30, 20), QPointF(180, 100));

    QCOMPARE(canvas.annotCount(), 1);
    const QImage out = canvas.rendered();
    QVERIFY(out != base);
    QVERIFY2(out.pixelColor(38, 110).lightness() < 80,
             "the callout tail must extend below its dragged rectangle");

    canvas.setTool(AnnotationCanvas::EditShapes);
    click(canvas, QPointF(38, 110));
    QVERIFY2(canvas.hasAnnotSelection(), "the callout tail must be selectable");
}

void AnnotationCanvasTest::calloutCarriesItsOwnText()
{
    TestAnnotationCanvas canvas;
    canvas.setWidth(220);
    canvas.setHeight(160);
    QImage base(220, 160, QImage::Format_ARGB32_Premultiplied);
    base.fill(Qt::white);
    canvas.setImage(base);
    canvas.setTool(AnnotationCanvas::Callout);
    canvas.setStrokeColor(Qt::black);

    QSignalSpy editRequested(&canvas, &AnnotationCanvas::textEditRequested);
    drag(canvas, QPointF(20, 20), QPointF(200, 110));
    QCOMPARE(canvas.annotCount(), 1);
    QCOMPARE(editRequested.count(), 1);
    QVERIFY2(canvas.hasAnnotSelection(),
             "commitTextEdit writes into the SELECTED annotation - drawing a "
             "callout must leave it selected or the typed text goes nowhere");

    const QImage empty = canvas.rendered();
    canvas.commitTextEdit(QStringLiteral("Hello"));
    const QImage typed = canvas.rendered();
    QVERIFY2(typed != empty, "the callout must render its own text");
    QCOMPARE(canvas.annotCount(), 1);

    // Escaping out of the editor (empty string) leaves the bubble standing -
    // unlike a Text annotation, which is nothing without its string.
    canvas.commitTextEdit(QString());
    QCOMPARE(canvas.annotCount(), 1);
    QCOMPARE(canvas.rendered(), empty);
}

void AnnotationCanvasTest::calloutClickPlacesAndFitsItsText()
{
    TestAnnotationCanvas canvas;
    canvas.setWidth(400);
    canvas.setHeight(300);
    QImage base(400, 300, QImage::Format_ARGB32_Premultiplied);
    base.fill(Qt::white);
    canvas.setImage(base);
    canvas.setTool(AnnotationCanvas::Callout);
    canvas.setStrokeColor(Qt::black);

    // A CLICK, not a drag: no rectangle to size by hand.
    QSignalSpy editRequested(&canvas, &AnnotationCanvas::textEditRequested);
    click(canvas, QPointF(120, 220));
    QCOMPARE(canvas.annotCount(), 1);
    QCOMPARE(editRequested.count(), 1);
    QVERIFY(canvas.hasAnnotSelection());
    // The editor is asked to open over the bubble's writable area, not at its
    // corner, so what is typed appears where it will be painted.
    const QList<QVariant> args = editRequested.takeFirst();
    QVERIFY2(!canvas.textEditRect().isEmpty(),
             "a callout must hand QML the area its text will occupy");
    QVERIFY(args.at(1).toReal() < 220.0); // the bubble sits above the click

    // The bubble the click put down is small; the text is what gives it a size.
    canvas.selectAnnotAt(200, 60);
    QVERIFY2(!canvas.hasAnnotSelection(),
             "the default bubble must not already reach this high");
    canvas.selectAnnotAt(200, 170); // back onto the bubble itself
    QVERIFY(canvas.hasAnnotSelection());
    canvas.commitTextEdit(QStringLiteral(
        "This note is long enough that the bubble has to grow around it "
        "instead of grinding its own letters down to nothing."));
    QCOMPARE(canvas.annotCount(), 1);
    canvas.selectAnnotAt(200, 60);
    QVERIFY2(canvas.hasAnnotSelection(),
             "the bubble must grow upwards around its text, keeping its tail "
             "on what it was aimed at");
}

void AnnotationCanvasTest::calloutGrowsWhileTyping()
{
    TestAnnotationCanvas canvas;
    canvas.setWidth(400);
    canvas.setHeight(300);
    QImage base(400, 300, QImage::Format_ARGB32_Premultiplied);
    base.fill(Qt::white);
    canvas.setImage(base);
    canvas.setTool(AnnotationCanvas::Callout);
    canvas.setStrokeColor(Qt::black);

    click(canvas, QPointF(120, 220));
    QCOMPARE(canvas.annotCount(), 1);
    const QRectF box = canvas.textEditRect();
    QVERIFY(!box.isEmpty());
    const QImage placed = canvas.rendered();

    // Keystroke by keystroke, the way QML feeds it: the bubble has to be its
    // final size by the last letter, not by the commit.
    const QString line = QStringLiteral(
        "This note is long enough that the bubble has to grow around it "
        "instead of grinding its own letters down to nothing.");
    for (int i = 1; i < line.size(); i += 7)
        canvas.previewCalloutText(line.left(i));
    canvas.previewCalloutText(line);
    QVERIFY2(canvas.textEditRect().height() > box.height(),
             "the bubble must grow while typing, not at commit");
    canvas.selectAnnotAt(200, 60);
    QVERIFY2(canvas.hasAnnotSelection(),
             "the grown bubble must be on the canvas before anything is committed");

    // Escape: the words go, the bubble stays as it was placed - and the whole
    // typing run costs exactly one undo entry, which the cancel takes back.
    canvas.cancelTextEdit();
    QCOMPARE(canvas.rendered(), placed);
    QVERIFY(canvas.canUndo());
    canvas.undo();
    QCOMPARE(canvas.annotCount(), 0);
    QVERIFY2(!canvas.canUndo(),
             "typing must leave one undo entry at most, and cancelling none");
}

void AnnotationCanvasTest::calloutTypingUndoRestoresOldText()
{
    if (!haveFonts())
        QSKIP("no font installed: callout text draws nothing");
    TestAnnotationCanvas canvas;
    canvas.setWidth(220);
    canvas.setHeight(160);
    QImage base(220, 160, QImage::Format_ARGB32_Premultiplied);
    base.fill(Qt::white);
    canvas.setImage(base);
    canvas.setTool(AnnotationCanvas::Callout);
    canvas.setStrokeColor(Qt::black);
    drag(canvas, QPointF(20, 20), QPointF(200, 110));
    QCOMPARE(canvas.annotCount(), 1);
    canvas.commitTextEdit(QStringLiteral("Old"));
    const QImage old = canvas.rendered();

    // The snapshot taken at the first keystroke must keep "Old", not follow the typing.
    canvas.previewCalloutText(QStringLiteral("New"));
    QVERIFY(canvas.rendered() != old);
    canvas.undo();
    QCOMPARE(canvas.rendered(), old);
}

void AnnotationCanvasTest::staleTextEditDoesNotTouchUndo()
{
    TestAnnotationCanvas canvas;
    canvas.setWidth(220);
    canvas.setHeight(160);
    QImage base(220, 160, QImage::Format_ARGB32_Premultiplied);
    base.fill(Qt::white);
    canvas.setImage(base);
    canvas.setTool(AnnotationCanvas::Callout);
    canvas.setStrokeColor(Qt::black);
    drag(canvas, QPointF(20, 20), QPointF(200, 110));
    canvas.commitTextEdit(QStringLiteral("Old"));
    canvas.previewCalloutText(QStringLiteral("New"));
    canvas.undo(); // drops the selection and the live edit with it
    QVERIFY(canvas.canUndo());
    const QImage before = canvas.rendered();

    canvas.cancelTextEdit();
    QVERIFY2(canvas.canUndo(), "a stale cancel must not pop an unrelated undo entry");
    QCOMPARE(canvas.rendered(), before);
}

void AnnotationCanvasTest::arrowAndMeasureRenderAndCanBeSelected()
{
    QImage base(240, 160, QImage::Format_ARGB32_Premultiplied);
    base.fill(Qt::white);

    TestAnnotationCanvas arrow;
    arrow.setWidth(240);
    arrow.setHeight(160);
    arrow.setImage(base);
    arrow.setTool(AnnotationCanvas::Arrow);
    arrow.setStrokeColor(Qt::black);
    arrow.setStrokeWidth(5);
    drag(arrow, QPointF(20, 30), QPointF(200, 30));
    arrow.setTool(AnnotationCanvas::EditShapes);
    arrow.selectAnnotAt(100, 30);
    const QImage filledHead = arrow.rendered();
    arrow.setArrowHeadStyle(1);
    QVERIFY2(arrow.rendered() != filledHead,
             "the selected arrow's head style must be editable");
    arrow.undo();
    QCOMPARE(arrow.rendered(), filledHead);

    TestAnnotationCanvas measure;
    measure.setWidth(240);
    measure.setHeight(160);
    measure.setImage(base);
    measure.setTool(AnnotationCanvas::Measure);
    measure.setStrokeColor(Qt::black);
    measure.setStrokeWidth(4);
    drag(measure, QPointF(20, 100), QPointF(200, 100));
    QCOMPARE(measure.annotCount(), 1);
    QVERIFY(measure.rendered() != base);
    measure.setTool(AnnotationCanvas::EditShapes);
    click(measure, QPointF(60, 100));
    QVERIFY2(measure.hasAnnotSelection(), "the measure shaft must be selectable");
}

void AnnotationCanvasTest::shiftSnapsLineAngleAndRectangleRatio()
{
    TestAnnotationCanvas line;
    line.setWidth(100);
    line.setHeight(100);
    QImage base(100, 100, QImage::Format_ARGB32_Premultiplied);
    base.fill(Qt::white);
    line.setImage(base);
    line.setTool(AnnotationCanvas::Line);
    line.setStrokeColor(Qt::black);
    line.setStrokeWidth(4);
    QMouseEvent press(QEvent::MouseButtonPress, QPointF(10, 10), QPointF(10, 10),
                      Qt::LeftButton, Qt::LeftButton, Qt::NoModifier);
    QMouseEvent move(QEvent::MouseMove, QPointF(50, 25), QPointF(50, 25),
                     Qt::NoButton, Qt::LeftButton, Qt::ShiftModifier);
    QMouseEvent release(QEvent::MouseButtonRelease, QPointF(50, 25), QPointF(50, 25),
                        Qt::LeftButton, Qt::NoButton, Qt::ShiftModifier);
    line.mousePressEvent(&press);
    line.mouseMoveEvent(&move);
    line.mouseReleaseEvent(&release);
    QVERIFY2(line.rendered().pixelColor(44, 10).lightness() < 80,
             "Shift must constrain a line to the nearest 45-degree angle");

    TestAnnotationCanvas rect;
    rect.setWidth(100);
    rect.setHeight(100);
    rect.setImage(base);
    rect.setTool(AnnotationCanvas::Rect);
    rect.setStrokeColor(Qt::black);
    rect.setStrokeWidth(4);
    rect.mousePressEvent(&press);
    rect.mouseMoveEvent(&move);
    rect.mouseReleaseEvent(&release);
    QVERIFY2(rect.rendered().pixelColor(48, 48).lightness() < 80,
             "Shift must constrain a rectangle to a square ratio");
}

// The magnifier drag picks a SOURCE region; the placed annotation is a loupe —
// a 2x copy centred on the source. The off-centre probe sits inside the
// MAGNIFIED marker but outside the source marker, so it fails on a 1:1 copy.
// Moving the loupe must keep showing the same source pixels.
void AnnotationCanvasTest::magnifyPlacesCentredTwoXLoupe()
{
    TestAnnotationCanvas canvas;
    canvas.setWidth(200);
    canvas.setHeight(200);
    QImage image(200, 200, QImage::Format_ARGB32_Premultiplied);
    image.fill(Qt::white);
    {
        QPainter p(&image);
        p.fillRect(QRect(66, 66, 8, 8), QColor(220, 30, 40)); // marker at the source centre
    }
    canvas.setImage(image);
    canvas.setTool(AnnotationCanvas::Magnify);

    drag(canvas, QPointF(50, 50), QPointF(90, 90)); // source = 40x40 centred on (70,70)
    QCOMPARE(canvas.annotCount(), 1);
    QImage out = canvas.rendered();
    const auto isMarker = [](const QColor &c) { return c.red() > 150 && c.green() < 120; };
    QVERIFY2(isMarker(out.pixelColor(70, 70)),
             "the loupe must be centred on the source (marker at the shared centre)");
    QVERIFY2(isMarker(out.pixelColor(76, 70)),
             "the loupe must magnify 2x (point inside the magnified marker only)");

    // Move the loupe away: the source stays anchored, so the magnified marker
    // travels with the loupe and the original marker resurfaces beneath it.
    canvas.setTool(AnnotationCanvas::EditShapes);
    canvas.selectAnnotAt(70, 70);
    QVERIFY(canvas.hasAnnotSelection());
    canvas.nudgeSelectedAnnot(80, 80);
    out = canvas.rendered();
    QVERIFY2(isMarker(out.pixelColor(150, 150)),
             "a moved loupe must keep showing the same source pixels");
    QVERIFY2(isMarker(out.pixelColor(70, 70)),
             "the original marker must resurface once the loupe moves away");
}

// Spotlight: one shared dim with every spotlight cut out of it. Two holes do
// not darken each other, an ellipse leaves its rectangle's corners dimmed (and
// keeps doing so after a colour pick routes style to the selected spotlight),
// and an arrow pointing into a hole is painted above the dim, not under it.
void AnnotationCanvasTest::spotlightDimsOutsideSharedHoles()
{
    TestAnnotationCanvas canvas;
    canvas.setWidth(200);
    canvas.setHeight(200);
    QImage image(200, 200, QImage::Format_ARGB32_Premultiplied);
    image.fill(Qt::white);
    canvas.setImage(image);
    canvas.setTool(AnnotationCanvas::Spotlight);

    drag(canvas, QPointF(20, 20), QPointF(80, 80));
    QCOMPARE(canvas.annotCount(), 1);
    canvas.setSpotlightShape(1);
    drag(canvas, QPointF(100, 100), QPointF(180, 180));
    QCOMPARE(canvas.annotCount(), 2);
    canvas.setTool(AnnotationCanvas::EditShapes);
    canvas.selectAnnotAt(140, 140);
    QVERIFY(canvas.hasAnnotSelection());
    canvas.setStrokeColor(QColor(30, 200, 40)); // routed to the selected ellipse

    canvas.setTool(AnnotationCanvas::Arrow);
    canvas.setStrokeColor(QColor(220, 30, 40));
    drag(canvas, QPointF(150, 40), QPointF(50, 50));

    const QImage out = canvas.rendered();
    const auto lit = [&out](int x, int y) { return out.pixelColor(x, y).lightness() > 240; };
    QVERIFY2(!lit(10, 10) && !lit(190, 10), "outside every hole the picture is dimmed");
    QVERIFY2(lit(30, 70), "the rectangle hole stays undimmed");
    QVERIFY2(lit(140, 140), "a second hole is not darkened by the first spotlight");
    QVERIFY2(!lit(104, 104),
             "an ellipse hole keeps its rectangle corners dimmed, also after a colour pick");
    const QColor shaft = out.pixelColor(110, 44); // outside both holes
    QVERIFY2(shaft.red() > 180 && shaft.green() < 80,
             "an arrow is drawn above the dim at full strength, not under it");
}

// Whole-picture transforms: a red marker in the top-left corner lands where
// each transform says, a drawn shape turns with the picture (baked in), each is
// one undo step, and a scale outside the caps changes nothing.
void AnnotationCanvasTest::rotateFlipScaleWholeImage()
{
    TestAnnotationCanvas canvas;
    canvas.setWidth(300);
    canvas.setHeight(200);
    QImage image(300, 200, QImage::Format_ARGB32_Premultiplied);
    image.fill(Qt::white);
    for (int y = 0; y < 10; ++y)
        for (int x = 0; x < 10; ++x)
            image.setPixelColor(x, y, Qt::red);
    canvas.setImage(image);
    canvas.setTool(AnnotationCanvas::Rect);
    canvas.setStrokeColor(QColor(20, 40, 230));
    drag(canvas, QPointF(100, 100), QPointF(140, 140));
    QCOMPARE(canvas.annotCount(), 1);

    const auto red = [](const QImage &img, int x, int y) {
        const QColor c = img.pixelColor(x, y);
        return c.red() > 200 && c.green() < 60 && c.blue() < 60;
    };
    const auto blue = [](const QImage &img, int x, int y) {
        const QColor c = img.pixelColor(x, y);
        return c.blue() > 180 && c.red() < 90;
    };

    // Clockwise: (x, y) goes to (h - 1 - y, x).
    canvas.rotateImage(true);
    QCOMPARE(canvas.imageSize(), QSize(200, 300));
    QCOMPARE(canvas.annotCount(), 0);
    QImage out = canvas.rendered();
    QVERIFY2(red(out, 195, 5), "the top-left marker is top-right after a clockwise turn");
    QVERIFY2(blue(out, 79, 100), "the rectangle's left edge turned with the picture");
    canvas.undo();
    QCOMPARE(canvas.imageSize(), QSize(300, 200));
    QCOMPARE(canvas.annotCount(), 1);

    canvas.rotateImage(false);
    QCOMPARE(canvas.imageSize(), QSize(200, 300));
    QVERIFY2(red(canvas.rendered(), 5, 295), "counter-clockwise puts it bottom-left");
    canvas.undo();

    canvas.flipImage(true);
    out = canvas.rendered();
    QVERIFY2(red(out, 295, 5) && !red(out, 5, 5), "a horizontal flip mirrors left and right");
    canvas.undo();
    canvas.flipImage(false);
    out = canvas.rendered();
    QVERIFY2(red(out, 5, 195) && !red(out, 5, 5), "a vertical flip mirrors top and bottom");
    canvas.undo();

    QVERIFY(canvas.scaleImage(150, 100));
    QCOMPARE(canvas.imageSize(), QSize(150, 100));
    QVERIFY2(red(canvas.rendered(), 2, 2), "the marker shrinks with the picture");
    canvas.undo();
    QVERIFY(!canvas.scaleImage(0, 10));
    QVERIFY(!canvas.scaleImage(16385, 10));
    QVERIFY(!canvas.scaleImage(16384, 16384)); // 268 MP, over the pixel cap
    QCOMPARE(canvas.imageSize(), QSize(300, 200));
    QCOMPARE(canvas.annotCount(), 1);
}

// Cut out: the drag's longer side picks the axis, the strip is previewed while
// dragging and removed on release with the two sides joined, annotations are
// baked first, an empty or whole-picture strip is refused, undo restores.
void AnnotationCanvasTest::cutOutRemovesStripAndJoins()
{
    TestAnnotationCanvas canvas;
    canvas.setWidth(200);
    canvas.setHeight(200);
    QImage image(200, 200, QImage::Format_ARGB32_Premultiplied);
    image.fill(Qt::white);
    {
        QPainter p(&image);
        p.fillRect(QRect(0, 100, 200, 20), Qt::red);
        p.fillRect(QRect(150, 0, 10, 200), Qt::blue);
    }
    canvas.setImage(image);
    canvas.setTool(AnnotationCanvas::Rect);
    drag(canvas, QPointF(10, 10), QPointF(40, 40));
    QCOMPARE(canvas.annotCount(), 1);

    canvas.setTool(AnnotationCanvas::CutOut);
    QMouseEvent press(QEvent::MouseButtonPress, QPointF(50, 100), QPointF(50, 100),
                      Qt::LeftButton, Qt::LeftButton, Qt::NoModifier);
    canvas.mousePressEvent(&press);
    QMouseEvent move(QEvent::MouseMove, QPointF(55, 120), QPointF(55, 120),
                     Qt::NoButton, Qt::LeftButton, Qt::NoModifier);
    canvas.mouseMoveEvent(&move);
    const QImage preview = canvas.rendered();
    QVERIFY2(preview.pixelColor(190, 110).red() < 200, "the rows strip is dimmed while dragging");
    QVERIFY2(preview.pixelColor(190, 60).lightness() > 240, "outside the strip stays as it was");
    QMouseEvent release(QEvent::MouseButtonRelease, QPointF(55, 120), QPointF(55, 120),
                        Qt::LeftButton, Qt::NoButton, Qt::NoModifier);
    canvas.mouseReleaseEvent(&release);
    QCOMPARE(canvas.imageSize(), QSize(200, 180));
    QCOMPARE(canvas.annotCount(), 0);
    const auto colour = [&canvas](int x, int y) { return canvas.rendered().pixelColor(x, y); };
    QVERIFY2(colour(5, 100).lightness() > 240, "the rows below the strip moved up into its place");
    QVERIFY2(colour(155, 100).blue() > 200, "the column outside the cut is intact");

    QVERIFY(canvas.cutOut(true, 160, 150)); // reversed bounds are the same strip
    QCOMPARE(canvas.imageSize(), QSize(190, 180));
    QVERIFY2(colour(155, 50).lightness() > 240, "the blue columns are gone");

    QVERIFY(!canvas.cutOut(false, 0, 180));
    QVERIFY(!canvas.cutOut(true, 20, 20));
    QVERIFY(!canvas.cutOut(true, -50, 400));
    QCOMPARE(canvas.imageSize(), QSize(190, 180));

    canvas.undo();
    QCOMPARE(canvas.imageSize(), QSize(200, 180));
    canvas.undo();
    QCOMPARE(canvas.imageSize(), QSize(200, 200));
    QCOMPARE(canvas.annotCount(), 1);
}

// The Sticker tool: a click on empty space stamps the pointer with its tip on
// the click, a click on a placed sticker selects it instead of stamping, a drag
// fits the sticker into the dragged box, and a picture file goes in as a
// PastedImage (a file that does not decode changes nothing). The emoji path is
// fed a plain letter: a test machine need not have a colour emoji font.
void AnnotationCanvasTest::stickersStampDragAndInsertFile()
{
    TestAnnotationCanvas canvas;
    canvas.setWidth(300);
    canvas.setHeight(300);
    QImage image(300, 300, QImage::Format_ARGB32_Premultiplied);
    image.fill(Qt::white);
    canvas.setImage(image);
    const auto darkIn = [&canvas](const QRect &r) {
        const QImage out = canvas.rendered();
        int n = 0;
        for (int y = r.top(); y <= r.bottom(); ++y)
            for (int x = r.left(); x <= r.right(); ++x)
                n += out.pixelColor(x, y).lightness() < 100;
        return n;
    };

    canvas.setTool(AnnotationCanvas::Sticker);
    QCOMPARE(canvas.sticker(), QStringLiteral("pointer"));
    click(canvas, QPointF(50, 50));
    QCOMPARE(canvas.annotCount(), 1);
    QVERIFY2(darkIn(QRect(50, 50, 18, 26)) > 20, "the pointer outline is drawn below-right of its tip");
    QCOMPARE(darkIn(QRect(20, 20, 28, 28)), 0);
    click(canvas, QPointF(54, 62));
    QCOMPARE(canvas.annotCount(), 1);
    QCOMPARE(canvas.selectedAnnotTool(), int(AnnotationCanvas::PastedImage));
    click(canvas, QPointF(200, 50));
    QCOMPARE(canvas.annotCount(), 2);
    QCOMPARE(canvas.selectedAnnotTool(), -1);

    canvas.setSticker(QStringLiteral("A"));
    drag(canvas, QPointF(150, 150), QPointF(250, 200));
    QCOMPARE(canvas.annotCount(), 3);
    if (haveFonts())
        QVERIFY2(darkIn(QRect(150, 150, 101, 51)) > 100, "the letter fills the dragged box");
    QCOMPARE(darkIn(QRect(150, 202, 101, 60)), 0);
    click(canvas, QPointF(200, 175));
    QCOMPARE(canvas.selectedAnnotTool(), int(AnnotationCanvas::PastedImage));

    QTemporaryDir dir;
    QVERIFY(dir.isValid());
    QImage red(40, 30, QImage::Format_RGB32);
    red.fill(Qt::red);
    const QString path = dir.filePath(QStringLiteral("red.png"));
    QVERIFY(red.save(path));
    QVERIFY(canvas.insertImageFile(path, 100, 250));
    QCOMPARE(canvas.annotCount(), 4);
    QCOMPARE(canvas.rendered().pixelColor(100, 250), QColor(Qt::red));
    QVERIFY(!canvas.insertImageFile(dir.filePath(QStringLiteral("missing.png")), 100, 250));
    QCOMPARE(canvas.annotCount(), 4);

    for (int i = 4; i > 0; --i) {
        canvas.undo();
        QCOMPARE(canvas.annotCount(), i - 1);
    }
}

// An emoji sticker with a bundled Twemoji file is drawn from that file
// (named by its code points, the U+FE0F presentation selector dropped), so it
// looks the same on every machine; one without a file has no art and falls
// back to the font.
void AnnotationCanvasTest::stickerArtComesFromBundledFiles()
{
    TestAnnotationCanvas canvas;
    QCOMPARE(canvas.stickerArt(QStringLiteral("\U0001F44D")), QStringLiteral("qrc:/stickers/1f44d.svg"));
    QCOMPARE(canvas.stickerArt(QStringLiteral("\u26A0\uFE0F")), QStringLiteral("qrc:/stickers/26a0.svg"));
    QCOMPARE(canvas.stickerArt(QStringLiteral("A")), QString());
    QCOMPARE(canvas.stickerArt(QStringLiteral("pointer")), QString());

    canvas.setWidth(300);
    canvas.setHeight(300);
    QImage image(300, 300, QImage::Format_ARGB32_Premultiplied);
    image.fill(Qt::white);
    canvas.setImage(image);
    canvas.setTool(AnnotationCanvas::Sticker);
    canvas.setSticker(QStringLiteral("\U0001F44D"));
    drag(canvas, QPointF(50, 50), QPointF(250, 250));
    QCOMPARE(canvas.annotCount(), 1);
    const QImage out = canvas.rendered();
    int yellow = 0;
    for (int y = 50; y <= 250; ++y)
        for (int x = 50; x <= 250; ++x) {
            const QColor c = out.pixelColor(x, y);
            yellow += qAbs(c.red() - 0xff) < 8 && qAbs(c.green() - 0xdb) < 8 && qAbs(c.blue() - 0x5e) < 8;
        }
    QVERIFY2(yellow > 5000, qPrintable(QStringLiteral("Twemoji yellow pixels: %1").arg(yellow)));
}

// The sticker library is every Twemoji emoji: each one in the catalogue, and
// each of its five skin tones, has a bundled file that draws something, a
// U+200D sequence included whichever way Twemoji spelled its U+FE0F; every
// one has a name, and the search words hold the UI language's and English.
void AnnotationCanvasTest::stickerCatalogDrawsEveryEmoji()
{
    TestAnnotationCanvas canvas;
    const QVariantMap c = canvas.stickerCatalog(QStringLiteral("pl"));
    const QStringList emoji = c.value(QStringLiteral("emoji")).toStringList();
    const QVariantList tones = c.value(QStringLiteral("tones")).toList();
    const QStringList names = c.value(QStringLiteral("names")).toStringList();
    const QStringList search = c.value(QStringLiteral("search")).toStringList();
    QCOMPARE(c.value(QStringLiteral("groups")).toStringList().size(), 9);
    QVERIFY2(emoji.size() > 1900, qPrintable(QString::number(emoji.size())));
    QCOMPARE(tones.size(), emoji.size());
    QCOMPARE(names.size(), emoji.size());
    QCOMPARE(search.size(), emoji.size());

    QStringList all = emoji;
    int toned = 0;
    for (const QVariant &t : tones)
        if (t.isValid()) {
            QCOMPARE(t.toStringList().size(), 5);
            all << t.toStringList();
            ++toned;
        }
    QVERIFY(toned > 300);
    QStringList broken;
    for (const QString &e : std::as_const(all)) {
        const QString art = canvas.stickerArt(e);
        QImageReader reader(art.mid(3));   // "qrc:/x" -> ":/x"
        reader.setScaledSize(QSize(16, 16));
        const QImage img = reader.read();
        bool drawn = false;
        for (int y = 0; y < img.height() && !drawn; ++y)
            for (int x = 0; x < img.width() && !drawn; ++x)
                drawn = qAlpha(img.pixel(x, y)) > 0;
        if (!drawn)
            broken << e;
    }
    QVERIFY2(broken.isEmpty(), qPrintable(broken.join(u' ')));
    for (int i = 0; i < names.size(); ++i)
        QVERIFY2(!names.at(i).isEmpty(), qPrintable(emoji.at(i)));

    const QString rainbow = QStringLiteral("\U0001F3F3\uFE0F\u200D\U0001F308");
    const QString eyeBubble = QStringLiteral("\U0001F441\uFE0F\u200D\U0001F5E8\uFE0F");
    QCOMPARE(canvas.stickerArt(rainbow), QStringLiteral("qrc:/stickers/1f3f3-fe0f-200d-1f308.svg"));
    QCOMPARE(canvas.stickerArt(eyeBubble), QStringLiteral("qrc:/stickers/1f441-200d-1f5e8.svg"));
    QVERIFY(emoji.contains(eyeBubble));
    const int cat = emoji.indexOf(QStringLiteral("\U0001F408"));   // cat
    QVERIFY(cat >= 0);
    QVERIFY2(search.at(cat).contains(QStringLiteral("kot")), qPrintable(search.at(cat)));
    QVERIFY2(search.at(cat).contains(QStringLiteral("cat")), qPrintable(search.at(cat)));
    // English holds its own words once; an unknown language reads as English.
    const QVariantMap xx = canvas.stickerCatalog(QStringLiteral("xx"));
    QCOMPARE(xx.value(QStringLiteral("names")).toStringList().at(cat), QStringLiteral("cat"));
    QVERIFY(!xx.value(QStringLiteral("search")).toStringList().at(cat).contains(QStringLiteral("kot")));
}

// The region-overlay pixel loupe: appears only once the pointer hovers in
// selection mode, sits offset from the cursor and flips away from item edges
// (never covering the aimed-at pixels), zooms one integer step per scroll notch
// inside its 5–16 range, collapses when scrolled out below the minimum (and
// revives on scroll up), follows the pointer during a selection drag, and never
// leaks into the exported render.
void AnnotationCanvasTest::pixelLoupeFollowsHoverAndZooms()
{
    TestAnnotationCanvas canvas;
    canvas.setWidth(500);
    canvas.setHeight(400);
    QImage image(500, 400, QImage::Format_ARGB32_Premultiplied);
    image.fill(Qt::white);
    image.setPixelColor(50, 50, QColor(0x12, 0xAB, 0xEF));
    canvas.setImage(image);
    canvas.setSelectionMode(true);
    canvas.setPixelLoupe(true);
    canvas.setPixelLoupeZoom(8);

    QVERIFY2(canvas.pixelLoupeRect().isEmpty(), "no loupe before the pointer hovers");
    const auto hover = [&canvas](QPointF at) {
        QHoverEvent e(QEvent::HoverMove, at, at, at);
        canvas.hoverMoveEvent(&e);
    };
    hover({50, 50});
    const QRectF nearOrigin = canvas.pixelLoupeRect();
    QVERIFY2(!nearOrigin.isEmpty() && nearOrigin.left() > 50 && nearOrigin.top() > 50,
             "the loupe sits below-right of the cursor");
    QCOMPARE(canvas.loupeColorHex(), QStringLiteral("#12ABEF")); // what the overlay's C copies
    hover({490, 390});
    const QRectF nearCorner = canvas.pixelLoupeRect();
    QVERIFY2(!nearCorner.isEmpty() && nearCorner.right() < 490 && nearCorner.bottom() < 390,
             "the loupe flips away from the item edges");

    const auto wheel = [&canvas](int delta) {
        QWheelEvent e(canvas.hoverPoint(), canvas.hoverPoint(), QPoint(), QPoint(0, delta),
                      Qt::NoButton, Qt::NoModifier, Qt::NoScrollPhase, false);
        canvas.wheelEvent(&e);
    };
    wheel(120);
    QCOMPARE(canvas.pixelLoupeZoom(), 9);      // one integer step per notch, no modifier
    for (int i = 0; i < 20; ++i)
        wheel(120);
    QCOMPARE(canvas.pixelLoupeZoom(), 16);     // clamps at the top
    for (int i = 0; i < 11; ++i)
        wheel(-120);
    QCOMPARE(canvas.pixelLoupeZoom(), 5);      // floors at the minimum, still visible
    QVERIFY2(!canvas.pixelLoupeRect().isEmpty(), "loupe still shown at the minimum zoom");
    wheel(-120);
    QVERIFY2(canvas.pixelLoupeRect().isEmpty(),
             "scrolling out below the minimum collapses the loupe");
    QVERIFY2(canvas.loupeColorHex().isEmpty(), "no colour to copy while collapsed");
    wheel(120);
    QVERIFY2(!canvas.pixelLoupeRect().isEmpty(),
             "scrolling back in revives the collapsed loupe");

    // Follows a selection drag (hover events stop while the button is down).
    QMouseEvent press(QEvent::MouseButtonPress, QPointF(20, 20), QPointF(20, 20),
                      Qt::LeftButton, Qt::LeftButton, Qt::NoModifier);
    canvas.mousePressEvent(&press);
    QMouseEvent move(QEvent::MouseMove, QPointF(120, 120), QPointF(120, 120),
                     Qt::NoButton, Qt::LeftButton, Qt::NoModifier);
    canvas.mouseMoveEvent(&move);
    QVERIFY2(canvas.pixelLoupeRect().left() > 120,
             "the loupe follows the pointer mid-drag");
    QMouseEvent release(QEvent::MouseButtonRelease, QPointF(120, 120), QPointF(120, 120),
                        Qt::LeftButton, Qt::NoButton, Qt::NoModifier);
    canvas.mouseReleaseEvent(&release);

    QVERIFY2(canvas.rendered() == image, "the loupe is UI chrome, never exported");
}

// Every drag repaints only its own dirty rect (AnnotationCanvas::update +
// drawAll's clip culling). Whatever lands inside that rect must be what a full
// repaint would have drawn there: a tool whose annotBoundsImg is smaller than
// the pixels it actually paints gets culled on a neighbouring repaint, and the
// base image wipes those pixels out mid-drag: annotations that "disappear
// while drawing and come back on release".
void AnnotationCanvasTest::partialRepaintMatchesFullRender()
{
    const auto render = [](TestAnnotationCanvas &c, const QRect &clip) {
        QImage out(int(c.width()), int(c.height()), QImage::Format_ARGB32_Premultiplied);
        out.fill(Qt::transparent);
        QPainter p(&out);
        if (!clip.isNull())
            p.setClipRect(clip);
        c.paint(&p);
        p.end();
        return out;
    };

    struct Case { const char *name; int tool; };
    const QVector<Case> cases{
        {"rect-rotated", AnnotationCanvas::Rect},
        {"ellipse-rotated", AnnotationCanvas::Ellipse},
        {"callout-rotated", AnnotationCanvas::Callout},
        {"pen", AnnotationCanvas::Pen},
        {"line", AnnotationCanvas::Line},
        {"arrow", AnnotationCanvas::Arrow},
        {"rect", AnnotationCanvas::Rect},
        {"ellipse", AnnotationCanvas::Ellipse},
        {"callout", AnnotationCanvas::Callout},
        {"measure", AnnotationCanvas::Measure},
        {"magnify", AnnotationCanvas::Magnify},
        {"highlight", AnnotationCanvas::Highlight},
        {"blur", AnnotationCanvas::Blur},
        {"pixelate", AnnotationCanvas::Pixelate},
        {"step", AnnotationCanvas::Step},
        {"text", AnnotationCanvas::Text},
        {"text-bg", AnnotationCanvas::Text},
    };

    for (const Case &c : cases) {
        TestAnnotationCanvas canvas;
        canvas.setWidth(200);
        canvas.setHeight(200);
        QImage base(200, 200, QImage::Format_ARGB32_Premultiplied);
        {   // A textured base: a flat fill hides a blur/pixelate patch going missing.
            base.fill(Qt::white);
            QPainter p(&base);
            for (int y = 0; y < 200; y += 8)
                p.fillRect(0, y, 200, 4, QColor(40, 90, 160));
        }
        canvas.setImage(base);
        canvas.setStrokeColor(Qt::black);
        canvas.setStrokeWidth(6);
        canvas.setStepSize(24);
        canvas.setFontSize(28);
        canvas.setTool(c.tool);
        if (c.tool == AnnotationCanvas::Text) {
            canvas.setTextBackground(qstrcmp(c.name, "text-bg") == 0);
            canvas.commitText(40, 60, QStringLiteral("Unisic"));
        } else if (c.tool == AnnotationCanvas::Step) {
            click(canvas, {90, 90});
        } else {
            drag(canvas, {40, 45}, {150, 130});
        }
        QCOMPARE(canvas.annotCount(), 1);
        // A turned shape reaches outside its own rect: if the rotated bounding
        // box is wrong, drawAll culls the shape out of the repaints around it
        // and the base image wipes it off mid-rotation.
        if (QLatin1String(c.name).endsWith(QLatin1String("-rotated")))
            canvas.rotateSelectedAnnot(35);
        canvas.clearAnnotSelection();

        const QImage full = render(canvas, QRect());
        int worst = 0;
        QPoint worstAt;
        QColor worstGot, worstWant;
        for (int ty = 0; ty < 200; ty += 20) {
            for (int tx = 0; tx < 200; tx += 20) {
                const QRect tile(tx, ty, 20, 20);
                const QImage part = render(canvas, tile);
                for (int y = tile.top(); y <= tile.bottom(); ++y) {
                    for (int x = tile.left(); x <= tile.right(); ++x) {
                        const QColor got = part.pixelColor(x, y);
                        const QColor want = full.pixelColor(x, y);
                        const int d = qMax(qMax(qAbs(got.red() - want.red()),
                                                qAbs(got.green() - want.green())),
                                           qAbs(got.blue() - want.blue()));
                        if (d > worst) { worst = d; worstAt = QPoint(x, y);
                                         worstGot = got; worstWant = want; }
                    }
                }
            }
        }
        QVERIFY2(worst <= 4,
                 qPrintable(QStringLiteral("%1: a clipped repaint differs from the full render by "
                                           "%2/255 at %3,%4 (clipped %5, full %6) - the tool paints "
                                           "outside the bounds drawAll culls it by")
                                .arg(QLatin1String(c.name)).arg(worst)
                                .arg(worstAt.x()).arg(worstAt.y())
                                .arg(worstGot.name(QColor::HexArgb), worstWant.name(QColor::HexArgb))));
    }
}

// Shift+click builds a group, a drag on any member moves all of it, a style
// edit lands on every member, Delete takes them all (one undo step), the Edit
// tool's rubber band picks what it touches, and a bare click on a member
// narrows the group to it. Falsified by any path that still only touches
// m_selectedAnnot.
void AnnotationCanvasTest::multiSelectGroupEdits()
{
    TestAnnotationCanvas canvas;
    canvas.setWidth(200);
    canvas.setHeight(200);
    QImage image(200, 200, QImage::Format_ARGB32_Premultiplied);
    image.fill(Qt::white);
    canvas.setImage(image);

    canvas.setTool(AnnotationCanvas::Rect);
    canvas.setShapeFillEnabled(true);
    drag(canvas, QPointF(20, 20), QPointF(60, 60));
    drag(canvas, QPointF(100, 100), QPointF(140, 140));
    QCOMPARE(canvas.annotCount(), 2);

    canvas.setTool(AnnotationCanvas::EditShapes);
    canvas.clearAnnotSelection();
    QCOMPARE(canvas.selectedCount(), 0);
    click(canvas, QPointF(40, 40));
    QCOMPARE(canvas.selectedCount(), 1);
    click(canvas, QPointF(120, 120), Qt::ShiftModifier);
    QCOMPARE(canvas.selectedCount(), 2);
    click(canvas, QPointF(120, 120), Qt::ShiftModifier);
    QCOMPARE(canvas.selectedCount(), 1);
    click(canvas, QPointF(120, 120), Qt::ShiftModifier);
    QCOMPARE(canvas.selectedCount(), 2);

    // Drag one member: both move 20 px right and the group survives.
    drag(canvas, QPointF(40, 40), QPointF(60, 40));
    QCOMPARE(canvas.selectedCount(), 2);
    QVERIFY2(canvas.rendered().pixelColor(75, 40).lightness() < 250, "the primary must move");
    QVERIFY2(canvas.rendered().pixelColor(155, 120).lightness() < 250, "the other member must follow");

    // One fill edit restyles the whole group.
    canvas.setShapeFillColor(QColor(0, 0, 255));
    for (const QPoint &pt : {QPoint(60, 40), QPoint(140, 120)}) {
        const QColor c = canvas.rendered().pixelColor(pt);
        QVERIFY2(c.blue() > 200 && c.red() < 60, "every member takes the new fill");
    }

    canvas.removeSelectedAnnot();
    QCOMPARE(canvas.annotCount(), 0);
    QCOMPARE(canvas.selectedCount(), 0);
    canvas.undo();
    QCOMPARE(canvas.annotCount(), 2);

    // Rubber band from empty space picks both; a click on empty space clears.
    drag(canvas, QPointF(2, 2), QPointF(198, 198));
    QCOMPARE(canvas.selectedCount(), 2);
    click(canvas, QPointF(5, 195));
    QCOMPARE(canvas.selectedCount(), 0);

    // A band that touches nothing selects nothing.
    drag(canvas, QPointF(2, 150), QPointF(30, 198));
    QCOMPARE(canvas.selectedCount(), 0);

    // Select all, then a bare click on one member narrows to it.
    canvas.selectAllAnnots();
    QCOMPARE(canvas.selectedCount(), 2);
    click(canvas, QPointF(60, 40));
    QCOMPARE(canvas.selectedCount(), 1);
}

// Bring to front / forward / send backward / to back restack the selection as
// one undo step and keep it selected; duplicate places offset copies on top
// and selects them. Read through the overlap pixel of a red and a blue square.
void AnnotationCanvasTest::arrangeAndDuplicate()
{
    TestAnnotationCanvas canvas;
    canvas.setWidth(200);
    canvas.setHeight(200);
    QImage image(200, 200, QImage::Format_ARGB32_Premultiplied);
    image.fill(Qt::white);
    canvas.setImage(image);

    canvas.setTool(AnnotationCanvas::Rect);
    canvas.setShapeFillEnabled(true);
    canvas.setShapeFillColor(QColor(255, 0, 0));
    drag(canvas, QPointF(0, 0), QPointF(100, 100));
    canvas.clearAnnotSelection();
    canvas.setShapeFillColor(QColor(0, 0, 255));
    drag(canvas, QPointF(50, 50), QPointF(150, 150));
    canvas.clearAnnotSelection();
    canvas.setTool(AnnotationCanvas::EditShapes);

    auto overlapIsRed = [&] { return canvas.rendered().pixelColor(75, 75).red() > 200; };
    QVERIFY(!overlapIsRed());

    canvas.selectAnnotAt(25, 25); // the red one, underneath
    canvas.arrangeSelected(AnnotationCanvas::BringToFront);
    QVERIFY2(overlapIsRed(), "bring to front must put the red square on top");
    QCOMPARE(canvas.selectedCount(), 1);
    canvas.arrangeSelected(AnnotationCanvas::SendBackward);
    QVERIFY(!overlapIsRed());
    canvas.arrangeSelected(AnnotationCanvas::BringForward);
    QVERIFY(overlapIsRed());
    canvas.arrangeSelected(AnnotationCanvas::SendToBack);
    QVERIFY(!overlapIsRed());
    // Already at the back: a no-op that must not push an undo entry, so one
    // undo still reverts the send-to-back above.
    canvas.arrangeSelected(AnnotationCanvas::SendToBack);
    canvas.undo();
    QVERIFY2(overlapIsRed(), "one undo reverts exactly the last real restack");
    canvas.redo();
    QVERIFY(!overlapIsRed());

    canvas.selectAnnotAt(140, 140); // the blue one
    canvas.duplicateSelected();
    QCOMPARE(canvas.annotCount(), 3);
    QCOMPARE(canvas.selectedCount(), 1);
    // renderScale is 1 here, so the copy sits 16 px down-right.
    // Blue, not just a blue channel: the white background has one too.
    const QColor copyPixel = canvas.rendered().pixelColor(160, 160);
    QVERIFY2(copyPixel.blue() > 200 && copyPixel.red() < 60 && copyPixel.green() < 60,
             "the copy is offset");
    canvas.undo();
    QCOMPARE(canvas.annotCount(), 2);

    canvas.selectAllAnnots();
    canvas.duplicateSelected();
    QCOMPARE(canvas.annotCount(), 4);
    QCOMPARE(canvas.selectedCount(), 2);
}

// The inspector's shape list: one row per shape, bottom first, and picking
// a row selects that shape (toggle adds to and drops from the group).
void AnnotationCanvasTest::shapeListSelects()
{
    TestAnnotationCanvas canvas;
    canvas.setWidth(200);
    canvas.setHeight(200);
    QImage image(200, 200, QImage::Format_ARGB32_Premultiplied);
    image.fill(Qt::white);
    canvas.setImage(image);

    canvas.setTool(AnnotationCanvas::Rect);
    canvas.setStrokeColor(QColor(255, 0, 0));
    drag(canvas, QPointF(10, 10), QPointF(60, 60));
    canvas.clearAnnotSelection();
    canvas.setTool(AnnotationCanvas::EditShapes);
    canvas.commitText(100, 100, QStringLiteral("Hi"));
    canvas.clearAnnotSelection();

    QVariantList list = canvas.annotationList();
    QCOMPARE(list.size(), 2);
    QCOMPARE(list[0].toMap().value(QStringLiteral("tool")).toInt(), int(AnnotationCanvas::Rect));
    QCOMPARE(list[0].toMap().value(QStringLiteral("color")).value<QColor>(), QColor(255, 0, 0));
    QCOMPARE(list[1].toMap().value(QStringLiteral("tool")).toInt(), int(AnnotationCanvas::Text));
    QCOMPARE(list[1].toMap().value(QStringLiteral("text")).toString(), QStringLiteral("Hi"));
    QVERIFY(!list[0].toMap().value(QStringLiteral("selected")).toBool());

    canvas.selectAnnotIndex(0);
    QCOMPARE(canvas.selectedCount(), 1);
    QCOMPARE(canvas.selectedAnnotTool(), int(AnnotationCanvas::Rect));
    QVERIFY(canvas.annotationList()[0].toMap().value(QStringLiteral("selected")).toBool());
    canvas.selectAnnotIndex(1, true);
    QCOMPARE(canvas.selectedCount(), 2);
    canvas.selectAnnotIndex(0, true);
    QCOMPARE(canvas.selectedCount(), 1);
    QCOMPARE(canvas.selectedAnnotTool(), int(AnnotationCanvas::Text));
    canvas.selectAnnotIndex(5);
    QCOMPARE(canvas.selectedCount(), 1);
}

void AnnotationCanvasTest::rightClickShapeMenu()
{
    TestAnnotationCanvas canvas;
    canvas.setWidth(200);
    canvas.setHeight(200);
    QImage image(200, 200, QImage::Format_ARGB32_Premultiplied);
    image.fill(Qt::white);
    canvas.setImage(image);
    canvas.setTool(AnnotationCanvas::Rect);
    canvas.setShapeFillEnabled(true);
    drag(canvas, QPointF(10, 10), QPointF(60, 60));
    drag(canvas, QPointF(100, 100), QPointF(150, 150));
    canvas.clearAnnotSelection();

    QSignalSpy menu(&canvas, &AnnotationCanvas::shapeMenuRequested);
    QSignalSpy copy(&canvas, &AnnotationCanvas::copyRequested);
    auto rightPress = [&](const QPointF &at) {
        QMouseEvent p(QEvent::MouseButtonPress, at, at, Qt::RightButton, Qt::RightButton, Qt::NoModifier);
        canvas.mousePressEvent(&p);
    };

    rightPress(QPointF(30, 30));
    QCOMPARE(copy.count(), 1); // off by default: the overlay keeps its quick copy
    QCOMPARE(menu.count(), 0);

    canvas.setProperty("shapeMenu", true);
    rightPress(QPointF(30, 30));
    QCOMPARE(menu.count(), 1);
    QCOMPARE(menu.at(0).at(0).toReal(), 30.0);
    QVERIFY2(!canvas.hasAnnotSelection(), "the press leaves the selection to the editor");
    rightPress(QPointF(180, 20));
    QCOMPARE(copy.count(), 2); // empty space still copies

    canvas.setTool(AnnotationCanvas::Crop);
    rightPress(QPointF(30, 30));
    QCOMPARE(copy.count(), 3);
    canvas.setTool(AnnotationCanvas::EditShapes);

    // A member of the group keeps the group; another shape replaces it.
    canvas.selectAllAnnots();
    canvas.selectAnnotAt(30, 30, true);
    QCOMPARE(canvas.selectedCount(), 2);
    canvas.selectAnnotAt(30, 30);
    QCOMPARE(canvas.selectedCount(), 1);
    canvas.selectAnnotAt(120, 120, true);
    QCOMPARE(canvas.selectedCount(), 1);
    canvas.removeSelectedAnnot();
    QVERIFY2(canvas.rendered().pixelColor(30, 30) != QColor(Qt::white), "the first shape stays");
    QCOMPARE(canvas.rendered().pixelColor(120, 120), QColor(Qt::white));
}

// The Blur being drawn shows the same smooth blur it stores: a nearest-sampled
// preview turned 1 px stripes into hard black and white blocks, which looked
// exactly like Pixelate until the button was released.
void AnnotationCanvasTest::blurPreviewIsSmoothWhileDragging()
{
    TestAnnotationCanvas canvas;
    canvas.setWidth(200);
    canvas.setHeight(200);
    QImage image(200, 200, QImage::Format_ARGB32_Premultiplied);
    for (int y = 0; y < 200; ++y)
        for (int x = 0; x < 200; ++x)
            image.setPixelColor(x, y, x % 2 ? Qt::white : Qt::black);
    canvas.setImage(image);
    canvas.setTool(AnnotationCanvas::Blur);

    const auto hardPixels = [&canvas] {
        QImage out(200, 200, QImage::Format_ARGB32_Premultiplied);
        out.fill(Qt::transparent);
        QPainter p(&out);
        canvas.paint(&p);
        p.end();
        int n = 0;
        for (int y = 60; y < 140; ++y)
            for (int x = 60; x < 140; ++x) {
                const int v = out.pixelColor(x, y).red();
                n += v < 40 || v > 215;
            }
        return n;
    };

    QMouseEvent press(QEvent::MouseButtonPress, QPointF(20, 20), QPointF(20, 20),
                      Qt::LeftButton, Qt::LeftButton, Qt::NoModifier);
    canvas.mousePressEvent(&press);
    QMouseEvent move(QEvent::MouseMove, QPointF(180, 180), QPointF(180, 180),
                     Qt::NoButton, Qt::LeftButton, Qt::NoModifier);
    canvas.mouseMoveEvent(&move);
    const int whileDragging = hardPixels();
    QVERIFY2(whileDragging < 64,
             qPrintable(QStringLiteral("hard pixels mid-drag: %1 of 6400").arg(whileDragging)));

    QMouseEvent release(QEvent::MouseButtonRelease, QPointF(180, 180), QPointF(180, 180),
                        Qt::LeftButton, Qt::NoButton, Qt::NoModifier);
    canvas.mouseReleaseEvent(&release);
    QCOMPARE(canvas.annotCount(), 1);
    const int afterRelease = hardPixels();
    QVERIFY2(afterRelease < 64,
             qPrintable(QStringLiteral("hard pixels after release: %1 of 6400").arg(afterRelease)));
}

// The handles and drags take Figma's modifiers: Shift on a corner or a side
// keeps the proportions (a side scales the other axis about its middle), Alt
// resizes about the centre, Shift locks a move to one axis (also when the
// press itself held Shift on the selected shape) and Alt draws from the centre.
void AnnotationCanvasTest::figmaModifiersResizeMoveDraw()
{
    TestAnnotationCanvas canvas;
    canvas.setWidth(300);
    canvas.setHeight(300);
    QImage image(300, 300, QImage::Format_ARGB32_Premultiplied);
    image.fill(Qt::white);
    canvas.setImage(image);
    canvas.setTool(AnnotationCanvas::Rect);
    canvas.setShapeFillEnabled(true);
    canvas.setStrokeWidth(2);
    drag(canvas, QPointF(50, 50), QPointF(100, 80));
    QCOMPARE(canvas.annotCount(), 1);
    canvas.setTool(AnnotationCanvas::EditShapes);
    canvas.selectAnnotAt(75, 65);
    QVERIFY(canvas.hasAnnotSelection());

    const auto filled = [&canvas](int x, int y) {
        return canvas.rendered().pixelColor(x, y).lightness() < 250;
    };
    const auto press = [&canvas](const QPointF &at, Qt::KeyboardModifiers mods) {
        QMouseEvent ev(QEvent::MouseButtonPress, at, at, Qt::LeftButton, Qt::LeftButton, mods);
        canvas.mousePressEvent(&ev);
    };
    const auto move = [&canvas](const QPointF &at, Qt::KeyboardModifiers mods) {
        QMouseEvent ev(QEvent::MouseMove, at, at, Qt::NoButton, Qt::LeftButton, mods);
        canvas.mouseMoveEvent(&ev);
    };
    const auto release = [&canvas](const QPointF &at, Qt::KeyboardModifiers mods) {
        QMouseEvent ev(QEvent::MouseButtonRelease, at, at, Qt::LeftButton, Qt::NoButton, mods);
        canvas.mouseReleaseEvent(&ev);
    };

    // Shift on the bottom-right corner: 50x30 grows by the larger factor (x2)
    // to 100x60, top-left fixed.
    drag(canvas, QPointF(100, 80), QPointF(150, 90), Qt::ShiftModifier);
    QVERIFY(filled(145, 105));
    QVERIFY(!filled(145, 116));
    QVERIFY(!filled(156, 100));
    canvas.undo();
    canvas.selectAnnotAt(75, 65);

    // Shift on the right side: width x2, height x2 about the vertical middle.
    drag(canvas, QPointF(100, 65), QPointF(150, 65), Qt::ShiftModifier);
    QVERIFY(filled(120, 39));
    QVERIFY(filled(120, 91));
    QVERIFY(!filled(120, 31));
    canvas.undo();
    canvas.selectAnnotAt(75, 65);

    // Alt on the right side: both sides move, the centre (75) stays.
    drag(canvas, QPointF(100, 65), QPointF(110, 65), Qt::AltModifier);
    QVERIFY(filled(43, 65));
    QVERIFY(filled(107, 65));
    QVERIFY(!filled(36, 65));
    canvas.undo();
    canvas.selectAnnotAt(75, 65);

    // Shift+press on the selected shape and drag: a move locked to x, and the
    // shape stays selected.
    press(QPointF(75, 65), Qt::ShiftModifier);
    move(QPointF(115, 72), Qt::ShiftModifier);
    release(QPointF(115, 72), Qt::ShiftModifier);
    QVERIFY(canvas.hasAnnotSelection());
    QVERIFY(filled(135, 52));
    QVERIFY(!filled(135, 84));
    QVERIFY(!filled(60, 65));

    // A bare Shift+click on it still takes it out of the selection.
    press(QPointF(115, 65), Qt::ShiftModifier);
    release(QPointF(115, 65), Qt::ShiftModifier);
    QVERIFY(!canvas.hasAnnotSelection());

    // Alt while drawing: the press point is the centre.
    canvas.setTool(AnnotationCanvas::Rect);
    drag(canvas, QPointF(200, 200), QPointF(220, 215), Qt::AltModifier);
    QCOMPARE(canvas.annotCount(), 2);
    QVERIFY(filled(184, 188));
    QVERIFY(!filled(176, 200));

    // A shape 20 px tall: the corner and the side handle are both within the
    // 12 px tolerance, and a press on the corner has to take the corner.
    drag(canvas, QPointF(20, 200), QPointF(80, 220));
    QCOMPARE(canvas.annotCount(), 3);
    canvas.setTool(AnnotationCanvas::EditShapes);
    canvas.selectAnnotAt(50, 210);
    drag(canvas, QPointF(80, 220), QPointF(140, 225), Qt::ShiftModifier);
    QVERIFY(filled(135, 235));
    QVERIFY(!filled(50, 194));
}

// Figma's crop: Ctrl on a picture's handle moves the frame over pixels that
// stay where they are, and the frame stops at the picture's edge.
void AnnotationCanvasTest::ctrlHandleCropsPicture()
{
    TestAnnotationCanvas canvas;
    canvas.setWidth(300);
    canvas.setHeight(300);
    QImage image(300, 300, QImage::Format_ARGB32_Premultiplied);
    image.fill(Qt::white);
    canvas.setImage(image);

    // 40x30, red then blue from x 20: lands on (80,85)-(120,115).
    QTemporaryDir dir;
    QVERIFY(dir.isValid());
    QImage pic(40, 30, QImage::Format_RGB32);
    pic.fill(Qt::blue);
    QPainter(&pic).fillRect(0, 0, 20, 30, Qt::red);
    const QString path = dir.filePath(QStringLiteral("pic.png"));
    QVERIFY(pic.save(path));
    QVERIFY(canvas.insertImageFile(path, 100, 100));
    canvas.setTool(AnnotationCanvas::EditShapes);
    canvas.selectAnnotAt(100, 100);
    QVERIFY(canvas.hasAnnotSelection());
    const auto at = [&canvas](int x, int y) { return canvas.rendered().pixelColor(x, y); };

    // Ctrl on the right side: 10 px cut off, x 98 still the picture's 18
    // (red); a resize would have squeezed blue there.
    drag(canvas, QPointF(120, 100), QPointF(110, 100), Qt::ControlModifier);
    QCOMPARE(at(98, 100), QColor(Qt::red));
    QCOMPARE(at(105, 100), QColor(Qt::blue));
    QCOMPARE(at(113, 100), QColor(Qt::white));

    // Pulled out past the edge it stops at the picture's own.
    drag(canvas, QPointF(110, 100), QPointF(140, 100), Qt::ControlModifier);
    QCOMPARE(at(118, 100), QColor(Qt::blue));
    QCOMPARE(at(123, 100), QColor(Qt::white));

    // The left side, then a plain resize scales what the crop left.
    drag(canvas, QPointF(80, 100), QPointF(90, 100), Qt::ControlModifier);
    QCOMPARE(at(85, 100), QColor(Qt::white));
    QCOMPARE(at(92, 100), QColor(Qt::red));
    drag(canvas, QPointF(120, 100), QPointF(150, 100));
    QCOMPARE(at(105, 100), QColor(Qt::red));
    QCOMPARE(at(145, 100), QColor(Qt::blue));

    canvas.undo();
    canvas.undo();
    QCOMPARE(at(85, 100), QColor(Qt::red));
}

int main(int argc, char *argv[])
{
    QGuiApplication app(argc, argv);
    AnnotationCanvasTest test;
    return QTest::qExec(&test, argc, argv);
}

#include "AnnotationCanvasTest.moc"

// The smart eraser must reconstruct the BACKGROUND the object sat on. Its first
// job: leave nothing of the object behind, and no tinted patch where it was.
void AnnotationCanvasTest::smartEraseRebuildsFlatBackground()
{
    TestAnnotationCanvas canvas;
    canvas.setWidth(200);
    canvas.setHeight(120);

    QImage base(200, 120, QImage::Format_ARGB32_Premultiplied);
    base.fill(Qt::white);
    {
        QPainter p(&base);
        p.fillRect(QRect(60, 50, 80, 20), Qt::black);   // a line of "text"
    }
    canvas.setImage(base);
    canvas.setTool(AnnotationCanvas::SmartErase);
    drag(canvas, QPointF(40, 40), QPointF(160, 80));

    QCOMPARE(canvas.annotCount(), 1);
    const QImage out = canvas.rendered();
    // Every pixel of the erased region is the surrounding white — not a grey
    // average of white background and black text.
    for (int y = 41; y < 80; ++y) {
        for (int x = 41; x < 160; ++x) {
            const QColor c = out.pixelColor(x, y);
            QVERIFY2(c.red() > 250 && c.green() > 250 && c.blue() > 250,
                     qPrintable(QStringLiteral("erased pixel %1,%2 is %3, expected the white "
                                               "background").arg(x).arg(y).arg(c.name())));
        }
    }
    // ...and nothing outside the stroke was touched.
    QCOMPARE(out.pixelColor(20, 60), QColor(Qt::white));
}

// A single averaged fill colour cannot sit on a gradient without showing as a
// patch — the reason the tool used to read as a smudge. Reconstruct the
// gradient instead.
void AnnotationCanvasTest::smartEraseFollowsGradientBackground()
{
    TestAnnotationCanvas canvas;
    canvas.setWidth(200);
    canvas.setHeight(120);

    QImage clean(200, 120, QImage::Format_ARGB32_Premultiplied);
    {
        QPainter p(&clean);
        QLinearGradient g(0, 0, 199, 0);
        g.setColorAt(0, QColor(20, 20, 20));
        g.setColorAt(1, QColor(230, 230, 230));
        p.fillRect(clean.rect(), g);
    }
    QImage base = clean;
    {
        QPainter p(&base);
        p.fillRect(QRect(75, 45, 50, 30), QColor(255, 0, 0));   // the object to erase
    }
    canvas.setImage(base);
    canvas.setTool(AnnotationCanvas::SmartErase);
    drag(canvas, QPointF(60, 30), QPointF(140, 90));

    const QImage out = canvas.rendered();
    int worst = 0;
    for (int y = 32; y < 89; ++y) {
        for (int x = 62; x < 139; ++x) {
            const QColor got = out.pixelColor(x, y);
            const QColor want = clean.pixelColor(x, y);   // the background, object-free
            worst = qMax(worst, qAbs(got.red() - want.red()));
            worst = qMax(worst, qAbs(got.green() - want.green()));
            worst = qMax(worst, qAbs(got.blue() - want.blue()));
        }
    }
    QVERIFY2(worst <= 8, qPrintable(QStringLiteral("erased region drifts from the gradient it "
                                                   "replaced by up to %1/255").arg(worst)));
    // Guard against the fix regressing to a flat fill that happens to average
    // out: the patch must actually run dark→light across the erased region.
    const int leftV = out.pixelColor(64, 60).red();
    const int rightV = out.pixelColor(137, 60).red();
    QVERIFY2(rightV - leftV > 60,
             qPrintable(QStringLiteral("erased region is flat (%1 → %2), not a gradient")
                            .arg(leftV).arg(rightV)));
}

// The reported failure: several overlapping strokes scrubbed over text produced
// smears and bright bands. Each stroke's edge cuts THROUGH the text, so the
// boundary strip on that side is text, not background — and an interpolation
// that trusts it drags that colour across the whole patch.
void AnnotationCanvasTest::smartEraseOverlappingStrokesStayOnBackground()
{
    TestAnnotationCanvas canvas;
    canvas.setWidth(400);
    canvas.setHeight(240);

    // A plausible screenshot: a panel with a vertical gradient and rows of text.
    QImage clean(400, 240, QImage::Format_ARGB32_Premultiplied);
    {
        QPainter p(&clean);
        QLinearGradient g(0, 0, 0, 239);
        g.setColorAt(0, QColor(245, 245, 248));
        g.setColorAt(1, QColor(205, 208, 220));
        p.fillRect(clean.rect(), g);
    }
    QImage base = clean;
    {
        QPainter p(&base);
        p.fillRect(QRect(40, 60, 300, 14), QColor(30, 30, 30));
        p.fillRect(QRect(40, 100, 220, 14), QColor(30, 30, 30));
        p.fillRect(QRect(40, 140, 260, 14), QColor(30, 30, 30));
    }
    canvas.setImage(base);
    canvas.setTool(AnnotationCanvas::SmartErase);
    const QVector<QRect> strokes{QRect(30, 50, 170, 35), QRect(150, 70, 180, 55),
                                 QRect(60, 110, 220, 55)};
    for (const QRect &s : strokes)
        drag(canvas, s.topLeft(), s.bottomRight());
    QCOMPARE(canvas.annotCount(), strokes.size());

    const QImage out = canvas.rendered();
    // Every erased pixel must land on the panel's gradient — the same thing a
    // perfect eraser would leave — instead of a smear of the text it replaced.
    int worst = 0;
    for (const QRect &s : strokes) {
        for (int y = s.top() + 2; y < s.bottom() - 1; ++y) {
            for (int x = s.left() + 2; x < s.right() - 1; ++x) {
                const QColor got = out.pixelColor(x, y);
                const QColor want = clean.pixelColor(x, y);
                worst = qMax(worst, qMax(qMax(qAbs(got.red() - want.red()),
                                              qAbs(got.green() - want.green())),
                                         qAbs(got.blue() - want.blue())));
            }
        }
    }
    QVERIFY2(worst <= 12, qPrintable(QStringLiteral("erased pixels drift up to %1/255 from the "
                                                    "background they should have been rebuilt as")
                                         .arg(worst)));
    // Text the strokes never covered is untouched.
    QCOMPARE(out.pixelColor(335, 66), QColor(30, 30, 30));
}

// A blurring Spotlight smooths the picture outside its hole and leaves the hole
// sharp: on 1 px stripes the outside goes flat, the inside keeps both colours.
void AnnotationCanvasTest::spotlightBlursOutside()
{
    TestAnnotationCanvas canvas;
    canvas.setWidth(200);
    canvas.setHeight(200);
    QImage image(200, 200, QImage::Format_ARGB32_Premultiplied);
    for (int y = 0; y < 200; ++y)
        for (int x = 0; x < 200; ++x)
            image.setPixelColor(x, y, x % 2 ? Qt::white : Qt::black);
    canvas.setImage(image);
    canvas.setTool(AnnotationCanvas::Spotlight);
    canvas.setSpotlightBlur(true);
    drag(canvas, QPointF(100, 100), QPointF(180, 180));

    const QImage out = canvas.rendered();
    const int outside = qAbs(out.pixelColor(20, 20).lightness() - out.pixelColor(21, 20).lightness());
    QVERIFY2(outside < 40, "outside the hole the stripes are blurred together");
    QCOMPARE(out.pixelColor(140, 140), QColor(Qt::black));
    QCOMPARE(out.pixelColor(141, 140), QColor(Qt::white));
}

// A Step press dragged away grows a pointer toward the release; a click stays
// a round badge.
void AnnotationCanvasTest::stepDragGrowsPointer()
{
    TestAnnotationCanvas canvas;
    canvas.setWidth(200);
    canvas.setHeight(200);
    QImage image(200, 200, QImage::Format_ARGB32_Premultiplied);
    image.fill(Qt::white);
    canvas.setImage(image);
    canvas.setTool(AnnotationCanvas::Step);
    canvas.setStrokeColor(QColor(220, 30, 40));
    canvas.setStepSize(22);

    // The release lands past the last move: the pointer must end at the release.
    QMouseEvent press(QEvent::MouseButtonPress, QPointF(40, 40), QPointF(40, 40), Qt::LeftButton,
                      Qt::LeftButton, Qt::NoModifier);
    canvas.mousePressEvent(&press);
    QMouseEvent move(QEvent::MouseMove, QPointF(100, 100), QPointF(100, 100), Qt::NoButton,
                     Qt::LeftButton, Qt::NoModifier);
    canvas.mouseMoveEvent(&move);
    QMouseEvent release(QEvent::MouseButtonRelease, QPointF(150, 150), QPointF(150, 150),
                        Qt::LeftButton, Qt::NoButton, Qt::NoModifier);
    canvas.mouseReleaseEvent(&release);
    click(canvas, QPointF(160, 40));
    QCOMPARE(canvas.annotCount(), 2);

    const QImage out = canvas.rendered();
    const auto red = [&out](int x, int y) {
        const QColor c = out.pixelColor(x, y);
        return c.red() > 180 && c.green() < 80;
    };
    QVERIFY2(red(110, 110), "the pointer runs from the badge toward the release");
    QVERIFY2(red(120, 120), "the pointer reaches toward the release point");
    QVERIFY2(!red(160, 160), "and stops at it");
    QVERIFY2(!red(160, 80), "a clicked badge grows no pointer");
}

// Underline mode snaps to the text like the Text mode, then draws a solid line
// under the line instead of a band over it.
void AnnotationCanvasTest::underlineHighlightDrawsUnderText()
{
    TestAnnotationCanvas canvas;
    canvas.setWidth(200);
    canvas.setHeight(160);
    QImage image(200, 160, QImage::Format_ARGB32_Premultiplied);
    image.fill(Qt::white);
    canvas.setImage(image);
    canvas.setGlyphBoxes({
        {QRect(20, 50, 20, 16), QStringLiteral("a"), 0, 100.f, false},
        {QRect(40, 50, 20, 16), QStringLiteral("b"), 0, 100.f, false},
        {QRect(60, 50, 20, 16), QStringLiteral("c"), 0, 100.f, false},
    });
    canvas.setTool(AnnotationCanvas::Highlight);
    canvas.setHighlightMode(AnnotationCanvas::HlUnderline);
    canvas.setStrokeColor(QColor(220, 30, 40));
    canvas.setStrokeWidth(8);

    drag(canvas, QPointF(25, 58), QPointF(75, 58));
    QCOMPARE(canvas.annotCount(), 1);
    const QImage out = canvas.rendered();
    QCOMPARE(out.pixelColor(50, 58), QColor(Qt::white));
    const QColor under = out.pixelColor(50, 68);
    QVERIFY2(under.red() > 180 && under.green() < 80, "a solid line lies under the text");
}

// The Spotlight options act on what is already drawn: the shape on the
// selected spotlight, the outside on every spotlight, each one undo step.
void AnnotationCanvasTest::spotlightOptionsRestyleDrawnOnes()
{
    TestAnnotationCanvas canvas;
    canvas.setWidth(200);
    canvas.setHeight(200);
    QImage image(200, 200, QImage::Format_ARGB32_Premultiplied);
    image.fill(Qt::white);
    canvas.setImage(image);
    canvas.setTool(AnnotationCanvas::Spotlight);
    canvas.setSpotlightShape(0);
    drag(canvas, QPointF(40, 40), QPointF(160, 160));
    QCOMPARE(canvas.rendered().pixelColor(42, 42), QColor(Qt::white));

    canvas.selectAnnotAt(100, 100);
    canvas.setSpotlightShape(1);
    QVERIFY2(canvas.rendered().pixelColor(42, 42) != QColor(Qt::white),
             "the selected rectangle became an ellipse, its corner is dimmed");
    canvas.selectAnnotAt(5, 5);
    QCOMPARE(canvas.spotlightShape(), 0); // the user's own pick comes back

    canvas.setSpotlightBlur(true);
    const int blurredDim = canvas.rendered().pixelColor(10, 10).lightness();
    canvas.undo();
    QVERIFY2(canvas.rendered().pixelColor(10, 10).lightness() < blurredDim,
             "undo brings back the plain, darker dim");
}
