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
    title: tx("OLX Radar")

    // ------------------------------------------------ language: Russian source text is the key
    property var dict: ({})
    property string lang: "ru"
    function tx(s) { const d = dict; return d[s] !== undefined ? d[s] : s }
    function setLanguage(code) {
        Backend.set_language(code)
        dict = JSON.parse(Backend.dictionary(code))
        lang = code
        reload()
    }

    // ------------------------------------------------ themes (switchable at runtime, saved in ui.theme)
    readonly property var themes: ({
        wbg: { name: "White-Blue-Green", window: "#f2f7f9", base: "#ffffff", alt: "#e9f3f1", text: "#1c2a33", button: "#dfeaf0", mid: "#b7c8d1", highlight: "#1e88e5", hlText: "#ffffff", good: "#1b8f4e", info: "#1565c0", warn: "#b86e00", bad: "#c62828", muted: "#5d717d" },
        gruvbox: { name: "Gruvbox Light (Sepia)", window: "#fbf1c7", base: "#f9f5d7", alt: "#f2e5bc", text: "#3c3836", button: "#ebdbb2", mid: "#bdae93", highlight: "#076678", hlText: "#fbf1c7", good: "#79740e", info: "#076678", warn: "#af3a03", bad: "#9d0006", muted: "#7c6f64" },
        discord: { name: "Discord Dark", window: "#313338", base: "#2b2d31", alt: "#26282c", text: "#dbdee1", button: "#404249", mid: "#1e1f22", highlight: "#5865f2", hlText: "#ffffff", good: "#3ba55d", info: "#7a86f7", warn: "#f0b232", bad: "#f2575a", muted: "#949ba4" },
        oled: { name: "Black OLED", window: "#000000", base: "#000000", alt: "#0c0c0c", text: "#e8e8e8", button: "#161616", mid: "#2b2b2b", highlight: "#00b8d4", hlText: "#000000", good: "#3ddc84", info: "#4fc3f7", warn: "#ffb300", bad: "#ff5252", muted: "#8a8a8a" }
    })
    readonly property var themeKeys: ["wbg", "gruvbox", "discord", "oled"]
    property string themeKey: "wbg"
    readonly property var th: themes[themeKey] || themes.wbg
    function setTheme(k) { if (themes[k]) { themeKey = k; Backend.set_setting("ui.theme", k) } }
    palette.window: th.window
    palette.windowText: th.text
    palette.base: th.base
    palette.alternateBase: th.alt
    palette.text: th.text
    palette.button: th.button
    palette.buttonText: th.text
    palette.brightText: th.hlText
    palette.highlight: th.highlight
    palette.highlightedText: th.hlText
    palette.mid: th.mid
    palette.midlight: th.alt
    palette.light: th.base
    palette.dark: th.mid
    palette.shadow: "#000000"
    palette.placeholderText: th.muted
    palette.toolTipBase: th.button
    palette.toolTipText: th.text
    palette.link: th.info
    background: Rectangle { color: root.th.window }

    // set by the pane that started a bulk action, so the answer lands in the right place
    property var bulkPane: null
    signal infoChanged()
    signal columnsApplied(string json)
    signal layoutReset()
    signal keysRemoved(var keys)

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
        readonly property color fg: !enabled ? Qt.alpha(highlighted ? palette.highlightedText : palette.buttonText, 0.6) : highlighted ? palette.highlightedText : danger ? root.th.bad : palette.buttonText
        implicitHeight: 36
        implicitWidth: Math.max(36, contentItem.implicitWidth + leftPadding + rightPadding)
        // own background: Fusion tints "highlighted" buttons so lightly that light themes lose them
        background: Rectangle {
            readonly property color base: ib.highlighted ? root.th.highlight : root.th.button
            radius: 4
            opacity: ib.enabled ? 1 : 0.55
            color: ib.down ? Qt.darker(base, 1.15) : ib.hovered ? Qt.lighter(base, 1.08) : base
            border.width: 1
            border.color: ib.highlighted ? Qt.darker(root.th.highlight, 1.25) : root.th.mid
        }
        leftPadding: 12
        rightPadding: text === "" ? 12 : 16
        ToolTip.visible: hovered && tip !== ""
        ToolTip.delay: 400
        ToolTip.text: tip
        contentItem: RowLayout {
            spacing: 8
            SvgIcon { visible: ib.glyph !== ""; name: ib.glyph; size: ib.iconSize; color: ib.fg; Layout.alignment: Qt.AlignVCenter }
            Label { visible: ib.text !== ""; text: ib.text; color: ib.fg; font: ib.font; Layout.alignment: Qt.AlignVCenter }
        }
    }

    // CheckBox with an indicator that stays visible on every theme (Fusion's disappears on black)
    component TCheck: CheckBox {
        id: tc
        spacing: 8
        indicator: Rectangle {
            implicitWidth: 20
            implicitHeight: 20
            x: tc.leftPadding
            y: tc.topPadding + (tc.availableHeight - height) / 2
            radius: 4
            color: tc.checkState !== Qt.Unchecked ? root.th.highlight : root.th.base
            border.width: 2
            border.color: tc.checkState !== Qt.Unchecked ? root.th.highlight : root.th.muted
            opacity: tc.enabled ? 1 : 0.5
            SvgIcon { visible: tc.checkState === Qt.Checked; anchors.centerIn: parent; name: "check"; size: 14; color: root.th.hlText }
            Rectangle { visible: tc.checkState === Qt.PartiallyChecked; anchors.centerIn: parent; width: 10; height: 2; radius: 1; color: root.th.hlText }
        }
        contentItem: Label {
            leftPadding: tc.indicator.width + tc.spacing
            text: tc.text
            verticalAlignment: Text.AlignVCenter
            opacity: tc.enabled ? 1 : 0.5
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

    // ------------------------------------------------ listings pane (one per tab: all listings or a single search)
    component ListingsPane: ColumnLayout {
        id: pane
        /// 0 = every search; otherwise the pane shows (and filters) this search only.
        property int searchId: 0
        readonly property var listingModel: lm
        readonly property var defaultWidths: ({ title: 280, price: 110, state: 110, exchange: 100, ai: 60, verdict: 170, description: 260, risks: 220, hidden_costs: 140, city: 130, date: 130, price_history: 170, source: 90, status: 120 })
        readonly property var verdictKeys: [null, "very_good", "good", "interesting", "neutral", "doubtful", "high_risk"]
        property var cols: JSON.parse(lm.columns_json)
        // selection: listing key -> true. Keyed by listing, not by row, so sorting and filtering never move it.
        property var checked: ({})
        property int checkedCount: 0
        property int viewTotal: 0
        property int viewChecked: 0
        property var ctxKeys: []
        spacing: 6
        function tx(s) { return root.tx(s) }
        onVisibleChanged: if (visible) { lm.refresh(); recount() }

        ListingsModel { id: lm }

        Connections { target: Backend; function onState_changed() { if (pane.visible) Qt.callLater(lm.refresh) } }
        Connections { target: lm; function onColumns_changed() { pane.cols = JSON.parse(lm.columns_json); Qt.callLater(table.forceLayout) } }
        Connections { target: lm; function onStats_changed() { Qt.callLater(pane.recount) } }
        Connections { target: lm; function onModelReset() { Qt.callLater(pane.recount) } }
        Connections { target: lm; function onExport_done(ok, message) { root.statusOk = ok; root.status = message } }
        Connections { target: root; function onLangChanged() { pane.cols = JSON.parse(lm.columns_json); lm.refresh() } }
        Connections { target: root; function onColumnsApplied(json) { lm.set_columns(json) } }
        Connections { target: root; function onLayoutReset() { lm.reset_layout() } }
        Connections { target: root; function onKeysRemoved(keys) { pane.uncheck(keys) } }

        // ---- selection
        function keys() { return Object.keys(checked) }
        function viewKeys() { return JSON.parse(lm.all_keys()) }
        function recount() {
            viewTotal = viewKeys().length
            viewChecked = lm.count_in_view(JSON.stringify(keys()))
        }
        function setChecked(key, on) {
            const m = Object.assign({}, checked)
            if (on) m[key] = true; else delete m[key]
            checked = m; checkedCount = Object.keys(m).length; recount()
        }
        function checkView(on) {
            const m = Object.assign({}, checked)
            for (const k of viewKeys()) { if (on) m[k] = true; else delete m[k] }
            checked = m; checkedCount = Object.keys(m).length; recount()
        }
        function uncheck(list) {
            const m = Object.assign({}, checked)
            for (const k of list) delete m[k]
            checked = m; checkedCount = Object.keys(m).length; recount()
        }
        function clearChecked() { checked = ({}); checkedCount = 0; recount() }

        // ---- table geometry
        function colWidth(i) {
            if (i === 0) return 44
            const k = cols[i - 1] ? cols[i - 1].key : ""
            return root.tableWidths[k] || defaultWidths[k] || 120
        }
        function setColWidth(key, w) {
            const m = Object.assign({}, root.tableWidths)
            m[key] = Math.max(50, Math.round(w))
            root.tableWidths = m
            table.forceLayout()
        }

        // ---- filter
        function num(t) { const v = parseFloat(t.replace(",", ".")); return isNaN(v) ? null : v }
        function applyNow() {
            lm.apply_filter(JSON.stringify({
                text: textF.text,
                search_id: pane.searchId > 0 ? pane.searchId : (searchBox.currentIndex > 0 ? root.appState.searches[searchBox.currentIndex - 1].id : null),
                min_ai: [null, 60, 70, 80, 90][minAiBox.currentIndex],
                verdict: verdictKeys[verdictBox.currentIndex],
                status: [null, "new", "watch", "contacted", "rejected", "done"][statusBox.currentIndex],
                only_analyzed: analyzedBox.checked,
                only_rated: ratedBox.checked,
                state: [null, "new", "used"][stateBox.currentIndex],
                exchange_only: exchOnlyBox.checked,
                high_cost_risk: riskBox.checked,
                favorites_only: favBox.checked,
                min_price: num(minP.text), max_price: num(maxP.text)
            }))
            Qt.callLater(pane.recount)
        }
        function resetFilters() {
            textF.text = ""; searchBox.currentIndex = 0; minAiBox.currentIndex = 0; verdictBox.currentIndex = 0; statusBox.currentIndex = 0
            analyzedBox.checked = false; ratedBox.checked = false; stateBox.currentIndex = 0
            exchOnlyBox.checked = false; riskBox.checked = false; favBox.checked = false; minP.text = ""; maxP.text = ""
            applyNow()
        }
        Component.onCompleted: { if (searchId > 0) applyNow(); recount() }
        Timer { id: debounce; interval: 300; onTriggered: pane.applyNow() }

        // ---- bulk actions
        function issue(action, keysToUse) {
            const list = keysToUse || keys()
            if (list.length === 0) return
            root.bulkPane = pane
            const j = JSON.stringify(list)
            if (action === "favorite_add") Backend.bulk_favorite(j, true)
            else if (action === "favorite_remove") Backend.bulk_favorite(j, false)
            else if (action === "copy_links") Backend.bulk_links(j, "copy")
            else if (action === "open_links") Backend.bulk_links(j, "open")
            else if (action === "send_tg") Backend.bulk_send_tg(j)
            else if (action === "compare") { root.statusOk = true; root.status = tx("AI сравнивает объявления…"); Backend.bulk_compare(j) }
        }
        function askDelete(list) { root.bulkPane = pane; deleteDlg.openFor(list || keys(), checkedCount - viewChecked) }

        Flow {
            Layout.fillWidth: true
            Layout.margins: 8
            spacing: 8
            ComboBox { implicitHeight: 36; id: searchBox; visible: pane.searchId === 0; implicitWidth: 170; model: [tx("Все поиски")].concat(root.appState.searches.map(s => "#" + s.id + " " + s.name)); onActivated: pane.applyNow() }
            TextField { implicitHeight: 36; id: textF; implicitWidth: 260; placeholderText: tx("Поиск по названию, описанию, городу"); onTextChanged: debounce.restart() }
            ComboBox { implicitHeight: 36; id: minAiBox; implicitWidth: 130; model: [tx("AI: любой"), tx("AI от 60"), tx("AI от 70"), tx("AI от 80"), tx("AI от 90")]; onActivated: pane.applyNow() }
            ComboBox { implicitHeight: 36; id: verdictBox; implicitWidth: 210; model: [tx("Любой вердикт"), tx("Очень выгодное"), tx("Выгодное"), tx("Потенциально интересное"), tx("Нейтральное"), tx("Сомнительное"), tx("Высокий риск")]; onActivated: pane.applyNow() }
            ComboBox { implicitHeight: 36; id: stateBox; implicitWidth: 160; model: [tx("Новые и Б.У."), tx("Только новые"), tx("Только Б.У.")]; onActivated: pane.applyNow() }
            ComboBox { implicitHeight: 36; id: statusBox; implicitWidth: 170; model: [tx("Любой статус"), tx("Новое"), tx("Наблюдаю"), tx("Связался"), tx("Отклонено"), tx("Завершено")]; onActivated: pane.applyNow() }
            TCheck { id: analyzedBox; text: tx("Только оценённые"); onToggled: pane.applyNow() }
            TCheck { id: ratedBox; text: tx("Показывать только рейтинговые объявления (AI ≥ 80)"); onToggled: pane.applyNow() }
            TCheck { id: exchOnlyBox; text: tx("Возможен обмен"); onToggled: pane.applyNow() }
            TCheck { id: riskBox; text: tx("Высокий риск затрат"); onToggled: pane.applyNow() }
            TCheck { id: favBox; text: tx("Только избранные"); onToggled: pane.applyNow() }
            TextField { implicitHeight: 36; id: minP; implicitWidth: 100; placeholderText: tx("цена от"); onTextChanged: debounce.restart() }
            TextField { implicitHeight: 36; id: maxP; implicitWidth: 100; placeholderText: tx("цена до"); onTextChanged: debounce.restart() }
            IconButton { glyph: "undo"; text: tx("Сбросить"); onClicked: pane.resetFilters() }
            IconButton { glyph: "columns"; text: tx("Столбцы…"); onClicked: colDlg.openIt(pane) }
            IconButton { glyph: "download"; text: tx("Экспорт…"); onClicked: exportDlg.openIt(pane, false) }
        }

        // bulk action bar: appears as soon as anything is ticked
        Frame {
            id: bulkBar
            Layout.fillWidth: true
            Layout.leftMargin: 8
            Layout.rightMargin: 8
            visible: pane.checkedCount > 0
            background: Rectangle { color: Qt.alpha(root.palette.highlight, 0.14); border.color: root.palette.highlight; radius: 4 }
            Flow {
                width: parent.width
                spacing: 8
                Label {
                    height: 36
                    verticalAlignment: Text.AlignVCenter
                    font.bold: true
                    text: tx("Выбрано") + ": " + pane.checkedCount
                        + (pane.checkedCount > pane.viewChecked ? "  (" + tx("скрыто фильтром") + ": " + (pane.checkedCount - pane.viewChecked) + ")" : "")
                }
                IconButton { glyph: "download"; text: tx("Экспорт"); tip: tx("Выгрузить выбранные в XLSX или CSV"); onClicked: exportDlg.openIt(pane, true) }
                IconButton { glyph: "star-fill"; text: tx("В избранное"); tip: tx("Добавить выбранные в избранное"); onClicked: pane.issue("favorite_add") }
                IconButton { glyph: "star"; text: tx("Из избранного"); tip: tx("Убрать выбранные из избранного"); onClicked: pane.issue("favorite_remove") }
                IconButton { glyph: "pin"; text: tx("Статус"); tip: tx("Сменить статус выбранных"); onClicked: statusMenu.popup() }
                IconButton { glyph: "copy"; text: tx("Копировать ссылки"); onClicked: pane.issue("copy_links") }
                IconButton { glyph: "external"; text: tx("Открыть ссылки"); onClicked: pane.issue("open_links") }
                IconButton { glyph: "sparkle"; text: tx("Сравнить AI"); tip: tx("AI сравнит выбранные объявления (от 2 до 6)"); enabled: pane.checkedCount >= 2 && pane.checkedCount <= 6; onClicked: pane.issue("compare") }
                IconButton { glyph: "send"; text: tx("Отправить в TG"); tip: tx("Отправить выбранные в Telegram-чат поиска"); onClicked: pane.issue("send_tg") }
                IconButton { glyph: "trash"; danger: true; text: tx("Удалить"); tip: tx("Исключить выбранные из поиска и списка"); onClicked: pane.askDelete() }
                IconButton { glyph: "x"; text: tx("Снять выбор"); onClicked: pane.clearChecked() }
            }
            Menu {
                id: statusMenu
                Repeater {
                    model: [["new", "Новое"], ["watch", "Наблюдаю"], ["contacted", "Связался"], ["rejected", "Отклонено"], ["done", "Завершено"]]
                    delegate: MenuItem {
                        required property var modelData
                        text: pane.tx(modelData[1])
                        onTriggered: { root.bulkPane = pane; Backend.bulk_status(JSON.stringify(pane.keys()), modelData[0]) }
                    }
                }
            }
        }

        Label {
            Layout.leftMargin: 8
            text: tx("Всего объявлений: ") + lm.total + "   ·   " + tx("Оценено AI: ") + lm.analyzed + "   ·   "
                + tx("Шорт-лист (AI ≥ 80): ") + lm.shortlist + "   ·   " + tx("Высокий риск затрат: ") + lm.high_risk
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
                    model: pane.cols.length + 1
                    delegate: Rectangle {
                        id: hcell
                        required property int index
                        readonly property var col: index > 0 ? pane.cols[index - 1] : null
                        width: pane.colWidth(index)
                        height: 32
                        color: root.palette.button
                        border.color: root.palette.mid
                        TCheck {
                            visible: hcell.index === 0
                            anchors.centerIn: parent
                            tristate: true
                            checkState: pane.viewChecked === 0 ? Qt.Unchecked : (pane.viewChecked >= pane.viewTotal ? Qt.Checked : Qt.PartiallyChecked)
                            nextCheckState: function () { return pane.viewChecked >= pane.viewTotal && pane.viewTotal > 0 ? Qt.Unchecked : Qt.Checked }
                            onClicked: pane.checkView(pane.viewChecked < pane.viewTotal)
                            ToolTip.visible: hovered
                            ToolTip.delay: 400
                            ToolTip.text: tx("Выбрать все объявления текущей выборки")
                        }
                        RowLayout {
                            visible: hcell.index > 0
                            anchors.fill: parent
                            anchors.leftMargin: 6
                            anchors.rightMargin: 10
                            Label { Layout.fillWidth: true; text: hcell.col ? hcell.col.label : ""; font.bold: true; elide: Text.ElideRight }
                            Label { visible: hcell.col && lm.sort_key === hcell.col.key; text: lm.sort_desc ? "▼" : "▲" }
                        }
                        TapHandler { enabled: hcell.index > 0; onTapped: if (hcell.col) lm.set_sort(hcell.col.key) }
                        // drag the right edge to resize the column
                        MouseArea {
                            visible: hcell.index > 0
                            anchors.right: parent.right
                            width: 8
                            height: parent.height
                            cursorShape: Qt.SplitHCursor
                            property real startX: 0
                            property real startW: 0
                            onPressed: function (m) { startX = mapToItem(null, m.x, 0).x; startW = hcell.width }
                            onPositionChanged: function (m) {
                                if (pressed && hcell.col) pane.setColWidth(hcell.col.key, startW + mapToItem(null, m.x, 0).x - startX)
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
            columnWidthProvider: function (c) { return pane.colWidth(c) }
            ScrollBar.vertical: ScrollBar {}
            ScrollBar.horizontal: ScrollBar {}

            delegate: Rectangle {
                id: cellRoot
                required property string display
                required property string tooltip
                required property string tone
                required property string key
                required property int row
                required property int column
                readonly property string colKey: column > 0 && pane.cols[column - 1] ? pane.cols[column - 1].key : ""
                readonly property bool isChecked: pane.checked[key] === true
                implicitWidth: 120
                implicitHeight: 32
                color: isChecked ? Qt.alpha(root.palette.highlight, 0.22) : (row % 2 ? root.palette.alternateBase : root.palette.base)
                TCheck {
                    visible: cellRoot.column === 0
                    anchors.centerIn: parent
                    checked: cellRoot.isChecked
                    onToggled: pane.setChecked(cellRoot.key, checked)
                }
                Text {
                    visible: cellRoot.column > 0
                    anchors.fill: parent
                    anchors.margins: 6
                    verticalAlignment: Text.AlignVCenter
                    elide: Text.ElideRight
                    text: cellRoot.display
                    color: root.toneColor(cellRoot.tone)
                    font.bold: cellRoot.tone !== "" && (cellRoot.colKey === "ai" || cellRoot.colKey === "verdict")
                }
                HoverHandler { id: hover }
                ToolTip.visible: hover.hovered && cellRoot.tooltip !== ""
                ToolTip.delay: 400
                ToolTip.text: cellRoot.tooltip
                TapHandler { acceptedButtons: Qt.LeftButton; onDoubleTapped: card.openFor(pane, cellRoot.key) }
                TapHandler {
                    acceptedButtons: Qt.RightButton
                    onTapped: {
                        // a right click acts on the ticked rows when it lands on one of them, otherwise on this row alone
                        pane.ctxKeys = cellRoot.isChecked ? pane.keys() : [cellRoot.key]
                        ctxMenu.popup()
                    }
                }
            }

            Label {
                anchors.centerIn: parent
                visible: lm.total === 0
                opacity: 0.55
                text: tx("Объявлений нет: появятся после первого прогона поисков или смените фильтры")
            }
        }

        Shortcut { sequences: [StandardKey.Copy]; enabled: pane.visible && pane.checkedCount > 0; onActivated: root.copyToClipboard(lm.copy_text(JSON.stringify(pane.keys()))) }
        Shortcut { sequences: ["Ctrl+A"]; enabled: pane.visible && !textF.activeFocus; onActivated: pane.checkView(true) }
        Shortcut { sequences: ["Escape"]; enabled: pane.visible && pane.checkedCount > 0 && !textF.activeFocus; onActivated: pane.clearChecked() }

        Menu {
            id: ctxMenu
            MenuItem { text: pane.tx("Открыть карточку"); onTriggered: if (pane.ctxKeys.length) card.openFor(pane, pane.ctxKeys[0]) }
            MenuItem { text: pane.tx("В избранное"); onTriggered: pane.issue("favorite_add", pane.ctxKeys) }
            MenuItem { text: pane.tx("Убрать из избранного"); onTriggered: pane.issue("favorite_remove", pane.ctxKeys) }
            MenuItem { text: pane.tx("Анализировать с помощью AI"); onTriggered: Backend.analyze_keys(JSON.stringify(pane.ctxKeys)) }
            MenuItem { text: pane.tx("Открыть в браузере"); onTriggered: pane.issue("open_links", pane.ctxKeys) }
            MenuItem { text: pane.tx("Копировать информацию"); onTriggered: root.copyToClipboard(lm.copy_text(JSON.stringify(pane.ctxKeys))) }
            MenuItem { text: pane.tx("Копировать ссылку"); onTriggered: pane.issue("copy_links", pane.ctxKeys) }
            MenuSeparator {}
            MenuItem { text: pane.tx("Удалить из списка…"); onTriggered: pane.askDelete(pane.ctxKeys) }
        }

        // remember column widths (changed by dragging the header edges)
        Timer {
            interval: 2500; repeat: true; running: pane.visible
            onTriggered: {
                const str = JSON.stringify(root.tableWidths)
                if (str !== root.savedWidths) { root.savedWidths = str; Backend.set_setting("table.widths", str) }
            }
        }
    }

    property var appState: ({ bots: [], targets: [], searches: [], domains: [], checking: [], ai: { settings: {}, queued: 0, running: 0, failed: 0, jobs: [] } })
    readonly property var aiState: appState.ai
    property string status: ""
    property bool statusOk: true

    function reload() {
        root.appState = JSON.parse(Backend.snapshot())
        // close tabs of searches that no longer exist
        const ids = root.appState.searches.map(x => x.id)
        const keep = root.openSearches.filter(i => ids.indexOf(i) >= 0)
        if (keep.length !== root.openSearches.length) root.setOpenSearches(keep)
    }

    // ------------------------------------------------ one tab per opened search (saved in ui.open_searches)
    property var openSearches: []
    readonly property var pageKeys: ["searches", "all"].concat(openSearches.map(i => "s:" + i), ["ai", "tg", "settings"])
    function setOpenSearches(list) {
        const current = pageKeys[tabs.currentIndex]
        openSearches = list
        Backend.set_setting("ui.open_searches", JSON.stringify(list))
        const idx = pageKeys.indexOf(current)
        tabs.currentIndex = idx >= 0 ? idx : 1
    }
    function openSearch(id) {
        if (openSearches.indexOf(id) < 0) setOpenSearches(openSearches.concat([id]))
        tabs.currentIndex = pageKeys.indexOf("s:" + id)
    }
    function closeSearch(id) {
        const wasCurrent = pageKeys[tabs.currentIndex] === "s:" + id
        setOpenSearches(openSearches.filter(i => i !== id))
        if (wasCurrent) tabs.currentIndex = 1
    }
    function searchName(id) {
        for (const x of appState.searches) if (x.id === id) return "#" + id + " " + x.name
        return "#" + id
    }
    function openLinks(urls) {
        if (urls.length === 0) { root.statusOk = false; root.status = tx("Нет ссылок для открытия"); return }
        if (urls.length > 5) openLinksDlg.openFor(urls)
        else { urls.forEach(u => Qt.openUrlExternally(u)); root.statusOk = true; root.status = tx("Открыто ссылок") + ": " + urls.length }
    }
    function targetText(t) { return tx("бот") + " " + t.bot_id + " → " + tx("чат") + " " + t.chat_id + (t.title ? " (" + t.title + ")" : "") }
    function targetLabel(id) {
        for (const t of appState.targets)
            if (t.id === id)
                return targetText(t)
        return tx("— не назначен —")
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
            if (ok && op === "image_settings") { root.status = tx("Настройки изображений сохранены"); Qt.callLater(root.imagesLoaded) }
            if (ok && op === "notify_settings") { root.status = tx("Настройки уведомлений сохранены"); Qt.callLater(root.notifyLoaded) }
        }
    }
    Connections {
        target: Backend
        function onBulk_result(action, json) {
            const r = JSON.parse(json)
            root.statusOk = r.failed === 0
            root.status = r.summary
            if (action === "delete") root.keysRemoved(r.ok_keys || [])
            else if (action === "copy_links") {
                if (r.urls.length > 0) { root.copyToClipboard(r.urls.join("\n")); root.status = root.tx("Скопировано ссылок") + ": " + r.urls.length }
            } else if (action === "open_links") root.openLinks(r.urls)
            else if (action === "compare" && r.text) compareDlg.openWith(r.text)
            else if (action === "restore") { root.status = root.tx("Объявления возвращены в списки") + ": " + r.ok; Qt.callLater(root.infoChanged) }
            if (r.failed > 0 && action !== "compare") resultDlg.openWith(r)
        }
    }
    // reference data answers (cities / categories) for the search dialog
    signal aiLoaded()
    signal notifyLoaded()
    signal imagesLoaded()
    property var tableWidths: ({})
    property string savedWidths: ""
    function toneColor(t) { return t === "good" ? th.good : t === "info" ? th.info : t === "warn" ? th.warn : t === "bad" ? th.bad : th.text }
    function verdictRu(s) {
        return s >= 90 ? tx("Очень выгодное") : s >= 80 ? tx("Выгодное") : s >= 60 ? tx("Потенциально интересное")
             : s >= 40 ? tx("Нейтральное") : s >= 20 ? tx("Сомнительное") : tx("Высокий риск")
    }
    function costRu(l) { return l === "high" ? tx("высокие") : l === "medium" ? tx("средние") : tx("низкие") }
    function stateRu(s) { return s === "new" ? tx("Новый") : s === "used" ? tx("Б.У.") : s === "damaged" ? tx("Повреждённый") : s === "refurbished" ? tx("Восстановленный") : "—" }
    function copyToClipboard(t) { clip.text = t; clip.selectAll(); clip.copy(); root.statusOk = true; root.status = tx("Скопировано в буфер обмена") }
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
        Backend.start()
        // language and theme first: everything below is drawn with them
        root.dict = JSON.parse(Backend.dictionary(Backend.language()))
        root.lang = Backend.language()
        const savedTheme = Backend.get_setting("ui.theme")
        if (themes[savedTheme]) themeKey = savedTheme
        reload()
        try {
            const ids = JSON.parse(Backend.get_setting("ui.open_searches") || "[]")
            root.openSearches = ids.filter(i => appState.searches.some(x => x.id === i))
        } catch (e) { root.openSearches = [] }
        try { root.tableWidths = JSON.parse(Backend.get_setting("table.widths") || "{}"); root.savedWidths = JSON.stringify(root.tableWidths) } catch (e) { root.tableWidths = ({}) }
        // restore the window size and the tab the user left open
        try {
            const w = JSON.parse(Backend.get_setting("ui.window") || "{}")
            if (w.w >= 900 && w.h >= 560) { width = Math.min(w.w, Screen.desktopAvailableWidth); height = Math.min(w.h, Screen.desktopAvailableHeight) }
            if (w.page && pageKeys.indexOf(w.page) >= 0) tabs.currentIndex = pageKeys.indexOf(w.page)
            else if (w.tab >= 0 && w.tab < 5) tabs.currentIndex = pageKeys.indexOf(["searches", "all", "ai", "tg", "settings"][w.tab])
        } catch (e) { }
    }
    onClosing: Backend.set_setting("ui.window", JSON.stringify({ w: width, h: height, page: pageKeys[tabs.currentIndex] }))

    header: TabBar {
        id: tabs
        IconTab { glyph: "search"; text: tx("Поиски") }
        IconTab { glyph: "list"; text: tx("Найденные объявления") }
        Repeater {
            model: root.openSearches
            delegate: TabButton {
                id: stab
                required property int modelData
                implicitHeight: 46
                contentItem: RowLayout {
                    spacing: 6
                    Item { Layout.fillWidth: true }
                    SvgIcon { name: "search"; size: 16; color: Qt.alpha(stab.palette.buttonText, 0.75); Layout.alignment: Qt.AlignVCenter }
                    Label { text: root.searchName(stab.modelData); elide: Text.ElideRight; Layout.maximumWidth: 180; font.bold: stab.checked; color: stab.palette.buttonText; Layout.alignment: Qt.AlignVCenter }
                    ToolButton {
                        implicitWidth: 26; implicitHeight: 26; padding: 0
                        contentItem: SvgIcon { name: "x"; size: 14; color: stab.palette.buttonText; anchors.centerIn: parent }
                        ToolTip.visible: hovered; ToolTip.delay: 400; ToolTip.text: root.tx("Закрыть вкладку поиска")
                        onClicked: root.closeSearch(stab.modelData)
                    }
                    Item { Layout.fillWidth: true }
                }
            }
        }
        IconTab { glyph: "sparkle"; text: tx("AI-анализ") }
        IconTab { glyph: "send"; text: tx("Telegram (боты и чаты)") }
        IconTab { glyph: "sliders"; text: tx("Настройки") }
    }

    // what the app is busy with right now: operations, polling OLX, AI analysis
    readonly property int checkingCount: appState.checking ? appState.checking.length : 0
    readonly property bool working: Backend.busy > 0 || aiState.running > 0 || checkingCount > 0
    readonly property string workText: {
        const parts = []
        if (checkingCount > 0) parts.push(tx("проверка поисков: ") + checkingCount)
        if (aiState.running > 0 || aiState.queued > 0) parts.push(tx("AI-анализ: в работе ") + aiState.running + tx(", в очереди ") + aiState.queued)
        if (Backend.busy > 0 && parts.length === 0) parts.push(tx("выполняется операция…"))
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
                color: root.statusOk ? palette.windowText : root.th.bad
                elide: Text.ElideRight
            }
        }
    }

    StackLayout {
        id: pages
        anchors.fill: parent
        currentIndex: tabs.currentIndex

        // ------------------------------------------------ searches
        ColumnLayout {
            anchors.margins: 12
            RowLayout {
                Layout.margins: 12
                IconButton { glyph: "plus"; highlighted: true; text: tx("Новый поиск"); onClicked: searchDlg.openNew() }
                Label { text: tx("Поддерживаются: ") + appState.domains.join(", "); opacity: 0.6 }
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
                    TapHandler { acceptedButtons: Qt.LeftButton; onDoubleTapped: root.openSearch(modelData.id) }
                    ColumnLayout {
                        anchors.fill: parent
                        RowLayout {
                            Label { text: "#" + modelData.id + "  " + modelData.name; font.bold: true; font.pixelSize: 16 }
                            Label {
                                text: modelData.active ? tx("▶ активен") : tx("⏸ пауза")
                                color: modelData.active ? root.th.good : root.th.muted
                            }
                            Label { visible: root.appState.checking.indexOf(modelData.id) >= 0; text: tx("⟳ проверяется…"); color: root.th.info }
                            Item { Layout.fillWidth: true }
                            IconButton { glyph: "list"; highlighted: true; text: tx("Результаты"); tip: tx("Открыть результаты этого поиска в отдельной вкладке"); onClicked: root.openSearch(modelData.id) }
                            IconButton { glyph: "refresh"; text: tx("Проверить"); onClicked: Backend.run_search(String(modelData.id)) }
                            IconButton { glyph: modelData.active ? "pause" : "play";
                                text: modelData.active ? tx("Пауза") : tx("Старт")
                                onClicked: Backend.set_search_active(String(modelData.id), !modelData.active)
                            }
                            IconButton { glyph: "edit"; text: tx("Править"); onClicked: searchDlg.openEdit(modelData) }
                            IconButton { glyph: "trash"; danger: true; text: tx("Удалить"); onClicked: Backend.delete_search(String(modelData.id)) }
                        }
                        Label {
                            Layout.fillWidth: true
                            wrapMode: Text.Wrap
                            text: modelData.domain + " · «" + modelData.query + "»"
                                + (modelData.min_price !== null ? " · " + tx("от") + " " + modelData.min_price : "")
                                + (modelData.max_price !== null ? " · " + tx("до") + " " + modelData.max_price : "")
                                + (modelData.city_name ? " · " + modelData.city_name + (modelData.distance ? " +" + modelData.distance + " " + tx("км") : "") : "")
                                + " · " + tx("каждые") + " " + Math.round(modelData.interval_s / 60) + " " + tx("мин")
                        }
                        Label {
                            text: tx("Получатель: ") + root.targetLabel(modelData.target_id)
                                + tx(" · в базе: ") + modelData.total_listings
                                + (modelData.seeded_at ? "" : tx(" · ожидает первого прогона"))
                            opacity: 0.7
                        }
                        Label {
                            visible: !!modelData.last_error
                            Layout.fillWidth: true
                            wrapMode: Text.Wrap
                            color: root.th.bad
                            text: "⚠ " + modelData.last_error
                        }
                    }
                }
                Label {
                    anchors.centerIn: parent
                    visible: appState.searches.length === 0
                    text: tx("Поисков пока нет")
                    opacity: 0.5
                }
            }
        }

        // ------------------------------------------------ all listings + one pane per opened search
        ListingsPane { searchId: 0 }
        Repeater {
            model: root.openSearches
            delegate: ListingsPane { required property int modelData; searchId: modelData }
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
                    title: tx("Подключение к модели")
                    Layout.fillWidth: true
                    Layout.margins: 12
                    GridLayout {
                        anchors.fill: parent
                        columns: 2
                        columnSpacing: 12
                        rowSpacing: 8

                        Label { text: tx("AI-анализ") }
                        Switch { id: enabledSw; text: checked ? tx("включён") : tx("выключен (мониторинг работает без него)") }
                        Label { text: tx("Провайдер") }
                        ComboBox { implicitHeight: 36; id: provBox; Layout.fillWidth: true; model: [tx("MCP-сервер"), tx("OpenAI-совместимый API"), tx("Ollama")] }
                        Label { text: provBox.currentIndex === 0 ? tx("Адрес MCP (HTTP)") : provBox.currentIndex === 1 ? tx("URL API (…/v1)") : tx("URL Ollama") }
                        TextField { implicitHeight: 36; id: endpointF; Layout.fillWidth: true; placeholderText: provBox.currentIndex === 0 ? "http://127.0.0.1:8000/mcp" : provBox.currentIndex === 1 ? "http://127.0.0.1:1234/v1" : "http://127.0.0.1:11434" }
                        Label { text: tx("Модель"); opacity: provBox.currentIndex === 0 ? 0.6 : 1 }
                        TextField { implicitHeight: 36; id: modelF; Layout.fillWidth: true; placeholderText: provBox.currentIndex === 0 ? tx("(необязательно, только подпись)") : tx("название модели") }
                        Label { text: tx("Команда MCP (stdio)"); visible: provBox.currentIndex === 0 }
                        TextField { implicitHeight: 36; id: cmdF; Layout.fillWidth: true; visible: provBox.currentIndex === 0; placeholderText: tx("например: npx -y my-mcp-server (вместо адреса)") }
                        Label { text: tx("Инструмент MCP"); visible: provBox.currentIndex === 0 }
                        TextField { implicitHeight: 36; id: toolF; Layout.fillWidth: true; visible: provBox.currentIndex === 0 }
                        Label { text: tx("Переменная с API-ключом"); visible: provBox.currentIndex === 1 }
                        TextField { implicitHeight: 36; id: keyEnvF; Layout.fillWidth: true; visible: provBox.currentIndex === 1; placeholderText: tx("имя переменной окружения, например OPENAI_API_KEY (сам ключ не хранится)") }
                        Label { text: tx("Макс. токенов ответа") }
                        SpinBox { implicitHeight: 36; id: tokSb; from: 256; to: 32768; stepSize: 256; value: 2048; editable: true }
                        Label { text: tx("Режим размышлений"); visible: provBox.currentIndex !== 0 }
                        TCheck { id: thinkCb; visible: provBox.currentIndex !== 0; text: tx("отключить (для моделей с thinking, например Qwen3)") }
                        Label { text: tx("Параллельных задач") }
                        SpinBox { implicitHeight: 36; id: parSb; from: 1; to: 8; value: 2; editable: true }
                        Label { text: tx("Запросов в минуту") }
                        SpinBox { implicitHeight: 36; id: rpmSb; from: 1; to: 600; value: 20; editable: true }
                        Label { text: tx("Тайм-аут, сек") }
                        SpinBox { implicitHeight: 36; id: toSb; from: 10; to: 600; value: 90; editable: true }
                        Label { text: tx("При снижении цены") }
                        TCheck { id: dropCb; checked: true; text: tx("анализировать повторно") }

                        Item { Layout.preferredHeight: 1 }
                        RowLayout {
                            IconButton { highlighted: true; glyph: "save"; text: tx("Сохранить"); onClicked: Backend.save_ai_settings(aiTab.collect()) }
                            IconButton { glyph: "check"; text: tx("Проверить подключение"); onClicked: { Backend.save_ai_settings(aiTab.collect()); Backend.test_ai() } }
                        }
                    }
                }

                GroupBox {
                    title: tx("Очередь и ошибки")
                    Layout.fillWidth: true
                    Layout.margins: 12
            ColumnLayout {
                id: queueView
                Layout.fillWidth: true

                Label {
                    font.bold: true
                    text: tx("Очередь анализа: в очереди ") + root.aiState.queued
                          + tx(", в работе ") + root.aiState.running
                          + tx(", с ошибкой ") + root.aiState.failed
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
                            text: modelData.status === "running" ? tx("▶ в работе")
                                : modelData.status === "failed" ? tx("✖ ошибка")
                                : tx("⏳ ожидает")
                            color: modelData.status === "failed" ? root.th.bad : palette.text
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
                    text: tx("Очередь пуста")
                }

                RowLayout {
                    IconButton { glyph: "refresh";
                        text: tx("Повторить ошибочные")
                        enabled: root.aiState.failed > 0
                        onClicked: Backend.ai_retry_failed()
                    }
                    IconButton { glyph: "trash"; danger: true;
                        text: tx("Очистить ошибки")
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
                    title: tx("Боты (нужен токен от @BotFather; ID бота определяется по токену)")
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
                            IconButton { highlighted: true; glyph: "plus"; text: tx("Добавить бота"); enabled: tokenField.text.length > 10; onClicked: Backend.add_bot(tokenField.text) }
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
                                    text: tx("приём команд")
                                    onToggled: Backend.set_bot_enabled(String(modelData.id), checked)
                                }
                                IconButton { glyph: "trash"; danger: true; text: tx("Удалить"); onClicked: Backend.delete_bot(String(modelData.id)) }
                            }
                        }
                    }
                }

                GroupBox {
                    id: notifyBox
                    title: tx("Какие уведомления слать в Telegram")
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

                        TCheck {
                            id: newCb
                            text: tx("Новые объявления")
                        }

                        TCheck {
                            id: notifyDropCb
                            text: tx("Снижение цены")
                        }

                        TCheck {
                            id: reCb
                            text: tx("Повторное появление объявления в выдаче")
                        }

                        RowLayout {
                            TCheck {
                                id: goodCb
                                text: tx("AI-оценка не ниже")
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
                            TCheck {
                                id: riskCb
                                text: tx("Высокий риск: AI-оценка ниже")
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
                                text: tx("или высокие скрытые затраты")
                                opacity: 0.7
                            }
                        }

                        IconButton { glyph: "save";
                            text: tx("Сохранить")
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
                    title: tx("Чаты (куда слать уведомления)")
                    Layout.fillWidth: true
                    Layout.margins: 12
                    ColumnLayout {
                        anchors.fill: parent
                        Label {
                            Layout.fillWidth: true
                            wrapMode: Text.Wrap
                            opacity: 0.7
                            text: tx("Напишите боту /start — чат появится здесь как «ожидает», подтвердите его. Бот принимает команды только от подтверждённых чатов. Либо добавьте Chat ID вручную.")
                        }
                        RowLayout {
                            ComboBox { implicitHeight: 36; id: botBox; model: appState.bots; textRole: "name"; valueRole: "id"; implicitWidth: 200 }
                            TextField { implicitHeight: 36; id: chatIdField; placeholderText: tx("Chat ID (напр. 123456 или -100…)"); Layout.fillWidth: true }
                            IconButton { glyph: "plus";
                                text: tx("Добавить чат")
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
                                    text: root.targetText(modelData)
                                }
                                Label { text: modelData.approved ? tx("✔ подтверждён") : tx("⏳ ожидает"); color: modelData.approved ? root.th.good : root.th.warn }
                                IconButton { highlighted: true; glyph: "check"; visible: !modelData.approved; text: tx("Подтвердить"); onClicked: Backend.approve_target(String(modelData.id), true) }
                                IconButton { glyph: "send"; visible: modelData.approved; text: tx("Тест"); onClicked: Backend.test_target(String(modelData.id)) }
                                IconButton { glyph: "trash"; danger: true; text: tx("Удалить"); onClicked: Backend.delete_target(String(modelData.id)) }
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
                Connections { target: root; function onInfoChanged() { settingsTab.load() } }

                GroupBox {
                    title: tx("Внешний вид");
                    Layout.fillWidth: true;
                    Layout.margins: 12

                    ColumnLayout {
                        anchors.fill: parent;
                        spacing: 8

                        RowLayout {
                            spacing: 12
                            Label { text: tx("Тема оформления"); Layout.preferredWidth: 160 }
                            ComboBox {
                                implicitHeight: 36
                                id: themeBox
                                implicitWidth: 260
                                model: root.themeKeys.map(k => root.themes[k].name)
                                currentIndex: Math.max(0, root.themeKeys.indexOf(root.themeKey))
                                onActivated: root.setTheme(root.themeKeys[currentIndex])
                            }
                            Rectangle { implicitWidth: 22; implicitHeight: 22; radius: 4; color: root.th.window; border.color: root.th.mid }
                            Rectangle { implicitWidth: 22; implicitHeight: 22; radius: 4; color: root.th.highlight; border.color: root.th.mid }
                            Rectangle { implicitWidth: 22; implicitHeight: 22; radius: 4; color: root.th.good; border.color: root.th.mid }
                        }
                        RowLayout {
                            spacing: 12
                            Label { text: tx("Язык интерфейса"); Layout.preferredWidth: 160 }
                            ComboBox {
                                implicitHeight: 36
                                id: langBox
                                implicitWidth: 260
                                readonly property var langs: JSON.parse(Backend.languages())
                                textRole: "name"
                                model: langs
                                currentIndex: Math.max(0, langs.findIndex(l => l.code === root.lang))
                                onActivated: root.setLanguage(langs[currentIndex].code)
                            }
                            Label { text: tx("Применяется сразу, без перезапуска"); opacity: 0.6 }
                        }

                        RowLayout {
                            Label { text: tx("Масштаб интерфейса") }
                            ComboBox {
                                implicitHeight: 36
                                id: scaleBox
                                model: ["75%", "100%", "125%", "150%", "175%", "200%"]
                            }
                            IconButton { glyph: "save";
                                text: tx("Сохранить");
                                onClicked: {
                                    Backend.set_setting("ui.scale", String(settingsTab.scales[scaleBox.currentIndex]));
                                    root.statusOk = true;
                                    root.status = tx("Масштаб сохранён: он применится после перезапуска приложения")
                                }
                            }
                        }

                        Label {
                            opacity: 0.7;
                            wrapMode: Text.Wrap;
                            Layout.fillWidth: true;
                            text: tx("Масштаб применяется при следующем запуске. Если задана переменная окружения QT_SCALE_FACTOR, она имеет приоритет.")
                        }
                    }
                }

                GroupBox {
                    title: tx("Таблица объявлений");
                    Layout.fillWidth: true;
                    Layout.margins: 12

                    ColumnLayout {
                        anchors.fill: parent;
                        spacing: 8

                        Label {
                            opacity: 0.7;
                            wrapMode: Text.Wrap;
                            Layout.fillWidth: true;
                            text: tx("Порядок и видимость столбцов, их ширина и сортировка запоминаются автоматически.")
                        }
                        IconButton { glyph: "undo";
                            text: tx("Сбросить настройки таблицы");
                            onClicked: {
                                root.layoutReset();
                                root.tableWidths = ({});
                                root.savedWidths = "{}";
                                root.statusOk = true;
                                root.status = tx("Настройки таблицы сброшены")
                            }
                        }
                    }
                }

                GroupBox {
                    title: tx("Удалённые объявления")
                    Layout.fillWidth: true
                    Layout.margins: 12
                    ColumnLayout {
                        anchors.fill: parent
                        spacing: 8
                        Label {
                            Layout.fillWidth: true
                            wrapMode: Text.Wrap
                            opacity: 0.7
                            text: tx("Удалённые объявления скрыты из всех списков, а поиски больше их не обновляют и не присылают о них уведомления. История цены сохраняется.")
                        }
                        RowLayout {
                            Label { text: tx("Сейчас скрыто объявлений") + ": " + (settingsTab.info.excluded || 0) }
                            IconButton { glyph: "undo"; text: tx("Вернуть все"); enabled: (settingsTab.info.excluded || 0) > 0; onClicked: { root.bulkPane = null; Backend.restore_excluded() } }
                        }
                    }
                }

                GroupBox {
                    id: imagesBox
                    title: tx("Изображения объявлений")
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

                        TCheck {
                            id: imgCardCb
                            text: tx("Показывать изображения в карточке объявления (первое и второе)")
                        }

                        TCheck {
                            id: imgTgCb
                            text: tx("Прикреплять изображения (до двух) к уведомлениям Telegram")
                        }

                        Label {
                            Layout.fillWidth: true
                            wrapMode: Text.Wrap
                            opacity: 0.7
                            text: tx("Изображения не скачиваются и не сохраняются на диск: карточка загружает их напрямую по ссылке, а в Telegram отправляется только ссылка (картинку загружает сам Telegram). Если картинка недоступна, карточка и уведомление работают без неё. Настройка не влияет на сбор объявлений.")
                        }

                        IconButton { glyph: "save";
                            text: tx("Сохранить")
                            onClicked: Backend.save_image_settings(JSON.stringify({ card: imgCardCb.checked, telegram: imgTgCb.checked }))
                        }
                    }
                }

                GroupBox {
                    title: tx("О программе");
                    Layout.fillWidth: true;
                    Layout.margins: 12

                    ColumnLayout {
                        anchors.fill: parent;
                        spacing: 4

                        Label {
                            Layout.fillWidth: true;
                            wrapMode: Text.Wrap;
                            text: tx("OLX Radar ") + (settingsTab.info.version || "")
                        }
                        Label {
                            Layout.fillWidth: true;
                            wrapMode: Text.Wrap;
                            text: tx("Данные и база: ") + (settingsTab.info.data_dir || "")
                        }
                        Label {
                            Layout.fillWidth: true;
                            wrapMode: Text.Wrap;
                            text: tx("Язык интерфейса") + ": " + (JSON.parse(Backend.languages()).find(l => l.code === root.lang) || { name: "" }).name
                        }
                        Label {
                            opacity: 0.7;
                            Layout.fillWidth: true;
                            wrapMode: Text.Wrap;
                            text: tx("Идеи и алгоритмы из открытых проектов MIT перечислены в файле NOTICE.")
                        }
                    }
                }
            }
        }
    }

    // ------------------------------------------------ add / edit dialog
    Dialog {
        id: searchDlg
        title: editId > 0 ? tx("Правка поиска #") + editId : tx("Новый поиск")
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
            IconButton { highlighted: true; glyph: "save"; text: tx("Сохранить"); DialogButtonBox.buttonRole: DialogButtonBox.ActionRole; onClicked: searchDlg.save() }
            IconButton { glyph: "x"; text: tx("Отмена"); DialogButtonBox.buttonRole: DialogButtonBox.RejectRole; onClicked: searchDlg.close() }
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

                Label { text: tx("Сайт") }
                ComboBox {
                    implicitHeight: 36
                    id: domBox
                    model: appState.domains
                    Layout.fillWidth: true
                    onActivated: searchDlg.domainChanged()
                }
                Label { text: tx("Запрос") }
                TextField { implicitHeight: 36; id: queryF; Layout.fillWidth: true; placeholderText: "iphone 12" }
                Label { text: tx("Название") }
                TextField { implicitHeight: 36; id: nameF; Layout.fillWidth: true; placeholderText: tx("(как запрос)") }
                Label { text: tx("Цена от / до") }
                RowLayout {
                    TextField { implicitHeight: 36; id: minF; Layout.fillWidth: true; placeholderText: tx("мин") }
                    TextField { implicitHeight: 36; id: maxF; Layout.fillWidth: true; placeholderText: tx("макс") }
                }

                Label { text: tx("Города"); Layout.alignment: Qt.AlignTop }
                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: 6

                    Label { text: tx("Выбрано для поиска:"); font.bold: true }
                    Label {
                        visible: searchDlg.selCities.length === 0 && searchDlg.region === null
                        text: tx("вся страна (ничего не выбрано)")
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
                                tip: tx("Убрать город из поиска")
                                text: modelData.name
                                onClicked: { const a = searchDlg.selCities.slice(); a.splice(index, 1); searchDlg.selCities = a }
                            }
                        }
                        IconButton {
                            visible: searchDlg.region !== null
                            glyph: "x"
                            iconSize: 14
                            implicitHeight: 32
                            tip: tx("Убрать регион из поиска")
                            text: tx("регион ") + (searchDlg.region ? searchDlg.region.name : "")
                            onClicked: searchDlg.region = null
                        }
                    }

                    RowLayout {
                        TextField {
                            implicitHeight: 36
                            id: cityQ
                            Layout.fillWidth: true
                            placeholderText: tx("введите название города или региона")
                            onAccepted: if (text.length > 1) Backend.find_cities(domBox.currentText, text)
                            onTextChanged: if (text.length === 0) { root.cityResults = []; root.cityQueried = false }
                        }
                        IconButton { glyph: "search"; text: tx("Найти"); enabled: cityQ.text.length > 1; onClicked: Backend.find_cities(domBox.currentText, cityQ.text) }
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
                                    ? tx("Ничего не найдено. Проверьте написание.")
                                    : tx("Найдено вариантов: ") + root.cityResults.length + tx(". Нажмите «＋ город», чтобы добавить нужный.")
                            }
                            Repeater {
                                model: root.cityResults.slice(0, 8)
                                delegate: RowLayout {
                                    required property var modelData
                                    Layout.fillWidth: true
                                    Label { Layout.fillWidth: true; elide: Text.ElideRight; text: modelData.name + (modelData.municipality ? " (" + modelData.municipality + ")" : "") + (modelData.region ? " — " + modelData.region : "") }
                                    IconButton { glyph: "plus";
                                        text: tx("город")
                                        enabled: searchDlg.selCities.every(c => c.id !== modelData.id)
                                        onClicked: {
                                            searchDlg.selCities = searchDlg.selCities.concat([{ id: modelData.id, name: modelData.name }])
                                            // done with this lookup: hide suggestions so they are not mistaken for selections
                                            root.cityResults = []; root.cityQueried = false; cityQ.text = ""
                                        }
                                    }
                                    IconButton { glyph: "pin";
                                        visible: modelData.region_id !== null
                                        text: tx("весь регион")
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
                                text: tx("Показаны первые 8 — уточните запрос, чтобы сузить список.")
                            }
                        }
                    }
                }
                Label { text: tx("Радиус, км") }
                TextField { implicitHeight: 36; id: distF; Layout.fillWidth: true; placeholderText: tx("для выбранных городов") }

                Label { text: tx("Категории") }
                RowLayout {
                    Layout.fillWidth: true
                    Label {
                        Layout.fillWidth: true
                        elide: Text.ElideRight
                        text: searchDlg.selCats.length ? searchDlg.selCats.map(c => c.name).join(", ") : tx("все категории")
                    }
                    IconButton { glyph: "list"; text: tx("Выбрать…"); onClicked: catDlg.openFor(domBox.currentText) }
                }

                Label { text: tx("Состояние") }
                RowLayout {
                    TCheck { id: newBox; text: tx("Новый") }
                    TCheck { id: usedBox; text: tx("Б.У.") }
                }
                Label { text: tx("Продавец") }
                ComboBox { implicitHeight: 36; id: sellerBox; Layout.fillWidth: true; model: [tx("любой"), tx("частное лицо"), tx("компания")] }
                Label { text: tx("Обмен") }
                ComboBox { implicitHeight: 36; id: exchBox; Layout.fillWidth: true; model: [tx("не важно"), tx("только обмен"), tx("скрыть обмен")] }
                Label { text: tx("Опубликовано") }
                ComboBox { implicitHeight: 36; id: pubBox; Layout.fillWidth: true; model: [tx("за всё время"), tx("за 24 часа"), tx("за 7 дней"), tx("за 30 дней")] }
                Label { text: tx("Исключить слова") }
                TextField { implicitHeight: 36; id: exclF; Layout.fillWidth: true; placeholderText: tx("через запятую: etui, case") }
                Label { text: tx("Сортировка") }
                ComboBox { implicitHeight: 36; id: sortBox; Layout.fillWidth: true; model: [tx("Новые"), tx("Дешевле"), tx("Дороже"), tx("Релевантность")] }
                Label { text: tx("Интервал, мин") }
                SpinBox { implicitHeight: 36; id: intF; from: 1; to: 1440; value: 5; editable: true }
                Label { text: tx("Снижение цены") }
                TCheck { id: dropsBox; checked: true; text: tx("уведомлять") }
                Label { text: tx("Получатель") }
                ComboBox {
                    implicitHeight: 36
                    id: tgtBox
                    Layout.fillWidth: true
                    model: [tx("— никому —")].concat(root.approvedTargets().map(t => root.targetText(t)))
                }
            }
        }
    }

    // ------------------------------------------------ category picker
    Dialog {
        id: catDlg
        title: tx("Категории")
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
            IconButton { glyph: "refresh"; text: tx("Обновить список"); DialogButtonBox.buttonRole: DialogButtonBox.ResetRole; onClicked: { root.catBusy = true; Backend.load_categories(catDlg.domain, true) } }
            IconButton { highlighted: true; glyph: "check"; text: tx("Готово"); DialogButtonBox.buttonRole: DialogButtonBox.AcceptRole; onClicked: catDlg.close() }
        }

        ColumnLayout {
            anchors.fill: parent
            TextField { implicitHeight: 36; id: catFilter; Layout.fillWidth: true; placeholderText: tx("поиск по названию…") }
            BusyIndicator { visible: root.catBusy; running: root.catBusy; Layout.alignment: Qt.AlignHCenter }
            ListView {
                Layout.fillWidth: true
                Layout.fillHeight: true
                clip: true
                model: root.catAll.filter(c => catFilter.text === "" || c.name.toLowerCase().indexOf(catFilter.text.toLowerCase()) >= 0)
                delegate: RowLayout {
                    required property var modelData
                    width: ListView.view.width
                    TCheck {
                        Layout.fillWidth: true
                        leftPadding: (modelData.depth - 1) * 20
                        text: modelData.name
                        checked: catDlg.isSel(modelData.id)
                        onToggled: catDlg.toggle(modelData, checked)
                    }
                    IconButton { glyph: "chevron-down";
                        // level-2 and deeper nodes can have children that are loaded on demand
                        visible: modelData.depth >= 2 && !root.catAll.some(c => c.parent_id === modelData.id) && catDlg.expanded.indexOf(modelData.id) < 0
                        text: tx("подкатегории")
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
        property var pane: null
        function openFor(p, requestJson, fmt) {
            pane = p
            pendingRequest = requestJson
            nameFilters = fmt === "xlsx" ? [tx("Excel (*.xlsx)")] : [tx("CSV (*.csv)")]
            defaultSuffix = fmt
            currentFile = StandardPaths.writableLocation(StandardPaths.DocumentsLocation) + "/olx-radar-" + Qt.formatDate(new Date(), "yyyy-MM-dd") + "." + fmt
            open()
        }
        onAccepted: pane.listingModel.export_to(selectedFile.toString(), pendingRequest)
    }

    Dialog {
        id: exportDlg
        title: tx("Экспорт объявлений")
        modal: true
        parent: Overlay.overlay
        anchors.centerIn: parent
        width: 520
        height: Math.min(660, root.height - 40)

        property var items: []
        property int selectedCount: 0
        property var pane: null

        function openIt(p, selectedOnly) {
            pane = p;
            items = JSON.parse(p.listingModel.export_columns());
            selectedCount = p.checkedCount;
            fmtBox.currentIndex = 0;
            modeBox.currentIndex = selectedOnly ? 2 : 1;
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
                selected: pane.keys()
            });
        }

        footer: DialogButtonBox {
            IconButton { glyph: "download";
                text: tx("Выбрать файл и экспортировать")
                DialogButtonBox.buttonRole: DialogButtonBox.ActionRole
                enabled: exportDlg.items.some(c => c.visible) && (modeBox.currentIndex !== 2 || exportDlg.selectedCount > 0)
                onClicked: {
                    exportDlg.close();
                    saveDlg.openFor(exportDlg.pane, exportDlg.requestJson(), fmtBox.currentIndex === 0 ? "xlsx" : "csv");
                }
            }
            IconButton { glyph: "x";
                text: tx("Отмена")
                DialogButtonBox.buttonRole: DialogButtonBox.RejectRole
                onClicked: exportDlg.close()
            }
        }

        contentItem: ColumnLayout {
            spacing: 8

            RowLayout {
                Label { text: tx("Формат") }
                ComboBox {
                    implicitHeight: 36
                    id: fmtBox
                    Layout.fillWidth: true
                    model: [tx("XLSX (Excel)"), tx("CSV")]
                }
            }

            RowLayout {
                Label { text: tx("Что экспортировать") }
                ComboBox {
                    implicitHeight: 36
                    id: modeBox
                    Layout.fillWidth: true
                    model: [tx("Все объявления"), tx("Текущая выборка"), tx("Выбранные"), tx("Только AI ≥ 80"), tx("С AI-анализом"), tx("Без AI-анализа")]
                }
            }

            Label {
                visible: modeBox.currentIndex === 2
                opacity: 0.7
                text: tx("Выбрано объявлений: ") + exportDlg.selectedCount
            }

            RowLayout {
                visible: fmtBox.currentIndex === 1
                Label { text: tx("Разделитель") }
                ComboBox {
                    implicitHeight: 36
                    id: delimBox
                    model: [tx("запятая"), tx("точка с запятой"), tx("табуляция")]
                }
                TCheck {
                    id: bomCb
                    checked: true
                    text: tx("UTF-8 BOM (для Excel)")
                }
            }

            Label {
                text: tx("Столбцы")
                font.bold: true
            }

            ListView {
                Layout.fillWidth: true
                Layout.fillHeight: true
                clip: true
                model: exportDlg.items
                ScrollBar.vertical: ScrollBar {}
                delegate: TCheck {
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
        title: tx("Столбцы таблицы")
        modal: true
        parent: Overlay.overlay
        anchors.centerIn: parent
        width: 420
        height: 520

        property var items: []
        property var pane: null

        function openIt(p) {
            pane = p
            items = JSON.parse(p.listingModel.all_columns())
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
                text: tx("Применить")
                DialogButtonBox.buttonRole: DialogButtonBox.ActionRole
                onClicked: {
                    var keys = colDlg.items.filter(c => c.visible).map(c => c.key)
                    if (keys.length === 0) {
                        root.statusOk = false
                        root.status = tx("Нужен хотя бы один столбец")
                        return
                    }
                    root.columnsApplied(JSON.stringify(keys))
                    colDlg.close()
                }
            }
            IconButton { glyph: "x";
                text: tx("Отмена")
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
                TCheck {
                    Layout.fillWidth: true
                    text: modelData.label
                    checked: modelData.visible
                    onToggled: colDlg.setVisible(index, checked)
                }
                IconButton { glyph: "chevron-up";
                    text: ""; tip: tx("Выше")
                    enabled: index > 0
                    onClicked: colDlg.move(index, -1)
                }
                IconButton { glyph: "chevron-down";
                    text: ""; tip: tx("Ниже")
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
        property var pane: null
        title: d ? d.row.title : ""

        function openFor(p, key) {
            pane = p
            const j = p.listingModel.details(key)
            if (j === "") { root.statusOk = false; root.status = tx("Объявление больше недоступно"); return }
            d = JSON.parse(j)
            open()
        }
        footer: DialogButtonBox {
            IconButton { glyph: "sparkle"; text: tx("Анализировать (AI)"); DialogButtonBox.buttonRole: DialogButtonBox.ActionRole; onClicked: Backend.analyze_keys(JSON.stringify([card.d.row.domain + ":" + card.d.row.listing_id])) }
            IconButton { glyph: "external"; text: tx("Открыть на OLX"); DialogButtonBox.buttonRole: DialogButtonBox.ActionRole; onClicked: Qt.openUrlExternally(card.d.row.url) }
            IconButton { glyph: "x"; text: tx("Закрыть"); DialogButtonBox.buttonRole: DialogButtonBox.RejectRole; onClicked: card.close() }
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
                        text: tx("Изображения отключены в настройках")
                    }

                    Label {
                        visible: imageStrip.shown && imageStrip.urls.length === 0
                        opacity: 0.6
                        text: tx("В объявлении нет изображений")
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
                                    text: tx("Изображение недоступно")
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
                    text: card.d && card.d.row.price !== null ? card.d.row.price.toLocaleString(Qt.locale("ru_RU"), "f", card.d.row.price % 1 === 0 ? 0 : 2) + " " + (card.d.row.currency || "") : tx("цена не указана")
                }
                GridLayout {
                    Layout.fillWidth: true
                    columns: 2
                    columnSpacing: 14
                    Label { text: tx("Состояние"); opacity: 0.7 }
                    Label { text: card.d ? root.stateRu(card.d.row.state) : "" }
                    Label { text: tx("Статус"); opacity: 0.7 }
                    Label { text: card.d ? tx(({ new: "Новое", watch: "Наблюдаю", contacted: "Связался", rejected: "Отклонено", done: "Завершено" })[card.d.row.status] || "Новое") : "" }
                    Label { text: tx("Обмен"); opacity: 0.7 }
                    Label { text: card.d ? (card.d.row.exchange === true ? tx("Да") : card.d.row.exchange === false ? tx("Нет") : tx("Неизвестно")) : "" }
                    Label { text: tx("Продавец"); opacity: 0.7 }
                    Label { text: card.d ? ((card.d.row.seller || "—") + (card.d.row.business === true ? tx(" (компания)") : "")) : "" }
                    Label { text: tx("Город"); opacity: 0.7 }
                    Label { text: card.d ? (card.d.row.city || "—") : "" }
                    Label { text: tx("Источник"); opacity: 0.7 }
                    Label { text: card.d ? card.d.row.domain : "" }
                    Label { text: tx("Ссылка"); opacity: 0.7 }
                    Label { Layout.fillWidth: true; elide: Text.ElideMiddle; text: card.d ? card.d.row.url : "" }
                }

                Label { text: tx("История цены"); font.bold: true }
                Label { visible: card.d && card.d.history.length <= 1; opacity: 0.6; text: tx("Цена не менялась") }
                Repeater {
                    model: card.d && card.d.history.length > 1 ? card.d.history : []
                    delegate: Label { required property var modelData; text: modelData[0].substring(0, 16).replace("T", " ") + "   " + (modelData[1] === null ? "—" : modelData[1]) }
                }

                Label { text: tx("AI-анализ"); font.bold: true }
                Label { visible: card.d && card.d.row.ai === null; opacity: 0.6; text: tx("Объявление ещё не анализировалось") }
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
                        Label { visible: card.d && card.d.row.ai && card.d.row.ai.pros.length > 0; font.bold: true; text: tx("Преимущества") }
                        Label { visible: card.d && card.d.row.ai && card.d.row.ai.pros.length > 0; Layout.fillWidth: true; wrapMode: Text.Wrap; text: card.d && card.d.row.ai ? "• " + card.d.row.ai.pros.join("\n• ") : "" }
                        Label { visible: card.d && card.d.row.ai && card.d.row.ai.risks.length > 0; font.bold: true; text: tx("Риски") }
                        Label { visible: card.d && card.d.row.ai && card.d.row.ai.risks.length > 0; Layout.fillWidth: true; wrapMode: Text.Wrap; text: card.d && card.d.row.ai ? "• " + card.d.row.ai.risks.join("\n• ") : "" }
                        Label { font.bold: true; text: card.d && card.d.row.ai ? tx("Скрытые затраты: ") + root.costRu(card.d.row.ai.cost_level) : "" }
                        Label { visible: card.d && card.d.row.ai && card.d.row.ai.hidden_costs.length > 0; Layout.fillWidth: true; wrapMode: Text.Wrap; text: card.d && card.d.row.ai ? "• " + card.d.row.ai.hidden_costs.join("\n• ") : "" }
                        Label { opacity: 0.6; text: card.d && card.d.row.ai ? tx("Уверенность модели: ") + Math.round(card.d.row.ai.confidence * 100) + "%  ·  " + card.d.row.ai.model : "" }
                    }
                }

                Label { text: tx("Описание"); font.bold: true }
                Label { Layout.fillWidth: true; wrapMode: Text.Wrap; text: card.d && card.d.description_text !== "" ? card.d.description_text : tx("Описание отсутствует") }
            }
        }
    }

    // ------------------------------------------------ bulk: confirm delete, results, comparison, many links
    Dialog {
        id: deleteDlg
        title: tx("Удалить объявления?")
        modal: true
        parent: Overlay.overlay
        anchors.centerIn: parent
        width: Math.min(520, root.width - 40)
        property var keys: []
        property int hidden: 0
        function openFor(list, hiddenCount) { keys = list; hidden = hiddenCount; open() }
        footer: DialogButtonBox {
            IconButton { glyph: "trash"; danger: true; text: tx("Удалить"); DialogButtonBox.buttonRole: DialogButtonBox.AcceptRole; onClicked: { Backend.bulk_delete(JSON.stringify(deleteDlg.keys)); deleteDlg.close() } }
            IconButton { glyph: "x"; text: tx("Отмена"); DialogButtonBox.buttonRole: DialogButtonBox.RejectRole; onClicked: deleteDlg.close() }
        }
        contentItem: ColumnLayout {
            spacing: 8
            Label { Layout.fillWidth: true; wrapMode: Text.Wrap; font.bold: true; text: tx("Будет удалено объявлений") + ": " + deleteDlg.keys.length }
            Label { Layout.fillWidth: true; wrapMode: Text.Wrap; visible: deleteDlg.hidden > 0; color: root.th.warn; text: tx("Из них скрыто текущим фильтром") + ": " + deleteDlg.hidden }
            Label { Layout.fillWidth: true; wrapMode: Text.Wrap; opacity: 0.8; text: tx("Объявления исчезнут из всех списков, а поиски перестанут их обновлять и присылать о них уведомления. Вернуть их можно в Настройках.") }
        }
    }

    Dialog {
        id: resultDlg
        title: tx("Результат операции")
        modal: true
        parent: Overlay.overlay
        anchors.centerIn: parent
        width: Math.min(640, root.width - 40)
        height: Math.min(460, root.height - 40)
        property var r: ({ ok: 0, failed: 0, summary: "", failures: [] })
        function openWith(res) { r = res; open() }
        footer: DialogButtonBox {
            IconButton { glyph: "copy"; text: tx("Копировать"); DialogButtonBox.buttonRole: DialogButtonBox.ActionRole; onClicked: root.copyToClipboard(resultDlg.r.details || "") }
            IconButton { glyph: "check"; highlighted: true; text: tx("Закрыть"); DialogButtonBox.buttonRole: DialogButtonBox.AcceptRole; onClicked: resultDlg.close() }
        }
        contentItem: ColumnLayout {
            spacing: 8
            Label { Layout.fillWidth: true; wrapMode: Text.Wrap; font.bold: true; text: resultDlg.r.summary }
            Label { opacity: 0.7; text: tx("Успешно") + ": " + resultDlg.r.ok + " · " + tx("с ошибками") + ": " + resultDlg.r.failed }
            ListView {
                Layout.fillWidth: true
                Layout.fillHeight: true
                clip: true
                spacing: 4
                model: resultDlg.r.failures
                ScrollBar.vertical: ScrollBar {}
                delegate: ColumnLayout {
                    required property var modelData
                    width: ListView.view.width
                    Label { text: modelData.key; font.bold: true }
                    Label { Layout.fillWidth: true; wrapMode: Text.Wrap; color: root.th.bad; text: modelData.error }
                }
            }
        }
    }

    Dialog {
        id: compareDlg
        title: tx("Сравнение объявлений (AI)")
        modal: true
        parent: Overlay.overlay
        anchors.centerIn: parent
        width: Math.min(760, root.width - 40)
        height: Math.min(640, root.height - 40)
        property string text: ""
        function openWith(t) { text = t; open() }
        footer: DialogButtonBox {
            IconButton { glyph: "copy"; text: tx("Копировать"); DialogButtonBox.buttonRole: DialogButtonBox.ActionRole; onClicked: root.copyToClipboard(compareDlg.text) }
            IconButton { glyph: "check"; highlighted: true; text: tx("Закрыть"); DialogButtonBox.buttonRole: DialogButtonBox.AcceptRole; onClicked: compareDlg.close() }
        }
        contentItem: ScrollView {
            clip: true
            TextArea { readOnly: true; wrapMode: TextEdit.Wrap; text: compareDlg.text; selectByMouse: true; background: null }
        }
    }

    Dialog {
        id: openLinksDlg
        title: tx("Открыть ссылки")
        modal: true
        parent: Overlay.overlay
        anchors.centerIn: parent
        width: Math.min(480, root.width - 40)
        property var urls: []
        readonly property int limit: 30
        function openFor(list) { urls = list; open() }
        footer: DialogButtonBox {
            IconButton { glyph: "external"; highlighted: true; text: tx("Открыть"); DialogButtonBox.buttonRole: DialogButtonBox.AcceptRole; onClicked: { const u = openLinksDlg.urls.slice(0, openLinksDlg.limit); u.forEach(x => Qt.openUrlExternally(x)); root.statusOk = true; root.status = root.tx("Открыто ссылок") + ": " + u.length; openLinksDlg.close() } }
            IconButton { glyph: "x"; text: tx("Отмена"); DialogButtonBox.buttonRole: DialogButtonBox.RejectRole; onClicked: openLinksDlg.close() }
        }
        contentItem: ColumnLayout {
            Label { Layout.fillWidth: true; wrapMode: Text.Wrap; text: tx("Будет открыто ссылок в браузере") + ": " + Math.min(openLinksDlg.urls.length, openLinksDlg.limit) + (openLinksDlg.urls.length > openLinksDlg.limit ? " (" + tx("максимум за раз") + ": " + openLinksDlg.limit + ")" : "") }
        }
    }
}
