import QtQuick
import QtQuick.Controls.Fusion
import QtQuick.Layouts
import QtQuick.Dialogs
import QtQuick.Shapes
import QtCore
import olx_radars_qt

ApplicationWindow {
    id: root
    // never larger than the screen (a 1366×768 laptop must not get a window that sticks out)
    width: Math.min(1280, Screen.desktopAvailableWidth * 0.96)
    height: Math.min(800, Screen.desktopAvailableHeight * 0.92)
    visible: true
    title: tx("OLX-RadaRS-QT")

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

    // ------------------------------------------------ help, teaching hints, confirmation
    property bool hintsOn: true
    property string diagCategory: ""
    property var diagEvents: []
    function diagReload() { try { diagEvents = JSON.parse(Backend.diag_list(diagCategory)) } catch (e) { diagEvents = [] } }
    property var helpTopics: []
    function openHelp(id) { helpDlg.openAt(id) }
    function setHints(on) { hintsOn = on; Backend.set_setting("ui.hints", on ? "1" : "0") }
    function confirm(message, okText, action) { confirmDlg.ask(message, okText, action) }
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
        Accessible.role: Accessible.Button
        Accessible.name: text !== "" ? text : tip
        // own background: Fusion tints "highlighted" buttons so lightly that light themes lose them
        background: Rectangle {
            readonly property color base: ib.highlighted ? root.th.highlight : root.th.button
            radius: 4
            opacity: ib.enabled ? 1 : 0.55
            color: ib.down ? Qt.darker(base, 1.15) : ib.hovered ? Qt.lighter(base, 1.08) : base
            border.width: ib.visualFocus ? 2 : 1
            border.color: ib.visualFocus ? (ib.highlighted ? root.th.text : root.th.highlight) : ib.highlighted ? Qt.darker(root.th.highlight, 1.25) : root.th.mid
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
        /// name and tooltip of a box without a label
        property string tip: ""
        spacing: 8
        Accessible.name: text !== "" ? text : tip
        ToolTip.visible: hovered && tip !== ""
        ToolTip.delay: 400
        ToolTip.text: tip
        indicator: Rectangle {
            implicitWidth: 20
            implicitHeight: 20
            x: tc.leftPadding
            y: tc.topPadding + (tc.availableHeight - height) / 2
            radius: 4
            color: tc.checkState !== Qt.Unchecked ? root.th.highlight : root.th.base
            border.width: 2
            border.color: tc.visualFocus ? root.th.text : tc.checkState !== Qt.Unchecked ? root.th.highlight : root.th.muted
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
        property string tip: ""
        implicitHeight: 46
        width: root.iconTabWidth
        Accessible.role: Accessible.PageTab
        Accessible.name: text !== "" ? text : tip
        ToolTip.visible: hovered && tip !== ""
        ToolTip.delay: 300
        ToolTip.text: tip
        contentItem: Item {
            Rectangle { anchors.fill: parent; visible: it.visualFocus; radius: 4; color: "transparent"; border.width: 2; border.color: root.th.highlight }
            SvgIcon { anchors.centerIn: parent; name: it.glyph; size: 22; color: it.checked ? it.palette.buttonText : Qt.alpha(it.palette.buttonText, 0.65) }
        }
    }

    // "?" button: opens the help on a topic. Hidden when the user turned the teaching hints off.
    component HelpButton: ToolButton {
        id: hb
        property string topic: "start"
        readonly property var topicInfo: root.helpTopics.find(t => t.id === topic) || null
        visible: root.hintsOn
        Accessible.role: Accessible.Button
        Accessible.name: topicInfo && root.lang !== "" ? root.tx(topicInfo.title) : root.tx("Справка: нажмите, чтобы открыть подробное описание")
        implicitWidth: 26
        implicitHeight: 26
        padding: 0
        contentItem: Label { text: "?"; horizontalAlignment: Text.AlignHCenter; verticalAlignment: Text.AlignVCenter; font.bold: true; color: root.th.highlight }
        background: Rectangle { radius: 13; color: hb.hovered ? Qt.alpha(root.th.highlight, 0.18) : "transparent"; border.color: hb.visualFocus ? root.th.text : root.th.highlight; border.width: hb.visualFocus ? 2 : 1 }
        ToolTip.visible: hovered
        ToolTip.delay: 300
        ToolTip.text: root.tx("Справка: нажмите, чтобы открыть подробное описание")
        onClicked: root.openHelp(topic)
    }

    // short explanation under a setting (hidden together with the "?" buttons)
    component Hint: Label {
        visible: root.hintsOn
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        opacity: 0.7
        font.pixelSize: 12
    }

    // ------------------------------------------------ listings pane (one per tab: all listings or a single search)
    component ListingsPane: ColumnLayout {
        id: pane
        /// 0 = every search; otherwise the pane shows (and filters) this search only.
        property int searchId: 0
        /// the Favorites tab: only starred listings, whatever the filter bar says
        property bool favoritesOnly: false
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
        /// the search picked in the filter bar (the combo box forgets it when the list of searches is rebuilt)
        property int filterSearchId: 0
        /// the one search on screen, 0 when there are several
        readonly property int shownId: searchId > 0 ? searchId : favoritesOnly ? 0 : filterSearchId > 0 ? filterSearchId
            : root.appState.searches.length === 1 ? root.appState.searches[0].id : 0
        readonly property var shownSearch: shownId > 0 ? (root.appState.searches.find(x => x.id === shownId) || null) : null
        /// loading state of that search (from the snapshot)
        readonly property var load: shownSearch ? ((root.appState.loading || {})[String(shownId)] || null) : null
        /// answer of Backend.figures for the searches on screen
        property var fig: null
        /// page number -> scroll position it was left at
        property var pageScroll: ({})
        spacing: 6
        function tx(s) { return root.tx(s) }
        function txf(s) {
            let r = tx(s)
            for (let i = 1; i < arguments.length; ++i) r = r.replace("{" + (i - 1) + "}", arguments[i])
            return r
        }
        onVisibleChanged: if (visible) { refreshKeepingScroll(); recount(); refreshFigures() }

        ListingsModel { id: lm }
        // not Qt.callLater: a timer dies with its pane, a queued call would outlive a closed tab
        Timer { id: refreshTimer; interval: 0; onTriggered: pane.refreshKeepingScroll() }

        // the figures cost more than the table: at most once a second, however often the state changes
        Timer { id: figTimer; interval: 1000; onTriggered: if (pane.visible) pane.refreshFigures() }

        Connections { target: Backend; function onState_changed() { if (pane.visible) { refreshTimer.restart(); if (!figTimer.running) figTimer.start() } } }
        Connections { target: lm; function onSort_changed() { pane.firstPageTop() } }
        Connections { target: lm; function onPage_changed() { if (!pageBox.activeFocus) pageBox.text = String(lm.page) } }
        Connections { target: lm; function onColumns_changed() { pane.cols = JSON.parse(lm.columns_json); Qt.callLater(table.forceLayout) } }
        Connections { target: lm; function onStats_changed() { Qt.callLater(pane.recount) } }
        Connections { target: lm; function onModelReset() { Qt.callLater(pane.recount) } }
        Connections { target: lm; function onExport_done(ok, message) { root.statusOk = ok; root.status = message } }
        Connections { target: root; function onLangChanged() { pane.cols = JSON.parse(lm.columns_json); lm.refresh() } }
        Connections { target: root; function onColumnsApplied(json) { lm.set_columns(json) } }
        Connections { target: root; function onLayoutReset() { lm.reset_layout() } }
        Connections { target: root; function onKeysRemoved(keys) { pane.uncheck(keys) } }

        // new data (older results loaded, a poll) resets the model: stay at the same place in the table
        function refreshKeepingScroll() {
            const x = table.contentX, y = table.contentY
            lm.refresh()
            table.forceLayout()
            table.contentX = x
            table.contentY = Math.max(0, Math.min(y, table.contentHeight - table.height))
        }

        // ---- pages (all local: the model holds everything that matches)
        function goPage(n) {
            const target = Math.max(1, Math.min(n, lm.pages))
            if (target === lm.page) return
            pageScroll[lm.page] = table.contentY
            lm.go_to_page(target)
            pageBox.text = String(target)
            table.forceLayout()
            table.contentY = Math.max(0, Math.min(pageScroll[target] || 0, table.contentHeight - table.height))
        }
        /// another filter or order: the model is back on page 1, nothing remembered still applies
        function firstPageTop() { pageScroll = ({}); table.contentY = 0 }

        // ---- figures and loading
        function refreshFigures() {
            const ids = searchId > 0 ? [searchId] : filterSearchId > 0 ? [filterSearchId] : []
            try { fig = JSON.parse(Backend.figures(JSON.stringify(ids))) } catch (e) { fig = null }
        }
        function figure(v, minimum, maximum) { return v === null || v === undefined ? tx("нет данных") : minimum && maximum ? "≈ " + v : maximum ? "≤ " + v : v + (minimum ? "+" : "") }
        function dayText(s) { return s ? root.localDate(s).slice(0, 10) : tx("нет данных") }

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
            const picked = searchBox.currentIndex > 0 ? root.appState.searches[searchBox.currentIndex - 1].id : 0
            const otherSearch = picked !== filterSearchId
            filterSearchId = picked
            lm.apply_filter(JSON.stringify({
                text: textF.text,
                search_id: pane.searchId > 0 ? pane.searchId : (picked > 0 ? picked : null),
                min_ai: [null, 60, 70, 80, 90][minAiBox.currentIndex],
                verdict: verdictKeys[verdictBox.currentIndex],
                status: [null, "new", "watch", "contacted", "rejected", "done"][statusBox.currentIndex],
                only_analyzed: analyzedBox.checked,
                only_rated: ratedBox.checked,
                state: [null, "new", "used"][stateBox.currentIndex],
                exchange_only: exchOnlyBox.checked,
                high_cost_risk: riskBox.checked,
                favorites_only: pane.favoritesOnly || favBox.checked,
                min_price: num(minP.text), max_price: num(maxP.text),
                rooms: roomsF.text.split(/[\s,;]+/).map(v => parseInt(v)).filter(n => n > 0 && n <= 20),
                min_area: num(minA.text), max_area: num(maxA.text),
                min_price_m2: num(minM2.text), max_price_m2: num(maxM2.text)
            }))
            firstPageTop()
            if (otherSearch) refreshFigures()
            Qt.callLater(pane.recount)
        }
        function resetFilters() {
            textF.text = ""; searchBox.currentIndex = 0; minAiBox.currentIndex = 0; verdictBox.currentIndex = 0; statusBox.currentIndex = 0
            analyzedBox.checked = false; ratedBox.checked = false; stateBox.currentIndex = 0
            exchOnlyBox.checked = false; riskBox.checked = false; favBox.checked = false; minP.text = ""; maxP.text = ""
            roomsF.text = ""; minA.text = ""; maxA.text = ""; minM2.text = ""; maxM2.text = ""
            applyNow()
        }
        Component.onCompleted: { if (searchId > 0 || favoritesOnly) applyNow(); recount(); if (visible) refreshFigures() }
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
            else if (action === "compare") compareDlg.request(list, false)
        }
        function askDelete(list) { root.bulkPane = pane; deleteDlg.openFor(list || keys(), checkedCount - viewChecked) }

        Flow {
            Layout.fillWidth: true
            Layout.margins: 8
            spacing: 8
            ComboBox { implicitHeight: 36; id: searchBox; visible: pane.searchId === 0; implicitWidth: 170; model: [tx("Все поиски")].concat(root.appState.searches.map(s => "#" + s.id + " " + s.name)); onActivated: pane.applyNow(); onModelChanged: { const i = root.appState.searches.findIndex(s => s.id === pane.filterSearchId); currentIndex = i + 1; if (i < 0 && pane.filterSearchId > 0) pane.applyNow() } }
            TextField { implicitHeight: 36; id: textF; implicitWidth: 260; placeholderText: tx("Поиск по названию, описанию, городу"); onTextChanged: debounce.restart() }
            ComboBox { implicitHeight: 36; id: minAiBox; implicitWidth: 130; model: [tx("AI: любой"), tx("AI от 60"), tx("AI от 70"), tx("AI от 80"), tx("AI от 90")]; onActivated: pane.applyNow() }
            ComboBox { implicitHeight: 36; id: verdictBox; implicitWidth: 210; model: [tx("Любой вердикт"), tx("Очень выгодное"), tx("Выгодное"), tx("Потенциально интересное"), tx("Нейтральное"), tx("Сомнительное"), tx("Высокий риск")]; onActivated: pane.applyNow() }
            ComboBox { implicitHeight: 36; id: stateBox; implicitWidth: 160; model: [tx("Новые и Б.У."), tx("Только новые"), tx("Только Б.У.")]; onActivated: pane.applyNow() }
            ComboBox { implicitHeight: 36; id: statusBox; implicitWidth: 170; model: [tx("Любой статус"), tx("Новое"), tx("Наблюдаю"), tx("Связался"), tx("Отклонено"), tx("Завершено")]; onActivated: pane.applyNow() }
            TCheck { id: analyzedBox; text: tx("Только оценённые"); onToggled: pane.applyNow() }
            TCheck { id: ratedBox; text: tx("Показывать только рейтинговые объявления (AI ≥ 80)"); onToggled: pane.applyNow() }
            TCheck { id: exchOnlyBox; text: tx("Возможен обмен"); onToggled: pane.applyNow() }
            TCheck { id: riskBox; text: tx("Высокий риск затрат"); onToggled: pane.applyNow() }
            TCheck { id: favBox; visible: !pane.favoritesOnly; text: tx("Только избранные"); onToggled: pane.applyNow() }
            TextField { implicitHeight: 36; id: minP; implicitWidth: 100; placeholderText: tx("цена от"); onTextChanged: debounce.restart() }
            TextField { implicitHeight: 36; id: maxP; implicitWidth: 100; placeholderText: tx("цена до"); onTextChanged: debounce.restart() }
            TextField { implicitHeight: 36; id: roomsF; implicitWidth: 120; placeholderText: tx("комнаты, напр. 2,3"); ToolTip.visible: hovered; ToolTip.text: tx("Только квартиры: числа комнат через запятую"); onTextChanged: debounce.restart() }
            TextField { implicitHeight: 36; id: minA; implicitWidth: 100; placeholderText: tx("площадь от"); onTextChanged: debounce.restart() }
            TextField { implicitHeight: 36; id: maxA; implicitWidth: 100; placeholderText: tx("площадь до"); onTextChanged: debounce.restart() }
            TextField { implicitHeight: 36; id: minM2; implicitWidth: 110; placeholderText: tx("за м² от"); onTextChanged: debounce.restart() }
            TextField { implicitHeight: 36; id: maxM2; implicitWidth: 110; placeholderText: tx("за м² до"); onTextChanged: debounce.restart() }
            IconButton { glyph: "undo"; text: ""; tip: tx("Сбросить все фильтры"); onClicked: pane.resetFilters() }
            IconButton { glyph: "columns"; text: ""; tip: tx("Выбрать столбцы таблицы и их порядок"); onClicked: colDlg.openIt(pane) }
            IconButton { glyph: "download"; text: ""; tip: tx("Экспортировать объявления в XLSX или CSV"); onClicked: exportDlg.openIt(pane, false) }
            IconButton { glyph: "chart"; text: ""; tip: tx("Цены по объявлениям"); Accessible.name: tip; onClicked: marketDlg.openFor(pane, searchBox.currentIndex > 0 ? root.appState.searches[searchBox.currentIndex - 1].id : pane.searchId) }
            IconButton { glyph: "pin"; text: ""; tip: tx("Недвижимость: цена за м² по городу, районам и комнатам"); Accessible.name: tip; onClicked: realtyDlg.openIt(pane) }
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
                IconButton { glyph: "download"; text: tx("Экспорт"); tip: tx("Экспортировать выбранные объявления в XLSX или CSV"); onClicked: exportDlg.openIt(pane, true) }
                IconButton { glyph: "star-fill"; text: ""; tip: tx("Добавить выбранные в избранное"); onClicked: pane.issue("favorite_add") }
                IconButton { glyph: "star"; text: ""; tip: tx("Убрать выбранные из избранного"); onClicked: pane.issue("favorite_remove") }
                IconButton { glyph: "pin"; text: tx("Статус"); tip: tx("Сменить статус выбранных объявлений"); onClicked: statusMenu.popup() }
                IconButton { glyph: "copy"; text: ""; tip: tx("Скопировать ссылки выбранных объявлений"); onClicked: pane.issue("copy_links") }
                IconButton { glyph: "external"; text: ""; tip: tx("Открыть ссылки выбранных объявлений в браузере"); onClicked: pane.issue("open_links") }
                IconButton { glyph: "sparkle"; text: "AI 2–6"; tip: tx("AI сравнит выбранные объявления (от 2 до 6)"); enabled: pane.checkedCount >= 2 && pane.checkedCount <= 6 && !compareDlg.busy; onClicked: pane.issue("compare") }
                IconButton { glyph: "list"; text: "AI 1–20"; tip: tx("Анализ до 20 объявлений"); Accessible.name: tip; onClicked: batchDlg.openFor(pane, pane.keys()) }
                IconButton { glyph: "clock"; text: ""; tip: tx("История сравнений"); onClicked: historyDlg.openIt() }
                IconButton { glyph: "send"; text: "TG"; tip: tx("Отправить выбранные объявления в Telegram-чат их поиска"); onClicked: pane.issue("send_tg") }
                IconButton { glyph: "trash"; danger: true; text: ""; tip: tx("Удалить выбранные: они исчезнут из списков и поисков (вернуть можно в Настройках)"); onClicked: pane.askDelete() }
                IconButton { glyph: "x"; text: ""; tip: tx("Снять выбор со всех объявлений"); onClicked: pane.clearChecked() }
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

        // statistics: one strip, the details in a popup
        AbstractButton {
            id: statsStrip
            readonly property var st: pane.fig && pane.fig["this"] ? pane.fig["this"].listings : null
            readonly property var items: [
                [pane.tx("Найдено"), pane.figure(st ? st.found : null, st ? st.found_is_minimum : false, st ? st.found_is_maximum : false), pane.tx("Сколько объявлений сообщает площадка; «+» — не меньше указанного, «≤» — не больше: объявление может найтись по нескольким фразам")],
                [pane.tx("Загружено"), pane.figure(st ? st.loaded : null), pane.tx("Объявления, сохранённые в программе (удалённые не считаются)")],
                [pane.tx("Просмотрено"), pane.figure(st ? st.viewed : null), pane.tx("Объявления, карточку или ссылку которых вы открывали")],
                [pane.tx("Не просмотрено"), pane.figure(st ? st.unviewed : null), pane.tx("Загруженные объявления, которые вы ещё не открывали")]
            ]
            Layout.fillWidth: true
            Layout.leftMargin: 8
            Layout.rightMargin: 8
            padding: 7
            leftPadding: 12
            rightPadding: 12
            focusPolicy: Qt.StrongFocus
            Accessible.role: Accessible.Button
            Accessible.name: pane.tx("Статистика") + ": " + items.map(i => i[0] + " " + i[1]).join(", ")
            Keys.onReturnPressed: clicked()
            Keys.onEnterPressed: clicked()
            onClicked: statsDlg.open()
            background: Rectangle {
                radius: 4
                color: statsStrip.hovered ? root.th.button : root.th.alt
                border.width: statsStrip.visualFocus ? 2 : 1
                border.color: statsStrip.visualFocus ? root.th.highlight : root.th.mid
            }
            contentItem: Flow {
                spacing: 24
                Repeater {
                    model: statsStrip.items
                    delegate: Row {
                        id: stat
                        required property var modelData
                        spacing: 6
                        Label { text: stat.modelData[0]; color: root.th.muted }
                        Label { text: stat.modelData[1]; font.bold: true }
                        HoverHandler { id: statHover }
                        ToolTip.visible: statHover.hovered
                        ToolTip.delay: 400
                        ToolTip.text: stat.modelData[2]
                    }
                }
                SvgIcon { name: "info"; size: 16; color: root.th.highlight }
            }
        }

        Dialog {
            id: statsDlg
            title: pane.tx("Статистика")
            modal: true
            parent: Overlay.overlay
            anchors.centerIn: parent
            width: Math.min(720, root.width - 40)
            height: Math.min(600, root.height - 60)
            onAboutToShow: pane.refreshFigures()
            readonly property var sources: pane.fig && pane.fig.sources ? pane.fig.sources : []
            readonly property var total: pane.fig ? (sources.length > 1 ? pane.fig.all_sources : pane.fig["this"]) || null : null
            readonly property var reviews: total ? total.reviews : null
            readonly property var requests: pane.fig && pane.fig.loading ? pane.fig.loading.requests || [] : []
            // table cells, five in a row
            readonly property var cells: {
                const out = [pane.tx("Источник"), pane.tx("Найдено"), pane.tx("Загружено"), pane.tx("Просмотрено"), pane.tx("Не просмотрено")].map(t => ({ t: t, head: true }))
                const row = (name, l, bold) => [name, pane.figure(l ? l.found : null, l ? l.found_is_minimum : false, l ? l.found_is_maximum : false), pane.figure(l ? l.loaded : null), pane.figure(l ? l.viewed : null), pane.figure(l ? l.unviewed : null)]
                    .forEach(t => out.push({ t: t, bold: bold }))
                if (sources.length > 1) sources.forEach(x => row(x.domain, x.listings, false))
                row(pane.tx("Всего"), total ? total.listings : null, true)
                return out
            }
            readonly property var reviewRows: {
                const r = reviews
                if (!r || !r.available) return []
                const known = v => r.known_for > 0 ? String(v) : "—"
                return [[pane.tx("Всего отзывов"), String(r.total)], [pane.tx("Положительные"), known(r.positive)], [pane.tx("Нейтральные"), known(r.neutral)],
                        [pane.tx("Отрицательные"), known(r.negative)], [pane.tx("Объявлений с отзывами"), String(r.with_reviews)]]
            }
            function statusText(s) {
                return s === "open" ? pane.tx("прочитано не всё") : s === "waiting" ? pane.tx("ждёт повтора") : s === "complete" ? pane.tx("прочитано всё")
                     : s === "limited" ? pane.tx("площадка показала не всё") : s === "failed" ? pane.tx("ошибка") : s
            }
            footer: DialogButtonBox {
                IconButton { glyph: "check"; highlighted: true; text: pane.tx("Закрыть"); DialogButtonBox.buttonRole: DialogButtonBox.AcceptRole; onClicked: statsDlg.close() }
            }
            contentItem: Flickable {
                id: statsFlick
                clip: true
                contentHeight: statsBody.implicitHeight
                boundsBehavior: Flickable.StopAtBounds
                ScrollBar.vertical: ScrollBar {}
                ColumnLayout {
                    id: statsBody
                    width: statsFlick.width - 14
                    spacing: 8
                    GridLayout {
                        Layout.fillWidth: true
                        columns: 5
                        columnSpacing: 16
                        rowSpacing: 4
                        Repeater {
                            model: statsDlg.cells
                            delegate: Label {
                                required property var modelData
                                required property int index
                                Layout.fillWidth: index % 5 === 0
                                Layout.alignment: index % 5 === 0 ? Qt.AlignLeft : Qt.AlignRight
                                text: modelData.t
                                color: modelData.head ? root.th.muted : root.th.text
                                font.bold: modelData.bold === true
                            }
                        }
                    }
                    Label { Layout.topMargin: 8; text: pane.tx("AI (объявления в таблице)"); font.bold: true }
                    GridLayout {
                        columns: 2
                        columnSpacing: 16
                        rowSpacing: 4
                        Label { text: pane.tx("Всего объявлений: ") }
                        Label { text: lm.total; font.bold: true }
                        Label { text: pane.tx("Оценено AI: ") }
                        Label { text: lm.analyzed; font.bold: true }
                        Label { text: pane.tx("Шорт-лист (AI ≥ 80): ") }
                        Label { text: lm.shortlist; font.bold: true }
                        Label { text: pane.tx("Высокий риск затрат: ") }
                        Label { text: lm.high_risk; font.bold: true }
                    }
                    Label { Layout.topMargin: 8; text: pane.tx("Отзывы"); font.bold: true }
                    Label { visible: statsDlg.reviewRows.length === 0; text: pane.tx("нет данных"); color: root.th.muted }
                    GridLayout {
                        visible: statsDlg.reviewRows.length > 0
                        columns: 2
                        columnSpacing: 16
                        rowSpacing: 4
                        Repeater {
                            model: [].concat(...statsDlg.reviewRows)
                            delegate: Label {
                                required property string modelData
                                required property int index
                                text: modelData
                                font.bold: index % 2 === 1
                            }
                        }
                    }
                    Label {
                        visible: statsDlg.reviewRows.length > 0
                        Layout.fillWidth: true
                        wrapMode: Text.Wrap
                        color: root.th.muted
                        text: visible ? pane.txf("Положительные и отрицательные: известно для {0} из {1}", statsDlg.reviews.known_for, statsDlg.reviews.with_reviews) : ""
                    }
                    Label { visible: statsDlg.requests.length > 0; Layout.topMargin: 8; text: pane.tx("Загрузка"); font.bold: true }
                    Repeater {
                        model: statsDlg.requests
                        delegate: ColumnLayout {
                            id: req
                            required property var modelData
                            Layout.fillWidth: true
                            spacing: 2
                            Label { Layout.fillWidth: true; wrapMode: Text.Wrap; text: req.modelData.label || (pane.shownSearch ? pane.shownSearch.name : "") }
                            Label {
                                Layout.fillWidth: true
                                wrapMode: Text.Wrap
                                color: root.th.muted
                                text: pane.txf("прочитано {0} из {1}", req.modelData.scanned, pane.figure(req.modelData.total)) + "  ·  " + statsDlg.statusText(req.modelData.status)
                                    + "  ·  " + pane.txf("самое старое: {0}", pane.dayText(req.modelData.oldest))
                            }
                            Label { visible: !!req.modelData.error; Layout.fillWidth: true; wrapMode: Text.Wrap; color: root.th.bad; text: req.modelData.error || "" }
                        }
                    }
                }
            }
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
                            tip: tx("Выбрать все объявления текущей выборки")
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
                    tip: pane.tx("Выбрать объявление")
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
                parent: table // not the scrolled content, which is empty and has no size here
                anchors.centerIn: parent
                width: Math.min(implicitWidth, table.width - 24)
                wrapMode: Text.WordWrap
                horizontalAlignment: Text.AlignHCenter
                visible: lm.total === 0
                opacity: 0.55
                text: tx("Объявлений нет: появятся после первого прогона поисков или смените фильтры")
            }
        }

        // pages of the table and loading of older results
        Flow {
            id: pageBar
            Layout.fillWidth: true
            Layout.leftMargin: 8
            Layout.rightMargin: 8
            Layout.bottomMargin: 6
            spacing: 8
            Row {
                spacing: 4
                IconButton { glyph: "chevrons-left"; tip: pane.tx("Первая страница"); enabled: lm.page > 1; onClicked: pane.goPage(1) }
                IconButton { glyph: "chevron-left"; tip: pane.tx("Предыдущая страница (Ctrl+PageUp)"); enabled: lm.page > 1; onClicked: pane.goPage(lm.page - 1) }
                Label { height: 36; leftPadding: 4; verticalAlignment: Text.AlignVCenter; text: pane.tx("Стр.") }
                TextField {
                    id: pageBox
                    width: 56
                    implicitHeight: 36
                    horizontalAlignment: TextInput.AlignHCenter
                    validator: IntValidator { bottom: 1 }
                    selectByMouse: true
                    Accessible.name: pane.tx("Номер страницы")
                    Component.onCompleted: text = String(lm.page)
                    onActiveFocusChanged: if (!activeFocus) text = String(lm.page)
                    onAccepted: { pane.goPage(parseInt(text)); text = String(lm.page); selectAll() }
                }
                Label { height: 36; rightPadding: 4; verticalAlignment: Text.AlignVCenter; text: pane.txf("из {0}", lm.pages) }
                IconButton { glyph: "chevron-right"; tip: pane.tx("Следующая страница (Ctrl+PageDown)"); enabled: lm.page < lm.pages; onClicked: pane.goPage(lm.page + 1) }
                IconButton { glyph: "chevrons-right"; tip: pane.tx("Последняя страница"); enabled: lm.page < lm.pages; onClicked: pane.goPage(lm.pages) }
            }
            Row {
                id: loadedGroup
                visible: pane.load !== null
                spacing: 8
                // the separator keeps its width when the group starts a line, or the wrapping would loop
                Rectangle { width: 1; height: 22; y: 7; color: root.th.mid; opacity: loadedGroup.x > 1 ? 1 : 0 }
                Label {
                    id: loadedLabel
                    height: 36
                    verticalAlignment: Text.AlignVCenter
                    readonly property string about: {
                        const l = pane.load
                        if (!l) return ""
                        const out = []
                        if (l.found === null) out.push(pane.tx("Площадка не сообщила общее число"))
                        else if (l.found_is_minimum) out.push(pane.tx("Площадка показывает только первые 1000 результатов запроса; остальное читается частями по ценам"))
                        if (pane.shownSearch && String(pane.shownSearch.query).split(",").filter(x => x.trim() !== "").length > 1)
                            out.push(pane.tx("При нескольких фразах одно объявление может учитываться по каждой из них"))
                        return out.join("\n")
                    }
                    text: pane.load ? pane.txf("Загружено {0} из {1}", pane.load.loaded, pane.load.found === null ? "?" : pane.figure(pane.load.found, pane.load.found_is_minimum, pane.load.found_is_maximum)) : ""
                    Accessible.description: about
                    HoverHandler { id: loadedHover }
                    ToolTip.visible: loadedHover.hovered && about !== ""
                    ToolTip.delay: 400
                    ToolTip.text: about
                }
            }
            Row {
                id: loadGroup
                readonly property string phase: pane.load ? pane.load.state : ""
                readonly property bool canLoad: phase === "partial" || phase === "loading" || ((phase === "none" || phase === "site_limited") && !!pane.shownSearch && pane.shownSearch.has_more === true)
                readonly property bool stopped: phase === "waiting_retry" || phase === "failed"
                visible: canLoad || stopped || phase === "site_limited" || phase === "complete"
                spacing: 8
                Rectangle { width: 1; height: 22; y: 7; color: root.th.mid; opacity: loadGroup.x > 1 ? 1 : 0 }
                BusyIndicator { visible: loadGroup.phase === "loading"; running: visible && pane.visible; width: 24; height: 24; y: 6; padding: 0 }
                Label { visible: loadGroup.phase === "loading"; height: 36; verticalAlignment: Text.AlignVCenter; text: pane.tx("загружается…") }
                SvgIcon {
                    visible: loadGroup.phase === "waiting_retry" || loadGroup.phase === "failed" || loadGroup.phase === "site_limited" || loadGroup.phase === "complete"
                    y: 9
                    size: 18
                    name: loadGroup.phase === "waiting_retry" ? "clock" : loadGroup.phase === "complete" ? "check" : "alert"
                    color: loadGroup.phase === "complete" ? root.th.good : loadGroup.phase === "failed" ? root.th.bad : root.th.warn
                    readonly property string about: loadGroup.phase === "site_limited" ? pane.tx("Площадка показывает не все результаты запроса")
                        : loadGroup.phase === "failed" ? pane.tx("Загрузка остановилась из-за ошибки: подробности в статистике") : ""
                    Accessible.role: Accessible.Graphic
                    Accessible.name: about
                    HoverHandler { id: phaseHover }
                    ToolTip.visible: phaseHover.hovered && about !== ""
                    ToolTip.delay: 400
                    ToolTip.text: about
                }
                Label {
                    visible: loadGroup.phase === "waiting_retry"
                    height: 36
                    verticalAlignment: Text.AlignVCenter
                    text: {
                        const at = pane.load && pane.load.retry_at ? new Date(pane.load.retry_at.replace(/\.\d+/, "")) : null
                        return pane.txf("повтор в {0}", at ? Qt.formatTime(at, "HH:mm") : "—")
                    }
                }
                Label { visible: loadGroup.phase === "complete"; height: 36; verticalAlignment: Text.AlignVCenter; text: pane.tx("загружено всё") }
                IconButton { visible: loadGroup.stopped; glyph: "refresh"; text: pane.tx("Повторить"); onClicked: Backend.load_more(String(pane.shownId), 1) }
                IconButton {
                    visible: loadGroup.canLoad
                    enabled: loadGroup.phase !== "loading" && (root.appState.checking || []).indexOf(pane.shownId) < 0
                    glyph: "arrow-down"
                    text: pane.tx("Загрузить ещё")
                    tip: pane.tx("Загрузить более старые результаты этого поиска")
                    onClicked: Backend.load_more(String(pane.shownId), Number(pagesBox.currentText))
                }
                ComboBox {
                    id: pagesBox
                    visible: loadGroup.canLoad
                    width: 68
                    implicitHeight: 36
                    model: ["1", "2", "4", "10"]
                    readonly property string about: pane.txf("1 стр. = 50 объявлений; будет загружено ещё до {0}", Number(currentText) * 50)
                    Accessible.name: about
                    ToolTip.visible: hovered && !popup.visible
                    ToolTip.delay: 400
                    ToolTip.text: about
                }
                Label { visible: loadGroup.canLoad; height: 36; verticalAlignment: Text.AlignVCenter; text: pane.tx("стр.") }
            }
        }

        Shortcut { sequences: ["Ctrl+PgUp"]; enabled: pane.visible; onActivated: pane.goPage(lm.page - 1) }
        Shortcut { sequences: ["Ctrl+PgDown"]; enabled: pane.visible; onActivated: pane.goPage(lm.page + 1) }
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
    // The same ids for the two Repeaters (tab buttons and panes). Rows are only inserted and removed one by one:
    // an array model would recreate every delegate and drop the ticks and filters of the other tabs.
    ListModel { id: openTabs }
    readonly property var pageKeys: ["searches", "all", "fav"].concat(openSearches.map(i => "s:" + i), ["ai", "diag", "tg", "settings"])
    /// `list` keeps the order of the tabs that stay; new ids come at the end.
    // Result tabs share what the seven icon tabs (56 px each) do not need, but keep the number and the close
    // button readable; then the bar scrolls. The icon tabs split the rest (1 px: the style overlaps tabs).
    readonly property real searchTabWidth: Math.max(124, Math.min(260, (width - 7 * 56) / Math.max(1, openSearches.length)))
    readonly property real iconTabWidth: Math.max(44, (width + 6 - openSearches.length * (searchTabWidth - 1)) / 7)
    function setOpenSearches(list) {
        const old = openSearches
        let current = pageKeys[tabs.currentIndex]
        for (let i = openTabs.count - 1; i >= 0; --i) if (list.indexOf(openTabs.get(i).sid) < 0) openTabs.remove(i)
        openSearches = list
        for (let i = openTabs.count; i < list.length; ++i) openTabs.append({ sid: list[i] })
        Backend.set_setting("ui.open_searches", JSON.stringify(list))
        if (pageKeys.indexOf(current) < 0) {
            // the tab the user stood on is gone: the neighbouring result tab, else the list of searches
            const at = old.indexOf(Number(String(current).slice(2)))
            const near = old.slice(at + 1).concat(old.slice(0, at).reverse()).find(i => list.indexOf(i) >= 0)
            current = near !== undefined ? "s:" + near : "searches"
        }
        tabs.currentIndex = pageKeys.indexOf(current)
    }
    function openSearch(id) {
        if (openSearches.indexOf(id) < 0) setOpenSearches(openSearches.concat([id]))
        tabs.currentIndex = pageKeys.indexOf("s:" + id)
    }
    function closeSearch(id) { setOpenSearches(openSearches.filter(i => i !== id)) }
    function searchName(id) {
        for (const x of appState.searches) if (x.id === id) return x.name
        return ""
    }
    function openLinks(urls, keys) {
        if (urls.length === 0) { root.statusOk = false; root.status = tx("Нет ссылок для открытия"); return }
        if (urls.length > 5) openLinksDlg.openFor(urls, keys)
        else { urls.forEach(u => Qt.openUrlExternally(u)); Backend.mark_viewed(JSON.stringify(keys)); root.statusOk = true; root.status = tx("Открыто ссылок") + ": " + urls.length }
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
            if (!ok && op === "save_search") searchDlg.formError = message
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
            } else if (action === "open_links") root.openLinks(r.urls, r.keys)
            else if (action === "compare") compareDlg.answer(r)
            else if (action === "restore") { root.status = root.tx("Объявления возвращены в списки") + ": " + r.ok; Qt.callLater(root.infoChanged) }
            if (r.failed > 0 && action !== "compare") resultDlg.openWith(r)
        }
    }
    Connections {
        target: Backend
        function onSetup_result(kind, json) {
            const r = JSON.parse(json)
            if (kind === "retry") { root.statusOk = r.ok; root.status = r.message; root.diagReload() }
            else aiTab.onSetup(kind, r)
        }
    }
    // reference data answers (cities / categories) for the search dialog
    signal aiLoaded()
    signal notifyLoaded()
    signal imagesLoaded()
    property var tableWidths: ({})
    property string savedWidths: ""
    // server timestamps (RFC 3339, possibly with nanoseconds) as a local date
    function localDate(s) {
        const d = new Date(String(s).replace(" ", "T").replace(/\.\d+/, ""))
        return isNaN(d.getTime()) ? String(s) : Qt.formatDateTime(d, "dd.MM.yyyy HH:mm")
    }
    function priceText(price, currency) {
        return price === null || price === undefined ? tx("цена не указана")
             : price.toLocaleString(Qt.locale("ru_RU"), "f", price % 1 === 0 ? 0 : 2) + " " + (currency || "")
    }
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
    property var attrDefs: []
    property bool attrBusy: false
    property string attrError: ""
    Connections {
        target: Backend
        function onRefs_result(kind, ok, json) {
            if (kind === "cities") {
                root.cityQueried = ok
                root.cityResults = ok ? JSON.parse(json) : []
                if (!ok) { root.statusOk = false; root.status = json }
            } else if (kind === "attributes") {
                searchDlg.optionsAnswer(ok, json)
            } else if (kind === "fit_filters") {
                searchDlg.fitAnswer(ok, json)
            } else if (kind === "categories") {
                root.catBusy = false
                root.catAll = ok ? JSON.parse(json) : []
                if (!ok) { root.statusOk = false; root.status = json }
            } else if (kind === "similar") card.showSimilar(ok, json)
            else if (kind === "product" || kind === "reviews" || kind === "offers") card.showPart(kind, ok, json)
            else if (kind === "market") marketDlg.answer(ok, json)
            else if (kind === "realty") realtyDlg.answer(ok, json)
            else if (kind === "ask") card.showAnswer(ok, json)
            else if (kind === "photo_rating") card.showRating(ok, json)
            else if (kind === "realty_reference") realtyDlg.referenceAnswer(ok, json)
            else if (kind === "batch_started") batchDlg.started(ok, json)
            else if (kind === "batch") batchDlg.answer(ok, json)
        }
    }
    Component.onCompleted: {
        Backend.start()
        // language and theme first: everything below is drawn with them
        root.dict = JSON.parse(Backend.dictionary(Backend.language()))
        root.lang = Backend.language()
        root.hintsOn = Backend.get_setting("ui.hints") !== "0"
        try { root.helpTopics = JSON.parse(Backend.help_topics()).topics } catch (e) { root.helpTopics = [] }
        const savedTheme = Backend.get_setting("ui.theme")
        if (themes[savedTheme]) themeKey = savedTheme
        reload()
        try {
            const ids = JSON.parse(Backend.get_setting("ui.open_searches") || "[]")
            root.setOpenSearches(ids.filter((i, n) => ids.indexOf(i) === n && appState.searches.some(x => x.id === i)))
            tabs.currentIndex = 0
        } catch (e) { root.setOpenSearches([]) }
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
        IconTab { glyph: "search"; tip: tx("Поиски: список и управление поисками") }
        IconTab { glyph: "list"; tip: tx("Найденные объявления: все поиски вместе") }
        IconTab { glyph: "star-fill"; tip: tx("Избранное: объявления, отмеченные звездой") }
        Repeater {
            model: openTabs
            delegate: TabButton {
                id: stab
                required property int sid
                readonly property string name: root.searchName(sid)
                implicitHeight: 46
                leftPadding: 8
                rightPadding: 6
                width: root.searchTabWidth
                Accessible.name: "#" + sid + " " + name
                ToolTip.visible: hovered && !closeBtn.hovered && nameLabel.truncated
                ToolTip.delay: 400
                ToolTip.text: "#" + sid + " " + name
                contentItem: RowLayout {
                    spacing: 6
                    SvgIcon { name: "search"; size: 16; color: Qt.alpha(stab.palette.buttonText, 0.75); Layout.alignment: Qt.AlignVCenter }
                    Label { id: idLabel; text: "#" + stab.sid; font.bold: stab.checked; color: stab.palette.buttonText; Layout.alignment: Qt.AlignVCenter }
                    Label { id: nameLabel; Layout.fillWidth: true; Layout.minimumWidth: 0; text: stab.name; elide: Text.ElideRight; font.bold: stab.checked; color: stab.palette.buttonText; Layout.alignment: Qt.AlignVCenter }
                    ToolButton {
                        id: closeBtn
                        implicitWidth: 28
                        implicitHeight: 28
                        padding: 0
                        Layout.alignment: Qt.AlignVCenter
                        Accessible.name: root.tx("Закрыть вкладку поиска") + " #" + stab.sid
                        background: Rectangle { radius: 4; color: closeBtn.down ? Qt.alpha(root.th.bad, 0.32) : closeBtn.hovered || closeBtn.visualFocus ? Qt.alpha(root.th.bad, 0.18) : "transparent" }
                        contentItem: Item { SvgIcon { anchors.centerIn: parent; name: "x"; size: 14; color: closeBtn.hovered ? root.th.bad : stab.palette.buttonText } }
                        ToolTip.visible: hovered
                        ToolTip.delay: 400
                        ToolTip.text: root.tx("Закрыть вкладку поиска")
                        onClicked: root.closeSearch(stab.sid)
                    }
                }
                TapHandler { acceptedButtons: Qt.MiddleButton; onTapped: root.closeSearch(stab.sid) }
            }
        }
        IconTab { glyph: "sparkle"; tip: tx("AI-анализ: подключение, модели и результаты") }
        IconTab { glyph: "alert"; tip: tx("Диагностика: ошибки API, MCP и Telegram") }
        IconTab { glyph: "send"; tip: tx("Telegram: боты и чаты") }
        IconTab { glyph: "sliders"; tip: tx("Настройки") }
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
                            IconButton { glyph: "refresh"; text: ""; tip: tx("Проверить этот поиск сейчас"); onClicked: Backend.run_search(String(modelData.id)) }
                            IconButton { glyph: modelData.active ? "pause" : "play";
                                text: ""
                                tip: modelData.active ? tx("Поставить поиск на паузу") : tx("Запустить поиск")
                                onClicked: Backend.set_search_active(String(modelData.id), !modelData.active)
                            }
                            IconButton { glyph: "edit"; text: ""; tip: tx("Править настройки поиска"); onClicked: searchDlg.openEdit(modelData) }
                            IconButton { glyph: "trash"; danger: true; text: ""; tip: tx("Удалить поиск вместе с найденными объявлениями (необратимо)"); onClicked: root.confirm(tx("Удалить поиск и все его найденные объявления?") + " «" + modelData.name + "»", tx("Удалить"), function () { Backend.delete_search(String(modelData.id)) }) }
                        }
                        Label {
                            Layout.fillWidth: true
                            wrapMode: Text.Wrap
                            text: modelData.domain + " · " + (modelData.query !== "" ? "«" + modelData.query + "»" : ((modelData.filters || {}).categories || []).map(c => c.name).join(", ") || tx("все категории"))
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
        ListingsPane { searchId: 0; favoritesOnly: true }
        Repeater {
            model: openTabs
            delegate: ListingsPane { required property int sid; searchId: sid }
        }

        // ------------------------------------------------ AI Setup Center
        ScrollView {
            id: aiScroll
            contentWidth: availableWidth
            clip: true

            ColumnLayout {
                id: aiTab
                width: aiScroll.availableWidth
                spacing: 10

                readonly property var providerKeys: ["mcp", "openai", "ollama"]
                readonly property string provider: providerKeys[Math.max(0, provBox.currentIndex)]
                readonly property var caps: JSON.parse(Backend.ai_capabilities(provider))
                property var discovered: []
                property var connRep: null
                property var modelRep: null
                property var benchRep: null
                property bool busyConn: false
                property bool busyModel: false
                property bool busyBench: false
                property bool custom: false
                property var stats: ({ usage: {}, tests: {}, by_model: [] })
                property var profiles: []
                property bool localMode: false
                property string defaultPrompt: Backend.ai_default_prompt()

                function setModelText(t) { modelBox.editText = t; modelBox.currentIndex = discovered.indexOf(t) }
                function load() {
                    const s = root.aiState.settings || {}
                    enabledSw.checked = !!s.enabled
                    provBox.currentIndex = Math.max(0, providerKeys.indexOf(s.provider))
                    setModelText(s.model || ""); endpointF.text = s.endpoint || ""
                    cmdF.text = s.mcp_command || ""; toolF.text = s.mcp_tool || "analyze_listing"; compareToolF.text = s.mcp_compare_tool || "compare_listings"
                    envF.text = s.mcp_env || ""
                    keyEnvF.text = s.api_key_env || ""
                    tokSb.value = s.max_tokens || 2048; thinkCb.checked = !!s.disable_thinking
                    parSb.value = s.max_parallel || 2; rpmSb.value = s.requests_per_minute || 20; toSb.value = s.timeout_s || 90
                    retrySb.value = s.retries || 3
                    dropCb.checked = s.analyze_on_price_drop !== false
                    tempSl.value = s.temperature !== undefined ? s.temperature : 0
                    topPCb.checked = s.top_p !== null && s.top_p !== undefined
                    topPSl.value = topPCb.checked ? s.top_p : 1
                    ctxSb.value = s.context_window || 0
                    structCb.checked = s.structured_output !== false
                    promptF.text = (s.system_prompt && s.system_prompt.trim() !== "") ? s.system_prompt : defaultPrompt
                    priceInF.text = s.price_in ? String(s.price_in) : ""; priceOutF.text = s.price_out ? String(s.price_out) : ""
                    refreshLocal(); reloadProfiles(); reloadStats()
                }
                function num(t) { const v = parseFloat(String(t).replace(",", ".")); return isNaN(v) ? 0 : v }
                function collect() {
                    const prompt = promptF.text.trim() === defaultPrompt.trim() ? "" : promptF.text
                    return JSON.stringify({
                        enabled: enabledSw.checked, provider: provider, model: modelBox.editText.trim(),
                        endpoint: endpointF.text, mcp_command: cmdF.text, mcp_tool: toolF.text, mcp_compare_tool: compareToolF.text, mcp_env: envF.text,
                        api_key_env: keyEnvF.text, max_tokens: tokSb.value, disable_thinking: thinkCb.checked,
                        max_parallel: parSb.value, requests_per_minute: rpmSb.value, timeout_s: toSb.value, retries: retrySb.value,
                        analyze_on_price_drop: dropCb.checked, temperature: tempSl.value, top_p: topPCb.checked ? topPSl.value : null,
                        context_window: ctxSb.value, structured_output: structCb.checked, system_prompt: prompt,
                        price_in: num(priceInF.text), price_out: num(priceOutF.text)
                    })
                }
                function refreshLocal() { localMode = Backend.ai_is_local(collect()) }
                function reloadProfiles() { profiles = JSON.parse(Backend.ai_profiles()) }
                function reloadStats() { try { stats = JSON.parse(Backend.ai_stats()) } catch (e) { } }
                function onSetup(kind, r) {
                    if (kind === "connection") {
                        busyConn = false; connRep = r
                        if (r.models && r.models.length > 0) { const cur = modelBox.editText; discovered = r.models; setModelText(cur) }
                    } else if (kind === "model") { busyModel = false; modelRep = r; reloadStats() }
                    else if (kind === "benchmark") { busyBench = false; benchRep = r.rows || []; reloadStats() }
                }
                function saveNow() { Backend.save_ai_settings(collect()) }
                Component.onCompleted: load()
                Connections { target: root; function onAiLoaded() { aiTab.load() } }
                Connections { target: root; function onLangChanged() {
                    // an unchanged built-in prompt follows the language; the user's own text is left alone
                    const unchanged = promptF.text.trim() === aiTab.defaultPrompt.trim()
                    aiTab.defaultPrompt = Backend.ai_default_prompt()
                    if (unchanged) promptF.text = aiTab.defaultPrompt
                } }

                // ---- header
                RowLayout {
                    Layout.fillWidth: true
                    Layout.margins: 12
                    spacing: 10
                    Label { text: tx("AI-анализ"); font.bold: true; font.pixelSize: 18 }
                    HelpButton { topic: "ai_overview" }
                    Rectangle {
                        visible: aiTab.localMode
                        radius: 10
                        color: Qt.alpha(root.th.good, 0.18)
                        border.color: root.th.good
                        implicitWidth: lbl.implicitWidth + 20
                        implicitHeight: 24
                        Label { id: lbl; anchors.centerIn: parent; text: "● " + tx("локально"); color: root.th.good; font.pixelSize: 12; font.bold: true }
                        ToolTip.visible: ma.containsMouse
                        ToolTip.text: tx("Автономный режим: сервер на этом компьютере или в локальной сети, текст объявлений не уходит в интернет")
                        MouseArea { id: ma; anchors.fill: parent; hoverEnabled: true }
                    }
                    Label { visible: aiScroll.visible && root.appState.ai && root.appState.ai.profile; text: tx("Профиль") + ": " + (root.appState.ai ? root.appState.ai.profile : ""); opacity: 0.7 }
                    Item { Layout.fillWidth: true }
                    IconButton { glyph: "clock"; text: tx("История сравнений"); tip: tx("Сохранённые AI-сравнения объявлений"); onClicked: historyDlg.openIt() }
                    Switch { id: enabledSw; text: checked ? tx("включён") : tx("выключен (мониторинг работает без него)") }
                }

                TabBar {
                    id: aiSections
                    Layout.fillWidth: true
                    Layout.leftMargin: 12
                    Layout.rightMargin: 12
                    TabButton { text: tx("Подключение") }
                    TabButton { text: tx("Модель") }
                    TabButton { text: tx("Профили") }
                    TabButton { text: tx("Промпт") }
                    TabButton { text: tx("Сравнение") }
                    TabButton { text: tx("Статистика") }
                    TabButton { text: tx("Каталог") }
                    TabButton { text: tx("Очередь") }
                }

                StackLayout {
                    id: aiStack
                    Layout.fillWidth: true
                    Layout.leftMargin: 12
                    Layout.rightMargin: 12
                    Layout.preferredHeight: aiStack.children[aiStack.currentIndex] ? aiStack.children[aiStack.currentIndex].implicitHeight : 0
                    currentIndex: aiSections.currentIndex

                    // ======== 1. connection
                    ColumnLayout {
                        spacing: 8
                        RowLayout {
                            Label { text: tx("Тип провайдера"); font.bold: true }
                            HelpButton { topic: "ai_providers" }
                        }
                        ComboBox {
                            id: provBox
                            implicitHeight: 36
                            Layout.fillWidth: true
                            model: [tx("MCP-сервер"), tx("OpenAI-совместимый API"), tx("Ollama")]
                            onActivated: { aiTab.discovered = []; aiTab.connRep = null; aiTab.refreshLocal() }
                        }
                        Hint { text: aiTab.provider === "mcp" ? tx("Приложение вызывает инструмент на вашем MCP-сервере; модель и ключи настраиваются на стороне сервера.") : aiTab.provider === "openai" ? tx("Прямой запрос к OpenAI или совместимому серверу (LM Studio, llama.cpp, vLLM, OpenRouter).") : tx("Локальный сервер Ollama: данные не покидают компьютер, ключ не нужен.") }

                        GridLayout {
                            Layout.fillWidth: true
                            columns: 2
                            columnSpacing: 12
                            rowSpacing: 8

                            Label { text: aiTab.provider === "mcp" ? tx("Адрес MCP (HTTP)") : aiTab.provider === "openai" ? tx("URL API (…/v1)") : tx("URL Ollama") }
                            TextField {
                                id: endpointF
                                implicitHeight: 36
                                Layout.fillWidth: true
                                onTextChanged: aiTab.refreshLocal()
                                placeholderText: aiTab.provider === "mcp" ? "http://127.0.0.1:8000/mcp" : aiTab.provider === "openai" ? "http://127.0.0.1:1234/v1" : "http://127.0.0.1:11434"
                            }
                            Label { text: tx("Команда MCP (stdio)"); visible: aiTab.provider === "mcp" }
                            TextField { id: cmdF; implicitHeight: 36; Layout.fillWidth: true; visible: aiTab.provider === "mcp"; placeholderText: tx("например: npx -y my-mcp-server (вместо адреса)") }
                            Label { text: tx("Окружение MCP"); visible: aiTab.provider === "mcp"; Layout.alignment: Qt.AlignTop }
                            ColumnLayout {
                                visible: aiTab.provider === "mcp"
                                Layout.fillWidth: true
                                TextArea { id: envF; Layout.fillWidth: true; implicitHeight: 64; placeholderText: tx("по строке: NAME=значение (секреты лучше передавать через окружение запуска)"); wrapMode: TextEdit.Wrap }
                                Hint { text: tx("Строка NAME без значения передаёт переменную из окружения приложения. Значения не показываются в диагностике.") }
                            }
                            Label { text: tx("Инструмент MCP"); visible: aiTab.provider === "mcp" }
                            TextField { id: toolF; implicitHeight: 36; Layout.fillWidth: true; visible: aiTab.provider === "mcp" }
                            Label { text: tx("Инструмент сравнения"); visible: aiTab.provider === "mcp" }
                            TextField { id: compareToolF; implicitHeight: 36; Layout.fillWidth: true; visible: aiTab.provider === "mcp" }
                            Label { text: tx("Переменная с API-ключом"); visible: aiTab.caps.api_key }
                            TextField { id: keyEnvF; implicitHeight: 36; Layout.fillWidth: true; visible: aiTab.caps.api_key; placeholderText: tx("имя переменной окружения, например OPENAI_API_KEY (сам ключ не хранится)") }
                        }
                        Hint { visible: aiTab.caps.api_key; text: tx("Сам ключ нигде не сохраняется: приложение читает его из переменной окружения при каждом запросе.") }

                        RowLayout {
                            spacing: 8
                            IconButton {
                                glyph: "refresh"; highlighted: true
                                text: aiTab.busyConn ? tx("Проверка…") : tx("Проверить")
                                enabled: !aiTab.busyConn
                                tip: tx("Проверка подключения: связь с провайдером, список моделей или инструментов MCP")
                                onClicked: { aiTab.busyConn = true; aiTab.connRep = null; Backend.ai_test_connection(aiTab.collect()) }
                            }
                            IconButton { glyph: "save"; text: tx("Сохранить"); tip: tx("Сохранить настройки AI"); onClicked: aiTab.saveNow() }
                            BusyIndicator { running: aiTab.busyConn; visible: aiTab.busyConn; implicitWidth: 24; implicitHeight: 24 }
                        }

                        Frame {
                            visible: aiTab.connRep !== null
                            Layout.fillWidth: true
                            ColumnLayout {
                                anchors.fill: parent
                                spacing: 4
                                Label { Layout.fillWidth: true; wrapMode: Text.Wrap; font.bold: true; color: aiTab.connRep && aiTab.connRep.ok ? root.th.good : root.th.bad; text: (aiTab.connRep && aiTab.connRep.ok ? "✔ " : "✖ ") + (aiTab.connRep ? aiTab.connRep.message : "") }
                                Label { visible: aiTab.connRep !== null; opacity: 0.7; text: aiTab.connRep ? aiTab.connRep.ms + " " + tx("мс") + (aiTab.connRep.local ? "  ·  " + tx("локально") : "") : "" }
                                Label { visible: aiTab.connRep && aiTab.connRep.model_present === false; color: root.th.warn; Layout.fillWidth: true; wrapMode: Text.Wrap; text: tx("Выбранной модели нет в списке сервера: выберите модель из списка на вкладке «Модель»") }
                                Label { visible: aiTab.connRep && !aiTab.connRep.ok && aiTab.connRep.steps && aiTab.connRep.steps.length > 0; font.bold: true; text: tx("Как исправить") }
                                Repeater { model: aiTab.connRep && !aiTab.connRep.ok ? aiTab.connRep.steps : []; delegate: Label { required property string modelData; required property int index; Layout.fillWidth: true; wrapMode: Text.Wrap; text: (index + 1) + ". " + modelData } }
                                RowLayout {
                                    visible: aiTab.connRep && !aiTab.connRep.ok
                                    IconButton { glyph: "alert"; text: tx("Подробнее"); tip: tx("Открыть в Диагностике"); onClicked: { root.diagCategory = aiTab.provider === "mcp" ? "mcp" : "api"; tabs.currentIndex = root.pageKeys.indexOf("diag") } }
                                }
                                Label { visible: aiTab.connRep && aiTab.connRep.tools && aiTab.connRep.tools.length > 0; font.bold: true; text: tx("Инструменты MCP") }
                                Repeater {
                                    model: aiTab.connRep && aiTab.connRep.tools ? aiTab.connRep.tools : []
                                    delegate: Label { required property var modelData; Layout.fillWidth: true; wrapMode: Text.Wrap; text: "• " + modelData[0] + (modelData[1] ? " — " + modelData[1] : "") }
                                }
                            }
                        }
                    }

                    // ======== 2. model and parameters
                    ColumnLayout {
                        spacing: 8
                        RowLayout {
                            Label { text: tx("Модель"); font.bold: true }
                            HelpButton { topic: "ai_models" }
                        }
                        RowLayout {
                            Layout.fillWidth: true
                            ComboBox {
                                id: modelBox
                                implicitHeight: 36
                                Layout.fillWidth: true
                                editable: true
                                model: aiTab.discovered
                                onActivated: editText = currentText
                            }
                            IconButton {
                                glyph: "list"
                                text: ""
                                tip: aiTab.provider === "mcp" ? tx("Показать инструменты MCP сервера") : tx("Получить список моделей у провайдера")
                                enabled: !aiTab.busyConn
                                onClicked: { aiTab.busyConn = true; Backend.ai_test_connection(aiTab.collect()); aiSections.currentIndex = 0 }
                            }
                        }
                        Hint { text: aiTab.provider === "mcp" ? tx("Для MCP имя модели необязательно: это только подпись, модель выбирает сервер.") : tx("Выберите модель из списка или введите имя вручную. Доступность модели зависит от провайдера и тарифа: проверьте её кнопкой «Проверить модель».") }
                        Label { visible: aiTab.connRep && aiTab.connRep.model_present === false; color: root.th.warn; Layout.fillWidth: true; wrapMode: Text.Wrap; text: tx("Выбранной модели нет в списке сервера") }
                        RowLayout {
                            spacing: 8
                            IconButton {
                                glyph: "sparkle"; highlighted: true
                                text: aiTab.busyModel ? tx("Запрос…") : tx("Проверить модель")
                                enabled: !aiTab.busyModel
                                tip: tx("Тестовый запрос к модели: оценка встроенного объявления и проверка формата ответа")
                                onClicked: { aiTab.busyModel = true; aiTab.modelRep = null; Backend.ai_test_model(aiTab.collect()) }
                            }
                            IconButton { glyph: "save"; text: tx("Сохранить"); tip: tx("Сохранить настройки AI"); onClicked: aiTab.saveNow() }
                            BusyIndicator { running: aiTab.busyModel; visible: aiTab.busyModel; implicitWidth: 24; implicitHeight: 24 }
                        }
                        Frame {
                            visible: aiTab.modelRep !== null
                            Layout.fillWidth: true
                            ColumnLayout {
                                anchors.fill: parent
                                spacing: 4
                                Label { Layout.fillWidth: true; wrapMode: Text.Wrap; font.bold: true; color: aiTab.modelRep && aiTab.modelRep.ok ? root.th.good : root.th.bad
                                    text: aiTab.modelRep ? (aiTab.modelRep.ok ? "✔ " + tx("Оценка тестового объявления") + ": " + aiTab.modelRep.score + " — " + aiTab.modelRep.verdict : "✖ " + aiTab.modelRep.message) : "" }
                                Label { visible: aiTab.modelRep && aiTab.modelRep.ok; Layout.fillWidth: true; wrapMode: Text.Wrap; text: aiTab.modelRep ? aiTab.modelRep.summary : "" }
                                Label { opacity: 0.7; Layout.fillWidth: true; wrapMode: Text.Wrap
                                    text: aiTab.modelRep ? aiTab.modelRep.model + " · " + aiTab.modelRep.ms + " " + tx("мс")
                                        + (aiTab.modelRep.prompt_tokens !== null ? " · " + tx("токены") + ": " + aiTab.modelRep.prompt_tokens + " + " + aiTab.modelRep.completion_tokens : "")
                                        + (aiTab.modelRep.cost !== null ? " · " + tx("стоимость") + ": " + aiTab.modelRep.cost.toFixed(5) : "") : "" }
                                Repeater { model: aiTab.modelRep && !aiTab.modelRep.ok ? aiTab.modelRep.steps : []; delegate: Label { required property string modelData; required property int index; Layout.fillWidth: true; wrapMode: Text.Wrap; text: (index + 1) + ". " + modelData } }
                            }
                        }

                        Rectangle { Layout.fillWidth: true; height: 1; color: root.th.mid }
                        RowLayout {
                            Label { text: tx("Параметры модели"); font.bold: true }
                            HelpButton { topic: "ai_params" }
                        }
                        Hint { visible: !aiTab.caps.temperature; text: tx("У MCP-сервера параметры генерации задаёт сам сервер, поэтому здесь они не показываются.") }

                        GridLayout {
                            Layout.fillWidth: true
                            columns: 2
                            columnSpacing: 12
                            rowSpacing: 8
                            // model parameters: only those the provider honours
                            Label { visible: aiTab.caps.temperature; text: tx("Температура") }
                            RowLayout {
                                visible: aiTab.caps.temperature
                                Slider { id: tempSl; Layout.fillWidth: true; from: 0; to: 2; stepSize: 0.05; ToolTip.visible: hovered; ToolTip.text: tx("Температура: чем ниже, тем стабильнее ответ. Для оценок рекомендуется 0–0,3") }
                                Label { text: tempSl.value.toFixed(2); Layout.preferredWidth: 40 }
                            }
                            Label { visible: aiTab.caps.top_p; text: "Top P" }
                            RowLayout {
                                visible: aiTab.caps.top_p
                                TCheck { id: topPCb; text: tx("задать"); ToolTip.visible: hovered; ToolTip.text: tx("Top P: доля вероятных слов, из которых выбирается ответ. Обычно меняют либо температуру, либо Top P") }
                                Slider { id: topPSl; enabled: topPCb.checked; Layout.fillWidth: true; from: 0.05; to: 1; stepSize: 0.05 }
                                Label { text: topPSl.value.toFixed(2); Layout.preferredWidth: 40; opacity: topPCb.checked ? 1 : 0.4 }
                            }
                            Label { visible: aiTab.caps.max_tokens; text: tx("Макс. токенов ответа") }
                            SpinBox { id: tokSb; visible: aiTab.caps.max_tokens; implicitHeight: 36; from: 256; to: 32768; stepSize: 256; value: 2048; editable: true; ToolTip.visible: hovered; ToolTip.text: tx("Предел длины ответа. Слишком малое значение обрывает ответ; моделям с размышлениями нужен запас") }
                            Label { visible: aiTab.caps.context_window; text: tx("Контекстное окно") }
                            SpinBox { id: ctxSb; visible: aiTab.caps.context_window; implicitHeight: 36; from: 0; to: 1000000; stepSize: 1024; value: 0; editable: true; ToolTip.visible: hovered; ToolTip.text: tx("Сколько токенов модель обрабатывает за запрос (Ollama num_ctx). 0 — значение по умолчанию модели") }
                            Label { visible: aiTab.caps.structured_output; text: tx("Структурированный ответ") }
                            TCheck { id: structCb; visible: aiTab.caps.structured_output; checked: true; text: tx("требовать JSON по схеме"); ToolTip.visible: hovered; ToolTip.text: tx("Просит сервер вернуть JSON по схеме. Отключите, если сервер не поддерживает эту функцию: ответ всё равно проверяется") }
                            Label { visible: aiTab.caps.thinking; text: tx("Режим размышлений") }
                            TCheck { id: thinkCb; visible: aiTab.caps.thinking; text: tx("отключить (для моделей с thinking, например Qwen3)") }
                        }

                        Rectangle { Layout.fillWidth: true; height: 1; color: root.th.mid }
                        Label { text: tx("Параметры провайдера и анализа"); font.bold: true }
                        GridLayout {
                            Layout.fillWidth: true
                            columns: 2
                            columnSpacing: 12
                            rowSpacing: 8
                            Label { text: tx("Тайм-аут, сек") }
                            SpinBox { id: toSb; implicitHeight: 36; from: 10; to: 600; value: 90; editable: true; ToolTip.visible: hovered; ToolTip.text: tx("Сколько ждать ответ провайдера. Локальным моделям нужно больше времени") }
                            Label { text: tx("Повторов на задание") }
                            SpinBox { id: retrySb; implicitHeight: 36; from: 1; to: 10; value: 3; editable: true; ToolTip.visible: hovered; ToolTip.text: tx("Сколько раз пробовать задание, прежде чем пометить его ошибочным") }
                            Label { text: tx("Параллельных задач") }
                            SpinBox { id: parSb; implicitHeight: 36; from: 1; to: 8; value: 2; editable: true; ToolTip.visible: hovered; ToolTip.text: tx("Одновременных запросов к провайдеру") }
                            Label { text: tx("Запросов в минуту") }
                            SpinBox { id: rpmSb; implicitHeight: 36; from: 1; to: 600; value: 20; editable: true; ToolTip.visible: hovered; ToolTip.text: tx("Предел частоты запросов: защита от лимитов и лишних расходов") }
                            Label { text: tx("При снижении цены") }
                            TCheck { id: dropCb; checked: true; text: tx("анализировать повторно") }
                            Label { text: tx("Цена за 1 млн токенов, вход") }
                            TextField { id: priceInF; implicitHeight: 36; implicitWidth: 120; placeholderText: tx("неизвестно"); ToolTip.visible: hovered; ToolTip.text: tx("Необязательно: нужна только для оценки расходов в статистике и сравнении") }
                            Label { text: tx("Цена за 1 млн токенов, выход") }
                            TextField { id: priceOutF; implicitHeight: 36; implicitWidth: 120; placeholderText: tx("неизвестно") }
                        }
                        IconButton { glyph: "save"; highlighted: true; text: tx("Сохранить"); onClicked: aiTab.saveNow() }
                    }

                    // ======== 3. profiles
                    ColumnLayout {
                        spacing: 8
                        RowLayout {
                            Label { text: tx("Профили конфигурации"); font.bold: true }
                            HelpButton { topic: "ai_profiles" }
                        }
                        Hint { text: tx("Профиль — сохранённый набор настроек AI. Переключайтесь между локальной и облачной моделью одним щелчком. Ключи в профили не попадают.") }
                        RowLayout {
                            Layout.fillWidth: true
                            TextField { id: profNameF; implicitHeight: 36; Layout.fillWidth: true; placeholderText: tx("имя профиля, например «локальный»") }
                            IconButton { glyph: "save"; text: tx("Сохранить как"); enabled: profNameF.text.trim().length > 0; tip: tx("Сохранить текущие настройки как профиль"); onClicked: { aiTab.saveNow(); Backend.ai_profile_save(profNameF.text); profNameF.text = ""; Qt.callLater(aiTab.reloadProfiles) } }
                        }
                        Label { visible: aiTab.profiles.length === 0; opacity: 0.6; text: tx("Профилей пока нет") }
                        Repeater {
                            model: aiTab.profiles
                            delegate: Frame {
                                required property var modelData
                                Layout.fillWidth: true
                                RowLayout {
                                    anchors.fill: parent
                                    Label { text: (modelData.active ? "● " : "") + modelData.name; font.bold: true }
                                    Label { Layout.fillWidth: true; elide: Text.ElideRight; opacity: 0.7; text: modelData.provider + " · " + modelData.model }
                                    Label { visible: modelData.local; color: root.th.good; text: tx("локально") }
                                    IconButton { glyph: "check"; text: ""; enabled: !modelData.active; tip: tx("Переключиться на этот профиль"); onClicked: { Backend.ai_profile_activate(modelData.name); Qt.callLater(aiTab.reloadProfiles) } }
                                    IconButton { glyph: "trash"; danger: true; text: ""; tip: tx("Удалить профиль (сами настройки остаются)"); onClicked: root.confirm(tx("Удалить профиль?") + " «" + modelData.name + "»", tx("Удалить"), function () { Backend.ai_profile_delete(modelData.name); Qt.callLater(aiTab.reloadProfiles) }) }
                                }
                            }
                        }
                    }

                    // ======== 4. prompt
                    ColumnLayout {
                        spacing: 8
                        RowLayout {
                            Label { text: tx("Системный промпт"); font.bold: true }
                            HelpButton { topic: "ai_prompt" }
                            Label { visible: promptF.text.trim() !== aiTab.defaultPrompt.trim(); color: root.th.warn; text: "● " + tx("изменён") }
                        }
                        Hint { text: tx("Инструкция модели. Ответ должен оставаться одним JSON-объектом с полями score, summary, pros, risks, hidden_costs, cost_level, confidence. Язык ответа задаётся отдельно и совпадает с языком интерфейса.") }
                        TextArea {
                            id: promptF
                            Layout.fillWidth: true
                            Layout.preferredHeight: 300
                            wrapMode: TextEdit.Wrap
                            selectByMouse: true
                            font.family: "monospace"
                            background: Rectangle { color: root.th.base; border.color: root.th.mid; radius: 4 }
                        }
                        RowLayout {
                            IconButton { glyph: "save"; highlighted: true; text: tx("Сохранить"); onClicked: aiTab.saveNow() }
                            IconButton { glyph: "undo"; text: tx("Стандартный"); tip: tx("Восстановить встроенный системный промпт (ваша версия будет потеряна)"); enabled: promptF.text.trim() !== aiTab.defaultPrompt.trim(); onClicked: root.confirm(tx("Заменить ваш промпт встроенным?"), tx("Восстановить"), function () { promptF.text = aiTab.defaultPrompt; aiTab.saveNow() }) }
                        }
                    }

                    // ======== 5. benchmark
                    ColumnLayout {
                        spacing: 8
                        RowLayout {
                            Label { text: tx("Сравнение моделей"); font.bold: true }
                            HelpButton { topic: "ai_profiles" }
                        }
                        Hint { text: tx("Одно и то же тестовое объявление отправляется каждой модели из списка (по одной в строке, до 8). Сравниваются корректность ответа, оценка, скорость и стоимость, если известны цены.") }
                        TextArea { id: benchF; Layout.fillWidth: true; implicitHeight: 100; wrapMode: TextEdit.Wrap; placeholderText: tx("по одной модели в строке"); background: Rectangle { color: root.th.base; border.color: root.th.mid; radius: 4 } }
                        RowLayout {
                            IconButton { glyph: "list"; text: tx("Из списка"); tip: tx("Подставить найденные модели (первые 4)"); enabled: aiTab.discovered.length > 0; onClicked: benchF.text = aiTab.discovered.slice(0, 4).join("\n") }
                            IconButton {
                                glyph: "play"; highlighted: true
                                text: aiTab.busyBench ? tx("Идёт…") : tx("Сравнить")
                                enabled: !aiTab.busyBench && benchF.text.trim().length > 0
                                tip: tx("Запустить сравнение: запросы выполняются по очереди")
                                onClicked: { aiTab.busyBench = true; aiTab.benchRep = null; Backend.ai_benchmark(aiTab.collect(), JSON.stringify(benchF.text.split("\n").map(x => x.trim()).filter(x => x !== ""))) }
                            }
                            BusyIndicator { running: aiTab.busyBench; visible: aiTab.busyBench; implicitWidth: 24; implicitHeight: 24 }
                        }
                        Repeater {
                            model: aiTab.benchRep ? aiTab.benchRep : []
                            delegate: Frame {
                                required property var modelData
                                Layout.fillWidth: true
                                ColumnLayout {
                                    anchors.fill: parent
                                    spacing: 2
                                    RowLayout {
                                        Label { text: modelData.model; font.bold: true }
                                        Label { text: modelData.ok ? "✔" : "✖"; color: modelData.ok ? root.th.good : root.th.bad }
                                        Item { Layout.fillWidth: true }
                                        Label { text: modelData.ms + " " + root.tx("мс"); opacity: 0.8 }
                                    }
                                    Label { visible: modelData.ok; Layout.fillWidth: true; wrapMode: Text.Wrap; text: root.tx("Оценка") + ": " + modelData.score + " — " + modelData.verdict
                                        + (modelData.prompt_tokens !== null ? " · " + root.tx("токены") + ": " + modelData.prompt_tokens + " + " + modelData.completion_tokens : "")
                                        + (modelData.cost !== null ? " · " + root.tx("стоимость") + ": " + modelData.cost.toFixed(5) : " · " + root.tx("стоимость неизвестна")) }
                                    Label { visible: !modelData.ok; Layout.fillWidth: true; wrapMode: Text.Wrap; color: root.th.bad; text: modelData.message }
                                }
                            }
                        }
                    }

                    // ======== 6. statistics
                    ColumnLayout {
                        spacing: 8
                        RowLayout {
                            Label { text: tx("Статистика использования"); font.bold: true }
                            HelpButton { topic: "ai_stats" }
                            Item { Layout.fillWidth: true }
                            IconButton { glyph: "refresh"; text: ""; tip: tx("Обновить"); onClicked: aiTab.reloadStats() }
                            IconButton { glyph: "trash"; danger: true; text: ""; tip: tx("Очистить статистику (необратимо)"); onClicked: root.confirm(tx("Очистить статистику использования AI?"), tx("Очистить"), function () { Backend.ai_stats_clear(); Qt.callLater(aiTab.reloadStats) }) }
                        }
                        GridLayout {
                            columns: 2
                            columnSpacing: 20
                            rowSpacing: 4
                            Label { text: tx("Запросов") }
                            Label { font.bold: true; text: aiTab.stats.usage.requests !== undefined ? aiTab.stats.usage.requests : 0 }
                            Label { text: tx("Успешных") }
                            Label { font.bold: true; text: aiTab.stats.usage.ok !== undefined ? aiTab.stats.usage.ok : 0 }
                            Label { text: tx("Неуспешных") }
                            Label { font.bold: true; text: aiTab.stats.usage.requests !== undefined ? aiTab.stats.usage.requests - aiTab.stats.usage.ok : 0 }
                            Label { text: tx("Среднее время успешного запроса") }
                            Label { font.bold: true; text: (aiTab.stats.usage.avg_ms || 0) + " " + tx("мс") }
                            Label { text: tx("Токены (вход + выход)") }
                            Label { font.bold: true; text: (aiTab.stats.usage.prompt_tokens || 0) + " + " + (aiTab.stats.usage.completion_tokens || 0) }
                            Label { text: tx("Расходы") }
                            Label { font.bold: true; text: aiTab.stats.usage.cost !== null && aiTab.stats.usage.cost !== undefined ? aiTab.stats.usage.cost.toFixed(4) : tx("неизвестно (укажите цены в настройках модели)") }
                            Label { text: tx("Тестовых запросов (не в счёт)") }
                            Label { text: aiTab.stats.tests.requests || 0 }
                        }
                        Label { visible: aiTab.stats.by_model && aiTab.stats.by_model.length > 0; font.bold: true; text: tx("По моделям") }
                        Repeater {
                            model: aiTab.stats.by_model || []
                            delegate: Label { required property var modelData; text: "• " + modelData.model + " (" + modelData.provider + "): " + modelData.ok + "/" + modelData.requests + " · " + modelData.avg_ms + " " + root.tx("мс") }
                        }
                    }

                    // ======== 7. catalog
                    ColumnLayout {
                        spacing: 8
                        RowLayout {
                            Label { text: tx("Каталог моделей"); font.bold: true }
                            HelpButton { topic: "ai_models" }
                        }
                        Hint { text: tx("Примеры названий по семействам. Это подсказка, а не гарантия: наличие модели у вашего провайдера проверяйте кнопкой получения списка моделей.") }
                        Repeater {
                            model: JSON.parse(Backend.ai_catalog())
                            delegate: Frame {
                                required property var modelData
                                Layout.fillWidth: true
                                ColumnLayout {
                                    anchors.fill: parent
                                    spacing: 3
                                    Label { text: root.tx(modelData.family); font.bold: true; font.pixelSize: 15 }
                                    Label { Layout.fillWidth: true; wrapMode: Text.Wrap; text: root.tx(modelData.summary) }
                                    Label { Layout.fillWidth: true; wrapMode: Text.Wrap; opacity: 0.75; text: root.tx("Где взять") + ": " + root.tx(modelData.access) }
                                    Repeater {
                                        model: modelData.models
                                        delegate: RowLayout {
                                            required property var modelData
                                            Layout.fillWidth: true
                                            Label { text: modelData.id; font.family: "monospace"; Layout.preferredWidth: 190 }
                                            Label { Layout.fillWidth: true; wrapMode: Text.Wrap; opacity: 0.85; text: root.tx(modelData.note) }
                                            IconButton { glyph: "check"; text: ""; tip: root.tx("Подставить это имя в поле модели"); onClicked: { aiTab.setModelText(modelData.id); aiSections.currentIndex = 1 } }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    // ======== 8. queue
                    ColumnLayout {
                        id: queueView
                        spacing: 8
                        Label {
                            font.bold: true
                            text: tx("Очередь анализа: в очереди ") + root.aiState.queued + tx(", в работе ") + root.aiState.running + tx(", с ошибкой ") + root.aiState.failed
                        }
                        ListView {
                            Layout.fillWidth: true
                            Layout.preferredHeight: root.aiState.jobs.length === 0 ? 0 : Math.min(240, root.aiState.jobs.length * 26)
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
                                    text: modelData.status === "running" ? tx("▶ в работе") : modelData.status === "failed" ? tx("✖ ошибка") : tx("⏳ ожидает")
                                    color: modelData.status === "failed" ? root.th.bad : palette.text
                                }
                                Label {
                                    Layout.fillWidth: true
                                    elide: Text.ElideRight
                                    text: (modelData.title ? modelData.title : (modelData.domain + " #" + modelData.listing_id)) + (modelData.error ? "  —  " + modelData.error : "")
                                }
                                Label { opacity: 0.6; text: "×" + modelData.attempts }
                            }
                        }
                        Label { opacity: 0.6; visible: root.aiState.jobs.length === 0; text: tx("Очередь пуста") }
                        RowLayout {
                            IconButton { glyph: "refresh"; text: tx("Повторить"); tip: tx("Повторить задания, завершившиеся ошибкой"); enabled: root.aiState.failed > 0; onClicked: Backend.ai_retry_failed() }
                            IconButton { glyph: "trash"; danger: true; text: tx("Очистить"); tip: tx("Удалить задания с ошибками из очереди (необратимо)"); enabled: root.aiState.failed > 0; onClicked: root.confirm(tx("Удалить из очереди все задания с ошибками?"), tx("Очистить"), function () { Backend.ai_clear_failed() }) }
                        }
                    }
                }
                Item { Layout.preferredHeight: 12 }
            }
        }

        // ------------------------------------------------ diagnostics
        ColumnLayout {
            id: diagTab
            spacing: 6
            readonly property var cats: [["", "Все"], ["api", "API"], ["mcp", "MCP"], ["telegram", "Telegram"]]
            property int expandedId: 0
            onVisibleChanged: if (visible) root.diagReload()
            Connections { target: Backend; function onState_changed() { if (diagTab.visible) Qt.callLater(root.diagReload) } }

            RowLayout {
                Layout.fillWidth: true
                Layout.margins: 10
                spacing: 8
                Label { text: tx("Диагностика"); font.bold: true; font.pixelSize: 18 }
                HelpButton { topic: "diag_overview" }
                Item { width: 12 }
                Repeater {
                    model: diagTab.cats
                    delegate: IconButton {
                        required property var modelData
                        text: modelData[1] === "Все" ? root.tx("Все") : modelData[1]
                        highlighted: root.diagCategory === modelData[0]
                        onClicked: { root.diagCategory = modelData[0]; root.diagReload() }
                    }
                }
                Item { Layout.fillWidth: true }
                IconButton { glyph: "copy"; text: ""; tip: tx("Скопировать диагностический отчёт (без секретов)"); onClicked: { root.copyToClipboard(Backend.diag_report(root.diagCategory, "0")) } }
                IconButton { glyph: "refresh"; text: ""; tip: tx("Повторить проверку подключения"); onClicked: Backend.diag_retry(root.diagCategory === "telegram" ? "telegram" : "api") }
                IconButton { glyph: "trash"; danger: true; text: ""; tip: tx("Очистить историю ошибок (необратимо)"); enabled: root.diagEvents.length > 0; onClicked: root.confirm(tx("Очистить всю историю ошибок?"), tx("Очистить"), function () { Backend.diag_clear() }) }
            }
            Hint { Layout.leftMargin: 12; Layout.rightMargin: 12; text: tx("Здесь собраны ошибки AI-провайдера, MCP и Telegram с причиной и шагами исправления. Ключи и токены маскируются.") }

            ListView {
                id: diagList
                Layout.fillWidth: true
                Layout.fillHeight: true
                Layout.margins: 10
                clip: true
                spacing: 8
                model: root.diagEvents
                ScrollBar.vertical: ScrollBar {}
                delegate: Frame {
                    id: card2
                    required property var modelData
                    readonly property bool open: diagTab.expandedId === modelData.id
                    width: ListView.view.width - 14
                    ColumnLayout {
                        anchors.fill: parent
                        spacing: 4
                        RowLayout {
                            Layout.fillWidth: true
                            spacing: 8
                            Rectangle {
                                radius: 3
                                color: modelData.category === "api" ? Qt.alpha(root.th.info, 0.2) : modelData.category === "mcp" ? Qt.alpha(root.th.warn, 0.2) : Qt.alpha(root.th.good, 0.2)
                                implicitWidth: cat.implicitWidth + 12
                                implicitHeight: 22
                                Label { id: cat; anchors.centerIn: parent; font.pixelSize: 11; font.bold: true; text: modelData.category === "telegram" ? "Telegram" : modelData.category.toUpperCase() }
                            }
                            Label { Layout.fillWidth: true; elide: Text.ElideRight; font.bold: true; color: root.th.bad; text: modelData.title }
                            Label { visible: modelData.count > 1; font.bold: true; text: "×" + modelData.count; color: root.th.warn }
                            Label { opacity: 0.6; text: modelData.last_at.substring(0, 19).replace("T", " ") + " UTC" }
                        }
                        Label { Layout.fillWidth: true; wrapMode: Text.Wrap; text: modelData.cause }
                        RowLayout {
                            spacing: 6
                            IconButton { glyph: card2.open ? "chevron-up" : "chevron-down"; text: tx("Подробнее"); tip: tx("Шаги исправления и технические подробности"); onClicked: diagTab.expandedId = card2.open ? 0 : modelData.id }
                            IconButton { glyph: "refresh"; text: tx("Повторить"); tip: tx("Повторить проверку: тест подключения (Telegram — опрос ботов)"); onClicked: Backend.diag_retry(modelData.category === "telegram" ? "telegram" : "api") }
                            IconButton { glyph: "copy"; text: ""; tip: tx("Скопировать технические сведения для обращения в поддержку"); onClicked: root.copyToClipboard(Backend.diag_report("", String(modelData.id))) }
                        }
                        ColumnLayout {
                            visible: card2.open
                            Layout.fillWidth: true
                            spacing: 3
                            Label { font.bold: true; text: tx("Как исправить") }
                            Repeater { model: modelData.steps; delegate: Label { required property string modelData; required property int index; Layout.fillWidth: true; wrapMode: Text.Wrap; text: (index + 1) + ". " + modelData } }
                            Label { font.bold: true; text: tx("Технические подробности") }
                            GridLayout {
                                columns: 2
                                columnSpacing: 12
                                rowSpacing: 2
                                Label { opacity: 0.7; text: tx("Сервис и этап") }
                                Label { Layout.fillWidth: true; wrapMode: Text.Wrap; text: modelData.service + " / " + modelData.stage }
                                Label { opacity: 0.7; visible: modelData.endpoint !== ""; text: "Endpoint" }
                                Label { visible: modelData.endpoint !== ""; Layout.fillWidth: true; wrapMode: Text.WrapAnywhere; text: modelData.endpoint }
                                Label { opacity: 0.7; visible: modelData.status !== null; text: "HTTP" }
                                Label { visible: modelData.status !== null; text: modelData.status }
                                Label { opacity: 0.7; visible: modelData.code !== ""; text: tx("Код") }
                                Label { visible: modelData.code !== ""; text: modelData.code }
                                Label { opacity: 0.7; text: tx("Первое появление") }
                                Label { text: modelData.first_at.substring(0, 19).replace("T", " ") + " UTC" }
                                Label { opacity: 0.7; text: tx("Повторений") }
                                Label { text: modelData.count }
                            }
                            Label { visible: modelData.response !== ""; font.bold: true; text: tx("Ответ сервера") }
                            TextArea {
                                visible: modelData.response !== ""
                                Layout.fillWidth: true
                                readOnly: true
                                selectByMouse: true
                                wrapMode: TextEdit.WrapAnywhere
                                font.family: "monospace"
                                font.pixelSize: 12
                                text: modelData.response
                                background: Rectangle { color: root.th.base; border.color: root.th.mid; radius: 4 }
                            }
                        }
                    }
                }
                Label { anchors.centerIn: parent; visible: root.diagEvents.length === 0; opacity: 0.55; text: tx("Ошибок нет") }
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

                RowLayout {
                    Layout.margins: 12
                    Label { text: tx("Telegram: боты и чаты"); font.bold: true; font.pixelSize: 18 }
                    HelpButton { topic: "diag_telegram" }
                }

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
                                IconButton { glyph: "trash"; danger: true; text: ""; tip: tx("Удалить бота (поиски, использующие его чаты, перестанут получать уведомления)"); onClicked: root.confirm(tx("Удалить бота?") + " " + modelData.name, tx("Удалить"), function () { Backend.delete_bot(String(modelData.id)) }) }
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
                        photosBox.currentIndex = n.photos !== undefined ? n.photos : 0
                        aiInfoCb.checked = n.ai_analysis === true
                        aiFullCb.checked = n.ai_expanded === true
                        attrsCb.checked = n.show_attrs === true
                        maxAttrsSb.value = n.max_attrs || 6
                        attrsOnlyF.text = n.attrs_only || ""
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

                        Label { text: tx("Что включать в сообщение"); font.bold: true }

                        RowLayout {
                            Label { text: tx("Фотографии") }
                            ComboBox {
                                implicitHeight: 36
                                id: photosBox
                                implicitWidth: 220
                                model: [tx("без фото"), tx("одно фото"), tx("два фото")]
                            }
                        }

                        TCheck {
                            id: aiInfoCb
                            text: tx("AI-анализ объявления")
                        }

                        TCheck {
                            id: aiFullCb
                            Layout.leftMargin: 28
                            text: tx("Подробный AI-анализ (плюсы, риски, затраты)")
                            enabled: aiInfoCb.checked
                        }

                        RowLayout {
                            TCheck {
                                id: attrsCb
                                text: tx("Параметры объявления, не больше")
                            }
                            SpinBox {
                                implicitHeight: 36
                                id: maxAttrsSb
                                from: 1
                                to: 12
                                editable: true
                                enabled: attrsCb.checked
                            }
                        }

                        RowLayout {
                            Label { text: tx("Только эти параметры"); Layout.leftMargin: 28 }
                            TextField {
                                implicitHeight: 36
                                id: attrsOnlyF
                                Layout.fillWidth: true
                                enabled: attrsCb.checked
                                placeholderText: tx("через запятую; пусто — все")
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
                                risk_below_score: riskSb.value,
                                photos: photosBox.currentIndex,
                                ai_analysis: aiInfoCb.checked,
                                ai_expanded: aiFullCb.checked,
                                show_attrs: attrsCb.checked,
                                max_attrs: maxAttrsSb.value,
                                attrs_only: attrsOnlyF.text.trim()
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
                                IconButton { glyph: "trash"; danger: true; text: ""; tip: tx("Удалить чат из списка получателей"); onClicked: root.confirm(tx("Удалить чат из списка получателей?"), tx("Удалить"), function () { Backend.delete_target(String(modelData.id)) }) }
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
                            Label { text: tx("Обучающие подсказки"); Layout.preferredWidth: 160 }
                            TCheck { checked: root.hintsOn; text: tx("значки «?» и пояснения под настройками"); onToggled: root.setHints(checked) }
                            HelpButton { topic: "hints" }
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
                            IconButton { glyph: "undo"; text: tx("Вернуть все"); enabled: (settingsTab.info.excluded || 0) > 0; onClicked: root.confirm(tx("Вернуть все удалённые объявления в списки?"), tx("Вернуть"), function () { root.bulkPane = null; Backend.restore_excluded() }) }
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
                        var p = root.appState.photo_ai || ({})
                        photoCb.checked = p.enabled === true
                        photoUrl.text = p.endpoint || ""
                        photoModel.text = p.model || ""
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

                        Label {
                            Layout.fillWidth: true
                            wrapMode: Text.Wrap
                            opacity: 0.7
                            text: tx("Изображения не скачиваются и не сохраняются на диск: карточка загружает их напрямую по ссылке, а в Telegram отправляется только ссылка (картинку загружает сам Telegram). Если картинка недоступна, карточка и уведомление работают без неё. Настройка не влияет на сбор объявлений.")
                        }

                        IconButton { glyph: "save";
                            text: tx("Сохранить")
                            onClicked: Backend.save_image_settings(JSON.stringify({ card: imgCardCb.checked, telegram: (root.appState.images || {}).telegram === true }))
                        }

                        Label { Layout.topMargin: 10; font.bold: true; text: tx("Состояние квартиры по фото (локальная модель)") }
                        TCheck { id: photoCb; text: tx("Разрешить анализ фото моделью на этом компьютере") }
                        RowLayout {
                            Layout.fillWidth: true
                            spacing: 8
                            TextField { id: photoUrl; Layout.fillWidth: true; Layout.preferredWidth: 3; placeholderText: "http://127.0.0.1:1234/v1"; Accessible.name: tx("Адрес локального сервера") }
                            TextField { id: photoModel; Layout.fillWidth: true; Layout.preferredWidth: 2; placeholderText: tx("модель (пусто: та, что загружена)") }
                        }
                        Label {
                            Layout.fillWidth: true
                            wrapMode: Text.Wrap
                            opacity: 0.7
                            text: tx("Нужен запущенный сервер с моделью, которая читает изображения: llama-server, LM Studio или Ollama. Принимается только адрес этого компьютера, в интернет-сервисы фото не отправляются. Анализ запускается только кнопкой в карточке квартиры, до четырёх фото; сами фото не сохраняются.")
                        }
                        IconButton {
                            glyph: "save"
                            text: tx("Сохранить")
                            onClicked: Backend.save_photo_settings(JSON.stringify({ enabled: photoCb.checked, endpoint: photoUrl.text.trim(), model: photoModel.text.trim() }))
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
                            text: tx("OLX-RadaRS-QT ") + (settingsTab.info.version || "")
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
        height: Math.min(720, root.height - 40)

        property int editId: 0
        property var selCities: []     // [{id, name}]
        readonly property bool kaspi: domBox.currentText.indexOf("kaspi") >= 0
        readonly property bool classifieds: domBox.currentText === "obyavleniya.kaspi.kz"
        property var selCats: []       // [{id, name}]
        property var region: null      // {id, name} | null
        property string formError: ""
        property int extraHours: 0     // a saved publication period that is not in the list
        // fixed while the dialog is open: a state change must not reset the chosen site and recipient
        property var domains: []
        property var recipients: []    // [{id, text}]
        property var phrases: []       // the query as chips; text still in the input counts too
        // which filters the marketplace and the categories have: the answer of load_attributes, null = not known
        property var support: null
        property int optWanted: 0      // the latest request for them
        property int optSent: 0        // the one in flight (the answer does not say what it was for)
        property bool optRefresh: false
        property string lastDomain: ""
        property string catKey: ""
        property var fitSent: null     // the filters given to fit_filters
        property var removed: []       // names of what a change of marketplace or category took away
        property var loaded: null      // the search being edited, as stored
        property var plan: ({ requests: [], count: 0, max: 12, error: "" })
        function loadLists() {
            domains = appState.domains.slice()
            recipients = approvedTargets().map(t => ({ id: t.id, text: root.targetText(t) }))
        }
        readonly property var sortKeys: ["newest", "price_asc", "price_desc", "relevance"]

        // category attributes (brand, model, year…): choices by definition key
        property var attrVals: ({})     // key -> [value]
        property var attrFrom: ({})
        property var attrTo: ({})
        property bool attrsAll: false
        property var attrCat: ({})      // key -> category the choice was made for
        property var attrOrder: []      // keys as stored: another order would read as another search
        property var attrPinned: []     // chosen when opened: shown even beyond the first rows
        readonly property var attrShown: attrsAll ? attrGroups.slice(0, 200) : attrGroups.filter((g, i) => i < 8 || attrPinned.indexOf(g.key) >= 0)
        // chosen attributes that have no row: they must stay visible until removed
        readonly property var orphanKeys: {
            if (root.attrBusy) return []
            const shown = attrGroups.map(g => g.key)
            return setKeys().filter(k => shown.indexOf(k) < 0)
        }
        // definitions of one key (one per sub-category) merged into one row
        readonly property var attrGroups: {
            const by = {}, order = []
            if (selCats.length !== 1) return []
            for (const d of root.attrDefs) {
                if (!by[d.key]) { by[d.key] = { key: d.key, kind: d.kind, label: d.label, unit: d.unit, ui: d.ui, ranges: d.ranges, values: [], seen: {} }; order.push(d.key) }
                for (const v of d.values) if (!by[d.key].seen[v.value]) { by[d.key].seen[v.value] = true; by[d.key].values.push(v) }
            }
            return order.map(k => by[k])
        }
        function idsKey(list) { return list.map(c => c.id).sort().join(",") }
        function loadOptions(refresh) {
            optWanted++
            optRefresh = optRefresh || refresh
            root.attrError = ""
            root.attrBusy = true
            if (optSent === 0) sendOptions()
        }
        function sendOptions() {
            optSent = optWanted
            const refresh = optRefresh
            optRefresh = false
            Backend.load_attributes(domBox.currentText, JSON.stringify(selCats.map(c => c.id)), refresh)
        }
        function optionsAnswer(ok, json) {
            const sent = optSent
            optSent = 0
            if (sent !== optWanted) { sendOptions(); return }   // asked for another selection
            root.attrBusy = false
            const o = ok ? JSON.parse(json) : null
            support = o
            root.attrDefs = o ? o.attrs : []
            root.attrError = ok ? "" : json
        }
        function offered(name) { return support !== null && support[name] === true }
        function unsupported(name, isSet) { return isSet && support !== null && support[name] !== true }
        function fitFilters() {
            const f = buildInput().filters
            const any = f.states.length || f.exchange !== null || f.seller !== null || f.region_id !== null || f.published_within_h !== null || f.published_from !== null || f.published_to !== null || f.attrs.length
            fitSent = any ? f : null
            if (any) Backend.fit_filters(domBox.currentText, JSON.stringify(f))
        }
        // only removals are applied: whatever was changed meanwhile stays
        function fitAnswer(ok, json) {
            if (!visible || fitSent === null) return
            if (!ok) { formError = json; return }
            const r = JSON.parse(json), f = r.filters, sent = fitSent
            if (r.domain !== domBox.currentText || idsKey(f.categories) !== idsKey(selCats)) return
            fitSent = null
            if (sent.states.length && !f.states.length) { newBox.checked = false; usedBox.checked = false }
            if (sent.exchange !== null && f.exchange === null) exchBox.currentIndex = 0
            if (sent.seller !== null && f.seller === null) sellerBox.currentIndex = 0
            if (sent.region_id !== null && f.region_id === null) region = null
            const period = x => x.published_within_h !== null || x.published_from !== null || x.published_to !== null
            if (period(sent) && !period(f)) { pubBox.currentIndex = 0; pubFromF.text = ""; pubToF.text = "" }
            for (const a of sent.attrs) {
                const kept = f.attrs.find(x => x.key === a.key)
                if (!kept) dropAttr(a.key)
                else if (kept.values.length < a.values.length) setAttr(a.key, (attrVals[a.key] || []).filter(v => kept.values.indexOf(v) >= 0))
            }
            removed = removed.concat(r.removed)
        }
        function categoriesChanged() {
            const key = idsKey(selCats)
            if (key === catKey) { if (root.attrError !== "") loadOptions(false); return }
            catKey = key
            removed = []
            root.attrDefs = []
            fitFilters()
            loadOptions(false)
        }
        function setKeys() {
            const set = new Set(Object.keys(attrVals).concat(Object.keys(attrFrom), Object.keys(attrTo)))
            return attrOrder.filter(k => set.has(k)).concat(Array.from(set).filter(k => attrOrder.indexOf(k) < 0))
        }
        // a choice made or changed now belongs to the category chosen now
        function bindAttr(key, changed) {
            const cat = selCats.length === 1 ? selCats[0].id : null
            if (cat !== null && (changed || attrCat[key] === undefined)) attrCat = Object.assign({}, attrCat, { [key]: cat })
        }
        function setAttr(key, values) {
            bindAttr(key, JSON.stringify(attrVals[key] || []) !== JSON.stringify(values))
            const m = Object.assign({}, attrVals)
            if (values.length) m[key] = values; else delete m[key]
            attrVals = m
        }
        function setRange(map, key, text) {
            bindAttr(key, (map[key] || "") !== text)
            const m = Object.assign({}, map)
            if (text.trim() !== "") m[key] = text; else delete m[key]
            return m
        }
        function dropAttr(key) {
            const without = map => { const m = Object.assign({}, map); delete m[key]; return m }
            attrVals = without(attrVals); attrFrom = without(attrFrom); attrTo = without(attrTo); attrCat = without(attrCat)
        }
        function valueLabel(g, v) { for (const x of g.values) if (x.value === v) return x.label; return v }
        function attrsForSave() {
            return setKeys().map(k => ({ key: k, values: attrVals[k] || [], from: attrFrom[k] !== undefined ? num(attrFrom[k]) : null, to: attrTo[k] !== undefined ? num(attrTo[k]) : null, category_id: attrCat[k] !== undefined ? attrCat[k] : null }))
                .filter(a => a.values.length || a.from !== null || a.to !== null)
        }
        function attrsLoad(list) {
            const v = {}, f = {}, t = {}, c = {}
            for (const a of (list || [])) {
                if (a.values && a.values.length) v[a.key] = a.values
                if (a.from !== null && a.from !== undefined) f[a.key] = String(a.from)
                if (a.to !== null && a.to !== undefined) t[a.key] = String(a.to)
                if (a.category_id !== null && a.category_id !== undefined) c[a.key] = a.category_id
            }
            attrVals = v; attrFrom = f; attrTo = t; attrCat = c
            attrOrder = (list || []).map(a => a.key)
            attrPinned = attrOrder.slice()
        }
        function domainChanged() {
            if (domBox.currentText === lastDomain) return
            lastDomain = domBox.currentText
            // cities, categories, regions and attributes are each marketplace's own
            const gone = []
            if (selCities.length) gone.push(tx("Города"))
            if (region !== null) gone.push(tx("весь регион"))
            if (selCats.length) gone.push(tx("Категории"))
            if (setKeys().length) gone.push(tx("Характеристики"))
            if (kaspi && distF.text !== "") { gone.push(tx("Радиус, км")); distF.text = "" }   // not one of Filters: fit_filters does not see it
            selCities = []; selCats = []; region = null; catKey = ""
            root.cityResults = []; root.cityQueried = false; root.catAll = []; root.attrDefs = []
            attrsLoad([]); attrsAll = false
            removed = gone
            fitFilters()
            loadOptions(false)
        }

        // ---- phrases
        function splitPhrases(text) { return addPhrases([], text) }
        function addPhrases(list, text) {
            const out = list.slice(), seen = out.map(p => p.toLowerCase())
            for (const part of text.split(",")) {
                const p = part.split(/\s+/).filter(w => w !== "").join(" ")
                if (p !== "" && seen.indexOf(p.toLowerCase()) < 0) { out.push(p); seen.push(p.toLowerCase()) }
            }
            return out
        }
        function commitPhrase() { const t = phraseF.text; phraseF.text = ""; phrases = addPhrases(phrases, t) }
        function removePhrase(i) { const a = phrases.slice(); a.splice(i, 1); phrases = a; phraseF.forceActiveFocus() }
        function editPhrase(i) {
            const p = phrases[i]
            const a = phrases.slice(); a.splice(i, 1)
            phrases = addPhrases(a, phraseF.text)
            phraseF.text = p
            phraseF.forceActiveFocus()
        }

        function clearForm() {
            formError = ""; removed = []; fitSent = null; support = null; loaded = null
            root.cityResults = []; root.cityQueried = false; root.catAll = []; root.attrDefs = []
            cityQ.text = ""; phraseF.text = ""; attrsAll = false
            loadLists()
        }
        function opened_() {
            lastDomain = domBox.currentText
            catKey = idsKey(selCats)
            loadOptions(false)
            updatePlan()
            open()
        }
        function openNew() {
            editId = 0; extraHours = 0; clearForm()
            nameF.text = ""; phrases = []; minF.text = ""; maxF.text = ""
            distF.text = ""; exclF.text = ""; intF.value = 5
            domBox.currentIndex = Math.max(0, domains.indexOf("olx.pl"))
            sortBox.currentIndex = 0; dropsBox.checked = true
            newBox.checked = false; usedBox.checked = false
            sellerBox.currentIndex = 0; exchBox.currentIndex = 0; pubBox.currentIndex = 0; pubFromF.text = ""; pubToF.text = ""
            selCities = []; selCats = []; region = null
            attrsLoad([])
            tgtBox.currentIndex = recipients.length > 0 ? 1 : 0
            opened_()
        }
        function openEdit(s) {
            editId = s.id
            const f = s.filters || {}
            clearForm()
            nameF.text = s.name; phrases = splitPhrases(s.query)
            minF.text = s.min_price === null ? "" : String(s.min_price)
            maxF.text = s.max_price === null ? "" : String(s.max_price)
            distF.text = s.distance ? String(s.distance) : ""
            exclF.text = s.exclude; intF.value = Math.round(s.interval_s / 60)
            domBox.currentIndex = Math.max(0, domains.indexOf(s.domain))
            sortBox.currentIndex = Math.max(0, sortKeys.indexOf(s.sort))
            dropsBox.checked = s.notify_drops
            const st = f.states || []
            newBox.checked = st.indexOf("new") >= 0; usedBox.checked = st.indexOf("used") >= 0
            sellerBox.currentIndex = f.seller === "private" ? 1 : (f.seller === "business" ? 2 : 0)
            exchBox.currentIndex = f.exchange === true ? 1 : (f.exchange === false ? 2 : 0)
            const hours = f.published_within_h || 0
            extraHours = hours > 0 && [168, 720, 2160].indexOf(hours) < 0 ? hours : 0
            pubBox.currentIndex = extraHours > 0 ? 5 : Math.max(0, [null, 168, 720, 2160].indexOf(f.published_within_h))
            pubFromF.text = f.published_from || ""
            pubToF.text = f.published_to || ""
            if (f.published_from || f.published_to) pubBox.currentIndex = 4
            selCities = (f.cities && f.cities.length) ? f.cities : (s.city_id ? [{ id: s.city_id, name: s.city_name }] : [])
            selCats = (f.categories && f.categories.length) ? f.categories : (s.category_id ? [{ id: s.category_id, name: "#" + s.category_id }] : [])
            region = f.region_id ? { id: f.region_id, name: f.region_name || ("#" + f.region_id) } : null
            let i = 0
            recipients.forEach((t, k) => { if (t.id === s.target_id) i = k + 1 })
            tgtBox.currentIndex = i
            attrsLoad(f.attrs)
            loaded = s
            opened_()
        }
        function num(t) { const v = parseFloat(t.replace(",", ".")); return isNaN(v) ? null : v }
        // a date as the core reads it (ДД/ММ/ГГГГ, ДД/ММ/ГГ, ГГГГ-ММ-ДД) → timestamp, null if unreadable
        function parseDay(t) {
            let m = /^(\d{1,2})\/(\d{1,2})\/(\d{2}|\d{4})$/.exec(t), y, mo, d
            if (m) { d = Number(m[1]); mo = Number(m[2]); y = Number(m[3]); if (m[3].length === 2) y += y < 70 ? 2000 : 1900 }
            else {
                m = /^(\d{4})-(\d{1,2})-(\d{1,2})$/.exec(t)
                if (!m) return null
                y = Number(m[1]); mo = Number(m[2]); d = Number(m[3])
            }
            const v = new Date(Date.UTC(y, mo - 1, d))
            return v.getUTCMonth() === mo - 1 && v.getUTCDate() === d ? v.getTime() : null
        }
        function problem() {
            const lo = num(minF.text), hi = num(maxF.text)
            if (lo !== null && hi !== null && lo > hi) return tx("Цена «от» больше цены «до»")
            if (pubBox.currentIndex !== 4) return ""
            const days = []
            for (const text of [pubFromF.text.trim(), pubToF.text.trim()]) {
                const day = text === "" ? null : parseDay(text)
                if (text !== "" && day === null) return tx("Не понял дату публикации: нужен вид ДД/ММ/ГГГГ") + " («" + text + "»)"
                days.push(day)
            }
            return days[0] !== null && days[1] !== null && days[0] > days[1] ? tx("Дата публикации «от» позже даты «до»") : ""
        }
        // values that were stored keep their order, new ones follow
        function inStoredOrder(list, stored, id) {
            const at = x => { const i = (stored || []).findIndex(y => id(y) === id(x)); return i < 0 ? 1e9 : i }
            return list.slice().sort((a, b) => at(a) - at(b))
        }
        // the search as typed: what save_search and search_plan take
        function buildInput() {
            const f = loaded && loaded.filters ? loaded.filters : {}
            const states = []
            if (newBox.checked) states.push("new")
            if (usedBox.checked) states.push("used")
            const range = pubBox.currentIndex === 4
            const to = tgtBox.currentIndex > 0 ? recipients[tgtBox.currentIndex - 1] : undefined
            return {
                id: editId, name: nameF.text, domain: domBox.currentText, query: addPhrases(phrases, phraseF.text).join(", "),
                min_price: num(minF.text), max_price: num(maxF.text),
                distance: distF.text && !isNaN(parseInt(distF.text)) ? parseInt(distF.text) : null,
                sort: sortKeys[sortBox.currentIndex] || "newest",
                exclude: exclF.text, interval_s: intF.value * 60, notify_drops: dropsBox.checked,
                target_id: to ? to.id : null,
                filters: {
                    cities: inStoredOrder(selCities, f.cities, c => c.id), categories: inStoredOrder(selCats, f.categories, c => c.id),
                    states: inStoredOrder(states, f.states, x => x),
                    region_id: region ? region.id : null, region_name: region ? region.name : null,
                    seller: [null, "private", "business"][sellerBox.currentIndex] || null,
                    exchange: exchBox.currentIndex === 1 ? true : exchBox.currentIndex === 2 ? false : null,
                    published_within_h: [null, 168, 720, 2160, null, extraHours][pubBox.currentIndex] || null,
                    published_from: range ? (pubFromF.text.trim() || null) : null,
                    published_to: range ? (pubToF.text.trim() || null) : null,
                    attrs: attrsForSave()
                }
            }
        }
        // ---- "what will be applied"
        readonly property string inputJson: JSON.stringify(buildInput())
        onInputJsonChanged: { formError = ""; planTimer.restart() }
        Timer { id: planTimer; interval: 300; onTriggered: searchDlg.updatePlan() }
        function updatePlan() { planTimer.stop(); plan = JSON.parse(Backend.search_plan(JSON.stringify(buildInput()))) }
        readonly property string planError: problem() || plan.error || ""
        function facts() {
            const i = JSON.parse(inputJson), f = i.filters, out = [i.domain]
            if (i.query !== "") out.push(i.query)
            out.push(f.categories.length ? f.categories.map(c => c.name).join(", ") : tx("все категории"))
            out.push(f.cities.length ? f.cities.map(c => c.name).join(", ") : f.region_id !== null ? tx("регион ") + f.region_name : tx("вся страна"))
            if (i.min_price !== null || i.max_price !== null)
                out.push(tx("Цена") + (i.min_price !== null ? " " + tx("от") + " " + i.min_price : "") + (i.max_price !== null ? " " + tx("до") + " " + i.max_price : ""))
            const set = []
            if (f.states.length) set.push(f.states.map(x => x === "new" ? tx("Новый") : tx("Б.У.")).join(" / "))
            if (f.seller !== null) set.push(sellerBox.currentText)
            if (f.exchange !== null) set.push(exchBox.currentText)
            if (f.published_within_h !== null || f.published_from !== null || f.published_to !== null) set.push(tx("Опубликовано"))
            if (i.distance !== null) set.push(tx("Радиус, км") + ": " + i.distance)
            if (f.attrs.length) set.push(tx("Характеристики") + ": " + f.attrs.length)
            if (i.exclude.trim() !== "") set.push(tx("Исключить слова"))
            return out.concat(set).join(" · ")
        }
        function requestList() {
            const r = plan.requests.slice(0, 20).map((x, n) => (n + 1) + ". " + (x || tx("все объявления")))
            return r.join("\n") + (plan.requests.length > 20 ? "\n…" : "")
        }
        // ---- does saving start the search over? (mirrors what the store compares)
        function fetched(o, f) {
            return JSON.stringify([o.domain, o.min_price, o.max_price, o.city_id || null, o.category_id || null, o.distance || null, o.exclude,
                (f.cities || []).map(c => [c.id, c.name]), f.region_id || null, f.region_name || null, (f.categories || []).map(c => [c.id, c.name]),
                f.states || [], f.exchange === undefined ? null : f.exchange, f.seller || null, f.published_within_h || null, f.published_from || null, f.published_to || null,
                (f.attrs || []).map(a => [a.key, a.values || [], a.from === undefined ? null : a.from, a.to === undefined ? null : a.to, a.category_id === undefined ? null : a.category_id])])
        }
        readonly property string changeNote: {
            if (editId <= 0 || loaded === null) return ""
            const i = JSON.parse(inputJson), f = i.filters
            // as the core stores it: a source never keeps what it cannot apply
            if (i.domain.indexOf("kaspi") >= 0) { f.region_id = null; f.region_name = null; f.states = []; f.exchange = null; i.distance = null }
            if (i.domain === "kaspi.kz") { f.seller = null; f.published_within_h = null; f.published_from = null; f.published_to = null }
            if (f.cities.length) { f.region_id = null; f.region_name = null }
            if (!(i.distance > 0)) i.distance = null
            const before = splitPhrases(loaded.query), now = splitPhrases(i.query)
            const kept = i.query === loaded.query || (before.length > 0 && before.every(p => now.indexOf(p) >= 0))
            if (!kept || fetched(i, f) !== fetched(loaded, loaded.filters || {})) return tx("Список будет загружен заново")
            return now.some(p => before.indexOf(p) < 0) ? tx("Загруженные объявления сохранятся") : ""
        }
        function save() {
            formError = problem()
            if (formError !== "") return
            updatePlan()
            if (plan.error) return
            Backend.save_search(JSON.stringify(buildInput()))
        }
        onOpened: phraseF.forceActiveFocus()

        // a set filter the source or the category does not have
        component OffNote: RowLayout {
            id: off
            signal removeFilter()
            Layout.fillWidth: true
            Label { Layout.fillWidth: true; wrapMode: Text.Wrap; color: root.th.warn; font.pixelSize: 12; text: root.tx("не поддерживается этой категорией") }
            IconButton { glyph: "x"; iconSize: 14; implicitHeight: 28; tip: root.tx("Убрать фильтр"); Accessible.name: tip; onClicked: off.removeFilter() }
        }

        footer: DialogButtonBox {
            IconButton { highlighted: true; glyph: "save"; text: tx("Сохранить"); enabled: searchDlg.planError === ""; DialogButtonBox.buttonRole: DialogButtonBox.ActionRole; onClicked: searchDlg.save() }
            IconButton { glyph: "x"; text: tx("Отмена"); DialogButtonBox.buttonRole: DialogButtonBox.RejectRole; onClicked: searchDlg.close() }
        }

        // ---- what will be applied
        ColumnLayout {
            id: summary
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.bottom: parent.bottom
            spacing: 2
            Rectangle { Layout.fillWidth: true; Layout.topMargin: 4; implicitHeight: 1; color: root.th.mid }
            Label {
                Layout.fillWidth: true
                visible: searchDlg.removed.length > 0
                wrapMode: Text.Wrap
                color: root.th.warn
                text: tx("Убрано, так как не поддерживается") + ": " + searchDlg.removed.join(", ")
            }
            Label {
                Layout.fillWidth: true
                visible: text !== ""
                wrapMode: Text.Wrap
                color: root.th.info
                text: searchDlg.changeNote
            }
            RowLayout {
                Layout.fillWidth: true
                spacing: 8
                Label { text: tx("Будет применено"); font.bold: true }
                Label {
                    id: factsLabel
                    Layout.fillWidth: true
                    elide: Text.ElideRight
                    text: searchDlg.facts()
                    HoverHandler { id: factsHover }
                    ToolTip.visible: factsHover.hovered && truncated
                    ToolTip.text: text
                }
                Label {
                    activeFocusOnTab: true
                    color: searchDlg.plan.count > searchDlg.plan.max ? root.th.warn : root.th.muted
                    font.underline: activeFocus
                    text: tx("Запросов") + ": " + searchDlg.plan.count + " " + tx("из") + " " + searchDlg.plan.max
                    Accessible.name: text + ". " + searchDlg.requestList()
                    HoverHandler { id: countHover }
                    ToolTip.visible: (countHover.hovered || activeFocus) && searchDlg.plan.requests.length > 0
                    ToolTip.text: searchDlg.requestList()
                }
            }
            Label {
                Layout.fillWidth: true
                visible: text !== ""
                wrapMode: Text.Wrap
                color: root.th.warn
                text: searchDlg.planError ? "⚠ " + searchDlg.planError : ""
            }
            Label {
                Layout.fillWidth: true
                visible: searchDlg.formError !== "" && searchDlg.formError !== searchDlg.planError
                wrapMode: Text.Wrap
                color: root.th.bad
                text: "⚠ " + searchDlg.formError
            }
        }

        ScrollView {
            id: dlgScroll
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.top: parent.top
            anchors.bottom: summary.top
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
                    model: searchDlg.domains
                    Layout.fillWidth: true
                    onActivated: searchDlg.domainChanged()
                }
                Label { text: tx("Запрос"); Layout.alignment: Qt.AlignTop; topPadding: 9 }
                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: 6
                    Flow {
                        id: chipFlow
                        Layout.fillWidth: true
                        visible: searchDlg.phrases.length > 0
                        spacing: 6
                        Repeater {
                            model: searchDlg.phrases
                            delegate: Rectangle {
                                id: chip
                                required property string modelData
                                required property int index
                                width: chipRow.implicitWidth
                                height: 32
                                radius: 16
                                color: root.th.button
                                border.width: chipText.activeFocus || chipX.activeFocus ? 2 : 1
                                border.color: chipText.activeFocus || chipX.activeFocus ? root.th.highlight : root.th.mid
                                Row {
                                    id: chipRow
                                    height: parent.height
                                    AbstractButton {
                                        id: chipText
                                        height: parent.height
                                        leftPadding: 12
                                        rightPadding: 6
                                        focusPolicy: Qt.StrongFocus
                                        Accessible.name: tx("Изменить фразу") + ": " + chip.modelData
                                        contentItem: Label {
                                            text: chip.modelData
                                            elide: Text.ElideRight
                                            verticalAlignment: Text.AlignVCenter
                                            width: Math.min(implicitWidth, chipFlow.width - 70)
                                        }
                                        ToolTip.visible: hovered
                                        ToolTip.delay: 400
                                        ToolTip.text: tx("Изменить фразу")
                                        onClicked: searchDlg.editPhrase(chip.index)
                                        Keys.onReturnPressed: clicked()
                                        Keys.onDeletePressed: searchDlg.removePhrase(chip.index)
                                    }
                                    AbstractButton {
                                        id: chipX
                                        height: parent.height
                                        width: 28
                                        focusPolicy: Qt.StrongFocus
                                        Accessible.name: tx("Убрать фразу") + ": " + chip.modelData
                                        contentItem: Item { SvgIcon { anchors.centerIn: parent; name: "x"; size: 14; color: chipX.hovered ? root.th.bad : root.th.muted } }
                                        onClicked: searchDlg.removePhrase(chip.index)
                                        Keys.onReturnPressed: clicked()
                                    }
                                }
                            }
                        }
                    }
                    TextField {
                        id: phraseF
                        implicitHeight: 36
                        Layout.fillWidth: true
                        placeholderText: searchDlg.phrases.length ? tx("ещё фраза") : tx("например: iphone 12 128gb")
                        Accessible.name: tx("Запрос")
                        ToolTip.visible: hovered
                        ToolTip.delay: 600
                        ToolTip.text: tx("Что искать. Enter или запятая добавляет фразу, Backspace в пустом поле возвращает последнюю. Без слов тоже можно, если выбрана категория.")
                        onTextChanged: if (text.indexOf(",") >= 0) searchDlg.commitPhrase()
                        onAccepted: searchDlg.commitPhrase()
                        Keys.onPressed: event => {
                            if (event.key === Qt.Key_Backspace && text === "" && searchDlg.phrases.length > 0) {
                                searchDlg.editPhrase(searchDlg.phrases.length - 1)
                                event.accepted = true
                            }
                        }
                    }
                }
                Label { text: tx("Название поиска") }
                TextField { implicitHeight: 36; id: nameF; Layout.fillWidth: true; placeholderText: tx("как у запроса, если пусто"); ToolTip.visible: hovered; ToolTip.delay: 600; ToolTip.text: tx("для списка и вкладки, на результаты не влияет") }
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

                    OffNote { visible: searchDlg.unsupported("region", searchDlg.region !== null); onRemoveFilter: searchDlg.region = null }

                    RowLayout {
                        TextField {
                            implicitHeight: 36
                            id: cityQ
                            Layout.fillWidth: true
                            placeholderText: searchDlg.offered("region") ? tx("введите название города или региона") : tx("введите название города")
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
                                        visible: searchDlg.offered("region") && !!modelData.region_id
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
                Label { text: tx("Радиус, км"); visible: distF.visible }
                TextField { visible: searchDlg.offered("radius") || text !== ""; implicitHeight: 36; id: distF; Layout.fillWidth: true; placeholderText: tx("для выбранных городов") }
                Item { visible: radiusOff.visible; implicitWidth: 1; implicitHeight: 1 }
                OffNote { id: radiusOff; visible: searchDlg.unsupported("radius", distF.text !== ""); onRemoveFilter: distF.text = "" }

                Label { text: tx("Категории") }
                RowLayout {
                    Layout.fillWidth: true
                    Label {
                        Layout.fillWidth: true
                        elide: Text.ElideRight
                        text: searchDlg.selCats.length ? searchDlg.selCats.map(c => c.name).join(", ") : tx("все категории")
                    }
                    // its place is kept while nothing loads: the form does not jump
                    BusyIndicator { running: root.attrBusy; opacity: running ? 1 : 0; implicitWidth: 22; implicitHeight: 22 }
                    IconButton { glyph: "list"; text: tx("Выбрать…"); onClicked: catDlg.openFor(domBox.currentText) }
                }
                Item { visible: optFailed.visible; implicitWidth: 1; implicitHeight: 1 }
                RowLayout {
                    id: optFailed
                    visible: root.attrError !== ""
                    Layout.fillWidth: true
                    Label { Layout.fillWidth: true; wrapMode: Text.Wrap; color: root.th.bad; text: tx("Фильтры не загрузились") + ": " + root.attrError }
                    IconButton { glyph: "refresh"; text: tx("Повторить"); onClicked: searchDlg.loadOptions(false) }
                }

                Label { text: tx("Характеристики"); Layout.alignment: Qt.AlignTop }
                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: 6
                    RowLayout {
                        HelpButton { topic: "search_attrs" }
                        Label {
                            Layout.fillWidth: true
                            wrapMode: Text.Wrap
                            opacity: 0.65
                            visible: searchDlg.selCats.length !== 1
                            text: tx("Нужна ровно одна категория")
                            HoverHandler { id: oneCatHover }
                            ToolTip.visible: oneCatHover.hovered
                            ToolTip.text: tx("Выберите ровно одну категорию (чем точнее, тем лучше): для неё появятся характеристики — марка, модель, год, память и другие")
                        }
                        IconButton { glyph: "refresh"; text: ""; visible: searchDlg.selCats.length === 1; tip: tx("Обновить список характеристик с сайта"); onClicked: searchDlg.loadOptions(true) }
                    }
                    Label { visible: searchDlg.selCats.length === 1 && !root.attrBusy && root.attrError === "" && searchDlg.attrGroups.length === 0; opacity: 0.65; Layout.fillWidth: true; wrapMode: Text.Wrap; text: tx("Для этой категории нет дополнительных характеристик: выберите более точную подкатегорию") }
                    RowLayout {
                        visible: searchDlg.orphanKeys.length > 0
                        Layout.fillWidth: true
                        Label {
                            Layout.fillWidth: true
                            wrapMode: Text.Wrap
                            color: root.th.warn
                            text: tx("Заданные характеристики") + ": " + searchDlg.orphanKeys.length + (searchDlg.selCats.length === 1 && searchDlg.support !== null ? " — " + tx("не поддерживается этой категорией") : "")
                        }
                        IconButton { glyph: "x"; iconSize: 14; implicitHeight: 28; tip: tx("Убрать фильтр"); Accessible.name: tip; onClicked: searchDlg.orphanKeys.slice().forEach(k => searchDlg.dropAttr(k)) }
                    }
                    Repeater {
                        model: searchDlg.attrShown
                        delegate: RowLayout {
                            id: arow
                            required property var modelData
                            Layout.fillWidth: true
                            spacing: 8
                            Label { Layout.preferredWidth: 170; elide: Text.ElideRight; text: arow.modelData.label + (arow.modelData.unit ? ", " + arow.modelData.unit : ""); ToolTip.visible: ma2.containsMouse; ToolTip.text: arow.modelData.key; MouseArea { id: ma2; anchors.fill: parent; hoverEnabled: true } }
                            // list of values: several can be chosen (the site treats them as "or")
                            IconButton { visible: arow.modelData.kind === "enum"; glyph: "list"; text: ""; tip: tx("Выбрать значения"); onClicked: attrValDlg.openFor(arow.modelData) }
                            Label {
                                visible: arow.modelData.kind === "enum"
                                Layout.fillWidth: true
                                elide: Text.ElideRight
                                opacity: (searchDlg.attrVals[arow.modelData.key] || []).length ? 1 : 0.5
                                text: (searchDlg.attrVals[arow.modelData.key] || []).length ? searchDlg.attrVals[arow.modelData.key].map(v => searchDlg.valueLabel(arow.modelData, v)).join(", ") : tx("любое")
                            }
                            IconButton { visible: arow.modelData.kind === "enum" && (searchDlg.attrVals[arow.modelData.key] || []).length > 0; glyph: "x"; iconSize: 14; text: ""; tip: tx("Сбросить"); onClicked: searchDlg.setAttr(arow.modelData.key, []) }
                            // numeric range
                            TextField { visible: arow.modelData.kind === "float"; implicitHeight: 36; Layout.preferredWidth: 110; placeholderText: tx("от"); text: searchDlg.attrFrom[arow.modelData.key] || ""; onTextEdited: searchDlg.attrFrom = searchDlg.setRange(searchDlg.attrFrom, arow.modelData.key, text) }
                            TextField { visible: arow.modelData.kind === "float"; implicitHeight: 36; Layout.preferredWidth: 110; placeholderText: tx("до"); text: searchDlg.attrTo[arow.modelData.key] || ""; onTextEdited: searchDlg.attrTo = searchDlg.setRange(searchDlg.attrTo, arow.modelData.key, text) }
                            Item { visible: arow.modelData.kind === "float"; Layout.fillWidth: true }
                            TCheck { visible: arow.modelData.kind === "bool"; checked: (searchDlg.attrVals[arow.modelData.key] || [""])[0] === "1"; text: tx("да"); onToggled: searchDlg.setAttr(arow.modelData.key, checked ? ["1"] : []) }
                            Item { visible: arow.modelData.kind === "bool"; Layout.fillWidth: true }
                        }
                    }
                    IconButton { visible: searchDlg.attrGroups.length > 8; glyph: searchDlg.attrsAll ? "chevron-up" : "chevron-down"; text: searchDlg.attrsAll ? tx("Свернуть") : tx("Показать все") + " (" + searchDlg.attrGroups.length + ")"; onClicked: searchDlg.attrsAll = !searchDlg.attrsAll }
                }

                Label { text: tx("Состояние"); visible: stateRow.visible }
                RowLayout {
                    id: stateRow
                    visible: searchDlg.offered("state") || newBox.checked || usedBox.checked
                    TCheck { id: newBox; text: tx("Новый") }
                    TCheck { id: usedBox; text: tx("Б.У."); ToolTip.visible: hovered; ToolTip.delay: 400; ToolTip.text: tx("Бывшее в употреблении") }
                }
                Item { visible: stateOff.visible; implicitWidth: 1; implicitHeight: 1 }
                OffNote { id: stateOff; visible: searchDlg.unsupported("state", newBox.checked || usedBox.checked); onRemoveFilter: { newBox.checked = false; usedBox.checked = false } }
                Label { text: tx("Продавец"); visible: sellerBox.visible }
                ComboBox { visible: searchDlg.offered("seller") || currentIndex > 0; implicitHeight: 36; id: sellerBox; Layout.fillWidth: true; model: [tx("любой"), tx("частное лицо"), tx("компания")] }
                Item { visible: sellerOff.visible; implicitWidth: 1; implicitHeight: 1 }
                OffNote { id: sellerOff; visible: searchDlg.unsupported("seller", sellerBox.currentIndex > 0); onRemoveFilter: sellerBox.currentIndex = 0 }
                Label { text: tx("Обмен"); visible: exchBox.visible }
                ComboBox { visible: searchDlg.offered("exchange") || currentIndex > 0; implicitHeight: 36; id: exchBox; Layout.fillWidth: true; model: [tx("не важно"), tx("только обмен"), tx("скрыть обмен")] }
                Item { visible: exchOff.visible; implicitWidth: 1; implicitHeight: 1 }
                OffNote { id: exchOff; visible: searchDlg.unsupported("exchange", exchBox.currentIndex > 0); onRemoveFilter: exchBox.currentIndex = 0 }
                Label { text: tx("Опубликовано"); visible: pubBox.visible }
                ComboBox { visible: searchDlg.offered("period") || currentIndex > 0; implicitHeight: 36; id: pubBox; Layout.fillWidth: true; model: [tx("за всё время"), tx("за 7 дней"), tx("за 30 дней"), tx("за 3 месяца"), tx("от") + " – " + tx("до")].concat(searchDlg.extraHours > 0 ? [tx("за") + " " + searchDlg.extraHours + " " + tx("ч")] : []) }
                RowLayout {
                    visible: pubBox.currentIndex === 4
                    Layout.columnSpan: 2
                    TextField { implicitHeight: 36; id: pubFromF; Layout.preferredWidth: 140; placeholderText: tx("от") + " DD/MM/YY" }
                    TextField { implicitHeight: 36; id: pubToF; Layout.preferredWidth: 140; placeholderText: tx("до") + " DD/MM/YY" }
                }
                Item { visible: pubOff.visible; implicitWidth: 1; implicitHeight: 1 }
                OffNote { id: pubOff; visible: searchDlg.unsupported("period", pubBox.currentIndex > 0); onRemoveFilter: { pubBox.currentIndex = 0; pubFromF.text = ""; pubToF.text = "" } }
                Label { text: tx("Исключить слова") }
                TextField { implicitHeight: 36; id: exclF; Layout.fillWidth: true; placeholderText: tx("через запятую: etui, case") }
                Label { text: tx("Сортировка"); visible: !searchDlg.classifieds }
                ComboBox { visible: !searchDlg.classifieds; implicitHeight: 36; id: sortBox; Layout.fillWidth: true; model: [tx("Новые"), tx("Дешевле"), tx("Дороже"), tx("Релевантность")] }
                Label { text: tx("Интервал, мин") }
                SpinBox { implicitHeight: 36; id: intF; from: 1; to: 1440; value: 5; editable: true }
                Label { text: tx("Снижение цены") }
                TCheck { id: dropsBox; checked: true; text: tx("уведомлять") }
                Label { text: tx("Получатель") }
                ComboBox {
                    implicitHeight: 36
                    id: tgtBox
                    Layout.fillWidth: true
                    model: [tx("— никому —")].concat(searchDlg.recipients.map(t => t.text))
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
        onClosed: searchDlg.categoriesChanged()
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
            currentFile = StandardPaths.writableLocation(StandardPaths.DocumentsLocation) + "/olx-radars-qt-" + Qt.formatDate(new Date(), "yyyy-MM-dd") + "." + fmt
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

    // ------------------------------------------------ attribute values (several can be ticked)
    Dialog {
        id: attrValDlg
        title: group ? group.label : ""
        modal: true
        parent: Overlay.overlay
        anchors.centerIn: parent
        width: Math.min(460, root.width - 60)
        height: Math.min(560, root.height - 60)
        property var group: null
        property var chosen: []
        function openFor(g) { group = g; chosen = (searchDlg.attrVals[g.key] || []).slice(); valFilter.text = ""; open() }
        function toggle(v, on) { chosen = on ? chosen.concat([v]) : chosen.filter(x => x !== v) }
        footer: DialogButtonBox {
            IconButton { glyph: "check"; highlighted: true; text: tx("Готово"); DialogButtonBox.buttonRole: DialogButtonBox.AcceptRole; onClicked: { searchDlg.setAttr(attrValDlg.group.key, attrValDlg.chosen); attrValDlg.close() } }
            IconButton { glyph: "x"; text: tx("Отмена"); DialogButtonBox.buttonRole: DialogButtonBox.RejectRole; onClicked: attrValDlg.close() }
        }
        contentItem: ColumnLayout {
            TextField { id: valFilter; implicitHeight: 36; Layout.fillWidth: true; placeholderText: tx("поиск по названию…") }
            Label { opacity: 0.65; text: tx("Выбрано") + ": " + attrValDlg.chosen.length }
            ListView {
                Layout.fillWidth: true
                Layout.fillHeight: true
                clip: true
                model: attrValDlg.group ? attrValDlg.group.values.filter(v => valFilter.text === "" || v.label.toLowerCase().indexOf(valFilter.text.toLowerCase()) >= 0) : []
                ScrollBar.vertical: ScrollBar {}
                delegate: TCheck { required property var modelData; width: ListView.view.width; text: modelData.label; checked: attrValDlg.chosen.indexOf(modelData.value) >= 0; onToggled: attrValDlg.toggle(modelData.value, checked) }
            }
        }
    }

    // ------------------------------------------------ listing card
    Dialog {
        id: card
        modal: true
        parent: Overlay.overlay
        anchors.centerIn: parent
        width: Math.min(820, root.width - 40)
        height: Math.min(860, root.height - 40)
        property var d: null
        property var pane: null
        property string listingKey: ""
        property var similar: null        // answer of Backend.similar for listingKey
        property bool similarBusy: false
        property string similarError: ""
        property string detailsError: ""  // the own page of a Kaspi ad was not read
        // parts of a Kaspi Shop card: null = not asked, else {busy, data, at, error}
        property var product: null
        property var offers: null
        property var reviews: null
        property bool offersPending: false  // sellers are asked for once the product has answered (one request per 10 s)
        property string offersAsked: "offers"
        property bool offersExhausted: false
        property bool oldShown: false
        property bool descOpen: false
        property bool specsOpen: false
        property int reviewsShown: 5
        readonly property var older: d && d.ai_history ? d.ai_history : []
        readonly property var similarItems: similar && similar.items ? similar.items.slice(0, 5) : []
        readonly property var market: similar && similar.market ? similar.market : null
        readonly property string source: !d ? "" : d.row.domain === "kaspi.kz" ? "shop" : d.row.domain === "obyavleniya.kaspi.kz" ? "ads" : "olx"
        readonly property var history: d && d.history.length > 1 ? d.history : []
        readonly property var sellers: offers && offers.data ? offers.data.items : []
        readonly property real bestPrice: sellers.length ? Math.min.apply(null, sellers.map(o => o.price)) : 0
        readonly property string descText: product && product.data && product.data.description ? product.data.description : d ? d.description_text : ""
        readonly property var specRows: {
            const out = []
            if (!d) return out
            const specs = product && product.data ? product.data.specs : []
            if (specs.length) {
                let group = ""
                for (const s of specs) {
                    if (s.group !== group && s.group !== "") out.push({ head: s.group })
                    group = s.group
                    out.push({ name: s.name, value: s.value })
                }
            } else {
                // rating and reviews of a shop product have their own section
                for (const a of d.row.attrs)
                    if (source !== "shop" || (a[0] !== "Рейтинг" && a[0] !== "Отзывов")) out.push({ name: tx(a[0]), value: tx(a[1]) })
            }
            return out
        }
        function kindText(k) { return k === "same_item" ? tx("тот же товар") : k === "same_model" ? tx("та же модель") : tx("похожее") }
        function fill(s, a, b) { return tx(s).replace("{0}", () => a).replace("{1}", () => b) }
        function attr(name) { const a = d ? d.row.attrs.find(x => x[0] === name) : undefined; return a ? a[1] : "" }
        function moment(s) { return new Date(String(s).replace(" ", "T").replace(/\.\d+/, "")).getTime() }
        function renewed() { return !!(d && d.row.refreshed && d.row.created && Math.abs(moment(d.row.refreshed) - moment(d.row.created)) > 3600000) }
        function delivery(days) { return days === 0 ? tx("доставка сегодня") : days === 1 ? tx("доставка завтра") : fill("доставка, дней: {0}", days) }
        function sellerFigures(o) {
            const v = []
            if (o.rating !== null) v.push("★ " + o.rating.toFixed(1))
            if (o.reviews !== null) v.push(fill("отзывов о продавце: {0}", o.reviews))
            if (o.delivery_days !== null) v.push(delivery(o.delivery_days))
            return v.join("  ·  ")
        }
        title: d ? d.row.title : ""
        readonly property var meta: { try { return d && d.row.ai && d.row.ai.meta ? JSON.parse(d.row.ai.meta) : null } catch (e) { return null } }

        function openFor(p, key) {
            pane = p
            const j = p.listingModel.details(key)
            if (j === "") { root.statusOk = false; root.status = tx("Объявление больше недоступно"); return }
            d = JSON.parse(j)
            listingKey = key
            similar = null
            similarError = ""
            product = null
            offers = null
            reviews = null
            offersPending = false
            offersExhausted = false
            oldShown = false
            descOpen = false
            specsOpen = false
            reviewsShown = 5
            rating = false
            ratingError = ""
            talk = []
            asking = false
            askError = ""
            askField.text = ""
            cardScroll.ScrollBar.vertical.position = 0
            open()
            Backend.mark_viewed(JSON.stringify([key]))
            askSimilar()
            if (source === "shop") {
                offers = { busy: true, data: null, at: "", error: "" }
                offersPending = true
                load("product", "product", false)
            }
        }
        function askSimilar() {
            similarBusy = true
            similarError = ""
            detailsError = ""
            Backend.similar(listingKey)
        }
        // `name` is the property (product, offers, reviews), `what` the request; what is already shown stays
        function load(name, what, refresh) {
            const old = card[name]
            card[name] = { busy: true, data: old ? old.data : null, at: old ? old.at : "", error: "" }
            if (name === "offers") {
                offersAsked = what
                if (what === "offers") offersExhausted = false
            }
            Backend.shop_part(listingKey, what, refresh)
        }
        function showPart(kind, ok, json) {
            if (!ok || !visible) return
            const o = JSON.parse(json)
            if (o.key !== listingKey) return
            const old = card[kind] || { data: null, at: "" }
            const failed = o.error !== undefined
            if (kind === "offers" && !failed && offersAsked === "more_offers" && old.data && o.offers.items.length <= old.data.items.length) offersExhausted = true
            card[kind] = failed ? { busy: false, data: old.data, at: old.at, error: o.error } : { busy: false, data: o[kind], at: o.fetched_at, error: "" }
            if (kind !== "product") return
            // the description and characteristics are now stored with the listing
            if (!failed) reread()
            if (offersPending) {
                offersPending = false
                load("offers", "offers", false)
            }
        }
        function reread() {
            const j = pane.listingModel.details(listingKey)
            if (j !== "") d = JSON.parse(j)
        }
        property bool rating: false
        property string ratingError: ""
        property var talk: []             // questions and answers of the open card, not stored
        property bool asking: false
        property string askError: ""
        function ask(text) {
            const q = text.trim()
            if (q === "" || asking) return
            asking = true; askError = ""
            Backend.ask_ai(listingKey, q, JSON.stringify(talk))
        }
        function showAnswer(ok, json) {
            const o = ok ? JSON.parse(json) : { key: listingKey, error: json }
            if (!visible || o.key !== listingKey) return
            asking = false
            if (o.error !== undefined) { askError = o.error; return }
            talk = talk.concat([{ question: o.question, answer: o.answer }])
            askField.text = ""
        }
        function askRating() { rating = true; ratingError = ""; Backend.rate_photos(listingKey) }
        function showRating(ok, json) {
            const o = ok ? JSON.parse(json) : { key: listingKey, error: json }
            if (!visible || o.key !== listingKey) return
            rating = false
            if (o.error !== undefined) ratingError = o.error
            else reread()
        }
        function showSimilar(ok, json) {
            if (!visible) return
            // a failure is a bare message: it can only belong to the request that is waiting
            if (!ok) {
                if (similarBusy) { similarBusy = false; similarError = json }
                return
            }
            const o = JSON.parse(json)
            if (o.key !== listingKey) return
            similarBusy = false
            // the ad's own page has just been read: show what it added
            if (o.details) reread()
            similar = o
            detailsError = o.details_error || ""
        }

        // selectable text; titles, descriptions and names come from outside, so plain text only
        component CardText: TextEdit {
            readOnly: true
            selectByMouse: true
            textFormat: TextEdit.PlainText
            wrapMode: TextEdit.Wrap
            color: root.th.text
            selectionColor: root.th.highlight
            selectedTextColor: root.th.hlText
            Layout.fillWidth: true
            Layout.minimumWidth: 0
        }
        component CardHead: Label {
            Layout.fillWidth: true
            Layout.topMargin: 6
            wrapMode: Text.Wrap
            font.bold: true
            font.pixelSize: 15
        }
        component MoreButton: IconButton {
            property bool expanded: false
            glyph: expanded ? "chevron-up" : "chevron-down"
            text: expanded ? tx("Свернуть") : tx("Показать полностью")
        }
        // a block that is read on request: heading, content, then its own waiting / error / no data state
        component CardPart: ColumnLayout {
            id: cp
            property string heading: ""
            property var part: null
            property bool empty: false
            default property alias content: body.data
            signal refresh()
            signal retry()
            Layout.fillWidth: true
            spacing: 6
            RowLayout {
                Layout.fillWidth: true
                CardHead { text: cp.heading }
                IconButton {
                    visible: cp.part !== null && cp.part.data !== null
                    enabled: cp.part !== null && !cp.part.busy
                    glyph: "refresh"
                    Accessible.name: tx("Обновить")
                    tip: cp.part && cp.part.at !== "" ? tx("Обновить") + " · " + card.fill("получено {0}", root.localDate(cp.part.at)) : tx("Обновить")
                    onClicked: cp.refresh()
                }
            }
            ColumnLayout {
                id: body
                Layout.fillWidth: true
                spacing: 6
            }
            RowLayout {
                visible: cp.part !== null && cp.part.busy
                Layout.fillWidth: true
                spacing: 8
                BusyIndicator { running: parent.visible; implicitWidth: 28; implicitHeight: 28 }
                Label { Layout.fillWidth: true; wrapMode: Text.Wrap; opacity: 0.7; text: tx("Загружается, до 10–20 секунд") }
            }
            CardText { visible: cp.part !== null && !cp.part.busy && cp.part.error !== ""; color: root.th.bad; text: cp.part ? cp.part.error : "" }
            IconButton { visible: cp.part !== null && !cp.part.busy && cp.part.error !== ""; glyph: "refresh"; text: tx("Повторить"); onClicked: cp.retry() }
            Label { visible: cp.part !== null && !cp.part.busy && cp.part.error === "" && cp.part.data !== null && cp.empty; opacity: 0.6; text: tx("Нет данных") }
        }

        // the title is the seller's text: an own header, because the standard one reads rich text
        header: CardText {
            padding: 14
            bottomPadding: 6
            font.bold: true
            font.pixelSize: 17
            text: card.title.substring(0, 300)
        }
        footer: DialogButtonBox {
            IconButton { glyph: "sparkle"; text: card.d && card.d.row.ai ? tx("Обновить AI-анализ") : tx("Анализировать (AI)"); DialogButtonBox.buttonRole: DialogButtonBox.ActionRole; onClicked: Backend.analyze_keys(JSON.stringify([card.d.row.domain + ":" + card.d.row.listing_id])) }
            IconButton { glyph: "external"; text: card.source === "olx" ? tx("Открыть на OLX") : tx("Открыть на Kaspi"); DialogButtonBox.buttonRole: DialogButtonBox.ActionRole; onClicked: { Backend.mark_viewed(JSON.stringify([card.listingKey])); Qt.openUrlExternally(card.d.row.url) } }
            IconButton { glyph: "x"; text: tx("Закрыть"); DialogButtonBox.buttonRole: DialogButtonBox.RejectRole; onClicked: card.close() }
        }

        ScrollView {
            id: cardScroll
            anchors.fill: parent
            contentWidth: availableWidth
            clip: true
            ColumnLayout {
                width: cardScroll.availableWidth - 8
                spacing: 8
                visible: card.d !== null

                CardText {
                    font.pixelSize: 22
                    font.bold: true
                    text: card.d ? root.priceText(card.d.row.price, card.d.row.currency) : ""
                }
                CardText {
                    visible: text !== ""
                    opacity: 0.7
                    text: !card.d || !card.d.row.created ? "" : tx("Создано") + ": " + root.localDate(card.d.row.created)
                        + (card.renewed() ? "  ·  " + tx("обновлено") + ": " + root.localDate(card.d.row.refreshed) : "")
                }
                GridLayout {
                    Layout.fillWidth: true
                    columns: 2
                    columnSpacing: 14
                    rowSpacing: 3
                    Label { text: tx("Состояние"); opacity: 0.7; visible: stateValue.visible }
                    CardText { id: stateValue; visible: card.source === "olx" || (!!card.d && !!card.d.row.state); text: card.d ? root.stateRu(card.d.row.state) : "" }
                    Label { text: tx("Статус"); opacity: 0.7 }
                    CardText { text: card.d ? tx(({ new: "Новое", watch: "Наблюдаю", contacted: "Связался", rejected: "Отклонено", done: "Завершено" })[card.d.row.status] || "Новое") : "" }
                    Label { text: tx("Обмен"); opacity: 0.7; visible: exchangeValue.visible }
                    CardText { id: exchangeValue; visible: card.source === "olx" || (!!card.d && card.d.row.exchange !== null); text: card.d ? (card.d.row.exchange === true ? tx("Да") : card.d.row.exchange === false ? tx("Нет") : tx("Неизвестно")) : "" }
                    Label { text: tx("Продавец"); opacity: 0.7; visible: card.source === "olx" }
                    CardText { visible: card.source === "olx"; text: card.d ? ((card.d.row.seller || "—") + (card.d.row.business === true ? tx(" (компания)") : "")) : "" }
                    Label { text: tx("Город"); opacity: 0.7; visible: cityValue.visible }
                    CardText { id: cityValue; visible: card.source === "olx" || text !== ""; text: card.d ? [card.d.row.city, card.d.address].filter(x => !!x).join(", ") || (card.source === "olx" ? "—" : "") : "" }
                    Label { text: tx("Источник"); opacity: 0.7 }
                    CardText { text: card.d ? card.d.row.domain : "" }
                    Label { text: tx("Ссылка"); opacity: 0.7; Layout.alignment: Qt.AlignTop }
                    CardText { wrapMode: TextEdit.WrapAnywhere; text: card.d ? card.d.row.url : "" }
                }

                // seller of a Kaspi classified ad: what its own page told
                ColumnLayout {
                    visible: card.source === "ads"
                    Layout.fillWidth: true
                    spacing: 4
                    readonly property bool known: !!(card.d && (card.d.row.seller || card.d.row.seller_since || card.d.row.business !== null || card.d.row.views !== null))
                    id: adSeller
                    CardHead { text: tx("Продавец") }
                    CardText { visible: text !== ""; text: card.d && card.d.row.seller ? card.d.row.seller : "" }
                    GridLayout {
                        Layout.fillWidth: true
                        columns: 2
                        columnSpacing: 14
                        rowSpacing: 3
                        Label { text: tx("На площадке с"); opacity: 0.7; visible: sinceValue.visible }
                        CardText { id: sinceValue; visible: !!(card.d && card.d.row.seller_since); text: visible ? root.localDate(card.d.row.seller_since).slice(0, 10) : "" }
                        Label { text: tx("Тип продавца"); opacity: 0.7; visible: typeValue.visible }
                        CardText { id: typeValue; visible: !!(card.d && card.d.row.business !== null); text: !visible ? "" : card.d.row.business ? tx("бизнес") : tx("частное лицо") }
                        Label { text: tx("Просмотров на площадке"); opacity: 0.7; visible: viewsValue.visible }
                        RowLayout {
                            id: viewsValue
                            visible: !!(card.d && card.d.row.views !== null)
                            spacing: 6
                            CardText { Layout.fillWidth: false; text: card.d && card.d.row.views !== null ? String(card.d.row.views) : "" }
                            SvgIcon { name: "info"; size: 14; color: root.th.muted }
                            HoverHandler { id: viewsHover }
                            ToolTip.visible: viewsHover.hovered
                            ToolTip.text: tx("Просмотры — это не продажи и не спрос")
                            Item { Layout.fillWidth: true }
                        }
                    }
                    RowLayout {
                        visible: card.similarBusy && !adSeller.known
                        spacing: 8
                        BusyIndicator { running: parent.visible; implicitWidth: 28; implicitHeight: 28 }
                        Label { opacity: 0.7; text: tx("Загружается, до 10–20 секунд") }
                    }
                    CardText { visible: card.detailsError !== ""; color: root.th.bad; text: card.detailsError }
                    Label { visible: !card.similarBusy && !adSeller.known && card.detailsError === ""; opacity: 0.6; text: tx("Нет данных") }
                    IconButton { visible: !card.similarBusy && (!adSeller.known || card.detailsError !== ""); glyph: "refresh"; text: tx("Повторить"); onClicked: card.askSimilar() }
                    Label { Layout.fillWidth: true; wrapMode: Text.Wrap; opacity: 0.6; text: tx("Отзывов площадка не показывает") }
                }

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
                // a flat: price of an m² against comparable ads (computed by the program, no AI)
                ColumnLayout {
                    id: flatPart
                    readonly property var f: card.d && card.d.flat ? card.d.flat : null
                    readonly property var e: f ? f.estimate : null
                    readonly property string cur: card.d ? card.d.row.currency || "" : ""
                    function money(v) { return root.priceText(Math.round(v), cur) }
                    visible: f !== null
                    Layout.fillWidth: true
                    spacing: 4
                    CardHead { text: tx("Оценка: цена за м²") }
                    CardText {
                        visible: text !== ""
                        font.bold: true
                        text: !flatPart.f || flatPart.f.price_m2 === null ? "" : flatPart.money(flatPart.f.price_m2) + "/" + tx("м²") + (flatPart.f.period === "month" ? " · " + tx("Аренда: цена за месяц") : flatPart.f.period === "day" ? " · " + tx("Аренда: цена за сутки") : "")
                    }
                    CardText {
                        visible: flatPart.e !== null
                        color: !flatPart.e ? root.th.text : flatPart.e.position === "BelowTypical" ? root.th.info : flatPart.e.position === "AboveTypical" ? root.th.warn : root.th.text
                        text: !flatPart.e ? "" : (flatPart.e.approximate ? "≈ " : "") + (flatPart.e.deviation_pct > 0 ? "+" : "") + Math.round(flatPart.e.deviation_pct) + " % " + tx("к медиане") + " · "
                            + (flatPart.e.position === "BelowTypical" ? tx("ниже типичного диапазона") : flatPart.e.position === "AboveTypical" ? tx("выше типичного диапазона") : tx("в типичном диапазоне"))
                    }
                    CardText {
                        visible: flatPart.e !== null
                        text: !flatPart.e ? "" : tx("Медиана") + ": " + flatPart.money(flatPart.e.median) + "/" + tx("м²") + "  ·  " + tx("Типичный диапазон") + ": " + flatPart.money(flatPart.e.q1) + " – " + flatPart.money(flatPart.e.q3) + "/" + tx("м²")
                            + "  ·  " + card.fill("аналогов: {0}", flatPart.e.n)
                    }
                    CardText {
                        visible: flatPart.e !== null
                        text: !flatPart.e ? "" : card.fill("Дешевле за м²: {0} из {1} аналогов", flatPart.e.cheaper, flatPart.e.n)
                    }
                    CardText { opacity: 0.7; text: flatPart.f ? flatPart.f.basis : "" }
                    // learned from every ad of the city, so it arrives a moment later
                    readonly property var look: card.similar && card.similar.outlook ? card.similar.outlook : null
                    readonly property var wanted: look ? look.expected : null
                    function signed(v) { return (v > 0 ? "+" : "") + Math.round(v) + " %" }
                    CardText {
                        visible: flatPart.wanted !== null
                        font.bold: true
                        text: !flatPart.wanted ? "" : tx("Ожидаемая цена") + ": " + flatPart.money(flatPart.wanted.price) + "  ·  " + tx("эта цена") + ": " + flatPart.signed(flatPart.wanted.deviation_pct)
                    }
                    CardText {
                        visible: flatPart.wanted !== null
                        text: !flatPart.wanted ? "" : card.fill("Половина похожих объявлений стоит от {0} до {1}", flatPart.money(flatPart.wanted.from), flatPart.money(flatPart.wanted.to)) + "  ·  " + tx("обычная ошибка оценки") + ": ±" + Math.round(flatPart.wanted.typical_error) + " %"
                    }
                    CardText {
                        visible: text !== ""
                        text: flatPart.wanted && flatPart.wanted.corrections.length ? tx("Поправки по объявлениям города") + ": " + flatPart.wanted.corrections.map(c => c[1] + " " + flatPart.signed(c[2])).join(", ") : ""
                    }
                    CardText {
                        visible: text !== ""
                        text: {
                            const l = flatPart.look, v = []
                            if (l && l.days !== null) v.push(card.fill("Опубликовано дней назад: {0}", Math.round(l.days)) + (l.city_age ? " (" + card.fill("медиана по городу: {0}", Math.round(l.city_age.median)) + ")" : ""))
                            if (l && l.was !== null) v.push(tx("раньше стоила") + " " + flatPart.money(l.was))
                            return v.join("  ·  ")
                        }
                    }
                    CardText { visible: text !== ""; text: flatPart.f && flatPart.f.notes.length ? tx("В сравнении с медианой не учтено") + ": " + flatPart.f.notes.join(", ") : "" }
                    CardText { visible: !!flatPart.f && flatPart.f.probable_copy; color: root.th.warn; text: "⧉ " + tx("Похоже на копию более дешёвого объявления: в аналоги не входит") }
                    CardText { visible: flatPart.e !== null; opacity: 0.6; font.pixelSize: 12; text: tx("Это цены объявлений, а не сделок; учтены только объявления, собранные программой") }
                    // the condition from the photos: only on request, only by a model on this computer
                    ColumnLayout {
                        id: photoPart
                        readonly property bool on: !!root.appState.photo_ai && root.appState.photo_ai.enabled === true
                        readonly property var r: flatPart.f ? flatPart.f.photo : null
                        visible: !!flatPart.f && flatPart.f.home && (on || r !== null)
                        Layout.fillWidth: true
                        spacing: 4
                        Label { Layout.topMargin: 4; font.bold: true; text: tx("Состояние по фото") }
                        CardText {
                            visible: photoPart.r !== null
                            text: !photoPart.r ? "" : photoPart.r.condition !== null ? card.fill("{0} из 10", photoPart.r.condition) + " · " + (photoPart.r.condition >= 9 ? tx("дизайнерская отделка") : photoPart.r.condition >= 7 ? tx("свежий ремонт") : photoPart.r.condition >= 5 ? tx("жилое, ремонт старый") : photoPart.r.condition >= 3 ? tx("нужен ремонт") : tx("жить нельзя"))
                                : photoPart.r.kind === "render" ? tx("на фото рендеры, состояние не определить") : photoPart.r.kind === "plan" ? tx("на фото планировка, состояние не определить") : tx("по этим фото состояние не определить")
                        }
                        CardText { visible: text !== ""; text: photoPart.r && photoPart.r.issues.length ? tx("Замечено") + ": " + photoPart.r.issues.join("; ") : "" }
                        CardText { visible: photoPart.r !== null; opacity: 0.6; font.pixelSize: 12; text: !photoPart.r ? "" : tx("Мнение модели, может ошибаться; на оценку цены не влияет") + " · " + card.fill("фото: {0}", photoPart.r.photos) + " · " + photoPart.r.model }
                        CardText { visible: card.ratingError !== ""; color: root.th.bad; text: card.ratingError }
                        RowLayout {
                            visible: photoPart.on
                            spacing: 8
                            IconButton { enabled: !card.rating; glyph: "sparkle"; text: photoPart.r ? tx("Оценить фото заново") : tx("Оценить по фото"); onClicked: card.askRating() }
                            BusyIndicator { visible: card.rating; running: visible; implicitWidth: 28; implicitHeight: 28 }
                        }
                    }
                    Label { visible: !!flatPart.f && flatPart.f.comps.length > 0; Layout.topMargin: 4; font.bold: true; text: tx("Ближайшие по площади аналоги") }
                    Repeater {
                        model: flatPart.f ? flatPart.f.comps : []
                        delegate: ItemDelegate {
                            id: comp
                            required property var modelData
                            Layout.fillWidth: true
                            padding: 6
                            Accessible.name: modelData.title
                            Keys.onReturnPressed: clicked()
                            onClicked: card.openFor(card.pane, modelData.key)
                            background: Rectangle { color: comp.hovered ? Qt.alpha(root.th.highlight, 0.14) : root.th.base; border.color: comp.visualFocus ? root.th.highlight : root.th.mid; radius: 3 }
                            contentItem: RowLayout {
                                spacing: 10
                                Label { Layout.fillWidth: true; Layout.minimumWidth: 0; elide: Text.ElideRight; textFormat: Text.PlainText; text: comp.modelData.title }
                                Label { Layout.preferredWidth: 150; elide: Text.ElideRight; textFormat: Text.PlainText; opacity: 0.7; text: comp.modelData.district || "" }
                                Label { Layout.preferredWidth: 60; horizontalAlignment: Text.AlignRight; text: comp.modelData.area_m2 + " " + tx("м²") }
                                Label { Layout.preferredWidth: 130; horizontalAlignment: Text.AlignRight; text: flatPart.money(comp.modelData.price) }
                                Label { Layout.preferredWidth: 130; horizontalAlignment: Text.AlignRight; font.bold: true; text: flatPart.money(comp.modelData.price / comp.modelData.area_m2) + "/" + tx("м²") }
                            }
                        }
                    }
                }
                // sellers of a Kaspi Shop product: the first one is the best price
                CardPart {
                    visible: card.source === "shop"
                    heading: tx("Продавец (лучшая цена)")
                    part: card.offers
                    empty: card.sellers.length === 0
                    onRefresh: card.load("offers", "offers", true)
                    onRetry: card.load("offers", card.offersAsked, card.offersAsked === "offers")
                    Repeater {
                        model: card.sellers
                        delegate: ColumnLayout {
                            id: sellerRow
                            required property var modelData
                            required property int index
                            readonly property real over: modelData.price - card.bestPrice
                            Layout.fillWidth: true
                            spacing: 1
                            CardHead { visible: sellerRow.index === 1; text: tx("Другие продавцы") }
                            RowLayout {
                                Layout.fillWidth: true
                                spacing: 10
                                CardText { font.bold: sellerRow.index === 0; text: sellerRow.modelData.merchant }
                                CardText { Layout.fillWidth: false; font.bold: true; text: root.priceText(sellerRow.modelData.price, "KZT") }
                                Label { visible: sellerRow.index > 0; Layout.preferredWidth: 100; horizontalAlignment: Text.AlignRight; opacity: 0.7; text: sellerRow.over > 0 ? "+" + sellerRow.over.toLocaleString(Qt.locale("ru_RU"), "f", 0) : "=" }
                            }
                            CardText { visible: text !== ""; opacity: 0.7; font.pixelSize: 12; text: card.sellerFigures(sellerRow.modelData) }
                        }
                    }
                    RowLayout {
                        visible: card.sellers.length > 0
                        Layout.fillWidth: true
                        spacing: 10
                        readonly property var total: card.offers && card.offers.data ? card.offers.data.total : null
                        id: sellerCount
                        Label { Layout.fillWidth: true; wrapMode: Text.Wrap; opacity: 0.7; text: sellerCount.total === null ? card.fill("Показано продавцов: {0}", card.sellers.length) : card.fill("Показано продавцов: {0} из {1}", card.sellers.length, sellerCount.total) }
                        IconButton {
                            visible: card.offers !== null && card.offers.data !== null && (sellerCount.total === null ? !card.offersExhausted && card.sellers.length % 5 === 0 : card.offers.data.pages * 5 < sellerCount.total)
                            enabled: card.offers !== null && !card.offers.busy
                            glyph: "plus"
                            text: tx("Ещё продавцы")
                            onClicked: card.load("offers", "more_offers", false)
                        }
                    }
                }

                CardPart {
                    heading: tx("Описание и характеристики")
                    part: card.source === "shop" ? card.product : null
                    empty: card.descText === "" && card.specRows.length === 0
                    onRefresh: card.load("product", "product", true)
                    onRetry: card.load("product", "product", true)
                    Label { visible: card.descText !== ""; font.bold: true; text: tx("Описание") }
                    Item {
                        visible: card.descText !== ""
                        Layout.fillWidth: true
                        implicitHeight: descLabel.lineCount > 12 && !card.descOpen ? Math.floor(descLabel.contentHeight / descLabel.lineCount * 12) : descLabel.contentHeight
                        clip: true
                        CardText { id: descLabel; width: parent.width; text: card.descText }
                    }
                    MoreButton { visible: card.descText !== "" && descLabel.lineCount > 12; expanded: card.descOpen; onClicked: card.descOpen = !card.descOpen }
                    Label { visible: card.descText === "" && (card.source === "shop" ? !!(card.product && card.product.data) && card.specRows.length > 0 : !card.similarBusy || card.source !== "ads"); opacity: 0.6; text: tx("Описание отсутствует") }
                    Label { visible: card.specRows.length > 0; Layout.topMargin: 4; font.bold: true; text: tx("Характеристики") }
                    Repeater {
                        model: card.specsOpen || card.specRows.length <= 14 ? card.specRows : card.specRows.slice(0, 12)
                        delegate: RowLayout {
                            id: specRow
                            required property var modelData
                            readonly property bool isHead: modelData.head !== undefined
                            Layout.fillWidth: true
                            spacing: 12
                            CardText {
                                Layout.fillWidth: specRow.isHead
                                Layout.preferredWidth: specRow.isHead ? -1 : Math.min(240, cardScroll.availableWidth * 0.36)
                                Layout.maximumWidth: specRow.isHead ? Number.POSITIVE_INFINITY : Math.min(240, cardScroll.availableWidth * 0.36)
                                Layout.alignment: Qt.AlignTop
                                opacity: specRow.isHead ? 1 : 0.7
                                font.italic: specRow.isHead
                                text: specRow.isHead ? specRow.modelData.head : specRow.modelData.name
                            }
                            CardText { visible: !specRow.isHead; Layout.alignment: Qt.AlignTop; text: specRow.isHead ? "" : specRow.modelData.value }
                        }
                    }
                    MoreButton { visible: card.specRows.length > 14; expanded: card.specsOpen; onClicked: card.specsOpen = !card.specsOpen }
                }

                CardPart {
                    id: reviewPart
                    visible: card.source === "shop"
                    heading: tx("Отзывы")
                    part: card.reviews
                    readonly property var answer: card.reviews ? card.reviews.data : null
                    readonly property var summary: answer ? answer.summary : null
                    empty: answer !== null && answer.items.length === 0 && (summary === null || summary.total === 0)
                    onRefresh: { card.reviewsShown = 5; card.load("reviews", "reviews", true) }
                    onRetry: card.load("reviews", "reviews", true)
                    CardText {
                        visible: text !== ""
                        text: [card.attr("Рейтинг") !== "" ? "★ " + card.attr("Рейтинг") : "", card.attr("Отзывов") !== "" ? card.fill("отзывов: {0}", card.attr("Отзывов")) : ""].filter(x => x !== "").join("  ·  ")
                    }
                    IconButton { visible: card.reviews === null; glyph: "chat"; text: tx("Загрузить отзывы"); onClicked: card.load("reviews", "reviews", false) }
                    ColumnLayout {
                        visible: reviewPart.summary !== null && reviewPart.summary.total > 0
                        Layout.fillWidth: true
                        spacing: 3
                        CardText {
                            readonly property var s: reviewPart.summary
                            text: !s ? "" : (s.average !== null ? tx("Средняя оценка") + ": " + s.average.toFixed(1) + "  ·  " : "")
                                + tx("положительных (4–5)") + ": " + s.positive + "  ·  " + tx("нейтральных (3)") + ": " + s.neutral
                                + "  ·  " + tx("отрицательных (1–2)") + ": " + s.negative + "  ·  " + tx("всего") + ": " + s.total
                        }
                        Repeater {
                            model: reviewPart.summary ? [5, 4, 3, 2, 1] : []
                            delegate: RowLayout {
                                id: starRow
                                required property int modelData
                                readonly property real count: reviewPart.summary ? reviewPart.summary.by_rating[modelData - 1] : 0
                                spacing: 8
                                Label { Layout.preferredWidth: 30; text: starRow.modelData + " ★" }
                                Rectangle {
                                    Layout.preferredWidth: 220
                                    Layout.preferredHeight: 8
                                    radius: 4
                                    color: root.th.alt
                                    border.color: root.th.mid
                                    Rectangle { height: parent.height; radius: 4; color: root.th.highlight; width: reviewPart.summary && reviewPart.summary.total > 0 ? parent.width * starRow.count / reviewPart.summary.total : 0 }
                                }
                                Label { opacity: 0.7; text: starRow.count }
                            }
                        }
                    }
                    Repeater {
                        model: reviewPart.answer ? reviewPart.answer.items.slice(0, card.reviewsShown) : []
                        delegate: Frame {
                            id: reviewRow
                            required property var modelData
                            Layout.fillWidth: true
                            ColumnLayout {
                                anchors.fill: parent
                                spacing: 3
                                CardText {
                                    font.bold: true
                                    text: [reviewRow.modelData.rating !== null ? "★ " + reviewRow.modelData.rating : "", reviewRow.modelData.date || ""].filter(x => x !== "").join("  ·  ")
                                }
                                CardText { visible: !!reviewRow.modelData.plus; text: tx("Плюсы") + ": " + (reviewRow.modelData.plus || "") }
                                CardText { visible: !!reviewRow.modelData.minus; text: tx("Минусы") + ": " + (reviewRow.modelData.minus || "") }
                                CardText { visible: !!reviewRow.modelData.text; text: reviewRow.modelData.text || "" }
                            }
                        }
                    }
                    IconButton {
                        visible: reviewPart.answer !== null && reviewPart.answer.items.length > card.reviewsShown
                        glyph: "chevron-down"
                        text: tx("Показать ещё")
                        onClicked: card.reviewsShown += 5
                    }
                }

                ColumnLayout {
                    visible: card.history.length > 0
                    Layout.fillWidth: true
                    spacing: 2
                    CardHead { text: tx("История цены") }
                    Label { opacity: 0.6; font.pixelSize: 12; text: tx("по наблюдениям приложения") }
                    Repeater {
                        model: card.history
                        delegate: CardText { required property var modelData; text: root.localDate(modelData[0]) + "   " + (modelData[1] === null ? "—" : root.priceText(modelData[1], card.d ? card.d.row.currency : "")) }
                    }
                }

                ColumnLayout {
                    visible: !!root.appState.ai && !!root.appState.ai.settings && root.appState.ai.settings.enabled === true
                    Layout.fillWidth: true
                    spacing: 6
                    CardHead { text: tx("Вопрос по объявлению") }
                    Repeater {
                        model: card.talk
                        delegate: ColumnLayout {
                            id: talkRow
                            required property var modelData
                            Layout.fillWidth: true
                            spacing: 2
                            CardText { font.bold: true; text: talkRow.modelData.question }
                            CardText { text: talkRow.modelData.answer }
                        }
                    }
                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 8
                        TextField { id: askField; Layout.fillWidth: true; maximumLength: 500; placeholderText: tx("например: стоит ли торговаться?"); onAccepted: card.ask(text) }
                        IconButton { enabled: !card.asking && askField.text.trim() !== ""; glyph: "send"; text: tx("Спросить AI"); onClicked: card.ask(askField.text) }
                        BusyIndicator { visible: card.asking; running: visible; implicitWidth: 28; implicitHeight: 28 }
                    }
                    CardText { visible: card.askError !== ""; color: root.th.bad; text: card.askError }
                    CardText { opacity: 0.6; font.pixelSize: 12; text: tx("Модель отвечает по данным объявления и может ошибаться. Вопросы и ответы не сохраняются") }
                }
                CardHead { text: tx("AI-анализ") }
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
                        Label { Layout.fillWidth: true; wrapMode: Text.Wrap; textFormat: Text.PlainText; text: card.d && card.d.row.ai ? card.d.row.ai.summary : "" }
                        Label { visible: card.d && card.d.row.ai && card.d.row.ai.pros.length > 0; font.bold: true; text: tx("Преимущества") }
                        Label { visible: card.d && card.d.row.ai && card.d.row.ai.pros.length > 0; Layout.fillWidth: true; wrapMode: Text.Wrap; textFormat: Text.PlainText; text: card.d && card.d.row.ai ? "• " + card.d.row.ai.pros.join("\n• ") : "" }
                        Label { visible: card.d && card.d.row.ai && card.d.row.ai.risks.length > 0; font.bold: true; text: tx("Риски") }
                        Label { visible: card.d && card.d.row.ai && card.d.row.ai.risks.length > 0; Layout.fillWidth: true; wrapMode: Text.Wrap; textFormat: Text.PlainText; text: card.d && card.d.row.ai ? "• " + card.d.row.ai.risks.join("\n• ") : "" }
                        Label { font.bold: true; text: card.d && card.d.row.ai ? tx("Скрытые затраты: ") + root.costRu(card.d.row.ai.cost_level) : "" }
                        Label { visible: card.d && card.d.row.ai && card.d.row.ai.hidden_costs.length > 0; Layout.fillWidth: true; wrapMode: Text.Wrap; textFormat: Text.PlainText; text: card.d && card.d.row.ai ? "• " + card.d.row.ai.hidden_costs.join("\n• ") : "" }
                        Label { opacity: 0.6; textFormat: Text.PlainText; text: card.d && card.d.row.ai ? tx("Уверенность модели: ") + Math.round(card.d.row.ai.confidence * 100) + "%  ·  " + card.d.row.ai.model : "" }
                        Label { Layout.fillWidth: true; wrapMode: Text.Wrap; opacity: 0.6; font.pixelSize: 12; text: tx("Оценка AI — рекомендация модели по тексту объявления, а не гарантия качества товара или честности продавца.") }
                        RowLayout {
                            visible: card.meta !== null
                            Label { font.bold: true; text: tx("Как получен результат") }
                            HelpButton { topic: "ai_result" }
                        }
                        GridLayout {
                            visible: card.meta !== null
                            columns: 2
                            columnSpacing: 12
                            rowSpacing: 1
                            Label { opacity: 0.7; text: tx("Провайдер") }
                            Label { text: card.meta ? ({ mcp: "MCP", openai: "OpenAI-compatible", ollama: "Ollama" })[card.meta.provider] + (card.meta.local ? " · " + tx("локально") : "") : "" }
                            Label { opacity: 0.7; visible: card.meta && card.meta.profile !== ""; text: tx("Профиль") }
                            Label { visible: card.meta && card.meta.profile !== ""; textFormat: Text.PlainText; text: card.meta ? card.meta.profile : "" }
                            Label { opacity: 0.7; text: tx("Модель") }
                            Label { textFormat: Text.PlainText; text: card.meta ? card.meta.model : "" }
                            Label { opacity: 0.7; text: tx("Время анализа") }
                            Label { text: card.meta ? card.meta.ms + " " + tx("мс") + " · " + card.d.row.ai.analyzed_at.substring(0, 19).replace("T", " ") + " UTC" : "" }
                            Label { opacity: 0.7; visible: card.meta && card.meta.temperature !== undefined; text: tx("Параметры запроса") }
                            Label { Layout.fillWidth: true; wrapMode: Text.Wrap; visible: card.meta && card.meta.temperature !== undefined
                                text: card.meta && card.meta.temperature !== undefined ? tx("температура") + " " + card.meta.temperature + (card.meta.top_p ? ", top_p " + card.meta.top_p : "") + ", " + tx("макс. токенов") + " " + card.meta.max_tokens + (card.meta.context_window ? ", " + tx("контекст") + " " + card.meta.context_window : "") + (card.meta.custom_prompt ? ", " + tx("свой промпт") : "") : "" }
                            Label { opacity: 0.7; visible: card.meta && card.meta.prompt_tokens !== null; text: tx("токены") }
                            Label { visible: card.meta && card.meta.prompt_tokens !== null; text: card.meta ? card.meta.prompt_tokens + " + " + card.meta.completion_tokens : "" }
                        }
                    }
                }

                IconButton {
                    visible: card.older.length > 0
                    glyph: card.oldShown ? "chevron-up" : "chevron-down"
                    text: tx("Прежние оценки") + " (" + card.older.length + ")"
                    onClicked: card.oldShown = !card.oldShown
                }
                Repeater {
                    model: card.oldShown ? card.older : []
                    delegate: ColumnLayout {
                        required property var modelData
                        Layout.fillWidth: true
                        spacing: 2
                        Label { font.bold: true; textFormat: Text.PlainText; text: root.localDate(modelData.analyzed_at) + "  ·  " + modelData.score + " / 100  ·  " + modelData.model }
                        Label { Layout.fillWidth: true; wrapMode: Text.Wrap; opacity: 0.8; textFormat: Text.PlainText; text: modelData.summary }
                    }
                }

                CardHead { text: tx("Похожие объявления"); visible: similarBlock.visible }
                ColumnLayout {
                    id: similarBlock
                    visible: card.market !== null || card.similarItems.length > 0 || card.similarError !== ""
                    Layout.fillWidth: true
                    spacing: 4
                    CardText { visible: card.similarError !== ""; color: root.th.bad; text: card.similarError }
                    IconButton { visible: card.similarError !== ""; glyph: "refresh"; text: tx("Повторить"); onClicked: card.askSimilar() }
                    Label {
                        visible: card.market !== null
                        Layout.fillWidth: true
                        wrapMode: Text.Wrap
                        text: card.market ? tx("Медиана рынка") + ": " + root.priceText(card.market.median, card.d ? card.d.row.currency : "")
                            + (card.market.percent !== null && card.market.percent !== undefined ? "  ·  " + tx("это объявление") + ": " + (card.market.percent > 0 ? "+" : "") + Math.round(card.market.percent) + "%" : "")
                            + "  ·  " + tx("объявлений") + ": " + card.market.count : ""
                    }
                    Repeater {
                        model: card.similarItems
                        delegate: ItemDelegate {
                            id: simRow
                            required property var modelData
                            Layout.fillWidth: true
                            Accessible.name: modelData.title
                            ToolTip.visible: hovered && (modelData.reasons || []).length > 0
                            ToolTip.delay: 400
                            // a tooltip reads rich text: no tag can start
                            ToolTip.text: (modelData.reasons || []).join("\n").replace(/</g, "‹")
                            onClicked: card.openFor(card.pane, modelData.key)
                            contentItem: RowLayout {
                                spacing: 10
                                Label { Layout.preferredWidth: 44; font.bold: true; text: simRow.modelData.score + "%" }
                                Label { Layout.preferredWidth: 100; elide: Text.ElideRight; opacity: 0.7; text: card.kindText(simRow.modelData.kind) }
                                Label { Layout.fillWidth: true; Layout.minimumWidth: 0; elide: Text.ElideRight; color: root.th.info; textFormat: Text.PlainText; text: simRow.modelData.title + (simRow.modelData.city ? " · " + simRow.modelData.city : "") }
                                Label { text: root.priceText(simRow.modelData.price, simRow.modelData.currency) }
                            }
                        }
                    }
                }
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
        property var r: null           // the report shown
        property var asked: []         // keys of the request in flight
        property bool busy: false
        property bool refreshing: false
        property string error: ""
        function setId(keys) { return (keys || []).slice().sort().join(",") }
        function display(res) { r = res; error = ""; compareScroll.ScrollBar.vertical.position = 0; open() }
        function request(keys, force) {
            busy = true; refreshing = force; asked = keys; error = ""
            root.statusOk = true; root.status = tx("AI сравнивает объявления…")
            Backend.bulk_compare(JSON.stringify(keys), force)
        }
        function answer(res) {
            busy = false
            const same = r !== null && setId(r.keys) === setId(asked)
            if (res.failed > 0 || !res.text) { if (same) error = res.summary; return }
            // a refresh only replaces the report it was asked from; it never pops up over something else
            if (!refreshing || (visible && same)) display(res)
        }
        footer: DialogButtonBox {
            IconButton { glyph: "copy"; text: tx("Копировать"); DialogButtonBox.buttonRole: DialogButtonBox.ActionRole; onClicked: root.copyToClipboard(compareDlg.r ? compareDlg.r.text : "") }
            IconButton { glyph: "refresh"; text: tx("Обновить AI-анализ"); enabled: !compareDlg.busy && !!compareDlg.r && !!compareDlg.r.keys; DialogButtonBox.buttonRole: DialogButtonBox.ActionRole; onClicked: compareDlg.request(compareDlg.r.keys, true) }
            IconButton { glyph: "clock"; text: tx("История сравнений"); DialogButtonBox.buttonRole: DialogButtonBox.ActionRole; onClicked: historyDlg.openIt() }
            IconButton { glyph: "check"; highlighted: true; text: tx("Закрыть"); DialogButtonBox.buttonRole: DialogButtonBox.AcceptRole; onClicked: compareDlg.close() }
        }
        contentItem: ColumnLayout {
            spacing: 8
            RowLayout {
                visible: compareDlg.busy
                BusyIndicator { running: compareDlg.busy; implicitWidth: 22; implicitHeight: 22 }
                Label { text: tx("AI сравнивает объявления…") }
            }
            Label { visible: compareDlg.error !== ""; Layout.fillWidth: true; wrapMode: Text.Wrap; color: root.th.bad; text: "⚠ " + compareDlg.error }
            ScrollView {
                id: compareScroll
                Layout.fillWidth: true
                Layout.fillHeight: true
                contentWidth: availableWidth
                clip: true
                ColumnLayout {
                    width: compareScroll.availableWidth
                    spacing: 8
                    Rectangle {
                        visible: !!compareDlg.r && compareDlg.r.saved === true
                        Layout.fillWidth: true
                        implicitHeight: banner.implicitHeight + 16
                        radius: 4
                        color: Qt.alpha(root.th.info, 0.14)
                        border.color: root.th.info
                        Label {
                            id: banner
                            anchors.fill: parent
                            anchors.margins: 8
                            wrapMode: Text.Wrap
                            text: visible && compareDlg.r ? tx("Сохранённый отчёт от") + " " + root.localDate(compareDlg.r.created_at) + ", " + tx("модель") + " " + compareDlg.r.model : ""
                        }
                    }
                    Label {
                        visible: !!compareDlg.r && compareDlg.r.changed === true
                        Layout.fillWidth: true
                        wrapMode: Text.Wrap
                        color: root.th.warn
                        text: "⚠ " + tx("Объявления изменились после этого отчёта: обновите AI-анализ")
                    }
                    Repeater {
                        model: compareDlg.r && compareDlg.r.items ? compareDlg.r.items : []
                        delegate: RowLayout {
                            id: cmpRow
                            required property var modelData
                            Layout.fillWidth: true
                            spacing: 10
                            Label { font.bold: true; text: cmpRow.modelData.position + "." }
                            Label {
                                Layout.fillWidth: true
                                Layout.minimumWidth: 0
                                elide: Text.ElideRight
                                color: root.th.info
                                font.underline: linkHover.hovered
                                text: cmpRow.modelData.title
                                Accessible.role: Accessible.Link
                                Accessible.name: cmpRow.modelData.title
                                HoverHandler { id: linkHover; cursorShape: Qt.PointingHandCursor }
                                TapHandler { onTapped: Qt.openUrlExternally(cmpRow.modelData.url) }
                                ToolTip.visible: linkHover.hovered
                                ToolTip.delay: 400
                                ToolTip.text: cmpRow.modelData.url
                            }
                            Label { text: root.priceText(cmpRow.modelData.price, cmpRow.modelData.currency) }
                        }
                    }
                    TextArea { Layout.fillWidth: true; readOnly: true; wrapMode: TextEdit.Wrap; text: compareDlg.r ? compareDlg.r.text : ""; selectByMouse: true; background: null }
                }
            }
        }
    }

    Dialog {
        id: historyDlg
        title: tx("История сравнений")
        modal: true
        parent: Overlay.overlay
        anchors.centerIn: parent
        width: Math.min(700, root.width - 60)
        height: Math.min(560, root.height - 60)
        property var items: []
        function reload() { try { items = JSON.parse(Backend.comparisons()) } catch (e) { items = [] } }
        function openIt() { reload(); open() }
        // shows a stored report; never asks the AI
        function openOne(id) {
            const j = Backend.comparison(String(id))
            if (j === "") { root.statusOk = false; root.status = tx("Отчёт больше недоступен"); reload(); return }
            close()
            compareDlg.display(JSON.parse(j))
        }
        function remove(id) { root.confirm(tx("Удалить этот отчёт о сравнении?"), tx("Удалить"), function () { Backend.comparison_delete(String(id)); Qt.callLater(historyDlg.reload) }) }
        footer: DialogButtonBox {
            IconButton { glyph: "check"; highlighted: true; text: tx("Закрыть"); DialogButtonBox.buttonRole: DialogButtonBox.AcceptRole; onClicked: historyDlg.close() }
        }
        contentItem: ListView {
            clip: true
            spacing: 8
            model: historyDlg.items
            ScrollBar.vertical: ScrollBar {}
            delegate: Frame {
                id: histRow
                required property var modelData
                width: ListView.view.width
                RowLayout {
                    anchors.fill: parent
                    spacing: 8
                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 2
                        Label {
                            Layout.fillWidth: true
                            elide: Text.ElideRight
                            font.bold: true
                            text: root.localDate(histRow.modelData.created_at) + "  ·  " + histRow.modelData.model
                                + (histRow.modelData.versions > 1 ? "  ·  " + tx("версий") + ": " + histRow.modelData.versions : "")
                                + (histRow.modelData.current ? "  ·  " + tx("текущий") : "")
                        }
                        Label { Layout.fillWidth: true; wrapMode: Text.Wrap; maximumLineCount: 3; elide: Text.ElideRight; opacity: 0.8; text: (histRow.modelData.titles || []).map((t, n) => (n + 1) + ". " + t).join("\n") }
                    }
                    IconButton { glyph: "external"; text: tx("Открыть"); onClicked: historyDlg.openOne(histRow.modelData.id) }
                    IconButton { glyph: "trash"; danger: true; text: ""; tip: tx("Удалить отчёт"); Accessible.name: tip; onClicked: historyDlg.remove(histRow.modelData.id) }
                }
            }
            Label { anchors.centerIn: parent; visible: historyDlg.items.length === 0; opacity: 0.6; text: tx("Сравнений пока нет") }
        }
    }

    // ------------------------------------------------ prices of the collected listings (no AI, no conclusions about deals)
    Dialog {
        id: marketDlg
        title: tx("Рынок")
        modal: true
        parent: Overlay.overlay
        anchors.centerIn: parent
        width: Math.min(1040, root.width - 40)
        height: Math.min(760, root.height - 40)
        property var pane: null
        property var o: null              // answer of Backend.market
        property bool busy: false
        property string error: ""
        property int pending: 0
        property int segment: 0
        property string sortKey: "count"
        property bool sortDesc: true
        property int modelsShown: 20
        property int bestShown: 20
        property int oddShown: 20
        readonly property var segments: o ? o.segments : []
        readonly property var seg: segments[segment] || null
        function inSegment(x) { return seg !== null && x.currency === seg.currency && x.state === seg.state }
        readonly property var models: {
            if (!o) return []
            const q = modelFilter.text.trim().toLowerCase()
            const list = o.models.filter(m => inSegment(m) && (q === "" || m.name.toLowerCase().indexOf(q) >= 0))
            const value = m => sortKey === "count" ? m.count : (m.count >= 5 ? m.stats.median : null)
            const sign = sortDesc ? -1 : 1
            // a median of too few listings is not shown, so it cannot take part in the order
            return list.sort((a, b) => value(a) === null ? (value(b) === null ? 0 : 1) : value(b) === null ? -1 : sign * (value(a) - value(b)))
        }
        readonly property var best: o ? o.best.filter(d => inSegment(d)) : []
        readonly property var odd: o ? o.suspicious.filter(d => inSegment(d)) : []

        /// `searchId` = the search the pane is filtered to, 0 = all of them
        function openFor(p, searchId) {
            pane = p; o = null; error = ""
            let req = { searches: searchId > 0 ? [searchId] : [] }
            if (p.checkedCount > 0) req = { keys: p.keys() }
            // favourites are not a search: send what the tab shows, and nothing at all rather than "everything"
            else if (p.favoritesOnly) { const k = p.viewKeys(); req = k.length > 0 ? { keys: k } : null }
            open()
            if (req === null) { o = { listings: 0, priced: 0, without_price: 0, duplicates: 0, segments: [], models: [], best: [], suspicious: [] }; return }
            busy = true; pending += 1
            Backend.market(JSON.stringify(req))
        }
        function answer(ok, json) {
            pending = Math.max(0, pending - 1)
            if (pending > 0) return          // an older request: the newest answer is still on its way
            busy = false
            if (!ok) { error = json; return }
            segment = 0; modelFilter.text = ""; modelsShown = 20; bestShown = 20; oddShown = 20
            o = JSON.parse(json)
            marketScroll.ScrollBar.vertical.position = 0
        }
        function sortBy(k) { if (sortKey === k) sortDesc = !sortDesc; else { sortKey = k; sortDesc = k === "count" } }
        function money(v, currency) { return root.priceText(Math.round(v), currency) }
        function stateName(s) { return s === "new" ? tx("Новые") : s === "used" ? tx("Б/у") : tx("Состояние не указано") }
        function openCard(key) { card.openFor(pane, key) }
        // keyboard focus must not leave the visible part
        function reveal(item) {
            const f = marketScroll.contentItem
            const y = item.mapToItem(f.contentItem, 0, 0).y
            if (y < f.contentY) f.contentY = y
            else if (y + item.height > f.contentY + f.height) f.contentY = y + item.height - f.height
        }

        component MarketPlainTip: ToolTip {
            id: mtip
            delay: 400
            width: Math.min(implicitWidth, 440)
            contentItem: Text { text: mtip.text; textFormat: Text.PlainText; wrapMode: Text.Wrap; color: root.th.text }
        }
        component MarketCell: Label { textFormat: Text.PlainText; elide: Text.ElideRight; verticalAlignment: Text.AlignVCenter }
        component Line: ItemDelegate {
            id: mline
            property string tipText: ""
            focusPolicy: Qt.StrongFocus
            padding: 6
            Keys.onReturnPressed: clicked()
            Keys.onEnterPressed: clicked()
            onActiveFocusChanged: if (activeFocus) marketDlg.reveal(mline)
            background: Rectangle { color: mline.hovered ? Qt.alpha(root.th.highlight, 0.14) : root.th.base; border.color: mline.visualFocus ? root.th.highlight : root.th.mid; border.width: mline.visualFocus ? 2 : 1; radius: 3 }
            MarketPlainTip { visible: (mline.hovered || mline.visualFocus) && mline.tipText !== ""; text: mline.tipText }
        }
        component Head: AbstractButton {
            id: mhead
            property string key: ""
            focusPolicy: Qt.StrongFocus
            Keys.onReturnPressed: clicked()
            onClicked: marketDlg.sortBy(key)
            Accessible.name: text
            contentItem: Label { text: mhead.text + (marketDlg.sortKey === mhead.key ? (marketDlg.sortDesc ? " ▼" : " ▲") : ""); font.bold: true; elide: Text.ElideRight; horizontalAlignment: Text.AlignRight; color: root.th.text }
            background: Rectangle { color: "transparent"; border.color: mhead.visualFocus ? root.th.highlight : "transparent"; border.width: 2; radius: 3 }
        }
        component Deals: ColumnLayout {
            id: deals
            property var list: []
            property int shown: 20
            property string heading: ""
            property bool withReason: false
            signal more()
            spacing: 4
            Label { Layout.topMargin: 8; font.bold: true; font.pixelSize: 16; text: deals.heading + (deals.list.length > 0 ? " (" + deals.list.length + ")" : "") }
            Label { visible: deals.list.length === 0; Layout.fillWidth: true; wrapMode: Text.Wrap; color: root.th.muted; text: root.tx("Таких объявлений нет. Нужно не меньше 5 сопоставимых объявлений одной модели") }
            Repeater {
                model: deals.list.slice(0, deals.shown)
                delegate: Line {
                    id: dealLine
                    required property var modelData
                    Layout.fillWidth: true
                    tipText: modelData.title
                    Accessible.name: modelData.title
                    onClicked: marketDlg.openCard(modelData.key)
                    contentItem: ColumnLayout {
                        spacing: 2
                        RowLayout {
                            spacing: 8
                            MarketCell { Layout.fillWidth: true; Layout.minimumWidth: 0; text: dealLine.modelData.title }
                            MarketCell { Layout.preferredWidth: 120; horizontalAlignment: Text.AlignRight; font.bold: true; text: marketDlg.money(dealLine.modelData.price, dealLine.modelData.currency) }
                            MarketCell { Layout.preferredWidth: 190; horizontalAlignment: Text.AlignRight; text: root.tx("медиана") + " " + marketDlg.money(dealLine.modelData.median, dealLine.modelData.currency) }
                            MarketCell { Layout.preferredWidth: 70; horizontalAlignment: Text.AlignRight; font.bold: true; color: dealLine.modelData.percent < 0 ? root.th.good : root.th.bad; text: (dealLine.modelData.percent > 0 ? "+" : "−") + Math.abs(dealLine.modelData.percent) + " %" }
                        }
                        MarketCell { visible: !deals.withReason; Layout.fillWidth: true; font.pixelSize: 12; color: root.th.muted; text: root.tx("объявлений для сравнения") + ": " + dealLine.modelData.count }
                        Label { visible: deals.withReason; Layout.fillWidth: true; wrapMode: Text.Wrap; textFormat: Text.PlainText; font.pixelSize: 12; color: root.th.warn; text: dealLine.modelData.reason + " · " + root.tx("объявлений для сравнения") + ": " + dealLine.modelData.count }
                    }
                }
            }
            IconButton { visible: deals.list.length > deals.shown; glyph: "chevron-down"; text: root.tx("Показать ещё"); onClicked: deals.more() }
        }

        footer: DialogButtonBox {
            IconButton { glyph: "check"; highlighted: true; text: tx("Закрыть"); DialogButtonBox.buttonRole: DialogButtonBox.AcceptRole; onClicked: marketDlg.close() }
        }
        contentItem: ColumnLayout {
            spacing: 8
            Label { Layout.fillWidth: true; wrapMode: Text.Wrap; font.bold: true; color: root.th.info; text: tx("По объявлениям, а не по сделкам") }
            Label {
                visible: marketDlg.o !== null
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                text: marketDlg.o ? tx("Объявлений") + ": " + marketDlg.o.listings + "  ·  " + tx("с ценой") + ": " + marketDlg.o.priced + "  ·  "
                    + tx("без цены") + ": " + marketDlg.o.without_price + "  ·  " + tx("повторов убрано") + ": " + marketDlg.o.duplicates : ""
            }
            RowLayout {
                visible: marketDlg.busy
                BusyIndicator { running: marketDlg.busy; implicitWidth: 22; implicitHeight: 22 }
                Label { text: tx("Считаем цены…") }
            }
            Label { visible: marketDlg.error !== ""; Layout.fillWidth: true; wrapMode: Text.Wrap; textFormat: Text.PlainText; color: root.th.bad; text: "⚠ " + marketDlg.error }
            Label { visible: marketDlg.o !== null && marketDlg.segments.length === 0; Layout.fillWidth: true; wrapMode: Text.Wrap; text: tx("Нет объявлений с ценой: сравнивать нечего") }
            ScrollView {
                id: marketScroll
                Layout.fillWidth: true
                Layout.fillHeight: true
                contentWidth: availableWidth
                clip: true
                ColumnLayout {
                    width: marketScroll.availableWidth - 14
                    visible: marketDlg.seg !== null
                    spacing: 6
                    RowLayout {
                        spacing: 8
                        Label { text: tx("Группа") }
                        ComboBox {
                            implicitHeight: 36
                            Layout.preferredWidth: 320
                            Accessible.name: tx("Группа")
                            model: marketDlg.segments.map(s => marketDlg.stateName(s.state) + " · " + s.currency + " · " + s.stats.count)
                            currentIndex: marketDlg.segment
                            onActivated: function (i) { marketDlg.segment = i; marketDlg.modelsShown = 20; marketDlg.bestShown = 20; marketDlg.oddShown = 20 }
                        }
                    }
                    Label {
                        visible: marketDlg.seg !== null && marketDlg.seg.stats.count < 5
                        Layout.fillWidth: true
                        wrapMode: Text.Wrap
                        color: root.th.warn
                        text: marketDlg.seg ? tx("Мало данных: объявлений в группе") + " " + marketDlg.seg.stats.count + ", " + tx("для выводов нужно не меньше 5") : ""
                    }
                    Flow {
                        visible: marketDlg.seg !== null && marketDlg.seg.stats.count >= 5
                        Layout.fillWidth: true
                        spacing: 8
                        Repeater {
                            model: {
                                const s = marketDlg.seg
                                if (!s) return []
                                const m = v => marketDlg.money(v, s.currency)
                                const list = [[tx("Средняя"), m(s.stats.mean)], [tx("Медиана"), m(s.stats.median)], [tx("Минимум"), m(s.stats.min)], [tx("Максимум"), m(s.stats.max)]]
                                if (s.common) list.push([tx("Чаще всего"), Math.round(s.common.from).toLocaleString(Qt.locale("ru_RU"), "f", 0) + " – " + m(s.common.to)])
                                return list
                            }
                            delegate: Rectangle {
                                required property var modelData
                                width: figure.implicitWidth + 24
                                height: figure.implicitHeight + 12
                                radius: 4
                                color: root.th.alt
                                Column {
                                    id: figure
                                    anchors.centerIn: parent
                                    Label { text: modelData[0]; font.pixelSize: 12; color: root.th.muted }
                                    Label { text: modelData[1]; font.bold: true; font.pixelSize: 16 }
                                }
                            }
                        }
                    }
                    // histogram
                    Item {
                        id: histogram
                        readonly property var bins: marketDlg.seg && marketDlg.seg.stats.count >= 5 ? marketDlg.seg.bins : []
                        readonly property int peak: bins.reduce((a, b) => Math.max(a, b.count), 1)
                        visible: bins.length > 0
                        Layout.fillWidth: true
                        implicitHeight: 150
                        Row {
                            anchors.fill: parent
                            spacing: 4
                            Repeater {
                                model: histogram.bins
                                delegate: Item {
                                    id: bin
                                    required property var modelData
                                    readonly property bool common: !!marketDlg.seg && !!marketDlg.seg.common && marketDlg.seg.common.from === modelData.from
                                    readonly property string range: Math.round(modelData.from).toLocaleString(Qt.locale("ru_RU"), "f", 0) + " – " + marketDlg.money(modelData.to, marketDlg.seg ? marketDlg.seg.currency : "")
                                    width: (histogram.width - 4 * (histogram.bins.length - 1)) / histogram.bins.length
                                    height: histogram.height
                                    activeFocusOnTab: true
                                    onActiveFocusChanged: if (activeFocus) marketDlg.reveal(bin)
                                    Accessible.role: Accessible.StaticText
                                    Accessible.name: range + ": " + modelData.count
                                    Rectangle {
                                        id: bar
                                        anchors.bottom: parent.bottom
                                        width: parent.width
                                        height: bin.modelData.count === 0 ? 1 : Math.max(3, (parent.height - 20) * bin.modelData.count / histogram.peak)
                                        radius: 2
                                        color: bin.common ? root.th.highlight : Qt.alpha(root.th.highlight, 0.45)
                                        border.width: bin.activeFocus ? 2 : 0
                                        border.color: root.th.text
                                    }
                                    Label { anchors.bottom: bar.top; anchors.horizontalCenter: parent.horizontalCenter; text: bin.modelData.count; font.pixelSize: 12; font.bold: bin.common }
                                    HoverHandler { id: binHover }
                                    MarketPlainTip { visible: binHover.hovered || bin.activeFocus; text: bin.range + (bin.common ? " · " + root.tx("чаще всего") : "") }
                                }
                            }
                        }
                    }
                    RowLayout {
                        visible: histogram.visible
                        Label { font.pixelSize: 12; color: root.th.muted; text: histogram.bins.length > 0 ? marketDlg.money(histogram.bins[0].from, marketDlg.seg.currency) : "" }
                        Item { Layout.fillWidth: true }
                        Label { font.pixelSize: 12; color: root.th.muted; text: histogram.bins.length > 0 ? marketDlg.money(histogram.bins[histogram.bins.length - 1].to, marketDlg.seg.currency) : "" }
                    }
                    Label {
                        visible: histogram.visible && histogram.bins.reduce((a, b) => a + b.count, 0) < marketDlg.seg.stats.count
                        Layout.fillWidth: true
                        wrapMode: Text.Wrap
                        font.pixelSize: 12
                        color: root.th.muted
                        text: tx("Слишком далёкие от остальных цены в диаграмму не входят")
                    }

                    RowLayout {
                        Layout.topMargin: 8
                        spacing: 8
                        Label { font.bold: true; font.pixelSize: 16; text: tx("Модели") + (marketDlg.models.length > 0 ? " (" + marketDlg.models.length + ")" : "") }
                        Item { Layout.fillWidth: true }
                        TextField { id: modelFilter; implicitHeight: 36; Layout.preferredWidth: 260; placeholderText: tx("Фильтр по названию"); onActiveFocusChanged: if (activeFocus) marketDlg.reveal(modelFilter) }
                    }
                    RowLayout {
                        visible: marketDlg.models.length > 0
                        Layout.leftMargin: 6
                        Layout.rightMargin: 6
                        spacing: 8
                        Label { Layout.fillWidth: true; Layout.minimumWidth: 0; text: tx("Модель"); font.bold: true }
                        Head { Layout.preferredWidth: 130; text: tx("Объявлений"); key: "count" }
                        Head { Layout.preferredWidth: 116; text: tx("Медиана"); key: "median" }
                        Label { Layout.preferredWidth: 180; text: tx("Мин. – макс."); font.bold: true; horizontalAlignment: Text.AlignRight }
                        Label { Layout.preferredWidth: 76; text: tx("Площадок"); font.bold: true; horizontalAlignment: Text.AlignRight; elide: Text.ElideRight }
                    }
                    Label {
                        visible: marketDlg.models.length === 0
                        Layout.fillWidth: true
                        wrapMode: Text.Wrap
                        color: root.th.muted
                        text: modelFilter.text.trim() !== "" ? tx("Ничего не найдено") : tx("Модели не определены: нужно хотя бы два объявления с одним и тем же названием модели")
                    }
                    Repeater {
                        model: marketDlg.models.slice(0, marketDlg.modelsShown)
                        delegate: Line {
                            id: modelLine
                            required property var modelData
                            Layout.fillWidth: true
                            tipText: modelData.name + "\n" + root.tx("Открыть самое дешёвое объявление модели")
                            Accessible.name: modelData.name
                            onClicked: marketDlg.openCard(modelData.keys[0])
                            contentItem: RowLayout {
                                spacing: 8
                                MarketCell { Layout.fillWidth: true; Layout.minimumWidth: 0; text: modelLine.modelData.name }
                                MarketCell { Layout.preferredWidth: 130; horizontalAlignment: Text.AlignRight; text: modelLine.modelData.count }
                                MarketCell { Layout.preferredWidth: 116; horizontalAlignment: Text.AlignRight; color: modelLine.modelData.count >= 5 ? root.th.text : root.th.muted; text: modelLine.modelData.count >= 5 ? marketDlg.money(modelLine.modelData.stats.median, modelLine.modelData.currency) : root.tx("мало данных") }
                                MarketCell { Layout.preferredWidth: 180; horizontalAlignment: Text.AlignRight; text: Math.round(modelLine.modelData.stats.min).toLocaleString(Qt.locale("ru_RU"), "f", 0) + " – " + marketDlg.money(modelLine.modelData.stats.max, modelLine.modelData.currency) }
                                MarketCell { Layout.preferredWidth: 76; horizontalAlignment: Text.AlignRight; text: modelLine.modelData.sources }
                            }
                        }
                    }
                    IconButton { visible: marketDlg.models.length > marketDlg.modelsShown; glyph: "chevron-down"; text: tx("Показать ещё"); onClicked: marketDlg.modelsShown += 20 }

                    Deals { Layout.fillWidth: true; heading: root.tx("Выгодные"); list: marketDlg.best; shown: marketDlg.bestShown; onMore: marketDlg.bestShown += 20 }
                    Deals { Layout.fillWidth: true; heading: root.tx("Подозрительные"); withReason: true; list: marketDlg.odd; shown: marketDlg.oddShown; onMore: marketDlg.oddShown += 20 }
                }
            }
        }
    }

    // ------------------------------------------------ flats: price per m² by city, district and rooms (asking prices of the collected ads)
    Dialog {
        id: realtyDlg
        title: tx("Недвижимость")
        modal: true
        parent: Overlay.overlay
        anchors.centerIn: parent
        width: Math.min(1040, root.width - 40)
        height: Math.min(760, root.height - 40)
        property var pane: null           // whose table opened the window: cards are opened through it
        property var o: null              // answer of Backend.realty_overview
        property bool busy: false
        property int pending: 0
        property string error: ""
        property string note: ""
        property string kind: ""          // flat, house…; "" = the one with most ads
        property string deal: ""          // "" = the one with more ads
        property string city: ""          // "" = the city with most ads
        readonly property var deals: o ? o.deals : []
        readonly property var cities: o ? o.cities : []
        readonly property bool empty: o !== null && o.cities.length === 0
        function parseRooms() { return roomsFilter.text.split(/[\s,;]+/).map(v => parseInt(v)).filter(n => n > 0 && n <= 20) }
        function load() {
            busy = true; pending += 1; error = ""
            Backend.realty_overview(JSON.stringify({ property: kind === "" ? null : kind, deal: deal === "" ? null : deal, city: city === "" ? null : city, rooms: parseRooms() }))
        }
        function openIt(p) { pane = p; o = null; note = ""; kind = ""; deal = ""; city = ""; roomsFilter.text = ""; open(); load() }
        function answer(ok, json) {
            pending = Math.max(0, pending - 1)
            if (pending > 0) return          // an older request: the newest answer is still on its way
            busy = false
            if (!ok) { error = json; return }
            o = JSON.parse(json)
            kind = o.property; deal = o.deal; city = o.city
        }
        function referenceAnswer(ok, json) {
            if (!ok) { error = json; return }
            note = tx("Опорный поиск создан: он начнёт работу в ближайшие минуты, цифры станут полнее по мере загрузки")
            load()
        }
        function money(v) { return o ? root.priceText(Math.round(v), o.currency) : "" }
        /// How much of the city the reference search has read: an unfinished or cut-off list is never called complete.
        function loadText(r) {
            const n = tx("загружено") + " " + r.total_listings + (r.found !== null ? " " + tx("из") + " " + (r.found_is_minimum ? "≥ " : "") + r.found : "")
            const s = r.state
            return n + " · " + (s === "complete" ? tx("загружено полностью") : s === "site_limited" ? tx("Площадка показывает не все результаты запроса")
                : s === "failed" ? tx("загрузка остановлена ошибкой") : s === "waiting_retry" ? tx("ожидание повтора") : s === "partial" ? tx("загружено не всё") : tx("загрузка идёт, цифры предварительные"))
        }
        function dealName(k) { return k === "rent_long" ? tx("Аренда") : k === "rent_daily" ? tx("Посуточно") : tx("Продажа") }
        function kindName(k) { return k === "house" ? tx("Дома") : k === "room" ? tx("Комнаты") : k === "commercial" ? tx("Коммерция") : k === "land" ? tx("Участки") : tx("Квартиры") }
        function percent(n, of) { return of > 0 ? Math.round(100 * n / of) + " %" : "—" }

        function signed(v, digits) { return (v > 0 ? "+" : "") + v.toFixed(digits || 0) + " %" }
        function factorName(f) { return f === "floor" ? tx("Этаж") : f === "year" ? tx("Год постройки") : f === "building" ? (kind === "house" ? tx("Стены") : tx("Тип дома")) : f === "renovation" ? tx("Ремонт") : f === "plot" ? tx("Участок") : kind === "house" ? tx("Вид дома") : tx("Класс жилья") }
        // plain sentences: [heading, text]
        readonly property var facts: {
            const v = [], x = o
            if (!x) return v
            if (x.property === "commercial" && x.ads > 0) v.push([tx("Внимание"), tx("Часть цен указана за м², часть за всё помещение, поэтому медианы здесь приблизительные, а оценок по отдельным объявлениям нет.")])
            const f = (s, ...a) => a.reduce((t, y, i) => t.replace("{" + i + "}", () => y), tx(s))
            if (x.accuracy) {
                const a = x.accuracy
                v.push([tx("Точность оценки"), f("Каждое объявление оценено по остальным: половина оценок ошибается меньше чем на {0} %, в пределах 20 % попадает {1} %. Проверено: {2} из {3}.", Math.round(a.corrections_help ? a.corrected_error : a.typical_error), Math.round(a.within_20), a.estimated, a.ads)
                    + " " + (a.corrected_error === null ? tx("Для проверки поправок объявлений мало.") : a.corrections_help ? f("Поправки на этаж, год, дом и ремонт снижают ошибку с {0} % до {1} % и применяются.", a.typical_error.toFixed(1), a.corrected_error.toFixed(1)) : tx("Поправки на этаж, год, дом и ремонт ошибку не снижают и не применяются."))])
            }
            if (x.trend) v.push([tx("Тренд за 28 дней"), x.trend.clear ? f("{0} к предыдущим 28 дням (скорее всего от {1} до {2}); объявлений: {3} и {4}.", signed(x.trend.pct, 1), signed(x.trend.low, 1), signed(x.trend.high, 1), x.trend.recent, x.trend.earlier)
                : f("Заметного изменения нет: разница в пределах случайной; объявлений: {0} и {1}.", x.trend.recent, x.trend.earlier)])
            if (x.age) v.push([tx("Срок размещения"), f("Половина объявлений опубликована не раньше {0} дн. назад, четверть раньше {1} дн.; старше 60 дней: {2} %. Снятых объявлений программа не видит, поэтому это не срок продажи.", Math.round(x.age.median), Math.round(x.age.q3), Math.round(x.age.over_60))])
            if (x.cuts) v.push([tx("Снижения цены"), f("Цену снизили {0} из {1}, повысили {2}.", x.cuts.lowered, x.cuts.n, x.cuts.raised) + (x.cuts.median_pct !== null ? " " + f("Обычное снижение: {0}.", signed(x.cuts.median_pct, 1)) : "") + " " + tx("Учтено то, что показала площадка или заметила программа.")])
            return v
        }

        component PickList: ColumnLayout {
            id: pl
            property var list: []
            property string heading: ""
            property string hint: ""
            visible: list.length > 0
            spacing: 2
            Label { Layout.topMargin: 8; font.bold: true; font.pixelSize: 16; text: pl.heading }
            Label { Layout.fillWidth: true; wrapMode: Text.Wrap; font.pixelSize: 12; color: root.th.muted; text: pl.hint }
            Repeater {
                model: pl.list
                delegate: ItemDelegate {
                    id: pick
                    required property var modelData
                    Layout.fillWidth: true
                    padding: 6
                    Accessible.name: modelData.title
                    Keys.onReturnPressed: clicked()
                    onClicked: card.openFor(realtyDlg.pane, modelData.key)
                    background: Rectangle { color: pick.hovered ? Qt.alpha(root.th.highlight, 0.14) : root.th.base; border.color: pick.visualFocus ? root.th.highlight : root.th.mid; radius: 3 }
                    contentItem: RowLayout {
                        spacing: 8
                        RealtyCell { Layout.fillWidth: true; Layout.minimumWidth: 0; text: pick.modelData.title }
                        RealtyCell { Layout.preferredWidth: 160; color: root.th.muted; text: pick.modelData.district || "" }
                        RealtyCell { Layout.preferredWidth: 70; horizontalAlignment: Text.AlignRight; text: Math.round(pick.modelData.area_m2) + " " + root.tx("м²") }
                        RealtyCell { Layout.preferredWidth: 130; horizontalAlignment: Text.AlignRight; text: realtyDlg.money(pick.modelData.price) }
                        RealtyCell { Layout.preferredWidth: 70; horizontalAlignment: Text.AlignRight; font.bold: true; text: realtyDlg.signed(pick.modelData.pct) }
                        RealtyCell { Layout.preferredWidth: 50; horizontalAlignment: Text.AlignRight; color: root.th.muted; text: "n=" + pick.modelData.n }
                    }
                }
            }
        }

        component RealtyCell: Label { textFormat: Text.PlainText; elide: Text.ElideRight; verticalAlignment: Text.AlignVCenter }
        component GroupTable: ColumnLayout {
            id: gt
            property var list: []
            property string heading: ""
            property string hint: ""
            spacing: 2
            visible: list.length > 0
            Label { Layout.topMargin: 8; font.bold: true; font.pixelSize: 16; text: gt.heading }
            Label { visible: gt.hint !== ""; Layout.fillWidth: true; wrapMode: Text.Wrap; font.pixelSize: 12; color: root.th.muted; text: gt.hint }
            RowLayout {
                Layout.leftMargin: 6; Layout.rightMargin: 6; spacing: 8
                Label { Layout.fillWidth: true; font.bold: true; text: "" }
                Label { Layout.preferredWidth: 90; font.bold: true; horizontalAlignment: Text.AlignRight; text: root.tx("Объявлений") }
                Label { Layout.preferredWidth: 150; font.bold: true; horizontalAlignment: Text.AlignRight; text: root.tx("Медиана за м²") }
                Label { Layout.preferredWidth: 260; font.bold: true; horizontalAlignment: Text.AlignRight; text: root.tx("Типичный диапазон") }
            }
            Repeater {
                model: gt.list
                delegate: Rectangle {
                    id: grow
                    required property var modelData
                    Layout.fillWidth: true
                    implicitHeight: 32
                    color: root.th.base; border.color: root.th.mid; radius: 3
                    RowLayout {
                        anchors.fill: parent; anchors.leftMargin: 6; anchors.rightMargin: 6; spacing: 8
                        RealtyCell { Layout.fillWidth: true; Layout.minimumWidth: 0; text: grow.modelData.label }
                        RealtyCell { Layout.preferredWidth: 90; horizontalAlignment: Text.AlignRight; text: grow.modelData.n }
                        RealtyCell { Layout.preferredWidth: 150; horizontalAlignment: Text.AlignRight; font.bold: true; color: grow.modelData.stats ? root.th.text : root.th.muted; text: grow.modelData.stats ? realtyDlg.money(grow.modelData.stats.median) : root.tx("мало данных") }
                        RealtyCell { Layout.preferredWidth: 260; horizontalAlignment: Text.AlignRight; text: grow.modelData.stats ? Math.round(grow.modelData.stats.q1).toLocaleString(Qt.locale("ru_RU"), "f", 0) + " – " + realtyDlg.money(grow.modelData.stats.q3) : "—" }
                    }
                }
            }
        }

        footer: DialogButtonBox {
            IconButton { glyph: "check"; highlighted: true; text: tx("Закрыть"); DialogButtonBox.buttonRole: DialogButtonBox.AcceptRole; onClicked: realtyDlg.close() }
        }
        contentItem: ColumnLayout {
            spacing: 8
            Label { Layout.fillWidth: true; wrapMode: Text.Wrap; font.bold: true; color: root.th.info; text: tx("По объявлениям, а не по сделкам") }
            Flow {
                Layout.fillWidth: true
                spacing: 8
                ComboBox {
                    implicitHeight: 36; implicitWidth: 190
                    Accessible.name: tx("Вид недвижимости")
                    model: realtyDlg.o ? realtyDlg.o.properties.map(p => realtyDlg.kindName(p.key) + " · " + p.n) : []
                    currentIndex: realtyDlg.o ? Math.max(0, realtyDlg.o.properties.findIndex(p => p.key === realtyDlg.kind)) : 0
                    onActivated: function (i) { realtyDlg.kind = realtyDlg.o.properties[i].key; realtyDlg.deal = ""; realtyDlg.city = ""; realtyDlg.note = ""; realtyDlg.load() }
                }
                ComboBox {
                    implicitHeight: 36; implicitWidth: 190
                    Accessible.name: tx("Тип сделки")
                    model: realtyDlg.deals.map(d => realtyDlg.dealName(d.key) + " · " + d.n)
                    currentIndex: Math.max(0, realtyDlg.deals.findIndex(d => d.key === realtyDlg.deal))
                    onActivated: function (i) { realtyDlg.deal = realtyDlg.deals[i].key; realtyDlg.city = ""; realtyDlg.load() }
                }
                ComboBox {
                    visible: !realtyDlg.empty
                    implicitHeight: 36; implicitWidth: 260
                    Accessible.name: tx("Город")
                    model: realtyDlg.cities.map(c => c.key + " · " + c.n)
                    currentIndex: Math.max(0, realtyDlg.cities.findIndex(c => c.key === realtyDlg.city))
                    onActivated: function (i) { realtyDlg.city = realtyDlg.cities[i].key; realtyDlg.load() }
                }
                TextField { id: roomsFilter; visible: realtyDlg.kind === "flat" && !realtyDlg.empty; implicitHeight: 36; implicitWidth: 150; placeholderText: tx("комнаты, напр. 2,3"); onTextChanged: roomsDebounce.restart() }
                Timer { id: roomsDebounce; interval: 400; onTriggered: realtyDlg.load() }
            }
            RowLayout {
                visible: realtyDlg.busy
                BusyIndicator { running: realtyDlg.busy; implicitWidth: 22; implicitHeight: 22 }
                Label { text: tx("Считаем цены…") }
            }
            Label { visible: realtyDlg.error !== ""; Layout.fillWidth: true; wrapMode: Text.Wrap; textFormat: Text.PlainText; color: root.th.bad; text: "⚠ " + realtyDlg.error }
            Label { visible: realtyDlg.note !== ""; Layout.fillWidth: true; wrapMode: Text.Wrap; color: root.th.good; text: realtyDlg.note }
            ColumnLayout {
                visible: realtyDlg.empty
                Layout.fillWidth: true
                spacing: 8
                Label { Layout.fillWidth: true; wrapMode: Text.Wrap; text: tx("Таких объявлений пока нет. Укажите город: программа прочитает всю его категорию на OLX.kz, без уведомлений") }
                RowLayout {
                    spacing: 8
                    TextField { id: newCity; implicitHeight: 36; implicitWidth: 260; placeholderText: tx("Город"); onAccepted: if (text.trim() !== "") Backend.realty_reference(realtyDlg.kind, realtyDlg.deal, text) }
                    IconButton { enabled: newCity.text.trim() !== ""; glyph: "plus"; text: tx("Создать опорный поиск"); onClicked: Backend.realty_reference(realtyDlg.kind, realtyDlg.deal, newCity.text) }
                }
            }
            ScrollView {
                id: realtyScroll
                Layout.fillWidth: true
                Layout.fillHeight: true
                contentWidth: availableWidth
                clip: true
                ColumnLayout {
                    width: realtyScroll.availableWidth - 14
                    visible: realtyDlg.o !== null && !realtyDlg.empty
                    spacing: 6
                    Label {
                        Layout.fillWidth: true; wrapMode: Text.Wrap
                        text: realtyDlg.o ? tx("Объявлений") + ": " + realtyDlg.o.ads + "  ·  " + tx("с ценой за м²") + ": " + realtyDlg.o.priced + "  ·  "
                            + tx("копий убрано") + ": " + realtyDlg.o.copies + "  ·  " + tx("слишком далёких цен") + ": " + realtyDlg.o.outliers
                            + (realtyDlg.o.special > 0 ? "  ·  " + tx("подселение, посуточно, подвалы") + ": " + realtyDlg.o.special : "")
                            + (realtyDlg.o.other_currency > 0 ? "  ·  " + tx("в другой валюте") + ": " + realtyDlg.o.other_currency : "") : ""
                    }
                    // what the numbers describe
                    Frame {
                        Layout.fillWidth: true
                        background: Rectangle { color: "transparent"; border.color: realtyDlg.o && realtyDlg.o.reference && (realtyDlg.o.reference.state === "complete" || realtyDlg.o.reference.state === "site_limited") ? root.th.good : root.th.warn; radius: 4 }
                        ColumnLayout {
                            width: parent.width
                            spacing: 6
                            Label {
                                Layout.fillWidth: true; wrapMode: Text.Wrap; textFormat: Text.PlainText
                                text: realtyDlg.o && realtyDlg.o.reference
                                    ? "#" + realtyDlg.o.reference.search_id + " " + realtyDlg.o.reference.name + " · " + realtyDlg.loadText(realtyDlg.o.reference)
                                    : tx("Опорного поиска нет: цифры описывают только ваши поиски и их фильтры, а не весь город")
                            }
                            IconButton {
                                visible: realtyDlg.o !== null && !realtyDlg.o.reference
                                glyph: "plus"; text: tx("Создать опорный поиск")
                                onClicked: Backend.realty_reference(realtyDlg.o.property, realtyDlg.o.deal, realtyDlg.o.city)
                            }
                        }
                    }
                    Label {
                        visible: realtyDlg.o !== null && realtyDlg.o.stats === null && realtyDlg.o.ads > 0
                        Layout.fillWidth: true; wrapMode: Text.Wrap; color: root.th.warn
                        text: tx("Мало данных: для выводов нужно не меньше 5 объявлений с ценой за м²")
                    }
                    Flow {
                        visible: realtyDlg.o !== null && realtyDlg.o.stats !== null
                        Layout.fillWidth: true
                        spacing: 8
                        Repeater {
                            model: {
                                const s = realtyDlg.o ? realtyDlg.o.stats : null
                                if (!s) return []
                                const m = v => realtyDlg.money(v)
                                return [[tx("Медиана за м²"), m(s.median)], [tx("Средняя"), m(s.mean)], [tx("Нижняя четверть"), m(s.q1)], [tx("Верхняя четверть"), m(s.q3)], [tx("Минимум"), m(s.min)], [tx("Максимум"), m(s.max)]]
                            }
                            delegate: Rectangle {
                                required property var modelData
                                width: rfigure.implicitWidth + 24
                                height: rfigure.implicitHeight + 12
                                radius: 4
                                color: root.th.alt
                                Column {
                                    id: rfigure
                                    anchors.centerIn: parent
                                    Label { text: modelData[0]; font.pixelSize: 12; color: root.th.muted }
                                    Label { text: modelData[1]; font.bold: true; font.pixelSize: 16 }
                                }
                            }
                        }
                    }
                    // distribution of the price per m²
                    Item {
                        id: rhist
                        readonly property var bins: realtyDlg.o ? realtyDlg.o.bins : []
                        readonly property int peak: bins.reduce((a, b) => Math.max(a, b.count), 1)
                        visible: bins.length > 0
                        Layout.fillWidth: true
                        implicitHeight: 150
                        Row {
                            anchors.fill: parent
                            spacing: 4
                            Repeater {
                                model: rhist.bins
                                delegate: Item {
                                    id: rbin
                                    required property var modelData
                                    readonly property string range: Math.round(modelData.from).toLocaleString(Qt.locale("ru_RU"), "f", 0) + " – " + realtyDlg.money(modelData.to)
                                    width: (rhist.width - 4 * (rhist.bins.length - 1)) / rhist.bins.length
                                    height: rhist.height
                                    Accessible.role: Accessible.StaticText
                                    Accessible.name: range + ": " + modelData.count
                                    Rectangle {
                                        id: rbar
                                        anchors.bottom: parent.bottom
                                        width: parent.width
                                        height: rbin.modelData.count === 0 ? 1 : Math.max(3, (parent.height - 20) * rbin.modelData.count / rhist.peak)
                                        radius: 2
                                        color: Qt.alpha(root.th.highlight, 0.6)
                                    }
                                    Label { anchors.bottom: rbar.top; anchors.horizontalCenter: parent.horizontalCenter; text: rbin.modelData.count; font.pixelSize: 12 }
                                    HoverHandler { id: rbinHover }
                                    ToolTip { visible: rbinHover.hovered; delay: 300; text: rbin.range }
                                }
                            }
                        }
                    }
                    RowLayout {
                        visible: rhist.visible
                        Label { font.pixelSize: 12; color: root.th.muted; text: rhist.bins.length > 0 ? realtyDlg.money(rhist.bins[0].from) : "" }
                        Item { Layout.fillWidth: true }
                        Label { font.pixelSize: 12; color: root.th.muted; text: rhist.bins.length > 0 ? realtyDlg.money(rhist.bins[rhist.bins.length - 1].to) : "" }
                    }

                    Repeater {
                        model: realtyDlg.facts
                        delegate: ColumnLayout {
                            id: factRow
                            required property var modelData
                            Layout.fillWidth: true
                            spacing: 1
                            Label { Layout.topMargin: 4; font.bold: true; text: factRow.modelData[0] }
                            Label { Layout.fillWidth: true; wrapMode: Text.Wrap; text: factRow.modelData[1] }
                        }
                    }

                    // yearly rent against the price
                    ColumnLayout {
                        visible: realtyDlg.o !== null && realtyDlg.o.yields.length > 0
                        Layout.fillWidth: true
                        spacing: 2
                        Label { Layout.topMargin: 8; font.bold: true; font.pixelSize: 16; text: tx("Доходность аренды") }
                        Label { Layout.fillWidth: true; wrapMode: Text.Wrap; font.pixelSize: 12; color: root.th.muted; text: tx("Годовая аренда к цене продажи по медианам за м², до налогов, ремонта и простоя. Точнее строки по числу комнат: состав квартир в продаже и в аренде разный") }
                        Repeater {
                            model: realtyDlg.o ? realtyDlg.o.yields : []
                            delegate: RowLayout {
                                id: yrow
                                required property var modelData
                                Layout.fillWidth: true
                                spacing: 8
                                RealtyCell { Layout.preferredWidth: 130; text: yrow.modelData.rooms === "" ? tx("Весь город") : tx("Комнаты") + ": " + yrow.modelData.rooms }
                                RealtyCell { Layout.preferredWidth: 130; font.bold: true; text: yrow.modelData.pct.toFixed(1) + " % " + tx("в год") }
                                RealtyCell { Layout.preferredWidth: 170; text: tx("окупаемость, лет") + ": " + Math.round(yrow.modelData.years) }
                                RealtyCell { Layout.fillWidth: true; color: root.th.muted; text: tx("продажа") + " " + realtyDlg.money(yrow.modelData.sale_m2) + " (" + yrow.modelData.sale_n + ")  ·  " + tx("аренда") + " " + realtyDlg.money(yrow.modelData.rent_m2) + " (" + yrow.modelData.rent_n + ")" }
                            }
                        }
                    }

                    // what moves the price, measured on these ads
                    ColumnLayout {
                        visible: realtyDlg.o !== null && realtyDlg.o.effects.length > 0
                        Layout.fillWidth: true
                        spacing: 2
                        Label { Layout.topMargin: 8; font.bold: true; font.pixelSize: 16; text: tx("Что влияет на цену за м²") }
                        Label { Layout.fillWidth: true; wrapMode: Text.Wrap; font.pixelSize: 12; color: root.th.muted; text: tx("Относительно аналогов, при прочих равных; посчитано по этим объявлениям. Серым: влияние не отличить от случайного") }
                        Repeater {
                            model: realtyDlg.o ? realtyDlg.o.effects : []
                            delegate: RowLayout {
                                id: erow
                                required property var modelData
                                readonly property color ink: modelData.clear ? root.th.text : root.th.muted
                                Layout.fillWidth: true
                                spacing: 8
                                RealtyCell { Layout.preferredWidth: 130; color: root.th.muted; text: realtyDlg.factorName(erow.modelData.factor) }
                                RealtyCell { Layout.preferredWidth: 210; color: erow.ink; text: erow.modelData.level }
                                RealtyCell { Layout.preferredWidth: 70; horizontalAlignment: Text.AlignRight; font.bold: erow.modelData.clear; color: erow.ink; text: realtyDlg.signed(erow.modelData.pct) }
                                RealtyCell { Layout.preferredWidth: 190; color: root.th.muted; text: tx("от") + " " + realtyDlg.signed(erow.modelData.low) + " " + tx("до") + " " + realtyDlg.signed(erow.modelData.high) }
                                RealtyCell { Layout.fillWidth: true; color: root.th.muted; text: "n=" + erow.modelData.n }
                            }
                        }
                    }

                    PickList { Layout.fillWidth: true; heading: root.tx("Дешевле аналогов"); hint: root.tx("Цена за м² ниже типичного диапазона. Почему, решать вам: состояние и документы программа не знает"); list: realtyDlg.o ? realtyDlg.o.below : [] }
                    PickList { Layout.fillWidth: true; heading: root.tx("Подозрительно дёшево"); hint: root.tx("Ниже медианы аналогов на 40 % и больше: чаще всего это ошибка в цене или площади, рассрочка, доля или приманка"); list: realtyDlg.o ? realtyDlg.o.suspicious : [] }

                    GroupTable { Layout.fillWidth: true; heading: root.tx("По числу комнат"); list: realtyDlg.o ? realtyDlg.o.by_rooms : [] }
                    GroupTable { Layout.fillWidth: true; heading: root.tx("По площади"); list: realtyDlg.o ? realtyDlg.o.by_area : [] }
                    GroupTable { Layout.fillWidth: true; heading: root.tx("По году постройки"); list: realtyDlg.o ? realtyDlg.o.by_year : [] }
                    GroupTable { Layout.fillWidth: true; heading: realtyDlg.kind === "house" ? root.tx("По материалу стен") : root.tx("По типу дома"); list: realtyDlg.o ? realtyDlg.o.by_building : [] }
                    GroupTable { Layout.fillWidth: true; heading: root.tx("По ремонту"); list: realtyDlg.o ? realtyDlg.o.by_renovation : [] }
                    GroupTable { Layout.fillWidth: true; heading: realtyDlg.kind === "flat" ? root.tx("По рынку") : root.tx("По назначению"); list: realtyDlg.o ? realtyDlg.o.by_market : [] }
                    GroupTable { Layout.fillWidth: true; heading: realtyDlg.kind === "house" ? root.tx("По виду дома") : root.tx("По классу жилья"); list: realtyDlg.o ? realtyDlg.o.by_class : [] }
                    GroupTable {
                        Layout.fillWidth: true
                        heading: root.tx("По районам")
                        hint: realtyDlg.o && realtyDlg.o.no_district > 0 ? root.tx("Районы с пятью и более объявлениями. Без района") + ": " + realtyDlg.o.no_district : root.tx("Районы с пятью и более объявлениями")
                        list: realtyDlg.o ? realtyDlg.o.by_district : []
                    }

                    // weekly median of the ads published that week
                    ColumnLayout {
                        visible: realtyDlg.o !== null && realtyDlg.o.weekly.length > 0
                        Layout.fillWidth: true
                        spacing: 2
                        Label { Layout.topMargin: 8; font.bold: true; font.pixelSize: 16; text: tx("Медиана цены за м² по неделям публикации") }
                        Label { Layout.fillWidth: true; wrapMode: Text.Wrap; font.pixelSize: 12; color: root.th.muted; text: tx("Только объявления, которые видела программа; неделя с менее чем пятью объявлениями не показана") }
                        Repeater {
                            model: realtyDlg.o ? realtyDlg.o.weekly : []
                            delegate: RowLayout {
                                id: wrow
                                required property var modelData
                                readonly property real peak: realtyDlg.o.weekly.reduce((a, w) => Math.max(a, w.median), 1)
                                Layout.fillWidth: true
                                spacing: 8
                                RealtyCell { Layout.preferredWidth: 100; text: wrow.modelData.from }
                                Item { Layout.preferredWidth: 380; Layout.preferredHeight: 14; Rectangle { width: Math.max(2, parent.width * wrow.modelData.median / wrow.peak); height: parent.height; radius: 2; color: Qt.alpha(root.th.highlight, 0.6) } }
                                RealtyCell { Layout.preferredWidth: 150; font.bold: true; text: realtyDlg.money(wrow.modelData.median) }
                                RealtyCell { Layout.fillWidth: true; color: root.th.muted; text: tx("объявлений") + ": " + wrow.modelData.n }
                            }
                        }
                    }

                    // how complete the data are: a fall tells that the site changed its pages
                    ColumnLayout {
                        Layout.fillWidth: true
                        spacing: 2
                        Label { Layout.topMargin: 8; font.bold: true; font.pixelSize: 16; text: tx("Полнота данных") }
                        Label {
                            Layout.fillWidth: true; wrapMode: Text.Wrap
                            text: realtyDlg.o ? tx("Площадь указана") + ": " + realtyDlg.percent(realtyDlg.o.quality.area, realtyDlg.o.quality.ads)
                                + "  ·  " + tx("комнаты") + ": " + realtyDlg.percent(realtyDlg.o.quality.rooms, realtyDlg.o.quality.ads)
                                + "  ·  " + tx("район") + ": " + realtyDlg.percent(realtyDlg.o.quality.district, realtyDlg.o.quality.ads)
                                + "  ·  " + tx("этаж") + ": " + realtyDlg.percent(realtyDlg.o.quality.floor, realtyDlg.o.quality.ads) : ""
                        }
                    }
                }
            }
        }
    }

    // ------------------------------------------------ AI analysis of up to 20 listings at once
    Dialog {
        id: batchDlg
        title: tx("Анализ до 20 объявлений")
        modal: true
        parent: Overlay.overlay
        anchors.centerIn: parent
        width: Math.min(1240, root.width - 40)
        height: Math.min(760, root.height - 40)
        readonly property int limit: 20
        property var pane: null
        property var selected: []         // keys ticked when the dialog was opened
        property var launched: []         // keys of the batch started from here
        property string shownId: ""
        property var batch: null          // answer of Backend.batch_status for shownId
        property var history: []
        property bool starting: false
        property string error: ""
        property string sortKey: ""
        property bool sortDesc: false
        readonly property bool sameSelection: selected.slice().sort().join(",") === launched.slice().sort().join(",")
        readonly property var rows: {
            if (!batch) return []
            const list = batch.rows.slice()
            if (sortKey === "") return list
            const value = r => sortKey === "title" ? r.title.toLowerCase() : sortKey === "market" ? (r.market ? r.market.median : null)
                : sortKey === "verdict" ? r.score : sortKey === "risk" ? (r.risk ? r.risk.toLowerCase() : null) : r[sortKey]
            const sign = sortDesc ? -1 : 1
            return list.sort((a, b) => {
                const x = value(a), y = value(b)
                if (x === null || x === undefined) return y === null || y === undefined ? 0 : 1
                if (y === null || y === undefined) return -1
                return sign * (x < y ? -1 : x > y ? 1 : 0)
            })
        }
        readonly property var columns: [
            { key: "title", label: tx("Объявление"), width: 0 }, { key: "price", label: tx("Цена"), width: 100 },
            { key: "market", label: tx("Цена на рынке"), width: 112, tip: tx("Посчитано программой по собранным объявлениям, а не AI") },
            { key: "deviation_percent", label: tx("Отклонение"), width: 96 }, { key: "score", label: tx("Оценка"), width: 64 },
            { key: "verdict", label: tx("Вердикт"), width: 170 }, { key: "risk", label: tx("Главный риск"), width: 180 }, { key: "status", label: tx("Статус"), width: 170 }]
        readonly property real fixedWidth: columns.reduce((a, c) => a + c.width, 0) + 8 * (columns.length - 1) + 12

        function reloadHistory() { try { history = JSON.parse(Backend.batches()) } catch (e) { history = [] } }
        function openFor(p, keys) {
            pane = p; selected = keys; error = ""; forceBox.checked = false
            if (batch && batch.finished && !sameSelection) { shownId = ""; batch = null }
            reloadHistory()
            open()
            batchScroll.ScrollBar.vertical.position = 0
            ask()
        }
        function ask() { if (shownId !== "") Backend.batch_status(shownId) }
        function start() {
            starting = true; error = ""; launched = selected
            Backend.batch_start(JSON.stringify(selected), forceBox.checked)
        }
        function started(ok, json) {
            starting = false
            if (!ok) { error = json; launched = []; return }
            shownId = String(JSON.parse(json).id); batch = null
            reloadHistory()
            ask()
        }
        function answer(ok, json) {
            if (!ok) { if (shownId !== "") error = json; return }
            const r = JSON.parse(json)
            if (String(r.id) === shownId) batch = r
        }
        function show(id) { error = ""; shownId = String(id); batch = null; batchScroll.ScrollBar.vertical.position = 0; ask() }
        function act(what) {
            error = ""
            Backend.batch_action(shownId, what)
            if (batch) batch = Object.assign({}, batch, { finished: false })
            ask()
        }
        function remove(id) {
            root.confirm(tx("Удалить этот анализ из истории?"), tx("Удалить"), function () {
                Backend.batch_action(String(id), "delete")
                if (batchDlg.shownId === String(id)) { batchDlg.shownId = ""; batchDlg.batch = null; batchDlg.launched = [] }
                batchDlg.reloadHistory()
            })
        }
        function sortBy(k) { if (sortKey === k) sortDesc = !sortDesc; else { sortKey = k; sortDesc = k === "score" || k === "verdict" } }
        function statusName(s) {
            return s === "done" ? tx("готово") : s === "cached" ? tx("из прошлого анализа") : s === "running" ? tx("выполняется")
                 : s === "queued" ? tx("в очереди") : s === "failed" ? tx("ошибка") : s === "cancelled" ? tx("отменено") : tx("удалено")
        }
        function statusGlyph(s) { return s === "done" ? "check" : s === "cached" ? "save" : s === "running" ? "refresh" : s === "queued" ? "clock" : s === "failed" ? "alert" : "x" }
        function statusColor(s) { return s === "done" || s === "cached" ? th.good : s === "running" ? th.info : s === "failed" ? th.bad : th.muted }
        function reveal(item) {
            const f = batchScroll.contentItem
            const y = item.mapToItem(f.contentItem, 0, 0).y
            if (y < f.contentY) f.contentY = y
            else if (y + item.height > f.contentY + f.height) f.contentY = y + item.height - f.height
            const x = item.mapToItem(tableFlick.contentItem, 0, 0).x
            if (item.width < tableFlick.width) {
                if (x < tableFlick.contentX) tableFlick.contentX = Math.max(0, x)
                else if (x + item.width > tableFlick.contentX + tableFlick.width) tableFlick.contentX = x + item.width - tableFlick.width
            }
        }

        // progress is asked for at most once per 1.5 s, and only while somebody is looking at an unfinished batch
        Timer { id: batchPoll; interval: 1500; onTriggered: if (batchDlg.visible && !(batchDlg.batch && batchDlg.batch.finished)) batchDlg.ask() }
        Connections {
            target: Backend
            function onState_changed() { if (batchDlg.visible && batchDlg.shownId !== "" && !(batchDlg.batch && batchDlg.batch.finished) && !batchPoll.running) batchPoll.start() }
        }

        component BatchPlainTip: ToolTip {
            id: btip
            delay: 400
            width: Math.min(implicitWidth, 440)
            contentItem: Text { text: btip.text; textFormat: Text.PlainText; wrapMode: Text.Wrap; color: root.th.text }
        }
        component BatchCell: Item {
            id: cell
            property string text: ""
            property string tip: ""
            property color color: root.th.text
            property bool bold: false
            property int align: Text.AlignLeft
            implicitHeight: 24
            Text { anchors.fill: parent; text: cell.text; textFormat: Text.PlainText; elide: Text.ElideRight; color: cell.color; font.bold: cell.bold; horizontalAlignment: cell.align; verticalAlignment: Text.AlignVCenter }
            HoverHandler { id: cellHover }
            BatchPlainTip { visible: cellHover.hovered && cell.tip !== ""; text: cell.tip }
        }

        footer: DialogButtonBox {
            IconButton { glyph: "check"; highlighted: true; text: tx("Закрыть"); DialogButtonBox.buttonRole: DialogButtonBox.AcceptRole; onClicked: batchDlg.close() }
        }
        contentItem: ScrollView {
            id: batchScroll
            contentWidth: availableWidth
            clip: true
            ColumnLayout {
                width: batchScroll.availableWidth - 14
                spacing: 8
                Flow {
                    Layout.fillWidth: true
                    spacing: 12
                    Label { height: 36; verticalAlignment: Text.AlignVCenter; font.bold: true; text: tx("Выбрано объявлений") + ": " + batchDlg.selected.length }
                    TCheck { id: forceBox; height: 36; text: tx("анализировать заново") }
                    IconButton {
                        glyph: "play"
                        highlighted: true
                        text: tx("Начать анализ")
                        enabled: !batchDlg.starting && batchDlg.selected.length >= 1 && batchDlg.selected.length <= batchDlg.limit
                                 && !(batchDlg.sameSelection && batchDlg.shownId !== "" && !(batchDlg.batch && batchDlg.batch.finished))
                        onClicked: batchDlg.start()
                    }
                }
                Label {
                    visible: batchDlg.selected.length > batchDlg.limit
                    Layout.fillWidth: true
                    wrapMode: Text.Wrap
                    color: root.th.bad
                    text: "⚠ " + tx("За один раз можно анализировать не больше 20 объявлений, выбрано") + ": " + batchDlg.selected.length + ". " + tx("Снимите лишние отметки: анализ не запущен")
                }
                Label { visible: batchDlg.error !== ""; Layout.fillWidth: true; wrapMode: Text.Wrap; textFormat: Text.PlainText; color: root.th.bad; text: "⚠ " + batchDlg.error }

                ColumnLayout {
                    visible: batchDlg.batch !== null
                    Layout.fillWidth: true
                    spacing: 6
                    readonly property var b: batchDlg.batch || { title: "", created_at: "", total: 0, done: 0, failed: 0, cached: 0, missing: 0, cancelled: 0, running: 0, queued: 0, finished: true }
                    id: progress
                    Label { Layout.fillWidth: true; elide: Text.ElideRight; textFormat: Text.PlainText; font.bold: true; text: progress.b.title + "  ·  " + root.localDate(progress.b.created_at) + (progress.b.finished ? "  ·  " + tx("завершён") : "") }
                    ProgressBar {
                        Layout.fillWidth: true
                        from: 0
                        to: Math.max(1, progress.b.total)
                        value: progress.b.done + progress.b.failed + progress.b.cached + progress.b.missing + progress.b.cancelled
                        Accessible.name: tx("Ход анализа")
                    }
                    Label {
                        Layout.fillWidth: true
                        wrapMode: Text.Wrap
                        text: (progress.b.done + progress.b.failed + progress.b.cached + progress.b.missing + progress.b.cancelled) + " " + tx("из") + " " + progress.b.total
                            + "  ·  " + tx("готово") + ": " + progress.b.done + "  ·  " + tx("из прошлого анализа") + ": " + progress.b.cached + "  ·  " + tx("с ошибками") + ": " + progress.b.failed
                            + (progress.b.cancelled > 0 ? "  ·  " + tx("отменено") + ": " + progress.b.cancelled : "")
                            + (progress.b.missing > 0 ? "  ·  " + tx("удалено") + ": " + progress.b.missing : "")
                            + (progress.b.finished ? "" : "  ·  " + tx("выполняется") + ": " + progress.b.running + "  ·  " + tx("в очереди") + ": " + progress.b.queued)
                    }
                    Flow {
                        Layout.fillWidth: true
                        spacing: 8
                        IconButton { visible: !progress.b.finished; enabled: progress.b.queued > 0; glyph: "x"; text: tx("Отменить оставшиеся"); onClicked: batchDlg.act("cancel") }
                        IconButton { visible: progress.b.failed + progress.b.cancelled > 0; glyph: "refresh"; text: progress.b.failed > 0 ? tx("Повторить ошибки") : tx("Продолжить отменённые"); onClicked: batchDlg.act("retry") }
                    }
                }

                Flickable {
                    id: tableFlick
                    visible: batchDlg.batch !== null
                    Layout.fillWidth: true
                    implicitHeight: table.implicitHeight + (contentWidth > width ? 14 : 0)
                    contentWidth: Math.max(width, batchDlg.fixedWidth + 220)
                    contentHeight: table.implicitHeight
                    boundsBehavior: Flickable.StopAtBounds
                    flickableDirection: Flickable.HorizontalFlick
                    clip: true
                    ScrollBar.horizontal: ScrollBar { policy: tableFlick.contentWidth > tableFlick.width ? ScrollBar.AlwaysOn : ScrollBar.AlwaysOff }
                    ColumnLayout {
                        id: table
                        width: tableFlick.contentWidth
                        spacing: 2
                        readonly property real titleWidth: width - batchDlg.fixedWidth
                        function colWidth(i) { return i === 0 ? titleWidth : batchDlg.columns[i].width }
                        Row {
                            Layout.leftMargin: 6
                            spacing: 8
                            Repeater {
                                model: batchDlg.columns
                                delegate: AbstractButton {
                                    id: bhead
                                    required property var modelData
                                    required property int index
                                    width: table.colWidth(index)
                                    height: 28
                                    focusPolicy: Qt.StrongFocus
                                    Keys.onReturnPressed: clicked()
                                    onClicked: batchDlg.sortBy(modelData.key)
                                    onActiveFocusChanged: if (activeFocus) batchDlg.reveal(bhead)
                                    Accessible.name: modelData.label
                                    contentItem: Label { text: bhead.modelData.label + (batchDlg.sortKey === bhead.modelData.key ? (batchDlg.sortDesc ? " ▼" : " ▲") : ""); font.bold: true; elide: Text.ElideRight; verticalAlignment: Text.AlignVCenter; color: root.th.text }
                                    background: Rectangle { color: "transparent"; border.color: bhead.visualFocus ? root.th.highlight : "transparent"; border.width: 2; radius: 3 }
                                    BatchPlainTip { visible: bhead.hovered && !!bhead.modelData.tip; text: bhead.modelData.tip || "" }
                                }
                            }
                        }
                        Repeater {
                            // by index: a poll replaces the data without rebuilding the rows, so focus stays
                            model: batchDlg.rows.length
                            delegate: ItemDelegate {
                                id: line
                                required property int index
                                readonly property var r: batchDlg.rows[index] || { key: "", title: "", price: null, market: null, deviation_percent: null, score: null, risk: null, status: "queued", error: null }
                                readonly property bool rated: r.score !== null && r.score !== undefined
                                readonly property bool compared: r.deviation_percent !== null && r.deviation_percent !== undefined
                                Layout.fillWidth: true
                                padding: 6
                                focusPolicy: Qt.StrongFocus
                                Accessible.name: r.title + ", " + batchDlg.statusName(r.status)
                                Keys.onReturnPressed: clicked()
                                Keys.onEnterPressed: clicked()
                                onClicked: card.openFor(batchDlg.pane, r.key)
                                onActiveFocusChanged: if (activeFocus) batchDlg.reveal(line)
                                background: Rectangle { color: line.hovered ? Qt.alpha(root.th.highlight, 0.14) : line.index % 2 ? root.th.alt : root.th.base; border.color: line.visualFocus ? root.th.highlight : root.th.mid; border.width: line.visualFocus ? 2 : 1; radius: 3 }
                                contentItem: Row {
                                    spacing: 8
                                    BatchCell { width: table.colWidth(0); text: line.r.title; tip: line.r.title }
                                    BatchCell { width: table.colWidth(1); align: Text.AlignRight; text: root.priceText(line.r.price, line.r.currency) }
                                    BatchCell { width: table.colWidth(2); align: Text.AlignRight; text: line.r.market ? root.priceText(Math.round(line.r.market.median), line.r.currency) : "—"; tip: root.tx("Посчитано программой по собранным объявлениям, а не AI") }
                                    BatchCell {
                                        width: table.colWidth(3)
                                        align: Text.AlignRight
                                        bold: line.compared
                                        color: !line.compared || line.r.deviation_percent === 0 ? root.th.text : line.r.deviation_percent < 0 ? root.th.good : root.th.bad
                                        text: !line.compared ? "—" : (line.r.deviation_percent > 0 ? "+" : line.r.deviation_percent < 0 ? "−" : "") + Math.abs(line.r.deviation_percent) + " %"
                                        tip: root.tx("объявлений для сравнения") + ": " + (line.r.market ? line.r.market.count : 0)
                                    }
                                    BatchCell { width: table.colWidth(4); align: Text.AlignRight; text: line.rated ? String(line.r.score) : "—" }
                                    BatchCell {
                                        width: table.colWidth(5)
                                        bold: line.rated
                                        color: !line.rated ? root.th.text : root.toneColor(line.r.score >= 80 ? "good" : line.r.score >= 60 ? "info" : "bad")
                                        text: line.rated ? root.verdictRu(line.r.score) : "—"
                                        tip: text
                                    }
                                    BatchCell { width: table.colWidth(6); text: line.r.risk || "—"; tip: line.r.risk || "" }
                                    Row {
                                        width: table.colWidth(7)
                                        spacing: 4
                                        SvgIcon { anchors.verticalCenter: parent.verticalCenter; name: batchDlg.statusGlyph(line.r.status); size: 16; color: batchDlg.statusColor(line.r.status) }
                                        BatchCell { width: parent.width - 20; color: batchDlg.statusColor(line.r.status); text: batchDlg.statusName(line.r.status); tip: line.r.error || batchDlg.statusName(line.r.status) }
                                    }
                                }
                            }
                        }
                    }
                }

                Label { Layout.topMargin: 8; font.bold: true; font.pixelSize: 16; text: tx("История анализов") }
                Label { visible: batchDlg.history.length === 0; color: root.th.muted; text: tx("Анализов пока нет") }
                Repeater {
                    model: batchDlg.history
                    delegate: RowLayout {
                        id: past
                        required property var modelData
                        Layout.fillWidth: true
                        spacing: 8
                        Label {
                            Layout.fillWidth: true
                            Layout.minimumWidth: 0
                            elide: Text.ElideRight
                            textFormat: Text.PlainText
                            font.bold: String(past.modelData.id) === batchDlg.shownId
                            text: root.localDate(past.modelData.created_at) + "  ·  " + past.modelData.title
                        }
                        IconButton { glyph: "external"; text: tx("Открыть"); onClicked: batchDlg.show(past.modelData.id); onActiveFocusChanged: if (activeFocus) batchDlg.reveal(past) }
                        IconButton { glyph: "trash"; danger: true; text: ""; tip: tx("Удалить из истории"); Accessible.name: tip; onClicked: batchDlg.remove(past.modelData.id); onActiveFocusChanged: if (activeFocus) batchDlg.reveal(past) }
                    }
                }
            }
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
        property var keys: []             // of the same listings, in the same order
        readonly property int limit: 30
        function openFor(list, ids) { urls = list; keys = ids; open() }
        footer: DialogButtonBox {
            IconButton { glyph: "external"; highlighted: true; text: tx("Открыть"); DialogButtonBox.buttonRole: DialogButtonBox.AcceptRole; onClicked: { const u = openLinksDlg.urls.slice(0, openLinksDlg.limit); u.forEach(x => Qt.openUrlExternally(x)); Backend.mark_viewed(JSON.stringify(openLinksDlg.keys.slice(0, openLinksDlg.limit))); root.statusOk = true; root.status = root.tx("Открыто ссылок") + ": " + u.length; openLinksDlg.close() } }
            IconButton { glyph: "x"; text: tx("Отмена"); DialogButtonBox.buttonRole: DialogButtonBox.RejectRole; onClicked: openLinksDlg.close() }
        }
        contentItem: ColumnLayout {
            Label { Layout.fillWidth: true; wrapMode: Text.Wrap; text: tx("Будет открыто ссылок в браузере") + ": " + Math.min(openLinksDlg.urls.length, openLinksDlg.limit) + (openLinksDlg.urls.length > openLinksDlg.limit ? " (" + tx("максимум за раз") + ": " + openLinksDlg.limit + ")" : "") }
        }
    }

    // ------------------------------------------------ confirmation of dangerous actions
    Dialog {
        id: confirmDlg
        title: tx("Подтверждение")
        modal: true
        parent: Overlay.overlay
        anchors.centerIn: parent
        width: Math.min(480, root.width - 40)
        property string message: ""
        property string okText: ""
        property var action: null
        function ask(msg, ok, act) { message = msg; okText = ok; action = act; open() }
        footer: DialogButtonBox {
            IconButton { glyph: "trash"; danger: true; text: confirmDlg.okText; DialogButtonBox.buttonRole: DialogButtonBox.AcceptRole; onClicked: { const a = confirmDlg.action; confirmDlg.close(); if (a) a() } }
            IconButton { glyph: "x"; text: tx("Отмена"); DialogButtonBox.buttonRole: DialogButtonBox.RejectRole; onClicked: confirmDlg.close() }
        }
        contentItem: Label { wrapMode: Text.Wrap; text: confirmDlg.message }
    }

    // ------------------------------------------------ help: searchable topics with links between them
    Dialog {
        id: helpDlg
        title: tx("Справка")
        modal: true
        parent: Overlay.overlay
        anchors.centerIn: parent
        width: Math.min(940, root.width - 40)
        height: Math.min(660, root.height - 40)
        property string current: "start"
        property string query: ""
        function openAt(id) { current = id; helpSearch.text = ""; query = ""; open() }
        function topic(id) { for (const t of root.helpTopics) if (t.id === id) return t; return null }
        function matches(t) {
            const q = query.trim().toLowerCase()
            if (q === "") return true
            return (root.tx(t.title) + " " + t.body.map(x => root.tx(x)).join(" ")).toLowerCase().indexOf(q) >= 0
        }
        readonly property var shown: root.lang !== undefined && root.dict !== undefined ? root.helpTopics.filter(t => helpDlg.matches(t)) : []
        footer: DialogButtonBox {
            IconButton { glyph: "check"; highlighted: true; text: tx("Закрыть"); DialogButtonBox.buttonRole: DialogButtonBox.AcceptRole; onClicked: helpDlg.close() }
        }
        contentItem: RowLayout {
            spacing: 12
            ColumnLayout {
                Layout.preferredWidth: 270
                Layout.fillHeight: true
                TextField { id: helpSearch; implicitHeight: 36; Layout.fillWidth: true; placeholderText: tx("Поиск по справке"); onTextChanged: helpDlg.query = text }
                ListView {
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    clip: true
                    model: helpDlg.shown
                    ScrollBar.vertical: ScrollBar {}
                    delegate: ItemDelegate {
                        required property var modelData
                        width: ListView.view.width
                        text: root.tx(modelData.title)
                        highlighted: modelData.id === helpDlg.current
                        onClicked: helpDlg.current = modelData.id
                    }
                    Label { anchors.centerIn: parent; visible: helpDlg.shown.length === 0; opacity: 0.6; text: tx("Ничего не найдено") }
                }
            }
            ScrollView {
                id: helpScroll
                Layout.fillWidth: true
                Layout.fillHeight: true
                contentWidth: availableWidth
                clip: true
                ColumnLayout {
                    id: helpBody
                    width: helpScroll.availableWidth
                    spacing: 10
                    readonly property var t: helpDlg.topic(helpDlg.current)
                    Label { Layout.fillWidth: true; wrapMode: Text.Wrap; font.bold: true; font.pixelSize: 20; text: helpBody.t ? root.tx(helpBody.t.title) : "" }
                    Repeater {
                        model: helpBody.t ? helpBody.t.body : []
                        delegate: Label { required property string modelData; Layout.fillWidth: true; wrapMode: Text.Wrap; text: root.tx(modelData) }
                    }
                    Label { visible: helpBody.t && helpBody.t.related.length > 0; font.bold: true; text: tx("См. также") }
                    Flow {
                        Layout.fillWidth: true
                        spacing: 8
                        Repeater {
                            model: helpBody.t ? helpBody.t.related : []
                            delegate: IconButton {
                                required property string modelData
                                glyph: "chevron-down"
                                iconSize: 14
                                implicitHeight: 30
                                text: helpDlg.topic(modelData) ? root.tx(helpDlg.topic(modelData).title) : modelData
                                onClicked: helpDlg.current = modelData
                            }
                        }
                    }
                }
            }
        }
    }
}
