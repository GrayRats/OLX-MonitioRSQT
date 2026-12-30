//! Vocabulary of the matching: words people use in ads (Russian, Ukrainian, Polish, English). Not interface text, so nothing here
//! is translated.

pub(super) const STOP: &[&str] = &[
    "продам", "продаю", "продается", "продажа", "срочно", "куплю", "обмен", "торг", "новый", "новая", "новое", "новые", "бу", "б", "у", "состояние", "состоянии", "идеальное", "идеальном",
    "отличное", "отличном", "хорошее", "хорошем", "оригинал", "комплект", "полный", "в", "во", "на", "с", "со", "и", "или", "для", "от", "до", "по", "за", "из", "к", "без", "не", "sprzedam",
    "sprzedaje", "nowy", "nowa", "nowe", "stan", "idealny", "uzywany", "używany", "pilnie", "okazja", "do", "na", "w", "z", "i", "dla", "sale", "new", "used", "for", "the", "a", "and", "with",
    "in", "продаж", "терміново", "новий", "нова", "стан", "та", "для", "gb", "гб", "tb", "тб", "дюйм", "дюймов", "дюйма", "inch", "cali", "min", "мин", "хв",
];
/// Spoken and Cyrillic spellings of names that are usually written in Latin.
pub(super) const ALIASES: &[(&str, &str)] = &[
    ("айфон", "iphone"), ("айфона", "iphone"), ("iphon", "iphone"), ("айпад", "ipad"), ("макбук", "macbook"), ("эйрподс", "airpods"), ("аирподс", "airpods"), ("эпл", "apple"), ("эппл", "apple"),
    ("эйр", "air"), ("аир", "air"), ("про", "pro"), ("макс", "max"), ("мини", "mini"), ("плюс", "plus"), ("ультра", "ultra"), ("лайт", "lite"), ("самсунг", "samsung"), ("галакси", "galaxy"),
    ("гэлакси", "galaxy"), ("сяоми", "xiaomi"), ("ксиоми", "xiaomi"), ("ксяоми", "xiaomi"), ("редми", "redmi"), ("поко", "poco"), ("хуавей", "huawei"), ("хонор", "honor"), ("леново", "lenovo"),
    ("асус", "asus"), ("сони", "sony"), ("плейстейшен", "ps"), ("плейстейшн", "ps"), ("playstation", "ps"), ("пс", "ps"), ("нот", "note"), ("тойота", "toyota"), ("рено", "renault"), ("опель", "opel"), ("ниссан", "nissan"), ("форд", "ford"), ("шкода", "skoda"), ("камри", "camry"),
    ("хендай", "hyundai"), ("хундай", "hyundai"), ("киа", "kia"), ("бмв", "bmw"), ("мерседес", "mercedes"), ("ауди", "audi"), ("фольксваген", "volkswagen"), ("vw", "volkswagen"), ("лада", "lada"),
    ("бош", "bosch"), ("макита", "makita"), ("дайсон", "dyson"), ("нинтендо", "nintendo"), ("свитч", "switch"),
];
pub(super) const BRANDS: &[&str] = &[
    "apple", "samsung", "xiaomi", "huawei", "honor", "oppo", "vivo", "realme", "oneplus", "nokia", "motorola", "google", "sony", "microsoft", "nintendo", "lenovo", "asus", "acer", "hp", "dell",
    "msi", "lg", "philips", "bosch", "makita", "dewalt", "dyson", "tefal", "braun", "canon", "nikon", "fujifilm", "gopro", "jbl", "marshall", "garmin", "toyota", "hyundai", "kia", "bmw",
    "mercedes", "audi", "volkswagen", "skoda", "lada", "ford", "opel", "renault", "nissan", "honda", "mazda", "lexus", "chevrolet", "nike", "adidas", "ikea", "gigabyte", "thunderobot", "tcl",
    "haier", "hisense", "infinix", "tecno", "nothing", "trek", "giant", "merida", "kross", "romet",
];
/// Product families and the brand they belong to.
pub(super) const FAMILIES: &[(&str, &str)] = &[
    ("iphone", "apple"), ("ipad", "apple"), ("macbook", "apple"), ("imac", "apple"), ("airpods", "apple"), ("galaxy", "samsung"), ("redmi", "xiaomi"), ("poco", "xiaomi"), ("ps", "sony"),
    ("xbox", "microsoft"), ("surface", "microsoft"), ("pixel", "google"), ("switch", "nintendo"), ("thinkpad", "lenovo"), ("legion", "lenovo"), ("ideapad", "lenovo"), ("vivobook", "asus"),
    ("zenbook", "asus"), ("camry", "toyota"), ("corolla", "toyota"), ("golf", "volkswagen"), ("passat", "volkswagen"), ("note", ""), ("watch", ""), ("series", ""), ("rtx", ""), ("gtx", ""),
    ("rx", ""), ("ryzen", ""), ("core", ""), ("mi", "xiaomi"),
];
pub(super) const VARIANTS: &[&str] = &["pro", "max", "mini", "plus", "ultra", "air", "neo", "lite", "se", "fe", "slim", "ti", "super", "digital", "oled"];
/// Words that make an ad one about an accessory, a part or a box, or a wanted ad, rather than about the thing itself.
pub(super) const ACCESSORY: &[&str] = &[
    "чехол", "чехлы", "бампер", "стекло", "пленка", "кабель", "зарядка", "зарядное", "адаптер", "ремешок", "коробка", "запчасти", "запчасть", "плата", "дисплей", "крышка", "корпус", "держатель",
    "подставка", "etui", "szklo", "szkło", "kabel", "ladowarka", "ładowarka", "pasek", "pudelko", "pudełko", "czesci", "części", "case", "cover", "charger", "strap", "чохол", "скло", "запчастини", "куплю", "скупка", "выкуп", "викуп", "kupie", "kupię", "skup",
];
/// Makers whose next word is always the model ("Renault Clio").
pub(super) const CARS: &[&str] = &[
    "toyota", "hyundai", "kia", "bmw", "mercedes", "audi", "volkswagen", "skoda", "lada", "ford", "opel", "renault", "nissan", "honda", "mazda", "lexus", "chevrolet",
];
/// Spellings of units written after a number, with or without a space; one spelling for all.
pub(super) const MEASURES: &[(&str, &str)] = &[
    ("kg", "kg"), ("кг", "kg"), ("hz", "hz"), ("гц", "hz"), ("w", "w"), ("вт", "w"), ("kw", "kw"), ("квт", "kw"), ("mah", "mah"), ("мач", "mah"), ("mm", "mm"), ("мм", "mm"), ("cm", "cm"),
    ("см", "cm"), ("l", "l"), ("л", "l"), ("gb", "gb"), ("гб", "gb"), ("tb", "tb"), ("тб", "tb"), ("obr", "rpm"), ("об", "rpm"), ("rpm", "rpm"),
];
/// Endings that mark a number as a measure, not as a model code.
pub(super) const UNITS: &[&str] = &[
    "gb", "гб", "tb", "тб", "g", "k", "к", "p", "hz", "гц", "ghz", "ггц", "mm", "мм", "cm", "см", "m", "м", "m2", "м2", "km", "км", "kg", "кг", "w", "вт", "kw", "квт", "v", "в", "mah", "мач", "л",
    "l", "шт", "мп", "mp", "x", "г", "г.", "bit", "fps", "th", "nd", "rd", "st", "й", "я", "е", "тг", "тыс", "zl", "грн", "rpm", "obr", "об",
];

/// The characteristic behind the name of an ad's parameter, for values given as a bare number.
pub(super) fn spec_of_attr(name: &str) -> Option<&'static str> {
    let has = |l: &[&str]| l.iter().any(|x| name.contains(x));
    if has(&["комнат", "кімнат", "pokoi", "rooms"]) {
        Some("rooms")
    } else if has(&["общая площадь", "загальна площа", "powierzchnia", "площадь"]) && !has(&["участ", "кух", "жил", "dział"]) {
        Some("m2")
    } else if has(&["пробег", "пробіг", "przebieg"]) {
        Some("km")
    } else if has(&["год выпуска", "рік випуску", "rok produkcji"]) {
        Some("year")
    } else if has(&["диагональ", "діагональ", "przekątna"]) {
        Some("inch")
    } else {
        None
    }
}

pub(super) fn is_brand_attr(name: &str) -> bool {
    name == "brand" || ["марка", "бренд", "marka", "производитель"].iter().any(|x| name.contains(x))
}

pub(super) fn is_year_attr(name: &str) -> bool {
    ["год", "рік", "rok"].iter().any(|x| name.contains(x))
}
pub(super) const COMPUTER: &[&str] = &["ноутбук", "компьютер", "комп", "пк", "системник", "моноблок", "laptop", "notebook", "komputer", "комп'ютер", "pc"];
/// A title starting with one of these sells something for the device, not the device.
pub(super) const ADD_ONS: &[&str] = &["игра", "игры", "диск", "диски", "джойстик", "джойстики", "геймпад", "геймпады", "dualsense", "dualshock", "гра", "ігри", "gra", "gry", "pad"];
/// Parts of the names of characteristics that say nothing about the item (delivery, bonus, seller, discount).
pub(super) const NOT_THE_ITEM: &[&str] = &["достав", "бонус", "продав", "собственност", "скидк", "знижк", "dostaw", "deliver", "livrar", "entrega", "bonus", "seller", "sprzedawc", "vanzator", "wlasnosc"];
