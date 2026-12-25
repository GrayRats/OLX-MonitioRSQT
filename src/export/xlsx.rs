//! XLSX workbook: «Объявления», «AI-анализ», «История цен», «Статистика».
use super::{header, value, Mode, Val};
use crate::listings::Row;
use crate::store::Store;
use crate::verdict::{cost_level_label, Verdict, SHORTLIST_MIN};
use anyhow::{anyhow, Result};
use chrono::DateTime;
use rust_xlsxwriter::{Color, ConditionalFormatCell, ConditionalFormatCellRule, ExcelDateTime, Format, FormatAlign, FormatUnderline, Url, Workbook, Worksheet, XlsxError};
use std::collections::BTreeMap;

/// Excel allows 32 767 characters per cell, 65 530 hyperlinks per sheet and 2 079 characters per URL.
const MAX_CELL_CHARS: usize = 32_000;
const MAX_LINKS: usize = 60_000;
const MAX_URL: usize = 2_079;

fn x(e: XlsxError) -> anyhow::Error {
    anyhow!("{}", crate::i18n::trf("ошибка XLSX: {0}", &[&e]))
}

fn tr_all(keys: &[&str]) -> Vec<String> {
    keys.iter().map(|k| crate::i18n::tr(k)).collect()
}

fn clip(s: &str) -> String {
    s.chars().take(MAX_CELL_CHARS).collect()
}

pub fn mode_label(m: Mode) -> String {
    crate::i18n::tr(match m {
        Mode::All => "Все объявления",
        Mode::Filtered => "Текущая выборка",
        Mode::Selected => "Выбранные строки",
        Mode::Rated => "Только AI ≥ 80",
        Mode::WithAi => "С AI-анализом",
        Mode::WithoutAi => "Без AI-анализа",
    })
}

struct Fmts {
    head: Format,
    price: Format,
    date: Format,
    link: Format,
    wrap: Format,
}

fn fmts() -> Fmts {
    Fmts {
        head: Format::new().set_bold().set_background_color(Color::RGB(0xD9E1F2)).set_align(FormatAlign::Center),
        price: Format::new().set_num_format("#,##0.00"),
        date: Format::new().set_num_format("dd.mm.yyyy hh:mm"),
        link: Format::new().set_font_color(Color::Blue).set_underline(FormatUnderline::Single),
        wrap: Format::new().set_text_wrap(),
    }
}

fn put_val(ws: &mut Worksheet, r: u32, c: u16, v: &Val, key: &str, f: &Fmts) -> Result<()> {
    match v {
        Val::Empty => {}
        // always a plain string: never interpreted as a formula, whatever the seller typed
        Val::Text(t) => {
            ws.write_string(r, c, clip(t)).map_err(x)?;
        }
        Val::Num(n) if key == "price" => {
            ws.write_number_with_format(r, c, *n, &f.price).map_err(x)?;
        }
        Val::Num(n) => {
            ws.write_number(r, c, *n).map_err(x)?;
        }
        Val::Date(d) => {
            let ts = d.naive_local().and_utc().timestamp();
            ws.write_datetime_with_format(r, c, &ExcelDateTime::from_timestamp(ts).map_err(x)?, &f.date).map_err(x)?;
        }
    }
    Ok(())
}

fn text_len(v: &Val) -> usize {
    match v {
        Val::Text(t) => t.chars().take(80).count(),
        Val::Num(_) => 12,
        Val::Date(_) => 17,
        Val::Empty => 0,
    }
}

fn head<S: AsRef<str>>(ws: &mut Worksheet, labels: &[S], f: &Fmts) -> Result<()> {
    for (i, l) in labels.iter().enumerate() {
        ws.write_string_with_format(0, i as u16, l.as_ref(), &f.head).map_err(x)?;
    }
    ws.set_freeze_panes(1, 0).map_err(x)?;
    Ok(())
}

pub fn write(store: &Store, rows: &[Row], cols: &[String], mode: Mode) -> Result<Vec<u8>> {
    let f = fmts();
    let mut wb = Workbook::new();

    // ---- 1. listings
    {
        let ws = wb.add_worksheet();
        ws.set_name(crate::i18n::tr("Объявления")).map_err(x)?;
        let labels: Vec<String> = cols.iter().map(|c| header(c)).collect();
        head(ws, &labels, &f)?;
        let mut widths: Vec<usize> = labels.iter().map(|l| l.chars().count() + 3).collect();
        for (i, r) in rows.iter().enumerate() {
            let rr = i as u32 + 1;
            for (c, key) in cols.iter().enumerate() {
                let v = value(r, key);
                widths[c] = widths[c].max(text_len(&v));
                // one odd URL must never abort the whole export: fall back to the plain title
                let linked = key == "title"
                    && i < MAX_LINKS
                    && r.url.starts_with("http")
                    && r.url.len() <= MAX_URL
                    && ws.write_url_with_format(rr, c as u16, Url::new(r.url.clone()).set_text(clip(&r.title)), &f.link).is_ok();
                if !linked {
                    put_val(ws, rr, c as u16, &v, key, &f)?;
                }
            }
        }
        for (c, w) in widths.iter().enumerate() {
            ws.set_column_width(c as u16, (*w as f64 * 1.1 + 2.0).clamp(8.0, 60.0)).map_err(x)?;
        }
        let last_row = rows.len() as u32;
        let last_col = cols.len().saturating_sub(1) as u16;
        ws.autofilter(0, 0, last_row.max(1), last_col).map_err(x)?;
        if let Some(ai_col) = cols.iter().position(|c| c == "ai").filter(|_| !rows.is_empty()) {
            let col = ai_col as u16;
            let cf = |rule, bg: u32, fg: u32| ConditionalFormatCell::new().set_rule(rule).set_format(Format::new().set_background_color(Color::RGB(bg)).set_font_color(Color::RGB(fg)));
            ws.add_conditional_format(1, col, last_row, col, &cf(ConditionalFormatCellRule::GreaterThanOrEqualTo(80), 0xC6EFCE, 0x006100)).map_err(x)?;
            ws.add_conditional_format(1, col, last_row, col, &cf(ConditionalFormatCellRule::Between(60, 79), 0xFFEB9C, 0x9C5700)).map_err(x)?;
            ws.add_conditional_format(1, col, last_row, col, &cf(ConditionalFormatCellRule::LessThan(60), 0xFFC7CE, 0x9C0006)).map_err(x)?;
        }
    }

    // ---- 2. AI analysis
    {
        let ws = wb.add_worksheet();
        ws.set_name(crate::i18n::tr("AI-анализ")).map_err(x)?;
        head(ws, &tr_all(&["Название", "Оценка", "Вердикт", "Кратко", "Преимущества", "Риски", "Скрытые затраты", "Уровень затрат", "Уверенность", "Модель", "Дата анализа", "Ссылка"]), &f)?;
        let mut n = 0u32;
        for r in rows.iter().filter(|r| r.ai.is_some()) {
            let a = r.ai.as_ref().expect("filtered");
            n += 1;
            ws.write_string(n, 0, clip(&r.title)).map_err(x)?;
            ws.write_number(n, 1, a.score as f64).map_err(x)?;
            ws.write_string(n, 2, Verdict::from_score(a.score).label()).map_err(x)?;
            ws.write_string_with_format(n, 3, clip(&a.summary), &f.wrap).map_err(x)?;
            ws.write_string_with_format(n, 4, clip(&a.pros.join("\n")), &f.wrap).map_err(x)?;
            ws.write_string_with_format(n, 5, clip(&a.risks.join("\n")), &f.wrap).map_err(x)?;
            ws.write_string_with_format(n, 6, clip(&a.hidden_costs.join("\n")), &f.wrap).map_err(x)?;
            ws.write_string(n, 7, cost_level_label(&a.cost_level)).map_err(x)?;
            ws.write_number(n, 8, (a.confidence * 100.0).round() / 100.0).map_err(x)?;
            ws.write_string(n, 9, clip(&a.model)).map_err(x)?;
            ws.write_string(n, 10, &a.analyzed_at).map_err(x)?;
            ws.write_string(n, 11, clip(&r.url)).map_err(x)?;
        }
        for (c, w) in [40.0, 9.0, 24.0, 50.0, 45.0, 45.0, 40.0, 16.0, 13.0, 22.0, 26.0, 40.0].iter().enumerate() {
            ws.set_column_width(c as u16, *w).map_err(x)?;
        }
        ws.autofilter(0, 0, n.max(1), 11).map_err(x)?;
    }

    // ---- 3. price history
    {
        let ws = wb.add_worksheet();
        ws.set_name(crate::i18n::tr("История цен")).map_err(x)?;
        head(ws, &tr_all(&["Название", "Источник", "Дата", "Цена", "Валюта"]), &f)?;
        let mut n = 0u32;
        for r in rows {
            for (at, price) in store.price_history_of(r.search_id, r.listing_id)? {
                n += 1;
                ws.write_string(n, 0, clip(&r.title)).map_err(x)?;
                ws.write_string(n, 1, &r.domain).map_err(x)?;
                match DateTime::parse_from_rfc3339(&at) {
                    Ok(d) => put_val(ws, n, 2, &Val::Date(d), "date", &f)?,
                    Err(_) => {
                        ws.write_string(n, 2, &at).map_err(x)?;
                    }
                }
                if let Some(p) = price {
                    ws.write_number_with_format(n, 3, p, &f.price).map_err(x)?;
                }
                ws.write_string(n, 4, r.currency.clone().unwrap_or_default()).map_err(x)?;
            }
        }
        for (c, w) in [44.0, 12.0, 18.0, 14.0, 9.0].iter().enumerate() {
            ws.set_column_width(c as u16, *w).map_err(x)?;
        }
        ws.autofilter(0, 0, n.max(1), 4).map_err(x)?;
    }

    // ---- 4. statistics
    {
        let ws = wb.add_worksheet();
        ws.set_name(crate::i18n::tr("Статистика")).map_err(x)?;
        head(ws, &tr_all(&["Показатель", "Значение"]), &f)?;
        let analyzed = rows.iter().filter(|r| r.ai.is_some()).count();
        let short = rows.iter().filter(|r| r.ai.as_ref().is_some_and(|a| a.score >= SHORTLIST_MIN)).count();
        let risky = rows.iter().filter(|r| r.ai.as_ref().is_some_and(|a| a.cost_level == "high")).count();
        let items: Vec<(String, String, bool)> = vec![
            (crate::i18n::tr("Дата экспорта"), chrono::Local::now().format("%d.%m.%Y %H:%M").to_string(), false),
            (crate::i18n::tr("Что экспортировано"), mode_label(mode), false),
            (crate::i18n::tr("Всего объявлений"), rows.len().to_string(), true),
            (crate::i18n::tr("Оценено AI"), analyzed.to_string(), true),
            (crate::i18n::tr("Шорт-лист (AI ≥ 80)"), short.to_string(), true),
            (crate::i18n::tr("Высокий риск затрат"), risky.to_string(), true),
        ];
        for (i, (k, v, numeric)) in items.iter().enumerate() {
            ws.write_string(i as u32 + 1, 0, k).map_err(x)?;
            match v.parse::<f64>() {
                Ok(n) if *numeric => ws.write_number(i as u32 + 1, 1, n).map_err(x)?,
                _ => ws.write_string(i as u32 + 1, 1, v).map_err(x)?,
            };
        }
        // per marketplace (prices are not comparable across currencies, so only counts and the local average)
        let mut by: BTreeMap<&str, (usize, usize, f64, usize)> = BTreeMap::new();
        for r in rows {
            let e = by.entry(r.domain.as_str()).or_default();
            e.0 += 1;
            e.1 += r.ai.is_some() as usize;
            if let Some(p) = r.price_local {
                e.2 += p;
                e.3 += 1;
            }
        }
        let top = items.len() as u32 + 3;
        for (i, l) in tr_all(&["Источник", "Объявлений", "Оценено AI", "Средняя цена (местная валюта)"]).iter().enumerate() {
            ws.write_string_with_format(top, i as u16, l, &f.head).map_err(x)?;
        }
        for (i, (d, (n, ai, sum, np))) in by.iter().enumerate() {
            let r = top + 1 + i as u32;
            ws.write_string(r, 0, *d).map_err(x)?;
            ws.write_number(r, 1, *n as f64).map_err(x)?;
            ws.write_number(r, 2, *ai as f64).map_err(x)?;
            if *np > 0 {
                ws.write_number_with_format(r, 3, sum / *np as f64, &f.price).map_err(x)?;
            }
        }
        for (c, w) in [32.0, 22.0, 14.0, 30.0].iter().enumerate() {
            ws.set_column_width(c as u16, *w).map_err(x)?;
        }
    }

    wb.save_to_buffer().map_err(x)
}
