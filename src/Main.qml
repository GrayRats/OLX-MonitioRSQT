import QtQuick
import QtQuick.Controls.Fusion
import QtQuick.Layouts
import QtQuick.Dialogs
import QtQuick.Shapes
import QtCore
import olx_radar

ApplicationWindow {
    id: root
    // never larger than the screen (a 1366×768 laptop must not get a window that sticks out)
    width: Math.min(1280, Screen.desktopAvailableWidth * 0.96)
    height: Math.min(800, Screen.desktopAvailableHeight * 0.92)
    visible: true
    title: qsTr("OLX Radar")

    // ------------------------------------------------ icons (SVG path data from assets/icons/*.svg)
    // Vector, theme-coloured, sharp at any size. `size` is the icon's side in pixels.
    component SvgIcon: Item {
        id: ic
        property string name: ""
        property real size: 18
        property color color: "#cccccc"
        readonly property var spec: name === "" ? null : JSON.parse(Backend.icon(name) || "null")
        implicitWidth: size
        implicitHeight: size
        Shape {
            width: 24
            height: 24
            scale: ic.size / 24
            transformOrigin: Item.TopLeft
            preferredRendererType: Shape.CurveRenderer
            ShapePath {
                strokeColor: ic.color
                strokeWidth: 2
                fillColor: ic.spec && ic.spec.fill ? ic.color : "transparent"
                capStyle: ShapePath.RoundCap
                joinStyle: ShapePath.RoundJoin
                PathSvg { path: ic.spec ? ic.spec.d : "" }
            }
        }
    }

    // One button style for the whole app: 36 px high, 18 px icon, icon + label or icon only (then give `tip`).
    component IconButton: Button {
        id: ib
        property string glyph: ""
        property int iconSize: 18
        property string tip: ""
        property bool danger: false
        readonly property color fg: !enabled ? palette.mid : highlighted ? palette.highlightedText : danger ? "#ff6b6b" : palette.buttonText
        implicitHeight: 36
        implicitWidth: Math.max(36, contentItem.implicitWidth + leftPadding + rightPadding)
        leftPadding: 12
        rightPadding: text === "" ? 12 : 16
        ToolTip.visible: hovered && tip !== ""
        ToolTip.delay: 400
        ToolTip.text: tip
        contentItem: RowLayout {
            spacing: 8
            SvgIcon { visible: ib.glyph !== ""; name: ib.glyph; size: ib.glyphSize; color: ib.fg; Layout.alignment: Qt.AlignVCenter }
            Label { visible: ib.text !== ""; text: ib.text; color: ib.fg; font: ib.font; Layout.alignment: Qt.AlignVCenter }
        }
    }

    component IconTab: TabButton {
        id: it
        property string glyph: ""
        implicitHeight: 46
        contentItem: RowLayout {
            spacing: 8
            Item { Layout.fillWidth: true }
            SvgIcon { name: it.glyph; size: 20; color: it.checked ? it.palette.buttonText : Qt.alpha(it.palette.buttonText, 0.7); Layout.alignment: Qt.AlignVCenter }
            Label { text: it.text; font.bold: it.checked; color: it.checked ? it.palette.buttonText : Qt.alpha(it.palette.buttonText, 0.8); Layout.alignment: Qt.AlignVCenter }
            Item { Layout.fillWidth: true }
        }
    }

    property var appState: ({ bots: [], targets: [], searches: [], domains: [], checking: [], ai: { settings: {}, queued: 0, running: 0, failed: 0, jobs: [] } })
    readonly property var aiState: appState.ai
    property string status: ""
    property bool statusOk: true

    function reload() { root.appState = JSON.parse(Backend.snapshot()) }
    function targetLabel(id) {
        for (const t of appState.targets)
            if (t.id === id)
                return "бот " + t.bot_id + " → чат " + t.chat_id + (t.title ? " (" + t.title + ")" : "")
        return qsTr("— не назначен —")
    }
    function approvedTargets() { return appState.targets.filter(t => t.approved) }

    Connections {
        target: Backend
        function onState_changed() { Qt.callLater(root.reload) }
        function onOp_result(op, ok, message) {
            root.statusOk = ok
            root.status = message
            if (ok && op === "save_search") searchDlg.close()
            if (ok && op === "add_bot") tokenField.text = ""
            if (ok && op === "ai_settings") Qt.callLater(root.aiLoaded)
            if (ok && op === "image_settings") { root.status = qsTr("Настройки изображений сохранены"); Qt.callLater(root.imagesLoaded) }
            if (ok && op === "notify_settings") { root.status = qsTr("Настройки уведомлений сохранены"); Qt.callLater(root.notifyLoaded) }
        }
    }
    // reference data answers (cities / categories) for the search dialog
    signal aiLoaded()
    signal notifyLoaded()
    signal imagesLoaded()
    property var tableWidths: ({})
    property string savedWidths: ""
    function toneColor(t) { return t === "good" ? "#3fbf5a" : t === "info" ? "#5aa9ff" : t === "warn" ? "#e0a030" : t === "bad" ? "#ff6b6b" : palette.text }
    function verdictRu(s) {
        return s >= 90 ? qsTr("Очень выгодное") : s >= 80 ? qsTr("Выгодное") : s >= 60 ? qsTr("Потенциально интересное")
             : s >= 40 ? qsTr("Нейтральное") : s >= 20 ? qsTr("Сомнительное") : qsTr("Высокий риск")
    }
    function costRu(l) { return l === "high" ? qsTr("высокие") : l === "medium" ? qsTr("средние") : qsTr("низкие") }
    function stateRu(s) { return s === "new" ? qsTr("Новый") : s === "used" ? qsTr("Б.У.") : s === "damaged" ? qsTr("Повреждённый") : s === "refurbished" ? qsTr("Восстановленный") : "—" }
    function copyToClipboard(t) { clip.text = t; clip.selectAll(); clip.copy(); root.statusOk = true; root.status = qsTr("Скопировано в буфер обмена") }
    TextEdit { id: clip; visible: false }
    property var cityResults: []
    property bool cityQueried: false
    property var catAll: []
    property bool catBusy: false
    Connections {
        target: Backend
        function onRefs_result(kind, ok, json) {
            if (kind === "cities") {
                root.cityQueried = ok
                root.cityResults = ok ? JSON.parse(json) : []
                if (!ok) { root.statusOk = false; root.status = json }
            } else if (kind === "categories") {
                root.catBusy = false
                root.catAll = ok ? JSON.parse(json) : []
                if (!ok) { root.statusOk = false; root.status = json }
            }
        }
    }
    Component.onCompleted: {
        Backend.start(); reload()
        try { root.tableWidths = JSON.parse(Backend.get_setting("table.widths") || "{}"); root.savedWidths = JSON.stringify(root.tableWidths) } catch (e) { root.tableWidths = ({}) }
        // restore the window size and the tab the user left open
        try {
            const w = JSON.parse(Backend.get_setting("ui.window") || "{}")
            if (w.w >= 900 && w.h >= 560) { width = Math.min(w.w, Screen.desktopAvailableWidth); height = Math.min(w.h, Screen.desktopAvailableHeight) }
            if (w.tab >= 0 && w.tab < 5) tabs.currentIndex = w.tab
        } catch (e) { }
    }
    onClosing: Backend.set_setting("ui.window", JSON.stringify({ w: width, h: height, tab: tabs.currentIndex }))

    header: TabBar {
        id: tabs
        IconTab { glyph: "search"; text: qsTr("Поиски") }
        IconTab { glyph: "list"; text: qsTr("Найденные объявления") }
        IconTab { glyph: "sparkle"; text: qsTr("AI-анализ") }
        IconTab { glyph: "send"; text: qsTr("Telegram (боты и чаты)") }
        IconTab { glyph: "sliders"; text: qsTr("Настройки") }
    }

    // what the app is busy with right now: operations, polling OLX, AI analysis
    readonly property int checkingCount: appState.checking ? appState.checking.length : 0
    readonly property bool working: Backend.busy > 0 || aiState.running > 0 || checkingCount > 0
    readonly property string workText: {
        const parts = []
        if (checkingCount > 0) parts.push(qsTr("проверка поисков: ") + checkingCount)
        if (aiState.running > 0 || aiState.queued > 0) parts.push(qsTr("AI-анализ: в работе ") + aiState.running + qsTr(", в очереди ") + aiState.queued)
        if (Backend.busy > 0 && parts.length === 0) parts.push(qsTr("выполняется операция…"))
        return parts.join("  ·  ")
    }
    footer: Pane {
        padding: 6
        RowLayout {
            anchors.fill: parent
            BusyIndicator { running: root.working; visible: root.working; implicitWidth: 22; implicitHeight: 22 }
            Label { visible: root.working; text: root.workText; opacity: 0.8 }
            Label {
                Layout.fillWidth: true
                horizontalAlignment: Text.AlignRight
                text: root.status
                color: root.statusOk ? palette.windowText : "#ff6b6b"
                elide: Text.ElideRight
            }
        }
    }

    StackLayout {
        anchors.fill: parent
        currentIndex: tabs.currentIndex

        // ------------------------------------------------ searches
        ColumnLayout {
            anchors.margins: 12
            RowLayout {
                Layout.margins: 12
                IconButton { glyph: "plus"; highlighted: true; text: qsTr("Новый поиск"); onClicked: searchDlg.openNew() }
                Label { text: qsTr("Поддерживаются: ") + appState.domains.join(", "); opacity: 0.6 }
            }
            ListView {
                id: searchList
                Layout.fillWidth: true
                Layout.fillHeight: true
                Layout.margins: 12
                clip: true
                spacing: 8
                model: appState.searches
                delegate: Frame {
                    width: searchList.width
                    required property var modelData
                    ColumnLayout {
                        anchors.fill: parent
                        RowLayout {
                            Label { text: "#" + modelData.id + "  " + modelData.name; font.bold: true; font.pixelSize: 16 }
                            Label {
                                text: modelData.active ? qsTr("▶ активен") : qsTr("⏸ пауза")
                                color: modelData.active ? "#3fbf5a" : "#999"
                            }
                            Label { visible: root.appState.checking.indexOf(modelData.id) >= 0; text: qsTr("⟳ проверяется…"); color: "#5aa9ff" }
                            Item { Layout.fillWidth: true }
                            IconButton { glyph: "refresh"; text: qsTr("Проверить"); onClicked: Backend.run_search(String(modelData.id)) }
                            IconButton { glyph: modelData.active ? "pause" : "play";
                                text: modelData.active ? qsTr("Пауза") : qsTr("Старт")
                                onClicked: Backend.set_search_active(String(modelData.id), !modelData.active)
                            }
                            IconButton { glyph: "edit"; text: qsTr("Править"); onClicked: searchDlg.openEdit(modelData) }
                            IconButton { glyph: "trash"; danger: true; text: qsTr("Удалить"); onClicked: Backend.delete_search(String(modelData.id)) }
                        }
                        Label {
                            Layout.fillWidth: true
                            wrapMode: Text.Wrap
                            text: modelData.domain + " · «" + modelData.query + "»"
                                + (modelData.min_price !== null ? " · от " + modelData.min_price : "")
                                + (modelData.max_price !== null ? " · до " + modelData.max_price : "")
                                + (modelData.city_name ? " · " + modelData.city_name + (modelData.distance ? " +" + modelData.distance + " км" : "") : "")
                                + " · каждые " + Math.round(modelData.interval_s / 60) + " мин"
                        }
                        Label {
                            text: qsTr("Получатель: ") + root.targetLabel(modelData.target_id)
                                + qsTr(" · в базе: ") + modelData.total_listings
                                + (modelData.seeded_at ? "" : qsTr(" · ожидает первого прогона"))
                            opacity: 0.7
                        }
                        Label {
                            visible: !!modelData.last_error
                            Layout.fillWidth: true
                            wrapMode: Text.Wrap
                            color: "#d33"
                            text: "⚠ " + modelData.last_error
                        }
                    }
                }
                Label {
                    anchors.centerIn: parent
                    visible: appState.searches.length === 0
                    text: qsTr("Поисков пока нет")
                    opacity: 0.5
                }
            }
        }

        // ------------------------------------------------ listings table
        ColumnLayout {
            id: listingsTab
            spacing: 6
            readonly property var defaultWidths: ({ title: 280, price: 110, state: 110, exchange: 100, ai: 60, verdict: 170, description: 260, risks: 220, hidden_costs: 140, city: 130, date: 130, price_history: 170, source: 90 })
            readonly property var verdictKeys: [null, "very_good", "good", "interesting", "neutral", "doubtful", "high_risk"]
            property var cols: JSON.parse(lm.columns_json)
            onVisibleChanged: if (visible) lm.refresh()

            ListingsModel { id: lm }

            Connections { target: Backend; function onState_changed() { Qt.callLater(lm.refresh) } }
            Connections { target: lm; function onColumns_changed() { Qt.callLater(table.forceLayout) } }
            Connections { target: lm; function onExport_done(ok, message) { root.statusOk = ok; root.status = message } }

            function colWidth(i) {
                const k = cols[i] ? cols[i].key : ""
                return root.tableWidths[k] || defaultWidths[k] || 120
            }
            function setColWidth(key, w) {
                const m = Object.assign({}, root.tableWidths)
                m[key] = Math.max(50, Math.round(w))
                root.tableWidths = m
                table.forceLayout()
            }
            function num(t) { const v = parseFloat(t.replace(",", ".")); return isNaN(v) ? null : v }
            function applyNow() {
                lm.apply_filter(JSON.stringify({
                    text: textF.text,
                    search_id: searchBox.currentIndex > 0 ? root.appState.searches[searchBox.currentIndex - 1].id : null,
                    min_ai: [null, 60, 70, 80, 90][minAiBox.currentIndex],
                    verdict: verdictKeys[verdictBox.currentIndex],
                    only_analyzed: analyzedBox.checked,
                    only_rated: ratedBox.checked,
                    state: [null, "new", "used"][stateBox.currentIndex],
                    exchange_only: exchOnlyBox.checked,
                    high_cost_risk: riskBox.checked,
                    favorites_only: favBox.checked,
                    min_price: num(minP.text), max_price: num(maxP.text)
                }))
            }
            function resetFilters() {
                textF.text = ""; searchBox.currentIndex = 0; minAiBox.currentIndex = 0; verdictBox.currentIndex = 0
                analyzedBox.checked = false; ratedBox.checked = false; stateBox.currentIndex = 0
                exchOnlyBox.checked = false; riskBox.checked = false; favBox.checked = false; minP.text = ""; maxP.text = ""
                applyNow()
            }
            function selectedKeys() {
                const rows = {}
                for (const i of sel.selectedIndexes) rows[i.row] = true
                return Object.keys(rows).map(r => lm.row_key(parseInt(r))).filter(k => k !== "")
            }
            Timer { id: debounce; interval: 300; onTriggered: listingsTab.applyNow() }

            Flow {
                Layout.fillWidth: true
                Layout.margins: 8
                spacing: 8
                ComboBox { implicitHeight: 36; id: searchBox; implicitWidth: 170; model: [qsTr("Все поиски")].concat(root.appState.searches.map(s => "#" + s.id + " " + s.name)); onActivated: listingsTab.applyNow() }
                TextField { implicitHeight: 36; id: textF; implicitWidth: 260; placeholderText: qsTr("Поиск по названию, описанию, городу"); onTextChanged: debounce.restart() }
                ComboBox { implicitHeight: 36; id: minAiBox; implicitWidth: 120; model: [qsTr("AI: любой"), qsTr("AI от 60"), qsTr("AI от 70"), qsTr("AI от 80"), qsTr("AI от 90")]; onActivated: listingsTab.applyNow() }
                ComboBox { implicitHeight: 36; id: verdictBox; implicitWidth: 210; model: [qsTr("Любой вердикт"), qsTr("Очень выгодное"), qsTr("Выгодное"), qsTr("Потенциально интересное"), qsTr("Нейтральное"), qsTr("Сомнительное"), qsTr("Высокий риск")]; onActivated: listingsTab.applyNow() }
                ComboBox { implicitHeight: 36; id: stateBox; implicitWidth: 150; model: [qsTr("Новые и Б.У."), qsTr("Только новые"), qsTr("Только Б.У.")]; onActivated: listingsTab.applyNow() }
                CheckBox { id: analyzedBox; text: qsTr("Только оценённые"); onToggled: listingsTab.applyNow() }
                CheckBox { id: ratedBox; text: qsTr("Показывать только рейтинговые объявления (AI ≥ 80)"); onToggled: listingsTab.applyNow() }
                CheckBox { id: exchOnlyBox; text: qsTr("Возможен обмен"); onToggled: listingsTab.applyNow() }
                CheckBox { id: riskBox; text: qsTr("Высокий риск затрат"); onToggled: listingsTab.applyNow() }
                CheckBox { id: favBox; text: qsTr("Только избранные"); onToggled: listingsTab.applyNow() }
                TextField { implicitHeight: 36; id: minP; implicitWidth: 100; placeholderText: qsTr("цена от"); onTextChanged: debounce.restart() }
                TextField { implicitHeight: 36; id: maxP; implicitWidth: 100; placeholderText: qsTr("цена до"); onTextChanged: debounce.restart() }
                IconButton { glyph: "undo"; text: qsTr("Сбросить"); onClicked: listingsTab.resetFilters() }
                IconButton { glyph: "columns"; text: qsTr("Столбцы…"); onClicked: colDlg.openIt() }
                IconButton { glyph: "download"; text: qsTr("Экспорт…"); onClicked: exportDlg.openIt() }
            }

            Label {
                Layout.leftMargin: 8
                text: qsTr("Всего объявлений: ") + lm.total + "   ·   " + qsTr("Оценено AI: ") + lm.analyzed + "   ·   "
                    + qsTr("Шорт-лист (AI ≥ 80): ") + lm.shortlist + "   ·   " + qsTr("Высокий риск затрат: ") + lm.high_risk
                font.bold: true
            }

            // Own header: Qt 6.12's HorizontalHeaderView crashed with a dynamic model here.
            Item {
                id: header
                Layout.fillWidth: true
                implicitHeight: 32
                clip: true
                Row {
                    x: -table.contentX
                    spacing: table.columnSpacing
                    Repeater {
                        model: listingsTab.cols.length
                        delegate: Rectangle {
                            id: hcell
                            required property int index
                            readonly property var col: listingsTab.cols[index]
                            width: listingsTab.colWidth(index)
                            height: 32
                            color: palette.button
                            border.color: palette.mid
                            RowLayout {
                                anchors.fill: parent
                                anchors.leftMargin: 6
                                anchors.rightMargin: 10
                                Label { Layout.fillWidth: true; text: hcell.col ? hcell.col.label : ""; font.bold: true; elide: Text.ElideRight }
                                Label { visible: hcell.col && lm.sort_key === hcell.col.key; text: lm.sort_desc ? "▼" : "▲" }
                            }
                            TapHandler { onTapped: if (hcell.col) lm.set_sort(hcell.col.key) }
                            // drag the right edge to resize the column
                            MouseArea {
                                anchors.right: parent.right
                                width: 8
                                height: parent.height
                                cursorShape: Qt.SplitHCursor
                                property real startX: 0
                                property real startW: 0
                                onPressed: function (m) { startX = mapToItem(null, m.x, 0).x; startW = hcell.width }
                                onPositionChanged: function (m) {
                                    if (pressed && hcell.col) listingsTab.setColWidth(hcell.col.key, startW + mapToItem(null, m.x, 0).x - startX)
                                }
                            }
                        }
                    }
                }
            }

            TableView {
                id: table
                Layout.fillWidth: true
                Layout.fillHeight: true
                clip: true
                model: lm
                columnSpacing: 1
                rowSpacing: 1
                boundsBehavior: Flickable.StopAtBounds
                selectionBehavior: TableView.SelectRows
                selectionMode: TableView.ExtendedSelection
                selectionModel: ItemSelectionModel { id: sel }
                columnWidthProvider: function (c) { return listingsTab.colWidth(c) }
                ScrollBar.vertical: ScrollBar {}
                ScrollBar.horizontal: ScrollBar {}

                delegate: Rectangle {
                    id: cellRoot
                    required property string display
                    required property string tooltip
                    required property string tone
                    required property string key
                    required property bool selected
                    required property int row
                    required property int column
                    readonly property string colKey: listingsTab.cols[column] ? listingsTab.cols[column].key : ""
                    implicitWidth: 120
                    implicitHeight: 30
                    color: selected ? palette.highlight : (row % 2 ? palette.alternateBase : palette.base)
                    Text {
                        anchors.fill: parent
                        anchors.margins: 6
                        verticalAlignment: Text.AlignVCenter
                        elide: Text.ElideRight
                        text: cellRoot.display
                        color: cellRoot.selected ? palette.highlightedText : root.toneColor(cellRoot.tone)
                        font.bold: cellRoot.tone !== "" && (cellRoot.colKey === "ai" || cellRoot.colKey === "verdict")
                    }
                    HoverHandler { id: hover }
                    ToolTip.visible: hover.hovered && cellRoot.tooltip !== ""
                    ToolTip.delay: 400
                    ToolTip.text: cellRoot.tooltip
                    TapHandler { acceptedButtons: Qt.LeftButton; onDoubleTapped: card.openFor(lm.row_key(cellRoot.row)) }
                    TapHandler {
                        acceptedButtons: Qt.RightButton
                        onTapped: {
                            if (!sel.isRowSelected(cellRoot.row)) {
                                sel.clearSelection()
                                sel.select(table.index(cellRoot.row, 0), ItemSelectionModel.Select | ItemSelectionModel.Rows)
                            }
                            ctxMenu.popup()
                        }
                    }
                }

                Label {
                    anchors.centerIn: parent
                    visible: lm.total === 0
                    opacity: 0.55
                    text: qsTr("Объявлений нет: появятся после первого прогона поисков или смените фильтры")
                }
            }

            Shortcut { sequences: [StandardKey.Copy]; enabled: listingsTab.visible; onActivated: ctxMenu.copyInfo() }

            Menu {
                id: ctxMenu
                function copyInfo() { const k = listingsTab.selectedKeys(); if (k.length) root.copyToClipboard(lm.copy_text(JSON.stringify(k))) }
                MenuItem { text: qsTr("Открыть карточку"); onTriggered: { const k = listingsTab.selectedKeys(); if (k.length) card.openFor(k[0]) } }
                MenuItem { text: qsTr("В избранное / убрать из избранного"); onTriggered: Backend.toggle_favorite(JSON.stringify(listingsTab.selectedKeys())) }
                MenuItem { text: qsTr("Анализировать с помощью AI"); onTriggered: Backend.analyze_keys(JSON.stringify(listingsTab.selectedKeys())) }
                MenuItem { text: qsTr("Открыть в браузере"); onTriggered: JSON.parse(lm.urls(JSON.stringify(listingsTab.selectedKeys().slice(0, 10)))).forEach(u => Qt.openUrlExternally(u)) }
                MenuItem { text: qsTr("Копировать информацию"); onTriggered: ctxMenu.copyInfo() }
                MenuItem { text: qsTr("Копировать ссылку"); onTriggered: root.copyToClipboard(JSON.parse(lm.urls(JSON.stringify(listingsTab.selectedKeys()))).join("\n")) }
            }

            // remember column widths (changed by dragging the header edges)
            Timer {
                interval: 2500; repeat: true; running: listingsTab.visible
                onTriggered: {
                    const str = JSON.stringify(root.tableWidths)
                    if (str !== root.savedWidths) { root.savedWidths = str; Backend.set_setting("table.widths", str) }
                }
            }
        }

        // ------------------------------------------------ AI analysis
        ScrollView {
            id: aiScroll
            contentWidth: availableWidth
            clip: true

            ColumnLayout {
                id: aiTab
                width: aiScroll.availableWidth
                spacing: 12

                readonly property var providerKeys: ["mcp", "openai", "ollama"]
                function load() {
                    const s = root.aiState.settings || {}
                    enabledSw.checked = !!s.enabled
                    provBox.currentIndex = Math.max(0, providerKeys.indexOf(s.provider))
                    modelF.text = s.model || ""; endpointF.text = s.endpoint || ""
                    cmdF.text = s.mcp_command || ""; toolF.text = s.mcp_tool || "analyze_listing"
                    keyEnvF.text = s.api_key_env || ""
                    tokSb.value = s.max_tokens || 2048; thinkCb.checked = !!s.disable_thinking
                    parSb.value = s.max_parallel || 2; rpmSb.value = s.requests_per_minute || 20; toSb.value = s.timeout_s || 90
                    dropCb.checked = s.analyze_on_price_drop !== false
                }
                function collect() {
                    return JSON.stringify({
                        enabled: enabledSw.checked, provider: providerKeys[provBox.currentIndex], model: modelF.text,
                        endpoint: endpointF.text, mcp_command: cmdF.text, mcp_tool: toolF.text, api_key_env: keyEnvF.text,
                        max_tokens: tokSb.value, disable_thinking: thinkCb.checked, max_parallel: parSb.value, requests_per_minute: rpmSb.value, timeout_s: toSb.value, analyze_on_price_drop: dropCb.checked
                    })
                }
                Component.onCompleted: load()
                Connections { target: root; function onAiLoaded() { aiTab.load() } }

                GroupBox {
                    title: qsTr("Подключение к модели")
                    Layout.fillWidth: true
                    Layout.margins: 12
                    GridLayout {
                        anchors.fill: parent
                        columns: 2
                        columnSpacing: 12
                        rowSpacing: 8

                        Label { text: qsTr("AI-анализ") }
                        Switch { id: enabledSw; text: checked ? qsTr("включён") : qsTr("выключен (мониторинг работает без него)") }
                        Label { text: qsTr("Провайдер") }
                        ComboBox { implicitHeight: 36; id: provBox; Layout.fillWidth: true; model: [qsTr("MCP-сервер"), qsTr("OpenAI-совместимый API"), qsTr("Ollama")] }
                        Label { text: provBox.currentIndex === 0 ? qsTr("Адрес MCP (HTTP)") : provBox.currentIndex === 1 ? qsTr("URL API (…/v1)") : qsTr("URL Ollama") }
                        TextField { implicitHeight: 36; id: endpointF; Layout.fillWidth: true; placeholderText: provBox.currentIndex === 0 ? "http://127.0.0.1:8000/mcp" : provBox.currentIndex === 1 ? "http://127.0.0.1:1234/v1" : "http://127.0.0.1:11434" }
                        Label { text: qsTr("Модель"); opacity: provBox.currentIndex === 0 ? 0.6 : 1 }
                        TextField { implicitHeight: 36; id: modelF; Layout.fillWidth: true; placeholderText: provBox.currentIndex === 0 ? qsTr("(необязательно, только подпись)") : qsTr("название модели") }
                        Label { text: qsTr("Команда MCP (stdio)"); visible: provBox.currentIndex === 0 }
                        TextField { implicitHeight: 36; id: cmdF; Layout.fillWidth: true; visible: provBox.currentIndex === 0; placeholderText: qsTr("например: npx -y my-mcp-server (вместо адреса)") }
                        Label { text: qsTr("Инструмент MCP"); visible: provBox.currentIndex === 0 }
                        TextField { implicitHeight: 36; id: toolF; Layout.fillWidth: true; visible: provBox.currentIndex === 0 }
                        Label { text: qsTr("Переменная с API-ключом"); visible: provBox.currentIndex === 1 }
                        TextField { implicitHeight: 36; id: keyEnvF; Layout.fillWidth: true; visible: provBox.currentIndex === 1; placeholderText: qsTr("имя переменной окружения, например OPENAI_API_KEY (сам ключ не хранится)") }
                        Label { text: qsTr("Макс. токенов ответа") }
                        SpinBox { implicitHeight: 36; id: tokSb; from: 256; to: 32768; stepSize: 256; value: 2048; editable: true }
                        Label { text: qsTr("Режим размышлений"); visible: provBox.currentIndex !== 0 }
                        CheckBox { id: thinkCb; visible: provBox.currentIndex !== 0; text: qsTr("отключить (для моделей с thinking, например Qwen3)") }
                        Label { text: qsTr("Параллельных задач") }
                        SpinBox { implicitHeight: 36; id: parSb; from: 1; to: 8; value: 2; editable: true }
                        Label { text: qsTr("Запросов в минуту") }
                        SpinBox { implicitHeight: 36; id: rpmSb; from: 1; to: 600; value: 20; editable: true }
                        Label { text: qsTr("Тайм-аут, сек") }
                        SpinBox { implicitHeight: 36; id: toSb; from: 10; to: 600; value: 90; editable: true }
                        Label { text: qsTr("При снижении цены") }
                        CheckBox { id: dropCb; checked: true; text: qsTr("анализировать повторно") }

                        Item { Layout.preferredHeight: 1 }
                        RowLayout {
                            IconButton { highlighted: true; glyph: "save"; text: qsTr("Сохранить"); onClicked: Backend.save_ai_settings(aiTab.collect()) }
                            IconButton { glyph: "check"; text: qsTr("Проверить подключение"); onClicked: { Backend.save_ai_settings(aiTab.collect()); Backend.test_ai() } }
                        }
                    }
                }

                GroupBox {
                    title: qsTr("Очередь и ошибки")
                    Layout.fillWidth: true
                    Layout.margins: 12
            ColumnLayout {
                id: queueView
                Layout.fillWidth: true

                Label {
                    font.bold: true
                    text: qsTr("Очередь анализа: в очереди ") + root.aiState.queued
                          + qsTr(", в работе ") + root.aiState.running
                          + qsTr(", с ошибкой ") + root.aiState.failed
                }

                ListView {
                    Layout.fillWidth: true
                    Layout.preferredHeight: root.aiState.jobs.length === 0 ? 0 : Math.min(180, root.aiState.jobs.length * 26)
                    visible: root.aiState.jobs.length > 0
                    clip: true
                    spacing: 2
                    model: root.aiState.jobs
                    ScrollBar.vertical: ScrollBar {}
                    delegate: RowLayout {
                        required property var modelData
                        width: ListView.view.width
                        Label {
                            Layout.preferredWidth: 90
                            text: modelData.status === "running" ? qsTr("▶ в работе")
                                : modelData.status === "failed" ? qsTr("✖ ошибка")
                                : qsTr("⏳ ожидает")
                            color: modelData.status === "failed" ? "#ff6b6b" : palette.text
                        }
                        Label {
                            Layout.fillWidth: true
                            elide: Text.ElideRight
                            text: (modelData.title ? modelData.title : (modelData.domain + " #" + modelData.listing_id))
                                  + (modelData.error ? "  —  " + modelData.error : "")
                        }
                        Label {
                            opacity: 0.6
                            text: "×" + modelData.attempts
                        }
                    }
                }

                Label {
                    opacity: 0.6
                    visible: root.aiState.jobs.length === 0
                    text: qsTr("Очередь пуста")
                }

                RowLayout {
                    IconButton { glyph: "refresh";
                        text: qsTr("Повторить ошибочные")
                        enabled: root.aiState.failed > 0
                        onClicked: Backend.ai_retry_failed()
                    }
                    IconButton { glyph: "trash"; danger: true;
                        text: qsTr("Очистить ошибки")
                        enabled: root.aiState.failed > 0
                        onClicked: Backend.ai_clear_failed()
                    }
                }
            }
                }
            }
        }

        // ------------------------------------------------ telegram
        ScrollView {
            id: tgScroll
            contentWidth: availableWidth
            ColumnLayout {
                width: tgScroll.availableWidth
                spacing: 12
                anchors.margins: 12

                GroupBox {
                    title: qsTr("Боты (нужен токен от @BotFather; ID бота определяется по токену)")
                    Layout.fillWidth: true
                    Layout.margins: 12
                    ColumnLayout {
                        anchors.fill: parent
                        RowLayout {
                            TextField {
                                implicitHeight: 36
                                id: tokenField
                                Layout.fillWidth: true
                                echoMode: TextInput.Password
                                placeholderText: "123456789:AA…"
                            }
                            IconButton { highlighted: true; glyph: "plus"; text: qsTr("Добавить бота"); enabled: tokenField.text.length > 10; onClicked: Backend.add_bot(tokenField.text) }
                        }
                        Repeater {
                            model: appState.bots
                            delegate: RowLayout {
                                required property var modelData
                                Layout.fillWidth: true
                                Label {
                                    Layout.fillWidth: true
                                    text: "ID " + modelData.id + " · " + modelData.name + (modelData.username ? " (@" + modelData.username + ")" : "")
                                }
                                Switch {
                                    checked: modelData.enabled
                                    text: qsTr("приём команд")
                                    onToggled: Backend.set_bot_enabled(String(modelData.id), checked)
                                }
                                IconButton { glyph: "trash"; danger: true; text: qsTr("Удалить"); onClicked: Backend.delete_bot(String(modelData.id)) }
                            }
                        }
                    }
                }

                GroupBox {
                    id: notifyBox
                    title: qsTr("Какие уведомления слать в Telegram")
                    Layout.fillWidth: true
                    Layout.margins: 12

                    function load() {
                        var n = root.appState.notify || ({})
                        newCb.checked = n.new_listing !== false
                        notifyDropCb.checked = n.price_drop !== false
                        reCb.checked = n.reappeared !== false
                        goodCb.checked = n.ai_good !== false
                        goodSb.value = n.good_min_score || 80
                        riskCb.checked = n.ai_risk !== false
                        riskSb.value = n.risk_below_score !== undefined ? n.risk_below_score : 20
                    }

                    Component.onCompleted: load()

                    Connections {
                        target: root
                        function onNotifyLoaded() {
                            notifyBox.load()
                        }
                    }

                    ColumnLayout {
                        anchors.fill: parent
                        spacing: 6

                        CheckBox {
                            id: newCb
                            text: qsTr("Новые объявления")
                        }

                        CheckBox {
                            id: notifyDropCb
                            text: qsTr("Снижение цены")
                        }

                        CheckBox {
                            id: reCb
                            text: qsTr("Повторное появление объявления в выдаче")
                        }

                        RowLayout {
                            CheckBox {
                                id: goodCb
                                text: qsTr("AI-оценка не ниже")
                            }
                            SpinBox {
                                implicitHeight: 36
                                id: goodSb
                                from: 1
                                to: 100
                                editable: true
                                enabled: goodCb.checked
                            }
                        }

                        RowLayout {
                            CheckBox {
                                id: riskCb
                                text: qsTr("Высокий риск: AI-оценка ниже")
                            }
                            SpinBox {
                                implicitHeight: 36
                                id: riskSb
                                from: 0
                                to: 99
                                editable: true
                                enabled: riskCb.checked
                            }
                            Label {
                                text: qsTr("или высокие скрытые затраты")
                                opacity: 0.7
                            }
                        }

                        IconButton { glyph: "save";
                            text: qsTr("Сохранить")
                            onClicked: Backend.save_notify_settings(JSON.stringify({
                                new_listing: newCb.checked,
                                price_drop: notifyDropCb.checked,
                                reappeared: reCb.checked,
                                ai_good: goodCb.checked,
                                good_min_score: goodSb.value,
                                ai_risk: riskCb.checked,
                                risk_below_score: riskSb.value
                            }))
                        }
                    }
                }

                GroupBox {
                    title: qsTr("Чаты (куда слать уведомления)")
                    Layout.fillWidth: true
                    Layout.margins: 12
                    ColumnLayout {
                        anchors.fill: parent
                        Label {
                            Layout.fillWidth: true
                            wrapMode: Text.Wrap
                            opacity: 0.7
                            text: qsTr("Напишите боту /start — чат появится здесь как «ожидает», подтвердите его. Бот принимает команды только от подтверждённых чатов. Либо добавьте Chat ID вручную.")
                        }
                        RowLayout {
                            ComboBox { implicitHeight: 36; id: botBox; model: appState.bots; textRole: "name"; valueRole: "id"; implicitWidth: 200 }
                            TextField { implicitHeight: 36; id: chatIdField; placeholderText: "Chat ID (напр. 123456 или -100…)"; Layout.fillWidth: true }
                            IconButton { glyph: "plus";
                                text: qsTr("Добавить чат")
                                enabled: botBox.currentIndex >= 0 && chatIdField.text.length > 0
                                onClicked: { Backend.add_chat(String(botBox.currentValue), chatIdField.text); chatIdField.text = "" }
                            }
                        }
                        Repeater {
                            model: appState.targets
                            delegate: RowLayout {
                                required property var modelData
                                Layout.fillWidth: true
                                Label {
                                    Layout.fillWidth: true
                                    text: "бот " + modelData.bot_id + " → чат " + modelData.chat_id + (modelData.title ? " · " + modelData.title : "")
                                }
                                Label { text: modelData.approved ? qsTr("✔ подтверждён") : qsTr("⏳ ожидает"); color: modelData.approved ? "#2a9d3f" : "#c80" }
                                IconButton { highlighted: true; glyph: "check"; visible: !modelData.approved; text: qsTr("Подтвердить"); onClicked: Backend.approve_target(String(modelData.id), true) }
                                IconButton { glyph: "send"; visible: modelData.approved; text: qsTr("Тест"); onClicked: Backend.test_target(String(modelData.id)) }
                                IconButton { glyph: "trash"; danger: true; text: qsTr("Удалить"); onClicked: Backend.delete_target(String(modelData.id)) }
                            }
                        }
                    }
                }
            }
        }

        // ------------------------------------------------ settings
        ScrollView {
            id: settingsScroll
            contentWidth: availableWidth
            clip: true

            ColumnLayout {
                id: settingsTab
                width: settingsScroll.availableWidth
                spacing: 12

                property var info: ({})

                readonly property var scales: [0.75, 1.0, 1.25, 1.5, 1.75, 2.0]

                function load() {
                    info = JSON.parse(Backend.app_info());
                    var cur = parseFloat(Backend.get_setting("ui.scale"));
                    var idx = scales.indexOf(cur);
                    scaleBox.currentIndex = idx >= 0 ? idx : 1;
                }

                Component.onCompleted: load()

                GroupBox {
                    title: qsTr("Внешний вид");
                    Layout.fillWidth: true;
                    Layout.margins: 12

                    ColumnLayout {
                        anchors.fill: parent;
                        spacing: 8

                        RowLayout {
                            Label { text: qsTr("Масштаб интерфейса") }
                            ComboBox {
                                implicitHeight: 36
                                id: scaleBox
                                model: ["75%", "100%", "125%", "150%", "175%", "200%"]
                            }
                            IconButton { glyph: "save";
                                text: qsTr("Сохранить");
                                onClicked: {
                                    Backend.set_setting("ui.scale", String(settingsTab.scales[scaleBox.currentIndex]));
                                    root.statusOk = true;
                                    root.status = qsTr("Масштаб сохранён: он применится после перезапуска приложения")
                                }
                            }
                        }

                        Label {
                            opacity: 0.7;
                            wrapMode: Text.Wrap;
                            Layout.fillWidth: true;
                            text: qsTr("Масштаб применяется при следующем запуске. Если задана переменная окружения QT_SCALE_FACTOR, она имеет приоритет.")
                        }
                    }
                }

                GroupBox {
                    title: qsTr("Таблица объявлений");
                    Layout.fillWidth: true;
                    Layout.margins: 12

                    ColumnLayout {
                        anchors.fill: parent;
                        spacing: 8

                        Label {
                            opacity: 0.7;
                            wrapMode: Text.Wrap;
                            Layout.fillWidth: true;
                            text: qsTr("Порядок и видимость столбцов, их ширина и сортировка запоминаются автоматически.")
                        }
                        IconButton { glyph: "undo";
                            text: qsTr("Сбросить настройки таблицы");
                            onClicked: {
                                lm.reset_layout();
                                root.tableWidths = ({});
                                root.savedWidths = "{}";
                                root.statusOk = true;
                                root.status = qsTr("Настройки таблицы сброшены")
                            }
                        }
                    }
                }

                GroupBox {
                    id: imagesBox
                    title: qsTr("Изображения объявлений")
                    Layout.fillWidth: true
                    Layout.margins: 12

                    function load() {
                        var s = root.appState.images || ({})
                        imgCardCb.checked = s.card !== false
                        imgTgCb.checked = s.telegram === true
                    }

                    Component.onCompleted: load()

                    Connections {
                        target: root
                        function onImagesLoaded() {
                            imagesBox.load()
                        }
                    }

                    ColumnLayout {
                        anchors.fill: parent
                        spacing: 8

                        CheckBox {
                            id: imgCardCb
                            text: qsTr("Показывать изображения в карточке объявления (первое и второе)")
                        }

                        CheckBox {
                            id: imgTgCb
                            text: qsTr("Прикреплять изображения (до двух) к уведомлениям Telegram")
                        }

                        Label {
                            Layout.fillWidth: true
                            wrapMode: Text.Wrap
                            opacity: 0.7
                            text: qsTr("Изображения не скачиваются и не сохраняются на диск: карточка загружает их напрямую по ссылке, а в Telegram отправляется только ссылка (картинку загружает сам Telegram). Если картинка недоступна, карточка и уведомление работают без неё. Настройка не влияет на сбор объявлений.")
                        }

                        IconButton { glyph: "save";
                            text: qsTr("Сохранить")
                            onClicked: Backend.save_image_settings(JSON.stringify({ card: imgCardCb.checked, telegram: imgTgCb.checked }))
                        }
                    }
                }

                GroupBox {
                    title: qsTr("О программе");
                    Layout.fillWidth: true;
                    Layout.margins: 12

                    ColumnLayout {
                        anchors.fill: parent;
                        spacing: 4

                        Label {
                            Layout.fillWidth: true;
                            wrapMode: Text.Wrap;
                            text: qsTr("OLX Radar ") + (settingsTab.info.version || "")
                        }
                        Label {
                            Layout.fillWidth: true;
                            wrapMode: Text.Wrap;
                            text: qsTr("Данные и база: ") + (settingsTab.info.data_dir || "")
                        }
                        Label {
                            Layout.fillWidth: true;
                            wrapMode: Text.Wrap;
                            text: qsTr("Интерфейс: русский")
                        }
                        Label {
                            opacity: 0.7;
                            Layout.fillWidth: true;
                            wrapMode: Text.Wrap;
                            text: qsTr("Идеи и алгоритмы из открытых проектов MIT перечислены в файле NOTICE.")
                        }
                    }
                }
            }
        }
    }

    // ------------------------------------------------ add / edit dialog
    Dialog {
        id: searchDlg
        title: editId > 0 ? qsTr("Правка поиска #") + editId : qsTr("Новый поиск")
        modal: true
        parent: Overlay.overlay
        anchors.centerIn: parent
        width: Math.min(640, root.width - 40)
        height: Math.min(640, root.height - 40)

        property int editId: 0
        property var selCities: []     // [{id, name}]
        property var selCats: []       // [{id, name}]
        property var region: null      // {id, name} | null
        readonly property var sortKeys: ["newest", "price_asc", "price_desc", "relevance"]

        function domainChanged() { selCities = []; selCats = []; region = null; root.cityResults = []; root.cityQueried = false; root.catAll = [] }
        function openNew() {
            editId = 0
            nameF.text = ""; queryF.text = ""; minF.text = ""; maxF.text = ""
            distF.text = ""; exclF.text = ""; intF.value = 5; cityQ.text = ""
            domBox.currentIndex = Math.max(0, appState.domains.indexOf("olx.pl"))
            sortBox.currentIndex = 0; dropsBox.checked = true
            newBox.checked = false; usedBox.checked = false
            sellerBox.currentIndex = 0; exchBox.currentIndex = 0; pubBox.currentIndex = 0
            selCities = []; selCats = []; region = null; root.cityResults = []; root.cityQueried = false; root.catAll = []
            tgtBox.currentIndex = approvedTargets().length > 0 ? 1 : 0
            open()
        }
        function openEdit(s) {
            editId = s.id
            const f = s.filters || {}
            nameF.text = s.name; queryF.text = s.query
            minF.text = s.min_price === null ? "" : String(s.min_price)
            maxF.text = s.max_price === null ? "" : String(s.max_price)
            distF.text = s.distance ? String(s.distance) : ""
            exclF.text = s.exclude; intF.value = Math.round(s.interval_s / 60); cityQ.text = ""
            domBox.currentIndex = Math.max(0, appState.domains.indexOf(s.domain))
            sortBox.currentIndex = Math.max(0, sortKeys.indexOf(s.sort))
            dropsBox.checked = s.notify_drops
            const st = f.states || []
            newBox.checked = st.indexOf("new") >= 0; usedBox.checked = st.indexOf("used") >= 0
            sellerBox.currentIndex = f.seller === "private" ? 1 : (f.seller === "business" ? 2 : 0)
            exchBox.currentIndex = f.exchange === true ? 1 : (f.exchange === false ? 2 : 0)
            pubBox.currentIndex = Math.max(0, [0, 24, 168, 720].indexOf(f.published_within_h || 0))
            selCities = (f.cities && f.cities.length) ? f.cities : (s.city_id ? [{ id: s.city_id, name: s.city_name }] : [])
            selCats = (f.categories && f.categories.length) ? f.categories : (s.category_id ? [{ id: s.category_id, name: "#" + s.category_id }] : [])
            region = f.region_id ? { id: f.region_id, name: f.region_name || ("#" + f.region_id) } : null
            root.cityResults = []; root.cityQueried = false; root.catAll = []
            let i = 0
            approvedTargets().forEach((t, k) => { if (t.id === s.target_id) i = k + 1 })
            tgtBox.currentIndex = i
            open()
        }
        function num(t) { const v = parseFloat(t.replace(",", ".")); return isNaN(v) ? null : v }
        function save() {
            const tg = approvedTargets()
            const states = []
            if (newBox.checked) states.push("new")
            if (usedBox.checked) states.push("used")
            Backend.save_search(JSON.stringify({
                id: editId, name: nameF.text, domain: domBox.currentText, query: queryF.text,
                min_price: num(minF.text), max_price: num(maxF.text),
                distance: distF.text ? parseInt(distF.text) : null,
                sort: sortKeys[sortBox.currentIndex],
                exclude: exclF.text, interval_s: intF.value * 60, notify_drops: dropsBox.checked,
                target_id: tgtBox.currentIndex > 0 ? tg[tgtBox.currentIndex - 1].id : null,
                filters: {
                    cities: selCities, categories: selCats, states: states,
                    region_id: region ? region.id : null, region_name: region ? region.name : null,
                    seller: [null, "private", "business"][sellerBox.currentIndex],
                    exchange: [null, true, false][exchBox.currentIndex],
                    published_within_h: [null, 24, 168, 720][pubBox.currentIndex]
                }
            }))
        }

        footer: DialogButtonBox {
            IconButton { highlighted: true; glyph: "save"; text: qsTr("Сохранить"); DialogButtonBox.buttonRole: DialogButtonBox.ActionRole; onClicked: searchDlg.save() }
            IconButton { glyph: "x"; text: qsTr("Отмена"); DialogButtonBox.buttonRole: DialogButtonBox.RejectRole; onClicked: searchDlg.close() }
        }

        ScrollView {
            id: dlgScroll
            anchors.fill: parent
            contentWidth: availableWidth
            clip: true

            GridLayout {
                width: dlgScroll.availableWidth
                columns: 2
                columnSpacing: 12
                rowSpacing: 8

                Label { text: qsTr("Сайт") }
                ComboBox {
                    implicitHeight: 36
                    id: domBox
                    model: appState.domains
                    Layout.fillWidth: true
                    onActivated: searchDlg.domainChanged()
                }
                Label { text: qsTr("Запрос") }
                TextField { implicitHeight: 36; id: queryF; Layout.fillWidth: true; placeholderText: "iphone 12" }
                Label { text: qsTr("Название") }
                TextField { implicitHeight: 36; id: nameF; Layout.fillWidth: true; placeholderText: qsTr("(как запрос)") }
                Label { text: qsTr("Цена от / до") }
                RowLayout {
                    TextField { implicitHeight: 36; id: minF; Layout.fillWidth: true; placeholderText: qsTr("мин") }
                    TextField { implicitHeight: 36; id: maxF; Layout.fillWidth: true; placeholderText: qsTr("макс") }
                }

                Label { text: qsTr("Города"); Layout.alignment: Qt.AlignTop }
                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: 6

                    Label { text: qsTr("Выбрано для поиска:"); font.bold: true }
                    Label {
                        visible: searchDlg.selCities.length === 0 && searchDlg.region === null
                        text: qsTr("вся страна (ничего не выбрано)")
                        opacity: 0.6
                    }
                    Flow {
                        Layout.fillWidth: true
                        spacing: 6
                        Repeater {
                            model: searchDlg.selCities
                            delegate: IconButton {
                                required property var modelData
                                required property int index
                                glyph: "x"
                                iconSize: 14
                                implicitHeight: 32
                                tip: qsTr("Убрать город из поиска")
                                text: modelData.name
                                onClicked: { const a = searchDlg.selCities.slice(); a.splice(index, 1); searchDlg.selCities = a }
                            }
                        }
                        IconButton {
                            visible: searchDlg.region !== null
                            glyph: "x"
                            iconSize: 14
                            implicitHeight: 32
                            tip: qsTr("Убрать регион из поиска")
                            text: qsTr("регион ") + (searchDlg.region ? searchDlg.region.name : "")
                            onClicked: searchDlg.region = null
                        }
                    }

                    RowLayout {
                        TextField {
                            implicitHeight: 36
                            id: cityQ
                            Layout.fillWidth: true
                            placeholderText: qsTr("введите название города или региона")
                            onAccepted: if (text.length > 1) Backend.find_cities(domBox.currentText, text)
                            onTextChanged: if (text.length === 0) { root.cityResults = []; root.cityQueried = false }
                        }
                        IconButton { glyph: "search"; text: qsTr("Найти"); enabled: cityQ.text.length > 1; onClicked: Backend.find_cities(domBox.currentText, cityQ.text) }
                    }

                    // suggestions from OLX — NOT selected until "+ город" is pressed
                    Frame {
                        Layout.fillWidth: true
                        visible: root.cityQueried
                        ColumnLayout {
                            anchors.fill: parent
                            spacing: 4
                            Label {
                                Layout.fillWidth: true
                                wrapMode: Text.Wrap
                                font.italic: true
                                opacity: 0.75
                                text: root.cityResults.length === 0
                                    ? qsTr("Ничего не найдено. Проверьте написание.")
                                    : qsTr("Найдено вариантов: ") + root.cityResults.length + qsTr(". Нажмите «＋ город», чтобы добавить нужный.")
                            }
                            Repeater {
                                model: root.cityResults.slice(0, 8)
                                delegate: RowLayout {
                                    required property var modelData
                                    Layout.fillWidth: true
                                    Label { Layout.fillWidth: true; elide: Text.ElideRight; text: modelData.name + (modelData.municipality ? " (" + modelData.municipality + ")" : "") + (modelData.region ? " — " + modelData.region : "") }
                                    IconButton { glyph: "plus";
                                        text: qsTr("город")
                                        enabled: searchDlg.selCities.every(c => c.id !== modelData.id)
                                        onClicked: {
                                            searchDlg.selCities = searchDlg.selCities.concat([{ id: modelData.id, name: modelData.name }])
                                            // done with this lookup: hide suggestions so they are not mistaken for selections
                                            root.cityResults = []; root.cityQueried = false; cityQ.text = ""
                                        }
                                    }
                                    IconButton { glyph: "pin";
                                        visible: modelData.region_id !== null
                                        text: qsTr("весь регион")
                                        onClicked: {
                                            searchDlg.region = { id: modelData.region_id, name: modelData.region }
                                            root.cityResults = []; root.cityQueried = false; cityQ.text = ""
                                        }
                                    }
                                }
                            }
                            Label {
                                visible: root.cityResults.length > 8
                                opacity: 0.6
                                text: qsTr("Показаны первые 8 — уточните запрос, чтобы сузить список.")
                            }
                        }
                    }
                }
                Label { text: qsTr("Радиус, км") }
                TextField { implicitHeight: 36; id: distF; Layout.fillWidth: true; placeholderText: qsTr("для выбранных городов") }

                Label { text: qsTr("Категории") }
                RowLayout {
                    Layout.fillWidth: true
                    Label {
                        Layout.fillWidth: true
                        elide: Text.ElideRight
                        text: searchDlg.selCats.length ? searchDlg.selCats.map(c => c.name).join(", ") : qsTr("все категории")
                    }
                    IconButton { glyph: "list"; text: qsTr("Выбрать…"); onClicked: catDlg.openFor(domBox.currentText) }
                }

                Label { text: qsTr("Состояние") }
                RowLayout {
                    CheckBox { id: newBox; text: qsTr("Новый") }
                    CheckBox { id: usedBox; text: qsTr("Б.У.") }
                }
                Label { text: qsTr("Продавец") }
                ComboBox { implicitHeight: 36; id: sellerBox; Layout.fillWidth: true; model: [qsTr("любой"), qsTr("частное лицо"), qsTr("компания")] }
                Label { text: qsTr("Обмен") }
                ComboBox { implicitHeight: 36; id: exchBox; Layout.fillWidth: true; model: [qsTr("не важно"), qsTr("только обмен"), qsTr("скрыть обмен")] }
                Label { text: qsTr("Опубликовано") }
                ComboBox { implicitHeight: 36; id: pubBox; Layout.fillWidth: true; model: [qsTr("за всё время"), qsTr("за 24 часа"), qsTr("за 7 дней"), qsTr("за 30 дней")] }
                Label { text: qsTr("Исключить слова") }
                TextField { implicitHeight: 36; id: exclF; Layout.fillWidth: true; placeholderText: qsTr("через запятую: etui, case") }
                Label { text: qsTr("Сортировка") }
                ComboBox { implicitHeight: 36; id: sortBox; Layout.fillWidth: true; model: [qsTr("Новые"), qsTr("Дешевле"), qsTr("Дороже"), qsTr("Релевантность")] }
                Label { text: qsTr("Интервал, мин") }
                SpinBox { implicitHeight: 36; id: intF; from: 1; to: 1440; value: 5; editable: true }
                Label { text: qsTr("Снижение цены") }
                CheckBox { id: dropsBox; checked: true; text: qsTr("уведомлять") }
                Label { text: qsTr("Получатель") }
                ComboBox {
                    implicitHeight: 36
                    id: tgtBox
                    Layout.fillWidth: true
                    model: [qsTr("— никому —")].concat(root.approvedTargets().map(t => "бот " + t.bot_id + " → чат " + t.chat_id + (t.title ? " (" + t.title + ")" : "")))
                }
            }
        }
    }

    // ------------------------------------------------ category picker
    Dialog {
        id: catDlg
        title: qsTr("Категории")
        modal: true
        parent: Overlay.overlay
        anchors.centerIn: parent
        width: Math.min(560, root.width - 60)
        height: Math.min(560, root.height - 60)
        property string domain: ""
        property var expanded: []

        function openFor(d) {
            domain = d
            expanded = []
            catFilter.text = ""
            if (root.catAll.length === 0) { root.catBusy = true; Backend.load_categories(d, false) }
            open()
        }
        function isSel(id) { return searchDlg.selCats.some(c => c.id === id) }
        function toggle(c, on) {
            const rest = searchDlg.selCats.filter(x => x.id !== c.id)
            searchDlg.selCats = on ? rest.concat([{ id: c.id, name: c.name }]) : rest
        }

        footer: DialogButtonBox {
            IconButton { glyph: "refresh"; text: qsTr("Обновить список"); DialogButtonBox.buttonRole: DialogButtonBox.ResetRole; onClicked: { root.catBusy = true; Backend.load_categories(catDlg.domain, true) } }
            IconButton { highlighted: true; glyph: "check"; text: qsTr("Готово"); DialogButtonBox.buttonRole: DialogButtonBox.AcceptRole; onClicked: catDlg.close() }
        }

        ColumnLayout {
            anchors.fill: parent
            TextField { implicitHeight: 36; id: catFilter; Layout.fillWidth: true; placeholderText: qsTr("поиск по названию…") }
            BusyIndicator { visible: root.catBusy; running: root.catBusy; Layout.alignment: Qt.AlignHCenter }
            ListView {
                Layout.fillWidth: true
                Layout.fillHeight: true
                clip: true
                model: root.catAll.filter(c => catFilter.text === "" || c.name.toLowerCase().indexOf(catFilter.text.toLowerCase()) >= 0)
                delegate: RowLayout {
                    required property var modelData
                    width: ListView.view.width
                    CheckBox {
                        Layout.fillWidth: true
                        leftPadding: (modelData.depth - 1) * 20
                        text: modelData.name
                        checked: catDlg.isSel(modelData.id)
                        onToggled: catDlg.toggle(modelData, checked)
                    }
                    IconButton { glyph: "chevron-down";
                        // level-2 and deeper nodes can have children that are loaded on demand
                        visible: modelData.depth >= 2 && !root.catAll.some(c => c.parent_id === modelData.id) && catDlg.expanded.indexOf(modelData.id) < 0
                        text: qsTr("подкатегории")
                        onClicked: { catDlg.expanded = catDlg.expanded.concat([modelData.id]); root.catBusy = true; Backend.expand_category(catDlg.domain, String(modelData.id)) }
                    }
                }
                ScrollBar.vertical: ScrollBar {}
            }
        }
    }

    // ------------------------------------------------ export
    FileDialog {
        id: saveDlg
        fileMode: FileDialog.SaveFile
        property string pendingRequest: ""
        function openFor(requestJson, fmt) {
            pendingRequest = requestJson
            nameFilters = fmt === "xlsx" ? [qsTr("Excel (*.xlsx)")] : [qsTr("CSV (*.csv)")]
            defaultSuffix = fmt
            currentFile = StandardPaths.writableLocation(StandardPaths.DocumentsLocation) + "/olx-radar-" + Qt.formatDate(new Date(), "yyyy-MM-dd") + "." + fmt
            open()
        }
        onAccepted: lm.export_to(selectedFile.toString(), pendingRequest)
    }

    Dialog {
        id: exportDlg
        title: qsTr("Экспорт объявлений")
        modal: true
        parent: Overlay.overlay
        anchors.centerIn: parent
        width: 520
        height: Math.min(660, root.height - 40)

        property var items: []
        property int selectedCount: 0

        function openIt() {
            items = JSON.parse(lm.export_columns());
            selectedCount = listingsTab.selectedKeys().length;
            fmtBox.currentIndex = 0;
            modeBox.currentIndex = 1;
            open();
        }

        function setVisible(i, v) {
            var a = items.slice();
            a[i] = Object.assign({}, a[i], { visible: v });
            items = a;
        }

        function requestJson() {
            return JSON.stringify({
                format: fmtBox.currentIndex === 0 ? "xlsx" : "csv",
                mode: ["all", "filtered", "selected", "rated", "with_ai", "without_ai"][modeBox.currentIndex],
                columns: items.filter(c => c.visible).map(c => c.key),
                delimiter: [",", ";", "\t"][delimBox.currentIndex],
                bom: bomCb.checked,
                selected: listingsTab.selectedKeys()
            });
        }

        footer: DialogButtonBox {
            IconButton { glyph: "download";
                text: qsTr("Выбрать файл и экспортировать")
                DialogButtonBox.buttonRole: DialogButtonBox.ActionRole
                enabled: exportDlg.items.some(c => c.visible) && (modeBox.currentIndex !== 2 || exportDlg.selectedCount > 0)
                onClicked: {
                    exportDlg.close();
                    saveDlg.openFor(exportDlg.requestJson(), fmtBox.currentIndex === 0 ? "xlsx" : "csv");
                }
            }
            IconButton { glyph: "x";
                text: qsTr("Отмена")
                DialogButtonBox.buttonRole: DialogButtonBox.RejectRole
                onClicked: exportDlg.close()
            }
        }

        contentItem: ColumnLayout {
            spacing: 8

            RowLayout {
                Label { text: qsTr("Формат") }
                ComboBox {
                    implicitHeight: 36
                    id: fmtBox
                    Layout.fillWidth: true
                    model: [qsTr("XLSX (Excel)"), qsTr("CSV")]
                }
            }

            RowLayout {
                Label { text: qsTr("Что экспортировать") }
                ComboBox {
                    implicitHeight: 36
                    id: modeBox
                    Layout.fillWidth: true
                    model: [qsTr("Все объявления"), qsTr("Текущая выборка"), qsTr("Выбранные строки"), qsTr("Только AI ≥ 80"), qsTr("С AI-анализом"), qsTr("Без AI-анализа")]
                }
            }

            Label {
                visible: modeBox.currentIndex === 2
                opacity: 0.7
                text: qsTr("Выбрано строк: ") + exportDlg.selectedCount
            }

            RowLayout {
                visible: fmtBox.currentIndex === 1
                Label { text: qsTr("Разделитель") }
                ComboBox {
                    implicitHeight: 36
                    id: delimBox
                    model: [qsTr("запятая"), qsTr("точка с запятой"), qsTr("табуляция")]
                }
                CheckBox {
                    id: bomCb
                    checked: true
                    text: qsTr("UTF-8 BOM (для Excel)")
                }
            }

            Label {
                text: qsTr("Столбцы")
                font.bold: true
            }

            ListView {
                Layout.fillWidth: true
                Layout.fillHeight: true
                clip: true
                model: exportDlg.items
                ScrollBar.vertical: ScrollBar {}
                delegate: CheckBox {
                    required property var modelData
                    required property int index
                    width: ListView.view.width
                    text: modelData.label
                    checked: modelData.visible
                    onToggled: exportDlg.setVisible(index, checked)
                }
            }
        }
    }

    // ------------------------------------------------ column chooser
    Dialog {
        id: colDlg
        title: qsTr("Столбцы таблицы")
        modal: true
        parent: Overlay.overlay
        anchors.centerIn: parent
        width: 420
        height: 520

        property var items: []

        function openIt() {
            items = JSON.parse(lm.all_columns())
            open()
        }

        function move(i, delta) {
            var j = i + delta
            if (j < 0 || j > items.length - 1) return
            var a = items.slice()
            var tmp = a[i]
            a[i] = a[j]
            a[j] = tmp
            items = a
        }

        function setVisible(i, v) {
            var a = items.slice()
            a[i] = Object.assign({}, a[i], {visible: v})
            items = a
        }

        footer: DialogButtonBox {
            IconButton { glyph: "check";
                text: qsTr("Применить")
                DialogButtonBox.buttonRole: DialogButtonBox.ActionRole
                onClicked: {
                    var keys = colDlg.items.filter(c => c.visible).map(c => c.key)
                    if (keys.length === 0) {
                        root.statusOk = false
                        root.status = qsTr("Нужен хотя бы один столбец")
                        return
                    }
                    lm.set_columns(JSON.stringify(keys))
                    colDlg.close()
                }
            }
            IconButton { glyph: "x";
                text: qsTr("Отмена")
                DialogButtonBox.buttonRole: DialogButtonBox.RejectRole
                onClicked: colDlg.close()
            }
        }

        contentItem: ListView {
            clip: true
            model: colDlg.items
            delegate: RowLayout {
                required property var modelData
                required property int index
                width: ListView.view.width
                CheckBox {
                    Layout.fillWidth: true
                    text: modelData.label
                    checked: modelData.visible
                    onToggled: colDlg.setVisible(index, checked)
                }
                IconButton { glyph: "chevron-up";
                    text: ""; tip: qsTr("Выше")
                    enabled: index > 0
                    onClicked: colDlg.move(index, -1)
                }
                IconButton { glyph: "chevron-down";
                    text: ""; tip: qsTr("Ниже")
                    enabled: index < colDlg.items.length - 1
                    onClicked: colDlg.move(index, 1)
                }
            }
        }
    }

    // ------------------------------------------------ listing card
    Dialog {
        id: card
        modal: true
        parent: Overlay.overlay
        anchors.centerIn: parent
        width: Math.min(780, root.width - 40)
        height: Math.min(700, root.height - 40)
        property var d: null
        title: d ? d.row.title : ""

        function openFor(key) {
            const j = lm.details(key)
            if (j === "") { root.statusOk = false; root.status = qsTr("Объявление больше недоступно"); return }
            d = JSON.parse(j)
            open()
        }
        footer: DialogButtonBox {
            IconButton { glyph: "sparkle"; text: qsTr("Анализировать (AI)"); DialogButtonBox.buttonRole: DialogButtonBox.ActionRole; onClicked: Backend.analyze_keys(JSON.stringify([card.d.row.domain + ":" + card.d.row.listing_id])) }
            IconButton { glyph: "external"; text: qsTr("Открыть на OLX"); DialogButtonBox.buttonRole: DialogButtonBox.ActionRole; onClicked: Qt.openUrlExternally(card.d.row.url) }
            IconButton { glyph: "x"; text: qsTr("Закрыть"); DialogButtonBox.buttonRole: DialogButtonBox.RejectRole; onClicked: card.close() }
        }

        ScrollView {
            id: cardScroll
            anchors.fill: parent
            contentWidth: availableWidth
            clip: true
            ColumnLayout {
                width: cardScroll.availableWidth
                spacing: 8
                visible: card.d !== null

                ColumnLayout {
                    id: imageStrip
                    Layout.fillWidth: true
                    spacing: 4

                    property var urls: card.d ? card.d.images : []
                    property bool shown: card.d ? card.d.images_enabled : true

                    Label {
                        visible: !imageStrip.shown
                        opacity: 0.6
                        text: qsTr("Изображения отключены в настройках")
                    }

                    Label {
                        visible: imageStrip.shown && imageStrip.urls.length === 0
                        opacity: 0.6
                        text: qsTr("В объявлении нет изображений")
                    }

                    RowLayout {
                        visible: imageStrip.shown && imageStrip.urls.length > 0
                        Layout.fillWidth: true
                        spacing: 8

                        Repeater {
                            model: imageStrip.shown ? imageStrip.urls.slice(0, 2) : []
                            delegate: Frame {
                                required property string modelData
                                required property int index
                                Layout.fillWidth: true
                                Layout.preferredWidth: 1
                                Layout.preferredHeight: 230
                                padding: 4

                                Image {
                                    id: img
                                    anchors.fill: parent
                                    source: modelData
                                    fillMode: Image.PreserveAspectFit
                                    asynchronous: true
                                    cache: false
                                    sourceSize.width: 800
                                    sourceSize.height: 600
                                }

                                BusyIndicator {
                                    anchors.centerIn: parent
                                    running: img.status === Image.Loading
                                    visible: running
                                }

                                Label {
                                    anchors.centerIn: parent
                                    visible: img.status === Image.Error || img.status === Image.Null
                                    opacity: 0.7
                                    text: qsTr("Изображение недоступно")
                                }

                                Label {
                                    anchors.left: parent.left
                                    anchors.bottom: parent.bottom
                                    padding: 4
                                    opacity: 0.8
                                    text: "IMG " + (index + 1)
                                }
                            }
                        }
                    }
                }
                Label {
                    font.pixelSize: 22
                    font.bold: true
                    text: card.d && card.d.row.price !== null ? card.d.row.price.toLocaleString(Qt.locale("ru_RU"), "f", card.d.row.price % 1 === 0 ? 0 : 2) + " " + (card.d.row.currency || "") : qsTr("цена не указана")
                }
                GridLayout {
                    Layout.fillWidth: true
                    columns: 2
                    columnSpacing: 14
                    Label { text: qsTr("Состояние"); opacity: 0.7 }
                    Label { text: card.d ? root.stateRu(card.d.row.state) : "" }
                    Label { text: qsTr("Обмен"); opacity: 0.7 }
                    Label { text: card.d ? (card.d.row.exchange === true ? qsTr("Да") : card.d.row.exchange === false ? qsTr("Нет") : qsTr("Неизвестно")) : "" }
                    Label { text: qsTr("Продавец"); opacity: 0.7 }
                    Label { text: card.d ? ((card.d.row.seller || "—") + (card.d.row.business === true ? qsTr(" (компания)") : "")) : "" }
                    Label { text: qsTr("Город"); opacity: 0.7 }
                    Label { text: card.d ? (card.d.row.city || "—") : "" }
                    Label { text: qsTr("Источник"); opacity: 0.7 }
                    Label { text: card.d ? card.d.row.domain : "" }
                    Label { text: qsTr("Ссылка"); opacity: 0.7 }
                    Label { Layout.fillWidth: true; elide: Text.ElideMiddle; text: card.d ? card.d.row.url : "" }
                }

                Label { text: qsTr("История цены"); font.bold: true }
                Label { visible: card.d && card.d.history.length <= 1; opacity: 0.6; text: qsTr("Цена не менялась") }
                Repeater {
                    model: card.d && card.d.history.length > 1 ? card.d.history : []
                    delegate: Label { required property var modelData; text: modelData[0].substring(0, 16).replace("T", " ") + "   " + (modelData[1] === null ? "—" : modelData[1]) }
                }

                Label { text: qsTr("AI-анализ"); font.bold: true }
                Label { visible: card.d && card.d.row.ai === null; opacity: 0.6; text: qsTr("Объявление ещё не анализировалось") }
                Frame {
                    Layout.fillWidth: true
                    visible: card.d && card.d.row.ai !== null
                    ColumnLayout {
                        anchors.fill: parent
                        spacing: 4
                        Label {
                            font.pixelSize: 18
                            font.bold: true
                            color: card.d && card.d.row.ai ? (card.d.row.ai.score >= 80 ? root.toneColor("good") : card.d.row.ai.score >= 60 ? root.toneColor("info") : root.toneColor("bad")) : palette.text
                            text: card.d && card.d.row.ai ? card.d.row.ai.score + " / 100 — " + root.verdictRu(card.d.row.ai.score) : ""
                        }
                        Label { Layout.fillWidth: true; wrapMode: Text.Wrap; text: card.d && card.d.row.ai ? card.d.row.ai.summary : "" }
                        Label { visible: card.d && card.d.row.ai && card.d.row.ai.pros.length > 0; font.bold: true; text: qsTr("Преимущества") }
                        Label { visible: card.d && card.d.row.ai && card.d.row.ai.pros.length > 0; Layout.fillWidth: true; wrapMode: Text.Wrap; text: card.d && card.d.row.ai ? "• " + card.d.row.ai.pros.join("\n• ") : "" }
                        Label { visible: card.d && card.d.row.ai && card.d.row.ai.risks.length > 0; font.bold: true; text: qsTr("Риски") }
                        Label { visible: card.d && card.d.row.ai && card.d.row.ai.risks.length > 0; Layout.fillWidth: true; wrapMode: Text.Wrap; text: card.d && card.d.row.ai ? "• " + card.d.row.ai.risks.join("\n• ") : "" }
                        Label { font.bold: true; text: card.d && card.d.row.ai ? qsTr("Скрытые затраты: ") + root.costRu(card.d.row.ai.cost_level) : "" }
                        Label { visible: card.d && card.d.row.ai && card.d.row.ai.hidden_costs.length > 0; Layout.fillWidth: true; wrapMode: Text.Wrap; text: card.d && card.d.row.ai ? "• " + card.d.row.ai.hidden_costs.join("\n• ") : "" }
                        Label { opacity: 0.6; text: card.d && card.d.row.ai ? qsTr("Уверенность модели: ") + Math.round(card.d.row.ai.confidence * 100) + "%  ·  " + card.d.row.ai.model : "" }
                    }
                }

                Label { text: qsTr("Описание"); font.bold: true }
                Label { Layout.fillWidth: true; wrapMode: Text.Wrap; text: card.d && card.d.description_text !== "" ? card.d.description_text : qsTr("Описание отсутствует") }
            }
        }
    }
}
