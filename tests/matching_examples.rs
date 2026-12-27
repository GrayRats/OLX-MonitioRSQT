//! Independent expectations for local matching (sml::compare) and Telegram message building (notify::Note).
//! Expectations were written from the ad texts alone, before reading the program's output.
use olx_radars_qt::listings::Row;
use olx_radars_qt::notify::{Note, NotifySettings, split_message, visible_len};
use olx_radars_qt::sml::{Kind, compare};

const SAME: Kind = Kind::SameItem;
const MODEL: Kind = Kind::SameModel;
const SIM: Kind = Kind::Similar;
const DIFF: Kind = Kind::Different;

#[allow(clippy::too_many_arguments)]
fn row(domain: &str, id: i64, title: &str, price: Option<f64>, cur: Option<&str>, city: Option<&str>, desc: &str, attrs: &[(&str, &str)]) -> Row {
    Row {
        domain: domain.to_string(),
        listing_id: id,
        title: title.to_string(),
        url: format!("https://{domain}/item/{id}"),
        price,
        currency: cur.map(str::to_string),
        city: city.map(str::to_string),
        description: desc.to_string(),
        attrs: attrs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
        ..Default::default()
    }
}

struct Case {
    name: &'static str,
    a: Row,
    b: Row,
    /// Every kind a careful buyer would accept.
    ok: &'static [Kind],
    why: &'static str,
}

fn c(name: &'static str, a: Row, b: Row, ok: &'static [Kind], why: &'static str) -> Case {
    Case { name, a, b, ok, why }
}

fn cases() -> Vec<Case> {
    let kz = "kaspi.kz";
    let ol = "olx.pl";
    let ua = "olx.ua";
    vec![
        // ---- phones
        c("iphone13 republished, other price", row(kz, 1, "iPhone 13 128GB черный", Some(280000.0), Some("KZT"), Some("Алматы"), "Состояние отличное, коробка", &[]), row(kz, 2, "Айфон 13 128 gb black", Some(275000.0), Some("KZT"), Some("Алматы"), "Торг уместен", &[]), &[SAME, MODEL], "same phone, same town"),
        c("iphone13 128 vs 256", row(kz, 3, "iPhone 13 128GB", Some(280000.0), Some("KZT"), Some("Алматы"), "", &[]), row(kz, 4, "iPhone 13 256GB", Some(310000.0), Some("KZT"), Some("Алматы"), "", &[]), &[SIM, DIFF], "storage contradicts"),
        c("iphone13 vs iphone14", row(kz, 5, "iPhone 13 128GB", Some(280000.0), Some("KZT"), None, "", &[]), row(kz, 6, "iPhone 14 128GB", Some(330000.0), Some("KZT"), None, "", &[]), &[DIFF], "other generation"),
        c("galaxy a52 256 both", row(kz, 7, "Samsung Galaxy A52 8/256", Some(95000.0), Some("KZT"), Some("Шымкент"), "", &[]), row(kz, 8, "Самсунг А52 256гб", Some(90000.0), Some("KZT"), Some("Шымкент"), "", &[]), &[SAME, MODEL], "Cyrillic А is Latin A"),
        c("a52 vs a52s", row(kz, 9, "Samsung A52 128GB", Some(85000.0), Some("KZT"), None, "", &[]), row(kz, 10, "Samsung A52s 128GB", Some(120000.0), Some("KZT"), None, "", &[]), &[SIM, DIFF], "s is another model"),
        c("redmi note 12 vs 12 pro", row(ua, 11, "Xiaomi Redmi Note 12 8/128", Some(7000.0), Some("UAH"), Some("Київ"), "", &[]), row(ua, 12, "Xiaomi Redmi Note 12 Pro 8/256", Some(11000.0), Some("UAH"), Some("Київ"), "", &[]), &[SIM, DIFF], "Pro is different model"),
        c("redmi 9a vs 9c", row(ua, 13, "Смартфон Xiaomi Redmi 9A 2/32", Some(2800.0), Some("UAH"), Some("Харків"), "", &[]), row(ua, 14, "Xiaomi Redmi 9C 3/32", Some(3200.0), Some("UAH"), Some("Харків"), "", &[]), &[SIM, DIFF], "9A vs 9C"),
        c("missing model vs full model", row(ua, 15, "Телефон Redmi", Some(2000.0), Some("UAH"), None, "", &[]), row(ua, 16, "Redmi Note 10 Pro 6/128", Some(6000.0), Some("UAH"), None, "", &[]), &[SIM, DIFF], "one ad names only brand"),
        c("iphone case vs phone", row(kz, 17, "Чехол для iPhone 13", Some(3000.0), Some("KZT"), None, "силикон", &[]), row(kz, 18, "iPhone 13 128GB", Some(280000.0), Some("KZT"), None, "", &[]), &[DIFF], "accessory vs device must not match"),
        c("case for a52 vs case for a52 (mixed)", row(kz, 19, "Чехол прозрачный Samsung A52", Some(1500.0), Some("KZT"), None, "", &[]), row(kz, 20, "Samsung A52 чехол прозрачный", Some(1200.0), Some("KZT"), None, "", &[]), &[SAME, MODEL, SIM], "same accessory, two word orders"),
        c("case iphone13 vs iphone14", row(kz, 21, "Чехол для iPhone 13", Some(3000.0), Some("KZT"), None, "", &[]), row(kz, 22, "Чехол iPhone 14 силикон", Some(3000.0), Some("KZT"), None, "", &[]), &[DIFF, SIM], "case for another phone"),
        c("s21 ultra 12/256 vs 16/512", row(kz, 23, "Samsung Galaxy S21 Ultra 12/256 Новый", Some(420000.0), Some("KZT"), None, "", &[]), row(kz, 24, "Samsung S21 Ultra 16/512", Some(450000.0), Some("KZT"), None, "", &[]), &[SIM, MODEL, DIFF], "same model, memory differs"),
        c("pl phone mixed spelling", row(ol, 25, "Telefon Samsung Galaxy S20 FE 128GB", Some(1200.0), Some("PLN"), Some("Warszawa"), "stan bdb", &[]), row(ol, 26, "Samsung S20FE 128 GB Warszawa", Some(1150.0), Some("PLN"), Some("Warszawa"), "", &[]), &[SAME, MODEL], "Polish and English mix"),
        // ---- laptops
        c("thinkpad t14 gen2 both", row(kz, 27, "Lenovo ThinkPad T14 i5 16GB 512SSD", Some(260000.0), Some("KZT"), Some("Алматы"), "", &[]), row(kz, 28, "Lenovo T14 Gen2 i5-1135G7 16/512", Some(240000.0), Some("KZT"), Some("Алматы"), "", &[]), &[SAME, MODEL, SIM], "same laptop"),
        c("asus f15 gpu differs", row(kz, 29, "ASUS TUF Gaming F15 RTX 3060", Some(380000.0), Some("KZT"), None, "", &[]), row(kz, 30, "ASUS TUF F15 RTX 3070", Some(420000.0), Some("KZT"), None, "", &[]), &[SIM, DIFF], "GPU contradicts"),
        c("macbook m1 vs m2", row(ol, 31, "MacBook Air M1 8GB 256GB", Some(2000.0), Some("PLN"), Some("Gdańsk"), "", &[]), row(ol, 32, "MacBook Air 13 M2 2022", Some(3300.0), Some("PLN"), Some("Gdańsk"), "", &[]), &[SIM, DIFF], "chip generation"),
        c("macbook ru transliteration", row(ol, 33, "Макбук Эйр M1 2020 8/256", Some(2000.0), Some("PLN"), Some("Gdańsk"), "", &[]), row(ol, 34, "MacBook Air M1 8/256 Space Gray", Some(1950.0), Some("PLN"), Some("Gdańsk"), "", &[]), &[SAME, MODEL, SIM], "russian spelling of Apple"),
        c("acer ukr spelling", row(ua, 35, "Ноутбук Acer Aspire 5 ОЗП 16 ГБ SSD 512", Some(18000.0), Some("UAH"), Some("Львів"), "", &[]), row(ua, 36, "Acer Aspire 5 16gb 512gb ssd", Some(17500.0), Some("UAH"), Some("Львів"), "", &[]), &[SAME, MODEL, SIM], "Ukrainian words for RAM and SSD"),
        c("vivobook i3 8gb vs i3 8gb 256", row(ua, 37, "Ноутбук ASUS VivoBook 15 Intel Core i3 8GB", Some(12000.0), Some("UAH"), Some("Одеса"), "", &[]), row(ua, 38, "Ноутбук Asus Vivobook 15 i3 8 ГБ 256 SSD", Some(11000.0), Some("UAH"), Some("Одеса"), "", &[]), &[SAME, MODEL, SIM], "same family, storage not stated in first"),
        c("dell latitude i5 vs i7", row(kz, 39, "Dell Latitude 5420 i5 16GB", Some(150000.0), Some("KZT"), None, "", &[]), row(kz, 40, "Dell Latitude 5420 i7 16GB", Some(190000.0), Some("KZT"), None, "", &[]), &[SIM, DIFF], "CPU contradicts"),
        // ---- cars
        c("camry 2015 vs 2016", row(kz, 41, "Toyota Camry 2015 2.5 бензин", Some(9000000.0), Some("KZT"), Some("Астана"), "", &[]), row(kz, 42, "Toyota Camry 2016 2.5 бензин", Some(9300000.0), Some("KZT"), Some("Астана"), "", &[]), &[SIM, DIFF], "year differs"),
        c("camry same car translit", row(kz, 43, "Toyota Camry 2015 2.5 бензин", Some(9000000.0), Some("KZT"), Some("Астана"), "", &[]), row(kz, 44, "Тойота Камри 2015 2.5 пробег 120т", Some(9000000.0), Some("KZT"), Some("Астана"), "", &[]), &[SAME, MODEL, SIM], "transliterated brand"),
        c("octavia 2018 vs 2019", row(ua, 45, "Skoda Octavia A7 2018 1.4 TSI", Some(14000.0), Some("USD"), Some("Київ"), "", &[]), row(ua, 46, "Skoda Octavia 2019 1.4 TSI", Some(15000.0), Some("USD"), Some("Київ"), "", &[]), &[SIM, DIFF], "different model year"),
        c("bmw 320d spelled differently", row(ol, 47, "BMW 320d 2012 F30", Some(42000.0), Some("PLN"), Some("Kraków"), "", &[]), row(ol, 48, "BMW 3 Series 2012 320d", Some(41500.0), Some("PLN"), Some("Kraków"), "", &[]), &[SAME, MODEL, SIM], "series name vs code"),
        c("vw passat b6 vs b7", row(ua, 49, "Volkswagen Passat B6 2008", Some(6000.0), Some("USD"), None, "", &[]), row(ua, 50, "VW Passat B7 2011", Some(9000.0), Some("USD"), None, "", &[]), &[SIM, DIFF], "generation and year"),
        c("opel astra same ad other city", row(ol, 51, "Opel Astra J 1.6 benzyna 2012", Some(19000.0), Some("PLN"), Some("Kraków"), "", &[]), row(ol, 52, "Opel Astra J 1.6 benzyna 2012", Some(19000.0), Some("PLN"), Some("Gdańsk"), "", &[]), &[SIM], "another town: may well be another car"),
        c("renault clio vs megane", row(ol, 53, "Renault Clio 2009 diesel", Some(12000.0), Some("PLN"), None, "", &[]), row(ol, 54, "Renault Megane 2009 diesel", Some(13000.0), Some("PLN"), None, "", &[]), &[DIFF], "other model"),
        c("hyundai sonata automatic both", row(kz, 55, "Hyundai Sonata 2.0 2014 автомат", Some(6500000.0), Some("KZT"), Some("Караганда"), "", &[("Пробег", "180 000 км")]), row(kz, 56, "Hyundai Sonata 2014 2.0 АКПП", Some(6400000.0), Some("KZT"), Some("Караганда"), "", &[("Пробег", "180000 км")]), &[SAME, MODEL, SIM], "same car, shorthand"),
        c("mazda3 vs mazda6 same year", row(kz, 57, "Mazda 3 2010 1.6", Some(4000000.0), Some("KZT"), None, "", &[]), row(kz, 58, "Mazda 6 2010 1.6", Some(4300000.0), Some("KZT"), None, "", &[]), &[DIFF], "different model"),
        // ---- flats
        c("flat ru vs ru short", row(kz, 59, "2-комнатная квартира 65 м² Алматы Бостандык", Some(35000000.0), Some("KZT"), Some("Алматы"), "", &[]), row(kz, 60, "2-к квартира, 65 кв.м, Бостандыкский р-н, Алматы", Some(34000000.0), Some("KZT"), Some("Алматы"), "", &[]), &[SAME, MODEL, SIM], "same flat, two descriptions"),
        c("flat 65 vs 48 same district", row(kz, 61, "2-комнатная квартира 65 м² Алматы Бостандык", Some(35000000.0), Some("KZT"), Some("Алматы"), "", &[]), row(kz, 62, "2-комнатная квартира 48 м² Алматы Бостандык", Some(24000000.0), Some("KZT"), Some("Алматы"), "", &[]), &[SIM, DIFF], "area contradicts"),
        c("1-room vs 3-room", row(kz, 63, "1-к квартира 38 м² Астана", Some(20000000.0), Some("KZT"), Some("Астана"), "", &[]), row(kz, 64, "3-к квартира 90 м² Астана", Some(40000000.0), Some("KZT"), Some("Астана"), "", &[]), &[DIFF], "rooms contradict"),
        c("ukrainian flat both spellings", row(ua, 65, "2-кімнатна квартира 54 м² Київ Оболонь", Some(60000.0), Some("USD"), Some("Київ"), "", &[]), row(ua, 66, "2к квартира 54 кв.м Київ Оболонь", Some(58000.0), Some("USD"), Some("Київ"), "", &[]), &[SAME, MODEL, SIM], "Ukrainian and Russian forms"),
        c("pl flat 3 pokoje vs 58 m2 75 m2", row(ol, 67, "Mieszkanie 3 pokoje 58 m2 Mokotów", Some(750000.0), Some("PLN"), Some("Warszawa"), "", &[]), row(ol, 68, "Mieszkanie 3 pok 75 m2 Mokotów", Some(900000.0), Some("PLN"), Some("Warszawa"), "", &[]), &[SIM, DIFF], "area contradicts"),
        // ---- bikes
        c("stels navigator 500 vs 590", row(kz, 69, "Велосипед Stels Navigator 500 26", Some(90000.0), Some("KZT"), None, "", &[]), row(kz, 70, "Stels Navigator 590 26", Some(110000.0), Some("KZT"), None, "", &[]), &[SIM, DIFF], "model number differs"),
        c("giant talon ru spelling", row(ua, 71, "Giant Talon 29 2021 M", Some(14000.0), Some("UAH"), Some("Дніпро"), "", &[]), row(ua, 72, "Гиант Талон 29 2021 M", Some(13500.0), Some("UAH"), Some("Дніпро"), "", &[]), &[SAME, MODEL, SIM], "transliterated brand and model"),
        c("cannondale trail M vs L", row(ua, 73, "Cannondale Trail 2020 M", Some(20000.0), Some("UAH"), None, "", &[]), row(ua, 74, "Cannondale Trail 2020 L", Some(20000.0), Some("UAH"), None, "", &[]), &[SAME, MODEL, SIM, DIFF], "size is ambiguous: a careful buyer may treat as same model"),
        c("bike missing everything", row(kz, 75, "Велик", Some(30000.0), Some("KZT"), None, "", &[]), row(kz, 76, "Велосипед горный", Some(30000.0), Some("KZT"), None, "", &[]), &[SIM, DIFF], "two generic words, no model"),
        // ---- consoles
        c("ps5 disc vs slim 1tb", row(kz, 77, "PlayStation 5 825GB", Some(200000.0), Some("KZT"), None, "", &[]), row(kz, 78, "PS5 Slim 1TB", Some(230000.0), Some("KZT"), None, "", &[]), &[SIM, DIFF], "slim is other revision"),
        c("xbox series x vs s", row(kz, 79, "Xbox Series X 1TB", Some(280000.0), Some("KZT"), None, "", &[]), row(kz, 80, "Xbox Series S 512GB", Some(160000.0), Some("KZT"), None, "", &[]), &[DIFF], "different console"),
        c("ps4 pro bundle both", row(kz, 81, "PS4 Pro 1TB + 2 геймпада", Some(120000.0), Some("KZT"), None, "", &[]), row(kz, 82, "Sony PlayStation 4 Pro 1тб 2 джойстика", Some(115000.0), Some("KZT"), None, "", &[]), &[SAME, MODEL, SIM], "same bundle"),
        c("switch oled colour differs", row(ol, 83, "Nintendo Switch OLED biały", Some(900.0), Some("PLN"), None, "", &[]), row(ol, 84, "Nintendo Switch Oled czarny", Some(880.0), Some("PLN"), None, "", &[]), &[SIM, MODEL], "same console, colour differs"),
        // ---- appliances
        c("bosch washer same model", row(ua, 85, "Стиральная машина Bosch WAW28440 8кг", Some(9000.0), Some("UAH"), Some("Київ"), "", &[]), row(ua, 86, "Bosch WAW28440 стиралка 8 кг", Some(8800.0), Some("UAH"), Some("Київ"), "", &[]), &[SAME, MODEL], "same model code"),
        c("bosch washer different model code", row(ua, 87, "Bosch WAW28440", Some(9000.0), Some("UAH"), None, "", &[]), row(ua, 88, "Bosch WAN28261", Some(7000.0), Some("UAH"), None, "", &[]), &[SIM, DIFF], "different code, same brand"),
        c("fridge broken vs working same model", row(kz, 89, "Холодильник Samsung RB37 не работает", Some(40000.0), Some("KZT"), None, "", &[]), row(kz, 90, "Samsung RB37 рабочий", Some(90000.0), Some("KZT"), None, "", &[]), &[SAME, MODEL, SIM], "same fridge, condition text differs"),
        c("pl washer 7kg with rpm", row(ol, 91, "Pralka Whirlpool 7kg 1200 obr", Some(700.0), Some("PLN"), None, "", &[]), row(ol, 92, "Pralka Whirlpool 7 kg 1200obr/min", Some(650.0), Some("PLN"), None, "", &[]), &[SAME, MODEL, SIM], "same washer"),
        c("washer 6 vs 8 kg same brand", row(kz, 93, "Стиралка Indesit 6 кг", Some(70000.0), Some("KZT"), None, "", &[]), row(kz, 94, "Стиралка Indesit 8кг", Some(90000.0), Some("KZT"), None, "", &[]), &[SIM, DIFF], "capacity differs"),
        // ---- watches, misc
        c("apple watch se 40 vs 44", row(kz, 95, "Apple Watch SE 40mm", Some(75000.0), Some("KZT"), None, "", &[]), row(kz, 96, "Apple Watch SE 44mm", Some(85000.0), Some("KZT"), None, "", &[]), &[SIM, DIFF], "case size differs"),
        // ---- duplicates and empties
        c("exact duplicate ps5", row(kz, 97, "PlayStation 5 disc + 2 pads, торг", Some(200000.0), Some("KZT"), Some("Алматы"), "есть коробка", &[]), row(kz, 98, "PlayStation 5 disc + 2 pads, торг", Some(200000.0), Some("KZT"), Some("Алматы"), "есть коробка", &[]), &[SAME], "published twice"),
        c("both titles empty", row(kz, 99, "", None, None, None, "", &[]), row(kz, 100, "", None, None, None, "", &[]), &[DIFF], "no information at all"),
        c("one word title vs model", row(ol, 101, "Telefon", Some(500.0), Some("PLN"), None, "", &[]), row(ol, 102, "Xiaomi Mi 11 Lite 6/128", Some(900.0), Some("PLN"), None, "", &[]), &[DIFF], "no model in first"),
        c("pl flat same title other flat", row(ol, 103, "Mieszkanie 2 pokoje Gdańsk Wrzeszcz", Some(600000.0), Some("PLN"), Some("Gdańsk"), "", &[]), row(ol, 104, "Mieszkanie 2 pokoje Gdańsk Oliwa", Some(620000.0), Some("PLN"), Some("Gdańsk"), "", &[]), &[SIM, MODEL, DIFF], "same spec, other district"),
    ]
}

#[test]
fn pairs_match_expectations() {
    let all = cases();
    assert!(all.len() >= 40, "need at least 40 pairs, have {}", all.len());
    let mut bad = vec![];
    for k in &all {
        let m = compare(&k.a, &k.b);
        if !k.ok.contains(&m.kind) {
            bad.push(format!(
                "[{}] {}\n  A: {:?} | {:?} | {:?}\n  B: {:?} | {:?} | {:?}\n  expected {:?}, got {:?} score={}\n  reasons={:?}\n  differences={:?}",
                k.name, k.why, k.a.title, k.a.price, k.a.city, k.b.title, k.b.price, k.b.city, k.ok, m.kind, m.score, m.reasons, m.differences
            ));
        }
    }
    println!("pairs: {} total, {} mismatched", all.len(), bad.len());
    for b in &bad {
        println!("MISMATCH {b}");
    }
    assert!(bad.is_empty(), "{} of {} pairs mismatched", bad.len(), all.len());
}

fn pending_note(title: &str, price: f64, cur: &str, city: Option<&str>, attrs: Vec<(&str, &str)>) -> Note {
    Note {
        domain: "kaspi.kz".into(),
        id: 4242,
        title: title.into(),
        url: "https://kaspi.kz/item/4242".into(),
        price: Some(price),
        currency: Some(cur.into()),
        city: city.map(str::to_string),
        attrs: attrs.into_iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
        ..Default::default()
    }
}

fn ai(score: i64, pros: Vec<&str>, risks: Vec<&str>) -> olx_radars_qt::listings::Ai {
    olx_radars_qt::listings::Ai {
        score,
        verdict: String::new(),
        summary: "Честная цена, но есть нюансы с батареей и гарантией.".into(),
        pros: pros.into_iter().map(str::to_string).collect(),
        risks: risks.into_iter().map(str::to_string).collect(),
        hidden_costs: vec![],
        cost_level: "low".into(),
        confidence: 0.7,
        analyzed_at: String::new(),
        model: String::new(),
        meta: String::new(),
    }
}

struct Msg {
    name: &'static str,
    html: String,
    limit: usize,
    checks: Vec<(&'static str, bool)>,
}

#[test]
fn messages_match_expectations() {
    let base = NotifySettings::default();
    let mut msgs: Vec<Msg> = vec![];

    // 1. HTML characters in the title
    let n = pending_note("iPhone 13 <128GB> & \"чехол\" 5<6", 280000.0, "KZT", Some("Алматы"), vec![]);
    let h = n.html(&base, &[], false, 3800);
    msgs.push(Msg { name: "html chars in title", html: h.clone(), limit: 3800, checks: vec![
        ("no raw <128GB> tag", !h.contains("<128GB>")),
        ("escaped amp/lt/gt", h.contains("&amp;") && h.contains("&lt;128GB&gt;")),
        ("price present", h.contains("280")),
    ]});

    // 2. very long title
    let long_t = "Продам очень хороший ".repeat(40);
    let n = pending_note(&long_t, 50000.0, "KZT", Some("Шымкент"), vec![]);
    let h = n.html(&base, &[], false, 3800);
    msgs.push(Msg { name: "very long title", html: h.clone(), limit: 3800, checks: vec![
        ("within 3800", visible_len(&h) <= 3800),
        ("title cut with ellipsis", h.contains('…')),
        ("id line kept", h.contains("kaspi.kz") || h.contains("kz:4242")),
    ]});

    // 3. very long AI summary and lists
    let mut n = pending_note("Samsung A52 256GB", 90000.0, "KZT", Some("Алматы"), vec![]);
    n.ai = Some(ai(72, vec!["p1 ".repeat(80).leak(), "p2", "p3", "p4 лишний", "p5 лишний"], vec!["r1"]));
    let h = n.html(&base, &[], true, 3800);
    let pro_lines = h.matches("✅").count();
    msgs.push(Msg { name: "long ai lists expanded", html: h.clone(), limit: 3800, checks: vec![
        ("within 3800", visible_len(&h) <= 3800),
        ("at most 3 pros shown", h.matches("p4 лишний").count() == 0 && pro_lines == 1),
        ("pro line bounded", h.lines().all(|l| visible_len(l) <= 400)),
    ]});

    // 4. no price
    let mut n = pending_note("Велосипед горный", 0.0, "KZT", Some("Астана"), vec![]);
    n.price = None;
    let h = n.html(&base, &[], false, 3800);
    msgs.push(Msg { name: "no price", html: h.clone(), limit: 3800, checks: vec![
        ("no money line", !h.contains("💰")),
        ("title still there", h.contains("Велосипед")),
    ]});

    // 5. no city
    let n = pending_note("Xiaomi Mi 11 Lite", 900.0, "PLN", None, vec![]);
    let h = n.html(&base, &[], false, 3800);
    msgs.push(Msg { name: "no city", html: h.clone(), limit: 3800, checks: vec![
        ("no location line", !h.contains("📍")),
    ]});

    // 6. no AI, expanded requested
    let n = pending_note("Ноутбук Acer", 150000.0, "KZT", Some("Алматы"), vec![]);
    let h = n.html(&base, &[], true, 3800);
    msgs.push(Msg { name: "no ai, expanded", html: h.clone(), limit: 3800, checks: vec![
        ("no AI block", !h.contains("🤖")),
    ]});

    // 7. AI expanded, normal limit
    let mut n = pending_note("Toyota Camry 2015 2.5", 9000000.0, "KZT", Some("Астана"), vec![]);
    n.ai = Some(ai(81, vec!["мало пробега"], vec!["старая резина"]));
    let h = n.html(&base, &[], true, 3800);
    msgs.push(Msg { name: "ai expanded 3800", html: h.clone(), limit: 3800, checks: vec![
        ("AI block present", h.contains("🤖")),
        ("score shown", h.contains("81/100")),
        ("risk shown", h.contains("старая резина")),
    ]});

    // 8. AI expanded, limit 1000 (caption)
    let mut n = pending_note("Toyota Camry 2015 2.5", 9000000.0, "KZT", Some("Астана"), vec![("Пробег", "120 000 км"), ("Двигатель", "2.5 л")]);
    n.ai = Some(ai(81, vec!["мало пробега", "хороший двигатель"], vec!["старая резина", "нет истории ДТП"]));
    let h = n.html(&base, &[], true, 1000);
    msgs.push(Msg { name: "ai expanded 1000", html: h.clone(), limit: 1000, checks: vec![
        ("within 1000", visible_len(&h) <= 1000),
        ("price kept", h.contains("9")),
        ("score kept", h.contains("81/100")),
        ("id kept", h.contains("4242")),
    ]});

    // 9. max_attrs zero (direct struct; sanitized clamps to 1)
    let mut cfg0 = base.clone();
    cfg0.max_attrs = 0;
    let n = pending_note("Lenovo T14", 260000.0, "KZT", Some("Алматы"), vec![("Память", "16 ГБ"), ("Диск", "512 ГБ")]);
    let h = n.html(&cfg0, &[], false, 3800);
    let s = cfg0.clone().sanitized();
    msgs.push(Msg { name: "max_attrs 0", html: h.clone(), limit: 3800, checks: vec![
        ("no characteristics line", !h.contains("⚙️")),
        ("sanitized clamps to at least 1", s.max_attrs == 1),
    ]});

    // 10. attrs_only filter
    let mut cfg_only = base.clone();
    cfg_only.attrs_only = "память".into();
    let n = pending_note("Lenovo T14", 260000.0, "KZT", Some("Алматы"), vec![("Память", "16 ГБ"), ("Диск", "512 ГБ")]);
    let h = n.html(&cfg_only, &[], false, 3800);
    msgs.push(Msg { name: "attrs_only память", html: h.clone(), limit: 3800, checks: vec![
        ("memory shown", h.contains("Память: 16")),
        ("disk hidden", !h.contains("512")),
    ]});

    // 11. show_attrs off
    let mut cfg_off = base.clone();
    cfg_off.show_attrs = false;
    let h = n.html(&cfg_off, &[], false, 3800);
    msgs.push(Msg { name: "show_attrs off", html: h.clone(), limit: 3800, checks: vec![
        ("no attrs line", !h.contains("⚙️")),
    ]});

    // 12. headline first
    let mut n = pending_note("Xbox Series S 512GB", 160000.0, "KZT", Some("Алматы"), vec![]);
    n.headline = "📉 Цена снизилась".into();
    let h = n.html(&base, &[], false, 3800);
    msgs.push(Msg { name: "headline first", html: h.clone(), limit: 3800, checks: vec![
        ("headline first line", h.lines().next() == Some("📉 Цена снизилась")),
    ]});

    // 13. exchange and condition
    let mut n = pending_note("Samsung A52 256", 90000.0, "KZT", Some("Шымкент"), vec![]);
    n.exchange = true;
    n.state = Some("used".into());
    let h = n.html(&base, &[], false, 3800);
    msgs.push(Msg { name: "exchange flag", html: h.clone(), limit: 3800, checks: vec![
        ("exchange shown", h.contains("обмен")),
    ]});

    // 14. attr value with markup is escaped
    let n = pending_note("Nintendo Switch OLED", 900.0, "PLN", None, vec![("Комплект", "<b>коробка</b> & зарядка")]);
    let h = n.html(&base, &[], false, 3800);
    msgs.push(Msg { name: "markup in attribute value", html: h.clone(), limit: 3800, checks: vec![
        ("no raw <b> from ad", !h.contains("<b>коробка</b>")),
        ("escaped", h.contains("&lt;b&gt;коробка")),
    ]});

    // 15. settings clamps
    let mut wild = base.clone();
    wild.good_min_score = 150;
    wild.risk_below_score = -5;
    wild.photos = 9;
    wild.attrs_only = "x".repeat(500);
    let s = wild.sanitized();
    msgs.push(Msg { name: "settings clamps", html: String::new(), limit: 0, checks: vec![
        ("good_min_score <= 100", s.good_min_score == 100),
        ("risk_below_score >= 0", s.risk_below_score == 0),
        ("attrs_only <= 400", s.attrs_only.chars().count() == 400),
        ("photos <= 2", s.photos <= 2),
    ]});

    // 16. defaults
    let d = NotifySettings::default();
    msgs.push(Msg { name: "defaults", html: String::new(), limit: 0, checks: vec![
        ("max_attrs 6", d.max_attrs == 6),
        ("ai_expanded off", !d.ai_expanded),
        ("good 80 / risk 20", d.good_min_score == 80 && d.risk_below_score == 20),
    ]});

    // 17. split_message keeps content and respects the limit
    let text: String = (0..600).map(|i| format!("строка {i}\n")).collect();
    let parts = split_message(&text, 3800);
    msgs.push(Msg { name: "split_message", html: String::new(), limit: 3800, checks: vec![
        ("every part within 3800", parts.iter().all(|p| p.chars().count() <= 3800)),
        ("no content lost", parts.concat().replace('\n', "") == text.replace('\n', "")),
    ]});

    // 19. the visible limit counts entities as one char
    let entities = "&amp;".repeat(10);
    msgs.push(Msg { name: "visible_len entity", html: entities.clone(), limit: 10, checks: vec![
        ("&amp; counts as one", visible_len(&entities) == 10),
    ]});

    let mut bad = vec![];
    let mut n_checks = 0;
    for m in &msgs {
        for (what, ok) in &m.checks {
            n_checks += 1;
            if !ok {
                bad.push(format!("[{}] failed check: {}\n  limit={} len={}\n  html:\n{}", m.name, what, m.limit, visible_len(&m.html), m.html));
            }
        }
    }
    println!("message cases: {} messages, {} checks, {} failed", msgs.len(), n_checks, bad.len());
    for b in &bad {
        println!("MISMATCH {b}");
    }
    assert!(bad.is_empty(), "{} message checks failed", bad.len());
}
