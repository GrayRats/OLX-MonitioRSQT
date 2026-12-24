import QtQuick
import QtQuick.Controls.Fusion
import QtQuick.Layouts
import olx_radar

ApplicationWindow {
    id: root
    width: 1000
    height: 680
    visible: true
    title: qsTr("OLX Radar")

    property var appState: ({ bots: [], targets: [], searches: [], domains: [] })
    property string status: ""
    property bool statusOk: true

    function reload() { root.appState = JSON.parse(Backend.snapshot()) }
    function targetLabel(id) {
        for (const t of appState.targets)
            if (t.id === id)
                return "bot " + t.bot_id + " → chat " + t.chat_id + (t.title ? " (" + t.title + ")" : "")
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
        }
    }
    // reference data answers (cities / categories) for the search dialog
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
    Component.onCompleted: { Backend.start(); reload() }

    header: TabBar {
        id: tabs
        TabButton { text: qsTr("Поиски") }
        TabButton { text: qsTr("Telegram (боты и чаты)") }
    }

    footer: Label {
        padding: 8
        text: root.status
        color: root.statusOk ? palette.windowText : "#d33"
        elide: Text.ElideRight
        wrapMode: Text.NoWrap
    }

    StackLayout {
        anchors.fill: parent
        currentIndex: tabs.currentIndex

        // ------------------------------------------------ searches
        ColumnLayout {
            anchors.margins: 12
            RowLayout {
                Layout.margins: 12
                Button { text: qsTr("＋ Новый поиск"); onClicked: searchDlg.openNew() }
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
                                color: modelData.active ? "#2a9d3f" : "#999"
                            }
                            Item { Layout.fillWidth: true }
                            Button { text: qsTr("Проверить"); onClicked: Backend.run_search(String(modelData.id)) }
                            Button {
                                text: modelData.active ? qsTr("Пауза") : qsTr("Старт")
                                onClicked: Backend.set_search_active(String(modelData.id), !modelData.active)
                            }
                            Button { text: qsTr("Править"); onClicked: searchDlg.openEdit(modelData) }
                            Button { text: qsTr("Удалить"); onClicked: Backend.delete_search(String(modelData.id)) }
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
                                id: tokenField
                                Layout.fillWidth: true
                                echoMode: TextInput.Password
                                placeholderText: "123456789:AA…"
                            }
                            Button { text: qsTr("Добавить бота"); enabled: tokenField.text.length > 10; onClicked: Backend.add_bot(tokenField.text) }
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
                                Button { text: qsTr("Удалить"); onClicked: Backend.delete_bot(String(modelData.id)) }
                            }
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
                            ComboBox { id: botBox; model: appState.bots; textRole: "name"; valueRole: "id"; implicitWidth: 200 }
                            TextField { id: chatIdField; placeholderText: "Chat ID (напр. 123456 или -100…)"; Layout.fillWidth: true }
                            Button {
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
                                    text: "bot " + modelData.bot_id + " → chat " + modelData.chat_id + (modelData.title ? " · " + modelData.title : "")
                                }
                                Label { text: modelData.approved ? qsTr("✔ подтверждён") : qsTr("⏳ ожидает"); color: modelData.approved ? "#2a9d3f" : "#c80" }
                                Button { visible: !modelData.approved; text: qsTr("Подтвердить"); onClicked: Backend.approve_target(String(modelData.id), true) }
                                Button { visible: modelData.approved; text: qsTr("Тест"); onClicked: Backend.test_target(String(modelData.id)) }
                                Button { text: qsTr("Удалить"); onClicked: Backend.delete_target(String(modelData.id)) }
                            }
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
            Button { text: qsTr("Сохранить"); DialogButtonBox.buttonRole: DialogButtonBox.ActionRole; onClicked: searchDlg.save() }
            Button { text: qsTr("Отмена"); DialogButtonBox.buttonRole: DialogButtonBox.RejectRole; onClicked: searchDlg.close() }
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
                    id: domBox
                    model: appState.domains
                    Layout.fillWidth: true
                    onActivated: searchDlg.domainChanged()
                }
                Label { text: qsTr("Запрос") }
                TextField { id: queryF; Layout.fillWidth: true; placeholderText: "iphone 12" }
                Label { text: qsTr("Название") }
                TextField { id: nameF; Layout.fillWidth: true; placeholderText: qsTr("(как запрос)") }
                Label { text: qsTr("Цена от / до") }
                RowLayout {
                    TextField { id: minF; Layout.fillWidth: true; placeholderText: qsTr("мин") }
                    TextField { id: maxF; Layout.fillWidth: true; placeholderText: qsTr("макс") }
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
                            delegate: Button {
                                required property var modelData
                                required property int index
                                text: "📍 " + modelData.name + "  ✕"
                                onClicked: { const a = searchDlg.selCities.slice(); a.splice(index, 1); searchDlg.selCities = a }
                            }
                        }
                        Button {
                            visible: searchDlg.region !== null
                            text: "🗺 " + qsTr("регион ") + (searchDlg.region ? searchDlg.region.name : "") + "  ✕"
                            onClicked: searchDlg.region = null
                        }
                    }

                    RowLayout {
                        TextField {
                            id: cityQ
                            Layout.fillWidth: true
                            placeholderText: qsTr("введите название города или региона")
                            onAccepted: if (text.length > 1) Backend.find_cities(domBox.currentText, text)
                            onTextChanged: if (text.length === 0) { root.cityResults = []; root.cityQueried = false }
                        }
                        Button { text: qsTr("Найти"); enabled: cityQ.text.length > 1; onClicked: Backend.find_cities(domBox.currentText, cityQ.text) }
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
                                    Button {
                                        text: qsTr("＋ город")
                                        enabled: searchDlg.selCities.every(c => c.id !== modelData.id)
                                        onClicked: {
                                            searchDlg.selCities = searchDlg.selCities.concat([{ id: modelData.id, name: modelData.name }])
                                            // done with this lookup: hide suggestions so they are not mistaken for selections
                                            root.cityResults = []; root.cityQueried = false; cityQ.text = ""
                                        }
                                    }
                                    Button {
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
                TextField { id: distF; Layout.fillWidth: true; placeholderText: qsTr("для выбранных городов") }

                Label { text: qsTr("Категории") }
                RowLayout {
                    Layout.fillWidth: true
                    Label {
                        Layout.fillWidth: true
                        elide: Text.ElideRight
                        text: searchDlg.selCats.length ? searchDlg.selCats.map(c => c.name).join(", ") : qsTr("все категории")
                    }
                    Button { text: qsTr("Выбрать…"); onClicked: catDlg.openFor(domBox.currentText) }
                }

                Label { text: qsTr("Состояние") }
                RowLayout {
                    CheckBox { id: newBox; text: qsTr("Новый") }
                    CheckBox { id: usedBox; text: qsTr("Б.У.") }
                }
                Label { text: qsTr("Продавец") }
                ComboBox { id: sellerBox; Layout.fillWidth: true; model: [qsTr("любой"), qsTr("частное лицо"), qsTr("компания")] }
                Label { text: qsTr("Обмен") }
                ComboBox { id: exchBox; Layout.fillWidth: true; model: [qsTr("не важно"), qsTr("только обмен"), qsTr("скрыть обмен")] }
                Label { text: qsTr("Опубликовано") }
                ComboBox { id: pubBox; Layout.fillWidth: true; model: [qsTr("за всё время"), qsTr("за 24 часа"), qsTr("за 7 дней"), qsTr("за 30 дней")] }
                Label { text: qsTr("Исключить слова") }
                TextField { id: exclF; Layout.fillWidth: true; placeholderText: qsTr("через запятую: etui, case") }
                Label { text: qsTr("Сортировка") }
                ComboBox { id: sortBox; Layout.fillWidth: true; model: [qsTr("Новые"), qsTr("Дешевле"), qsTr("Дороже"), qsTr("Релевантность")] }
                Label { text: qsTr("Интервал, мин") }
                SpinBox { id: intF; from: 1; to: 1440; value: 5; editable: true }
                Label { text: qsTr("Снижение цены") }
                CheckBox { id: dropsBox; checked: true; text: qsTr("уведомлять") }
                Label { text: qsTr("Получатель") }
                ComboBox {
                    id: tgtBox
                    Layout.fillWidth: true
                    model: [qsTr("— никому —")].concat(root.approvedTargets().map(t => "bot " + t.bot_id + " → chat " + t.chat_id + (t.title ? " (" + t.title + ")" : "")))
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
            Button { text: qsTr("Обновить список"); DialogButtonBox.buttonRole: DialogButtonBox.ResetRole; onClicked: { root.catBusy = true; Backend.load_categories(catDlg.domain, true) } }
            Button { text: qsTr("Готово"); DialogButtonBox.buttonRole: DialogButtonBox.AcceptRole; onClicked: catDlg.close() }
        }

        ColumnLayout {
            anchors.fill: parent
            TextField { id: catFilter; Layout.fillWidth: true; placeholderText: qsTr("поиск по названию…") }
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
                    Button {
                        // level-2 and deeper nodes can have children that are loaded on demand
                        visible: modelData.depth >= 2 && !root.catAll.some(c => c.parent_id === modelData.id) && catDlg.expanded.indexOf(modelData.id) < 0
                        text: qsTr("▸ подкатегории")
                        onClicked: { catDlg.expanded = catDlg.expanded.concat([modelData.id]); root.catBusy = true; Backend.expand_category(catDlg.domain, String(modelData.id)) }
                    }
                }
                ScrollBar.vertical: ScrollBar {}
            }
        }
    }
}
