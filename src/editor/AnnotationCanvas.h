#pragma once
#include <QQuickPaintedItem>
#include <QImage>
#include <QColor>
#include <QFont>
#include <QVector>
#include <QVariantList>
#include <QRect>
#include <QTimer>
#include <QElapsedTimer>
#include <functional>
#include <qqmlregistration.h>
#include "ocr/OcrWord.h"

template <typename T> class QFutureWatcher;

// The single drawing surface used by both the region-selection overlay and
// the post-capture editor. Holds the base image plus a list of vector
// annotations; painting, hit-testing, undo/redo and final compositing all
// happen here in image-pixel space, so what is exported is exactly what is
// on screen.
class AnnotationCanvas : public QQuickPaintedItem
{
    Q_OBJECT
    QML_ELEMENT

    Q_PROPERTY(int tool READ tool WRITE setTool NOTIFY toolChanged)
    Q_PROPERTY(QColor strokeColor READ strokeColor WRITE setStrokeColor NOTIFY strokeColorChanged)
    // Theme colours for the selection chrome (border, handles, dim-outside
    // scrim). Bound to Theme.accent / Theme.primary so the overlay follows
    // the SELECTED app theme instead of a fixed purple.
    Q_PROPERTY(QColor uiAccent READ uiAccent WRITE setUiAccent NOTIFY uiChromeChanged)
    Q_PROPERTY(QColor uiScrim READ uiScrim WRITE setUiScrim NOTIFY uiChromeChanged)
    Q_PROPERTY(bool colorPicking READ colorPicking WRITE setColorPicking NOTIFY colorPickingChanged)
    // True while the current color came from the automatic highlighter
    // red<->yellow swap (not a user pick) — consumers must not persist it.
    Q_PROPERTY(bool strokeColorIsAuto READ strokeColorIsAuto NOTIFY strokeColorChanged)
    // "shapeFill*" — QQuickPaintedItem already has a fillColor property (the
    // item background); reusing that name shadows it and breaks both.
    Q_PROPERTY(QColor shapeFillColor READ shapeFillColor WRITE setShapeFillColor NOTIFY shapeFillColorChanged)
    Q_PROPERTY(bool shapeFillEnabled READ shapeFillEnabled WRITE setShapeFillEnabled NOTIFY shapeFillEnabledChanged)
    Q_PROPERTY(int strokeWidth READ strokeWidth WRITE setStrokeWidth NOTIFY strokeWidthChanged)
    Q_PROPERTY(int arrowHeadStyle READ arrowHeadStyle WRITE setArrowHeadStyle NOTIFY arrowHeadStyleChanged)
    Q_PROPERTY(int fontSize READ fontSize WRITE setFontSize NOTIFY fontSizeChanged)
    // Step-marker badge size (px, decoupled from the text fontSize — the
    // circle radius is max(14, stepSize*0.9)).
    Q_PROPERTY(int stepSize READ stepSize WRITE setStepSize NOTIFY stepSizeChanged)
    // Highlighter sub-mode (HighlightMode): freehand marker / rectangle band /
    // OCR text-snap. The Highlight tool paints and gestures differently per mode.
    Q_PROPERTY(int highlightMode READ highlightMode WRITE setHighlightMode NOTIFY highlightModeChanged)
    // Measure sub-mode: 0 = distance line, 1 = size box (W×H). The Measure tool
    // draws and labels differently per mode; each placed measure remembers the
    // mode it was drawn in.
    Q_PROPERTY(int measureMode READ measureMode WRITE setMeasureMode NOTIFY measureModeChanged)
    Q_PROPERTY(int spotlightShape READ spotlightShape WRITE setSpotlightShape NOTIFY spotlightShapeChanged)
    Q_PROPERTY(bool spotlightBlur READ spotlightBlur WRITE setSpotlightBlur NOTIFY spotlightBlurChanged)
    // What the Sticker tool stamps: "pointer" (the mouse pointer) or an emoji,
    // drawn from its bundled art (stickerArt) or, without one, the emoji font.
    Q_PROPERTY(QString sticker READ sticker WRITE setSticker NOTIFY stickerChanged)
    // Text styling for NEW text annotations (empty family = default UI font).
    Q_PROPERTY(QString fontFamily READ fontFamily WRITE setFontFamily NOTIFY fontFamilyChanged)
    Q_PROPERTY(bool fontBold READ fontBold WRITE setFontBold NOTIFY fontBoldChanged)
    Q_PROPERTY(bool fontItalic READ fontItalic WRITE setFontItalic NOTIFY fontItalicChanged)
    Q_PROPERTY(bool fontUnderline READ fontUnderline WRITE setFontUnderline NOTIFY fontUnderlineChanged)
    Q_PROPERTY(bool textOutline READ textOutline WRITE setTextOutline NOTIFY textOutlineChanged)
    Q_PROPERTY(QColor textOutlineColor READ textOutlineColor WRITE setTextOutlineColor NOTIFY textOutlineColorChanged)
    Q_PROPERTY(bool textBackground READ textBackground WRITE setTextBackground NOTIFY textBackgroundChanged)
    Q_PROPERTY(QColor textBackgroundColor READ textBackgroundColor WRITE setTextBackgroundColor NOTIFY textBackgroundColorChanged)
    Q_PROPERTY(bool selectionMode READ selectionMode WRITE setSelectionMode NOTIFY selectionModeChanged)
    // Overlay capture-on-release: finishing a selection gesture (drag) with the
    // plain selection tool confirms immediately — no Enter/double-click.
    // Annotation drags never confirm.
    Q_PROPERTY(bool confirmOnRelease READ confirmOnRelease WRITE setConfirmOnRelease NOTIFY confirmOnReleaseChanged)
    // Overlay screenshot flow: a bare click (press+release without a drag) on
    // an EMPTY overlay selects the whole image — "click = the full screen".
    // Confirms immediately only when confirmOnRelease is also on (that user
    // wants release to capture); otherwise the selection stays up for the
    // normal annotate/confirm flow. Off in the GIF region picker (a stray
    // click must not start a recording) and in the editor.
    Q_PROPERTY(bool clickSelectsAll READ clickSelectsAll WRITE setClickSelectsAll NOTIFY clickSelectsAllChanged)
    // Right click on a shape asks for its context menu (shapeMenuRequested)
    // instead of the quick copy. The editor only: the overlay keeps right
    // click as confirm-and-copy everywhere.
    Q_PROPERTY(bool shapeMenu MEMBER m_shapeMenu NOTIFY shapeMenuChanged)
    Q_PROPERTY(QRectF selectionRect READ selectionRect NOTIFY selectionRectChanged)
    Q_PROPERTY(bool hasSelection READ hasSelection NOTIFY selectionRectChanged)
    // Latest pointer position in ITEM coordinates, updated on hover AND while
    // dragging (a QML HoverHandler stops firing during a button grab). Drives
    // the overlay's selection guides so they track the cursor mid-drag.
    Q_PROPERTY(QPointF hoverPoint READ hoverPoint NOTIFY hoverPointChanged)
    Q_PROPERTY(bool canUndo READ canUndo NOTIFY historyChanged)
    Q_PROPERTY(bool canRedo READ canRedo NOTIFY historyChanged)
    Q_PROPERTY(QSize imageSize READ imageSize NOTIFY imageChanged)
    Q_PROPERTY(qreal renderScale READ renderScale NOTIFY renderScaleChanged)
    // EditShapes tool: index into m_items of the currently selected annotation
    // (-1 = none). selectedAnnotTool is that annotation's Tool enum (or -1) so
    // the QML props bar can show the right controls; hasAnnotSelection gates
    // the settings write-back guard (restyling a shape must not overwrite the
    // saved "next shape" defaults).
    Q_PROPERTY(bool hasAnnotSelection READ hasAnnotSelection NOTIFY selectedAnnotChanged)
    Q_PROPERTY(int selectedAnnotTool READ selectedAnnotTool NOTIFY selectedAnnotChanged)
    // How many shapes are selected: 0, 1, or a group (Shift+click, the Edit
    // tool's rubber band, selectAllAnnots). A group's first member is the
    // "primary" the props bar shows; selectedAnnotTool is that one's.
    Q_PROPERTY(int selectedCount READ selectedCount NOTIFY selectedAnnotChanged)
    // Image-space area the selected Callout writes its text into, empty for
    // anything else. The floating text editor tracks it, so the caret sits on
    // the painted glyphs and follows the bubble as previewCalloutText grows it.
    Q_PROPERTY(QRectF textEditRect READ textEditRect NOTIFY textEditRectChanged)
    // OCR text-pick mode (editor): recognized words are highlighted and the
    // user clicks / rubber-bands to select them, then copies. ocrBusy is true
    // while recognition runs; hasOcrSelection gates the "Copy selection" button.
    Q_PROPERTY(bool ocrMode READ ocrMode WRITE setOcrMode NOTIFY ocrChanged)
    Q_PROPERTY(bool ocrBusy READ ocrBusy NOTIFY ocrChanged)
    Q_PROPERTY(bool hasOcrSelection READ hasOcrSelection NOTIFY ocrChanged)
    // Pixel loupe (region overlay): a panel following the cursor
    // with a magnified pixel grid, the hovered pixel highlighted and a
    // position/colour readout — so the user sees the exact pixel a selection
    // edge lands on. Drawn only while picking a region (selectionMode, no
    // tool). Scroll adjusts the zoom (wheelEvent); scrolling out past the
    // minimum hides the loupe. UI chrome only: it is never part of
    // rendered()/renderedSelection().
    Q_PROPERTY(bool pixelLoupe READ pixelLoupe WRITE setPixelLoupe NOTIFY pixelLoupeChanged)
    Q_PROPERTY(int pixelLoupeZoom READ pixelLoupeZoom WRITE setPixelLoupeZoom NOTIFY pixelLoupeZoomChanged)
    // Scrolled out past the minimum zoom: the loupe is hidden and C has no color to copy.
    Q_PROPERTY(bool loupeCollapsed READ loupeCollapsed NOTIFY loupeCollapsedChanged)

public:
    enum Tool {
        None = 0, Pen, Line, Arrow, Rect, Ellipse, Text,
        Blur, Pixelate, Highlight, Step, Crop,
        SmartErase,
        ObjectPick,   // 13 — reserved (removed: was smart-pick overlay tool)
        EditShapes,  // 14 — select a placed annotation to move/resize/restyle/delete it
        PastedImage, // 15 — editor-only image inserted from the system clipboard
        Callout,     // 16 - speech bubble; carries its own text (a.text), typed in place
        Measure,     // 17 — distance/angle ruler retained in the export
        Magnify,     // 18 — loupe: enlarged copy of a dragged source region
        Eyedropper,  // 19 — click a pixel to adopt its colour as the stroke colour
        Spotlight,   // 20 - dims the picture outside a rectangle or ellipse
        CutOut,      // 21 - editor-only: a drag removes a strip of columns or rows
        Sticker      // 22 - editor-only: a click stamps `sticker`, a drag sizes it
    };
    Q_ENUM(Tool)

    // Highlighter sub-mode (Highlight tool). Freehand = translucent marker
    // stroke (follows the pen), Rect = drawn rectangular band, Text = snaps to
    // the OCR text lines the drag crosses, Underline = the same snap, drawn as
    // a solid line under each line (kept in Annot::filled). Persisted via
    // Settings/highlightMode.
    enum HighlightMode { HlFreehand = 0, HlRect = 1, HlText = 2, HlUnderline = 3 };
    Q_ENUM(HighlightMode)

    // arrangeSelected(): where the selected shapes go in the stacking order.
    enum Arrange { BringToFront = 0, BringForward, SendBackward, SendToBack };
    Q_ENUM(Arrange)

    explicit AnnotationCanvas(QQuickItem *parent = nullptr);

    void paint(QPainter *painter) override;

    void setImage(const QImage &img);
    QImage image() const { return m_base; }

    int tool() const { return m_tool; }
    void setTool(int t);
    QColor strokeColor() const { return m_color; }
    bool strokeColorIsAuto() const { return m_strokeAuto; }
    void setStrokeColor(const QColor &c);
    QColor uiAccent() const { return m_uiAccent; }
    void setUiAccent(const QColor &c) { if (m_uiAccent == c) return; m_uiAccent = c; emit uiChromeChanged(); update(); }
    QColor uiScrim() const { return m_uiScrim; }
    void setUiScrim(const QColor &c) { if (m_uiScrim == c) return; m_uiScrim = c; emit uiChromeChanged(); update(); }
    // Screen colour-pick mode: the next click samples the pixel under the
    // cursor from the frozen base image and emits colorPicked, instead of
    // drawing or selecting. Enabled by the colour popup's eyedropper.
    bool colorPicking() const { return m_colorPicking; }
    void setColorPicking(bool on);
    QColor shapeFillColor() const { return m_fillColor; }
    void setShapeFillColor(const QColor &c);
    bool shapeFillEnabled() const { return m_fillEnabled; }
    void setShapeFillEnabled(bool on);
    int strokeWidth() const { return m_strokeWidth; }
    void setStrokeWidth(int w);
    int arrowHeadStyle() const { return m_arrowHeadStyle; }
    void setArrowHeadStyle(int style);
    int highlightMode() const { return m_highlightMode; }
    void setHighlightMode(int mode);
    int measureMode() const { return m_measureMode; }
    void setMeasureMode(int mode);
    // Hole the next Spotlight leaves undimmed: 0 rectangle, 1 ellipse.
    int spotlightShape() const { return m_spotlightShape; }
    // The next Spotlight also blurs the picture outside its hole.
    bool spotlightBlur() const { return m_spotlightBlur; }
    void setSpotlightBlur(bool on);
    void setSpotlightShape(int shape);
    QString sticker() const { return m_sticker; }
    void setSticker(const QString &sticker);
    // The bundled Twemoji file for an emoji sticker
    // ("qrc:/stickers/1f44d.svg"), or "" when it has none.
    Q_INVOKABLE QString stickerArt(const QString &sticker) const;
    // The sticker library (third_party/twemoji/catalog.json and
    // names.<lang>.json), parsed per call: "groups" (Unicode's group names,
    // in English), and per emoji in Unicode order "emoji", "group" (an index
    // into groups), "tones" (its five skin tones, or none), "names" (in
    // `lang`) and "search" (lower-case name and keywords in `lang` and
    // English). An unknown `lang` reads as English.
    Q_INVOKABLE QVariantMap stickerCatalog(const QString &lang) const;
    // The placed Measure annotations, formatted for the clipboard. `format` is
    // "readable" (842 × 317 / 412 px), "plain" (842x317 / 412) or "css"
    // (width: 842px; height: 317px / 412px). One measure per line; "" when none.
    Q_INVOKABLE QString measuresText(const QString &format) const;
    int fontSize() const { return m_fontSize; }
    void setFontSize(int s);
    int stepSize() const { return m_stepSize; }
    void setStepSize(int s);
    QString fontFamily() const { return m_fontFamily; }
    void setFontFamily(const QString &f);
    bool fontBold() const { return m_fontBold; }
    void setFontBold(bool on);
    bool fontItalic() const { return m_fontItalic; }
    void setFontItalic(bool on);
    bool fontUnderline() const { return m_fontUnderline; }
    void setFontUnderline(bool on);
    bool textOutline() const { return m_textOutline; }
    void setTextOutline(bool on);
    QColor textOutlineColor() const { return m_textOutlineColor; }
    void setTextOutlineColor(const QColor &c);
    bool textBackground() const { return m_textBackground; }
    void setTextBackground(bool on);
    QColor textBackgroundColor() const { return m_textBgColor; }
    void setTextBackgroundColor(const QColor &c);
    bool selectionMode() const { return m_selectionMode; }
    bool confirmOnRelease() const { return m_confirmOnRelease; }
    void setConfirmOnRelease(bool on)
    {
        if (m_confirmOnRelease == on) return;
        m_confirmOnRelease = on;
        emit confirmOnReleaseChanged();
    }
    bool clickSelectsAll() const { return m_clickSelectsAll; }
    void setClickSelectsAll(bool on)
    {
        if (m_clickSelectsAll == on) return;
        m_clickSelectsAll = on;
        emit clickSelectsAllChanged();
    }
    void setSelectionMode(bool on);
    QRectF selectionRect() const { return m_selection; }
    bool hasSelection() const { return m_selection.width() > 2 && m_selection.height() > 2; }
    QPointF hoverPoint() const { return m_hoverPoint; }
    bool canUndo() const { return !m_undo.isEmpty(); }
    bool canRedo() const { return !m_redo.isEmpty(); }
    QSize imageSize() const { return m_base.size(); }
    qreal renderScale() const;
    bool hasAnnotSelection() const { return m_selectedAnnot >= 0; }
    int selectedCount() const { return m_selectedAnnot >= 0 ? 1 + int(m_extraSel.size()) : 0; }
    int selectedAnnotTool() const {
        return (m_selectedAnnot >= 0 && m_selectedAnnot < m_items.size())
                   ? int(m_items[m_selectedAnnot].type) : -1;
    }

    Q_INVOKABLE void undo();
    Q_INVOKABLE void redo();
    Q_INVOKABLE void commitText(qreal imgX, qreal imgY, const QString &text);
    // Insert the current GUI clipboard at an image-space point. Images retain
    // their pixels as an annotation; plain text uses the existing Text path.
    Q_INVOKABLE bool pasteClipboard(qreal imgX, qreal imgY);
    // EditShapes: delete the selected annotation(s), nudge them by whole image
    // pixels, or replace a selected Text annotation's string (double-click
    // re-edit). No-ops when nothing / a non-Text shape is selected.
    Q_INVOKABLE void removeSelectedAnnot();
    Q_INVOKABLE void nudgeSelectedAnnot(qreal dx, qreal dy);
    // Turn the selected annotation(s) by `degrees` (clockwise, each about its
    // own centre). Skips a shape that cannot carry an angle (see canRotate).
    Q_INVOKABLE void rotateSelectedAnnot(qreal degrees);
    // Every placed shape, the topmost as the primary.
    Q_INVOKABLE void selectAllAnnots();
    // Copies of the selected shapes, 16 screen px down-right, on top of the
    // stack and selected in their place. One undo step.
    Q_INVOKABLE void duplicateSelected();
    // Restack the selection (an Arrange value) as a block. One undo step.
    Q_INVOKABLE void arrangeSelected(int where);
    Q_INVOKABLE void clearAnnotSelection();
    Q_INVOKABLE void commitTextEdit(const QString &text);
    QRectF textEditRect() const;
    // Live text while the user is still typing into a Callout: the bubble
    // re-wraps and grows on every keystroke instead of jumping at commit time.
    // Costs one undo entry for the whole edit (taken on the first keystroke,
    // so Ctrl+Z lands on the bubble as it was before the typing), and
    // cancelTextEdit takes that entry back out when the edit is abandoned.
    Q_INVOKABLE void previewCalloutText(const QString &text);
    Q_INVOKABLE void cancelTextEdit();
    // Select the topmost annotation at the given image-space point (-1 → none).
    // keepGroup leaves a selection that already holds that shape as it is, so
    // a context menu opened on a group member acts on the whole group.
    Q_INVOKABLE void selectAnnotAt(qreal imgX, qreal imgY, bool keepGroup = false);
    Q_INVOKABLE int annotCount() const { return int(m_items.size()); }
    // One entry per placed shape, bottom of the stack first, for the
    // inspector's shape list: {tool, color, text, number, redactKind, selected}.
    Q_INVOKABLE QVariantList annotationList() const;
    // Select the shape at a stack index, as a click on it would (toggle adds
    // or removes it from the group, as Shift+click does).
    Q_INVOKABLE void selectAnnotIndex(int index, bool toggle = false);

    // OCR text-pick mode.
    bool ocrMode() const { return m_ocrMode; }
    void setOcrMode(bool on);
    // Bumped whenever OCR state is invalidated (mode toggled, base replaced).
    // The async OCR runner captures this before recognizing and drops its
    // result if the value changed meanwhile (a dismissed or superseded pick).
    quint64 ocrSeq() const { return m_ocrSeq; }
    bool ocrBusy() const { return m_ocrBusy; }
    void setOcrBusy(bool on);
    bool hasOcrSelection() const;
    // Called from the OCR callback with the recognized words (image px).
    void setOcrWords(const QVector<OcrWord> &words);
    // Auto-redact's scan ends here: out of text-pick mode, so clicks and
    // Ctrl+A act on the shapes again, with the words kept for its review.
    void leaveOcrModeKeepingWords();
    // Recognized words to redact from. Outside OCR mode only while the base
    // is still the image they were read from (a crop or flatten moves text).
    bool hasOcrWords() const;
    Q_INVOKABLE void ocrSelectAll();
    Q_INVOKABLE void clearOcrMode();
    // Selected words joined in reading order (spaces within a line, newlines
    // between lines).
    Q_INVOKABLE QString ocrSelectedText() const;
    // Turn the transient OCR range into permanent, exportable annotations.
    // A multi-line range becomes one annotation per line and one undo step.
    Q_INVOKABLE bool highlightOcrSelection();
    Q_INVOKABLE bool redactOcrSelection(bool pixelate);
    // Auto-redact: an opaque bar over every match of `kinds` (all of them
    // when empty: e-mail, IP, card number, key...) that findSensitiveText()
    // (SensitiveText.h) finds in the recognized words, as one undo step and
    // without a selection. A match an earlier run already covers is skipped.
    // Returns the number of matches it covered.
    Q_INVOKABLE int autoRedact(const QStringList &kinds = {});
    // Takes every auto-redaction bar of `kind` off again, as one undo step.
    Q_INVOKABLE int removeRedactions(const QString &kind);
    // How many matches of each kind the recognized words hold, covered or not.
    Q_INVOKABLE QVariantMap sensitiveCounts() const;
    // One entry per auto-redacted match, in the order found: {group, kind,
    // text, covered}. Read from the shapes, so undo or a deleted bar can never
    // leave it stale.
    Q_INVOKABLE QVariantList redactions() const;
    Q_INVOKABLE void setRedactionCovered(int group, bool covered);
    // Text-aware Highlight: the editor recognizes glyph boxes and feeds them
    // here so a plain Highlight drag over text snaps to the text line(s).
    // Requested lazily via glyphBoxesRequested() when the Highlight tool is
    // picked; the overlay (no OCR) simply never delivers and stays plain.
    // baseKey: m_base.cacheKey() of the image that was OCR'd; boxes of a base a
    // transform has since replaced are dropped (0 = the current base).
    void setGlyphBoxes(const QVector<OcrWord> &words, qint64 baseKey = 0);
    bool glyphBoxesReady() const { return m_glyphBoxesReady; }
    Q_INVOKABLE void nudgeSelection(qreal dx, qreal dy);
    Q_INVOKABLE void selectAll();
    // Preset the selection (image px, clamped to the image) — the overlay's
    // remember-region preload.
    void setSelectionRect(const QRectF &r);
    Q_INVOKABLE void clearSelection();
    Q_INVOKABLE void applyCrop();
    // Whole-picture transforms. Each bakes the annotations into the pixels
    // first, as one undo step.
    Q_INVOKABLE void rotateImage(bool clockwise);
    Q_INVOKABLE void flipImage(bool horizontally);
    // false, and nothing changes, outside 1..16384 a side or above 64 MP.
    Q_INVOKABLE bool scaleImage(int width, int height);
    // Removes columns (or rows) [from, to) and joins the two sides. false, and
    // nothing changes, for an empty strip or one that would leave no picture.
    Q_INVOKABLE bool cutOut(bool columns, int from, int to);
    // Places the picture in `path` centred on the point, as one undo
    // step. false, and nothing changes, when it does not decode.
    Q_INVOKABLE bool insertImageFile(const QString &path, qreal imgX, qreal imgY);
    // The picture becomes `img` with the annotations baked in, as one undo
    // step - what every whole-picture transform above ends in. False (and
    // nothing changed) for a null `img`.
    bool replaceBaseFlattened(const QImage &img);
    Q_INVOKABLE QPointF toImage(qreal itemX, qreal itemY) const;

    bool pixelLoupe() const { return m_pixelLoupe; }
    void setPixelLoupe(bool on);
    int pixelLoupeZoom() const { return m_pixelLoupeZoom; }
    void setPixelLoupeZoom(int z);
    bool loupeCollapsed() const { return m_loupeCollapsed; }
    // The loupe panel's item-space rect for the current hover point (empty when
    // the loupe is inactive) — public so placement/flip logic is testable.
    QRectF pixelLoupeRect() const;
    // #RRGGBB of the pixel the loupe is centred on, empty while no loupe is
    // showing. The overlay's C key copies it.
    Q_INVOKABLE QString loupeColorHex() const;

    // Final composite at full image resolution (annotations burnt in).
    QImage rendered() const;
    // rendered() cropped to the selection (overlay flow).
    QImage renderedSelection() const;

signals:
    void toolChanged();
    void strokeColorChanged();
    void uiChromeChanged();
    void colorPickingChanged();
    // A pixel was sampled in screen colour-pick mode.
    void colorPicked(const QColor &c);
    void shapeFillColorChanged();
    void shapeFillEnabledChanged();
    void strokeWidthChanged();
    void arrowHeadStyleChanged();
    void fontSizeChanged();
    void stepSizeChanged();
    void fontFamilyChanged();
    void fontBoldChanged();
    void fontItalicChanged();
    void fontUnderlineChanged();
    void textOutlineChanged();
    void textOutlineColorChanged();
    void textBackgroundChanged();
    void textBackgroundColorChanged();
    void selectionModeChanged();
    void confirmOnReleaseChanged();
    void clickSelectsAllChanged();
    void selectionRectChanged();
    void hoverPointChanged();
    void historyChanged();
    // A callout's text changed while typing: the picture changed with no
    // history entry (only the first keystroke takes one).
    void liveTextChanged();
    void imageChanged();
    void renderScaleChanged();
    void textRequested(qreal imgX, qreal imgY);
    // A placed annotation wants its string edited - QML reopens the floating
    // editor at (imgX,imgY) prefilled with `text`; commitTextEdit writes the
    // result back into the selected annotation. For a Callout the editor is a
    // caret over the bubble instead of a box beside it: `textEditRect` is
    // non-empty then, and QML tracks it (see previewCalloutText).
    void textEditRequested(qreal imgX, qreal imgY, const QString &text);
    void textEditRectChanged();
    void selectionConfirmed();
    // Right click off a shape (anywhere, with shapeMenu off) is a quick copy.
    // The editor copies its composite; the screenshot overlay confirms + forces
    // a copy.
    void copyRequested();
    // Item coordinates of a right press on a shape, with shapeMenu on. The
    // selection is not touched: the editor first commits an open text box
    // (commitTextEdit writes into the selected shape), then selects.
    void shapeMenuRequested(qreal x, qreal y);
    void shapeMenuChanged();
    void selectedAnnotChanged();
    void ocrChanged();
    // Emitted when the Highlight tool is selected and no glyph boxes are cached
    // yet — the editor answers by OCR-ing the base and calling setGlyphBoxes().
    void glyphBoxesRequested();
    void highlightModeChanged();
    void measureModeChanged();
    void spotlightShapeChanged();
    void spotlightBlurChanged();
    void stickerChanged();
    void pixelLoupeChanged();
    void pixelLoupeZoomChanged();
    void loupeCollapsedChanged();

protected:
    void mousePressEvent(QMouseEvent *e) override;
    void mouseMoveEvent(QMouseEvent *e) override;
    void mouseReleaseEvent(QMouseEvent *e) override;
    void mouseDoubleClickEvent(QMouseEvent *e) override;
    void hoverMoveEvent(QHoverEvent *e) override;
    void hoverLeaveEvent(QHoverEvent *e) override;
    void wheelEvent(QWheelEvent *e) override;
    void geometryChange(const QRectF &n, const QRectF &o) override;

private:
    struct Annot {
        Tool type = None;
        QRectF rect;                // line tools use topLeft->bottomRight as p1->p2
        QVector<QPointF> points;    // freehand
        QColor color;
        QColor fillColor;           // shape fill (when filled)
        bool filled = false;
        qreal width = 3;
        int arrowHeadStyle = 0;      // 0 filled, 1 open, 2 both ends
        QString text;               // Text tool: may contain '\n' (multi-line)
        QImage image;                // PastedImage: implicitly shared, image-pixel space
        // Magnify: the source region whose pixels the loupe shows; `rect` is
        // the destination. Empty while the source is still being dragged out.
        // PastedImage: the part of `image` shown (a Ctrl crop), in its
        // pixels; empty shows all of it.
        QRectF srcRect;
        // Rotation in degrees, clockwise, about rect.normalized().center().
        // Only the shapes canRotate() accepts ever hold a non-zero angle: the
        // effect tools (Blur/Pixelate/SmartErase/Magnify) sample the base image
        // through their AXIS-ALIGNED rect, so a rotated one would paint pixels
        // that were never under it.
        qreal angle = 0;
        int fontSize = 18;
        QString fontFamily;         // empty = default UI font
        bool bold = true;
        bool italic = false;
        bool underline = false;
        bool outlined = false;      // stroke each glyph with outlineColor
        QColor outlineColor = QColor(0, 0, 0);
        bool textBg = false;        // rounded box behind the text
        QColor textBgColor = QColor(0, 0, 0, 179);
        int number = 0;             // step marker
        bool spotBlur = false;      // Spotlight: blur the picture outside the hole too
        int stepSize = 22;          // step marker badge size (independent of fontSize)
                                    // Step: rect.bottomRight() is the tip of its pointer;
                                    // equal to topLeft() = a plain round badge.
        // Auto-redaction (autoRedact): the detector's kind and a group shared
        // by the bars of one match (a match broken over two lines toggles as
        // one); `text` holds the matched text. `redactOff` = uncovered: an
        // outline in the editor only, left out of every export, so the user
        // can see what was found and cover it again.
        QString redactKind;
        int redactGroup = 0;
        bool redactOff = false;
        // Blur/Pixelate patch cache: recomputing the smooth down/up-scale of the
        // base region on EVERY repaint (i.e. every drag mouse-move) burned
        // milliseconds per patch for byte-identical output. Keyed on the base's
        // cacheKey (changes whenever the shared data is swapped or detached),
        // the rect and the width. mutable: drawAnnot is const.
        mutable QImage fxPatch;
        mutable qint64 fxBaseKey = -1;
        mutable QRectF fxRect;
        mutable qreal fxWidth = -1;
        // Whether the cached patch was built with fast (drag-preview) sampling —
        // when the interactive gesture ends the smooth version is rebuilt once.
        mutable bool fxFast = false;
    };

    // MoveAnnot/ResizeAnnot: drag the selected placed annotation (EditShapes).
    // PendingMoveAnnot: a press that selected/re-hit a shape but has not yet
    // moved — a bare click just selects; a real drag promotes it to MoveAnnot.
    // PendingDraw: a press with a drawing tool that has not moved yet — a real
    // drag promotes it to DrawDrag (beginDraw), a bare click instead
    // selects/deselects the shape under the cursor (direct shape editing
    // without switching to the Edit tool).
    // RotateAnnot: the grip above the selected shape's top edge is being dragged.
    enum DragMode { NoDrag, DrawDrag, PendingDraw, NewSelection, MoveSelection, ResizeSelection,
                    PendingMoveAnnot, MoveAnnot, ResizeAnnot, RotateAnnot, MarqueeAnnot };

    // Start a fresh in-progress annotation for the active tool at `at`
    // (shared by the immediate Pen path and the PendingDraw promotion).
    void beginDraw(const QPointF &at);

    // Start the drag a press on handle `h` of the selected annotation means
    // (index 8 = rotate, anything else = resize).
    void beginHandleDrag(int h, const QPointF &at);

    void pushUndo();
    void resetGlyphBoxes();
    void drawAnnot(QPainter &p, const Annot &a) const;
    void drawCalloutText(QPainter &p, const Annot &a) const;
    // The bubble grown (never shrunk) to hold its own text, anchored on its
    // bottom-left so the tail keeps pointing at what it was aimed at.
    QRectF calloutFittedRect(const Annot &a) const;
    void requestCalloutTextEdit(int index);
    // Click (no drag) with the Callout tool: a default bubble whose tail points
    // at the click, sized by its text from then on.
    void placeCalloutAt(const QPointF &at);
    bool insertImageAnnot(QImage image, const QPointF &centre); // false: nothing inserted
    QImage stickerImage() const;
    void stampSticker(const QPointF &at);
    // `chrome`: the editor's own paint, which also outlines the uncovered
    // auto-redactions that every export leaves out.
    void drawAll(QPainter &p, bool chrome = false) const;
    void drawItem(QPainter &p, const Annot &a, bool chrome) const;
    void drawSpotlights(QPainter &p) const;
    // A stroke drawn as a freehand path (accumulated points) rather than a
    // dragged rect: the Pen, or the Highlight tool in freehand marker mode.
    static bool isFreehandStroke(const Annot &a)
    { return a.type == Pen || (a.type == Highlight && !a.points.isEmpty()); }
    // Image-space bounds of an annotation incl. stroke/arrow-head slack; used
    // to repaint only the dirty region while drag-drawing.
    QRectF annotBoundsImg(const Annot &a) const;
    // annotBoundsImg plus the room the SELECTION chrome takes (the rotation
    // grip stands well above the shape) - the dirty rect while dragging the
    // selected shape, or the grip's stalk is left behind as a trail.
    QRectF annotChromeBoundsImg(const Annot &a) const;
    // Repaint only the given image-space rect (converted to item coords with a
    // small slack for borders/handles) instead of the whole ~MP base — used by
    // the move/resize/selection drags so a 4K capture doesn't get resampled in
    // full every frame.
    void updateImgRect(const QRectF &imgRect);
    // Tight multi-line bounds of a Text annotation (no padding/outline slack).
    QRectF textBoundsImg(const Annot &a) const;
    QFont annotFontFor(const Annot &a) const;
    int hitHandle(const QPointF &imgPos) const; // 0..7 handles, -1 none
    void normalizeSelection();
    // EditShapes helpers. annotAt: reverse-z-order hit-test over m_items,
    // returns the topmost index under imgPos (-1 none). The handle helpers
    // operate on the selected annotation: handlesForSelected fills up to 8
    // handle points (rect-like) or 2 endpoints (line/arrow) and returns the
    // count (0 = move-only: pen/text/step); hitAnnotHandle returns the handle
    // index under imgPos (-1 none). selectAnnot copies the shape's style into
    // the canvas "current" props so the props bar reflects it, then emits.
    int annotAt(const QPointF &imgPos) const;
    // Fills the handle points and returns the count: 8 resize handles for the
    // rect-like shapes, 2 endpoints for line/arrow/measure, 0 for the move-only
    // ones (pen/text/step). A rotatable shape gets ONE more, index 8, the
    // rotation grip sitting above its top edge - so index 8 is always the grip
    // and never a resize handle.
    int handlesForSelected(QPointF out[9]) const;
    int hitAnnotHandle(const QPointF &imgPos) const;
    // Which shapes may carry a non-zero Annot::angle (see the field's comment).
    static bool canRotate(Tool t)
    { return t == Rect || t == Ellipse || t == Callout || t == PastedImage; }
    // Grip distance above the top edge, in image px - constant on SCREEN like
    // the handles themselves, so it does not drift with zoom.
    qreal rotateGripDistImg() const;
    // World point mapped into the annotation's un-rotated space, so every
    // hit-test keeps working on the axis-aligned rect it was written for.
    static QPointF unrotated(const Annot &a, const QPointF &imgPos);
    // Cursor for direct shape editing (resize handle → directional, body →
    // pointing hand, none → arrow). Shared by the Edit tool and the drawing-
    // tool direct-manipulation path so both give the same handle feedback.
    Qt::CursorShape annotEditCursor(const QPointF &imgPos) const;
    void selectAnnot(int index);
    // Select the shape a drag has just placed. Not the same thing as clicking a
    // shape: the props bar already matches it (it was drawn with the live
    // style), so no style backup is taken, and its BODY does not take a press -
    // only its handles do. Overlapping strokes must keep working: a pen stroke
    // started inside the previous one has to draw, not move it.
    void selectDrawn(int index);
    // Restore the user's pre-selection style captured in m_styleBackup. Called
    // from every deselect path so a clicked shape's style can't leak into the
    // drawing defaults. Caller must have already cleared m_selectedAnnot.
    void restoreStyleBackup();
    void applyStyleToSelected(); // push current props onto m_items[m_selectedAnnot]
    // Copy ONE current prop (a PropId) onto `a` - how a group's other members
    // take a style edit.
    void applyPropTo(Annot &a, int propId) const;
    // The selection, primary first. Empty when nothing is selected.
    QVector<int> selectedIndices() const;
    bool isAnnotSelected(int index) const;
    // selectAnnot(primary), then the rest of a group on top of it.
    void selectAnnots(int primary, const QVector<int> &extras);
    // Shift+click: add the shape to the selection or take it out.
    void toggleAnnotSelected(int index);
    static void translateAnnot(Annot &a, const QPointF &d);
    // Arm PendingMoveAnnot for the whole selection from the current press.
    void beginMoveSelected();
    // A style property setter calls this AFTER updating the "current" prop: when
    // a shape is selected it coalesces an undo entry, copies the props onto the
    // selected annotation and repaints. propId groups repeats for coalescing.
    void routeToSelected(int propId);
    void syncSpotlightBlur();
    // Undo coalescing for a repeated edit of the same (shape, property) within
    // a short window — a slider drag becomes one undo entry, not dozens.
    void pushUndoCoalesced(int propId);
    // Smart eraser: rebuilds what the background under `r` most likely looked
    // like, from the pixels AROUND r (never from r itself — the thing being
    // erased is in there). Returns a patch the size of r; null for a degenerate
    // rect or a null base.
    QImage smartErasePatch(const QRect &r, bool fast) const;

    QImage m_base;
    QVector<Annot> m_items;
    struct Snapshot { QImage base; QVector<Annot> items; int stepCounter = 0; };
    static void stripFxCaches(QVector<Snapshot> &stack);
    QVector<Snapshot> m_undo, m_redo;

    int m_tool = None;
    QColor m_color = QColor(QStringLiteral("#FF4757"));
    QColor m_uiAccent = QColor(200, 172, 214); // #C8ACD6 default (unisic accent)
    QColor m_uiScrim = QColor(23, 21, 59);     // #17153B default (unisic primary)
    bool m_colorPicking = false;
    // An explicit color pick disables the highlighter's automatic yellow
    // default (see setTool) — the chosen color is then always drawn as-is.
    bool m_strokeColorTouched = false;
    bool m_strokeAuto = false; // current color set by the auto-swap, not the user
    QColor m_fillColor = QColor(255, 71, 87, 60);
    bool m_fillEnabled = false;
    int m_strokeWidth = 4;
    int m_fontSize = 22;
    QString m_fontFamily;
    bool m_fontBold = true;
    bool m_fontItalic = false;
    bool m_fontUnderline = false;
    bool m_textOutline = false;
    QColor m_textOutlineColor = QColor(0, 0, 0);
    bool m_textBackground = false;
    QColor m_textBgColor = QColor(0, 0, 0, 179);
    int m_stepCounter = 0;
    int m_stepSize = 22;
    int m_arrowHeadStyle = 0;
    int m_highlightMode = HlText; // see HighlightMode; text-snap by default
    int m_measureMode = 0;        // 0 distance line, 1 size box
    int m_spotlightShape = 0;     // 0 rectangle, 1 ellipse
    bool m_spotlightBlur = false;
    // The whole base blurred once for blurring Spotlights, keyed on its
    // cacheKey; one base-sized image (~33 MB at 4K), dropped while no
    // Spotlight blurs.
    mutable QImage m_spotBlurImg;
    mutable qint64 m_spotBlurKey = -1;
    QString m_sticker = QStringLiteral("pointer");
    // The last sticker rendered, so stamping the same one again shares its
    // pixels instead of holding another copy per annotation.
    mutable QString m_stickerKey;
    mutable QImage m_stickerImage;

    // Style snapshot taken when a selection is made from NO selection: a
    // click-select seeds the props bar from the clicked shape, and deselecting
    // must hand the user their own defaults back — not the shape's style.
    Annot m_styleBackup;
    int m_spotShapeBackup = 0;    // m_spotlightShape before the selection seeded it
    bool m_styleBackupValid = false;
    // The current selection came from selectDrawn(), not from a click: handles
    // live, body inert (see selectDrawn). Cleared by any other selection change.
    bool m_drawnSelection = false;

    bool m_selectionMode = false;
    bool m_confirmOnRelease = false;
    bool m_clickSelectsAll = false;
    bool m_shapeMenu = false;
    // A no-arg update() ran since the last paint — the whole texture is dirty
    // and partial updates must not shrink it (see the update() shadow).
    bool m_fullDirty = false;
    // Was anything selected when the current NewSelection press landed? A bare
    // click that DISMISSED an existing rect must not fire the click-captures-
    // full-screen path.
    bool m_pressHadSelection = false;
    QRectF m_selection;
    QPointF m_hoverPoint;
    // Pixel loupe (see the Q_PROPERTYs). m_hoverInside gates it to the screen
    // the pointer is actually on — each monitor's overlay has its own canvas,
    // and a stale loupe must not linger where the pointer left.
    bool m_pixelLoupe = false;
    int m_pixelLoupeZoom = 8;
    // Transient hide state: scrolling out below the minimum zoom collapses the
    // loupe. Not persisted and reset every capture (the canvas is rebuilt), so
    // the loupe always returns next time — only the settings toggle turns it off.
    bool m_loupeCollapsed = false;
    bool m_hoverInside = false;
    bool loupeActive() const;
    int loupeGridCells() const;
    QPoint loupePixel() const;
    void updateLoupeRegion(const QRectF &before);
    // Shadows QQuickPaintedItem::update: a full update() followed by a partial
    // update(rect) in the SAME sync cycle silently downgrades the full repaint
    // to just rect (the private dirtyRect is null == "whole item"; null |= rect
    // becomes rect). Once a full repaint is pending, partial requests re-assert
    // it until paint() delivers. See unisic-qt-qml-gotchas.
    void update(const QRect &rect = QRect());
    QRectF m_lastDragBoundsImg;   // previous m_current bounds during DrawDrag
    // Pen straight-line: while Shift or Ctrl is held mid-stroke, the freehand tail is
    // replaced by a single straight segment from this committed anchor index to
    // the cursor. -1 = not currently in a Shift straight-segment.
    int m_penShiftAnchor = -1;
    DragMode m_drag = NoDrag;
    int m_stepTailIndex = -1;     // the Step whose pointer the held press is dragging
    int m_resizeHandle = -1;
    QPointF m_dragStart;      // image coords
    QRectF m_selStart;
    Annot m_current;
    bool m_drawing = false;
    // True while a SmartErase is being drawn: its patch is rebuilt with fast
    // sampling each frame (drawAnnot) and re-smoothed once on release.
    bool m_fxFast = false;

    // EditShapes selection. A group is the primary plus m_extraSel (never
    // holding the primary); every path that drops the primary clears it.
    int m_selectedAnnot = -1;
    QVector<int> m_extraSel;
    // MoveAnnot: offset already applied to the group's other members.
    QPointF m_groupMoved;
    // The selected shape a Shift+press landed on: deselected if the press
    // ends as a bare click, kept if it turns into a move.
    int m_shiftDeselectOnClick = -1;
    // MarqueeAnnot: the rubber band, image px.
    QRectF m_marquee;
    QRectF m_annotStartRect;               // rect at the start of a move/resize
    QVector<QPointF> m_annotStartPoints;   // pen points at the start of a move
    QRectF m_annotStartSrc;                // a picture's srcRect at the start of a resize
    // Angle between the press point and the shape's own angle, so the grip does
    // not jump to the cursor when the drag starts off-grip.
    qreal m_rotateGrab = 0;
    bool m_suppressStyleToSelected = false;// true while selectAnnot seeds props
    bool m_resizeUndoPending = false;      // push one undo on the resize's first move

    // A Callout's text being typed live (previewCalloutText). The backup is what
    // Escape restores; the index is kept separately because a preview must never
    // rewrite a different shape if the selection moved under it.
    bool m_textEditLive = false;
    int m_textEditIndex = -1;
    QString m_textEditBackup;
    QRectF m_textEditBackupRect;

    // OCR text-pick mode. Glyphs are in reading order; the selection is two
    // CARET positions in [0..N] (a caret at k sits before glyph k), dragged like
    // a text cursor. Selected glyphs = [min..max-1]; equal carets = empty; -1 =
    // no selection. m_ocrLines caches each text segment's contiguous glyph run
    // and its clean band (union of its glyph rects): a text line, cut where a
    // wide gap opens (rebuildOcrLines). It feeds the
    // always-visible selectable-text boxes, line-constrained caret hit-testing,
    // and consistent-height selection bands.
    struct OcrLine { int first = 0; int last = 0; QRectF band; };
    quint64 m_ocrSeq = 0;                  // staleness guard for async OCR results
    bool m_ocrMode = false;
    bool m_ocrBusy = false;
    QVector<OcrWord> m_ocrWords;
    qint64 m_ocrWordsBaseKey = -1;
    QVector<OcrLine> m_ocrLines;
    int m_ocrCaretA = -1;       // anchor caret [0..N]
    int m_ocrCaretB = -1;       // active caret [0..N]
    int m_ocrPressCaret = -1;   // caret under the press, applied on the first drag
    bool m_ocrDragging = false;
    int m_ocrHoverLine = -1;    // line (cache index) hover-highlighted (-1 none)
    bool m_ocrDidDrag = false;  // a press-drag passed the letter-select threshold

    // Text-aware Highlight glyph cache — DISTINCT from m_ocrWords / OCR mode:
    // populated silently so a normal Highlight drag can snap to text without
    // entering the OCR selection overlay.
    QVector<OcrWord> m_glyphBoxes;
    bool m_glyphBoxesReady = false;
    bool m_glyphBoxesRequested = false;  // don't re-ask on every tool switch
    qint64 m_glyphBoxesBaseKey = -1;     // invalidate when the base image changes
    // Snap a plain Highlight drag to per-line text boxes when it lands over
    // detected text. Returns true when it appended snapped annots (the caller
    // then skips the single plain rectangle); false to fall back to a plain rect.
    bool applyTextAwareHighlight(const Annot &drag);
    // Rebuild m_ocrLines from m_ocrWords (contiguous same-line glyph runs,
    // split at wide gaps).
    void rebuildOcrLines();
    // Cache index of the line containing glyph g (-1 if none).
    int ocrLineOfGlyph(int g) const;
    // Line (cache index) nearest an image point, vertical distance dominating;
    // -1 when there are no lines.
    int ocrLineAt(const QPointF &imgPos) const;
    // Is the point actually over line k's text band (with a small margin)?
    bool ocrOverLine(const QPointF &imgPos, int line) const;
    // Caret position [0..N] under an image point: the inter-glyph gap nearest the
    // cursor x, constrained to the line under the cursor. -1 when there is no text.
    int ocrCaretAt(const QPointF &imgPos) const;
    // Nearest glyph on line k to x (for the word double-click). -1 out of range.
    int ocrGlyphAtOnLine(int line, qreal x) const;
    // Expand a glyph index to the inclusive [lo..hi] range of its whole word
    // (word boundary = OcrWord::spaceBefore), within its text line.
    void ocrExpandWord(int i, int &lo, int &hi) const;
    // Union (with slack) of the full line bands touched by the caret range
    // [min..max] — dirties exactly the lines whose selection bars changed.
    QRectF ocrCaretSpanDirty(int cA, int cB) const;
    // Adds one permanent annotation for each text line spanned by the current
    // OCR range. Keeping the batch here ensures highlight/redact share the
    // same endpoint clipping and a single undo snapshot.
    bool addOcrSelectionAnnotations(Tool type, const QColor &color,
                                    bool filled = false, const QColor &fillColor = QColor());
    // The batch core shared by the selection actions and pattern redaction.
    // `glyphs` are indices into m_ocrWords, ascending and deduplicated. One
    // annotation per contiguous same-line RUN — a run breaks on a line change
    // (a multi-line span must not become one rectangle over the blank space
    // between the lines) and equally on an index gap, or two separate matches
    // on one line would merge into a bar covering the untouched text between
    // them. The whole batch is one undo step.
    bool addOcrGlyphAnnotations(const QVector<int> &glyphs, Tool type, const QColor &color,
                                bool filled = false, const QColor &fillColor = QColor());
    QVector<Annot> ocrGlyphBars(const QVector<int> &glyphs, Tool type, const QColor &color,
                                bool filled, const QColor &fillColor) const;
    void commitOcrBars(const QVector<Annot> &bars);
    // Every recognized glyph joined in reading order, one text segment per
    // line (ocrSelectedText's spacing otherwise). When `charToGlyph` is given it is resized to the
    // returned string's length, mapping each character back to its glyph index
    // (-1 for the inserted spaces and newlines) so a regex match over the text
    // can be resolved back to glyph boxes.
    QString ocrAllText(QVector<int> *charToGlyph = nullptr) const;
    // Coalesce-window bookkeeping (see pushUndoCoalesced).
    int m_lastCoalesceProp = -1;
    int m_lastCoalesceIndex = -1;
    QElapsedTimer m_coalesceTimer;
};
