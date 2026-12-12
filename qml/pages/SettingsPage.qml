import QtQuick
import QtQuick.Controls
import QtQuick.Dialogs
import Unisic
import Unisic.Kit
import "../components"

Item {
    objectName: "settingsPage"  // the smoke test drives panes through it
    id: page
    // The full pane, like every other page's grid: a fixed cap left a wide or
    // maximised window half empty to the right of the cards. paneArea is
    // already inset by the page margin, so the cards end flush with Export.
    readonly property int cardWidth: paneArea.width
    property int tab: 0
    // The Capture page's card language: the tiles' hairline, warming on hover
    // where a card is clickable (a search result, a disclosure).
    readonly property color cardBorder: Theme.alpha(Theme.accent, 0.10)
    readonly property color cardBorderHover: Theme.alpha(Theme.accent, 0.32)
    // Capture's rule for the default 1060x700 window: tighter top margin and
    // gaps under 760 px, the mock's sizes once the window has the room.
    readonly property bool compact: height < 760
    readonly property int pageMargin: 40
    readonly property int sectionGap: compact ? 18 : 24

    // A text field is left by Enter or by a press anywhere outside it, not
    // only by Escape or a blank spot. A switch, slider or button consumes its
    // press and takes no focus, so the field kept every keystroke after the
    // user had clearly moved on (user-reported three times: "can't get out of
    // the filename field"). The press side is the MouseArea at the end of
    // this file.
    function leaveTextField() {
        const f = page.Window.activeFocusItem
        if (f && f.cursorRectangle !== undefined)
            f.focus = false
    }
    // TextInput emits accepted and passes Return on, so it lands here; a
    // multi-line TextEdit keeps it for the newline and never does.
    Keys.onReturnPressed: page.leaveTextField()
    Keys.onEnterPressed: page.leaveTextField()

    // { pattern, vars } for the filename template, from the code that expands
    // it. Here rather than at the field because the pane is rebuilt by a Loader
    // and this answer does not change with it.
    readonly property var filenameHelp: {
        // Read for its dependency only: engine.retranslate() re-evaluates qsTr
        // in QML, but these labels come from C++ translate(), so without this a
        // live language switch would leave the chips in the old language.
        void App.settings.uiLanguage
        return App.filenameHelp()
    }

    // Why the whole Updates pane is inert. Two packaging channels own their own
    // updates, for different reasons, and the row hints must say WHICH one is
    // in charge - "updates are managed externally" tells nobody what to run.
    readonly property string externalUpdateHint:
        App.updater.installKind === "aur"
        ? qsTr("This copy came from the AUR - your AUR helper updates it, so Unisic does not check on its own.")
        : App.updater.installKind === "msstore"
        ? qsTr("Microsoft Store installs are updated by the Store - Unisic does not check on its own.")
        : qsTr("Flatpak installs are updated by Flatpak - Unisic does not check on its own.")

    // Read by Main.qml (window.modalOpen): drag-and-drop and Ctrl+V are off
    // while one of this page's dialogs is up, or a dropped file would open an
    // editor window behind it.
    //
    // `visible`, NOT `opened` - the same rule (and reason) as the window-level
    // guard in Main.qml: a Popup with an enter transition (UPatchNotes fades +
    // scales in) is on screen and modal from the moment open() is called, but
    // only reports `opened` once that transition has FINISHED. Reading `opened`
    // left the drop zone live for the whole enter animation, so a drop that
    // landed in those ~600 ms opened an editor behind a modal that was already
    // covering the window. `visible` covers the whole on-screen life, fade-out
    // included, which is the side to err on.
    readonly property bool modalOpen: helpDialog.visible || bgDeleteConfirm.visible || settingsPatchNotes.visible
                                      || settingsSystemCheck.visible || haloColorPopup.visible
                                      || logViewer.visible

    // Free colour choice for the recording halo. Declared at the page root, not
    // inside the row: the row is inside a Flickable, and a popup parented there
    // would be clipped by it.
    UColorPopup {
        id: haloColorPopup
        onPicked: (c) => App.settings.cursorHighlightColor = c
    }

    // Release notes for the running version, opened from the "Current version" row.
    UPatchNotes {
        id: settingsPatchNotes
        version: App.changelogVersion
    }

    // On-demand system/dependency check (the General → Diagnostics button).
    // markSeenOnClose:false — a manual peek must not consume the first-run latch.
    USystemCheck {
        id: settingsSystemCheck
        markSeenOnClose: false
    }

    // General -> Activity log -> View log.
    ULogViewer { id: logViewer }

    // ---- settings search ----
    property string searchQuery: ""
    readonly property bool searchActive: searchQuery.length > 0
    property var searchResults: []
    // Panes are only pulled in for searching once the debounce fires — flipping
    // this on the first keystroke used to instantiate every pane synchronously
    // in one frame, which visibly froze typing.
    property bool searchPanesWanted: false
    // Panes still incubating for the current search (keeps the "no matches"
    // empty state from flashing while results are on their way).
    property int searchPending: 0
    // Set when jumping to a result: the exact row that was clicked in the
    // search list, marked with an accent border + tinted surface for a moment
    // so the eye lands on the one setting it asked for (label-substring
    // matching used to flash every row containing the query).
    property var highlightRow: null
    // Debounced: rebuildSearch walks every pane's full item tree and resets the
    // results Repeater — per keystroke that's a lot of churn for characters the
    // user is still typing. Clearing skips the debounce so leaving search (and
    // jumpTo's searchQuery = "") reacts instantly.
    // Tests `searchQuery.length`, NOT `searchActive`: inside this handler the
    // derived property is still one notification behind (the handler runs
    // before its own binding re-evaluates), so it reports the PREVIOUS state.
    // Reading it here sent both branches the wrong way - the first character
    // typed took the "cleared" branch and never started a search, and clearing
    // the box took the "typing" branch, which re-armed searchPanesWanted 160 ms
    // later and left all nine panes instantiated for the rest of the session -
    // exactly the pin the transient-load comment further down warns about.
    onSearchQueryChanged: {
        if (searchQuery.length > 0) {
            searchDebounce.restart()
        } else {
            searchDebounce.stop()
            searchPanesWanted = false
            rebuildSearch()
        }
    }
    Timer {
        id: searchDebounce
        interval: 160
        onTriggered: {
            page.searchPanesWanted = true
            page.rebuildSearch()
        }
    }
    Timer {
        id: highlightTimer
        interval: 4000
        onTriggered: page.highlightRow = null
    }
    // Latches the pane the user is actually on, one tick after it loads. The
    // Loaders below cannot do it from their own onLoaded: that handler runs
    // synchronously inside the evaluation of the Loader's `active` binding,
    // and `active` reads `touched`, so writing it there re-enters the binding
    // ("Binding loop detected for property active" on every first tab visit).
    // A Timer owned by the page is the safe way to defer it - it is destroyed
    // with the page, so navigating away from Settings in that one tick cannot
    // fire a callback into a torn-down QML context.
    Timer {
        id: latchTimer
        interval: 0
        onTriggered: if (!page.searchActive) { page.latchPane(page.tab); page.refreshSections() }
    }
    // Marks a pane as really visited, so it survives the next tab switch with
    // its scroll position instead of being torn down. jumpTo calls it directly
    // (its pane was already built by search, so no onLoaded will re-fire).
    function latchPane(tabIndex) {
        for (var i = 0; i < paneArea.children.length; ++i) {
            var ld = paneArea.children[i]
            if (ld && ld.tabIndex === tabIndex)
                ld.touched = true
        }
    }
    // ---- the open category's groups in the rail, and the one in view ----
    // [{ title, item }] in pane order, rebuilt when the pane changes. Only the
    // titles visible at that moment: a group that appears later (a gate that
    // flips while the pane is open) shows up on the next visit.
    property var sections: []
    property Flickable sectionPane: null
    property int sectionPick: -1      // the group just clicked, while it stays put
    property real sectionPickY: -1
    function collectSections(obj, out) {
        if (!obj || obj.visible === false)
            return
        if (obj.isSectionTitle === true && obj.text !== "")
            out.push({ title: obj.text, item: obj })
        var kids = obj.children
        for (var i = 0; kids && i < kids.length; ++i)
            collectSections(kids[i], out)
    }
    function refreshSections() {
        var pane = null
        for (var i = 0; i < paneArea.children.length; ++i) {
            var ld = paneArea.children[i]
            if (ld && ld.tabIndex === page.tab && ld.item)
                pane = ld.item
        }
        var out = []
        if (pane)
            collectSections(pane, out)
        sectionPick = -1
        sectionPane = pane
        // One group is no list: there is nothing to jump between.
        sections = out.length > 1 ? out : []
    }
    onTabChanged: Qt.callLater(refreshSections)
    function sectionY(i) {
        return sections[i].item.mapToItem(sectionPane.contentItem, 0, 0).y
    }
    // The last group whose title has scrolled past the top third; the bottom
    // of the pane belongs to the last group, which can never reach the top.
    readonly property int currentSection: {
        var fl = sectionPane
        if (!fl || sections.length === 0)
            return -1
        var y = fl.contentY
        if (sectionPick >= 0 && Math.abs(y - sectionPickY) < 1)
            return sectionPick
        if (y >= fl.contentHeight - fl.height - 1 && y > 0)
            return sections.length - 1
        var cur = 0
        for (var i = 0; i < sections.length; ++i)
            if (sectionY(i) <= y + fl.height / 3) cur = i
        return cur
    }
    function scrollToSection(i) {
        searchQuery = ""
        var fl = sectionPane
        if (!fl || !sections[i])
            return
        fl.contentY = Math.max(0, Math.min(sectionY(i) - Theme.spacingS, fl.contentHeight - fl.height))
        sectionPickY = fl.contentY
        sectionPick = i
    }

    function jumpTo(result) {
        highlightRow = result.row || null
        highlightTimer.restart()
        tab = result.tab
        // Latch the destination pane as a REAL visit: onLoaded won't re-fire
        // (search already built the Loader), so without this the visited pane
        // is torn down on the next tab switch, losing its scroll position.
        latchPane(result.tab)
        if (result.row && result.row.discloser)
            result.row.discloser.expanded = true
        searchQuery = ""
        // Scroll the row's pane so the highlighted match is actually on
        // screen — panes keep their last scroll position, so without this
        // the 4s label tint can flash entirely below the fold.
        if (result.row) Qt.callLater(function () {
            var fl = result.row.parent
            while (fl && fl.contentY === undefined)
                fl = fl.parent
            if (!fl)
                return
            var y = result.row.mapToItem(fl.contentItem, 0, 0).y
            fl.contentY = Math.max(0, Math.min(y - Theme.spacingXL, fl.contentHeight - fl.height))
        })
    }
    function rebuildSearch() {
        // searchQuery, not searchActive - see onSearchQueryChanged. This runs
        // synchronously from that handler on a clear, where searchActive still
        // reads true and would leave the last query's rows referenced.
        if (searchQuery.length === 0) { searchResults = []; searchPending = 0; return }
        var q = searchQuery.toLowerCase()
        var out = []
        var pending = 0
        for (var i = 0; i < paneArea.children.length; ++i) {
            var ld = paneArea.children[i]
            if (!ld || ld.tabIndex === undefined)
                continue
            if (!ld.item) {
                // Still incubating (async search build) — its onLoaded re-runs
                // this rebuild, so the results fill in as panes arrive.
                if (ld.active)
                    pending++
                continue
            }
            collectRows(ld.item, ld.tabIndex, q, out)
        }
        searchPending = pending
        searchResults = out
    }
    // Settings help: "?" badge click. Dialog shows the short summary first
    // (the tooltip text, expanded), then the detailed explanation.
    function showHelp(label, shortText, detail, reason) {
        var t = shortText
        if (detail && detail.length > 0)
            t += "\n\n" + detail
        if (reason && reason.length > 0)
            t += "\n\n⚠ " + qsTr("Grayed out: ") + reason
        helpDialog.title = label
        helpDialog.text = t
        helpDialog.open()
    }
    UConfirmDialog {
        id: bgDeleteConfirm
        title: qsTr("Delete the background removal files?")
        text: qsTr("The model and any ONNX Runtime that Unisic downloaded are removed. Remove background needs them downloaded again.")
        confirmText: qsTr("Delete")
        destructive: true
        onAccepted: App.backgroundRemover.deleteDownloads()
    }
    UConfirmDialog {
        id: helpDialog
        showCancel: false
        confirmText: qsTr("Close")
    }

    function collectRows(obj, tabIdx, q, out) {
        // Skip invisible subtrees (rows/cards whose own gate is off, e.g.
        // "Notification position" with the capture popup disabled) — listing
        // them would produce dead-end jumps. Works because the panes stay
        // effectively visible (transparent + inert) while searching.
        if (!obj || obj.visible === false)
            return
        if (obj.isSettingRow === true && obj.label !== undefined && obj.label.length > 0
            && obj.label.toLowerCase().indexOf(q) >= 0)
            out.push({ label: obj.label, tab: tabIdx, row: obj })
        var kids = obj.children
        for (var i = 0; kids && i < kids.length; ++i)
            collectRows(kids[i], tabIdx, q, out)
    }

    // Tooltip label from a path: basename without the image extension.
    function iconLabel(p) {
        return p.split("/").pop().replace(/\.(svg|svgz|png|jpe?g|webp|xpm|ico)$/i, "")
    }

    // FPS dropdown options (15/30/45/60); snap a stored value to the nearest.
    readonly property var fpsOpts: [15, 30, 45, 60]
    function nearestFps(v) {
        var best = 0, bd = 1e9
        for (var i = 0; i < fpsOpts.length; ++i) {
            var d = Math.abs(fpsOpts[i] - v)
            if (d < bd) { bd = d; best = i }
        }
        return best
    }
    property var micDevices: []
    // Async: pw-dump runs off the GUI thread and returns via onAudioInputDevicesReady.
    function refreshMicDevices() { App.requestAudioInputDevices() }
    Connections {
        target: App
        function onAudioInputDevicesReady(devices) { page.micDevices = devices }
    }
    // Load once on open so persisted, non-reactive helper models are ready
    // before their panes are visited.
    Component.onCompleted: {
        if (App.audioInputListAvailable)
            page.refreshMicDevices()
    }
    readonly property var micDeviceIds: [""].concat(micDevices.map(function(d) { return d.id }))
    readonly property var micDeviceLabels: [qsTr("Default input")].concat(micDevices.map(function(d) { return d.label }))
    readonly property var taskDestinationIds: [""].concat(App.uploads.destinations.map(function(d) { return d.name }))
    readonly property var taskDestinationLabels: [qsTr("Use active destination")].concat(App.uploads.destinations.map(function(d) { return d.name }))

    // Categories in the left rail. One category = one thing the user is trying
    // to configure; everything about that thing lives in that one pane
    // (notifications used to be split across three tabs, editor across two).
    // The Developer category (index 9) only exists in a dev build.
    readonly property var tabNames: {
        var t = [qsTr("General"), qsTr("Capture"), qsTr("Recording"), qsTr("Clips"), qsTr("Editor"),
                 qsTr("After capture"), qsTr("Notifications"), qsTr("Appearance"), qsTr("Hotkeys")]
        if (App.devBuild)
            t.push(qsTr("Developer"))
        return t
    }
    readonly property var tabIcons: {
        var t = ["line-sliders", "line-camera", "line-record", "line-film", "line-pencil",
                 "line-send", "line-bell", "line-palette", "line-keyboard"]
        if (App.devBuild)
            t.push("line-terminal")
        return t
    }

    // Core built-ins (hardcoded in Theme.qml) + themes from <config>/themes —
    // the user's own PLUS the decorative built-ins seeded there as real files
    // (hot-reloaded: the customThemes dependency refreshes the combo as files
    // come and go).
    readonly property var builtinThemeIds: ["system", "unisic", "dark", "light"]
    readonly property var builtinThemeNames: [qsTr("System Theme"), "Unisic", qsTr("Dark"), qsTr("Light")]
    readonly property var themeIds: {
        var a = builtinThemeIds.slice()
        var c = ThemeController.customThemes
        for (var i = 0; i < c.length; ++i) a.push(c[i].id)
        return a
    }
    readonly property var themeNames: {
        var a = builtinThemeNames.slice()
        var c = ThemeController.customThemes
        for (var i = 0; i < c.length; ++i) a.push(c[i].name)
        return a
    }
    readonly property var toolbarPosIds: ["follow", "top-left", "top-center", "top-right",
                                          "middle-left", "middle-center", "middle-right",
                                          "bottom-left", "bottom-center", "bottom-right"]
    readonly property var toolbarPosNames: [qsTr("Follow selection"), qsTr("Top left"), qsTr("Top center"), qsTr("Top right"),
                                            qsTr("Middle left"), qsTr("Middle center"), qsTr("Middle right"),
                                            qsTr("Bottom left"), qsTr("Bottom center"), qsTr("Bottom right")]
    readonly property var popupPosIds: ["top-left", "top-center", "top-right",
                                        "bottom-left", "bottom-center", "bottom-right"]
    readonly property var popupPosNames: [qsTr("Top left"), qsTr("Top center"), qsTr("Top right"),
                                          qsTr("Bottom left"), qsTr("Bottom center"), qsTr("Bottom right")]
    // Watermark gets its OWN list: it supports a true middle-of-image "center"
    // that the notification popup positions (edge-anchored) must not offer.
    readonly property var watermarkPosIds: ["top-left", "top-center", "top-right",
                                            "bottom-left", "bottom-center", "bottom-right", "center"]
    readonly property var watermarkPosNames: [qsTr("Top left"), qsTr("Top center"), qsTr("Top right"),
                                              qsTr("Bottom left"), qsTr("Bottom center"), qsTr("Bottom right"),
                                              qsTr("Center")]

    // The capture-card action buttons (ids, icons, hide/show and reorder) are
    // edited entirely inside UNotifPreview on the Notifications pane now — it
    // owns its own order model and reads/writes notificationActionOrder and
    // hiddenNotifActions directly, so the page keeps no second copy.

    function toolHidden(id) {
        var csv = App.settings.hiddenTools
        return csv ? ("," + csv + ",").indexOf("," + id + ",") >= 0 : false
    }
    function setToolHidden(id, hidden) {
        var csv = App.settings.hiddenTools
        var list = csv ? csv.split(",").filter(function (x) { return x.length > 0 }) : []
        list = list.filter(function (x) { return x !== id })
        if (hidden) list.push(id)
        App.settings.hiddenTools = list.join(",")
    }
    // Tray-menu entries the user hid (CSV of ids in hiddenTrayItems); the same
    // opt-out shape as hiddenTools, so a new entry in a later build shows up
    // on its own.
    function trayItemHidden(id) {
        var csv = App.settings.hiddenTrayItems
        return csv ? ("," + csv + ",").indexOf("," + id + ",") >= 0 : false
    }
    function setTrayItemHidden(id, hidden) {
        var csv = App.settings.hiddenTrayItems
        var list = csv ? csv.split(",").filter(function (x) { return x.length > 0 && x !== id }) : []
        if (hidden) list.push(id)
        App.settings.hiddenTrayItems = list.join(",")
    }
    // Per-tool freedesktop icon-name overrides (JSON map in editorToolIcons).
    // Parsed once per setting change — iconOverride() is called from two
    // bindings on every tool row, and each keystroke in an override field used
    // to re-parse the whole JSON map per call (~40 parses per character).
    readonly property var iconOverrideMap: parseIconOverrides(App.settings.editorToolIcons)
    function parseIconOverrides(j) {
        if (!j) return {}
        try { return JSON.parse(j) } catch (e) { return {} }
    }
    function iconOverride(id) {
        return iconOverrideMap[id] || ""
    }
    function setIconOverride(id, name) {
        var j = App.settings.editorToolIcons
        var m = {}
        if (j) { try { m = JSON.parse(j) } catch (e) { m = {} } }
        if (name && name !== "") m[id] = name; else delete m[id]
        App.settings.editorToolIcons = JSON.stringify(m)
    }

    // One setting, drawn as its own bordered surface card (the welcome-screen
    // "ToggleCard" language applied across all of Settings): the label on top,
    // the one-line `help` summary inline underneath it, and the control on the
    // right. A "?" badge appears only when there is MORE to say (`helpDetail`,
    // or the reason an unavailable row is greyed) — clicking it opens the full
    // in-app help dialog. `footer` holds optional full-width content laid out
    // below the label/control row (the hotkey chip editor uses it so a hotkey
    // stays one card).
    component SettingRow: Rectangle {
        id: settingRow
        readonly property bool isSettingRow: true   // marker for the settings search
        property alias label: labelText.text
        // A line icon (bundled "line-*" name) in a tinted tile left of the
        // label, so a pane reads at a glance. Every row of a pane sets one or
        // none, or the labels stop lining up.
        property string icon: ""
        property string help: ""
        property string helpDetail: ""
        // Capability gating: unavailable options are greyed out (not hidden) with
        // a one-line reason, so a release build still shows what it can't do.
        property bool available: true
        property string hint: ""
        // The DisclosureRow this row hides behind, when it has one. Search
        // jumps open it: collectRows only sees the row because the pane
        // renders every group while searching, and without this the jump would
        // land on a row that collapses back out of sight the moment the query
        // is cleared.
        property var discloser: null
        default property alias control: slot.data
        property alias footer: footerSlot.data
        // The one-line detail shown under the label: the greyed reason when the
        // row is unavailable, otherwise the `help` summary.
        readonly property string detail: (!available && hint !== "") ? hint : help
        readonly property bool hasBadge: helpDetail !== "" || (!available && hint !== "")

        // The row's label speaks for the mute control next to it - UNameBridge
        // owns that rule and explains it. Held by a property, not written as a
        // child: this row's DEFAULT property is redirected to `slot`, so a
        // plain child object would land in the caller's control slot instead.
        readonly property UNameBridge nameBridge: UNameBridge {
            targets: [slot, footerSlot]
            name: labelText.text
            description: settingRow.detail
        }

        // Just jumped to from search: accent border + tinted surface until the
        // highlight timer clears it.
        readonly property bool searchHit: page.highlightRow === settingRow
        // Something on this row is broken right now (a hotkey another owner
        // holds): danger frame and tint until it is resolved.
        property bool problem: false

        width: parent ? parent.width : 0
        implicitHeight: inner.implicitHeight + 2 * Theme.spacingM
        radius: Theme.radiusM
        color: searchHit ? Theme.surfaceHi : problem ? Theme.alpha(Theme.danger, 0.08) : Theme.surface
        border.width: 1
        border.color: searchHit ? Theme.accent : problem ? Theme.danger : page.cardBorder
        Behavior on border.color { ColorAnimation { duration: Theme.animMed } }
        Behavior on color { ColorAnimation { duration: Theme.animMed } }
        // The greying is per-part, not on the whole row: an unavailable row still
        // has to SHOUT its reason and offer its fix, so only the label and the
        // dead control fade (below). Half-opacity over the danger-coloured reason
        // and over the button that fixes it would hide exactly what matters.

        Column {
            id: inner
            x: Theme.spacingM
            y: Theme.spacingM
            width: parent.width - 2 * Theme.spacingM
            spacing: footerSlot.childrenRect.height > 0 ? Theme.spacingS : 0

            Item {
                id: head
                width: parent.width
                // A control wider than the label column it would leave goes
                // under the label: in an 853 px window (1280x800 at 150%) a
                // 240 px drop-down left a label 55 px and a wide one 7 px, one
                // word to a line or nothing at all, in every language.
                readonly property bool stacked: slot.width > (width - Theme.spacingM) / 2
                // Side by side, deliberately independent of slot.height: every
                // control is ≤44px and the label column governs the rest, so the
                // head never needs to grow to the control, and reading
                // slot.height here (slot hugs its childrenRect and is
                // vCenter-anchored to this head) would be a size↔position
                // binding loop. Stacked, the slot is bottom-anchored instead,
                // so its height is free to read.
                height: stacked ? labelCol.implicitHeight + Theme.spacingS + slot.height
                                : Math.max(44, labelCol.implicitHeight)

                Rectangle {
                    id: iconTile
                    visible: settingRow.icon !== ""
                    width: 32; height: 32
                    radius: Theme.radiusS
                    color: Theme.alpha(Theme.accent, 0.14)
                    anchors.left: parent.left
                    anchors.top: head.stacked ? parent.top : undefined
                    anchors.verticalCenter: head.stacked ? undefined : parent.verticalCenter
                    opacity: settingRow.available ? 1.0 : 0.5
                    UIcon {
                        anchors.centerIn: parent
                        name: settingRow.icon
                        size: 18
                        color: Theme.accent
                    }
                }
                Column {
                    id: labelCol
                    anchors.left: parent.left
                    anchors.leftMargin: iconTile.visible ? iconTile.width + 12 : 0
                    anchors.right: head.stacked ? parent.right : slot.left
                    anchors.rightMargin: head.stacked ? 0 : Theme.spacingM
                    anchors.top: head.stacked ? parent.top : undefined
                    anchors.verticalCenter: head.stacked ? undefined : parent.verticalCenter
                    spacing: 3
                    Item {
                        width: parent.width
                        height: labelText.implicitHeight
                        Text {
                            id: labelText
                            anchors.left: parent.left
                            width: Math.max(0, parent.width - (settingRow.hasBadge ? 24 : 0))
                            elide: Text.ElideRight
                            // Briefly tinted when this row was just jumped to from search.
                            color: settingRow.searchHit ? Theme.accent : Theme.textPrimary
                            // The Inspector row's label (InspectorRow.qml).
                            font.pixelSize: 13
                            font.weight: Font.Medium
                            opacity: settingRow.available ? 1.0 : 0.5
                        }
                        Rectangle {
                            id: helpBadge
                            visible: settingRow.hasBadge
                            anchors.left: labelText.left
                            anchors.leftMargin: Math.min(labelText.implicitWidth, labelText.width) + 8
                            anchors.verticalCenter: labelText.verticalCenter
                            width: 16; height: 16; radius: 8
                            color: helpMouse.containsMouse ? Theme.accent : "transparent"
                            border.width: 1
                            border.color: helpMouse.containsMouse ? Theme.accent : Theme.textTertiary
                            z: 10
                            Text {
                                anchors.centerIn: parent
                                text: "?"
                                font.pixelSize: 10
                                font.weight: Font.DemiBold
                                color: helpMouse.containsMouse ? Theme.textOnAccent : Theme.textTertiary
                            }
                            MouseArea {
                                id: helpMouse
                                anchors.fill: parent
                                anchors.margins: -4
                                hoverEnabled: true
                                cursorShape: Qt.PointingHandCursor
                                onClicked: helpBadge.showIt()
                            }

                            function showIt() {
                                page.showHelp(settingRow.label, settingRow.help,
                                              settingRow.helpDetail,
                                              settingRow.available ? "" : settingRow.hint)
                            }
                            activeFocusOnTab: visible
                            Keys.onSpacePressed: (e) => UKeys.activate(e, helpBadge.showIt)
                            Keys.onReturnPressed: (e) => UKeys.activate(e, helpBadge.showIt)
                            Keys.onEnterPressed: (e) => UKeys.activate(e, helpBadge.showIt)
                            Accessible.role: Accessible.Button
                            Accessible.name: qsTr("More about %1").arg(settingRow.label)
                            Accessible.focusable: helpBadge.activeFocusOnTab
                            Accessible.onPressAction: helpBadge.showIt()
                            UFocusRing { inset: 0 }
                        }
                    }
                    Text {
                        id: detailText
                        visible: settingRow.detail !== ""
                        width: parent.width
                        text: settingRow.detail
                        wrapMode: Text.WordWrap
                        color: (!settingRow.available && settingRow.hint !== "")
                               ? Theme.danger : Theme.textSecondary
                        font.pixelSize: Theme.fontS
                    }
                }
                Item {
                    id: slot
                    // Only the CONTROL is disabled on an unavailable row — the "?"
                    // badge must stay clickable so the dialog can explain why.
                    enabled: settingRow.available
                    opacity: settingRow.available ? 1.0 : 0.5
                    anchors.right: parent.right
                    anchors.bottom: head.stacked ? parent.bottom : undefined
                    anchors.verticalCenter: head.stacked ? undefined : parent.verticalCenter
                    // The slot HUGS its control, and is itself centred in the
                    // row - so a control must never anchor itself to the slot's
                    // own centre. childrenRect would then depend on the child's
                    // y, which depends on this height, which is childrenRect:
                    // "QML QQuickItem: Binding loop detected for property
                    // height". Just drop the anchor; the row centres it anyway.
                    width: childrenRect.width
                    height: childrenRect.height
                    onChildrenChanged: settingRow.nameBridge.refresh()
                }
            }
            Item {
                id: footerSlot
                width: parent.width
                height: childrenRect.height
                // NOT greyed out with the row, for the same reason the "?" badge
                // is not: an unavailable row is exactly where a footer offering
                // the FIX has to stay clickable. A footer that must follow the
                // row disables itself - HotkeyRow's chip editor does.
                onChildrenChanged: settingRow.nameBridge.refresh()
            }
        }
    }

    // One hotkey action: the label/help header of a normal setting card, with
    // the full-width multi-binding chip editor as the card's footer — chips read
    // left to right (primary first) and the "+ Add" ghost button is always at
    // the end of the list, which is where the eye expects it.
    component HotkeyRow: SettingRow {
        id: hotkeyRow
        property string shortcuts: ""
        // The hotkeyActions() id, the key into App.hotkeyConflicts.
        property string actionId: ""
        // Replaces the old startup toast: the row itself says who holds the key.
        readonly property string conflictText: {
            var c = App.hotkeyConflicts[actionId]
            if (!c)
                return ""
            if (c.kind === "release")
                return qsTr("%1 is held by the release build of Unisic. Pick another key here, or clear it in that build's settings.").arg(c.keys)
            if (c.kind === "dev")
                return qsTr("%1 is held by the dev build of Unisic. Pick another key here, or clear it in that build's settings.").arg(c.keys)
            if (c.kind === "app")
                return qsTr("%1 is taken by %2. Pick another key, or free it on the Shortcuts page of System Settings.").arg(c.keys).arg(c.owner)
            return qsTr("%1 is taken by another application. Pick another key.").arg(c.keys)
        }
        signal changed(string shortcuts)
        problem: conflictText !== ""
        // The conflict line appears only when a check finds one (startup,
        // an edit, a System Settings change), never as a hover response, so
        // the reflow it causes is a state change, not motion under the pointer.
        footer: Column {
            width: parent ? parent.width : 0
            spacing: Theme.spacingS
            UShortcutList {
                width: parent.width
                enabled: hotkeyRow.available
                opacity: hotkeyRow.available ? 1.0 : 0.45
                shortcuts: hotkeyRow.shortcuts
                onChanged: (t) => hotkeyRow.changed(t)
                // The kit component is app-agnostic: the host supplies the key
                // formatter and reacts to recording start/stop (hotkey suspend).
                formatKey: (key, mods, scan) => App.formatShortcut(key, mods, scan)
                onCaptureStateChanged: (active) => App.setShortcutRecording(active)
            }
            // The bridge hands its name to the list as accessibleName, which the
            // list spends as the description of every chip and recorder. A
            // Binding, because a grouped `nameBridge.name:` on this derived
            // component lost to the base's own binding (measured over AT-SPI).
            Binding {
                target: hotkeyRow.nameBridge
                property: "name"
                value: hotkeyRow.problem ? hotkeyRow.label + ". " + hotkeyRow.conflictText
                                         : hotkeyRow.label
            }
            Text {
                visible: hotkeyRow.problem
                width: parent.width
                text: hotkeyRow.conflictText
                wrapMode: Text.WordWrap
                color: Theme.danger
                font.pixelSize: Theme.fontS
                // Already in the controls' description above.
                Accessible.ignored: true
            }
        }
    }

    // Footer for a row blocked by /dev/input access. Reading input devices is a
    // GROUP membership, not a portal permission: nothing can prompt for it, so a
    // greyed switch with a line of text is all the user ever sees, and "you are
    // not in the input group" reads like the app's fault. Hand over the exact
    // command instead. A Loader, so a row that is fine carries no footer at all
    // (an invisible child would still pad footerSlot's childrenRect).
    component InputFixFooter: Loader {
        id: inputFix
        property string command: ""
        active: command !== ""
        UButton {
            compact: true
            variant: "tonal"
            iconName: "edit-copy"
            text: qsTr("Copy the command")
            onClicked: {
                App.copyText(inputFix.command)
                App.showToast(qsTr("Copied “%1”. Run it in a terminal, then log out and back in.")
                              .arg(inputFix.command))
            }
        }
    }

    // One clickable row that reveals the rows placed under it. Local to this
    // page and not a kit component: a single pane wanting a disclosure is not
    // a design-system control yet, and the rows it hides stay ordinary
    // SettingRows (they only gain `discloser`), so search still reaches them.
    component DisclosureRow: Rectangle {
        id: disc
        property string label: ""
        property string summary: ""
        property bool expanded: false
        function toggle() { disc.expanded = !disc.expanded }

        width: parent ? parent.width : 0
        implicitHeight: discCol.implicitHeight + 2 * Theme.spacingM
        radius: Theme.radiusM
        color: discMouse.containsMouse ? Theme.surfaceTop : Theme.surface
        border.width: 1
        border.color: discMouse.containsMouse ? page.cardBorderHover : page.cardBorder
        Behavior on color { ColorAnimation { duration: Theme.animFast } }
        Behavior on border.color { ColorAnimation { duration: Theme.animFast } }

        Column {
            id: discCol
            x: Theme.spacingM
            y: Theme.spacingM
            // Leaves the chevron its own lane, so a long summary wraps instead
            // of running under it.
            width: parent.width - 2 * Theme.spacingM - 24
            spacing: 3
            Text {
                width: parent.width
                text: disc.label
                elide: Text.ElideRight
                color: Theme.textPrimary
                font.pixelSize: 13
                font.weight: Font.Medium
            }
            Text {
                width: parent.width
                visible: disc.summary !== ""
                text: disc.summary
                wrapMode: Text.WordWrap
                color: Theme.textSecondary
                font.pixelSize: Theme.fontS
            }
        }
        UIcon {
            anchors.right: parent.right
            anchors.rightMargin: Theme.spacingM
            anchors.verticalCenter: parent.verticalCenter
            name: "chevron-down"
            size: 16
            color: Theme.textSecondary
            rotation: disc.expanded ? 180 : 0
            Behavior on rotation { NumberAnimation { duration: Theme.animFast } }
        }
        MouseArea {
            id: discMouse
            anchors.fill: parent
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onClicked: disc.toggle()
        }
        activeFocusOnTab: true
        Keys.onSpacePressed: (e) => UKeys.activate(e, disc.toggle)
        Keys.onReturnPressed: (e) => UKeys.activate(e, disc.toggle)
        Keys.onEnterPressed: (e) => UKeys.activate(e, disc.toggle)
        Accessible.role: Accessible.Button
        Accessible.name: disc.label
        Accessible.description: disc.summary
        Accessible.focusable: true
        Accessible.onPressAction: disc.toggle()
        UFocusRing { inset: 1 }
    }

    // A group heading in the Capture page's language (SectionLabel). Kept as
    // its own name so the 34 headings below did not each need an edit.
    component SectionTitle: SectionLabel {
        readonly property bool isSectionTitle: true   // marker for the rail's group list
        Accessible.role: Accessible.Heading
        Accessible.name: text
        // Capture keeps 12 px between a label and its tiles; the section
        // Column packs its children at spacingS, so the rest is padding.
        bottomPadding: 12 - Theme.spacingS
    }

    // A scrollable settings pane: give it cards as default content.
    component ScrollPane: Flickable {
        id: fl
        anchors.fill: parent
        clip: true
        contentWidth: width
        contentHeight: paneCol.height + Theme.spacingXL
        boundsBehavior: Flickable.StopAtBounds
        flickableDirection: Flickable.VerticalFlick
        ScrollBar.vertical: ScrollBar {
            policy: ScrollBar.AsNeeded
            // A pointer affordance that Tab deliberately never visits (46
            // presses on the Hotkeys pane never reached it) - but assistive
            // tech CAN work it, through the Increase/Decrease actions Qt gives
            // every scroll bar, so it stays in the accessible tree and gets a
            // name instead. Measured before this: role=ScrollBar with an empty
            // name, which reads as a bare "scroll bar" in an element list with
            // nothing saying what it scrolls.
            Accessible.name: qsTr("Settings pane")
            // And it must not advertise a keyboard focus it never takes: Qt
            // appends the SetFocus action to anything whose state says
            // focusable, which is the second half of what the sweep saw.
            Accessible.focusable: false
        }
        default property alias content: paneCol.data
        // A click on the pane's background (a caption, a card's padding) takes
        // focus away from whatever field had it, the way a desktop form does.
        // Declared before the Column so every control still gets its own
        // press first; this only sees what lands on nothing. The press is not
        // accepted, so the Flickable's own drag handling is untouched.
        MouseArea {
            width: fl.contentWidth
            height: Math.max(fl.height, fl.contentHeight)
            onPressed: (m) => { fl.forceActiveFocus(); m.accepted = false }
        }
        Column {
            id: paneCol
            width: fl.width
            spacing: Theme.spacingL
        }
        MiddleScroll { flickable: fl }
        WheelBoost { flickable: fl }
        // Tab must not walk off the bottom of the pane: nothing in Qt scrolls a
        // plain Flickable to its focused child (this is not a ScrollView), so
        // without this the ring left the viewport at the seventh card and every
        // stop after it - "Apply shortcuts" included - was focused off screen.
        // One implementation, in the kit: see FocusScroll.qml.
        FocusScroll { flickable: fl }
    }

    // A settings section: the welcome screen groups per-setting cards under a
    // plain bold header on the flat background rather than boxing a whole
    // section in one big card, so this is a transparent container (no gradient,
    // border or shadow of its own) that just stacks its header + cards. It
    // mirrors UCard's default-content API so a section body — `Column { title;
    // rows }` — drops in unchanged.
    component SettingsGroup: Item {
        default property alias content: groupInner.data
        implicitWidth: groupInner.childrenRect.width
        implicitHeight: groupInner.childrenRect.height
        Item {
            id: groupInner
            anchors.fill: parent
        }
    }

    // One entry in the category rail: icon + label. The active one takes the
    // main rail's and the segmented controls' selected fill (Theme.secondary),
    // hover the raised surface, as everywhere in the Capture page's language.
    component NavItem: Rectangle {
        id: nav
        property string iconName: ""
        property string label: ""
        property bool active: false
        // A group of the open category, listed under it: no icon, its label
        // under the category labels, the active one marked by an accent bar.
        property bool section: false
        signal clicked()
        function _activate() { nav.clicked() }
        width: parent ? parent.width : 180
        height: section ? 30 : 36
        radius: Theme.radiusS
        color: (active && !section) ? Theme.secondary
             : navMouse.containsMouse ? Theme.surfaceTop
             : "transparent"
        Rectangle {
            visible: nav.section && nav.active
            x: 28; width: 2; radius: 1
            height: parent.height - 12
            anchors.verticalCenter: parent.verticalCenter
            color: Theme.accent
        }
        Behavior on color { ColorAnimation { duration: Theme.animFast } }
        Row {
            anchors.left: parent.left
            // A section's label starts under the category labels (12 + 16 icon + 10).
            anchors.leftMargin: nav.section ? 38 : 12
            anchors.verticalCenter: parent.verticalCenter
            spacing: 10
            UIcon {
                name: nav.iconName
                size: 16
                visible: !nav.section
                color: nav.active ? Theme.accent : Theme.textSecondary
                anchors.verticalCenter: parent.verticalCenter
            }
            Text {
                // The rail Flickable clips, so without a width an over-long
                // label is cut mid-glyph instead of elided: German
                // "Benachrichtigungen" lands within a pixel of the old 180 px
                // rail in DemiBold. 12 left margin + 16 icon + 10 spacing, and
                // 10 px of breathing room before the clip edge.
                width: Math.max(0, nav.width - 48)
                elide: Text.ElideRight
                text: nav.label
                color: nav.active ? (nav.section ? Theme.accent : Theme.textPrimary) : Theme.textSecondary
                font.pixelSize: nav.section ? Theme.fontS : 13
                // The kit SidebarItem's weights; the label has a fixed width,
                // so the bolder active weight cannot move anything.
                font.weight: nav.active ? Font.DemiBold : Font.Medium
                anchors.verticalCenter: parent.verticalCenter
            }
        }
        MouseArea {
            id: navMouse
            anchors.fill: parent
            hoverEnabled: true
            cursorShape: Qt.PointingHandCursor
            onClicked: nav._activate()
        }

        // UKeys keeps the window shortcuts (Ctrl+1..7, Ctrl+,) bubbling past a
        // focused rail row.
        activeFocusOnTab: true
        Keys.onSpacePressed: (e) => UKeys.activate(e, nav._activate)
        Keys.onReturnPressed: (e) => UKeys.activate(e, nav._activate)
        Keys.onEnterPressed: (e) => UKeys.activate(e, nav._activate)

        Accessible.role: Accessible.ListItem
        Accessible.name: nav.label
        Accessible.focusable: nav.activeFocusOnTab
        Accessible.selectable: true
        Accessible.selected: nav.active
        Accessible.onPressAction: nav._activate()

        UFocusRing { inset: 1 }
    }

    // Import/Export use the DESKTOP's native file picker (C++ QFileDialog via
    // the platform theme), not a QML FileDialog — the latter fell back to the
    // Basic-styled Qt Quick dialog here, which looked out of place.

    // ---------------- header ----------------
    // The History page's header: title and a line under it on the left, the
    // search and the page's commands on the right, bottom-aligned. Nothing
    // between the two blocks can grow into the other: the title column ends
    // at the actions, and the search field is the one elastic control.
    Item {
        id: header
        anchors.top: parent.top
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.topMargin: page.compact ? 20 : 28
        anchors.leftMargin: page.pageMargin
        anchors.rightMargin: page.pageMargin
        height: Math.max(titleCol.height, headerActions.height)

        Column {
            id: titleCol
            anchors.left: parent.left
            anchors.right: headerActions.left
            anchors.rightMargin: 24
            anchors.bottom: parent.bottom
            spacing: 6
            PageTitle {
                id: titleText
                width: parent.width
                text: qsTr("Settings")
            }
            Text {
                width: parent.width
                wrapMode: Text.WordWrap
                text: qsTr("Browse by category, or search every option at once.")
                color: Theme.textSecondary
                font.pixelSize: 13
            }
        }

        Row {
            id: headerActions
            anchors.right: parent.right
            anchors.bottom: parent.bottom
            spacing: 8

            // Settings search: type to list matching rows across ALL
            // categories; click a result to jump to its pane (label flashes
            // accent for a moment). First in the row, so Tab reaches it before
            // Import and Export, as it did above the rail.
            UTextField {
                id: searchField
                // 240 when the window can afford it, never below 150: the
                // placeholder elides itself, a narrower box stops being usable.
                width: Math.max(150, Math.min(240, header.width - titleText.implicitWidth - 24
                                              - importButton.width - exportButton.width
                                              - 2 * headerActions.spacing))
                height: 36
                anchors.verticalCenter: parent.verticalCenter
                iconName: "magnify"
                placeholder: qsTr("Search settings…")
                text: page.searchQuery
                onEdited: (t) => page.searchQuery = t
            }
            HeaderButton {
                id: importButton
                anchors.verticalCenter: parent.verticalCenter
                iconName: "folder-open"
                text: qsTr("Import")
                onActivated: App.importSettingsDialog()
            }
            HeaderButton {
                id: exportButton
                anchors.verticalCenter: parent.verticalCenter
                iconName: "document-save"
                text: qsTr("Export")
                onActivated: App.exportSettingsDialog()
            }
        }
    }

    // Persistence warning: the config dir isn't writable, so nothing sticks
    // across launches. Tells the user exactly why + where to fix it.
    Rectangle {
        id: persistWarn
        visible: !App.settings.persistent
        anchors.top: header.bottom
        anchors.topMargin: visible ? page.sectionGap : 0
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.leftMargin: page.pageMargin
        anchors.rightMargin: page.pageMargin
        height: visible ? warnText.implicitHeight + 2 * Theme.spacingM : 0
        radius: Theme.radiusM
        color: Theme.alpha(Theme.danger, 0.15)
        border.width: 1
        border.color: Theme.danger
        Text {
            id: warnText
            anchors.left: parent.left; anchors.right: parent.right
            anchors.verticalCenter: parent.verticalCenter
            anchors.margins: Theme.spacingM
            wrapMode: Text.WordWrap
            color: Theme.textPrimary
            font.pixelSize: Theme.fontS + 1
            // Remedy points at the REAL config dir (lowercase ~/.config/unisic,
            // also correct under a custom XDG_CONFIG_HOME) — the legacy
            // capital-U path would fix nothing on a case-sensitive filesystem.
            text: qsTr("⚠ Settings can't be saved. Your config file is not writable, so changes reset every launch. Fix its permissions:\n    sudo chown -R $USER %1")
                  .arg(App.settings.configPath().replace(/\/[^\/]+$/, ""))
        }
    }

    // ---------------- category rail ----------------
    Flickable {
        id: navRail
        anchors.top: persistWarn.bottom
        anchors.topMargin: page.sectionGap
        anchors.left: parent.left
        anchors.leftMargin: page.pageMargin
        anchors.bottom: parent.bottom
        anchors.bottomMargin: Theme.spacingL
        // 200, not 180: the longest category name in the shipped languages is
        // German "Benachrichtigungen" at 138 px in DemiBold, which left the old
        // rail exactly zero margin. The panes give the 20 px up: their cards
        // fill whatever width is left.
        width: 200
        clip: true
        contentWidth: width
        contentHeight: navCol.height
        boundsBehavior: Flickable.StopAtBounds
        // Every rail row is a Tab stop, and at the 560 px minimum window height
        // the last categories are below the rail's fold.
        FocusScroll { flickable: navRail }
        MiddleScroll { flickable: navRail }
        // The rail scrolls like every other pane instead of falling back to
        // Flickable's own wheel physics, which needed a spin per row here.
        WheelBoost { flickable: navRail }
        Column {
            id: navCol
            width: parent.width
            spacing: 2
            Repeater {
                model: page.tabNames
                // A category and, while it is open, its groups right under
                // it (the user's call: they unfold from the tile). Picking a
                // category below an open one moves it up by that list's
                // height; the list is short and the move is the click's result.
                delegate: Column {
                    id: navEntry
                    required property int index
                    required property string modelData
                    readonly property bool open: page.tab === index && !page.searchActive
                    width: parent.width
                    spacing: 2
                    NavItem {
                        label: navEntry.modelData
                        iconName: page.tabIcons[navEntry.index]
                        active: navEntry.open
                        // Picking a category is a navigation intent — leave search.
                        onClicked: { page.searchQuery = ""; page.tab = navEntry.index }
                    }
                    Repeater {
                        model: navEntry.open ? page.sections : []
                        delegate: NavItem {
                            required property int index
                            required property var modelData
                            section: true
                            label: modelData.title
                            active: page.currentSection === index
                            onClicked: page.scrollToSection(index)
                        }
                    }
                }
            }
        }
    }

    // ---------------- panes ----------------
    Item {
        id: paneArea
        anchors.top: navRail.top
        anchors.left: navRail.right
        anchors.leftMargin: 24
        anchors.right: parent.right
        anchors.rightMargin: page.pageMargin
        anchors.bottom: parent.bottom
        anchors.bottomMargin: Theme.spacingL
        clip: true

        // ===== search results (shown instead of the panes while typing) =====
        Flickable {
            id: resultsFlick
            visible: page.searchActive
            // Above the panes, which stay visible-but-transparent during search.
            z: 1
            anchors.fill: parent
            contentWidth: width
            contentHeight: resultsCol.height + Theme.spacingXL
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            // Result rows are Tab stops and a broad query lists far more of
            // them than the viewport holds.
            FocusScroll { flickable: resultsFlick }
            // Search results are setting rows, so they scroll like the panes
            // they came from - the same wheel step, the same middle-drag.
            MiddleScroll { flickable: resultsFlick }
            WheelBoost { flickable: resultsFlick }
            Column {
                id: resultsCol
                width: parent.width
                spacing: Theme.spacingS
                Text {
                    visible: page.searchResults.length === 0 && !searchDebounce.running
                             && page.searchPending === 0
                    text: qsTr("No settings match “%1”").arg(page.searchQuery)
                    color: Theme.textTertiary
                    font.pixelSize: Theme.fontM
                }
                Repeater {
                    model: page.searchResults
                    delegate: Rectangle {
                        id: resultRow
                        required property var modelData
                        function _activate() { page.jumpTo(resultRow.modelData) }
                        width: page.cardWidth
                        height: 46
                        radius: Theme.radiusM
                        color: resMouse.containsMouse ? Theme.surfaceTop : Theme.surface
                        border.width: 1
                        border.color: resMouse.containsMouse ? page.cardBorderHover : page.cardBorder
                        Behavior on color { ColorAnimation { duration: Theme.animFast } }
                        Behavior on border.color { ColorAnimation { duration: Theme.animFast } }
                        Text {
                            anchors.left: parent.left
                            anchors.leftMargin: Theme.spacingM
                            anchors.right: tabChip.left
                            anchors.rightMargin: Theme.spacingM
                            anchors.verticalCenter: parent.verticalCenter
                            text: modelData.label
                            elide: Text.ElideRight
                            color: Theme.textPrimary
                            font.pixelSize: 13
                            font.weight: Font.Medium
                        }
                        // Where the row lives, as the rail names it: the
                        // category's icon and name, quiet, so the result's own
                        // label is what reads first.
                        Row {
                            id: tabChip
                            anchors.right: parent.right
                            anchors.rightMargin: Theme.spacingM
                            anchors.verticalCenter: parent.verticalCenter
                            spacing: 6
                            UIcon {
                                anchors.verticalCenter: parent.verticalCenter
                                name: page.tabIcons[modelData.tab] !== undefined ? page.tabIcons[modelData.tab] : ""
                                size: 14
                                color: Theme.textSecondary
                            }
                            Text {
                                id: chipText
                                anchors.verticalCenter: parent.verticalCenter
                                text: page.tabNames[modelData.tab] !== undefined ? page.tabNames[modelData.tab] : ""
                                color: Theme.textSecondary
                                font.pixelSize: Theme.fontS
                                Accessible.ignored: true
                            }
                        }
                        MouseArea {
                            id: resMouse
                            anchors.fill: parent
                            hoverEnabled: true
                            cursorShape: Qt.PointingHandCursor
                            onClicked: resultRow._activate()
                        }

                        activeFocusOnTab: true
                        Keys.onSpacePressed: (e) => UKeys.activate(e, resultRow._activate)
                        Keys.onReturnPressed: (e) => UKeys.activate(e, resultRow._activate)
                        Keys.onEnterPressed: (e) => UKeys.activate(e, resultRow._activate)
                        Accessible.role: Accessible.ListItem
                        Accessible.name: modelData.label
                        Accessible.description: page.tabNames[modelData.tab] !== undefined
                                                ? page.tabNames[modelData.tab] : ""
                        Accessible.focusable: resultRow.activeFocusOnTab
                        Accessible.onPressAction: resultRow._activate()
                        UFocusRing { inset: 1 }
                    }
                }
            }
        }

        // ===== General (0): language, app behavior, updates =====
        // Lazily built on first visit, then kept alive (preserves scroll
        // position). Nine always-instantiated panes made opening Settings
        // build hundreds of controls for tabs never shown.
        Loader {
            anchors.fill: parent
            readonly property int tabIndex: 0
            // Visible-but-inert while searching: per-row `visible:` gates keep
            // their real values so collectRows can skip hidden rows.
            visible: page.tab === 0 || page.searchPanesWanted
            opacity: (page.tab === 0 && !page.searchActive) ? 1 : 0
            enabled: page.tab === 0 && !page.searchActive
            property bool touched: false
            // Search needs every pane instantiated so it can walk the rows.
            active: touched || visible
            // Search-driven builds incubate asynchronously so even the
            // debounced pane build never stalls typing; a direct tab visit
            // stays synchronous (instant pane on click).
            asynchronous: page.searchActive && !touched
            // Search-driven loads stay transient: latch only a REAL visit, or one
            // search would pin every pane (~thousands of items) for the app lifetime.
            // Latching goes through latchTimer, never straight from here - see
            // the timer's comment for why an inline `touched = true` is a
            // binding loop.
            onLoaded: {
                if (!page.searchActive)
                    latchTimer.restart()
                else
                    Qt.callLater(page.rebuildSearch)
            }
            sourceComponent: ScrollPane {
            // Support banner, the first thing Settings shows. Accent-framed so
            // it reads apart from the option cards below it. It names itself
            // a row so settings search still finds it.
            Rectangle {
                id: supportBanner
                readonly property bool isSettingRow: true
                readonly property string label: qsTr("Support Unisic")
                readonly property string help: qsTr("Unisic is free and open source. A donation helps fund its development.")
                width: page.cardWidth
                height: Math.max(supportText.implicitHeight, donateButton.height) + 2 * Theme.spacingL
                radius: Theme.radiusM
                color: Theme.alpha(Theme.accent, 0.12)
                border.width: 1
                border.color: Theme.alpha(Theme.accent, 0.45)
                Accessible.role: Accessible.Grouping
                Accessible.name: label
                Accessible.description: help
                Column {
                    id: supportText
                    anchors.left: parent.left
                    anchors.right: donateButton.left
                    anchors.margins: Theme.spacingL
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: Theme.spacingXS
                    Text {
                        width: parent.width
                        wrapMode: Text.WordWrap
                        text: supportBanner.label
                        Accessible.ignored: true
                        color: Theme.textPrimary
                        // A Capture tile's title.
                        font.pixelSize: 15
                        font.weight: Font.DemiBold
                    }
                    Text {
                        width: parent.width
                        wrapMode: Text.WordWrap
                        text: supportBanner.help
                        Accessible.ignored: true
                        color: Theme.textSecondary
                        font.pixelSize: Theme.fontS
                    }
                }
                UButton {
                    id: donateButton
                    anchors.right: parent.right
                    anchors.rightMargin: Theme.spacingL
                    anchors.verticalCenter: parent.verticalCenter
                    iconName: "heart"
                    text: qsTr("Donate on Ko-fi")
                    onClicked: Qt.openUrlExternally("https://ko-fi.com/unisic")
                }
            }

            SettingsGroup {
                width: page.cardWidth
                Column {
                    width: parent.width
                    spacing: Theme.spacingS
                    SectionTitle { text: qsTr("General") }
                    SettingRow {
                        label: qsTr("Language")
                        icon: "line-globe"
                        help: qsTr("Language of the Unisic interface.")
                        helpDetail: qsTr("“System” follows your desktop locale. Changing the language applies immediately to the interface; a few system dialogs may only switch after a restart.")
                        UComboBox {
                            width: 180
                            property var ids: ["system", "en", "pl", "es", "it", "fr", "ru", "de", "zh_CN"]
                            // Native names on purpose — every user recognises
                            // their own language regardless of the current UI.
                            model: [qsTr("System"), "English", "Polski", "Español", "Italiano", "Français", "Русский", "Deutsch", "简体中文"]
                            currentIndex: Math.max(0, ids.indexOf(App.settings.uiLanguage))
                            onActivated: (i) => App.settings.uiLanguage = ids[i]
                        }
                    }
                    SettingRow {
                        label: qsTr("Closing the window minimizes to tray")
                        icon: "line-tray"
                        help: qsTr("Close button hides to the tray instead of quitting.")
                        helpDetail: qsTr("The app keeps running in the background: global hotkeys, uploads and recordings stay active. Quit for real from the tray icon's menu.")
                        USwitch { checked: App.settings.minimizeToTrayOnClose; onToggled: (c) => App.settings.minimizeToTrayOnClose = c }
                    }
                    SettingRow {
                        label: qsTr("Start at login (minimized to tray)")
                        icon: "line-power"
                        help: qsTr("Launches Unisic automatically when you log in.")
                        helpDetail: qsTr("Creates an XDG autostart entry that starts the app hidden in the tray, so hotkeys work right away without a visible window.")
                        USwitch { checked: App.autostartEnabled; onToggled: (c) => App.autostartEnabled = c }
                    }
                }
            }

            SettingsGroup {
                width: page.cardWidth
                Column {
                    width: parent.width
                    spacing: Theme.spacingS
                    SectionTitle { text: qsTr("Updates") }
                    SettingRow {
                        label: qsTr("Current version")
                        icon: "line-tag"
                        help: qsTr("The Unisic version you are running. Click it to see what's new.")
                        Text {
                            id: settingsVersion
                            height: 44
                            verticalAlignment: Text.AlignVCenter
                            text: "v" + App.appVersion
                                  + (App.buildNumber === "dev" ? " · dev" : " · build " + App.buildNumber)
                                  + (App.buildDate ? " · " + App.buildDate : "")
                            color: settingsVersionMouse.containsMouse ? Theme.accent : Theme.textSecondary
                            font.pixelSize: Theme.fontM

                            // Same action as the sidebar's app card, so it gets
                            // the same treatment: one entry point for pointer,
                            // keyboard and assistive tech.
                            function _activate() {
                                settingsPatchNotes.open()
                                App.markPatchNotesSeen()
                            }

                            MouseArea {
                                id: settingsVersionMouse
                                anchors.fill: parent
                                hoverEnabled: true
                                cursorShape: Qt.PointingHandCursor
                                onClicked: settingsVersion._activate()
                            }

                            // UKeys keeps the window's Ctrl+1..7, Ctrl+, and
                            // Ctrl+/ bubbling past a focused version label.
                            activeFocusOnTab: true
                            Keys.onSpacePressed: (e) => UKeys.activate(e, settingsVersion._activate)
                            Keys.onReturnPressed: (e) => UKeys.activate(e, settingsVersion._activate)
                            Keys.onEnterPressed: (e) => UKeys.activate(e, settingsVersion._activate)
                            Accessible.role: Accessible.Button
                            Accessible.name: qsTr("Open the release notes")
                            Accessible.focusable: settingsVersion.activeFocusOnTab
                            Accessible.onPressAction: settingsVersion._activate()
                            // Inset, not outset: this label is 44 px tall (the
                            // row's control height), so a ring inside its own
                            // bounds clears the glyphs on its own.
                            UFocusRing { hostRadius: Theme.radiusS; inset: 0 }
                        }
                    }
                    SettingRow {
                        available: App.buildNumber !== "dev" && !App.updater.updatesManagedExternally
                        hint: App.updater.updatesManagedExternally
                              ? page.externalUpdateHint
                              : qsTr("Automatic checks are disabled in dev builds.")
                        label: qsTr("Automatic updates")
                        icon: "line-refresh"
                        help: qsTr("Checks for a new release shortly after startup and once a day, then installs it in the background.")
                        helpDetail: qsTr("Only the latest release version is fetched from the GitHub API - nothing about you or your system is sent. AppImage installs are downloaded and swapped in place automatically; the new version starts on the next launch (or via the tray's Restart entry). Package installs are updated by the system package manager instead.")
                        USwitch {
                            checked: App.settings.autoCheckUpdates
                            onToggled: (c) => App.settings.autoCheckUpdates = c
                        }
                    }
                    SettingRow {
                        available: App.buildNumber !== "dev" && !App.updater.updatesManagedExternally
                        hint: App.updater.updatesManagedExternally ? page.externalUpdateHint : ""
                        label: qsTr("Update channel")
                        icon: "line-branch"
                        help: qsTr("Which releases to offer: stable only, or the newest including pre-releases.")
                        helpDetail: qsTr("Beta fetches the most recent GitHub release even when it is marked a pre-release, so you get new features earlier at the cost of stability.")
                        UComboBox {
                            width: 160
                            model: [qsTr("Stable"), qsTr("Beta")]
                            readonly property var ids: ["stable", "beta"]
                            currentIndex: Math.max(0, ids.indexOf(App.settings.updateChannel))
                            onActivated: (i) => App.settings.updateChannel = ids[i]
                        }
                    }
                    SettingRow {
                        // Not just disabled: with another channel owning updates
                        // there is nothing this button could do that "flatpak
                        // update" / the user's AUR helper does not do better,
                        // and the row below says so.
                        available: !App.updater.updatesManagedExternally
                        hint: page.externalUpdateHint
                        label: qsTr("Check now")
                        icon: "line-search"
                        help: qsTr("Ask GitHub for the latest release immediately.")
                        UButton {
                            compact: true
                            variant: "tonal"
                            text: App.updater.busy && !App.updater.downloading
                                  ? qsTr("Checking…") : qsTr("Check now")
                            enabled: !App.updater.busy
                            onClicked: App.updater.checkNow()
                        }
                    }
                    Text {
                        visible: App.updater.statusText !== ""
                        width: parent.width
                        wrapMode: Text.WordWrap
                        text: App.updater.statusText
                        color: Theme.textTertiary
                        font.pixelSize: Theme.fontS
                    }
                    Column {
                        visible: App.updater.updateAvailable
                        width: parent.width
                        spacing: Theme.spacingS
                        Text {
                            width: parent.width
                            wrapMode: Text.WordWrap
                            text: qsTr("Version %1 is available").arg(App.updater.latestVersion)
                            color: Theme.accent
                            font.pixelSize: Theme.fontM
                            font.weight: Font.DemiBold
                        }
                        Row {
                            spacing: Theme.spacingM
                            UButton {
                                // AppImage in a writable location: the download starts by
                                // itself on discovery — this button is the manual retry.
                                visible: App.updater.canSelfUpdate && !App.updater.restartPending
                                text: App.updater.downloading
                                      ? qsTr("Downloading… %1%").arg(Math.round(App.updater.downloadProgress * 100))
                                      : qsTr("Update now")
                                enabled: !App.updater.busy
                                onClicked: App.updater.downloadAndInstall()
                            }
                            UButton {
                                // Native package: run install.sh in a terminal (sudo there).
                                visible: App.updater.canInstallViaScript && !App.updater.restartPending
                                text: qsTr("Install now")
                                enabled: !App.updater.busy
                                onClicked: App.updater.installViaScript()
                            }
                            UButton {
                                visible: App.updater.restartPending
                                text: qsTr("Restart now")
                                onClicked: App.updater.restartNow()
                            }
                        }
                        Text {
                            // No in-place self-update here. Native packages CAN still be
                            // updated now via install.sh (the "Install now" button above);
                            // a read-only AppImage needs its owner to swap it.
                            visible: !App.updater.canSelfUpdate
                            width: parent.width
                            wrapMode: Text.WordWrap
                            text: App.buildNumber === "dev"
                                  ? qsTr("Self-update is disabled in dev builds.")
                                  : App.updater.installKind === "flatpak"
                                    ? qsTr("Flatpak keeps this install up to date - run \"flatpak update\" or let your software center do it.")
                                    : App.updater.installKind === "msstore"
                                    ? page.externalUpdateHint
                                    : App.updater.installKind === "aur"
                                    ? qsTr("Your AUR helper keeps this install up to date - run \"paru -Syu\", \"yay -Syu\" or whichever helper you use.")
                                    : App.updater.installKind === "appimage"
                                    ? qsTr("The AppImage location is read-only - it can't update itself from here.")
                                    : App.updater.canInstallViaScript
                                      ? qsTr("\"Install now\" opens a terminal and asks for your password to install the new package. Your package manager will also update it in time.")
                                      : qsTr("This install updates natively through your package manager (the package set up its repository).")
                            color: Theme.textTertiary
                            font.pixelSize: Theme.fontS
                        }
                    }
                }
            }

            SettingsGroup {
                id: statsGroup
                width: page.cardWidth
                property var stats: App.captureStats()
                // A capture lands in history right after it is counted.
                Connections {
                    target: App.history
                    function onRowsInserted() { statsGroup.stats = App.captureStats() }
                }
                Column {
                    width: parent.width
                    spacing: Theme.spacingS
                    SectionTitle { text: qsTr("Statistics") }
                    SettingRow {
                        label: qsTr("Screenshots taken")
                        icon: "line-chart"
                        help: statsGroup.stats.readable
                              ? qsTr("%1 today, %2 this month, %3 this year, %4 in all.")
                                    .arg(statsGroup.stats.today).arg(statsGroup.stats.month)
                                    .arg(statsGroup.stats.year).arg(statsGroup.stats.total)
                              : qsTr("The statistics file could not be read. The next screenshot starts a new count and keeps the old file beside it.")
                        helpDetail: qsTr("Unisic counts your screenshots per day in a file named unisic.stats: dates and numbers only, no file names or images. Drop that file on unisic.app/stats to see an activity chart and a review of your year. The page reads the file in your browser and nothing is uploaded.")
                        Row {
                            spacing: Theme.spacingS
                            UIconButton {
                                iconName: "folder-open"; iconSize: 15
                                width: 34; height: 34
                                tooltip: qsTr("Show statistics file")
                                onClicked: App.showInFileManager(statsGroup.stats.path)
                            }
                            UIconButton {
                                iconName: "globe"; iconSize: 15
                                width: 34; height: 34
                                tooltip: qsTr("Open unisic.app/stats")
                                onClicked: Qt.openUrlExternally("https://unisic.app/stats/")
                            }
                        }
                    }
                }
            }

            SettingsGroup {
                width: page.cardWidth
                Column {
                    width: parent.width
                    spacing: Theme.spacingS
                    SectionTitle { text: qsTr("Diagnostics") }
                    SettingRow {
                        label: qsTr("System check")
                        icon: "line-check-circle"
                        help: qsTr("Check that every packaged runtime tool is present.")
                        helpDetail: qsTr("Unisic packages include or require FFmpeg, wl-clipboard and the OCR data packs. If one is missing, the installation is incomplete; the check names what must be repaired.")
                        UButton {
                            compact: true
                            variant: "tonal"
                            text: qsTr("Run system check")
                            onClicked: settingsSystemCheck.open()
                        }
                    }
                    SettingRow {
                        label: qsTr("Welcome screen")
                        icon: "line-sparkle"
                        help: qsTr("Reopen the short setup card shown on the first launch.")
                        helpDetail: qsTr("Lists the shortcuts that are bound, where captures are saved and what happens after each one, and lets you change the theme, language and after-capture actions. Opening it from here never changes anything on its own - leave it with Skip and nothing is touched.")
                        UButton {
                            compact: true
                            variant: "tonal"
                            text: qsTr("Show welcome screen")
                            onClicked: App.showWelcome()
                        }
                    }
                    SettingRow {
                        label: qsTr("Diagnostics")
                        icon: "line-pulse"
                        help: qsTr("Copy a text summary of your setup for a bug report.")
                        helpDetail: qsTr("Copies your Unisic and Qt versions, desktop and session, compiled-in features and detected tools to the clipboard. Nothing is sent anywhere - you paste it into an issue yourself.")
                        UButton {
                            compact: true
                            variant: "tonal"
                            iconName: "edit-copy"
                            text: qsTr("Copy diagnostics")
                            onClicked: { App.copyText(App.systemDiagnostics()); App.showToast(qsTr("Diagnostics copied")) }
                        }
                    }
                    SettingRow {
                        label: qsTr("Activity log")
                        icon: "line-file-text"
                        help: qsTr("See, filter or copy what Unisic has been doing this run.")
                        helpDetail: qsTr("Unisic keeps the last few hundred log lines and writes them to a file, so a crash still leaves something to attach. Passwords, upload tokens and your home folder are removed before anything is stored, and nothing is ever sent anywhere - you paste it into an issue yourself. The file is kept for this run and the one before it.")
                        // Icons with their names as tooltips, as on the sound
                        // rows: three labelled buttons are wider than the card
                        // leaves the label in every language but English, and
                        // the label column ran under them. The slot is a plain
                        // Item, so the buttons need a Row to sit side by side.
                        Row {
                            spacing: Theme.spacingS
                            UIconButton {
                                iconName: "magnify"; iconSize: 15
                                width: 34; height: 34
                                tooltip: qsTr("View log")
                                onClicked: logViewer.open()
                            }
                            UIconButton {
                                iconName: "edit-copy"; iconSize: 15
                                width: 34; height: 34
                                tooltip: qsTr("Copy with log")
                                onClicked: { App.copyText(App.diagnosticsWithLog()); App.showToast(qsTr("Diagnostics and log copied")) }
                            }
                            UIconButton {
                                iconName: "folder-open"; iconSize: 15
                                width: 34; height: 34
                                tooltip: qsTr("Show log file")
                                onClicked: App.showLogInFileManager()
                            }
                        }
                    }
                }
            }

        }
        }

        // ===== Capture (1): taking the shot — behavior, the selection
        // overlay, and what happens right after (the pipeline). =====
        Loader {
            anchors.fill: parent
            readonly property int tabIndex: 1
            visible: page.tab === 1 || page.searchPanesWanted
            opacity: (page.tab === 1 && !page.searchActive) ? 1 : 0
            enabled: page.tab === 1 && !page.searchActive
            property bool touched: false
            active: touched || visible
            // Search-driven builds incubate asynchronously so even the
            // debounced pane build never stalls typing; a direct tab visit
            // stays synchronous (instant pane on click).
            asynchronous: page.searchActive && !touched
            // Search-driven loads stay transient: latch only a REAL visit, or one
            // search would pin every pane (~thousands of items) for the app lifetime.
            // Latching goes through latchTimer, never straight from here - see
            // the timer's comment for why an inline `touched = true` is a
            // binding loop.
            onLoaded: {
                if (!page.searchActive)
                    latchTimer.restart()
                else
                    Qt.callLater(page.rebuildSearch)
            }
            sourceComponent: ScrollPane {
            SettingsGroup {
                width: page.cardWidth
                Column {
                    width: parent.width
                    spacing: Theme.spacingS
                    SectionTitle { text: qsTr("Capture behavior") }
                    SettingRow {
                        label: qsTr("Capture delay")
                        icon: "line-timer"
                        help: qsTr("Waits this long before taking the capture.")
                        helpDetail: qsTr("Gives you time to open menus or tooltips that would close when the capture UI appears. Applies to every capture mode, including hotkeys.")
                        UValueCombo {
                            width: 130
                            values: [0, 50, 100, 200, 300, 500, 1000, 2000, 3000, 5000, 10000]
                            from: 0; to: 10000
                            suffix: " ms"
                            value: App.settings.captureDelayMs
                            onChanged: (v) => App.settings.captureDelayMs = v
                        }
                    }
                    SettingRow {
                        label: qsTr("Hide Unisic while capturing")
                        icon: "line-eye-off"
                        help: qsTr("Takes the Unisic window off screen so it never lands in the shot.")
                        helpDetail: qsTr("Applies when the Unisic window is in front as a capture or recording starts, and the window comes back as soon as it ends. A window behind another app stays where it is, because showing it again would bring it to the front. Turn this off only when Unisic itself is the subject, for example when taking documentation screenshots.")
                        USwitch { checked: App.settings.hideWindowOnCapture; onToggled: (c) => App.settings.hideWindowOnCapture = c }
                    }
                    SettingRow {
                        label: qsTr("Include mouse cursor")
                        icon: "line-cursor"
                        help: App.capScreenshotCursor ? qsTr("Draws the mouse pointer into the capture.") : qsTr("The plain Screenshot portal cannot include the cursor on this desktop.")
                        helpDetail: qsTr("KWin ScreenShot2, grim and recording ScreenCast streams support cursor embedding. The plain portal Screenshot API does not expose a cursor mode.")
                        USwitch { checked: App.settings.includeCursor; enabled: App.capScreenshotCursor || App.devBuild; onToggled: (c) => App.settings.includeCursor = c }
                    }
                    SettingRow {
                        label: qsTr("Do not disturb while capturing")
                        icon: "line-moon"
                        help: App.capDoNotDisturb
                              ? qsTr("Temporarily pauses desktop notifications during captures and recordings.")
                              : qsTr("Available on KDE Plasma; this desktop does not expose the compatible notification inhibitor.")
                        helpDetail: qsTr("The previous notification state is restored as soon as capture stops, fails, or is canceled. Encoding and uploads do not keep notifications paused.")
                        USwitch {
                            checked: App.settings.doNotDisturbWhileCapturing
                            enabled: App.capDoNotDisturb || App.devBuild
                            onToggled: (c) => App.settings.doNotDisturbWhileCapturing = c
                        }
                    }
                    SettingRow {
                        label: qsTr("Capture on release")
                        icon: "line-click"
                        help: qsTr("Takes the screenshot the moment you release the selection.")
                        helpDetail: qsTr("Region screenshots only: releasing the mouse button after drawing the selection captures immediately - no Enter, double-click or toolbar button. This skips the on-overlay annotation stage (you can still annotate afterwards in the editor). Picking a GIF recording region is unaffected and keeps its Start button.")
                        USwitch { checked: App.settings.captureOnRelease; onToggled: (c) => App.settings.captureOnRelease = c }
                    }
                    SettingRow {
                        label: qsTr("Keep region between captures")
                        icon: "line-rect"
                        help: qsTr("The selection overlay opens with your last region already selected.")
                        helpDetail: qsTr("Region screenshots only: the rectangle of your most recent region capture is pre-selected on its screen, so repeating a shot is just Enter (or a drag to adjust). The rectangle survives an app restart. The tray menu and `unisic --recapture` still repeat it without opening the overlay at all.")
                        USwitch { checked: App.settings.rememberRegion; onToggled: (c) => App.settings.rememberRegion = c }
                    }
                    SettingRow {
                        label: qsTr("Full screen captures")
                        icon: "line-monitor"
                        help: qsTr("What the full-screen capture takes: every monitor, or the one under the cursor.")
                        helpDetail: qsTr("“All monitors” grabs the whole workspace stitched together. “Screen under cursor” grabs only the monitor the pointer is on - handy on multi-monitor setups. Applies to the hotkey, the tray entry and `unisic --fullscreen` alike; the tray's dedicated screen-under-cursor entry and `unisic --monitor` always take a single screen.")
                        UComboBox {
                            width: 200
                            model: [qsTr("All monitors"), qsTr("Screen under cursor")]
                            readonly property var ids: ["workspace", "screen"]
                            currentIndex: Math.max(0, ids.indexOf(App.settings.fullscreenScope))
                            onActivated: (i) => App.settings.fullscreenScope = ids[i]
                        }
                    }
                    SettingRow {
                        label: qsTr("Measurement copy format")
                        icon: "line-ruler"
                        help: qsTr("How the ruler's sizes are written when you press Ctrl+C.")
                        helpDetail: qsTr("The Measure tool copies its measurements as text. Readable: “842 × 317” / “412 px”. Plain: “842x317” / “412”. CSS: “width: 842px; height: 317px”.")
                        UComboBox {
                            width: 200
                            model: [qsTr("Readable (842 × 317)"), qsTr("Plain (842x317)"), qsTr("CSS")]
                            readonly property var ids: ["readable", "plain", "css"]
                            currentIndex: Math.max(0, ids.indexOf(App.settings.measureCopyFormat))
                            onActivated: (i) => App.settings.measureCopyFormat = ids[i]
                        }
                    }
                }
            }

            SettingsGroup {
                width: page.cardWidth
                Column {
                    width: parent.width
                    spacing: Theme.spacingS
                    SectionTitle { text: qsTr("Capture overlay") }
                    // The overlay can only be seen by starting a capture, over
                    // whatever happens to be on screen and holding an exclusive
                    // keyboard grab - so the options below were invisible until
                    // you committed to a shot, and the toolbar drop-down and the
                    // mode badge went unnoticed entirely (user-reported). The
                    // mock draws them all instead, live. The mode picker drives
                    // only the picture; it saves nothing.
                    Column {
                        width: parent.width
                        spacing: Theme.spacingS
                        UOverlayPreview {
                            id: overlayPreview
                            width: parent.width
                            // The picked mode lives here, not in the combo:
                            // UComboBox only EMITS activated and leaves
                            // currentIndex to its consumer, so a plain
                            // currentIndex binding never moves.
                            property int modeIndex: 0
                            purpose: overlayPreview.modes[modeIndex].id
                        }
                        Row {
                            spacing: Theme.spacingS
                            Text {
                                text: qsTr("Preview mode")
                                color: Theme.textSecondary
                                font.pixelSize: Theme.fontM
                                anchors.verticalCenter: parent.verticalCenter
                            }
                            UComboBox {
                                width: 200
                                model: overlayPreview.modes.map((m) => m.label)
                                currentIndex: overlayPreview.modeIndex
                                onActivated: (i) => overlayPreview.modeIndex = i
                                Accessible.name: qsTr("Preview mode")
                            }
                        }
                        Text {
                            width: parent.width
                            wrapMode: Text.WordWrap
                            text: qsTr("A mock screen, not a capture: every setting in this card is drawn here as you change it. Switch the mode to see what the overlay looks like when a hotkey starts a measurement or a recording instead of a screenshot.")
                            color: Theme.textTertiary
                            font.pixelSize: Theme.fontS
                        }
                    }
                    SettingRow {
                        label: qsTr("Toolbar position")
                        icon: "line-layout"
                        help: qsTr("Where the annotation toolbar sits on the selection overlay.")
                        helpDetail: qsTr("“Follow selection” keeps it glued to the selected region; the fixed positions pin it to a screen edge, which helps when it keeps covering what you select.")
                        UComboBox {
                            width: 200
                            model: page.toolbarPosNames
                            currentIndex: Math.max(0, page.toolbarPosIds.indexOf(App.settings.overlayToolbarPosition))
                            onActivated: (i) => App.settings.overlayToolbarPosition = page.toolbarPosIds[i]
                        }
                    }
                    SettingRow {
                        label: qsTr("Toolbar icon size")
                        icon: "line-resize"
                        help: qsTr("How big the tool icons on the selection overlay are.")
                        helpDetail: qsTr("The icons are drawn for 24 px, where their lines are cleanest. At other sizes thin diagonal lines can look a little softer or jagged.")
                        UValueCombo {
                            width: 110
                            values: [16, 18, 20, 22, 24, 26]
                            from: 16; to: 26
                            suffix: " px"
                            value: ToolCatalog.overlayIconSize
                            accessibleName: qsTr("Toolbar icon size")
                            // A typed odd size is stored as the even one it draws at.
                            onChanged: (v) => App.settings.overlayIconSize = Math.round(v / 2) * 2
                        }
                    }
                    SettingRow {
                        label: qsTr("Show which capture mode is running")
                        icon: "line-info"
                        help: qsTr("A mode indicator and a colored screen frame on the selection overlay.")
                        helpDetail: qsTr("The overlay looks the same whether you are taking a screenshot, measuring, reading text or starting a recording, so a mis-fired hotkey only shows itself once the shot is taken - or the recording has already started. With this on, the mode is drawn on the overlay (as a badge or a faded icon, whichever style is picked below), the screen edge and the selection handles take that mode's color, and the overlay's own colors come from the theme (a custom theme can set modeShot, modeMeasure, modeOcr, modeGif and modeVideo). The confirm button and the hint always name the right action, with this on or off.")
                        USwitch { checked: App.settings.overlayModeBadge; onToggled: (c) => App.settings.overlayModeBadge = c }
                    }
                    SettingRow {
                        label: qsTr("Mode indicator style")
                        icon: "line-sliders"
                        available: App.settings.overlayModeBadge
                        help: qsTr("Name the mode in a badge at the top, or draw its icon faded in the middle.")
                        helpDetail: qsTr("“Badge at the top” names the mode in a pill above the screen, which is unmissable but is a strip of chrome over the desktop you are about to capture. “Icon in the middle” draws that mode's icon large and faded in the center of the screen instead, with your selection cut out of it: the part you are framing over is not drawn, and the rest keeps naming the capture. The colored screen frame and selection handles stay in both.")
                        UComboBox {
                            width: 200
                            model: [qsTr("Badge at the top"), qsTr("Icon in the middle")]
                            readonly property var ids: ["badge", "icon"]
                            currentIndex: Math.max(0, ids.indexOf(App.settings.overlayModeStyle))
                            onActivated: (i) => App.settings.overlayModeStyle = ids[i]
                        }
                    }
                    SettingRow {
                        label: qsTr("Show alignment guides while selecting")
                        icon: "line-guides"
                        help: qsTr("Crosshair lines from the cursor to the screen edges.")
                        helpDetail: qsTr("Shown while picking a region (screenshots and recordings alike) to help align the selection with on-screen elements. Purely visual and never captured into the image.")
                        USwitch { checked: App.settings.selectionGuides; onToggled: (c) => App.settings.selectionGuides = c }
                    }
                    SettingRow {
                        label: qsTr("Show a pixel loupe while selecting")
                        icon: "line-magnify"
                        help: qsTr("A magnifier by the cursor shows the exact pixel you are on.")
                        helpDetail: qsTr("A zoomed pixel grid follows the cursor with the hovered pixel highlighted, plus its position and color - so a selection edge lands on exactly the pixel you mean. Scroll on the overlay to zoom it in and out; scroll all the way out to hide the loupe. Purely visual and never captured into the image.")
                        USwitch { checked: App.settings.pixelLoupe; onToggled: (c) => App.settings.pixelLoupe = c }
                    }
                }
            }

            SettingsGroup {
                width: page.cardWidth
                Column {
                    width: parent.width
                    spacing: Theme.spacingS
                    SectionTitle { text: qsTr("Watermark") }
                    Text {
                        width: parent.width
                        wrapMode: Text.WordWrap
                        text: qsTr("Adds a text or logo stamp to the captured image before it is saved, copied, uploaded, shown in history or opened in the editor.")
                        color: Theme.textTertiary
                        font.pixelSize: Theme.fontS
                    }
                    SettingRow {
                        label: qsTr("Stamp screenshots")
                        icon: "line-stamp"
                        help: qsTr("Applies the selected stamp to every new screenshot.")
                        helpDetail: qsTr("The stamp is baked into the final capture once, before the independent save, clipboard, upload, history and editor actions. It does not alter existing files. Recordings have their own watermark, under Recording.")
                        USwitch { checked: App.settings.watermarkEnabled; onToggled: (c) => App.settings.watermarkEnabled = c }
                    }
                    // The stamp on a mock capture, rendered by the same code the
                    // after-capture pipeline runs, so what is shown here is what
                    // a screenshot gets. The mock has a light half and a dark
                    // one on purpose: a mark that reads over one can vanish over
                    // the other, and opacity and size are what decide it.
                    WatermarkPreview {
                        width: parent.width
                        visible: App.settings.watermarkEnabled
                        source: App.watermarkPreviewSource
                        caption: qsTr("A sample capture, stamped by the same code your screenshots go through.")
                    }
                    SettingRow {
                        available: App.settings.watermarkEnabled
                        label: qsTr("Stamp")
                        icon: "line-sliders"
                        UComboBox {
                            width: 180
                            model: [qsTr("Text"), qsTr("Logo image")]
                            currentIndex: App.settings.watermarkType === "image" ? 1 : 0
                            onActivated: (i) => App.settings.watermarkType = i === 1 ? "image" : "text"
                        }
                    }
                    // Text or logo in one row, as in the recording watermark.
                    SettingRow {
                        id: shotContentRow
                        readonly property bool logo: App.settings.watermarkType === "image"
                        available: App.settings.watermarkEnabled
                        label: logo ? qsTr("Logo image") : qsTr("Text")
                        icon: logo ? "line-image" : "line-text"
                        help: logo ? (App.settings.watermarkImagePath.length > 0
                                      ? App.settings.watermarkImagePath
                                      : qsTr("Choose a PNG, SVG, JPEG or WebP image."))
                                   : qsTr("The label stamped onto the screenshot.")
                        Row {
                            UTextField {
                                visible: !shotContentRow.logo
                                width: 260
                                accessibleName: shotContentRow.label
                                text: App.settings.watermarkText
                                onEdited: (t) => App.settings.watermarkText = t
                            }
                            UButton {
                                visible: shotContentRow.logo
                                compact: true
                                variant: "tonal"
                                accessibleName: shotContentRow.label
                                text: App.settings.watermarkImagePath.length > 0
                                      ? qsTr("Change image…") : qsTr("Choose image…")
                                onClicked: App.pickWatermarkImage()
                            }
                        }
                    }
                    SettingRow {
                        available: App.settings.watermarkEnabled
                        label: qsTr("Pattern")
                        icon: "line-pencil"
                        help: qsTr("One stamp, or a ready-made layout that covers the whole capture.")
                        helpDetail: qsTr("One stamp sits where Position says. Tiled and Diagonal repeat a small stamp across the picture, staggered row by row, which is what makes a screenshot awkward to crop the mark out of. Four corners puts one in each corner. Diagonal band is a single large stamp running across the middle. Everything except One stamp covers the whole capture and ignores Position.")
                        UComboBox {
                            width: 180
                            // The setting stores the id; the labels are shown
                            // and translated, never written to the config.
                            property var ids: ["single", "tile", "diagonal", "corners", "band"]
                            model: [qsTr("One stamp"), qsTr("Tiled"), qsTr("Diagonal tiled"),
                                    qsTr("Four corners"), qsTr("Diagonal band")]
                            currentIndex: Math.max(0, ids.indexOf(App.settings.watermarkPattern))
                            onActivated: (i) => App.settings.watermarkPattern = ids[i]
                        }
                    }
                    SettingRow {
                        // One stamp is the only preset that leaves a choice of
                        // where it goes; the rest cover the whole capture.
                        available: App.settings.watermarkEnabled
                                   && App.settings.watermarkPattern === "single"
                        label: qsTr("Position")
                        icon: "line-position"
                        help: qsTr("Corner, center edge, or middle of the image for the watermark.")
                        UComboBox {
                            width: 180
                            model: page.watermarkPosNames
                            currentIndex: Math.max(0, page.watermarkPosIds.indexOf(App.settings.watermarkPosition))
                            onActivated: (i) => App.settings.watermarkPosition = page.watermarkPosIds[i]
                        }
                    }
                    SettingRow {
                        available: App.settings.watermarkEnabled
                        label: qsTr("Size")
                        icon: "line-resize"
                        help: qsTr("How big the stamp is, against the size the pattern picks itself.")
                        helpDetail: qsTr("100% is the pattern's own size, which is a fraction of the capture's shorter side - so one setting looks the same on a 720p window and a 4K screen. Below 100% the stamp shrinks and a tiled pattern packs tighter; above it the stamp grows and the tiles spread out. A logo is scaled from the file you chose, so pushing a small logo far past 100% will look soft.")
                        UValueCombo {
                            width: 120
                            values: [25, 50, 75, 100, 125, 150, 200, 250, 300, 400]
                            // The same bounds ImageEffects clamps to, so a typed
                            // number can never mean something else than shown.
                            from: 10; to: 400
                            suffix: "%"
                            value: App.settings.watermarkScale
                            onChanged: (v) => App.settings.watermarkScale = v
                        }
                    }
                    SettingRow {
                        available: App.settings.watermarkEnabled
                        label: qsTr("Opacity: %1%").arg(App.settings.watermarkOpacity)
                        icon: "line-opacity"
                        help: qsTr("How strongly the watermark appears over the capture.")
                        USlider {
                            width: 200
                            from: 10; to: 100
                            value: App.settings.watermarkOpacity
                            onMoved: (v) => App.settings.watermarkOpacity = Math.round(v)
                        }
                    }
                }
            }



            SettingsGroup {
                width: page.cardWidth
                Column {
                    width: parent.width
                    spacing: Theme.spacingS
                    SectionTitle { text: qsTr("Text recognition (OCR)") }
                    SettingRow {
                        id: ocrEngineRow
                        // Only where there is a choice: Windows OCR on Windows,
                        // PaddleOCR on Linux. App.ocrEngines is CONSTANT, so
                        // this is settled per platform at load and never
                        // toggles under the pointer.
                        visible: App.ocrEngines.length > 1
                        readonly property bool win: App.ocrEngines.indexOf("windows") >= 0
                        readonly property var ids: App.ocrEngines
                        label: qsTr("OCR engine")
                        icon: "line-text-scan"
                        // Only the text changes when the answer lands, so the
                        // row keeps its place; the combo shows the engine that
                        // actually runs (OcrEngines::effective()).
                        help: win && !App.windowsOcrUsable
                              ? qsTr("No OCR language is installed in Windows. Tesseract reads the text instead.")
                              : !win && App.settings.ocrEngine === "paddle" && App.ocrEffectiveEngine !== "paddle"
                                ? qsTr("PaddleOCR cannot run: ONNX Runtime or its model is missing. Tesseract reads the text instead.")
                                : qsTr("Which recognizer reads the text in your captures.")
                        Component.onCompleted: if (App.ocrEngines.length > 1) App.checkOcrEngines()
                        helpDetail: win
                                    ? qsTr("Windows OCR is built into Windows and reads the languages installed for your Windows account. Tesseract uses its own language packs and the language settings below. When no Windows OCR language is installed, Unisic recognizes with Tesseract instead.")
                                    : qsTr("PaddleOCR makes far fewer mistakes on screenshots and needs no language packs, but it reads only Latin-script languages and Chinese. Tesseract uses its own language packs and the language settings below, and reads the scripts PaddleOCR cannot, such as Cyrillic, Korean or Arabic.")
                        UComboBox {
                            width: 180
                            // Product names, the same in every language.
                            readonly property var names: ({ windows: "Windows OCR", tesseract: "Tesseract", paddle: "PaddleOCR" })
                            model: ocrEngineRow.ids.map((id) => names[id] || id)
                            currentIndex: Math.max(0, ocrEngineRow.ids.indexOf(App.ocrEffectiveEngine))
                            onActivated: (i) => App.settings.ocrEngine = ocrEngineRow.ids[i]
                        }
                    }
                    // The language rows below only steer Tesseract.
                    SettingRow {
                        available: App.ocrEffectiveEngine === "tesseract"
                        label: qsTr("Detect languages automatically")
                        icon: "line-globe"
                        help: qsTr("Detects the script and recognizes with the matching language pack.")
                        helpDetail: qsTr("No need to know Tesseract language codes. With the OSD data installed (the “osd” Tesseract pack), Unisic detects the script of each capture - Latin, Arabic, Hebrew, Chinese/Japanese/Korean, Devanagari, and so on - and recognizes with just that script's installed packs, which is faster and more accurate than loading them all. Without the OSD pack it falls back to loading every installed pack. Install the packs for the scripts you use.")
                        USwitch { checked: App.settings.ocrAutoLanguage; onToggled: (c) => App.settings.ocrAutoLanguage = c }
                    }
                    SettingRow {
                        available: App.ocrEffectiveEngine === "tesseract" && !App.settings.ocrAutoLanguage
                        label: qsTr("OCR languages")
                        icon: "line-text"
                        help: qsTr("Tesseract language spec used when recognizing text.")
                        helpDetail: qsTr("Combine languages with “+”, e.g. “pol+eng”; each needs its Tesseract langpack installed. OCR also scans QR and bar codes: a code found in the region copies its content instead of the surrounding text.")
                        UTextField {
                            width: 150
                            text: App.settings.ocrLanguages
                            placeholder: "eng"
                            onEdited: (t) => App.settings.ocrLanguages = t
                        }
                    }
                    // Built in (always), but nothing to recognize with yet -
                    // the real "OCR does nothing" trap. The language data is a
                    // separate install that no build flag can supply.
                    Text {
                        visible: !App.ocrHasLanguages && App.ocrEffectiveEngine === "tesseract"
                        width: parent.width
                        wrapMode: Text.WordWrap
                        text: qsTr("No Tesseract language pack is installed, so OCR can't recognize anything yet. Install one, e.g. “tesseract-langpack-eng”.")
                        color: Theme.danger
                        font.pixelSize: Theme.fontS
                    }
                }
            }

        }
        }

        // ===== Recording (2): GIF + video parameters and audio =====
        Loader {
            anchors.fill: parent
            readonly property int tabIndex: 2
            visible: page.tab === 2 || page.searchPanesWanted
            opacity: (page.tab === 2 && !page.searchActive) ? 1 : 0
            enabled: page.tab === 2 && !page.searchActive
            property bool touched: false
            active: touched || visible
            // Search-driven builds incubate asynchronously so even the
            // debounced pane build never stalls typing; a direct tab visit
            // stays synchronous (instant pane on click).
            asynchronous: page.searchActive && !touched
            // Search-driven loads stay transient: latch only a REAL visit, or one
            // search would pin every pane (~thousands of items) for the app lifetime.
            // Latching goes through latchTimer, never straight from here - see
            // the timer's comment for why an inline `touched = true` is a
            // binding loop.
            onLoaded: {
                if (!page.searchActive)
                    latchTimer.restart()
                else
                    Qt.callLater(page.rebuildSearch)
            }
            sourceComponent: ScrollPane {
            SettingsGroup {
                width: page.cardWidth
                Column {
                    width: parent.width
                    spacing: Theme.spacingS
                    SectionTitle { text: qsTr("Recording") }
                    SettingRow {
                        label: qsTr("Countdown before recording")
                        icon: "line-timer"
                        help: qsTr("Waits this many seconds before recording starts, showing a 3-2-1 cue.")
                        helpDetail: qsTr("Gives you a moment to switch windows or get ready. 0 starts immediately. Applies to GIF and video, region and full screen.")
                        UValueCombo {
                            width: 120
                            values: [0, 1, 2, 3, 5, 10]
                            from: 0; to: 10
                            suffix: " s"
                            tooltip: qsTr("0 = start immediately")
                            value: App.settings.recordCountdownSec
                            onChanged: (v) => App.settings.recordCountdownSec = v
                        }
                    }
                }
            }

            // MP4 and WebM: frame rate, quality and the encoder.
            SettingsGroup {
                width: page.cardWidth
                Column {
                    width: parent.width
                    spacing: Theme.spacingS
                    SectionTitle { text: qsTr("Video") }
                    SettingRow {
                        label: qsTr("Video frame rate")
                        icon: "line-film"
                        help: qsTr("Frames per second for video recordings.")
                        helpDetail: qsTr("30 fps suits most screen content; 60 fps doubles smoothness and file size.")
                        UComboBox { width: 130; model: ["15 FPS", "30 FPS", "45 FPS", "60 FPS"]; readonly property var opts: [15,30,45,60]; currentIndex: page.nearestFps(App.settings.videoFps); onActivated: (i) => App.settings.videoFps = opts[i] }
                    }
                    SettingRow {
                        label: qsTr("Video quality")
                        icon: "line-gauge"
                        help: qsTr("How much detail the encoder keeps, from 0% to 100%.")
                        helpDetail: qsTr("100% is mathematically lossless and very large, 50% is the balanced default, and below 25% small text starts to smear. The percent is turned into an encoder CRF, so the same number means the same picture on every codec here.")
                        UValueCombo {
                            width: 120
                            values: [25, 40, 50, 60, 75, 90, 100]
                            from: 0; to: 100
                            suffix: "%"
                            value: App.settings.videoQualityPercent
                            onChanged: (v) => App.settings.videoQualityPercent = v
                        }
                    }
                    SettingRow {
                        label: qsTr("MP4 encoder")
                        icon: "line-cpu"
                        help: qsTr("Automatic picks a working hardware encoder; it is much faster than software.")
                        helpDetail: qsTr("Automatic uses VAAPI or NVENC when they actually encode on this machine, and falls back to software otherwise - a hardware encoder that is merely listed but broken is skipped. Hardware encoding accelerates MP4 (H.264); WebM uses AV1 on NVIDIA GPUs with an AV1 encoder (RTX 40 series and newer) and software VP9 everywhere else. Instant replay clips are encoded the same way and, when neither works, also try AMD AMF and Intel Quick Sync.")
                        UComboBox {
                            width: 240
                            property var ids: ["auto", "software", "vaapi", "nvenc"]
                            model: [qsTr("Automatic (recommended)"),
                                    qsTr("Software (portable)"),
                                    App.vaapiAvailable ? qsTr("VAAPI") : qsTr("VAAPI (unavailable)"),
                                    App.nvencAvailable ? qsTr("NVENC") : qsTr("NVENC (unavailable)")]
                            currentIndex: Math.max(0, ids.indexOf(App.settings.videoEncoder))
                            onActivated: (i) => {
                                if ((i === 2 && !App.vaapiAvailable) || (i === 3 && !App.nvencAvailable))
                                    return
                                App.settings.videoEncoder = ids[i]
                            }
                        }
                    }
                    SettingRow {
                        visible: App.settings.videoFormat === "webm"
                        label: qsTr("WebM is slow to save")
                        icon: "line-info"
                        help: qsTr("VP9 (WebM) has no hardware encoder here and takes several times longer than MP4. Switch the format to MP4 on the Record page for fast, hardware-accelerated saves.")
                    }
                }
            }

            SettingsGroup {
                width: page.cardWidth
                Column {
                    width: parent.width
                    spacing: Theme.spacingS
                    SectionTitle { text: qsTr("GIF") }
                    SettingRow {
                        label: qsTr("GIF frame rate")
                        icon: "line-film"
                        help: qsTr("Frames per second sampled into the GIF.")
                        helpDetail: qsTr("Higher is smoother but grows the file quickly. 10-15 fps is usually plenty for UI demos.")
                        UComboBox { width: 130; model: ["15 FPS", "30 FPS", "45 FPS", "60 FPS"]; readonly property var opts: [15,30,45,60]; currentIndex: page.nearestFps(App.settings.gifFps); onActivated: (i) => App.settings.gifFps = opts[i] }
                    }
                    SettingRow {
                        label: qsTr("GIF max duration")
                        icon: "line-timer"
                        help: qsTr("Auto-stops GIF recording after this many seconds. 0 = unlimited.")
                        helpDetail: qsTr("A safety cap, since GIFs get huge fast. 0 disables the cap and recording runs until you stop it.")
                        UValueCombo {
                            width: 120
                            values: [0, 5, 10, 15, 30, 60, 120, 300, 600]
                            from: 0; to: 600
                            suffix: " s"
                            tooltip: qsTr("0 = unlimited")
                            value: App.settings.gifMaxDurationSec
                            onChanged: (v) => App.settings.gifMaxDurationSec = v
                        }
                    }
                    SettingRow {
                        label: qsTr("GIF quality")
                        icon: "line-gauge"
                        help: qsTr("Color fidelity of the generated GIF.")
                        helpDetail: qsTr("Higher quality uses a richer palette (two-pass palettegen) at the cost of file size and conversion time.")
                        UComboBox {
                            width: 180
                            model: [qsTr("Fast / small"), qsTr("Balanced"), qsTr("Best")]
                            currentIndex: App.settings.gifQuality
                            onActivated: (i) => App.settings.gifQuality = i
                        }
                    }
                }
            }




            SettingsGroup {
                width: page.cardWidth
                Column {
                    width: parent.width
                    spacing: Theme.spacingS
                    SectionTitle { text: qsTr("Audio") }
                    SettingRow {
                        label: qsTr("Record system audio")
                        icon: "line-volume"
                        help: qsTr("Captures what you hear (system output) into video recordings.")
                        helpDetail: App.audioBackend === "wasapi"
                                    ? qsTr("Taken from the default playback device through Windows loopback capture. Mixed with the microphone when both are enabled. GIFs have no audio.")
                                    : qsTr("Taken from the default output monitor via PipeWire/Pulse. Mixed with the microphone when both are enabled. GIFs have no audio.")
                        USwitch { checked: App.settings.recordSystemAudio; onToggled: (c) => App.settings.recordSystemAudio = c }
                    }
                    SettingRow {
                        label: qsTr("Record microphone")
                        icon: "line-mic"
                        help: qsTr("Captures your microphone into video recordings.")
                        helpDetail: qsTr("Uses the input device selected below. Mixed with system audio when both are enabled. GIFs have no audio.")
                        USwitch { checked: App.settings.recordMicrophone; onToggled: (c) => App.settings.recordMicrophone = c }
                    }
                    SettingRow {
                        label: qsTr("Microphone input")
                        icon: "line-mic"
                        help: App.audioInputListAvailable
                              ? qsTr("Which input device the microphone track records from.")
                              : qsTr("Requires the pw-dump helper to list input devices.")
                        helpDetail: App.audioBackend === "wasapi"
                                    ? qsTr("Default input follows the system's default recording device. Pick a specific device to pin the microphone to it - including virtual devices such as a noise-suppressed microphone. Press Refresh after plugging a device in.")
                                    : qsTr("Default input follows the system's default source. Pick a specific device to pin the microphone to it - including virtual sources such as a processed EasyEffects microphone. Press Refresh after plugging a device in.")
                        Row {
                            spacing: Theme.spacingS
                            UComboBox {
                                width: 170
                                enabled: App.audioInputListAvailable
                                model: page.micDeviceLabels
                                currentIndex: Math.max(0, page.micDeviceIds.indexOf(App.settings.microphoneSource))
                                onActivated: (i) => App.settings.microphoneSource = page.micDeviceIds[i]
                            }
                            UButton { compact: true; variant: "tonal"; text: qsTr("Refresh"); enabled: App.audioInputListAvailable; onClicked: page.refreshMicDevices() }
                        }
                    }
                    SettingRow {
                        label: qsTr("Application audio only")
                        icon: "line-window"
                        help: App.perAppAudioAvailable
                              ? qsTr("Record only the applications you tick, one or several.")
                              : App.audioBackend === "wasapi"
                                ? qsTr("Requires Windows 10 version 2004 or later.")
                                : qsTr("Requires the pw-dump and pw-record helpers.")
                        helpDetail: qsTr("Applications appear here while they play audio and the list updates by itself. A ticked application is remembered by name, so it stays ticked after it restarts, and every stream it has open is recorded. This can be mixed with the microphone or system audio.")
                        footer: UAppAudioPicker {}
                    }
                    SettingRow {
                        label: qsTr("Separate audio tracks")
                        icon: "line-layers"
                        help: qsTr("Writes every source as its own named track instead of mixing them together.")
                        helpDetail: qsTr("For editing: the microphone stays separate from system audio, so you can duck one against the other later. Needs at least two sources - with one there is nothing to separate and the recording keeps its single track. The first track is a ready-made mix of everything, so the file still plays with full sound everywhere; the separate source tracks follow it.")
                        USwitch { checked: App.settings.separateAudioTracks; onToggled: (c) => App.settings.separateAudioTracks = c }
                    }
                    Text {
                        width: parent.width
                        wrapMode: Text.WordWrap
                        text: qsTr("Applies to video recordings (MP4/WebM); GIFs have no audio.")
                        color: Theme.textTertiary
                        font.pixelSize: Theme.fontS
                    }
                }
            }

            // Cursor overlay for recordings — its own card, a sibling of
            // Recording / Video acceleration / Audio, not buried among the
            // frame-rate rows.
            SettingsGroup {
                width: page.cardWidth
                Column {
                    width: parent.width
                    spacing: Theme.spacingS
                    SectionTitle { text: qsTr("Overlays in recordings") }
                    SettingRow {
                        label: qsTr("Highlight the cursor")
                        icon: "line-cursor"
                        help: App.capCursorMetadata
                              ? qsTr("Unisic draws the pointer itself, so it can be styled, enlarged and highlighted.")
                              : qsTr("This desktop's screen-cast portal cannot deliver the cursor separately, which this needs.")
                        helpDetail: qsTr("Needs “Include mouse cursor”. Unisic asks the portal for the cursor as data instead of burnt into the picture, then draws the pointer itself, sharp and with a halo. The pointer is hidden whenever the desktop hides it - a game that hides the cursor stays cursor-less.")
                        USwitch {
                            checked: App.settings.cursorHighlight
                            enabled: (App.capCursorMetadata && App.settings.includeCursor) || App.devBuild
                            onToggled: (c) => App.settings.cursorHighlight = c
                        }
                    }
                    SettingRow {
                        visible: App.settings.cursorHighlight
                        label: qsTr("Halo")
                        icon: "line-spotlight"
                        help: qsTr("The glow drawn under the pointer. Turn it off to keep only the pointer and clicks.")
                        USwitch {
                            checked: App.settings.cursorHighlightHalo
                            onToggled: (c) => App.settings.cursorHighlightHalo = c
                        }
                    }
                    SettingRow {
                        visible: App.settings.cursorHighlight && App.settings.cursorHighlightHalo
                        label: qsTr("Halo color")
                        icon: "line-palette"
                        help: qsTr("Color of the glow drawn under the pointer.")
                        Row {
                            spacing: 6
                            Repeater {
                                model: Theme.swatches.slice(0, 5)
                                delegate: ColorDot {
                                    required property var modelData
                                    dotColor: modelData
                                    active: Qt.colorEqual(App.settings.cursorHighlightColor, modelData)
                                    onClicked: App.settings.cursorHighlightColor = modelData
                                }
                            }
                            // Any colour, not just the five: the halo has to be
                            // able to contrast with whatever is being recorded.
                            UIconButton {
                                iconName: "color-picker"
                                iconSize: 16
                                width: 30; height: 30
                                tooltip: qsTr("More colors")
                                anchors.verticalCenter: parent.verticalCenter
                                onClicked: haloColorPopup.open()
                            }
                        }
                    }
                    SettingRow {
                        id: rippleRow
                        visible: App.settings.cursorHighlight
                        label: qsTr("Show a ripple on click")
                        icon: "line-click"
                        // The reason is computed once per shown row rather than bound:
                        // probing libinput opens a udev context, too heavy for a binding.
                        readonly property string blocked: App.clickCaptureBlockedReason()
                        // `available`, not a bare disabled switch: that is what paints
                        // the reason in the danger colour and puts it behind the "?"
                        // badge too. A greyed switch under grey help text was read as
                        // "this option is broken", never as "your account cannot do it".
                        available: blocked === "" || App.devBuild
                        hint: blocked
                        help: qsTr("Draws an expanding ring wherever you click.")
                        footer: InputFixFooter { command: App.inputAccessFixCommand() }
                        USwitch {
                            // Named here: the fix button in the footer makes the row two
                            // controls, and UNameBridge then names neither.
                            accessibleName: rippleRow.label
                            accessibleDescription: rippleRow.detail
                            checked: App.settings.cursorClickRipple
                            onToggled: (c) => App.settings.cursorClickRipple = c
                        }
                    }
                    SettingRow {
                        id: keysRow
                        label: qsTr("Show pressed keys")
                        icon: "line-keyboard"
                        // Same one-shot probe and same `available` rule as the ripple
                        // row above.
                        readonly property string blocked: App.keystrokeCaptureBlockedReason()
                        available: blocked === "" || App.devBuild
                        hint: blocked
                        help: qsTr("Draws a badge with each key press (“Ctrl+Shift+T”) into recordings.")
                        helpDetail: qsTr("A screenkey-style pill at the bottom of the recording shows shortcuts and typed keys, with held modifiers and a ×N repeat counter. Works in GIF and video recordings. Key labels use the physical (US) key legend.")
                        footer: InputFixFooter { command: App.inputAccessFixCommand() }
                        USwitch {
                            // Named here: the fix button in the footer makes the row two
                            // controls, and UNameBridge then names neither.
                            accessibleName: keysRow.label
                            accessibleDescription: keysRow.detail
                            checked: App.settings.recordKeystrokes
                            onToggled: (c) => App.settings.recordKeystrokes = c
                        }
                    }
                }
            }

            // One watermark for every recording: video, GIF and instant replay.
            // The settings keep their video/replayWatermark* keys from when only
            // the replay had one, so an existing setup carries over.
            SettingsGroup {
                width: page.cardWidth
                Column {
                    width: parent.width
                    spacing: Theme.spacingS
                    SectionTitle { text: qsTr("Watermark") }
                    SettingRow {
                        label: qsTr("Stamp recordings")
                        icon: "line-stamp"
                        help: qsTr("Puts your text or logo on every recording, GIF and instant replay clip.")
                        helpDetail: qsTr("Separate from the screenshot watermark. A change shows up in a recording that is already running.")
                        USwitch { checked: App.settings.replayWatermarkEnabled; onToggled: (c) => App.settings.replayWatermarkEnabled = c }
                    }
                    WatermarkPreview {
                        width: parent.width
                        visible: App.settings.replayWatermarkEnabled
                        source: App.replayWatermarkPreviewSource
                        caption: qsTr("A sample frame, stamped by the same code your recordings go through.")
                    }
                    SettingRow {
                        available: App.settings.replayWatermarkEnabled
                        label: qsTr("Stamp")
                        icon: "line-sliders"
                        UComboBox {
                            width: 180
                            model: [qsTr("Text"), qsTr("Logo image")]
                            currentIndex: App.settings.replayWatermarkType === "image" ? 1 : 0
                            onActivated: (i) => App.settings.replayWatermarkType = i === 1 ? "image" : "text"
                        }
                    }
                    // Text or logo in one row: only the one the stamp uses is shown.
                    SettingRow {
                        id: stampContentRow
                        readonly property bool logo: App.settings.replayWatermarkType === "image"
                        available: App.settings.replayWatermarkEnabled
                        label: logo ? qsTr("Logo image") : qsTr("Text")
                        icon: logo ? "line-image" : "line-text"
                        help: logo ? (App.settings.replayWatermarkImagePath.length > 0
                                      ? App.settings.replayWatermarkImagePath
                                      : qsTr("Choose a PNG, SVG, JPEG or WebP image."))
                                   : qsTr("%game% puts in the game you play, %date% today's date.")
                        // A Row sizes to the visible one of the two.
                        Row {
                            UTextField {
                                visible: !stampContentRow.logo
                                width: 260
                                accessibleName: stampContentRow.label
                                text: App.settings.replayWatermarkText
                                onEdited: (t) => App.settings.replayWatermarkText = t
                            }
                            UButton {
                                visible: stampContentRow.logo
                                compact: true
                                variant: "tonal"
                                accessibleName: stampContentRow.label
                                text: App.settings.replayWatermarkImagePath.length > 0
                                      ? qsTr("Change image…") : qsTr("Choose image…")
                                onClicked: App.pickWatermarkImage(true)
                            }
                        }
                    }
                    SettingRow {
                        available: App.settings.replayWatermarkEnabled
                        label: qsTr("Position")
                        icon: "line-position"
                        UComboBox {
                            width: 180
                            model: page.watermarkPosNames
                            currentIndex: Math.max(0, page.watermarkPosIds.indexOf(App.settings.replayWatermarkPosition))
                            onActivated: (i) => App.settings.replayWatermarkPosition = page.watermarkPosIds[i]
                        }
                    }
                    SettingRow {
                        available: App.settings.replayWatermarkEnabled
                        label: qsTr("Size")
                        icon: "line-resize"
                        UValueCombo {
                            width: 120
                            values: [50, 75, 100, 125, 150, 200, 300]
                            from: 10; to: 400
                            suffix: "%"
                            value: App.settings.replayWatermarkScale
                            onChanged: (v) => App.settings.replayWatermarkScale = v
                        }
                    }
                    SettingRow {
                        available: App.settings.replayWatermarkEnabled
                        label: qsTr("Opacity: %1%").arg(App.settings.replayWatermarkOpacity)
                        icon: "line-opacity"
                        USlider {
                            width: 200
                            from: 10; to: 100
                            value: App.settings.replayWatermarkOpacity
                            onMoved: (v) => App.settings.replayWatermarkOpacity = Math.round(v)
                        }
                    }
                }
            }

        }
        }

        // ===== Editor (3): everything about annotating — defaults, session
        // persistence, background removal, the tool set and its icons. =====
        // Clips: the instant replay that catches a moment, and the clip editor
        // (trim window) defaults that shape how it is cut and shared.
        Loader {
            anchors.fill: parent
            readonly property int tabIndex: 3
            visible: page.tab === 3 || page.searchPanesWanted
            opacity: (page.tab === 3 && !page.searchActive) ? 1 : 0
            enabled: page.tab === 3 && !page.searchActive
            property bool touched: false
            active: touched || visible
            asynchronous: page.searchActive && !touched
            onLoaded: {
                if (!page.searchActive)
                    latchTimer.restart()
                else
                    Qt.callLater(page.rebuildSearch)
            }
            sourceComponent: ScrollPane {
            // Four groups in the order a user decides them: when replay runs,
            // what a clip holds, where it lands, what shows on screen. A row
            // that only applies under a switch is hidden with it, like the
            // rest of Settings.
            SettingsGroup {
                width: page.cardWidth
                Column {
                    width: parent.width
                    spacing: Theme.spacingS
                    SectionTitle { text: qsTr("Instant replay") }
                    SettingRow {
                        label: qsTr("Instant replay status")
                        icon: "line-record"
                        help: App.instantReplayActive ? qsTr("Running: the last moments are kept, ready to save as a clip.")
                                                      : qsTr("Off: nothing is being kept.")
                        available: App.recordingAvailable
                        Row {
                            spacing: Theme.spacingS
                            UButton {
                                width: 110
                                compact: true
                                variant: "tonal"
                                text: App.instantReplayActive ? qsTr("Stop") : qsTr("Start")
                                onClicked: App.instantReplayActive ? App.stopInstantReplay() : App.startInstantReplay()
                            }
                            UButton {
                                // Wider where the language needs it ("Enregistrer le clip").
                                width: Math.max(110, implicitWidth)
                                compact: true
                                text: qsTr("Save clip")
                                enabled: App.instantReplayActive
                                onClicked: App.saveInstantReplay()
                            }
                        }
                    }
                    SettingRow {
                        label: qsTr("Start automatically")
                        icon: "line-bolt"
                        help: qsTr("Keeps recording the screen in the background, ready to save the last moments.")
                        helpDetail: qsTr("When Unisic starts: from launch until you stop it. While a game is running: games started by Steam, and on Linux also Proton games from Heroic, Lutris or Bottles, games using GameMode, and cloud gaming in the GeForce NOW, Steam Link, Moonlight, Boosteroid or Greenlight app, or in a browser app window; it stops when the game closes. It keeps running while you record.")
                        UComboBox {
                            width: 220
                            readonly property var ids: ["off", "launch", "game"]
                            model: [qsTr("Off"), qsTr("When Unisic starts"), qsTr("While a game is running")]
                            currentIndex: Math.max(0, ids.indexOf(App.settings.instantReplayAuto))
                            onActivated: (i) => App.settings.instantReplayAuto = ids[i]
                        }
                    }
                    SettingRow {
                        label: qsTr("Replay length")
                        icon: "line-timer"
                        help: qsTr("How far back Save clip reaches.")
                        helpDetail: qsTr("The ring uses fixed-count two-second segments in the disk cache, not raw frames in RAM, and drops the oldest as it goes. Saving snapshots completed segments without stopping the ring. Long replays take gigabytes of disk space, and saving one copies it first.")
                        UValueCombo { width: 130; values: [10,15,30,60,120,300,600,1800,3600]; from: 10; to: 3600; suffix: " s"; value: App.settings.instantReplaySeconds; onChanged: (v) => App.settings.instantReplaySeconds = v }
                    }
                    SettingRow {
                        label: qsTr("What to record")
                        icon: "line-monitor"
                        help: qsTr("Whole screen: the monitor under the pointer. Game window: the game, alone where the desktop allows it.")
                        helpDetail: qsTr("Game window finds the running game's window, or takes the window in front when no game is detected. On KDE Plasma the recording follows that window; on Windows its area is recorded; elsewhere the whole screen is. A change applies the next time instant replay starts.")
                        UComboBox {
                            width: 220
                            readonly property var ids: ["screen", "window"]
                            model: [qsTr("Whole screen"), qsTr("Game window")]
                            currentIndex: Math.max(0, ids.indexOf(App.settings.clipSource))
                            onActivated: (i) => App.settings.clipSource = ids[i]
                        }
                    }
                    HotkeyRow {
                        visible: App.hotkeysAvailable || App.desktopShortcutsAuto
                        label: qsTr("Save clip")
                        icon: "line-save"
                        help: qsTr("Hotkey: save the last moments as a clip. Starts instant replay when it is off.")
                        actionId: "instant-replay"
                        shortcuts: App.settings.hotkeyInstantReplay
                        onChanged: (t) => { App.settings.hotkeyInstantReplay = t; App.applyHotkey("instant-replay") }
                    }
                    HotkeyRow {
                        visible: App.hotkeysAvailable || App.desktopShortcutsAuto
                        label: qsTr("Instant replay on/off")
                        icon: "line-power"
                        help: qsTr("Hotkey: start instant replay, or stop it.")
                        actionId: "replay-toggle"
                        shortcuts: App.settings.hotkeyReplayToggle
                        onChanged: (t) => { App.settings.hotkeyReplayToggle = t; App.applyHotkey("replay-toggle") }
                    }
                }
            }
            SettingsGroup {
                width: page.cardWidth
                Column {
                    width: parent.width
                    spacing: Theme.spacingS
                    SectionTitle { text: qsTr("What clips include") }
                    Text {
                        width: parent.width
                        wrapMode: Text.WordWrap
                        text: qsTr("Separate from the same switches for recordings. The microphone itself is chosen under Recording > Audio.")
                        color: Theme.textTertiary
                        font.pixelSize: Theme.fontS
                    }
                    SettingRow {
                        label: qsTr("Record system audio")
                        icon: "line-volume"
                        help: qsTr("The game's sound, and everything else you hear.")
                        USwitch { checked: App.settings.clipSystemAudio; onToggled: (c) => App.settings.clipSystemAudio = c }
                    }
                    SettingRow {
                        label: qsTr("Record microphone")
                        icon: "line-mic"
                        help: qsTr("Your voice.")
                        USwitch { checked: App.settings.clipMicrophone; onToggled: (c) => App.settings.clipMicrophone = c }
                    }
                    SettingRow {
                        id: clipSystemVolumeRow
                        label: qsTr("System audio volume: %1 %").arg(App.settings.clipSystemVolume)
                        icon: "line-volume"
                        help: qsTr("How loud the game's sound is in a clip. Applies when instant replay next starts.")
                        available: App.settings.clipSystemAudio
                        hint: qsTr("Turn on Record system audio first.")
                        USlider {
                            width: 200
                            from: 0; to: 200; stepSize: 5
                            enabled: clipSystemVolumeRow.available
                            accessibleName: clipSystemVolumeRow.label
                            value: App.settings.clipSystemVolume
                            onMoved: (v) => App.settings.clipSystemVolume = Math.round(v)
                        }
                    }
                    SettingRow {
                        id: clipMicVolumeRow
                        label: qsTr("Microphone volume: %1 %").arg(App.settings.clipMicrophoneVolume)
                        icon: "line-mic"
                        help: qsTr("How loud your voice is in a clip. Applies when instant replay next starts.")
                        available: App.settings.clipMicrophone
                        hint: qsTr("Turn on Record microphone first.")
                        USlider {
                            width: 200
                            from: 0; to: 200; stepSize: 5
                            enabled: clipMicVolumeRow.available
                            accessibleName: clipMicVolumeRow.label
                            value: App.settings.clipMicrophoneVolume
                            onMoved: (v) => App.settings.clipMicrophoneVolume = Math.round(v)
                        }
                    }
                    // Owned by the page, and stopped when the pane is left.
                    MicMonitor {
                        id: micMonitor
                        device: App.settings.microphoneSource
                        volume: App.settings.clipMicrophoneVolume
                    }
                    // Closing the window to the tray hides it without hiding this item.
                    Connections {
                        target: micMonitorRow.Window.window
                        function onVisibleChanged() {
                            if (!micMonitorRow.Window.window.visible) micMonitor.stop()
                        }
                    }
                    SettingRow {
                        id: micMonitorRow
                        label: qsTr("Listen to yourself")
                        icon: "line-mic"
                        help: micMonitor.error !== "" ? qsTr("Could not play the microphone: %1").arg(micMonitor.error)
                              : qsTr("Plays your microphone back at the volume above, so you hear what a clip will record. Use headphones.")
                        helpDetail: qsTr("Through speakers the microphone picks itself up and whistles. Stops when you leave this page.")
                        available: micMonitor.available
                        hint: qsTr("Not available on this system.")
                        onVisibleChanged: if (!visible) micMonitor.stop()
                        // Search and other tabs keep the pane visible but
                        // disabled and transparent, with the Stop button gone.
                        onEnabledChanged: if (!enabled) micMonitor.stop()
                        UButton {
                            compact: true
                            variant: micMonitor.running ? "filled" : "tonal"
                            iconName: micMonitor.running ? "stop" : "play"
                            text: micMonitor.running ? qsTr("Stop") : qsTr("Listen")
                            enabled: micMonitorRow.available
                            onClicked: micMonitor.running ? micMonitor.stop() : micMonitor.start()
                        }
                    }
                    SettingRow {
                        id: clipKeysRow
                        label: qsTr("Show pressed keys")
                        icon: "line-keyboard"
                        help: qsTr("The key badge, as in recordings. Off by default: a game clip rarely needs it.")
                        readonly property string blocked: App.keystrokeCaptureBlockedReason()
                        available: blocked === "" || App.devBuild
                        hint: blocked
                        footer: InputFixFooter { command: App.inputAccessFixCommand() }
                        USwitch {
                            accessibleName: clipKeysRow.label
                            accessibleDescription: clipKeysRow.detail
                            checked: App.settings.clipKeystrokes
                            onToggled: (c) => App.settings.clipKeystrokes = c
                        }
                    }
                }
            }
            SettingsGroup {
                width: page.cardWidth
                Column {
                    width: parent.width
                    spacing: Theme.spacingS
                    SectionTitle { text: qsTr("Saving") }
                    Text {
                        id: clipDirLabel
                        text: qsTr("Clips folder")
                        color: Theme.textSecondary
                        font.pixelSize: Theme.fontS
                    }
                    Row {
                        width: parent.width
                        spacing: Theme.spacingM
                        UTextField {
                            width: parent.width - 110 - Theme.spacingM
                            accessibleName: clipDirLabel.text
                            placeholder: qsTr("Same as recordings: %1").arg(App.settings.videoSaveDirectory)
                            text: App.settings.clipSaveDirectory
                            onEdited: (t) => App.settings.clipSaveDirectory = t
                        }
                        UButton {
                            width: 110; text: qsTr("Open"); variant: "tonal"
                            accessibleDescription: clipDirLabel.text
                            onClicked: App.openDirectory(App.settings.clipSaveDirectory.trim() !== ""
                                                         ? App.settings.clipSaveDirectory
                                                         : App.settings.videoSaveDirectory)
                        }
                    }
                    SettingRow {
                        label: qsTr("Upload clips right away")
                        icon: "line-upload"
                        help: qsTr("Sends every saved clip to your upload server, even when uploading after capture is off.")
                        helpDetail: qsTr("Uses the server chosen on the Servers page, and the link is handled like any other upload. Session recordings are never uploaded on their own.")
                        USwitch { checked: App.settings.clipUpload; onToggled: (c) => App.settings.clipUpload = c }
                    }
                    SettingRow {
                        label: qsTr("Keep the whole session")
                        icon: "line-history"
                        help: qsTr("Stopping instant replay saves everything it recorded as one session recording, to cut clips from later on the Clips page.")
                        helpDetail: qsTr("Up to the last 4 hours of a session, written into the session recordings folder while it runs: about 2 to 15 GB per hour, depending on the screen and the quality. Save clip still saves only the replay length. A change applies the next time instant replay starts.")
                        USwitch { checked: App.settings.clipKeepSession; onToggled: (c) => App.settings.clipKeepSession = c }
                    }
                    Column {
                        width: parent.width
                        spacing: Theme.spacingS
                        visible: App.settings.clipKeepSession
                        Text {
                            id: sessionDirLabel
                            text: qsTr("Session recordings folder")
                            color: Theme.textSecondary
                            font.pixelSize: Theme.fontS
                        }
                        Text {
                            width: parent.width
                            wrapMode: Text.WordWrap
                            text: qsTr("Pick a big second drive here: the session is also recorded into this folder while it runs, not onto the system disk.")
                            color: Theme.textTertiary
                            font.pixelSize: Theme.fontS
                        }
                        Row {
                            width: parent.width
                            spacing: Theme.spacingM
                            readonly property string dir: App.settings.clipSessionDirectory.trim() !== ""
                                                          ? App.settings.clipSessionDirectory
                                                          : App.settings.clipSaveDirectory.trim() !== ""
                                                            ? App.settings.clipSaveDirectory
                                                            : App.settings.videoSaveDirectory
                            UTextField {
                                width: parent.width - 110 - Theme.spacingM
                                accessibleName: sessionDirLabel.text
                                placeholder: qsTr("Same as clips: %1").arg(App.settings.clipSaveDirectory.trim() !== ""
                                                                           ? App.settings.clipSaveDirectory
                                                                           : App.settings.videoSaveDirectory)
                                text: App.settings.clipSessionDirectory
                                onEdited: (t) => App.settings.clipSessionDirectory = t
                            }
                            UButton {
                                width: 110; text: qsTr("Open"); variant: "tonal"
                                accessibleDescription: sessionDirLabel.text
                                onClicked: App.openDirectory(parent.dir)
                            }
                        }
                    }
                    Column {
                        width: parent.width
                        spacing: Theme.spacingS
                        Text {
                            id: gridDbLabel
                            text: qsTr("Game pictures from SteamGridDB")
                            color: Theme.textSecondary
                            font.pixelSize: Theme.fontS
                        }
                        Text {
                            id: gridDbHelp
                            width: parent.width
                            wrapMode: Text.WordWrap
                            text: qsTr("With your own free SteamGridDB API key, every game you play takes its picture from steamgriddb.com first: Unisic sends the game's name there and keeps the picture it finds. Left empty, nothing is sent, and pictures come from Steam, Heroic and Lutris on your disk.")
                            color: Theme.textTertiary
                            font.pixelSize: Theme.fontS
                        }
                        Row {
                            width: parent.width
                            spacing: Theme.spacingM
                            UTextField {
                                width: parent.width - 110 - Theme.spacingM
                                accessibleName: gridDbLabel.text
                                accessibleDescription: gridDbHelp.text
                                placeholder: qsTr("API key")
                                echoMode: TextInput.Password
                                text: App.settings.steamGridDbKey
                                onEdited: (t) => App.settings.steamGridDbKey = t.trim()
                            }
                            UButton {
                                width: 110; text: qsTr("Get a key"); variant: "tonal"
                                accessibleDescription: gridDbLabel.text
                                onClicked: Qt.openUrlExternally("https://www.steamgriddb.com/profile/preferences/api")
                            }
                        }
                    }
                    SettingRow {
                        label: qsTr("Game pictures from Wikipedia")
                        icon: "line-image"
                        help: qsTr("For a game none of the above has a picture of, uses the picture of its Wikipedia article. Sends the game's name to en.wikipedia.org.")
                        helpDetail: qsTr("A game Wikipedia has no picture of either shows its icon, the one your taskbar shows.")
                        USwitch { checked: App.settings.gameArtWikipedia; onToggled: (c) => App.settings.gameArtWikipedia = c }
                    }
                }
            }
            SettingsGroup {
                width: page.cardWidth
                Column {
                    width: parent.width
                    spacing: Theme.spacingS
                    SectionTitle { text: qsTr("On screen") }
                    SettingRow {
                        label: qsTr("On-screen indicator")
                        icon: "line-bell"
                        help: qsTr("A small sign at the top of the screen when instant replay starts or stops, and when a clip is saving or saved.")
                        helpDetail: qsTr("Shown over fullscreen games too, and never takes a click. Instant replay records the screen, so a clip that covers the moment the sign was up shows it.")
                        USwitch { checked: App.settings.clipIndicator; onToggled: (c) => App.settings.clipIndicator = c }
                    }
                    SettingRow {
                        visible: App.settings.clipIndicator
                        label: qsTr("Indicator style")
                        icon: "line-palette"
                        help: qsTr("Pill: icon, title and the file name. Compact: icon and title. Dot: the icon alone. Tinted: the pill with its edge and title in the colour of what happened.")
                        UComboBox {
                            width: 220
                            readonly property var ids: ["pill", "compact", "dot", "tinted"]
                            model: [qsTr("Pill"), qsTr("Compact"), qsTr("Dot"), qsTr("Tinted")]
                            currentIndex: Math.max(0, ids.indexOf(App.settings.clipIndicatorStyle))
                            onActivated: (i) => App.settings.clipIndicatorStyle = ids[i]
                        }
                    }
                    SettingRow {
                        label: qsTr("Recording dot")
                        icon: "line-record"
                        help: qsTr("A small red dot stays in a corner of the screen for as long as instant replay records.")
                        helpDetail: qsTr("It never takes a click. Instant replay records what is on the screen, so with Whole screen the dot is in your clips too; Game window on KDE Plasma leaves it out.")
                        USwitch { checked: App.settings.clipStatusDot; onToggled: (c) => App.settings.clipStatusDot = c }
                    }
                    SettingRow {
                        visible: App.settings.clipStatusDot
                        label: qsTr("Dot corner")
                        icon: "line-position"
                        UComboBox {
                            width: 220
                            readonly property var ids: ["top-left", "top-right", "bottom-left", "bottom-right"]
                            model: [qsTr("Top left"), qsTr("Top right"), qsTr("Bottom left"), qsTr("Bottom right")]
                            currentIndex: Math.max(0, ids.indexOf(App.settings.clipStatusCorner))
                            onActivated: (i) => App.settings.clipStatusCorner = ids[i]
                        }
                    }
                    ClipOsdPreview {
                        visible: App.settings.clipIndicator || App.settings.clipStatusDot
                        width: parent.width
                        look: App.settings.clipIndicator ? App.settings.clipIndicatorStyle : ""
                        dotCorner: App.settings.clipStatusDot ? App.settings.clipStatusCorner : ""
                    }
                }
            }
            SettingsGroup {
                width: page.cardWidth
                Column {
                    width: parent.width
                    spacing: Theme.spacingS
                    SectionTitle { text: qsTr("Clip editor") }
                    SettingRow {
                        label: qsTr("Open saved replays in the clip editor")
                        icon: "line-cut"
                        help: qsTr("A saved instant replay opens in the trim window, ready to cut and share.")
                        USwitch { checked: App.settings.clipOpenReplay; onToggled: (c) => App.settings.clipOpenReplay = c }
                    }
                    SettingRow {
                        label: qsTr("Default frame")
                        icon: "line-crop"
                        help: qsTr("The frame the trim window starts with. Vertical fits TikTok, Shorts and Reels.")
                        UComboBox {
                            width: 200
                            readonly property var ids: ["original", "16:9", "9:16", "1:1"]
                            model: [qsTr("As recorded"), qsTr("Landscape 16:9"), qsTr("Vertical 9:16"), qsTr("Square 1:1")]
                            currentIndex: Math.max(0, ids.indexOf(App.settings.clipAspect))
                            onActivated: (i) => App.settings.clipAspect = ids[i]
                        }
                    }
                    SettingRow {
                        label: qsTr("Default clip size")
                        icon: "line-resize"
                        help: qsTr("Scales a saved clip so its shorter side has this many pixels. Never enlarges.")
                        UComboBox {
                            width: 200
                            readonly property var ids: [0, 1080, 720, 480]
                            model: [qsTr("As recorded"), "1080p", "720p", "480p"]
                            currentIndex: Math.max(0, ids.indexOf(App.settings.clipShortSide))
                            onActivated: (i) => App.settings.clipShortSide = ids[i]
                        }
                    }
                }
            }
            }
        }

        Loader {
            anchors.fill: parent
            readonly property int tabIndex: 4
            visible: page.tab === 4 || page.searchPanesWanted
            opacity: (page.tab === 4 && !page.searchActive) ? 1 : 0
            enabled: page.tab === 4 && !page.searchActive
            property bool touched: false
            active: touched || visible
            // Search-driven builds incubate asynchronously so even the
            // debounced pane build never stalls typing; a direct tab visit
            // stays synchronous (instant pane on click).
            asynchronous: page.searchActive && !touched
            // Search-driven loads stay transient: latch only a REAL visit, or one
            // search would pin every pane (~thousands of items) for the app lifetime.
            // Latching goes through latchTimer, never straight from here - see
            // the timer's comment for why an inline `touched = true` is a
            // binding loop.
            onLoaded: {
                if (!page.searchActive)
                    latchTimer.restart()
                else
                    Qt.callLater(page.rebuildSearch)
            }
            sourceComponent: ScrollPane {
            SettingsGroup {
                width: page.cardWidth
                Column {
                    width: parent.width
                    spacing: Theme.spacingS
                    SectionTitle { text: qsTr("Editor defaults") }
                    SettingRow {
                        label: qsTr("Layout")
                        icon: "line-layout"
                        help: qsTr("How the editor arranges its tools around the image.")
                        helpDetail: qsTr("“Panels” puts the tools in a rail on the left and the active tool's options in a column on the right. “Top bar” keeps the rail and puts the options in a bar across the top, like Photoshop. “Bottom bar” keeps the options column and floats the tools in a bar over the bottom of the image. “Floating” gives the image the whole window, with the same controls in pills over its edges. Open editors switch at once.")
                        UComboBox {
                            readonly property var ids: ["panels", "top", "bottom", "floating"]
                            width: 220
                            model: [qsTr("Panels"), qsTr("Top bar"), qsTr("Bottom bar"), qsTr("Floating")]
                            currentIndex: Math.max(0, ids.indexOf(App.settings.editorLayout))
                            onActivated: (i) => App.settings.editorLayout = ids[i]
                        }
                    }
                    SettingRow {
                        label: qsTr("Stroke color")
                        icon: "line-palette"
                        help: qsTr("Default color for new annotations.")
                        helpDetail: qsTr("Used by pen, shapes, arrows and text until you pick another color in the editor. Recent colors are remembered.")
                        Row {
                            spacing: 6
                            Repeater {
                                model: Theme.swatches.slice(0, 5)
                                delegate: ColorDot {
                                    required property var modelData
                                    dotColor: modelData
                                    active: Qt.colorEqual(App.settings.editorStrokeColor, modelData)
                                    onClicked: App.settings.editorStrokeColor = modelData
                                }
                            }
                        }
                    }
                    SettingRow {
                        label: qsTr("Stroke width")
                        icon: "line-pen"
                        help: qsTr("Default line thickness for annotations.")
                        helpDetail: qsTr("Also scales arrow heads and the pixelate block size. Adjustable per-annotation in the editor toolbar.")
                        UValueCombo {
                            width: 110
                            values: [1, 2, 3, 4, 6, 8, 10, 12, 16, 20, 24, 32, 48, 64]
                            from: 1; to: 64
                            suffix: " px"
                            value: App.settings.editorStrokeWidth
                            onChanged: (v) => App.settings.editorStrokeWidth = v
                        }
                    }
                    SettingRow {
                        label: qsTr("Text size")
                        icon: "line-text"
                        help: qsTr("Default font size for the text tool.")
                        helpDetail: qsTr("Measured in image pixels, so it stays consistent regardless of display scaling.")
                        UValueCombo {
                            width: 110
                            values: [8, 10, 12, 14, 16, 18, 20, 24, 28, 32, 40, 48, 56, 64, 72, 96, 144]
                            from: 8; to: 144
                            suffix: " px"
                            value: App.settings.editorFontSize
                            onChanged: (v) => App.settings.editorFontSize = v
                        }
                    }
                    SettingRow {
                        label: qsTr("Always start with the default colors")
                        icon: "line-repeat"
                        help: qsTr("Color picks made while annotating last for that session only.")
                        helpDetail: qsTr("With this on, changing the stroke, fill, text outline or text background color in the editor or on the capture overlay does not overwrite your saved defaults - the next session starts again from the colors configured in Settings → Editor.")
                        USwitch { checked: App.settings.editorResetColors; onToggled: (c) => App.settings.editorResetColors = c }
                    }
                    SettingRow {
                        label: qsTr("Always start with the default tool options")
                        icon: "line-repeat"
                        help: qsTr("Stroke width, text style and fill toggles last for that session only.")
                        helpDetail: qsTr("Covers everything except colors: stroke width, font family and size, bold/italic/underline, the text outline and background toggles, and shape fill. With this on the next session starts again from the defaults configured in Settings → Editor.")
                        USwitch { checked: App.settings.editorResetTools; onToggled: (c) => App.settings.editorResetTools = c }
                    }
                }
            }

            SettingsGroup {
                width: page.cardWidth
                Column {
                    width: parent.width
                    spacing: Theme.spacingS
                    SectionTitle { text: qsTr("Editor tools") }
                    Text {
                        width: parent.width
                        wrapMode: Text.WordWrap
                        text: qsTr("Hide tools you don't use; they disappear from the editor and the capture overlay.")
                        color: Theme.textTertiary
                        font.pixelSize: Theme.fontS
                    }
                    Repeater {
                        model: ToolCatalog.tools.filter(function (t) { return t.hideable })
                        delegate: Item {
                            width: parent.width
                            height: 40
                            Row {
                                anchors.left: parent.left
                                anchors.verticalCenter: parent.verticalCenter
                                spacing: 10
                                UIcon { name: modelData.iconName; size: 18; color: Theme.textSecondary; anchors.verticalCenter: parent.verticalCenter }
                                Text { text: modelData.label; color: Theme.textPrimary; font.pixelSize: Theme.fontM; anchors.verticalCenter: parent.verticalCenter }
                            }
                            USwitch {
                                anchors.right: parent.right
                                anchors.verticalCenter: parent.verticalCenter
                                // The tool label is a sibling Text, not a
                                // SettingRow caption, so no UNameBridge runs
                                // here and a screen reader would read seventeen
                                // bare "on/off" switches. There is exactly ONE
                                // control and ONE source site, so the caption is
                                // handed over directly - the same rule the
                                // bridge applies, without the machinery.
                                accessibleName: modelData.label
                                checked: !page.toolHidden(modelData.id)
                                onToggled: (c) => page.setToolHidden(modelData.id, !c)
                            }
                        }
                    }
                }
            }

            SettingsGroup {
                width: page.cardWidth
                visible: App.backgroundRemover.available
                Column {
                    width: parent.width
                    spacing: Theme.spacingS
                    SectionTitle { text: qsTr("Background removal") }
                    Text {
                        width: parent.width
                        wrapMode: Text.WordWrap
                        text: qsTr("\"Remove background\" in the editor's More menu cuts the subject out with the BiRefNet lite model. It runs on this computer and nothing is uploaded. One run takes a few seconds and about 2 GB of memory.")
                        color: Theme.textTertiary
                        font.pixelSize: Theme.fontS
                    }
                    Text {
                        width: parent.width
                        wrapMode: Text.WordWrap
                        text: (App.backgroundRemover.runtimeFound
                               ? App.backgroundRemover.runtimeInfo
                               : App.backgroundRemover.canDownloadRuntime
                                 ? (App.backgroundRemover.runtimeInfo !== ""
                                    ? qsTr("%1; a newer one is downloaded with the model").arg(App.backgroundRemover.runtimeInfo)
                                    : qsTr("ONNX Runtime: not installed, it is downloaded with the model"))
                                 : App.backgroundRemover.runtimeInfo !== ""
                                   ? App.backgroundRemover.runtimeInfo
                                   : qsTr("ONNX Runtime: not installed - install the onnxruntime package from your distribution"))
                              + "\n" + (App.backgroundRemover.modelInstalled
                                        ? qsTr("Model: downloaded") : qsTr("Model: not downloaded"))
                        color: Theme.textSecondary
                        font.pixelSize: Theme.fontS
                    }
                    Text {
                        visible: App.backgroundRemover.error !== ""
                        width: parent.width
                        wrapMode: Text.WordWrap
                        text: App.backgroundRemover.error
                        color: Theme.danger
                        font.pixelSize: Theme.fontS
                    }
                    Row {
                        spacing: Theme.spacingM
                        UButton {
                            compact: true
                            variant: "tonal"
                            iconName: "folder-cloud"
                            visible: App.backgroundRemover.downloading || !App.backgroundRemover.modelInstalled
                                     || (!App.backgroundRemover.runtimeFound && App.backgroundRemover.canDownloadRuntime)
                            enabled: !App.backgroundRemover.downloading
                            text: App.backgroundRemover.downloading
                                  ? qsTr("Downloading… %1%").arg(Math.round(App.backgroundRemover.progress * 100))
                                  : qsTr("Download (%1)").arg(App.backgroundRemover.downloadSizeText)
                            onClicked: App.backgroundRemover.download()
                        }
                        UButton {
                            compact: true
                            variant: "tonal"
                            visible: App.backgroundRemover.downloading
                            text: qsTr("Cancel")
                            onClicked: App.backgroundRemover.cancelDownload()
                        }
                        UButton {
                            compact: true
                            variant: "tonal"
                            iconName: "edit-delete"
                            visible: App.backgroundRemover.hasDownloads && !App.backgroundRemover.downloading
                            text: qsTr("Delete downloaded files")
                            onClicked: bgDeleteConfirm.open()
                        }
                    }
                }
            }

            SettingsGroup {
                width: page.cardWidth
                Column {
                    width: parent.width
                    spacing: Theme.spacingS
                    SectionTitle { text: qsTr("Editor tool icons") }
                    Text {
                        width: parent.width
                        wrapMode: Text.WordWrap
                        text: qsTr("Choose the icon set for the drawing tools only; the main app icons stay fixed.")
                        color: Theme.textTertiary
                        font.pixelSize: Theme.fontS
                    }
                    SettingRow {
                        label: qsTr("Icon style")
                        icon: "line-pencil"
                        help: qsTr("Icon set used by the editor toolbars.")
                        helpDetail: qsTr("“System” takes icons from your desktop icon theme (with Breeze as fallback); “custom” uses the bundled monochrome set that follows the app theme.")
                        UComboBox {
                            width: 220
                            model: [qsTr("Custom (bundled)"), qsTr("System (desktop theme)")]
                            currentIndex: App.settings.editorIconStyle === "system" ? 1 : 0
                            onActivated: (i) => App.settings.editorIconStyle = (i === 1 ? "system" : "custom")
                        }
                    }
                    Text {
                        visible: App.settings.editorIconStyle === "system"
                        width: parent.width
                        wrapMode: Text.WordWrap
                        text: qsTr("Optional: override individual tools with a freedesktop icon name.")
                        color: Theme.textTertiary
                        font.pixelSize: Theme.fontS
                    }
                    Repeater {
                        model: App.settings.editorIconStyle === "system"
                               ? ToolCatalog.tools.filter(function (t) { return t.editor || t.overlay })
                               : []
                        delegate: Item {
                            width: parent.width
                            height: 44
                            Row {
                                anchors.left: parent.left
                                anchors.verticalCenter: parent.verticalCenter
                                spacing: 10
                                UIcon {
                                    anchors.verticalCenter: parent.verticalCenter
                                    name: page.iconOverride(modelData.id) || modelData.iconName
                                    iconStyle: "system"
                                    size: 18
                                    color: Theme.textSecondary
                                }
                                Text { text: modelData.label; color: Theme.textPrimary; font.pixelSize: Theme.fontM; anchors.verticalCenter: parent.verticalCenter }
                            }
                            UTextField {
                                anchors.right: parent.right
                                anchors.verticalCenter: parent.verticalCenter
                                width: 200
                                // Same missing-caption case as the show/hide
                                // switches above, with one twist: naming this
                                // field "Pen" would put a second "Pen" on the
                                // very same pane, so the name says what the
                                // field holds. Without it the only spoken name
                                // is UTextField's placeholder fallback - here
                                // the tool's DEFAULT icon name, which sounds
                                // like a value, not a label. The placeholder
                                // then becomes the description, exactly as
                                // UNameBridge does for a named field.
                                accessibleName: qsTr("Icon name for %1").arg(modelData.label)
                                accessibleDescription: modelData.iconName
                                text: page.iconOverride(modelData.id)
                                placeholder: modelData.iconName
                                onEdited: (t) => page.setIconOverride(modelData.id, t.trim())
                            }
                        }
                    }
                }
            }
        }
        }

        // ===== Saving (4): where files land and what they're called =====
        Loader {
            anchors.fill: parent
            readonly property int tabIndex: 5
            visible: page.tab === 5 || page.searchPanesWanted
            opacity: (page.tab === 5 && !page.searchActive) ? 1 : 0
            enabled: page.tab === 5 && !page.searchActive
            property bool touched: false
            active: touched || visible
            // Search-driven builds incubate asynchronously so even the
            // debounced pane build never stalls typing; a direct tab visit
            // stays synchronous (instant pane on click).
            asynchronous: page.searchActive && !touched
            // Search-driven loads stay transient: latch only a REAL visit, or one
            // search would pin every pane (~thousands of items) for the app lifetime.
            // Latching goes through latchTimer, never straight from here - see
            // the timer's comment for why an inline `touched = true` is a
            // binding loop.
            onLoaded: {
                if (!page.searchActive)
                    latchTimer.restart()
                else
                    Qt.callLater(page.rebuildSearch)
            }
            sourceComponent: ScrollPane {
            // Named so the filename field can hand the floating variable bar
            // the area it has to stay inside and follow when scrolled.
            id: imagePane
            SettingsGroup {
                width: page.cardWidth
                Column {
                    width: parent.width
                    spacing: Theme.spacingS
                    SectionTitle { text: qsTr("Each capture") }
                    Text {
                        width: parent.width
                        wrapMode: Text.WordWrap
                        text: qsTr("Each enabled action runs immediately when the region is dropped. The editor opens alongside the others without blocking them.")
                        color: Theme.textTertiary
                        font.pixelSize: Theme.fontS
                    }
                    SettingRow {
                        label: qsTr("Save to disk automatically")
                        icon: "line-save"
                        help: qsTr("Saves every capture into your save folder without asking.")
                        helpDetail: qsTr("Files are named from the filename template. When off, a capture exists only in the notification/editor until you save it explicitly.")
                        USwitch { checked: App.settings.autoSave; onToggled: (c) => App.settings.autoSave = c }
                    }
                    SettingRow {
                        label: qsTr("Copy image to clipboard")
                        icon: "line-clipboard"
                        help: qsTr("Puts every capture on the clipboard automatically.")
                        helpDetail: qsTr("On Wayland the copy is mirrored through wl-copy (when installed), which keeps the clipboard content alive reliably even when no Unisic window has focus.")
                        USwitch { checked: App.settings.copyToClipboard; onToggled: (c) => App.settings.copyToClipboard = c }
                    }
                    SettingRow {
                        label: qsTr("Upload to the server")
                        icon: "line-upload"
                        help: qsTr("Uploads every capture immediately after taking it.")
                        helpDetail: qsTr("Uses the server selected on the Servers page. What happens with the link afterwards is set under After upload below.")
                        USwitch { checked: App.settings.uploadAfterCapture; onToggled: (c) => App.settings.uploadAfterCapture = c }
                    }
                    SettingRow {
                        label: qsTr("Open the editor")
                        icon: "line-pencil"
                        help: qsTr("Opens every capture in the annotation editor.")
                        helpDetail: qsTr("The editor never blocks other after-capture actions: saving, copying and uploading run independently at the same time.")
                        USwitch { checked: App.settings.openEditor; onToggled: (c) => App.settings.openEditor = c }
                    }
                }
            }

            SettingsGroup {
                width: page.cardWidth
                Column {
                    width: parent.width
                    spacing: Theme.spacingS
                    SectionTitle { text: qsTr("Run a program") }
                    Text {
                        width: parent.width
                        wrapMode: Text.WordWrap
                        text: qsTr("Run one program after each capture. Use $input for the capture file and $output for an optional result file. Commands are launched directly, without a shell.")
                        color: Theme.textTertiary
                        font.pixelSize: Theme.fontS
                    }
                    SettingRow {
                        label: qsTr("Command")
                        icon: "line-terminal"
                        help: qsTr("Example: oxipng -o 4 $input --out $output")
                        helpDetail: qsTr("If the program is missing or exits with an error, the other save/copy/upload/editor actions still continue.")
                        UTextField {
                            // Caps at 420 on wide windows but shrinks with the card
                            // so the label + field never overflow the narrow (min
                            // window) card and clip the label off-screen.
                            width: Math.min(420, page.cardWidth - 140)
                            text: App.settings.externalActionCommand
                            placeholder: qsTr("program $input $output")
                            onEdited: (t) => App.settings.externalActionCommand = t
                        }
                    }
                    SettingRow {
                        label: qsTr("Give up after")
                        icon: "line-timer"
                        help: qsTr("How long the program may run before Unisic stops it.")
                        helpDetail: qsTr("A program that never finishes would otherwise hold the capture's temporary file for the rest of the session. Raise this if your command does real work, such as uploading a large file.")
                        UValueCombo {
                            width: 130
                            // Bounds come from ExternalActionRunner via Settings,
                            // so the field can never offer a value the capture
                            // path would clamp behind it.
                            values: [30, 60, 120, 300, 600, 1800]
                            from: App.settings.externalActionTimeoutMinSec
                            to: App.settings.externalActionTimeoutMaxSec
                            suffix: " s"
                            value: App.settings.externalActionTimeoutSec
                            onChanged: (v) => App.settings.externalActionTimeoutSec = v
                        }
                    }
                    SettingRow {
                        label: qsTr("Run after capture")
                        icon: "line-bolt"
                        USwitch {
                            checked: App.settings.externalActionEnabled
                            enabled: App.settings.externalActionCommand.trim() !== ""
                            onToggled: (c) => App.settings.externalActionEnabled = c
                        }
                    }
                }
            }

            SettingsGroup {
                width: page.cardWidth
                Column {
                    width: parent.width
                    spacing: Theme.spacingS
                    SectionTitle { text: qsTr("After upload") }
                    // Uploading and copying the link are two decisions: the link
                    // stays in the toast, the notification and History either way.
                    SettingRow {
                        label: qsTr("Copy link to clipboard")
                        icon: "line-link"
                        help: qsTr("Copies the upload URL once the upload finishes.")
                        helpDetail: qsTr("Separate from uploading: when off, the link is still shown after the upload and kept in History, and your clipboard keeps what it had.")
                        USwitch { checked: App.settings.afterUploadCopyLink; onToggled: (c) => App.settings.afterUploadCopyLink = c }
                    }
                    SettingRow {
                        label: qsTr("Open link in browser")
                        icon: "line-globe"
                        help: qsTr("Opens the uploaded file's URL in your browser.")
                        helpDetail: qsTr("Runs after every successful upload, using the system default browser.")
                        USwitch { checked: App.settings.afterUploadOpenInBrowser; onToggled: (c) => App.settings.afterUploadOpenInBrowser = c }
                    }
                    SettingRow {
                        label: qsTr("Shorten the link")
                        icon: "line-cut"
                        help: qsTr("Swaps the link for a short one before it is copied or opened.")
                        helpDetail: qsTr("Off by default because the shortener, a free public service, gets every link you upload. When it fails or takes longer than 15 seconds, the full link is used.")
                        USwitch { checked: App.settings.afterUploadShortenUrl; onToggled: (c) => App.settings.afterUploadShortenUrl = c }
                    }
                    SettingRow {
                        label: qsTr("Shortener")
                        icon: "line-sliders"
                        // Tried live: is.gd refused files.catbox.moe and
                        // litter.catbox.moe links and took Imgur, Uguu,
                        // tmpfiles and buzzheavier ones; TinyURL took Catbox.
                        help: App.settings.linkShortener === "tinyurl"
                              ? qsTr("TinyURL also shortens Catbox links.")
                              : qsTr("is.gd refuses links to catbox.moe, so Catbox and Litterbox links stay long.")
                        helpDetail: qsTr("is.gd also refuses links to other shorteners and to addresses on its blacklist. A refused link is used in full, and a message says why.")
                        UComboBox {
                            width: 200
                            // Disabled, not hidden, so the rows below stay put.
                            enabled: App.settings.afterUploadShortenUrl
                            model: ["is.gd", "TinyURL"]
                            readonly property var ids: ["isgd", "tinyurl"]
                            currentIndex: Math.max(0, ids.indexOf(App.settings.linkShortener))
                            onActivated: (i) => App.settings.linkShortener = ids[i]
                        }
                    }
                    SettingRow {
                        label: qsTr("Move the file to the trash")
                        icon: "line-trash"
                        help: qsTr("After a capture or recording uploads on its own, its local file goes to the trash.")
                        helpDetail: qsTr("History keeps the entry and its link. Uploads you start by hand keep their file, and so does every capture while an after-capture program is set, because that program may still be reading it.")
                        USwitch { checked: App.settings.afterUploadTrashFile; onToggled: (c) => App.settings.afterUploadTrashFile = c }
                    }
                }
            }

            SettingsGroup {
                width: page.cardWidth
                Column {
                    width: parent.width
                    spacing: Theme.spacingS
                    SectionTitle { text: qsTr("Storage & file naming") }
                    // These two folder rows are captions with a field AND a
                    // button under them, so they are the "several controls"
                    // case UNameBridge describes - except the caption is a
                    // loose Text here and no bridge runs at all. The field has
                    // no placeholder either, so it was announced nameless. It
                    // takes the caption as its name (it is the control the
                    // caption is really about), and the identical "Open"
                    // buttons take it as their DESCRIPTION, which is what tells
                    // the two of them apart.
                    Text {
                        id: shotDirLabel
                        text: qsTr("Screenshots folder")
                        color: Theme.textSecondary
                        font.pixelSize: Theme.fontS
                    }
                    Row {
                        width: parent.width
                        spacing: Theme.spacingM
                        UTextField {
                            width: parent.width - 110 - Theme.spacingM
                            accessibleName: shotDirLabel.text
                            text: App.settings.saveDirectory
                            onEdited: (t) => App.settings.saveDirectory = t
                        }
                        UButton {
                            width: 110; text: qsTr("Open"); variant: "tonal"
                            accessibleDescription: shotDirLabel.text
                            onClicked: App.openDirectory("")
                        }
                    }
                    Text {
                        id: recDirLabel
                        text: qsTr("Recordings folder (GIF and video)")
                        color: Theme.textSecondary
                        font.pixelSize: Theme.fontS
                    }
                    Row {
                        width: parent.width
                        spacing: Theme.spacingM
                        UTextField {
                            width: parent.width - 110 - Theme.spacingM
                            accessibleName: recDirLabel.text
                            text: App.settings.videoSaveDirectory
                            onEdited: (t) => App.settings.videoSaveDirectory = t
                        }
                        UButton {
                            width: 110; text: qsTr("Open"); variant: "tonal"
                            accessibleDescription: recDirLabel.text
                            onClicked: App.openDirectory(App.settings.videoSaveDirectory)
                        }
                    }
                    SettingRow {
                        label: qsTr("Image format")
                        icon: "line-image"
                        help: qsTr("File format for saved captures: PNG, JPEG, WebP or GIF.")
                        helpDetail: qsTr("PNG is lossless and largest; JPEG and WebP are smaller with adjustable quality. GIF makes every capture a single-frame GIF, needs ffmpeg, and is limited to 256 colors - pick it for a site that takes nothing else. The format also applies to uploads and to the clipboard-encoded image where relevant.")
                        UComboBox {
                            width: 150
                            model: ["png", "jpg", "webp", "gif"]
                            currentIndex: Math.max(0, model.indexOf(App.settings.imageFormat))
                            onActivated: (i) => App.settings.imageFormat = model[i]
                        }
                    }
                    SettingRow {
                        label: qsTr("Quality (JPEG/WebP/GIF): %1").arg(App.settings.imageQuality)
                        icon: "line-gauge"
                        help: qsTr("Compression quality for lossy formats.")
                        helpDetail: qsTr("Higher means better fidelity and larger files. PNG ignores this setting because it is always lossless. For GIF it buys palette entries instead: 64 colors below 40, 128 below 75, the full 256 above.")
                        USlider {
                            width: 200
                            from: 10; to: 100
                            value: App.settings.imageQuality
                            onMoved: (v) => App.settings.imageQuality = Math.round(v)
                        }
                    }
                    Column {
                        width: parent.width
                        spacing: 4
                        Text {
                            id: templateCaption
                            objectName: "settingsTemplateCaption"
                            text: qsTr("Filename template. Available tokens: %date%, %time%, %datetime%, %unix%, %rand%, %i% (counter)")
                            color: Theme.textTertiary
                            font.pixelSize: Theme.fontS
                            width: parent.width
                            wrapMode: Text.Wrap
                        }
                        UTextField {
                            id: templateField
                            objectName: "settingsTemplateField"  // smoke: leaving the field
                            width: parent.width
                            // Caption + field, with no placeholder to fall back
                            // on: unnamed before this. The caption is a whole
                            // sentence, so only its subject is the name and the
                            // token list rides along as the description - a
                            // name is what an element list shows, and a
                            // paragraph makes a poor entry there.
                            accessibleName: qsTr("Filename template")
                            accessibleDescription: templateCaption.text
                            text: App.settings.filenameTemplate
                            onEdited: (t) => App.settings.filenameTemplate = t
                            // Draws %date% and friends as pills, so a token
                            // reads as one thing and a typo in one is visible
                            // as the pill that never appeared.
                            tokenPattern: page.filenameHelp.pattern || ""
                            // Pushed rather than pulled: the bar lives out in
                            // paneArea (below), which cannot see an id declared
                            // inside a pane's Component.
                            onInputActiveFocusChanged: {
                                if (templateField.inputActiveFocus) {
                                    varBar.viewport = imagePane
                                    varBar.vars = page.filenameHelp.vars || []
                                    varBar.field = templateField
                                } else if (varBar.field === templateField) {
                                    varBar.field = null
                                }
                            }
                            // The pane is a Loader's content and can go away
                            // under the bar; a stale field here would be a
                            // dangling pointer, not merely a wrong one.
                            Component.onDestruction: {
                                if (varBar.field === templateField)
                                    varBar.field = null
                            }
                        }
                        Text {
                            // filenamePreview() is a plain Q_INVOKABLE with no
                            // dependency tracking — reference the settings it
                            // uses so the preview updates while typing.
                            text: {
                                App.settings.filenameTemplate
                                App.settings.imageFormat
                                App.settings.filenameCounter
                                return qsTr("Preview: %1").arg(App.filenamePreview())
                            }
                            color: Theme.accent
                            font.pixelSize: Theme.fontS
                            font.family: "monospace"
                        }
                    }
                    SettingRow {
                        label: qsTr("Open file after saving")
                        icon: "line-folder"
                        help: qsTr("Opens each capture in your image viewer after saving.")
                        helpDetail: qsTr("Uses the system default application for the file type. Independent from the editor; this only opens the saved file.")
                        USwitch { objectName: "settingsOpenAfterSaveSwitch"; checked: App.settings.openAfterSave; onToggled: (c) => App.settings.openAfterSave = c }
                    }
                    SettingRow {
                        label: qsTr("Ask where to save")
                        icon: "line-folder"
                        help: qsTr("Prompts for a location for each capture instead of saving straight to the folder.")
                        helpDetail: qsTr("Requires saving to be enabled. Canceling the dialog skips the save - the capture still lands in history and on the clipboard. The screenshots folder above is the starting location.")
                        USwitch { checked: App.settings.askWhereToSave; onToggled: (c) => App.settings.askWhereToSave = c }
                    }
                    SettingRow {
                        label: qsTr("Date subfolders")
                        icon: "line-calendar"
                        help: qsTr("Organizes saved screenshots and recordings into per-month subfolders (yyyy-MM).")
                        helpDetail: qsTr("Keeps busy capture folders tidy. The subfolder is created under both the screenshots and the recordings folder above.")
                        USwitch { checked: App.settings.dateSubfolders; onToggled: (c) => App.settings.dateSubfolders = c }
                    }
                    SettingRow {
                        label: qsTr("Strip image metadata")
                        icon: "line-shield"
                        help: qsTr("Removes text, DPI and description metadata from saved files.")
                        helpDetail: qsTr("Captures normally carry no metadata; this guarantees a clean PNG/JPEG/WebP even when the editor or a loaded source added some.")
                        USwitch { checked: App.settings.stripMetadata; onToggled: (c) => App.settings.stripMetadata = c }
                    }
                }
            }

            SettingsGroup {
                width: page.cardWidth
                Column {
                    width: parent.width
                    spacing: Theme.spacingS
                    SectionTitle { text: qsTr("Upload from a folder") }
                    SettingRow {
                        id: watchFolderRow
                        label: qsTr("Watched folder")
                        icon: "line-folder"
                        help: qsTr("Uploads every new file that lands in this folder. Empty is off.")
                        helpDetail: qsTr("Each file goes to the active server once it has stopped changing for a second, then the after-upload actions run. Files already in the folder, hidden files and partial downloads are left alone, and captures Unisic saves there follow \"Upload to the server\" instead.")
                        UTextField {
                            width: Math.min(420, page.cardWidth - 140)
                            placeholder: qsTr("No folder")
                            // Set here, so the row bridge keeps off it: the
                            // error under the card is a Text, which a screen
                            // reader never reaches on its own.
                            accessibleDescription: watchFolderError.visible ? watchFolderError.text : watchFolderRow.help
                            text: App.settings.watchFolder
                            // Applied on Enter or leaving the field, never per
                            // keystroke: a pause on an existing parent folder
                            // would start uploading what lands there.
                            onAccepted: App.settings.watchFolder = text
                            onInputActiveFocusChanged: if (!inputActiveFocus) App.settings.watchFolder = text
                        }
                    }
                    Text {
                        id: watchFolderError
                        width: parent.width
                        wrapMode: Text.WordWrap
                        visible: App.settings.watchFolder.trim() !== "" && !App.watchFolderActive
                        text: qsTr("This is not a folder, so nothing is watched.")
                        color: Theme.danger
                        font.pixelSize: Theme.fontS
                    }
                }
            }
            SettingsGroup {
                width: page.cardWidth
                Column {
                    width: parent.width
                    spacing: Theme.spacingS
                    SectionTitle { text: qsTr("Image conversion") }
                    Text {
                        width: parent.width
                        wrapMode: Text.WordWrap
                        text: qsTr("Re-encodes pictures into another format on the way in, on the way out, or when one turns out too big. The quality slider above applies to every conversion.")
                        color: Theme.textTertiary
                        font.pixelSize: Theme.fontS
                    }
                    SettingRow {
                        label: qsTr("Convert files I bring in")
                        icon: "line-image"
                        help: qsTr("A picture dropped, pasted or opened here is saved in the format above instead of the one it arrived in.")
                        helpDetail: qsTr("The converted picture is a new file beside the original, which stays untouched: an in-place rewrite would leave the name disagreeing with the bytes, and a lossy re-encode over someone's only copy is not something a Save button should do quietly. Files already in the chosen format are saved normally.")
                        USwitch { checked: App.settings.convertIncoming; onToggled: (c) => App.settings.convertIncoming = c }
                    }
                    SettingRow {
                        label: qsTr("Convert files over a size")
                        icon: "line-resize"
                        help: qsTr("A saved capture larger than the limit below is re-encoded into a lighter format.")
                        helpDetail: qsTr("Runs right after the save, so history, the notification and the clipboard all point at the converted file. If the re-encode does not actually come out smaller, the original is kept and nothing is said - the rule can never make a file worse. It leaves manual choices alone: Save as GIF and the history Convert to entries are never overridden.")
                        USwitch { checked: App.settings.autoConvertLarge; onToggled: (c) => App.settings.autoConvertLarge = c }
                    }
                    SettingRow {
                        available: App.settings.autoConvertLarge
                        label: qsTr("Convert over: %1 MB").arg(App.settings.autoConvertOverMb)
                        icon: "line-resize"
                        help: qsTr("Size at which a saved capture is converted.")
                        USlider {
                            width: 200
                            from: 1; to: 50; stepSize: 1
                            value: App.settings.autoConvertOverMb
                            onMoved: (v) => App.settings.autoConvertOverMb = Math.round(v)
                        }
                    }
                    SettingRow {
                        available: App.settings.autoConvertLarge
                        label: qsTr("Convert into")
                        icon: "line-image"
                        help: qsTr("Format for the over-size conversion.")
                        helpDetail: qsTr("WebP is the usual answer: it keeps transparency and is far smaller than PNG. JPEG is smaller still but drops transparency, so a capture with any keeps its original file.")
                        UComboBox {
                            width: 150
                            model: ["png", "jpg", "webp", "gif"]
                            currentIndex: Math.max(0, model.indexOf(App.settings.autoConvertFormat))
                            onActivated: (i) => App.settings.autoConvertFormat = model[i]
                        }
                    }
                    SettingRow {
                        label: qsTr("Upload format")
                        icon: "line-upload"
                        help: qsTr("Format for uploaded pictures, independent of what lands on disk.")
                        helpDetail: qsTr("Lets you keep lossless PNG files locally while sending something lighter, or the other way round. The file on disk and the one in history are never touched - the conversion happens on the bytes being sent. Recordings and animated GIFs upload as they are.")
                        UComboBox {
                            width: 180
                            // The setting stores an extension, or "" for "leave
                            // it alone" - the labels are shown, never stored.
                            property var codes: ["", "png", "jpg", "webp", "gif"]
                            model: [qsTr("Same as the saved file"), "PNG", "JPEG", "WebP", "GIF"]
                            currentIndex: Math.max(0, codes.indexOf(App.settings.uploadFormat))
                            onActivated: (i) => App.settings.uploadFormat = codes[i]
                        }
                    }
                }
            }
        }
        }

        // ===== Notifications (5): all capture feedback in one place — the
        // cards (master switch, style, position, timing) AND the sound cues.
        // The style row lived on Appearance and the rest on Preferences; that
        // split is exactly what made these settings hard to find. =====
        Loader {
            anchors.fill: parent
            readonly property int tabIndex: 6
            visible: page.tab === 6 || page.searchPanesWanted
            opacity: (page.tab === 6 && !page.searchActive) ? 1 : 0
            enabled: page.tab === 6 && !page.searchActive
            property bool touched: false
            active: touched || visible
            // Search-driven builds incubate asynchronously so even the
            // debounced pane build never stalls typing; a direct tab visit
            // stays synchronous (instant pane on click).
            asynchronous: page.searchActive && !touched
            // Search-driven loads stay transient: latch only a REAL visit, or one
            // search would pin every pane (~thousands of items) for the app lifetime.
            // Latching goes through latchTimer, never straight from here - see
            // the timer's comment for why an inline `touched = true` is a
            // binding loop.
            onLoaded: {
                if (!page.searchActive)
                    latchTimer.restart()
                else
                    Qt.callLater(page.rebuildSearch)
            }
            sourceComponent: ScrollPane {
            SettingsGroup {
                width: page.cardWidth
                Column {
                    width: parent.width
                    spacing: Theme.spacingS
                    SectionTitle { text: qsTr("Notifications") }
                    // The live capture card sits at the very top, above the
                    // settings that shape it — the same interactive selector the
                    // welcome screen uses. It shows the real card in the chosen
                    // style and corner; click an action to hide it (click the
                    // faded one to bring it back), drag to reorder. No popup is
                    // thrown at the screen corner.
                    Column {
                        width: parent.width
                        spacing: Theme.spacingS
                        visible: App.settings.showCapturePopup && App.capCustomNotification
                        UNotifPreview {
                            width: parent.width
                            style: App.settings.capturePopupStyle
                            position: App.settings.capturePopupPosition
                        }
                        Text {
                            width: parent.width
                            wrapMode: Text.WordWrap
                            text: qsTr("Hide the buttons you never press; the rest spread out over the freed room. A button still only appears when the capture can back it - an upload link, OCR support, a saved file.")
                            color: Theme.textTertiary
                            font.pixelSize: Theme.fontS
                        }
                    }
                    SettingRow {
                        label: qsTr("Show notifications")
                        icon: "line-bell"
                        // No notification backend at all → the switch would do
                        // nothing; grey it out with the reason instead.
                        available: App.capNativeNotification || App.capCustomNotification
                        hint: (App.capNativeNotification || App.capCustomNotification) ? ""
                              : qsTr("No notification support was detected on this desktop: there is no notification server and the compositor has no layer-shell, so Unisic cannot show any notification.")
                        help: qsTr("Master switch for all app notifications.")
                        helpDetail: qsTr("Covers toasts and capture notifications alike. When off, Unisic stays completely silent: captures, uploads and errors produce no visual feedback outside the main window.")
                        USwitch { checked: App.settings.showNotifications; onToggled: (c) => App.settings.showNotifications = c }
                    }
                    SettingRow {
                        label: qsTr("Show Unisic's own card")
                        icon: "line-card"
                        // The stylized card needs layer-shell; without it the
                        // native desktop notification is used regardless.
                        available: App.capCustomNotification
                        hint: App.capCustomNotification ? ""
                              : qsTr("This compositor has no layer-shell support, so Unisic cannot draw its own stylized card. Native desktop notifications are used instead.")
                        help: qsTr("Draws capture notifications as Unisic's own themed card.")
                        helpDetail: qsTr("On: the capture notification is Unisic's stylized always-on-top card (layer-shell), with the position, style and auto-hide options below.\nOff or unsupported: a native desktop notification is shown instead - the capture feedback itself never disappears; use the master switch above to silence everything.")
                        USwitch {
                            checked: App.settings.showCapturePopup
                            enabled: App.settings.showNotifications
                            onToggled: (c) => App.settings.showCapturePopup = c
                        }
                    }
                    SettingRow {
                        visible: App.settings.showCapturePopup
                        available: App.capCustomNotification
                        hint: App.capCustomNotification ? ""
                              : qsTr("The style only applies to the card Unisic draws itself; a native notification is drawn by the system server.")
                        label: qsTr("Notification style")
                        icon: "line-palette"
                        help: qsTr("How the capture card looks, from full card to tiny pill.")
                        helpDetail: qsTr("Casual: the full card with a large thumbnail, title and a row of action buttons.\nCompact: a tighter card with a medium thumbnail, filename and the same actions.\nSmall: one slim row with tiny inline action icons.\nMinimal: a pill with just the filename; clicking it opens the floating preview.\nThumbnail: image-first, the capture fills the card and actions stay visible over it.\n\nApplies to the next capture.")
                        UComboBox {
                            id: popupStyleCombo
                            width: 180
                            model: [qsTr("Casual"), qsTr("Compact"), qsTr("Small"), qsTr("Minimal"), qsTr("Thumbnail")]
                            currentIndex: Math.max(0, ["casual", "compact", "small", "minimal", "thumbnail"].indexOf(App.settings.capturePopupStyle))
                            onActivated: (i) => App.settings.capturePopupStyle = ["casual", "compact", "small", "minimal", "thumbnail"][i]
                        }
                    }
                    SettingRow {
                        // Corner applies to any card Unisic positions itself — the
                        // layer-shell card AND the GNOME XWayland helper (which is
                        // handed this corner). Only a native server-drawn
                        // notification ignores it.
                        visible: App.settings.showCapturePopup
                        available: App.capCustomNotification
                        hint: App.capCustomNotification ? ""
                              : qsTr("The system notification server decides the position here, because this compositor has no card for Unisic to place.")
                        label: qsTr("Notification position")
                        icon: "line-position"
                        help: qsTr("Screen corner where the capture card appears.")
                        helpDetail: qsTr("Applies to the card Unisic draws itself (the layer-shell card or the GNOME XWayland card). Native desktop notifications are placed by the system notification server and ignore this.")
                        UComboBox {
                            id: popupPosCombo
                            width: 180
                            model: page.popupPosNames
                            currentIndex: Math.max(0, page.popupPosIds.indexOf(App.settings.capturePopupPosition))
                            onActivated: (i) => App.settings.capturePopupPosition = page.popupPosIds[i]
                        }
                    }
                    SettingRow {
                        visible: App.settings.showCapturePopup
                        label: qsTr("Distance from the screen edge")
                        icon: "line-ruler"
                        help: qsTr("Gap between the capture card and the edge of the screen.")
                        helpDetail: qsTr("Unisic already keeps the card clear of panels that reserve space for themselves. Raise this when a dock or panel still sits in the way - Wayland gives an app no way to see where those are, so this is the manual knob.")
                        UValueCombo {
                            id: popupMarginCombo
                            width: 120
                            values: [0, 8, 16, 24, 48, 64, 96]
                            from: 0; to: 400
                            suffix: " px"
                            value: App.settings.capturePopupMargin
                            onChanged: (v) => App.settings.capturePopupMargin = v
                        }
                    }
                    SettingRow {
                        visible: App.settings.showCapturePopup
                        label: qsTr("Hide after")
                        icon: "line-timer"
                        help: qsTr("How long the capture card stays on screen. 0 keeps it open.")
                        helpDetail: qsTr("After this many seconds the card disappears on its own. Set 0 to keep it open until you dismiss it manually.")
                        UValueCombo {
                            width: 120
                            values: [0, 3, 5, 8, 10, 15, 30, 60]
                            from: 0; to: 600
                            suffix: " s"
                            tooltip: qsTr("0 = keep open")
                            value: App.settings.capturePopupDurationSec
                            onChanged: (v) => App.settings.capturePopupDurationSec = v
                        }
                    }
                    SettingRow {
                        visible: App.settings.showCapturePopup
                        label: qsTr("Hide during fullscreen and Do Not Disturb")
                        icon: "line-moon"
                        help: qsTr("Mutes capture cards while a fullscreen app or DND is active.")
                        helpDetail: qsTr("Uses the notification server's inhibition state (fullscreen application, Do Not Disturb, screen sharing). Inhibitors that were already stuck when Unisic started are ignored, so a misbehaving third-party app can't silence your capture feedback forever.")
                        USwitch { checked: App.settings.muteOnFullscreen; onToggled: (c) => App.settings.muteOnFullscreen = c }
                    }
                }
            }

            SettingsGroup {
                width: page.cardWidth
                Column {
                    width: parent.width
                    spacing: Theme.spacingS
                    SectionTitle { text: qsTr("Sounds") }
                    SettingRow {
                        label: qsTr("Capture sound")
                        icon: "line-music"
                        help: qsTr("Plays a short sound when a screenshot is taken.")
                        helpDetail: qsTr("A fullscreen capture has no on-screen feedback, so it can be hard to tell it happened. Pick a bundled cue - Shutter, Click, Beep, Ding or Pop - a custom sound, or Off. Custom sounds are .wav/.ogg files in ~/.config/unisic/sounds (add them there or with the + button). The sound plays through the system audio (pw-play/paplay/aplay).")
                        Row {
                            spacing: Theme.spacingS
                            UComboBox {
                                id: soundCombo
                                width: 160
                                anchors.verticalCenter: parent.verticalCenter
                                property var ids: App.captureSoundIds()
                                function labelFor(sid) {
                                    if (sid === "off") return qsTr("Off")
                                    if (sid === "shutter") return qsTr("Shutter")
                                    if (sid === "click") return qsTr("Click")
                                    if (sid === "beep") return qsTr("Beep")
                                    if (sid === "ding") return qsTr("Ding")
                                    if (sid === "pop") return qsTr("Pop")
                                    if (sid === "chime") return qsTr("Chime")
                                    if (sid === "blip") return qsTr("Blip")
                                    if (sid === "snap") return qsTr("Snap")
                                    if (sid === "knock") return qsTr("Knock")
                                    return sid
                                }
                                model: ids.map(labelFor)
                                currentIndex: Math.max(0, ids.indexOf(App.settings.captureSound))
                                onActivated: (i) => App.settings.captureSound = ids[i]
                            }
                            UIconButton {
                                iconName: "play"; iconSize: 15
                                width: 34; height: 34
                                anchors.verticalCenter: parent.verticalCenter
                                tooltip: qsTr("Preview")
                                enabled: App.settings.captureSound !== "off"
                                onClicked: App.previewCaptureSound()
                            }
                            UIconButton {
                                iconName: "list-add"; iconSize: 15
                                width: 34; height: 34
                                anchors.verticalCenter: parent.verticalCenter
                                tooltip: qsTr("Add custom sound")
                                onClicked: {
                                    var id = App.addCustomSound()
                                    if (id !== "") {
                                        App.settings.captureSound = id
                                        soundCombo.ids = App.captureSoundIds()
                                        recSoundCombo.ids = App.captureSoundIds()
                                        recStartSoundCombo.ids = App.captureSoundIds()
                                    }
                                }
                            }
                        }
                    }
                    SettingRow {
                        label: qsTr("Recording sound")
                        icon: "line-music"
                        help: qsTr("Plays a short sound when a recording or GIF is finished.")
                        helpDetail: qsTr("Encoding can take a while after you stop a recording, so this cue tells you the file is actually ready. It is separate from the screenshot sound: pick a bundled cue - Shutter, Click, Beep, Ding or Pop - a custom sound, or Off. Custom sounds are .wav/.ogg files in ~/.config/unisic/sounds (shared with the capture sound).")
                        Row {
                            spacing: Theme.spacingS
                            UComboBox {
                                id: recSoundCombo
                                width: 160
                                anchors.verticalCenter: parent.verticalCenter
                                property var ids: App.captureSoundIds()
                                model: ids.map(soundCombo.labelFor)
                                currentIndex: Math.max(0, ids.indexOf(App.settings.recordingSound))
                                onActivated: (i) => App.settings.recordingSound = ids[i]
                            }
                            UIconButton {
                                iconName: "play"; iconSize: 15
                                width: 34; height: 34
                                anchors.verticalCenter: parent.verticalCenter
                                tooltip: qsTr("Preview")
                                enabled: App.settings.recordingSound !== "off"
                                onClicked: App.previewRecordingSound()
                            }
                            UIconButton {
                                iconName: "list-add"; iconSize: 15
                                width: 34; height: 34
                                anchors.verticalCenter: parent.verticalCenter
                                tooltip: qsTr("Add custom sound")
                                onClicked: {
                                    var id = App.addCustomSound()
                                    if (id !== "") {
                                        App.settings.recordingSound = id
                                        soundCombo.ids = App.captureSoundIds()
                                        recSoundCombo.ids = App.captureSoundIds()
                                        recStartSoundCombo.ids = App.captureSoundIds()
                                    }
                                }
                            }
                        }
                    }
                    SettingRow {
                        label: qsTr("Recording start sound")
                        icon: "line-music"
                        help: qsTr("Plays a short sound the moment recording begins (after the countdown).")
                        helpDetail: qsTr("Separate from the finished-recording cue: this fires when capture actually starts. Pick a bundled cue - Shutter, Click, Beep, Ding or Pop - a custom sound, or Off.")
                        Row {
                            spacing: Theme.spacingS
                            UComboBox {
                                id: recStartSoundCombo
                                width: 160
                                anchors.verticalCenter: parent.verticalCenter
                                property var ids: App.captureSoundIds()
                                model: ids.map(soundCombo.labelFor)
                                currentIndex: Math.max(0, ids.indexOf(App.settings.recordStartSound))
                                onActivated: (i) => App.settings.recordStartSound = ids[i]
                            }
                            UIconButton {
                                iconName: "play"; iconSize: 15
                                width: 34; height: 34
                                anchors.verticalCenter: parent.verticalCenter
                                tooltip: qsTr("Preview")
                                enabled: App.settings.recordStartSound !== "off"
                                onClicked: App.previewRecordStartSound()
                            }
                            UIconButton {
                                iconName: "list-add"; iconSize: 15
                                width: 34; height: 34
                                anchors.verticalCenter: parent.verticalCenter
                                tooltip: qsTr("Add custom sound")
                                onClicked: {
                                    var id = App.addCustomSound()
                                    if (id !== "") {
                                        App.settings.recordStartSound = id
                                        soundCombo.ids = App.captureSoundIds()
                                        recSoundCombo.ids = App.captureSoundIds()
                                        recStartSoundCombo.ids = App.captureSoundIds()
                                    }
                                }
                            }
                        }
                    }
                    SettingRow {
                        label: qsTr("Sound volume: %1 %").arg(App.settings.soundVolume)
                        icon: "line-volume"
                        help: qsTr("Playback volume for the capture and recording sound cues.")
                        helpDetail: qsTr("0 is muted. Applied via the player (pw-play/paplay); aplay has no volume flag and plays at the sample level.")
                        USlider {
                            width: 200
                            from: 0; to: 100
                            value: App.settings.soundVolume
                            onMoved: (v) => App.settings.soundVolume = Math.round(v)
                        }
                    }
                }
            }
        }
        }

        // ===== Appearance (6): theme, window chrome, tray icon =====
        Loader {
            anchors.fill: parent
            readonly property int tabIndex: 7
            visible: page.tab === 7 || page.searchPanesWanted
            opacity: (page.tab === 7 && !page.searchActive) ? 1 : 0
            enabled: page.tab === 7 && !page.searchActive
            property bool touched: false
            active: touched || visible
            // Search-driven builds incubate asynchronously so even the
            // debounced pane build never stalls typing; a direct tab visit
            // stays synchronous (instant pane on click).
            asynchronous: page.searchActive && !touched
            // Search-driven loads stay transient: latch only a REAL visit, or one
            // search would pin every pane (~thousands of items) for the app lifetime.
            // Latching goes through latchTimer, never straight from here - see
            // the timer's comment for why an inline `touched = true` is a
            // binding loop.
            onLoaded: {
                if (!page.searchActive)
                    latchTimer.restart()
                else
                    Qt.callLater(page.rebuildSearch)
            }
            sourceComponent: ScrollPane {
            SettingsGroup {
                width: page.cardWidth
                Column {
                    width: parent.width
                    spacing: Theme.spacingS
                    SectionTitle { text: qsTr("Appearance") }
                    SettingRow {
                        label: qsTr("Theme")
                        icon: "line-palette"
                        help: qsTr("Color theme for the whole app.")
                        helpDetail: qsTr("“System” follows your desktop's light/dark scheme live; the other entries are fixed palettes. Windows, cards and the editor all re-theme instantly.")
                        UComboBox {
                            width: 220
                            model: page.themeNames
                            currentIndex: Math.max(0, page.themeIds.indexOf(ThemeController.themeName))
                            onActivated: (i) => ThemeController.themeName = page.themeIds[i]
                        }
                    }
                    Text {
                        width: parent.width
                        wrapMode: Text.WordWrap
                        text: qsTr("The System theme follows your desktop's light/dark mode and accent color.")
                        color: Theme.textTertiary
                        font.pixelSize: Theme.fontS
                    }
                    SettingRow {
                        label: qsTr("Custom themes")
                        icon: "line-folder"
                        help: qsTr("Drop .json theme files into the themes folder - they appear in the list above and reload live while you edit them.")
                        helpDetail: qsTr("Opening the folder for the first time creates a commented example theme (8 colors are enough; everything else is derived, and any derived color can be overridden). Share the file to share the theme. A broken file is skipped and its reason is listed here.")
                        Row {
                            spacing: Theme.spacingS
                            UButton { compact: true; variant: "tonal"; text: qsTr("Open themes folder"); onClicked: ThemeController.openThemesFolder() }
                            UButton { compact: true; variant: "tonal"; text: qsTr("Reload"); onClicked: ThemeController.reloadCustomThemes() }
                        }
                    }
                    Text {
                        width: parent.width
                        visible: ThemeController.customThemeErrors.length > 0
                        wrapMode: Text.WordWrap
                        text: ThemeController.customThemeErrors.join("\n")
                        color: Theme.danger
                        font.pixelSize: Theme.fontS
                    }
                }
            }

            SettingsGroup {
                width: page.cardWidth
                Column {
                    width: parent.width
                    spacing: Theme.spacingS
                    SectionTitle { text: qsTr("Window decoration") }
                    SettingRow {
                        label: qsTr("Use system window decoration")
                        icon: "line-window"
                        help: qsTr("Uses the desktop's normal title bar and borders.")
                        helpDetail: qsTr("When off, Unisic draws its own frameless chrome. Turn this on if window dragging/snapping misbehaves on your compositor.")
                        USwitch { checked: App.settings.useSystemDecoration; onToggled: (c) => App.settings.useSystemDecoration = c }
                    }
                    Text {
                        width: parent.width
                        wrapMode: Text.WordWrap
                        text: qsTr("Off = Unisic draws its own title bar with themed minimize/maximize/close buttons.")
                        color: Theme.textTertiary
                        font.pixelSize: Theme.fontS
                    }
                }
            }

            SettingsGroup {
                width: page.cardWidth
                Column {
                    width: parent.width
                    spacing: Theme.spacingM
                    SectionTitle { text: qsTr("System tray icon") }
                    Text {
                        width: parent.width
                        wrapMode: Text.WordWrap
                        text: qsTr("Click an icon to use it in the system tray. Drop your own .png/.svg files into the icons folder and they appear here automatically.")
                        color: Theme.textTertiary
                        font.pixelSize: Theme.fontS
                    }

                    Flow {
                        width: parent.width
                        spacing: Theme.spacingS

                        // Shared by both tile Repeaters below.
                        Component {
                            id: trayTileDelegate
                            Rectangle {
                                id: tile
                                required property var modelData
                                readonly property bool sel: App.settings.trayIconPath === modelData.path
                                function _activate() { App.selectTrayIcon(tile.modelData.path) }
                                width: 62; height: 62
                                radius: Theme.radiusM
                                color: sel ? Qt.rgba(Theme.accent.r, Theme.accent.g, Theme.accent.b, 0.18)
                                            : Theme.surfaceHi
                                border.width: sel ? 2 : 1
                                border.color: sel ? Theme.accent : Theme.divider
                                Image {
                                    anchors.centerIn: parent
                                    width: 38; height: 38
                                    source: tile.modelData.src
                                    fillMode: Image.PreserveAspectFit
                                    sourceSize.width: 76; sourceSize.height: 76
                                    smooth: true
                                    asynchronous: true
                                }
                                MouseArea {
                                    id: tileMouse
                                    anchors.fill: parent
                                    hoverEnabled: true
                                    cursorShape: Qt.PointingHandCursor
                                    onClicked: tile._activate()
                                }

                                activeFocusOnTab: true
                                Keys.onSpacePressed: (e) => UKeys.activate(e, tile._activate)
                                Keys.onReturnPressed: (e) => UKeys.activate(e, tile._activate)
                                Keys.onEnterPressed: (e) => UKeys.activate(e, tile._activate)
                                Accessible.role: Accessible.Button
                                // The tile is nothing but a picture, so its
                                // only spoken identity is the tooltip label.
                                Accessible.name: qsTr("Tray icon %1").arg(tile.modelData.label)
                                Accessible.focusable: tile.activeFocusOnTab
                                Accessible.checkable: true
                                Accessible.checked: tile.sel
                                Accessible.onPressAction: tile._activate()
                                UFocusRing { inset: 1 }
                                // UHoverTip, not Controls' ToolTip: the Basic
                                // style's grey box matches nothing else here.
                                UHoverTip {
                                    anchor: parent
                                    text: tile.modelData.label
                                    show: tileMouse.containsMouse && tile.modelData.path !== ""
                                }
                            }
                        }

                        Repeater {
                            // Rebuilds when the drop-in folder or the OS
                            // light/dark scheme changes. Deliberately does NOT
                            // reference trayIconPath: selection is tracked per
                            // delegate (sel), and reading it here would rebuild
                            // every tile — re-running the trayIconThumb
                            // recolors — on each selection click.
                            model: {
                                // Referenced so the thumbnails re-render when the
                                // OS light/dark scheme flips.
                                var color = App.trayContrastColor
                                var bundled = App.bundledTrayIcons
                                var presets = App.trayIconPresets
                                var arr = [{ path: "", label: qsTr("Default"),
                                             src: "qrc:/resources/icons/unisic.svg" }]
                                // App-shipped presets are monochrome — recolor the
                                // preview to contrast the scheme, like the tray.
                                for (var b = 0; b < bundled.length; b++)
                                    arr.push({ path: bundled[b],
                                               label: page.iconLabel(bundled[b]),
                                               src: App.trayIconThumb(bundled[b], color) })
                                for (var i = 0; i < presets.length; i++)
                                    arr.push({ path: presets[i],
                                               label: page.iconLabel(presets[i]),
                                               src: App.fileDragUri(presets[i]) })
                                return arr
                            }
                            delegate: trayTileDelegate
                        }

                        Repeater {
                            // A file picked from elsewhere still gets a tile so
                            // the current choice is always visible/selected.
                            // Its own Repeater: this is the one tile that must
                            // follow trayIconPath, and it is at most one item.
                            model: {
                                var cur = App.settings.trayIconPath
                                if (cur !== "" && App.trayIconPresets.indexOf(cur) === -1
                                        && App.bundledTrayIcons.indexOf(cur) === -1)
                                    return [{ path: cur, label: page.iconLabel(cur),
                                              src: App.fileDragUri(cur) }]
                                return []
                            }
                            delegate: trayTileDelegate
                        }

                        // "+" tile — pick an image; it is copied into the icons
                        // folder and selected.
                        Rectangle {
                            id: addIconTile
                            width: 62; height: 62
                            radius: Theme.radiusM
                            color: Theme.surfaceHi
                            border.width: 1
                            border.color: Theme.divider
                            function _activate() { App.addTrayIcon() }
                            Text {
                                anchors.centerIn: parent
                                text: "+"
                                color: Theme.textSecondary
                                font.pixelSize: 30
                            }
                            MouseArea {
                                id: addIconMouse
                                anchors.fill: parent
                                hoverEnabled: true
                                cursorShape: Qt.PointingHandCursor
                                onClicked: addIconTile._activate()
                            }

                            activeFocusOnTab: true
                            Keys.onSpacePressed: (e) => UKeys.activate(e, addIconTile._activate)
                            Keys.onReturnPressed: (e) => UKeys.activate(e, addIconTile._activate)
                            Keys.onEnterPressed: (e) => UKeys.activate(e, addIconTile._activate)
                            Accessible.role: Accessible.Button
                            Accessible.name: qsTr("Add an icon")
                            Accessible.focusable: addIconTile.activeFocusOnTab
                            Accessible.onPressAction: addIconTile._activate()
                            UFocusRing { inset: 1 }
                            UHoverTip {
                                anchor: parent
                                text: qsTr("Add an icon (copies it here)")
                                show: addIconMouse.containsMouse
                            }
                        }
                    }

                    Row {
                        spacing: Theme.spacingS
                        UButton { compact: true; variant: "tonal"; iconName: "folder-open"; text: qsTr("Open folder with icons"); onClicked: App.openDirectory(App.trayIconsDir()) }
                        UButton {
                            compact: true; variant: "ghost"; text: qsTr("Reset")
                            visible: App.settings.trayIconPath !== ""
                            onClicked: App.clearTrayIcon()
                        }
                    }
                }
            }

            SettingsGroup {
                width: page.cardWidth
                Column {
                    width: parent.width
                    spacing: Theme.spacingS
                    SectionTitle { text: qsTr("System tray menu") }
                    Text {
                        width: parent.width
                        wrapMode: Text.WordWrap
                        text: qsTr("Choose which entries the tray menu shows. Open Unisic and Quit always stay.")
                        color: Theme.textTertiary
                        font.pixelSize: Theme.fontS
                    }
                    // Drawn like the menu it controls: one popup panel, a rule
                    // between groups, the bundled glyph the menu itself uses.
                    // A row is the whole control; hidden rows go dim and
                    // struck through, locked rows carry a lock instead.
                    Rectangle {
                        width: Math.min(parent.width, 360)
                        height: trayPreview.implicitHeight + 2 * Theme.spacingS
                        radius: Theme.radiusM
                        color: Theme.surfaceHi
                        border.width: 1
                        border.color: Theme.divider
                        Column {
                            id: trayPreview
                            x: Theme.spacingS
                            y: Theme.spacingS
                            width: parent.width - 2 * Theme.spacingS
                            Repeater {
                                model: App.trayMenuEntries
                                delegate: Item {
                                    id: trayRow
                                    required property var modelData
                                    required property int index
                                    readonly property bool locked: modelData.locked
                                    readonly property bool shown: locked || !page.trayItemHidden(modelData.id)
                                    readonly property bool groupStart: index > 0
                                        && App.trayMenuEntries[index - 1].group !== modelData.group
                                    function _activate() {
                                        if (!locked) page.setTrayItemHidden(modelData.id, shown)
                                    }
                                    width: parent.width
                                    height: 34 + (groupStart ? Theme.spacingS * 2 + 1 : 0)
                                    Rectangle {
                                        visible: trayRow.groupStart
                                        x: Theme.spacingS
                                        y: Theme.spacingS
                                        width: parent.width - 2 * Theme.spacingS
                                        height: 1
                                        color: Theme.divider
                                    }
                                    Rectangle {
                                        id: rowBody
                                        anchors.bottom: parent.bottom
                                        width: parent.width
                                        height: 34
                                        radius: Theme.radiusS
                                        color: !trayRow.locked && rowMouse.containsMouse
                                               ? Qt.rgba(Theme.accent.r, Theme.accent.g, Theme.accent.b, 0.18)
                                               : "transparent"
                                        // Forced to the bundled glyph so the
                                        // preview matches the menu on any
                                        // desktop icon theme.
                                        UIcon {
                                            id: rowIcon
                                            x: Theme.spacingM
                                            anchors.verticalCenter: parent.verticalCenter
                                            name: trayRow.modelData.icon
                                            iconStyle: "custom"
                                            size: 18
                                            color: Theme.textPrimary
                                            opacity: trayRow.shown ? 1 : 0.35
                                        }
                                        Text {
                                            anchors.left: rowIcon.right
                                            anchors.leftMargin: 10
                                            anchors.right: rowMark.left
                                            anchors.rightMargin: Theme.spacingS
                                            anchors.verticalCenter: parent.verticalCenter
                                            text: trayRow.modelData.label
                                            elide: Text.ElideRight
                                            color: Theme.textPrimary
                                            font.pixelSize: Theme.fontM
                                            font.strikeout: !trayRow.shown
                                            opacity: trayRow.shown ? 1 : 0.4
                                        }
                                        UIcon {
                                            id: rowMark
                                            anchors.right: parent.right
                                            anchors.rightMargin: Theme.spacingM
                                            anchors.verticalCenter: parent.verticalCenter
                                            name: trayRow.locked ? "lock" : "checkmark"
                                            iconStyle: "custom"
                                            size: 16
                                            color: trayRow.locked ? Theme.textTertiary : Theme.accent
                                            visible: trayRow.locked || trayRow.shown
                                        }
                                        MouseArea {
                                            id: rowMouse
                                            anchors.fill: parent
                                            enabled: !trayRow.locked
                                            hoverEnabled: true
                                            cursorShape: Qt.PointingHandCursor
                                            onClicked: trayRow._activate()
                                        }
                                        activeFocusOnTab: !trayRow.locked
                                        Keys.onSpacePressed: (e) => UKeys.activate(e, trayRow._activate)
                                        Keys.onReturnPressed: (e) => UKeys.activate(e, trayRow._activate)
                                        Keys.onEnterPressed: (e) => UKeys.activate(e, trayRow._activate)
                                        Accessible.role: Accessible.CheckBox
                                        Accessible.name: trayRow.modelData.label
                                        Accessible.focusable: activeFocusOnTab
                                        Accessible.checkable: !trayRow.locked
                                        Accessible.checked: trayRow.shown
                                        Accessible.onPressAction: trayRow._activate()
                                        UFocusRing { inset: 1 }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        }

        // ===== Hotkeys (7) =====
        Loader {
            anchors.fill: parent
            readonly property int tabIndex: 8
            visible: page.tab === 8 || page.searchPanesWanted
            opacity: (page.tab === 8 && !page.searchActive) ? 1 : 0
            enabled: page.tab === 8 && !page.searchActive
            property bool touched: false
            active: touched || visible
            // Search-driven builds incubate asynchronously so even the
            // debounced pane build never stalls typing; a direct tab visit
            // stays synchronous (instant pane on click).
            asynchronous: page.searchActive && !touched
            // Search-driven loads stay transient: latch only a REAL visit, or one
            // search would pin every pane (~thousands of items) for the app lifetime.
            // Latching goes through latchTimer, never straight from here - see
            // the timer's comment for why an inline `touched = true` is a
            // binding loop.
            onLoaded: {
                if (!page.searchActive)
                    latchTimer.restart()
                else
                    Qt.callLater(page.rebuildSearch)
            }
            sourceComponent: ScrollPane {

            SettingsGroup {
                // Also shown on a desktop with no hotkey backend but a writable
                // shortcut store (COSMIC/GNOME/Cinnamon/Xfce): record the keys
                // here, then "Add shortcuts to <desktop>" binds them as commands.
                visible: App.hotkeysAvailable || App.desktopShortcutsAuto
                width: page.cardWidth
                Column {
                    width: parent.width
                    spacing: Theme.spacingS
                    SectionTitle { text: qsTr("Global hotkeys") }
                    Text {
                        width: parent.width
                        wrapMode: Text.WordWrap
                        text: !App.hotkeysAvailable
                              ? qsTr("Record the key you want for each action, then use “Add shortcuts to %1” below - Unisic binds each one as a command in %1's keyboard settings.").arg(App.desktopShortcutName)
                              : App.hotkeyBackend === "portal"
                              ? qsTr("Registered through the system GlobalShortcuts portal. Your desktop may show a one-time confirmation dialog; the binding it decides on is final (on Hyprland bind the ids in hyprland.conf).")
                              : App.hotkeyBackend === "x11"
                              ? qsTr("Registered directly with the X server (XGrabKey) for this X11 session. Each action can hold several bindings: record one, then use the small chip to add alternatives (up to 4). Remove a binding with its ×.")
                              : App.hotkeyBackend === "win32"
                              ? qsTr("Registered directly with Windows (RegisterHotKey). Each action can hold several bindings: record one, then use the small chip to add alternatives (up to 4). Remove a binding with its ×.")
                              : qsTr("Registered through KDE global shortcuts (KGlobalAccel). Each action can hold several bindings: record one, then use the small chip to add alternatives (up to 4). Remove a binding with its ×.")
                        color: Theme.textTertiary
                        font.pixelSize: Theme.fontS
                    }
                    // The emergency stop is fixed, so it has no row to mark: its
                    // conflict (often Unisic's other build holding it) is this
                    // line instead of a toast on every launch.
                    Text {
                        readonly property var stop: App.hotkeyConflicts["stop-recording"]
                        visible: stop !== undefined
                        width: parent.width
                        wrapMode: Text.WordWrap
                        color: Theme.danger
                        font.pixelSize: Theme.fontS
                        Accessible.role: Accessible.StaticText
                        Accessible.name: text
                        // Hidden it has no text, and Qt still lists it as a
                        // focusable unnamed label.
                        Accessible.ignored: !visible
                        text: !stop ? ""
                              : stop.kind === "release"
                              ? qsTr("The emergency stop %1 is held by the release build of Unisic and cannot be changed here. Only one Unisic build can hold it at a time.").arg(stop.keys)
                              : stop.kind === "dev"
                              ? qsTr("The emergency stop %1 is held by the dev build of Unisic and cannot be changed here. Only one Unisic build can hold it at a time.").arg(stop.keys)
                              : stop.kind === "app"
                              ? qsTr("The emergency stop %1 is taken by %2 and cannot be changed here. Free it on the Shortcuts page of System Settings.").arg(stop.keys).arg(stop.owner)
                              : qsTr("The emergency stop %1 is taken by another application and cannot be changed here. Free it in that application.").arg(stop.keys)
                    }
                    UButton {
                        anchors.right: parent.right
                        text: App.hotkeysAvailable ? qsTr("Apply hotkeys")
                                                   : qsTr("Add shortcuts to %1").arg(App.desktopShortcutName)
                        compact: true
                        onClicked: {
                            if (App.hotkeysAvailable) { App.applyHotkeys(); App.showToast(qsTr("Hotkeys re-registered")) }
                            else App.installDesktopShortcuts()
                        }
                    }
                    Text {
                        width: parent.width
                        wrapMode: Text.WordWrap
                        text: !App.hotkeysAvailable
                              ? qsTr("Changing a key here updates the stored shortcut; press “Add shortcuts to %1” to write it into the desktop.").arg(App.desktopShortcutName)
                              : App.hotkeyBackend === "portal"
                              ? qsTr("Keys recorded here are suggestions passed to the portal; the system dialog confirms or adjusts them.")
                              : App.hotkeyBackend === "x11"
                              ? qsTr("Shortcuts apply immediately on this X11 session (grabbed straight from the X server).")
                              : App.hotkeyBackend === "win32"
                              ? qsTr("Shortcuts apply immediately. A key another app already registered is reported as taken.")
                              : qsTr("Shortcuts apply immediately and stay in sync with KDE System Settings; an edit made there shows up here too.")
                        color: Theme.textTertiary
                        font.pixelSize: Theme.fontS
                    }
                }
            }
            SettingsGroup {
                visible: App.hotkeysAvailable || App.desktopShortcutsAuto
                width: page.cardWidth
                Column {
                    width: parent.width
                    spacing: Theme.spacingS
                    // One card per kind of work, every action in view: the old
                    // "advanced" fold hid half of them, Instant replay included.
                    SectionTitle { text: qsTr("Screenshots") }
                    HotkeyRow {
                        label: qsTr("Full screen")
                        icon: "line-monitor"
                        help: qsTr("Hotkey: capture all monitors at once.")
                        helpDetail: qsTr("Grabs the entire workspace silently (KWin path) or via the portal elsewhere, then runs the normal after-capture pipeline. The “Full screen captures” preference in Capture can narrow it to the screen under the cursor.")
                        actionId: "capture-fullscreen"
                        shortcuts: App.settings.hotkeyFullScreen
                        onChanged: (t) => { App.settings.hotkeyFullScreen = t; App.applyHotkey("capture-fullscreen") }
                    }
                    HotkeyRow {
                        label: qsTr("Region")
                        icon: "line-rect"
                        help: qsTr("Hotkey: capture a selected region.")
                        helpDetail: qsTr("Opens the selection overlay with annotation tools, so you can draw on the frozen screen before the capture is finalized.")
                        actionId: "capture-region"
                        shortcuts: App.settings.hotkeyRegion
                        onChanged: (t) => { App.settings.hotkeyRegion = t; App.applyHotkey("capture-region") }
                    }
                    HotkeyRow {
                        label: qsTr("Scrolling region")
                        icon: "line-scroll"
                        help: qsTr("Hotkey: capture a scrolling region (long screenshot).")
                        helpDetail: qsTr("Select a region, then scroll content in the window beneath it. Unisic continuously stitches the frames together.")
                        actionId: "capture-scroll"
                        shortcuts: App.settings.hotkeyScroll
                        onChanged: (t) => { App.settings.hotkeyScroll = t; App.applyHotkey("capture-scroll") }
                    }
                    HotkeyRow {
                        label: qsTr("Window")
                        icon: "line-window"
                        help: qsTr("Hotkey: capture a single window.")
                        helpDetail: qsTr("Uses the desktop's window picker where available, so you get exactly one window without manual cropping.")
                        actionId: "capture-window"
                        shortcuts: App.settings.hotkeyWindow
                        onChanged: (t) => { App.settings.hotkeyWindow = t; App.applyHotkey("capture-window") }
                    }
                    HotkeyRow {
                        label: qsTr("OCR region (copy text)")
                        icon: "line-text-scan"
                        help: qsTr("Hotkey: select a region, its text lands in the clipboard.")
                        helpDetail: qsTr("Opens the region selector and runs OCR on the crop. Nothing is saved and no notification is shown; the recognized text is simply copied. QR and bar codes are read too: a code in the region copies its content instead.")
                        actionId: "ocr-region"
                        shortcuts: App.settings.hotkeyOcr
                        onChanged: (t) => { App.settings.hotkeyOcr = t; App.applyHotkey("ocr-region") }
                    }
                    HotkeyRow {
                        label: qsTr("Copy last capture")
                        icon: "line-copy"
                        help: qsTr("Hotkey: puts the most recent screenshot back on the clipboard.")
                        helpDetail: qsTr("Copies the last screenshot taken in this session, whenever you press it. A dedicated shortcut never collides with the normal Ctrl+C - this replaces the old 2-second Ctrl+C grab, which could steal an ordinary copy right after a capture.")
                        actionId: "copy-last"
                        shortcuts: App.settings.hotkeyCopyLast
                        onChanged: (t) => { App.settings.hotkeyCopyLast = t; App.applyHotkey("copy-last") }
                    }
                    HotkeyRow {
                        label: qsTr("Measure")
                        icon: "line-ruler"
                        help: qsTr("Hotkey: select a region and measure distances and angles in it.")
                        actionId: "measure"
                        shortcuts: App.settings.hotkeyMeasure
                        onChanged: (t) => { App.settings.hotkeyMeasure = t; App.applyHotkey("measure") }
                    }
                }
            }
            SettingsGroup {
                visible: App.hotkeysAvailable || App.desktopShortcutsAuto
                width: page.cardWidth
                Column {
                    width: parent.width
                    spacing: Theme.spacingS
                    SectionTitle { text: qsTr("Recording") }
                    HotkeyRow {
                        label: qsTr("Video start/stop")
                        icon: "line-record"
                        help: qsTr("Hotkey: toggle video recording.")
                        helpDetail: App.hotkeyBackend === "win32"
                                    ? qsTr("First press opens the recording setup for a region; pressing again while recording stops and finalizes the file. Ctrl+Alt+Esc is the always-on emergency stop (Windows keeps Ctrl+Esc for the Start menu).")
                                    : qsTr("First press opens the recording setup for a region; pressing again while recording stops and finalizes the file. Ctrl+Esc is the always-on emergency stop.")
                        actionId: "record-video"
                        shortcuts: App.settings.hotkeyRecord
                        onChanged: (t) => { App.settings.hotkeyRecord = t; App.applyHotkey("record-video") }
                    }
                    HotkeyRow {
                        label: qsTr("GIF start/stop")
                        icon: "line-film"
                        help: qsTr("Hotkey: toggle GIF recording.")
                        helpDetail: qsTr("Same flow as video recording, but the result is converted into an optimized GIF (two-pass palette) when you stop.")
                        actionId: "record-gif"
                        shortcuts: App.settings.hotkeyGif
                        onChanged: (t) => { App.settings.hotkeyGif = t; App.applyHotkey("record-gif") }
                    }
                    HotkeyRow {
                        label: qsTr("Video of the full screen")
                        icon: "line-monitor"
                        help: qsTr("Hotkey: start or stop a video of the whole screen.")
                        actionId: "record-screen"
                        shortcuts: App.settings.hotkeyRecordScreen
                        onChanged: (t) => { App.settings.hotkeyRecordScreen = t; App.applyHotkey("record-screen") }
                    }
                    HotkeyRow {
                        label: qsTr("GIF of the full screen")
                        icon: "line-monitor"
                        help: qsTr("Hotkey: start or stop a GIF of the whole screen.")
                        actionId: "gif-screen"
                        shortcuts: App.settings.hotkeyGifScreen
                        onChanged: (t) => { App.settings.hotkeyGifScreen = t; App.applyHotkey("gif-screen") }
                    }
                    HotkeyRow {
                        label: qsTr("Video of a window")
                        icon: "line-window"
                        help: qsTr("Hotkey: start or stop a video of one window: the one you pick, or on Windows the area of the window in front.")
                        available: App.capRecordWindowSource
                        hint: qsTr("Recording one window needs the desktop's window picker, which this session does not have.")
                        actionId: "record-window"
                        shortcuts: App.settings.hotkeyRecordWindow
                        onChanged: (t) => { App.settings.hotkeyRecordWindow = t; App.applyHotkey("record-window") }
                    }
                    HotkeyRow {
                        label: qsTr("Pause or resume recording")
                        icon: "line-pause"
                        help: qsTr("Hotkey: pause the running recording, or resume it.")
                        actionId: "pause-recording"
                        shortcuts: App.settings.hotkeyPauseRecording
                        onChanged: (t) => { App.settings.hotkeyPauseRecording = t; App.applyHotkey("pause-recording") }
                    }
                }
            }
            SettingsGroup {
                visible: App.hotkeysAvailable || App.desktopShortcutsAuto
                width: page.cardWidth
                Column {
                    width: parent.width
                    spacing: Theme.spacingS
                    SectionTitle { text: qsTr("Clips") }
                    HotkeyRow {
                        label: qsTr("Save clip")
                        icon: "line-save"
                        help: qsTr("Hotkey: save the last moments as a clip. Starts instant replay when it is off.")
                        helpDetail: qsTr("The first press opens the screen-sharing portal and starts the bounded encoded ring. While it is active, each press saves the latest configured duration without stopping capture.")
                        actionId: "instant-replay"
                        shortcuts: App.settings.hotkeyInstantReplay
                        onChanged: (t) => { App.settings.hotkeyInstantReplay = t; App.applyHotkey("instant-replay") }
                    }
                    HotkeyRow {
                        label: qsTr("Instant replay on/off")
                        icon: "line-power"
                        help: qsTr("Hotkey: start instant replay, or stop it.")
                        actionId: "replay-toggle"
                        shortcuts: App.settings.hotkeyReplayToggle
                        onChanged: (t) => { App.settings.hotkeyReplayToggle = t; App.applyHotkey("replay-toggle") }
                    }
                    HotkeyRow {
                        label: qsTr("Open in the clip editor")
                        icon: "line-cut"
                        help: qsTr("Hotkey: pick a recording and cut it in the clip editor.")
                        actionId: "trim-video"
                        shortcuts: App.settings.hotkeyTrimVideo
                        onChanged: (t) => { App.settings.hotkeyTrimVideo = t; App.applyHotkey("trim-video") }
                    }
                }
            }
            SettingsGroup {
                visible: App.hotkeysAvailable || App.desktopShortcutsAuto
                width: page.cardWidth
                Column {
                    width: parent.width
                    spacing: Theme.spacingS
                    SectionTitle { text: qsTr("Files and sharing") }
                    HotkeyRow {
                        label: qsTr("Edit an image")
                        icon: "line-pencil"
                        help: qsTr("Hotkey: pick an image file and open it in the editor.")
                        actionId: "edit-image"
                        shortcuts: App.settings.hotkeyEditImage
                        onChanged: (t) => { App.settings.hotkeyEditImage = t; App.applyHotkey("edit-image") }
                    }
                    HotkeyRow {
                        label: qsTr("Upload a file")
                        icon: "line-upload"
                        help: qsTr("Hotkey: pick any file and upload it.")
                        actionId: "upload-file"
                        shortcuts: App.settings.hotkeyUploadFile
                        onChanged: (t) => { App.settings.hotkeyUploadFile = t; App.applyHotkey("upload-file") }
                    }
                    HotkeyRow {
                        label: qsTr("Upload clipboard")
                        icon: "line-clipboard"
                        help: qsTr("Hotkey: upload the copied file, image or text.")
                        actionId: "upload-clipboard"
                        shortcuts: App.settings.hotkeyUploadClipboard
                        onChanged: (t) => { App.settings.hotkeyUploadClipboard = t; App.applyHotkey("upload-clipboard") }
                    }
                    HotkeyRow {
                        label: qsTr("QR code of copied text")
                        icon: "line-qr"
                        help: qsTr("Hotkey: show the copied text as a QR code.")
                        actionId: "qr-clipboard"
                        shortcuts: App.settings.hotkeyQrClipboard
                        onChanged: (t) => { App.settings.hotkeyQrClipboard = t; App.applyHotkey("qr-clipboard") }
                    }
                }
            }

            SettingsGroup {
                id: taskPresetCard
                visible: App.hotkeysAvailable
                width: page.cardWidth
                property var taskIds: ["default", "copy", "edit", "save", "upload",
                                       "copy-save", "copy-edit", "copy-upload", "save-upload",
                                       "copy-save-upload", "all"]
                property var taskLabels: [qsTr("Use global actions"), qsTr("Copy only"), qsTr("Edit only"), qsTr("Save only"), qsTr("Upload only"),
                                          qsTr("Copy + save"), qsTr("Copy + edit"), qsTr("Copy + upload"), qsTr("Save + upload"),
                                          qsTr("Copy + save + upload"), qsTr("All actions")]
                function usesUpload(id) { return id === "default" || id.indexOf("upload") >= 0 || id === "all" }
                Column {
                    width: parent.width
                    spacing: Theme.spacingS
                    SectionTitle { text: qsTr("Per-hotkey task presets") }
                    Text {
                        width: parent.width
                        wrapMode: Text.WordWrap
                        text: qsTr("Each screenshot hotkey can run its own action profile without changing the global After capture switches.")
                        color: Theme.textTertiary
                        font.pixelSize: Theme.fontS
                    }
                    SettingRow {
                        label: qsTr("Full screen hotkey")
                        icon: "line-monitor"
                        Row {
                            spacing: Theme.spacingS
                            UComboBox {
                                width: 150; model: taskPresetCard.taskLabels
                                currentIndex: Math.max(0, taskPresetCard.taskIds.indexOf(App.settings.fullScreenTask))
                                onActivated: (i) => App.settings.fullScreenTask = taskPresetCard.taskIds[i]
                            }
                            UComboBox {
                                // Two combo boxes share this row, so the row
                                // caption is only their common description and
                                // each has to say what IT picks. The actions
                                // combo speaks through its value ("Copy +
                                // save"); a bare server name does not, so this
                                // one is named at the call site - the one way
                                // out of the shared-slot rule.
                                accessibleName: qsTr("Upload destination")
                                width: 150; model: page.taskDestinationLabels
                                enabled: taskPresetCard.usesUpload(App.settings.fullScreenTask)
                                currentIndex: Math.max(0, page.taskDestinationIds.indexOf(App.settings.fullScreenTaskDestination))
                                onActivated: (i) => App.settings.fullScreenTaskDestination = page.taskDestinationIds[i]
                            }
                        }
                    }
                    SettingRow {
                        label: qsTr("Region hotkey")
                        icon: "line-rect"
                        Row {
                            spacing: Theme.spacingS
                            UComboBox {
                                width: 150; model: taskPresetCard.taskLabels
                                currentIndex: Math.max(0, taskPresetCard.taskIds.indexOf(App.settings.regionTask))
                                onActivated: (i) => App.settings.regionTask = taskPresetCard.taskIds[i]
                            }
                            UComboBox {
                                accessibleName: qsTr("Upload destination")
                                width: 150; model: page.taskDestinationLabels
                                enabled: taskPresetCard.usesUpload(App.settings.regionTask)
                                currentIndex: Math.max(0, page.taskDestinationIds.indexOf(App.settings.regionTaskDestination))
                                onActivated: (i) => App.settings.regionTaskDestination = page.taskDestinationIds[i]
                            }
                        }
                    }
                    SettingRow {
                        label: qsTr("Window hotkey")
                        icon: "line-window"
                        Row {
                            spacing: Theme.spacingS
                            UComboBox {
                                width: 150; model: taskPresetCard.taskLabels
                                currentIndex: Math.max(0, taskPresetCard.taskIds.indexOf(App.settings.windowTask))
                                onActivated: (i) => App.settings.windowTask = taskPresetCard.taskIds[i]
                            }
                            UComboBox {
                                accessibleName: qsTr("Upload destination")
                                width: 150; model: page.taskDestinationLabels
                                enabled: taskPresetCard.usesUpload(App.settings.windowTask)
                                currentIndex: Math.max(0, page.taskDestinationIds.indexOf(App.settings.windowTaskDestination))
                                onActivated: (i) => App.settings.windowTaskDestination = page.taskDestinationIds[i]
                            }
                        }
                    }
                }
            }

            // The "no hotkey backend" install / copy-paste card sits LAST on this
            // pane on purpose: the key recorders come first, and this heavier card
            // (with its one-click writer) is far less in-your-face down here than
            // it was leading the pane.
            SettingsGroup {
                id: unavCard
                visible: !App.hotkeysAvailable
                width: page.cardWidth
                property bool manualOpen: false
                Column {
                    width: parent.width
                    spacing: Theme.spacingS
                    SectionTitle { text: qsTr("Global hotkeys unavailable on this desktop") }
                    UCard {
                        width: parent.width
                        Column {
                            width: parent.width
                            spacing: Theme.spacingM
                            Text {
                                width: parent.width
                                wrapMode: Text.WordWrap
                                text: qsTr("This desktop offers neither KGlobalAccel nor a working GlobalShortcuts portal, so Unisic cannot register global shortcuts itself. Instead each capture action can be bound to a command in your desktop's own shortcut settings; a running Unisic instance then picks it up.")
                                color: Theme.textSecondary
                                font.pixelSize: Theme.fontS + 1
                            }
                            // Auto path: COSMIC/GNOME/Cinnamon/Xfce — one click
                            // writes the desktop's config with the keys above.
                            Column {
                                visible: App.desktopShortcutsAuto
                                width: parent.width
                                spacing: Theme.spacingS
                                Text {
                                    width: parent.width
                                    wrapMode: Text.WordWrap
                                    text: qsTr("Unisic can add these to %1 for you, using the keys above - they stay editable in %1's own keyboard settings.").arg(App.desktopShortcutName)
                                    color: Theme.textTertiary
                                    font.pixelSize: Theme.fontS
                                }
                                Row {
                                    spacing: Theme.spacingS
                                    UButton {
                                        text: qsTr("Add shortcuts to %1").arg(App.desktopShortcutName)
                                        onClicked: App.installDesktopShortcuts()
                                    }
                                    UButton {
                                        text: qsTr("Remove")
                                        variant: "ghost"
                                        compact: true
                                        onClicked: App.removeDesktopShortcuts()
                                    }
                                }
                            }
                            Rectangle {
                                visible: App.desktopShortcutsAuto
                                width: parent.width; height: 1
                                color: Theme.divider
                            }
                            // Copy-paste: tucked behind a toggle where auto exists,
                            // shown directly on niri/sway/etc. (the only path there).
                            UButton {
                                visible: App.desktopShortcutsAuto
                                variant: "ghost"
                                compact: true
                                text: unavCard.manualOpen ? qsTr("Hide commands") : qsTr("Show commands")
                                onClicked: unavCard.manualOpen = !unavCard.manualOpen
                            }
                            Text {
                                visible: !App.desktopShortcutsAuto || unavCard.manualOpen
                                width: parent.width
                                wrapMode: Text.WordWrap
                                textFormat: Text.MarkdownText
                                text: (App.desktopShortcutsAuto ? "" : qsTr("Bind these commands in your desktop:") + "\n\n")
                                      + App.desktopShortcutManualText()
                                color: Theme.textSecondary
                                font.pixelSize: Theme.fontS
                            }
                        }
                    }
                }
            }
        }
        }

        // ===== Developer (dev build only, tab 8) =====
        Loader {
            anchors.fill: parent
            readonly property int tabIndex: 9
            // Gated on App.devBuild: in a release build the pane must never
            // instantiate, or the search would list its rows and jumping to
            // one would expose the smoke-test buttons on a hidden tab.
            // Visible-but-inert while searching: per-row `visible:` gates keep
            // their real values so collectRows can skip hidden rows.
            visible: App.devBuild && (page.tab === 9 || page.searchPanesWanted)
            opacity: (page.tab === 9 && !page.searchActive) ? 1 : 0
            enabled: page.tab === 9 && !page.searchActive
            property bool touched: false
            // Search needs every pane instantiated so it can walk the rows.
            active: App.devBuild && (touched || visible)
            // Search-driven builds incubate asynchronously so even the
            // debounced pane build never stalls typing; a direct tab visit
            // stays synchronous (instant pane on click).
            asynchronous: page.searchActive && !touched
            // Search-driven loads stay transient: latch only a REAL visit, or one
            // search would pin every pane (~thousands of items) for the app lifetime.
            // Latching goes through latchTimer, never straight from here - see
            // the timer's comment for why an inline `touched = true` is a
            // binding loop.
            onLoaded: {
                if (!page.searchActive)
                    latchTimer.restart()
                else
                    Qt.callLater(page.rebuildSearch)
            }
            sourceComponent: ScrollPane {
            SettingsGroup {
                width: page.cardWidth
                Column {
                    width: parent.width
                    spacing: Theme.spacingS
                    SectionTitle { text: qsTr("Developer") }
                    Text {
                        width: parent.width
                        wrapMode: Text.WordWrap
                        text: qsTr("Dev build. Compositor capabilities detected on this system. F8 (or the button) runs the full smoke test.")
                        color: Theme.textTertiary
                        font.pixelSize: Theme.fontS
                    }
                    SettingRow {
                        label: qsTr("Native notifications")
                        help: qsTr("Whether a desktop notification server is available.")
                        helpDetail: qsTr("Detected from org.freedesktop.Notifications on the session bus. Without it (e.g. bare Sway) capture cards need the layer-shell path instead.")
                        Text { text: App.capNativeNotification ? "✓" : "-"
                               color: App.capNativeNotification ? Theme.accent : Theme.textTertiary; font.pixelSize: Theme.fontL }
                    }
                    SettingRow {
                        label: qsTr("Custom card (layer-shell)")
                        help: qsTr("Whether the compositor supports wlr-layer-shell surfaces.")
                        helpDetail: qsTr("Layer-shell powers the always-on-top capture card, the selection overlay above fullscreen apps and the pinned preview. KWin, wlroots and COSMIC have it; GNOME does not.")
                        Text { text: App.capCustomNotification ? "✓" : "-"
                               color: App.capCustomNotification ? Theme.accent : Theme.textTertiary; font.pixelSize: Theme.fontL }
                    }
                    SettingRow {
                        label: qsTr("Recording border")
                        help: qsTr("Whether a border can be drawn around the recorded region.")
                        helpDetail: qsTr("Drawn as a click-through overlay surface just outside the recorded area, so the frame never appears inside the recording itself. Hosted on layer-shell (KWin, wlroots, COSMIC), a KWin fullscreen fallback, or an XWayland helper on GNOME.")
                        Text { text: App.capRecordBorder ? "✓" : "-"
                               color: App.capRecordBorder ? Theme.accent : Theme.textTertiary; font.pixelSize: Theme.fontL }
                    }
                    SettingRow {
                        label: qsTr("KWin native recording")
                        help: qsTr("Whether recordings can start without the portal share dialog.")
                        helpDetail: qsTr("KWin's zkde_screencast protocol (the Spectacle path): the app names the screen, region or window itself, so no system dialog and no restore tokens are involved. Needs the X-KDE-Wayland-Interfaces grant in the installed desktop file; elsewhere recording falls back to the portal.")
                        Text { text: App.capKWinRecord ? "✓" : "-"
                               color: App.capKWinRecord ? Theme.accent : Theme.textTertiary; font.pixelSize: Theme.fontL }
                    }
                    SettingRow {
                        label: qsTr("ScreenCast portal")
                        help: qsTr("Whether this desktop has a ScreenCast portal backend.")
                        helpDetail: qsTr("Probed at startup by reading the version property of org.freedesktop.portal.ScreenCast. The backend is what asks for permission and opens the PipeWire stream; a running pipewire daemon does not imply one. KDE, GNOME, wlroots and COSMIC have it - the -xapp backend (Cinnamon, MATE, XFCE) and -lxqt do not.")
                        Text { text: App.capScreenCastPortal ? "✓" : "-"
                               color: App.capScreenCastPortal ? Theme.accent : Theme.textTertiary; font.pixelSize: Theme.fontL }
                    }
                    SettingRow {
                        label: qsTr("Direct screen capture")
                        help: qsTr("Whether recording can grab frames straight from the screen, without the ScreenCast portal.")
                        helpDetail: qsTr("On an X11 session (xcb platform) the frames come from XShm, on Windows from DXGI Desktop Duplication, so recording works without any ScreenCast portal backend - which is also how Cinnamon, MATE and XFCE on Xorg record. Recording a single window still needs the portal's window picker, so it stays unavailable on X11; on Windows it records the area of the window in front.")
                        Text { text: App.capX11Capture ? "✓" : "-"
                               color: App.capX11Capture ? Theme.accent : Theme.textTertiary; font.pixelSize: Theme.fontL }
                    }
                    SettingRow {
                        label: qsTr("Video preview")
                        help: qsTr("Whether the trim editor can show a live video preview.")
                        helpDetail: qsTr("Needs the QtMultimedia QML module (qt6-qtmultimedia). Without it the trim editor falls back to a slider-only range picker.")
                        Text { text: App.capVideoPlayback ? "✓" : "-"
                               color: App.capVideoPlayback ? Theme.accent : Theme.textTertiary; font.pixelSize: Theme.fontL }
                    }
                    Row {
                        width: parent.width
                        spacing: Theme.spacingS
                        UButton {
                            compact: true; variant: "tonal"
                            text: App.smokeTestRunning ? qsTr("Running…") : qsTr("Run full smoke test (F8)")
                            enabled: !App.smokeTestRunning
                            onClicked: App.runSmokeTest()
                        }
                        UButton {
                            compact: true; variant: "tonal"
                            text: qsTr("Copy log")
                            visible: App.smokeTestLog !== ""
                            onClicked: { App.copyText(App.smokeTestLog); App.showToast(qsTr("Smoke test log copied")) }
                        }
                    }
                    Rectangle {
                        visible: App.smokeTestLog !== ""
                        width: parent.width
                        height: 200
                        radius: Theme.radiusM
                        color: Theme.background
                        border.width: 1
                        border.color: Theme.divider
                        clip: true
                        Flickable {
                            id: devLogFlick
                            anchors.fill: parent
                            anchors.margins: 8
                            contentWidth: width
                            contentHeight: logText.height
                            boundsBehavior: Flickable.StopAtBounds
                            Text {
                                id: logText
                                width: parent.width
                                text: App.smokeTestLog
                                color: Theme.textSecondary
                                font.family: "monospace"
                                font.pixelSize: Theme.fontS
                                wrapMode: Text.WrapAnywhere
                            }
                            // A scroll island once the log overflows: the wheel
                            // over it moves only the log, never the page behind.
                            WheelBoost { flickable: devLogFlick }
                        }
                    }
                }
            }

            SettingsGroup {
                width: page.cardWidth
                Column {
                    width: parent.width
                    spacing: Theme.spacingS
                    SectionTitle { text: qsTr("Run a single action") }
                    Text {
                        width: parent.width
                        wrapMode: Text.WordWrap
                        text: qsTr("Trigger each path on its own to verify it by hand. Every new feature must add its trigger here and to the smoke test.")
                        color: Theme.textTertiary
                        font.pixelSize: Theme.fontS
                    }
                    Flow {
                        width: parent.width
                        spacing: Theme.spacingS
                        UButton { compact: true; variant: "tonal"; text: qsTr("Welcome screen"); onClicked: App.devTestWelcome() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Capture fullscreen"); onClicked: App.captureFullScreen() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Capture region"); onClicked: App.captureRegion() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Capture window"); onClicked: App.captureWindow() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Capture screen at cursor"); onClicked: App.captureScreenUnderCursor() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Capture first monitor by name"); onClicked: App.captureScreenNamed(Qt.application.screens[0].name) }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Re-capture last region"); onClicked: App.recaptureLastRegion() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Rec GIF (screen)"); onClicked: App.startGifFullScreen() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Rec GIF (region)"); onClicked: App.startGifRegion() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Rec MP4 (screen)"); onClicked: App.startVideoScreen() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Rec MP4 (region)"); onClicked: App.startVideoRegion() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Rec MP4 (window)"); onClicked: App.startVideoWindow() }
                        UButton { compact: true; variant: "danger"; text: qsTr("Stop recording"); onClicked: App.stopRecording() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Record border (4 s)"); onClicked: App.devTestRecordBorder() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("KWin native record probe"); onClicked: App.devTestKWinRecord() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("X11 record grab"); onClicked: App.devTestX11Record() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Native hotkeys probe"); onClicked: App.devTestX11Hotkeys() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Test notification"); onClicked: App.devTestNotification() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Card preview (3 s)"); onClicked: App.devTestCardPreview() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Notification action order"); onClicked: App.devTestNotificationOrder() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Open editor"); onClicked: App.devTestEditor() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Editor zoom"); onClicked: App.devTestEditorZoom() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Editor layouts"); onClicked: App.devTestEditorLayouts() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Editor full screen"); onClicked: App.devTestEditorFullScreen() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Editor chrome"); onClicked: App.devTestEditorChrome() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Shape groups"); onClicked: App.devTestShapeGroups() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Shape menu"); onClicked: App.devTestShapeMenu() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Sticker library"); onClicked: App.devTestStickerLibrary() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Auto-redact review"); onClicked: App.devTestRedactReview() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Leave filename field"); onClicked: App.devTestLeaveField() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Capture page layout"); onClicked: App.devTestCapturePage() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Header search"); onClicked: App.devTestHeaderSearch() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Tool shortcuts (editor)"); onClicked: App.devTestEditor() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Tool shortcuts (overlay)"); onClicked: App.captureRegion() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Edit from history"); onClicked: App.devTestEditFromHistory() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Open a file…"); onClicked: App.openFileForEditing() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Drop import routing"); onClicked: App.devTestImportDrop() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Paste import (Ctrl+V)"); onClicked: App.devTestClipboardImport() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Verify hotkey binds"); onClicked: App.devTestHotkeyBinds() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Alternate hotkeys"); onClicked: App.devTestAltHotkeys() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Desktop shortcuts (bind commands)"); onClicked: App.devTestDesktopShortcuts() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Upload test image"); onClicked: App.devTestUpload() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Server test upload"); onClicked: App.devTestDestinationTest() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("S3 signing"); onClicked: App.devTestS3Signing() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Settings round-trip"); onClicked: App.devTestSettingsRoundTrip() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Install channel"); onClicked: App.devTestInstallChannel() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Record page mode"); onClicked: App.devTestRecordPageMode() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Tray menu entries"); onClicked: App.devTestTrayMenu() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Copy last capture"); onClicked: App.devTestCopyLast() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Copy recording file"); onClicked: App.devTestCopyFile() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Klipper clipboard history"); onClicked: App.devTestClipboardHistory() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Show capture in folder"); onClicked: App.devTestShowInFolder() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Open preview window"); onClicked: App.devTestPreview() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Pin preview from history"); onClicked: App.devTestPreviewFromHistory() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Move preview to the next screen"); onClicked: App.devTestPreviewScreenHop() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Add history entry"); onClicked: App.devTestHistory() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Add starred history entry"); onClicked: App.devTestFavoriteHistory() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("History drag payload"); onClicked: App.devTestHistoryDrag() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("History search + filters"); onClicked: App.devTestHistoryFilter() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Screenshot statistics"); onClicked: App.devTestCaptureStats() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Export ZIP"); onClicked: App.devTestZipExport() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Imgur Client-ID guard"); onClicked: App.devTestImgurSetup() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("vgy.me support"); onClicked: App.devTestVgyMe() }
                        // GitHub Pages (parked, docs/dev/architecture.md):
                        // UButton { compact: true; variant: "tonal"; text: qsTr("GitHub Pages support"); onClicked: App.devTestGitHubPages() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Failure Chain"); onClicked: App.devTestUploadChain() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("curl destination"); onClicked: App.devTestCurlDestination() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Template variables"); onClicked: App.devTestTemplateVars() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Still GIF"); onClicked: App.devTestStaticGif() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Image conversion"); onClicked: App.devTestImageConvert() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Notification drag payload"); onClicked: App.devTestNotificationDrag() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Editor drag payload"); onClicked: App.devTestEditorDrag() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("OCR region"); onClicked: App.captureRegionOcr() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Capture sound"); onClicked: App.devTestCaptureSound() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Recording sound"); onClicked: App.devTestRecordingSound() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Record start sound"); onClicked: App.devTestRecordStartSound() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Trash sound"); onClicked: App.devTestTrashSound() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Text render"); onClicked: App.devTestTextRender() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Keystroke badge"); onClicked: App.devTestKeystrokeBadge() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Custom theme"); onClicked: App.devTestCustomTheme() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Paste clipboard"); onClicked: App.devTestClipboardPaste() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Capture delay"); onClicked: App.devTestCaptureDelay() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Copy as"); onClicked: App.devTestCopyAs() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Watermark"); onClicked: App.devTestWatermark() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Watermark preview"); onClicked: App.devTestWatermarkPreview() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Callout"); onClicked: App.devTestCallout() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Shift snap"); onClicked: App.devTestShiftSnap() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Pen line click"); onClicked: App.devTestPenLine() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("QR preview"); onClicked: App.devTestQrPreview() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("QR of text"); onClicked: App.devTestQrText() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Share sources"); onClicked: App.devTestShareSources() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Link shortener"); onClicked: App.devTestShortenLink() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Print"); onClicked: App.devTestPrint() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Trash after upload"); onClicked: App.devTestTrashAfterUpload() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Background removal"); onClicked: App.devTestBackgroundRemoval() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Watched folder"); onClicked: App.devTestWatchFolder() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Copy diagnostics"); onClicked: App.devTestDiagnostics() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Diagnostic log"); onClicked: App.devTestDiagLog() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Log viewer"); onClicked: logViewer.open() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Crash report"); onClicked: App.devTestCrashReport() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Dependency report"); onClicked: App.devTestSystemCheck() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("System check dialog"); onClicked: settingsSystemCheck.open() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Do not disturb"); enabled: App.capDoNotDisturb; onClicked: App.devTestDoNotDisturb() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Hide while capturing"); onClicked: App.devTestHideOnCapture() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("External action"); onClicked: App.devTestExternalAction() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("External action timeout"); onClicked: App.devTestExternalActionTimeout() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Task preset"); onClicked: App.devTestTaskPreset() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("CLI output"); onClicked: App.devTestCliOutput() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Scrolling stitch"); onClicked: App.devTestScrollStitch() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Scrolling hand-off"); onClicked: App.devTestScrollHandoff() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Measure"); onClicked: App.devTestMeasureTools() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Hardware encoder"); onClicked: App.devTestHardwareEncoder() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Freeze recorder (watchdog)"); onClicked: App.devTestFreezeRecorder() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Per-app audio"); onClicked: App.devTestPerAppAudio() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Instant replay"); enabled: App.recordingAvailable; onClicked: App.devTestInstantReplay() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Trim recording"); onClicked: App.devTestTrimRecording() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Trim cut (exact + lossless)"); onClicked: App.devTestTrimCut() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Recording pause excise"); onClicked: App.devTestPauseExcise() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Video quality scale"); onClicked: App.devTestVideoQuality() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Separate audio tracks"); onClicked: App.devTestAudioTracks() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Audio input devices"); onClicked: App.devTestAudioInputs() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Live audio capture"); onClicked: App.devTestAudioCapture() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Trim audio edit"); onClicked: App.devTestTrimAudio() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Screenshot cursor"); onClicked: App.devTestCursorCapability() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Shape edit"); onClicked: App.devTestShapeEdit() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Magnifier"); onClicked: App.devTestMagnify() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Spotlight"); onClicked: App.devTestSpotlight() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Step pointer"); onClicked: App.devTestStepPointer() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Underline highlight"); onClicked: App.devTestUnderline() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Read text from overlay"); onClicked: App.devTestReadText() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Rotate and resize"); onClicked: App.devTestImageTransform() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Cut out a strip"); onClicked: App.devTestCutOut() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Stickers"); onClicked: App.devTestStickers() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Eyedropper"); onClicked: App.devTestEyedropper() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Pixel loupe"); onClicked: App.devTestPixelLoupe() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Capture on release"); onClicked: App.devTestCaptureOnRelease() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Overlay mode badge"); onClicked: App.devTestOverlayMode() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Overlay preview"); onClicked: App.devTestOverlayPreview() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("OCR boxes"); onClicked: App.devTestOcrBoxes() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("OCR highlight + redact"); onClicked: App.devTestOcrHighlight() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Auto-redact"); onClicked: App.devTestAutoRedact() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Style presets"); onClicked: App.devTestStylePresets() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Cursor overlay"); onClicked: App.devTestCursorOverlay() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("OCR auto language"); onClicked: App.devTestOcrAutoLang() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("OCR engine"); onClicked: App.devTestOcrEngine() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Language"); onClicked: App.devTestLanguage() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Update check"); onClicked: App.devTestUpdateCheck() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Simulate update"); onClicked: App.devTestUpdateAvailable() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Auto-restart gate"); onClicked: App.devTestAutoRestart() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Installer update (dry-run)"); onClicked: App.devTestInstallerUpdate() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Staged update (dry-run)"); onClicked: App.devTestStagedUpdate() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Filename + save routing"); onClicked: App.devTestFilename() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Save-as dialog"); onClicked: App.devTestSaveDialog() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Active window geometry"); onClicked: App.devTestActiveWindowGeometry() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Game picture (SteamGridDB)"); onClicked: App.devTestGameArt() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Game picture (Wikipedia)"); onClicked: App.devTestGameArtWikipedia() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Record countdown"); onClicked: App.devTestCountdown() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Full-screen countdown"); onClicked: App.devTestFullscreenCountdown() }
                        UButton { compact: true; variant: "tonal"; text: qsTr("Toggle autostart"); onClicked: App.autostartEnabled = !App.autostartEnabled }
                    }
                }
            }
        }
        }

        // The variables of the filename template, floating over the pane rather
        // than sitting in it. Last child of paneArea so it draws over the panes,
        // and outside them so the row appearing on focus cannot push the preview
        // and every setting below the field down the moment the field is
        // clicked. Fields push themselves in (see templateField): a pane is a
        // Loader's content, and an id inside one is not visible out here.
        UVarBar { id: varBar }

    }

    // Last child, so it is the first to see every press on the page. It only
    // looks and refuses the press, which then goes on to whatever is under it
    // as if this were not here. A TapHandler does not do the job: a control
    // that takes the press keeps it from a parent's handler. No hover and no
    // wheel handler, so neither cursors nor scrolling notice it. The variable
    // bar is exempt: a chip press must reach the field it types into.
    MouseArea {
        anchors.fill: parent
        onPressed: (m) => {
            m.accepted = false
            const f = page.Window.activeFocusItem
            const inside = (it) => !!it && it.visible
                                   && it.contains(it.mapFromItem(page, m.x, m.y))
            if (!inside(f) && !inside(varBar))
                page.leaveTextField()
        }
    }
}
