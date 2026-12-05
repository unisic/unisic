import QtQuick
import QtQuick.Dialogs
import Unisic
import Unisic.Kit
import "../components"

Item {
    id: page

    property var editing: null   // destination map being edited, or null

    // The page's half of the window-wide "is a modal up?" question (Main.qml
    // reads it off the active page). Drag-and-drop and Ctrl+V are off while
    // this is true, or a dropped file would open an editor BEHIND the sheet.
    readonly property bool modalOpen: editSheet.visible || sxcuDialog.visible
    FileDialog {
        id: sxcuDialog
        title: qsTr("Import ShareX uploader (.sxcu)")
        fileMode: FileDialog.OpenFile
        nameFilters: [qsTr("ShareX custom uploader (*.sxcu *.json)"), qsTr("All files (*)")]
        onAccepted: {
            var name = App.uploads.importSxcu(selectedFile)
            if (name !== "") {
                App.settings.activeDestination = name
                App.showToast(qsTr("Imported “%1”").arg(name))
            } else {
                App.showToast(App.uploads.lastImportError())
            }
        }
    }

    // The Servers list in its shown order. A ListModel, NOT the destinations
    // array: a drag reorders it LIVE so the cards move out of the way under the
    // hand, and assigning a new array would re-create every card, destroying
    // the one being dragged (or holding the keyboard focus). Same reasoning as
    // UNotifPreview's action order.
    ListModel { id: orderModel }
    property bool dragging: false
    function rebuildOrder() {
        orderModel.clear()
        for (var i = 0; i < App.uploads.destinations.length; ++i)
            orderModel.append({ name: App.uploads.destinations[i].name })
    }
    function destinationNamed(name) {
        var all = App.uploads.destinations
        for (var i = 0; i < all.length; ++i)
            if (all[i].name === name)
                return all[i]
        return ({})
    }
    // The model has already moved; the save must not rebuild it, or the card
    // in hand is destroyed under the gesture.
    function commitMove(from, to) {
        dragging = true
        App.uploads.moveDestination(from, to)
        dragging = false
    }
    function moveByKey(i, delta) {
        var j = i + delta
        if (j < 0 || j >= orderModel.count)
            return
        orderModel.move(i, j, 1)
        commitMove(i, j)
    }
    Component.onCompleted: rebuildOrder()
    Connections {
        target: App.uploads
        function onDestinationsChanged() {
            if (!page.dragging)
                page.rebuildOrder()
        }
    }

    // A placeholder vanishes the moment the field has a value, so every control
    // in the edit sheet carries a persistent caption above it instead. The
    // placeholder stays as the example. Inline component: no CMakeLists entry.
    component Labeled: Column {
        id: labeled
        property alias label: labelText.text
        property alias hint: hintText.text
        default property alias content: slot.data
        width: parent ? parent.width : 0
        spacing: Theme.spacingXS

        // The caption speaks for the field under it - UNameBridge owns that
        // rule and explains it. Held by a property, not written as a child:
        // this component's DEFAULT property is redirected to `slot`, so a plain
        // child object would land in the caller's content slot instead.
        readonly property UNameBridge nameBridge: UNameBridge {
            targets: [slot]
            name: labelText.text
            description: hintText.text
        }

        Text {
            id: labelText
            color: Theme.textSecondary
            font.pixelSize: Theme.fontS
            font.weight: Font.DemiBold
        }
        Item {
            id: slot
            width: parent.width
            height: childrenRect.height
            onChildrenChanged: labeled.nameBridge.refresh()
        }
        Text {
            id: hintText
            width: parent.width
            visible: text !== ""
            wrapMode: Text.WordWrap
            color: Theme.textTertiary
            font.pixelSize: Theme.fontS
        }
    }

    // A text field for a value that can carry template variables. It draws the
    // variables already in the text as pills; the chips that type new ones are
    // NOT here, they are one floating UVarBar in the sheet that follows
    // whichever of these has focus. Both halves read the same answer from
    // UploadManager, the only thing that performs the substitutions - a chip
    // for a token the sender ignores would look like it worked.
    //
    // Why chips at all: %file% and $json:data.link$ were discoverable only from
    // a placeholder that vanishes the moment anything is typed, so the syntax
    // had to be remembered or re-derived. Clicking a chip types it correctly,
    // and a pill around it afterwards is the proof it IS a variable and not six
    // characters of punctuation that happen to look like one.
    component VarField: Item {
        id: varField
        // { pattern: <regex for the pills>, vars: [{token,label,description,caretBack}] }
        property var help: null
        property alias text: varInput.text
        property alias placeholder: varInput.placeholder
        // Both halves of the identity are forwarded, so UNameBridge treats this
        // whole unit as the row's one control and the caption lands on the
        // field. The chips are a pointer shortcut that sits outside this
        // field's place in the tab chain, so what each variable does is spelled
        // out in the row's visible hint as well, where a keyboard or
        // screen-reader user meets it.
        property alias accessibleName: varInput.accessibleName
        property alias accessibleDescription: varInput.accessibleDescription
        // Read by the sheet to decide whose variables the bar is showing.
        readonly property alias focused: varInput.inputActiveFocus
        readonly property var vars: help && help.vars ? help.vars : []

        width: parent ? parent.width : 0
        height: varInput.height

        // Forwarded rather than aliased: UVarBar drives the focused field
        // through this name whether it is a UTextField or a wrapper like this.
        function insertToken(token, caretBack) { varInput.insertToken(token, caretBack) }

        UTextField {
            id: varInput
            width: parent.width
            tokenPattern: varField.help ? (varField.help.pattern || "") : ""
        }
    }

    // The variables a field understands, asked of the thing that substitutes
    // them. `type` is the destination kind: the two senders do not substitute
    // the same set, and the request URL's one token means something slightly
    // different in each.
    function templateHelp(field, curl) {
        // Read for its dependency only: engine.retranslate() re-evaluates qsTr
        // in QML, but these labels are tr()'d in C++, so without this a live
        // language switch would leave the chips in the old language.
        void App.settings.uiLanguage
        return App.uploads.templateHelp(field, curl ? "curl" : "http")
    }

    // Carried by BOTH halves of the page below (the pinned header and the
    // scrolling list): `enabled` propagates to children, so this is what takes
    // the page out of the tab chain while the modal edit sheet is up. Without
    // it, Tab past Save walked onto the controls behind the scrim - including
    // the Delete button of a row the user cannot even see. (Verified with QTest
    // key events: a disabled subtree is skipped by Qt Quick's tab navigation,
    // an enabled one is not.) The header needs it as much as the list does -
    // "Add custom server" behind the scrim would open a second sheet.
    readonly property bool interactive: !editSheet.visible

    // The Capture page's rhythm: 40 px sides, a tighter top and gaps below
    // 760 px of height, which is what keeps the seven shipped servers above
    // the fold at the default 1060x700.
    readonly property bool compact: height < 760
    // A list of one-line rows has no grid to fill a wide window with, and on
    // a maximized 1920 px one Edit sat 1.6k px from the name it edits. Capped
    // past the default window (904 px of column there), header included so
    // its buttons still end where the rows end.
    readonly property real columnWidth: Math.max(0, Math.min(width - 2 * 40, 1120))

    // Pinned, like the Settings header: the two ways to ADD a server must not
    // depend on how many servers you already have. Measured at the default
    // 1060x700 with the five shipped destinations, they used to be the last row
    // of the scrolled column and landed at y=698 in a 700 px window - 2 px of a
    // 42 px button, and the only route to a new server at all. Only the list
    // below scrolls now, so they stay put however long it gets.
    Item {
        id: header
        anchors.top: parent.top
        anchors.left: parent.left
        anchors.topMargin: page.compact ? 20 : 28
        anchors.leftMargin: 40
        width: page.columnWidth
        height: Math.max(titleCol.height, addRow.height)
        enabled: page.interactive

        Column {
            id: titleCol
            anchors.left: parent.left
            anchors.right: addRow.left
            anchors.rightMargin: 24
            anchors.bottom: parent.bottom
            spacing: 6
            PageTitle {
                width: parent.width
                text: qsTr("Servers")
            }
            Text {
                width: parent.width
                wrapMode: Text.WordWrap
                text: App.settings.afterUploadCopyLink ? qsTr("Modular uploaders: custom HTTP APIs plus FTP/SFTP via curl. When an upload returns a link, it is copied to your clipboard.")
                                                      : qsTr("Modular uploaders: custom HTTP APIs plus FTP/SFTP via curl.")
                color: Theme.textSecondary
                font.pixelSize: 13
            }
        }
        Row {
            id: addRow
            anchors.right: parent.right
            anchors.bottom: parent.bottom
            spacing: 8
            HeaderButton {
                id: addBtn
                text: qsTr("Add custom server")
                iconName: "line-plus"
                onActivated: {
                    page.editing = { name: "", type: "http", requestUrl: "", method: "POST",
                                     fileFormName: "file", responseType: "json", urlPath: "$json:url$" }
                    editSheet.open(addBtn)
                }
            }
            HeaderButton {
                text: qsTr("Import .sxcu")
                iconName: "folder-open"
                onActivated: sxcuDialog.open()
            }
        }
    }

    Flickable {
        id: pageFlick
        anchors.top: header.bottom
        anchors.topMargin: page.compact ? 18 : 24
        anchors.left: parent.left
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        anchors.leftMargin: 40
        anchors.rightMargin: 40
        contentHeight: col.y + col.height + (page.compact ? 20 : 28)
        clip: true
        boundsBehavior: Flickable.StopAtBounds
        enabled: page.interactive

        MiddleScroll { flickable: pageFlick }
        WheelBoost { flickable: pageFlick }
        // Tab must not walk off the bottom of the list once there are more
        // servers than fit - one implementation, in the kit (FocusScroll.qml).
        FocusScroll { flickable: pageFlick }

        Column {
            id: col
            // Room for the focus ring of the switch above it, which the clip
            // would cut otherwise.
            y: 4
            width: page.columnWidth
            spacing: 8

            // The order IS the failure chain, so the switch that turns the
            // chain on sits on the list's own heading, where Capture puts
            // "Open history" and "Manage", instead of in a card of its own.
            Item {
                width: parent.width
                height: Math.max(orderLabel.height, chainRow.height)
                SectionLabel {
                    id: orderLabel
                    anchors.left: parent.left
                    anchors.verticalCenter: parent.verticalCenter
                    text: qsTr("Upload order")
                    Accessible.role: Accessible.Heading
                    Accessible.name: text
                }
                Row {
                    id: chainRow
                    anchors.right: parent.right
                    anchors.verticalCenter: parent.verticalCenter
                    spacing: 10
                    Text {
                        anchors.verticalCenter: parent.verticalCenter
                        text: qsTr("Failure Chain")
                        color: Theme.textPrimary
                        font.pixelSize: 13
                        font.weight: Font.Medium
                        // The switch carries the name; the caption is a
                        // bigger target for the same toggle.
                        Accessible.ignored: true
                        MouseArea {
                            anchors.fill: parent
                            cursorShape: Qt.PointingHandCursor
                            onClicked: chainSwitch.toggle()
                        }
                    }
                    MiniSwitch {
                        id: chainSwitch
                        anchors.verticalCenter: parent.verticalCenter
                        checked: App.settings.uploadFailureChain
                        onToggled: (c) => App.settings.uploadFailureChain = c
                        accessibleName: qsTr("Failure Chain")
                        accessibleDescription: chainSub.text
                    }
                }
            }
            // Two lines at most below 760 px of height, as InspectorRow's
            // compact sub: a longer translation must not push the list into
            // scrolling at 1060x700. The cut text shows in full on hover.
            Text {
                id: chainSub
                width: parent.width
                wrapMode: Text.Wrap
                // undefined resets to Qt's own "no limit".
                maximumLineCount: page.compact ? 2 : undefined
                elide: page.compact ? Text.ElideRight : Text.ElideNone
                text: qsTr("Drag a server to the top to make it the default. When the default fails, the next server down the list gets the capture; servers that still need setup are skipped. A server picked by hand (right-click Upload on the capture card) is never swapped for another.")
                color: Theme.textSecondary
                font.pixelSize: Theme.fontS
                Accessible.ignored: true
                HoverHandler { id: chainSubHover }
                UHoverTip {
                    anchor: chainSub
                    text: chainSub.text
                    show: chainSubHover.hovered && chainSub.truncated
                }
            }
            Item { width: 1; height: 4 }

            // The server list is ONE group of rows, in the tight rhythm of
            // Capture's "More ways to capture" tiles (8 px), which is also what
            // buys the fit: seven 56 px rows come to 440 px.
            Column {
                id: listCol
                width: parent.width
                spacing: 8

                // Defensive empty state: ensureBuiltins() normally keeps at least the
                // built-in services here, so this shows only if every one is removed.
                Text {
                    visible: App.uploads.destinations.length === 0
                    width: parent.width
                    wrapMode: Text.WordWrap
                    text: qsTr("No upload destinations yet. Add one to send captures straight to your own server or a public host.")
                    color: Theme.textSecondary
                    font.pixelSize: 13
                }

                // Every move glides, the card in hand included: it swaps slot
                // by slot instead of chasing the pointer (UNotifPreview).
                move: Transition {
                    NumberAnimation { properties: "y"; duration: 150; easing.type: Easing.OutCubic }
                }

                Repeater {
                    model: orderModel
                    // ActionTile's look (56 px, radius 10, icon in a square,
                    // title over a subtitle), but not its click: the row is a
                    // list entry and its buttons are the controls, so the row
                    // itself has no hover state to promise one.
                    delegate: Rectangle {
                        id: card
                        required property string name
                        required property int index
                        readonly property var dest: page.destinationNamed(name)
                        // The top server is the one every upload starts on.
                        readonly property bool isDefault: index === 0
                        width: listCol.width
                        height: 56
                        radius: 10
                        z: grip.pressed ? 5 : 0
                        color: grip.pressed ? Theme.surfaceTop : Theme.surface
                        border.width: 1
                        border.color: grip.pressed ? Theme.accent
                                    : isDefault ? Theme.alpha(Theme.accent, 0.55)
                                    : Theme.alpha(Theme.accent, 0.10)

                        // The row is a list entry, not a control (its buttons are
                        // the controls); "default" is only shown as a chip and an
                        // accent border, so it has to be spoken here.
                        Accessible.role: Accessible.ListItem
                        Accessible.name: dest.name || ""
                        Accessible.description: dest.requestUrl || ""
                        Accessible.selectable: true
                        Accessible.selected: isDefault

                        // The grip: drag a server to the top and it is the
                        // default, with the failure chain running down the list
                        // from there. Up/Down do the same from the keyboard.
                        Item {
                            id: handle
                            x: 6
                            anchors.verticalCenter: parent.verticalCenter
                            width: 24
                            height: 40
                            activeFocusOnTab: true
                            Keys.onUpPressed: page.moveByKey(card.index, -1)
                            Keys.onDownPressed: page.moveByKey(card.index, 1)
                            Accessible.role: Accessible.Button
                            Accessible.name: qsTr("Move %1").arg(card.dest.name || "")
                            Accessible.description: qsTr("Drag, or press Up or Down, to change the order. The server on top is the default.")
                            UIcon {
                                anchors.centerIn: parent
                                name: "drag-handle"
                                size: 16
                                color: grip.containsMouse || grip.pressed || handle.activeFocus
                                       ? Theme.textPrimary : Theme.textTertiary
                            }
                            UFocusRing { hostRadius: Theme.radiusS }
                            UHoverTip {
                                anchor: handle
                                text: qsTr("Drag to the top to make it the default")
                                show: grip.containsMouse && !grip.pressed
                            }
                            MouseArea {
                                id: grip
                                anchors.fill: parent
                                hoverEnabled: true
                                cursorShape: pressed ? Qt.ClosedHandCursor : Qt.OpenHandCursor
                                // The page scrolls: without this the Flickable takes
                                // a vertical drag for itself (USlider does the same).
                                preventStealing: true
                                property int startIndex: -1
                                function finish() {
                                    if (startIndex < 0)
                                        return
                                    const from = startIndex
                                    startIndex = -1
                                    page.commitMove(from, card.index)
                                }
                                onPressed: {
                                    startIndex = card.index
                                    page.dragging = true
                                }
                                // The slot under the pointer, not the distance
                                // travelled: still right after the page scrolls
                                // under a held card.
                                onPositionChanged: (mouse) => {
                                    if (startIndex < 0)
                                        return
                                    const y = mapToItem(listCol, mouse.x, mouse.y).y
                                    const slot = Math.max(0, Math.min(orderModel.count - 1,
                                        Math.floor(y / (card.height + listCol.spacing))))
                                    if (slot !== card.index)
                                        orderModel.move(card.index, slot, 1)
                                }
                                onReleased: finish()
                                onCanceled: finish()
                            }
                        }

                        // The transport, in ActionTile's icon square.
                        Rectangle {
                            id: typeIcon
                            anchors.left: handle.right
                            anchors.leftMargin: 4
                            anchors.verticalCenter: parent.verticalCenter
                            width: 34
                            height: 34
                            radius: 8
                            color: Theme.secondary
                            UIcon {
                                anchors.centerIn: parent
                                name: card.dest.type === "curl" ? "lock" : "globe"
                                size: 18
                                color: Theme.accent
                            }
                        }

                        Column {
                            id: infoCol
                            anchors.left: typeIcon.right
                            anchors.leftMargin: 12
                            // Stop before the action buttons so a long request URL
                            // elides instead of sliding under Edit/Delete.
                            anchors.right: actionRow.left
                            anchors.rightMargin: 12
                            anchors.verticalCenter: parent.verticalCenter
                            spacing: 1
                            // Imgur ships without a Client-ID (it is per-user), so
                            // say so on the row instead of letting every upload fail.
                            readonly property bool needsClientId:
                                App.uploads.isImgurDestination(card.dest)
                                && App.uploads.imgurClientIdOf(card.dest) === ""
                            readonly property bool needsUserKey:
                                App.uploads.isVgyMeDestination(card.dest)
                                && App.uploads.vgyMeUserKeyOf(card.dest) === ""
                            // GitHub Pages (parked, docs/dev/architecture.md):
                            // readonly property bool needsRepo:
                            //     App.uploads.isGitHubDestination(card.dest)
                            //     && !App.uploads.gitHubReadyOf(card.dest)
                            Row {
                                id: nameRow
                                width: parent.width
                                spacing: 8
                                Text {
                                    anchors.verticalCenter: parent.verticalCenter
                                    text: card.dest.name || ""; color: Theme.textPrimary
                                    font.pixelSize: 13; font.weight: Font.DemiBold
                                    elide: Text.ElideRight
                                    width: Math.min(implicitWidth, parent.width
                                                    - (defaultChip.visible ? defaultChip.width + nameRow.spacing : 0)
                                                    - (setupChip.visible ? setupChip.width + nameRow.spacing : 0))
                                    Accessible.ignored: true
                                }
                                Rectangle {
                                    id: defaultChip
                                    visible: card.isDefault
                                    anchors.verticalCenter: parent.verticalCenter
                                    width: defaultChipText.implicitWidth + 12
                                    height: 18
                                    radius: 9
                                    color: Theme.alpha(Theme.accent, 0.18)
                                    border.width: 1
                                    border.color: Theme.alpha(Theme.accent, 0.5)
                                    Text {
                                        id: defaultChipText
                                        anchors.centerIn: parent
                                        text: qsTr("Default")
                                        color: Theme.accent
                                        font.pixelSize: 11
                                        font.weight: Font.DemiBold
                                        Accessible.ignored: true
                                    }
                                }
                                Rectangle {
                                    id: setupChip
                                    // GitHub Pages (parked): || infoCol.needsRepo
                                    visible: infoCol.needsClientId || infoCol.needsUserKey
                                    anchors.verticalCenter: parent.verticalCenter
                                    width: setupChipText.implicitWidth + 12
                                    height: 18
                                    radius: 9
                                    color: Theme.alpha(Theme.danger, 0.18)
                                    border.width: 1
                                    border.color: Theme.alpha(Theme.danger, 0.5)
                                    Text {
                                        id: setupChipText
                                        anchors.centerIn: parent
                                        // GitHub Pages (parked), between the two:
                                        // : infoCol.needsRepo ? qsTr("Needs a repository and a token")
                                        text: infoCol.needsClientId
                                              ? qsTr("Needs a Client-ID")
                                              : qsTr("Needs a user key")
                                        color: Theme.danger
                                        font.pixelSize: 11
                                        font.weight: Font.DemiBold
                                    }
                                }
                            }
                            Text {
                                width: parent.width
                                text: card.dest.requestUrl || ""
                                color: Theme.textSecondary
                                font.pixelSize: Theme.fontS
                                elide: Text.ElideMiddle
                                Accessible.ignored: true
                            }
                        }
                        // Sized for both buttons on every row and laid out from
                        // the right, so Edit stands in one column at the edge
                        // whether or not the row can be deleted (a built-in
                        // server cannot). Tab still meets Edit first: focus
                        // order follows the children, not the layout.
                        Row {
                            id: actionRow
                            anchors.right: parent.right
                            anchors.rightMargin: 9
                            anchors.verticalCenter: parent.verticalCenter
                            width: 2 * editBtn.width + spacing
                            layoutDirection: Qt.RightToLeft
                            spacing: 2
                            UIconButton {
                                id: editBtn
                                iconName: "line-pencil"; iconSize: 16
                                accessibleName: qsTr("Edit %1").arg(card.dest.name)
                                onClicked: {
                                    page.editing = JSON.parse(JSON.stringify(card.dest))
                                    editSheet.open(editBtn)
                                }
                            }
                            UIconButton {
                                iconName: "line-trash"; iconSize: 16
                                accessibleName: qsTr("Delete %1").arg(card.dest.name)
                                visible: !card.dest.builtin
                                onClicked: App.uploads.removeDestination(card.dest.name)
                            }
                        }
                    }
                }
            }
        }
    }

    // ------- edit sheet (modal card) -------
    Rectangle {
        id: editSheet
        // The button that opened the sheet: closing hands the keyboard back to
        // it. It is an Item property, so QML nulls it by itself if that row is
        // gone by then (a rename rebuilds the whole list) - the fallback in
        // close() then keeps focus on the page instead of letting it drop to
        // the sidebar behind.
        property Item returnFocus: null
        // Populate imperatively: `text:` bindings on the fields would die on
        // the first keystroke, so reopening for another destination would
        // show the previously typed values.
        function open(from) {
            returnFocus = from || null
            var e = page.editing || {}
            fName.text = e.name || ""
            // GitHub Pages (parked, docs/dev/architecture.md):
            // fType.currentIndex = e.type === "curl" ? 1 : (App.uploads.isGitHubDestination(e) ? 2 : 0)
            fType.currentIndex = e.type === "curl" ? 1 : 0
            fUrl.text = e.requestUrl || ""
            /* GitHub Pages (parked):
            var gh = App.uploads.gitHubSetupOf(e)
            fRepo.text = gh.repo
            fBranch.text = gh.branch
            fFolder.text = gh.folder
            fToken.text = gh.token
            fPagesUrl.text = gh.publicUrl
            */
            fBody.currentIndex = e.body === "json" ? 1 : 0
            fFormName.text = e.fileFormName || "file"
            fData.text = e.data || ""
            fArgs.text = e.arguments ? JSON.stringify(e.arguments) : ""
            fUrlPath.text = e.urlPath || ""
            fHeaders.text = e.headers ? JSON.stringify(e.headers) : ""
            fClientId.text = App.uploads.imgurClientIdOf(e)
            fUserKey.text = App.uploads.vgyMeUserKeyOf(e)
            fUser.text = e.user || ""
            fS3Region.text = e.s3Region || ""
            fPublicBase.text = e.publicUrlBase || ""
            testing = false
            testDone = false
            testUrl = ""
            testError = ""
            sheetFlick.contentY = 0
            visible = true
            // Land the caret in the first field, so the sheet is usable from
            // the keyboard the moment it appears (and a screen reader has
            // something named to announce instead of a bare dialog).
            focusFirst()
        }
        // The sheet's first tab stop. Also where Tab wraps to from Save, so
        // there is exactly one definition of "the top of the form".
        function focusFirst() { fName.forceFocus() }
        function close() {
            visible = false
            page.editing = null
            // A late testFinished() must not repaint a sheet that has moved on.
            testing = false
            testDone = false
            if (returnFocus)
                returnFocus.forceActiveFocus(Qt.OtherFocusReason)
            else
                pageFlick.forceActiveFocus(Qt.OtherFocusReason)
            returnFocus = null
        }
        // Compose the destination object out of the CURRENT form state. Returns
        // null (after the explaining toast) when a JSON field does not parse, so
        // Save and Test always agree on what is being sent.
        function buildDest() {
            // Deep-copy HERE, not an alias of page.editing: the validation
            // early-returns below must leave the sheet state untouched, or a
            // failed Save corrupts `orig` for the retry (rename cleanup then
            // misses). Keys the form does not own (method, deletionUrlPath,
            // builtin, urlReplace, …) still survive the round-trip.
            var d = JSON.parse(JSON.stringify(page.editing || {}))
            d.name = fName.text.trim()
            /* GitHub Pages (parked, docs/dev/architecture.md):
            if (editSheet.gitHubMode) {
                // The five fields own every http key. C++ composes them, so
                // the upload, the list badge and this editor agree on the
                // format and read each other's output back.
                var gh = App.uploads.gitHubDestinationFor(fRepo.text, fBranch.text, fFolder.text,
                                                          fToken.text, fPagesUrl.text)
                for (var gk in gh)
                    d[gk] = gh[gk]
                return d
            }
            */
            d.type = fType.currentIndex === 1 ? "curl" : "http"
            d.requestUrl = fUrl.text.trim()
            if (!d.method) d.method = "POST"
            if (d.type === "http") {
                d.urlPath = fUrlPath.text.trim() || "$text$"
                d.responseType = d.urlPath.indexOf("$json:") === 0 ? "json" : "text"
                if (editSheet.imgurMode) {
                    // Client-ID field owns the Authorization header;
                    // any other header the destination carries survives.
                    var h = d.headers || {}
                    if (fClientId.text.trim() !== "")
                        h["Authorization"] = "Client-ID " + fClientId.text.trim()
                    else
                        delete h["Authorization"]
                    if (Object.keys(h).length > 0) d.headers = h
                    else delete d.headers
                } else if (fHeaders.text.trim() !== "") {
                    try { d.headers = JSON.parse(fHeaders.text) }
                    catch (e) {
                        // Silently dropping the auth header would be worse.
                        App.showToast(qsTr("Headers are not valid JSON. Fix or clear the field"))
                        return null
                    }
                } else {
                    delete d.headers
                }
                if (fBody.currentIndex === 1) {
                    delete d.fileFormName
                    delete d.arguments
                    d.body = "json"
                    d.data = fData.text
                } else {
                    delete d.body
                    delete d.data
                    d.fileFormName = fFormName.text.trim() || "file"
                    if (editSheet.vgyMeMode) {
                        var args = d.arguments || {}
                        for (var k in args) {
                            if (k.toLowerCase() === "userkey")
                                delete args[k]
                        }
                        if (fUserKey.text.trim() !== "")
                            args["userkey"] = fUserKey.text.trim()
                        if (Object.keys(args).length > 0) d.arguments = args
                        else delete d.arguments
                    } else if (fArgs.text.trim() !== "") {
                        try { d.arguments = JSON.parse(fArgs.text) }
                        catch (e) {
                            App.showToast(qsTr("Extra form fields are not valid JSON. Fix or clear the field"))
                            return null
                        }
                    } else {
                        delete d.arguments
                    }
                }
            } else {
                if (fUser.text.trim() !== "") d.user = fUser.text.trim()
                else delete d.user
                if (fS3Region.text.trim() !== "") d.s3Region = fS3Region.text.trim()
                else delete d.s3Region
                // A signed S3 upload over plain http hands the file to anyone on
                // the path. This machine's own loopback (MinIO, the self-test)
                // never leaves it.
                var host = (/^[a-z][a-z0-9+.-]*:\/\/(?:[^\/@?#]*@)?(\[[^\]]*\]|[^\/:?#]*)/i.exec(d.requestUrl) || [])[1] || ""
                if (d.s3Region && !/^https:\/\//i.test(d.requestUrl)
                        && !/^(localhost|127(\.\d{1,3}){3}|\[::1\])$/i.test(host)) {
                    App.showToast(qsTr("An S3 address must start with https://"))
                    return null
                }
                if (fPublicBase.text.trim() !== "") d.publicUrlBase = fPublicBase.text.trim()
                else delete d.publicUrlBase
                // An empty extractor MEANS something here, so it is not
                // defaulted to $text$ the way the http branch does it: no
                // extractor is how a plain FTP or SFTP folder works, and the
                // link comes from the public URL base instead.
                if (fUrlPath.text.trim() !== "") d.urlPath = fUrlPath.text.trim()
                else delete d.urlPath
                if (fHeaders.text.trim() !== "") {
                    try { d.headers = JSON.parse(fHeaders.text) }
                    catch (e) {
                        App.showToast(qsTr("Headers are not valid JSON. Fix or clear the field"))
                        return null
                    }
                } else {
                    delete d.headers
                }
            }
            return d
        }
        // Live off the URL field (not page.editing) so retyping the URL swaps the
        // credential field immediately. The host test lives in C++ - one rule for
        // the editor, the list badge and the upload precheck.
        readonly property bool imgurMode: App.uploads.isImgurDestination({ requestUrl: fUrl.text })
        readonly property bool vgyMeMode: App.uploads.isVgyMeDestination({ requestUrl: fUrl.text })
        // GitHub Pages (parked, docs/dev/architecture.md): the third Type, a
        // form of its own instead of the raw http fields.
        // readonly property bool gitHubMode: fType.currentIndex === 2
        // What Save and Test need before they make sense: an address (for
        // GitHub Pages, parked: a repository, `gitHubMode ? fRepo.text.trim() !== "" :`).
        readonly property bool formComplete: fUrl.text.trim() !== ""
        // Test-upload state. Local on purpose: App.uploads.busy is global and a
        // real capture upload running in parallel would grey the Test button out.
        property bool testing: false
        property bool testDone: false
        property bool testOk: false
        property string testUrl: ""
        property string testError: ""
        visible: false
        anchors.fill: parent
        color: Theme.alpha(Theme.mediaBase, 0.55)
        z: 200

        Connections {
            target: App.uploads
            function onTestFinished(ok, url, error) {
                // The result can land after the sheet was closed or reopened for
                // another server, and the callback can even fire synchronously
                // inside testDestination() - only the sheet that asked shows it.
                if (!editSheet.visible || !editSheet.testing)
                    return
                editSheet.testing = false
                editSheet.testDone = true
                editSheet.testOk = ok
                editSheet.testUrl = url
                editSheet.testError = error
                sheetFlick.contentY = 0 // the banner sits at the top of the body
            }
        }

        // The dim backdrop is a dismiss target, not content.
        MouseArea {
            anchors.fill: parent
            onClicked: editSheet.close()
            Accessible.ignored: true
        }

        Rectangle {
            id: sheetCard
            anchors.centerIn: parent
            width: 520
            // Grow with the content, but never past the page: the sheet lives
            // inside the clipped content card, so an oversized card would have
            // its Cancel/Save cut off instead of just overlapping.
            height: Math.max(0, Math.min(2 * Theme.spacingXL + sheetTitle.height + Theme.spacingM
                                         + sheetCol.height + Theme.spacingM + sheetFooter.height,
                                         editSheet.height - 2 * Theme.spacingL))
            radius: Theme.radiusXL
            color: Theme.surfaceHi
            border.width: 1
            border.color: Theme.divider

            // Dismiss with Escape like every other overlay in the app. The
            // handler must stay on this card (an ancestor of the fields): a
            // TextInput does not consume Escape, so the key bubbles up here.
            focus: editSheet.visible
            Keys.onEscapePressed: editSheet.close()

            Accessible.role: Accessible.Dialog
            Accessible.name: sheetTitle.text

            MouseArea {
                anchors.fill: parent   // swallow clicks
                Accessible.ignored: true
            }

            // Backward half of the focus trap. It CANNOT be a key handler:
            // measured with real key events, Qt performs Tab/Backtab focus
            // navigation on the item that holds focus and never propagates the
            // key to an ancestor, so a Keys.onBacktabPressed on the first
            // field's UTextField root (its focus lives on the inner TextInput)
            // or on this card never fires at all - one Shift+Tab off the Name
            // field landed on the sidebar behind the scrim, from where Escape
            // no longer closed the sheet and Return destroyed the unsaved form.
            // So the wrap is positional instead: this zero-size stop is the
            // first item of the sheet's tab chain, and anything that backs into
            // it is bounced to the last control. Forward Tab never reaches it -
            // Save/Cancel wrap through focusFirst() straight to the Name field.
            Item {
                id: sheetTabStart
                width: 0
                height: 0
                activeFocusOnTab: editSheet.visible
                Accessible.ignored: true
                onActiveFocusChanged: {
                    if (!activeFocus || !editSheet.visible)
                        return
                    // Save drops out of the chain while the form is
                    // incomplete; Cancel is always there.
                    var last = saveBtn.enabled ? saveBtn : cancelBtn
                    last.forceActiveFocus(Qt.BacktabFocusReason)
                }
            }

            Text {
                id: sheetTitle
                anchors.top: parent.top
                anchors.topMargin: Theme.spacingXL
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.leftMargin: Theme.spacingXL
                anchors.rightMargin: Theme.spacingXL
                text: page.editing && page.editing.name !== "" ? qsTr("Edit server") : qsTr("New server")
                color: Theme.textPrimary
                font.pixelSize: Theme.fontXL
                // PageTitle's weight and tracking, one step smaller.
                font.weight: Font.DemiBold
                font.letterSpacing: -0.4
                elide: Text.ElideRight
            }

            // Only the fields scroll: title and actions stay pinned, so Save is
            // reachable even at the 560 px minimum window height.
            Flickable {
                id: sheetFlick
                anchors.top: sheetTitle.bottom
                anchors.topMargin: Theme.spacingM
                anchors.bottom: sheetFooter.top
                anchors.bottomMargin: Theme.spacingM
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.leftMargin: Theme.spacingXL
                anchors.rightMargin: Theme.spacingXL
                contentHeight: sheetCol.height
                clip: true
                boundsBehavior: Flickable.StopAtBounds

                MiddleScroll { flickable: sheetFlick }
                WheelBoost { flickable: sheetFlick }
                // Tab walks the form top to bottom; at the 560 px minimum
                // window height the last fields are past the sheet's fold.
                FocusScroll { flickable: sheetFlick }

                Column {
                    id: sheetCol
                    width: sheetFlick.width
                    spacing: Theme.spacingM

                    // Test result banner. Lives inside the scrolled body (an
                    // error can be several lines) and the handler scrolls back
                    // to the top so it is always what you see first.
                    Rectangle {
                        id: testBanner
                        width: parent.width
                        visible: editSheet.testing || editSheet.testDone
                        height: bannerCol.height + 2 * Theme.spacingM
                        radius: Theme.radiusM
                        color: Theme.surface
                        border.width: 1
                        border.color: editSheet.testing ? Theme.divider
                                                        : (editSheet.testOk ? Theme.success : Theme.danger)

                        Column {
                            id: bannerCol
                            anchors.top: parent.top
                            anchors.left: parent.left
                            anchors.right: parent.right
                            anchors.margins: Theme.spacingM
                            spacing: Theme.spacingXS

                            Text {
                                width: parent.width
                                wrapMode: Text.WordWrap
                                font.pixelSize: Theme.fontS
                                font.weight: Font.DemiBold
                                color: editSheet.testing ? Theme.textSecondary
                                                         : (editSheet.testOk ? Theme.success : Theme.danger)
                                text: editSheet.testing
                                      ? qsTr("Testing the upload…")
                                      : (editSheet.testOk
                                         ? (editSheet.testUrl !== ""
                                            ? qsTr("Upload worked. The server answered with:")
                                            : qsTr("Upload worked, but no link came back. Set a public URL base so the copied link points at the uploaded file."))
                                         : qsTr("Upload failed"))
                            }
                            // A TextEdit only so the returned link can be
                            // selected and copied - it is a result, never an
                            // input. Left alone it announces as an unnamed
                            // EDITABLE field, which invites typing into it, so
                            // it says what it is and that it is read-only. The
                            // link itself stays the node's value, which is what
                            // assistive tech actually reads out.
                            TextEdit {
                                width: parent.width
                                visible: editSheet.testOk && editSheet.testUrl !== ""
                                text: editSheet.testUrl
                                readOnly: true
                                selectByMouse: true
                                wrapMode: TextEdit.WrapAnywhere
                                color: Theme.accent
                                font.pixelSize: Theme.fontM
                                selectionColor: Theme.tertiary
                                Accessible.role: Accessible.EditableText
                                Accessible.name: qsTr("Upload test result")
                                Accessible.editable: false
                                Accessible.readOnly: true
                            }
                            Text {
                                width: parent.width
                                visible: !editSheet.testing && !editSheet.testOk && editSheet.testError !== ""
                                text: editSheet.testError
                                wrapMode: Text.WordWrap
                                color: Theme.textSecondary
                                font.pixelSize: Theme.fontS
                            }
                        }
                    }

                    Labeled {
                        label: qsTr("Name")
                        // First tab stop of the form; the backward wrap that
                        // guards it is sheetTabStart, above.
                        UTextField {
                            id: fName; width: parent.width
                            placeholder: qsTr("e.g. my-server")
                        }
                    }
                    Labeled {
                        label: qsTr("Type")
                        // GitHub Pages (parked, docs/dev/architecture.md): the hint was
                        // qsTr("http for web APIs and public hosts, curl for FTP/SFTP and S3, GitHub Pages for a repository that publishes a site.")
                        // and the model ["http", "curl", "GitHub Pages"].
                        hint: qsTr("http for web APIs and public hosts, curl for FTP/SFTP and S3.")
                        UComboBox {
                            id: fType; width: parent.width
                            model: ["http", "curl"]
                            onActivated: (i) => fType.currentIndex = i
                        }
                    }
                    /* GitHub Pages (parked, docs/dev/architecture.md).
                    // GitHub Pages: the file is committed to the repository and
                    // the link is where Pages serves it. Five plain fields; the
                    // request itself is composed in C++ (gitHubDestination).
                    Labeled {
                        visible: editSheet.gitHubMode
                        label: qsTr("Repository")
                        hint: qsTr("owner/name, or the repository's github.com address. GitHub Pages must be turned on for it.")
                        UTextField {
                            id: fRepo; width: parent.width
                            placeholder: qsTr("e.g. octocat/cdn")
                        }
                    }
                    Labeled {
                        visible: editSheet.gitHubMode
                        label: qsTr("Branch")
                        hint: qsTr("The branch Pages publishes from. Empty means main.")
                        UTextField {
                            id: fBranch; width: parent.width
                            placeholder: "main"
                        }
                    }
                    Labeled {
                        visible: editSheet.gitHubMode
                        label: qsTr("Folder (optional)")
                        hint: qsTr("Files are committed under this folder of the repository.")
                        UTextField {
                            id: fFolder; width: parent.width
                            placeholder: qsTr("e.g. img")
                        }
                    }
                    Labeled {
                        id: rToken
                        visible: editSheet.gitHubMode
                        label: qsTr("Personal access token")
                        UTextField {
                            id: fToken; width: parent.width
                            placeholder: "github_pat_…"
                        }
                    }
                    Text {
                        width: parent.width
                        visible: rToken.visible
                        wrapMode: Text.WordWrap
                        text: qsTr("A fine-grained token limited to this repository with Contents: Read and write, or a classic token with the repo scope. It is stored in clear text in destinations.json, like every other credential here.")
                        color: Theme.textTertiary
                        font.pixelSize: Theme.fontS
                    }
                    UButton {
                        visible: rToken.visible
                        compact: true
                        variant: "tonal"
                        iconName: "globe"
                        text: qsTr("Create a token on GitHub")
                        onClicked: Qt.openUrlExternally("https://github.com/settings/personal-access-tokens/new")
                    }
                    Labeled {
                        id: rPagesUrl
                        visible: editSheet.gitHubMode
                        label: qsTr("Public URL (optional)")
                        hint: qsTr("Where Pages serves the folder. Empty means the github.io address; with a custom domain, type it here. The link is this address plus the file name.")
                        UTextField {
                            id: fPagesUrl; width: parent.width
                            placeholder: App.uploads.gitHubPagesUrlFor(fRepo.text, fFolder.text)
                                         || qsTr("e.g. https://cdn.example.com")
                        }
                    }
                    Text {
                        width: parent.width
                        visible: rPagesUrl.visible
                        wrapMode: Text.WordWrap
                        text: qsTr("Pages publishes a new commit within a minute or so, so a link copied right after the upload can show a 404 at first. A file name that is already in the repository is refused; Unisic's file names carry the date and time, so that does not happen by itself.")
                        color: Theme.textTertiary
                        font.pixelSize: Theme.fontS
                    }
                    */
                    Labeled {
                        // GitHub Pages (parked): visible: !editSheet.gitHubMode
                        label: qsTr("Request URL")
                        hint: fType.currentIndex === 1
                              ? qsTr("%file% is replaced by the file name. Without it the name is added at the end, which is what FTP and SFTP folders want.")
                              : qsTr("%file% is replaced by the file name. Without it the address is sent exactly as typed.")
                        VarField {
                            id: fUrl
                            help: page.templateHelp("requestUrl", fType.currentIndex === 1)
                            placeholder: fType.currentIndex === 1
                                         ? qsTr("sftp://host/path/  or  https://host/upload/%file%")
                                         : qsTr("https://host/api/upload  or  https://host/put/%file%")
                        }
                    }
                    Labeled {
                        visible: fType.currentIndex === 0
                        label: qsTr("Request body")
                        UComboBox {
                            id: fBody; width: parent.width
                            model: [qsTr("Multipart form-data (upload the file)"), qsTr("Custom JSON body")]
                            onActivated: (i) => fBody.currentIndex = i
                        }
                    }
                    Labeled {
                        visible: fType.currentIndex === 0 && fBody.currentIndex === 0
                        label: qsTr("File form field name")
                        UTextField {
                            id: fFormName; width: parent.width
                            placeholder: qsTr("file")
                        }
                    }
                    Labeled {
                        visible: fType.currentIndex === 0 && fBody.currentIndex === 1
                        label: qsTr("JSON body")
                        hint: qsTr("$base64$ is the file itself, $filename$ its name, $mime$ its type.")
                        VarField {
                            id: fData
                            help: page.templateHelp("data", false)
                            placeholder: qsTr("e.g. {\"image\":\"$base64$\",\"name\":\"$filename$\"}")
                        }
                    }
                    Labeled {
                        visible: fType.currentIndex === 0 && fBody.currentIndex === 0 && !editSheet.vgyMeMode
                        label: qsTr("Extra form fields (JSON)")
                        UTextField {
                            id: fArgs; width: parent.width
                            placeholder: qsTr("e.g. {\"reqtype\":\"fileupload\"}")
                        }
                    }
                    Labeled {
                        id: rUserKey
                        visible: fType.currentIndex === 0 && fBody.currentIndex === 0 && editSheet.vgyMeMode
                        label: qsTr("vgy.me user key")
                        UTextField {
                            id: fUserKey; width: parent.width
                            placeholder: qsTr("e.g. your-user-key")
                        }
                    }
                    Text {
                        width: parent.width
                        visible: rUserKey.visible
                        wrapMode: Text.WordWrap
                        text: qsTr("User key from https://vgy.me/account/details#userkeys. Required because vgy.me does not allow anonymous uploads.")
                        color: Theme.textTertiary
                        font.pixelSize: Theme.fontS
                    }
                    Labeled {
                        // GitHub Pages (parked): visible: !editSheet.gitHubMode
                        label: qsTr("URL extractor")
                        hint: fType.currentIndex === 1
                              ? qsTr("Reads the link out of what the server answers. Leave it empty for a plain file server that answers nothing, and fill in the public URL base below instead.")
                              : ""
                        VarField {
                            id: fUrlPath
                            help: page.templateHelp("urlPath", fType.currentIndex === 1)
                            placeholder: qsTr("$text$, $json:files[0].url$ or $regex:…$")
                        }
                    }
                    // Imgur's only credential is the Client-ID, so ask for it plainly
                    // instead of making the user hand-write an Authorization header.
                    // Keyed off the live URL field, so a hand-made Imgur destination
                    // gets the same field.
                    Labeled {
                        id: rClientId
                        visible: fType.currentIndex === 0 && editSheet.imgurMode
                        label: qsTr("Imgur Client-ID")
                        UTextField {
                            id: fClientId; width: parent.width
                            placeholder: qsTr("e.g. 1a2b3c4d5e6f7g8")
                        }
                    }
                    Text {
                        width: parent.width
                        visible: rClientId.visible
                        wrapMode: Text.WordWrap
                        text: qsTr("Unisic ships no Client-ID: it identifies the application, so a shared one would put every user on one daily cap. Register a free application at https://api.imgur.com/oauth2/addclient - pick “Anonymous usage without user authorization” - and paste its Client-ID here. Uploads stay anonymous; they never appear in your Imgur gallery.")
                        color: Theme.textTertiary
                        font.pixelSize: Theme.fontS
                    }
                    Labeled {
                        // The Client-ID field replaces this one for Imgur, which
                        // is an http destination; a curl destination always gets
                        // the raw header field.
                        visible: fType.currentIndex === 1 || (fType.currentIndex === 0 && !editSheet.imgurMode)
                        label: qsTr("Headers (JSON)")
                        UTextField {
                            id: fHeaders; width: parent.width
                            placeholder: qsTr("e.g. {\"Authorization\":\"Bearer x\"}")
                        }
                    }
                    Labeled {
                        visible: fType.currentIndex === 1
                        label: qsTr("Credentials")
                        UTextField {
                            id: fUser; width: parent.width
                            placeholder: qsTr("user:password (curl -u)")
                        }
                    }
                    Labeled {
                        visible: fType.currentIndex === 1
                        label: qsTr("S3 region (optional)")
                        hint: qsTr("Set for Amazon S3 or an S3-compatible store (Cloudflare R2: auto, MinIO: us-east-1): the upload is then signed with Credentials as access-key:secret-key, the request URL is the bucket address ending in /%file%, and the link is the object's address unless a public URL base is set. A public object needs the store's own policy or an x-amz-acl header.")
                        UTextField {
                            id: fS3Region; width: parent.width
                            placeholder: qsTr("e.g. eu-central-1")
                        }
                    }
                    Labeled {
                        visible: fType.currentIndex === 1
                        label: qsTr("Public URL base (optional)")
                        hint: qsTr("Where the uploaded file is reachable from. With neither this nor a URL extractor, a curl upload succeeds but no link can be copied.")
                        UTextField {
                            id: fPublicBase; width: parent.width
                            placeholder: qsTr("https://host/dir/")
                        }
                    }
                }
            }

            // The variables of whichever field is being edited, floating
            // over the form right under that field.
            //
            // ONE bar for the sheet, parented to the card rather than to the
            // fields, and that is the whole point: a chip row that appeared and
            // disappeared inside the scrolled Column would shove every field
            // below it down and back up each time focus moved, which is the
            // form rearranging itself under the pointer that is trying to use
            // it. Out here it costs the layout nothing and covers what is
            // behind it instead.
            UVarBar {
                // Not wired up at each field: which one is focused is asked of
                // the fields themselves.
                field: fUrl.focused ? fUrl
                     : (fData.focused ? fData
                     : (fUrlPath.focused ? fUrlPath : null))
                vars: field ? field.vars : []
                viewport: sheetFlick
            }

            Column {
                id: sheetFooter
                anchors.bottom: parent.bottom
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.bottomMargin: Theme.spacingXL
                anchors.leftMargin: Theme.spacingXL
                anchors.rightMargin: Theme.spacingXL
                spacing: Theme.spacingS

                // A curl test really writes the file to the user's own server,
                // and there is no delete path - say so before they press it.
                Text {
                    width: parent.width
                    visible: fType.currentIndex === 1
                    wrapMode: Text.WordWrap
                    text: qsTr("A test upload really writes unisic-test.png to this server. Unisic cannot remove it again.")
                    color: Theme.textTertiary
                    font.pixelSize: Theme.fontS
                }
                Item {
                    width: parent.width
                    height: Math.max(testBtn.height, sheetActions.height)

                    UButton {
                        id: testBtn
                        anchors.left: parent.left
                        anchors.verticalCenter: parent.verticalCenter
                        variant: "tonal"
                        iconName: "upload-cloud"
                        text: editSheet.testing ? qsTr("Testing…") : qsTr("Test upload")
                        enabled: !editSheet.testing && editSheet.formComplete
                        onClicked: {
                            var d = editSheet.buildDest()
                            if (!d)
                                return
                            // Pending flag BEFORE the call: the result can come
                            // back synchronously (missing URL, Imgur guard) and
                            // would otherwise be overwritten right after.
                            editSheet.testing = true
                            editSheet.testDone = false
                            editSheet.testUrl = ""
                            editSheet.testError = ""
                            App.uploads.testDestination(d)
                        }
                    }
                    Row {
                        id: sheetActions
                        anchors.right: parent.right
                        anchors.verticalCenter: parent.verticalCenter
                        spacing: Theme.spacingM
                        UButton {
                            id: cancelBtn
                            text: qsTr("Cancel"); variant: "ghost"
                            onClicked: editSheet.close()
                            // Save is the last stop only while it is enabled;
                            // with an empty name or URL it is skipped by the
                            // tab chain and Cancel is the end of the sheet, so
                            // the wrap has to happen here too. A Keys handler
                            // consumes its key by default - the pass-through
                            // branch has to un-accept it explicitly.
                            Keys.onTabPressed: (e) => {
                                if (saveBtn.enabled) {
                                    e.accepted = false
                                    return
                                }
                                editSheet.focusFirst()
                                e.accepted = true
                            }
                        }
                        UButton {
                            id: saveBtn
                            text: qsTr("Save")
                            enabled: fName.text.trim() !== "" && editSheet.formComplete
                            // Last control of a modal sheet: Tab wraps back to
                            // the top of the form. The page behind is disabled
                            // (see pageFlick), so this closes the loop.
                            Keys.onTabPressed: (e) => {
                                editSheet.focusFirst()
                                e.accepted = true
                            }
                            onClicked: {
                                var d = editSheet.buildDest()
                                if (!d)
                                    return
                                var orig = (page.editing && page.editing.name) || ""
                                // Renaming onto an existing server would make
                                // saveDestination() silently overwrite its config.
                                if (orig !== d.name
                                        && Object.keys(App.uploads.destination(d.name)).length > 0) {
                                    App.showToast(qsTr("A server with this name already exists"))
                                    return
                                }
                                // A renamed copy of a builtin becomes a fresh custom
                                // server - drop the builtin flag, or the clone can never
                                // be deleted (delete button is hidden for builtins) and
                                // the original resurrects as a duplicate next launch.
                                if (orig !== "" && orig !== d.name)
                                    delete d.builtin
                                // In place: a renamed server keeps its rank.
                                App.uploads.saveDestination(d, orig)
                                editSheet.close()
                            }
                        }
                    }
                }
            }
        }
    }
}
