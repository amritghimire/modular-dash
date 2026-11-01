//! Build the portfolio ledger from the files a user can download from MeroShare and TMS.
//!
//! MeroShare's Transaction History is the backbone: every change in the demat balance
//! with its date and cause, but no prices. Prices come, best first, from the TMS trade
//! book, the fixed IPO/rights price, and the MeroShare WACC (the unpriced lots of a
//! scrip get the one price that makes its average cost equal the WACC). Files are
//! recognised by their headers, parsed in memory and never stored; account numbers and
//! names in them are dropped. See REVIEWS/research_add-broker-import.md.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use axum::{
    extract::{Multipart, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use chrono::NaiveDate;
use serde::Serialize;
use serde_json::json;

use crate::auth::Uid;
use crate::handlers::{derive_holdings, invalidate_portfolio_cache, sanitize_symbol, save_transactions, Transaction};
use crate::AppState;

const MAX_FILES: usize = 10;
/// Days between a TMS trade and its settlement showing up in the demat history.
const SETTLEMENT_DAYS: i64 = 7;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FileKind {
    History,
    Transfers,
    Wacc,
    Shares,
    TradeBook,
}

impl FileKind {
    const ALL: [FileKind; 5] = [Self::History, Self::Transfers, Self::Wacc, Self::Shares, Self::TradeBook];

    fn label(self) -> &'static str {
        match self {
            Self::History => "MeroShare · Transaction History",
            Self::Transfers => "MeroShare · Transfer Request (EDIS)",
            Self::Wacc => "MeroShare · My WACC Report",
            Self::Shares => "MeroShare · My Shares",
            Self::TradeBook => "TMS · Trade Book",
        }
    }

    fn required(self) -> &'static [&'static str] {
        match self {
            Self::History => &["scrip", "transaction_date", "credit_quantity", "debit_quantity", "history_description"],
            Self::Transfers => &["settlement_id", "scrip", "quantity", "wacc"],
            Self::Wacc => &["scrip_name", "wacc_rate"],
            Self::Shares => &["scrip", "current_balance"],
            Self::TradeBook => &["symbol", "buy_sell", "trade_qty"],
        }
    }
}

fn norm_header(raw: &str) -> String {
    let mut out = String::new();
    for c in raw.trim().trim_start_matches('\u{feff}').to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    out.trim_matches('_').to_string()
}

fn detect(headers: &[String]) -> Option<FileKind> {
    FileKind::ALL
        .into_iter()
        .find(|kind| kind.required().iter().all(|h| headers.iter().any(|c| c == h)))
}

struct Table {
    kind: FileKind,
    headers: Vec<String>,
    rows: Vec<Vec<String>>,
}

impl Table {
    fn col(&self, name: &str) -> Option<usize> {
        self.headers.iter().position(|h| h == name)
    }

    fn col_where(&self, test: impl Fn(&str) -> bool) -> Option<usize> {
        self.headers.iter().position(|h| test(h))
    }
}

fn cell(row: &[String], idx: Option<usize>) -> &str {
    idx.and_then(|i| row.get(i)).map(|s| s.trim()).unwrap_or("")
}

fn num(raw: &str) -> f64 {
    raw.replace(',', "").trim().parse().unwrap_or(0.0)
}

fn parse_date(raw: &str) -> Option<NaiveDate> {
    let raw = raw.trim();
    let head = raw.get(..10).unwrap_or(raw);
    ["%Y-%m-%d", "%Y/%m/%d", "%d-%m-%Y", "%d/%m/%Y"]
        .iter()
        .find_map(|f| NaiveDate::parse_from_str(head, f).ok())
}

/// NEPSE contract numbers and TMS trade ids start with the trade date as YYYYMMDD.
fn date_from_trade_id(id: &str) -> Option<NaiveDate> {
    let head = id.trim().get(..8)?;
    let date = NaiveDate::parse_from_str(head, "%Y%m%d").ok()?;
    (2000..=2100).contains(&chrono::Datelike::year(&date)).then_some(date)
}

fn read_rows(name: &str, bytes: &[u8]) -> Result<Vec<Vec<String>>, String> {
    let lower = name.to_lowercase();
    if bytes.starts_with(b"PK") || lower.ends_with(".xlsx") || lower.ends_with(".xls") {
        use calamine::{Data, Reader};
        let mut book = calamine::open_workbook_auto_from_rs(std::io::Cursor::new(bytes.to_vec()))
            .map_err(|e| format!("could not open the workbook: {e}"))?;
        let range = book
            .worksheet_range_at(0)
            .ok_or("the workbook has no sheets")?
            .map_err(|e| format!("could not read the first sheet: {e}"))?;
        return Ok(range
            .rows()
            .map(|row| {
                row.iter()
                    .map(|c| match c {
                        Data::Float(f) if f.fract() == 0.0 && f.abs() < 1e15 => format!("{f:.0}"),
                        Data::Float(f) => f.to_string(),
                        Data::Int(i) => i.to_string(),
                        Data::Empty => String::new(),
                        other => other.to_string(),
                    })
                    .collect()
            })
            .collect());
    }
    let mut reader = csv::ReaderBuilder::new().has_headers(false).flexible(true).from_reader(bytes);
    reader
        .records()
        .map(|r| r.map(|rec| rec.iter().map(|s| s.trim().to_string()).collect()).map_err(|e| format!("not a readable CSV: {e}")))
        .collect()
}

/// Read a file and find its header row (within the first few rows, for exports with a title).
fn read_table(name: &str, bytes: &[u8]) -> Result<Table, String> {
    let rows = read_rows(name, bytes)?;
    for (i, row) in rows.iter().enumerate().take(10) {
        let headers: Vec<String> = row.iter().map(|h| norm_header(h)).collect();
        if let Some(kind) = detect(&headers) {
            let rows = rows[i + 1..].iter().filter(|r| r.iter().any(|c| !c.is_empty())).cloned().collect();
            return Ok(Table { kind, headers, rows });
        }
    }
    Err("not recognised as a MeroShare or TMS export".into())
}

#[derive(Clone, Debug)]
struct HistoryRow {
    symbol: String,
    date: NaiveDate,
    credit: f64,
    debit: f64,
    balance: f64,
    description: String,
}

#[derive(Clone, Debug)]
struct Transfer {
    contract: String,
    settlement: String,
    symbol: String,
    quantity: f64,
    wacc: f64,
}

#[derive(Clone, Debug)]
struct Trade {
    id: String,
    symbol: String,
    sell: bool,
    quantity: f64,
    price: f64,
    date: Option<NaiveDate>,
}

#[derive(Default)]
struct Parsed {
    history: Vec<HistoryRow>,
    transfers: Vec<Transfer>,
    wacc: BTreeMap<String, (f64, f64)>,
    shares: BTreeMap<String, f64>,
    trades: Vec<Trade>,
}

fn parse_history(t: &Table) -> Vec<HistoryRow> {
    let (s, d, c, db, b, h) = (
        t.col("scrip"),
        t.col("transaction_date"),
        t.col("credit_quantity"),
        t.col("debit_quantity"),
        t.col("balance_after_transaction"),
        t.col("history_description"),
    );
    let mut rows: Vec<HistoryRow> = t
        .rows
        .iter()
        .filter_map(|r| {
            Some(HistoryRow {
                symbol: Some(sanitize_symbol(cell(r, s))).filter(|x| !x.is_empty())?,
                date: parse_date(cell(r, d))?,
                credit: num(cell(r, c)),
                debit: num(cell(r, db)),
                balance: num(cell(r, b)),
                description: cell(r, h).split_whitespace().collect::<Vec<_>>().join(" ").to_uppercase(),
            })
        })
        .collect();
    // MeroShare lists the newest first; the ledger replays oldest first.
    if rows.first().map(|r| r.date) > rows.last().map(|r| r.date) {
        rows.reverse();
    }
    rows.sort_by_key(|r| r.date);
    rows
}

fn parse(inputs: &[(String, Vec<u8>)], files: &mut Vec<FileReport>) -> Parsed {
    let mut p = Parsed::default();
    let mut seen_history: HashSet<String> = HashSet::new();
    for (name, bytes) in inputs {
        let table = match read_table(name, bytes) {
            Ok(t) => t,
            Err(error) => {
                files.push(FileReport { name: name.clone(), kind: None, label: String::new(), rows: 0, error: Some(error) });
                continue;
            }
        };
        let rows = match table.kind {
            FileKind::History => {
                let mut added = 0;
                for row in parse_history(&table) {
                    let key = format!("{}|{}|{}|{}|{}|{}", row.symbol, row.date, row.credit, row.debit, row.balance, row.description);
                    if seen_history.insert(key) {
                        p.history.push(row);
                        added += 1;
                    }
                }
                added
            }
            FileKind::Transfers => {
                let (c, st, s, q, w, status) = (
                    table.col("contract_number"),
                    table.col("settlement_id"),
                    table.col("scrip"),
                    table.col("quantity"),
                    table.col("wacc"),
                    table.col("status"),
                );
                let before = p.transfers.len();
                for r in &table.rows {
                    let state = cell(r, status).to_uppercase();
                    if !state.is_empty() && state != "SETTLED" {
                        continue;
                    }
                    let symbol = sanitize_symbol(cell(r, s));
                    if symbol.is_empty() {
                        continue;
                    }
                    p.transfers.push(Transfer {
                        contract: cell(r, c).to_string(),
                        settlement: cell(r, st).to_string(),
                        symbol,
                        quantity: num(cell(r, q)),
                        wacc: num(cell(r, w)),
                    });
                }
                p.transfers.len() - before
            }
            FileKind::Wacc => {
                let (s, q, w) = (table.col("scrip_name"), table.col("wacc_calculated_quantity"), table.col("wacc_rate"));
                let before = p.wacc.len();
                for r in &table.rows {
                    let symbol = sanitize_symbol(cell(r, s));
                    let rate = num(cell(r, w));
                    if !symbol.is_empty() && rate > 0.0 {
                        p.wacc.insert(symbol, (num(cell(r, q)), rate));
                    }
                }
                p.wacc.len() - before
            }
            FileKind::Shares => {
                let (s, b) = (table.col("scrip"), table.col("current_balance"));
                let before = p.shares.len();
                for r in &table.rows {
                    let symbol = sanitize_symbol(cell(r, s));
                    // Skips the "Total :" footer too.
                    if !symbol.is_empty() && symbol != "TOTAL" {
                        p.shares.insert(symbol, num(cell(r, b)));
                    }
                }
                p.shares.len() - before
            }
            FileKind::TradeBook => {
                let (s, side, q) = (table.col("symbol"), table.col("buy_sell"), table.col("trade_qty"));
                let price = table.col_where(|h| h.starts_with("price") || h == "rate");
                let id = table.col_where(|h| h.contains("trade_id") || h.contains("contract"));
                let date = table.col_where(|h| h.contains("date"));
                let before = p.trades.len();
                for r in &table.rows {
                    let symbol = sanitize_symbol(cell(r, s));
                    let qty = num(cell(r, q));
                    let rate = num(cell(r, price));
                    let side = cell(r, side).to_lowercase();
                    if symbol.is_empty() || qty <= 0.0 || rate <= 0.0 || !(side.starts_with('b') || side.starts_with('s')) {
                        continue;
                    }
                    let trade_id = cell(r, id).to_string();
                    p.trades.push(Trade {
                        date: parse_date(cell(r, date)).or_else(|| date_from_trade_id(&trade_id)),
                        id: trade_id,
                        symbol,
                        sell: side.starts_with('s'),
                        quantity: qty,
                        price: rate,
                    });
                }
                p.trades.len() - before
            }
        };
        files.push(FileReport { name: name.clone(), kind: Some(table.kind), label: table.kind.label().into(), rows, error: None });
    }
    p
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Buy,
    Sell,
    Bonus,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PriceFrom {
    Tms,
    Ipo,
    Rights,
    Wacc,
    Cost,
}

impl PriceFrom {
    fn label(self) -> &'static str {
        match self {
            Self::Tms => "TMS",
            Self::Ipo => "IPO",
            Self::Rights => "rights",
            Self::Wacc => "WACC",
            Self::Cost => "at cost",
        }
    }
}

#[derive(Clone, Debug)]
struct Event {
    date: NaiveDate,
    symbol: String,
    kind: Kind,
    quantity: f64,
    price: Option<f64>,
    from: Option<PriceFrom>,
    acquisition: &'static str,
    settlement: Option<String>,
    /// Cost basis MeroShare recorded for a sale (Transfer Request WACC).
    sale_wacc: Option<f64>,
}

enum Step {
    Event(Event),
    Rename { from: String, to: String, ratio: f64 },
}

fn settlement_id(description: &str) -> Option<String> {
    description.split_whitespace().find_map(|w| w.strip_prefix("SET:")).map(str::to_string)
}

/// A corporate action that swaps one ISIN for another (merger, fully-paid conversion)
/// shows up as a same-day debit and credit with the same reference number.
fn swap_key(row: &HistoryRow) -> Option<(NaiveDate, String)> {
    let d = &row.description;
    let swap = d.starts_with("CA-MERGER") || (d.starts_with("CA-REARRANGEMENT") && !d.contains(" PUR "));
    if !swap {
        return None;
    }
    Some((row.date, d.split_whitespace().nth(1).unwrap_or("").to_string()))
}

fn steps_from_history(history: &[HistoryRow], wacc: &BTreeMap<String, (f64, f64)>, warnings: &mut Vec<String>) -> Vec<Step> {
    let mut pairs: HashMap<(NaiveDate, String), (Vec<usize>, Vec<usize>)> = HashMap::new();
    for (i, row) in history.iter().enumerate() {
        if let Some(key) = swap_key(row) {
            let entry = pairs.entry(key).or_default();
            if row.debit > 0.0 { entry.0.push(i) } else { entry.1.push(i) }
        }
    }
    let mut renamed: HashSet<usize> = HashSet::new();
    let mut rename_at: HashMap<usize, (String, String, f64)> = HashMap::new();
    for (debits, credits) in pairs.values() {
        if let ([d], [c]) = (debits.as_slice(), credits.as_slice()) {
            let (old, new) = (&history[*d], &history[*c]);
            if old.debit > 0.0 && new.credit > 0.0 && old.symbol != new.symbol {
                renamed.insert(*d);
                renamed.insert(*c);
                rename_at.insert((*d).max(*c), (old.symbol.clone(), new.symbol.clone(), new.credit / old.debit));
            }
        }
    }

    // A fund's units list around Rs 10, so its IPO price is 10, not 100.
    let renames: HashMap<String, String> = rename_at.values().map(|(f, t, _)| (f.clone(), t.clone())).collect();
    let final_symbol = |symbol: &str| {
        let mut s = symbol.to_string();
        for _ in 0..10 {
            match renames.get(&s) {
                Some(next) => s = next.clone(),
                None => break,
            }
        }
        s
    };
    let ipo_price = |symbol: &str| match wacc.get(&final_symbol(symbol)) {
        Some((_, rate)) if *rate <= 20.0 => 10.0,
        _ => 100.0,
    };

    let mut unknown_types = 0;
    let mut steps = Vec::new();
    for (i, row) in history.iter().enumerate() {
        if let Some((from, to, ratio)) = rename_at.get(&i) {
            steps.push(Step::Rename { from: from.clone(), to: to.clone(), ratio: *ratio });
        }
        if renamed.contains(&i) {
            continue;
        }
        let d = row.description.as_str();
        let credit = row.credit > 0.0;
        let quantity = if credit { row.credit } else { row.debit };
        if quantity <= 0.0 {
            continue;
        }
        let event = |kind, price: Option<f64>, from, acquisition| Event {
            date: row.date,
            symbol: row.symbol.clone(),
            kind,
            quantity,
            price,
            from,
            acquisition,
            settlement: settlement_id(d),
            sale_wacc: None,
        };
        let e = if !credit {
            if !d.starts_with("ON-DR") {
                unknown_types += 1;
            }
            event(Kind::Sell, None, None, "secondary")
        } else if d.starts_with("ON-CR") {
            event(Kind::Buy, None, None, "secondary")
        } else if d.starts_with("CA-BONUS") {
            event(Kind::Bonus, Some(0.0), None, "secondary")
        } else if d.starts_with("CA-RIGHTS") {
            event(Kind::Buy, Some(100.0), Some(PriceFrom::Rights), "right")
        } else if d.contains("FPO") || d.contains("FURTHER PUBLIC") {
            // Further offerings are often at a premium; price them from the WACC.
            event(Kind::Buy, None, None, "ipo")
        } else if d.contains("PUBLIC OFFERING") || d.contains("IPO") {
            event(Kind::Buy, Some(ipo_price(&row.symbol)), Some(PriceFrom::Ipo), "ipo")
        } else {
            // Fund SIP units ("CA-Rearrangement … PUR"), and anything unfamiliar.
            if !d.starts_with("CA-REARRANGEMENT") {
                unknown_types += 1;
            }
            event(Kind::Buy, None, None, "secondary")
        };
        steps.push(Step::Event(e));
    }
    if unknown_types > 0 {
        warnings.push(format!(
            "{unknown_types} history {} had an unfamiliar description; credits were treated as purchases and debits as sales.",
            if unknown_types == 1 { "row" } else { "rows" }
        ));
    }
    steps
}

/// Attach TMS prices (and, for sales, the MeroShare cost of the shares sold).
fn match_prices(steps: &mut [Step], transfers: &[Transfer], trades: &[Trade], warnings: &mut Vec<String>) {
    let mut used_trade = vec![false; trades.len()];
    let mut used_transfer = vec![false; transfers.len()];
    let by_id: HashMap<&str, usize> = trades.iter().enumerate().filter(|(_, t)| !t.id.is_empty()).map(|(i, t)| (t.id.as_str(), i)).collect();

    for step in steps.iter_mut() {
        let Step::Event(e) = step else { continue };
        if e.kind != Kind::Sell {
            continue;
        }
        let Some(settlement) = e.settlement.as_deref() else { continue };
        let Some(ti) = transfers.iter().enumerate().position(|(i, t)| {
            !used_transfer[i] && t.settlement == settlement && t.symbol == e.symbol && (t.quantity - e.quantity).abs() < 1e-6
        }) else {
            continue;
        };
        used_transfer[ti] = true;
        if transfers[ti].wacc > 0.0 {
            e.sale_wacc = Some(transfers[ti].wacc);
        }
        if let Some(&i) = by_id.get(transfers[ti].contract.as_str()) {
            if !used_trade[i] && trades[i].sell && trades[i].symbol == e.symbol {
                used_trade[i] = true;
                e.price = Some(trades[i].price);
                e.from = Some(PriceFrom::Tms);
            }
        }
    }

    for step in steps.iter_mut() {
        let Step::Event(e) = step else { continue };
        if e.price.is_some() || e.kind == Kind::Bonus || e.settlement.is_none() {
            continue;
        }
        let sell = e.kind == Kind::Sell;
        let candidates: Vec<usize> = (0..trades.len())
            .filter(|&i| {
                let t = &trades[i];
                let lag = t.date.map(|d| (e.date - d).num_days());
                !used_trade[i] && t.symbol == e.symbol && t.sell == sell && lag.is_some_and(|l| (0..=SETTLEMENT_DAYS).contains(&l))
            })
            .collect();
        // One trade of the same size, closest to the settlement first.
        let single = candidates
            .iter()
            .copied()
            .filter(|&i| (trades[i].quantity - e.quantity).abs() < 1e-6)
            .max_by_key(|&i| trades[i].date);
        let chosen: Vec<usize> = match single {
            Some(i) => vec![i],
            None => {
                // Several fills on one day that settled together.
                let mut by_day: BTreeMap<NaiveDate, Vec<usize>> = BTreeMap::new();
                for &i in &candidates {
                    by_day.entry(trades[i].date.unwrap_or(e.date)).or_default().push(i);
                }
                by_day
                    .into_values()
                    .rev()
                    .find(|fills| (fills.iter().map(|&i| trades[i].quantity).sum::<f64>() - e.quantity).abs() < 1e-6)
                    .unwrap_or_default()
            }
        };
        if chosen.is_empty() {
            continue;
        }
        let value: f64 = chosen.iter().map(|&i| trades[i].quantity * trades[i].price).sum();
        for &i in &chosen {
            used_trade[i] = true;
        }
        e.price = Some(value / e.quantity);
        e.from = Some(PriceFrom::Tms);
    }

    let unmatched = used_trade.iter().filter(|u| !**u).count();
    if !trades.is_empty() && unmatched == trades.len() {
        warnings.push(format!(
            "None of the {} TMS trades match the MeroShare history. Is the trade book from the same account?",
            trades.len()
        ));
    } else if unmatched > 0 {
        warnings.push(format!("{unmatched} TMS {} had no matching entry in the MeroShare history and were ignored.", if unmatched == 1 { "trade" } else { "trades" }));
    }
}

/// Apply renames so every lot carries the symbol it is held under today.
fn resolve_renames(steps: Vec<Step>) -> Vec<Event> {
    let mut events: Vec<Event> = Vec::new();
    for step in steps {
        match step {
            Step::Event(e) => events.push(e),
            Step::Rename { from, to, ratio } => {
                for e in events.iter_mut().filter(|e| e.symbol == from) {
                    e.symbol = to.clone();
                    e.quantity *= ratio;
                    e.price = e.price.map(|p| p / ratio);
                }
            }
        }
    }
    events
}

struct Replay {
    quantity: f64,
    cost: f64,
    /// Average cost just before each sale, by event index.
    sale_avg: Vec<(usize, f64)>,
}

/// Weighted-average replay of one symbol, the same rules as `derive_holdings`, with
/// `unknown` standing in for lots that have no price yet.
fn replay(events: &[Event], symbol: &str, unknown: f64) -> Replay {
    let (mut quantity, mut cost) = (0.0_f64, 0.0_f64);
    let mut sale_avg = Vec::new();
    for (i, e) in events.iter().enumerate().filter(|(_, e)| e.symbol == symbol) {
        match e.kind {
            Kind::Buy => {
                quantity += e.quantity;
                cost += e.quantity * e.price.unwrap_or(unknown);
            }
            Kind::Bonus => quantity += e.quantity,
            Kind::Sell => {
                let avg = if quantity > 0.0 { cost / quantity } else { 0.0 };
                sale_avg.push((i, avg));
                let q = e.quantity.min(quantity);
                quantity -= q;
                cost -= q * avg;
                if quantity < 1e-9 {
                    quantity = 0.0;
                    cost = 0.0;
                }
            }
        }
    }
    Replay { quantity, cost, sale_avg }
}

/// Price each symbol's unpriced lots so its average matches what MeroShare recorded:
/// the WACC of a scrip still held, or the cost of the last sale of one sold out. The
/// replayed cost is affine in the unknown price, so two replays pin it down.
fn calibrate(events: &mut [Event], wacc: &BTreeMap<String, (f64, f64)>, warnings: &mut Vec<String>) -> Vec<String> {
    let symbols: BTreeSet<String> = events
        .iter()
        .filter(|e| e.kind == Kind::Buy && e.price.is_none())
        .map(|e| e.symbol.clone())
        .collect();
    let mut unpriced_held = Vec::new();
    let mut unpriced_sold = Vec::new();
    let mut clamped = Vec::new();
    for symbol in symbols {
        let (r0, r1) = (replay(events, &symbol, 0.0), replay(events, &symbol, 1.0));
        let solve = |target: f64, at0: f64, at1: f64| (at1 - at0).abs() > 1e-9 && target > 0.0;
        let price = if r0.quantity > 0.0 {
            wacc.get(&symbol)
                .map(|(_, rate)| rate * r0.quantity)
                .filter(|&t| solve(t, r0.cost, r1.cost))
                .map(|t| (t - r0.cost) / (r1.cost - r0.cost))
        } else {
            // The last sale whose cost depends on the unknown price (a sale of bonus
            // shares alone doesn't).
            let sales = || r0.sale_avg.iter().zip(&r1.sale_avg).rev().map(|((i, a0), (_, a1))| (*i, *a0, *a1));
            let last_sale_wacc = sales().find_map(|(i, a0, a1)| events[i].sale_wacc.map(|w| (w, a0, a1)).filter(|(w, a0, a1)| solve(*w, *a0, *a1)));
            let fallback = || {
                let rate = wacc.get(&symbol)?.1;
                sales().map(|(_, a0, a1)| (rate, a0, a1)).find(|(w, a0, a1)| solve(*w, *a0, *a1))
            };
            last_sale_wacc.or_else(fallback).map(|(w, a0, a1)| (w - a0) / (a1 - a0))
        };
        let price = match price {
            Some(p) if p < 0.0 => {
                clamped.push(symbol.clone());
                0.0
            }
            Some(p) => p,
            None if r0.quantity > 0.0 => {
                unpriced_held.push(symbol);
                continue;
            }
            None => {
                unpriced_sold.push(symbol.clone());
                0.0
            }
        };
        for e in events.iter_mut().filter(|e| e.symbol == symbol && e.kind == Kind::Buy && e.price.is_none()) {
            e.price = Some(price);
            e.from = Some(PriceFrom::Wacc);
            if e.acquisition == "secondary" {
                e.acquisition = "wacc";
            }
        }
    }
    if !clamped.is_empty() {
        warnings.push(format!(
            "The MeroShare WACC is below the known purchase prices for {}; their other lots were set to 0.",
            clamped.join(", ")
        ));
    }
    if !unpriced_sold.is_empty() {
        warnings.push(format!(
            "No cost found for {} (already sold), so their purchases are recorded at 0.",
            unpriced_sold.join(", ")
        ));
    }
    unpriced_held
}

#[derive(Serialize)]
pub struct FileReport {
    name: String,
    kind: Option<FileKind>,
    label: String,
    rows: usize,
    error: Option<String>,
}

#[derive(Serialize)]
pub struct Missing {
    label: &'static str,
    why: &'static str,
    optional: bool,
}

#[derive(Serialize)]
pub struct HoldingPreview {
    symbol: String,
    quantity: f64,
    avg_cost: f64,
    cost_from: Vec<&'static str>,
}

#[derive(Serialize, Default)]
pub struct Outcome {
    files: Vec<FileReport>,
    #[serde(skip)]
    transactions: Vec<Transaction>,
    transaction_count: usize,
    first_date: Option<String>,
    last_date: Option<String>,
    holdings: Vec<HoldingPreview>,
    warnings: Vec<String>,
    missing: Vec<Missing>,
    /// Why the result can't be saved, if it can't.
    blocked: Option<String>,
}

fn round4(x: f64) -> f64 {
    (x * 10_000.0).round() / 10_000.0
}

fn to_transaction(e: &Event, dated: bool) -> Transaction {
    Transaction {
        kind: match e.kind {
            Kind::Buy => "buy",
            Kind::Sell => "sell",
            Kind::Bonus => "bonus",
        }
        .to_string(),
        symbol: e.symbol.clone(),
        quantity: e.quantity,
        price: round4(e.price.unwrap_or(0.0)),
        date: if dated { e.date.format("%Y-%m-%d").to_string() } else { String::new() },
        acquisition_type: e.acquisition.to_string(),
        include_dp_charge: None,
    }
}

pub fn build(inputs: &[(String, Vec<u8>)]) -> Outcome {
    let mut out = Outcome::default();
    let p = parse(inputs, &mut out.files);
    let has = |k: FileKind| out.files.iter().any(|f| f.kind == Some(k));
    let (has_history, has_wacc, has_trades) = (has(FileKind::History), has(FileKind::Wacc), has(FileKind::TradeBook));
    let mut warnings = Vec::new();

    let events: Vec<Event> = if has_history {
        let mut steps = steps_from_history(&p.history, &p.wacc, &mut warnings);
        match_prices(&mut steps, &p.transfers, &p.trades, &mut warnings);
        let mut events = resolve_renames(steps);
        let unpriced = calibrate(&mut events, &p.wacc, &mut warnings);
        if !unpriced.is_empty() {
            out.blocked = Some(format!(
                "No price for some purchases of {}. Add My WACC Report from MeroShare (or the TMS trade book) to price them.",
                unpriced.join(", ")
            ));
        }
        events
    } else if !p.trades.is_empty() {
        warnings.push(
            "Built from the TMS trade book alone: IPO, rights and bonus shares, and trades through other brokers, are missing. Add MeroShare's Transaction History for the full picture.".into(),
        );
        let mut trades = p.trades.clone();
        trades.sort_by_key(|t| t.date);
        if trades.iter().any(|t| t.date.is_none()) {
            out.blocked = Some("Some TMS trades have no date (the trade id should start with YYYYMMDD).".into());
        }
        trades
            .iter()
            .map(|t| Event {
                date: t.date.unwrap_or_default(),
                symbol: t.symbol.clone(),
                kind: if t.sell { Kind::Sell } else { Kind::Buy },
                quantity: t.quantity,
                price: Some(t.price),
                from: Some(PriceFrom::Tms),
                acquisition: "secondary",
                settlement: None,
                sale_wacc: None,
            })
            .collect()
    } else {
        // Current snapshot only: one undated lot per scrip at its WACC.
        let held: Vec<(String, f64)> = if p.shares.is_empty() {
            p.wacc.iter().map(|(s, (q, _))| (s.clone(), *q)).collect()
        } else {
            p.shares.iter().map(|(s, q)| (s.clone(), *q)).collect()
        };
        let no_cost: Vec<&str> = held.iter().filter(|(s, q)| *q > 0.0 && !p.wacc.contains_key(s)).map(|(s, _)| s.as_str()).collect();
        if held.is_empty() {
            out.blocked = Some("None of the files could be read as a MeroShare or TMS export.".into());
        } else if !no_cost.is_empty() {
            out.blocked = Some(format!("No cost for {}. Add My WACC Report from MeroShare.", no_cost.join(", ")));
        } else {
            warnings.push(
                "Without Transaction History there are no purchase dates, so holding periods (and the capital-gains rate) can't be worked out.".into(),
            );
        }
        let date = NaiveDate::default();
        held.into_iter()
            .filter(|(_, q)| *q > 0.0)
            .map(|(symbol, quantity)| Event {
                date,
                price: p.wacc.get(&symbol).map(|(_, rate)| *rate),
                symbol,
                kind: Kind::Buy,
                quantity,
                from: Some(PriceFrom::Wacc),
                acquisition: "wacc",
                settlement: None,
                sale_wacc: None,
            })
            .collect()
    };
    let dated = has_history || !p.trades.is_empty();

    // Sales without a TMS price are recorded at the average cost of the day.
    let mut events = events;
    let symbols: BTreeSet<String> = events.iter().map(|e| e.symbol.clone()).collect();
    let mut at_cost = 0;
    for symbol in &symbols {
        for (i, avg) in replay(&events, symbol, 0.0).sale_avg {
            if events[i].price.is_none() {
                events[i].price = Some(avg);
                events[i].from = Some(PriceFrom::Cost);
                at_cost += 1;
            }
        }
    }
    if at_cost > 0 {
        warnings.push(format!(
            "{at_cost} {} no sale price (only the TMS trade book has them), so they're recorded at cost and show no realized profit.",
            if at_cost == 1 { "sale has" } else { "sales have" }
        ));
    }

    out.transactions = events.iter().map(|e| to_transaction(e, dated)).collect();
    out.transaction_count = out.transactions.len();
    if dated {
        out.first_date = events.first().map(|e| e.date.to_string());
        out.last_date = events.last().map(|e| e.date.to_string());
    }

    let mut sources: HashMap<&str, BTreeSet<PriceFrom>> = HashMap::new();
    for e in events.iter().filter(|e| e.kind == Kind::Buy) {
        if let Some(from) = e.from {
            sources.entry(e.symbol.as_str()).or_default().insert(from);
        }
    }
    out.holdings = derive_holdings(&out.transactions)
        .into_iter()
        .map(|h| HoldingPreview {
            cost_from: sources.get(h.symbol.as_str()).map(|s| s.iter().map(|f| f.label()).collect()).unwrap_or_default(),
            avg_cost: round4(h.purchase_price),
            quantity: h.quantity,
            symbol: h.symbol,
        })
        .collect();

    // Cross-check the result against what MeroShare says is held today.
    let derived: BTreeMap<&str, f64> = out.holdings.iter().map(|h| (h.symbol.as_str(), h.quantity)).collect();
    let mut expected: BTreeMap<String, f64> = BTreeMap::new();
    if has_history {
        let mut last: BTreeMap<&str, f64> = BTreeMap::new();
        for row in &p.history {
            last.insert(&row.symbol, row.balance);
        }
        expected.extend(last.into_iter().filter(|(_, b)| *b > 0.0).map(|(s, b)| (s.to_string(), b)));
    }
    expected.extend(p.shares.iter().filter(|(_, q)| **q > 0.0).map(|(s, q)| (s.clone(), *q)));
    let mismatched: Vec<String> = expected
        .iter()
        .filter(|(s, q)| (derived.get(s.as_str()).copied().unwrap_or(0.0) - **q).abs() > 1e-6)
        .map(|(s, q)| format!("{s} ({} vs {q})", derived.get(s.as_str()).copied().unwrap_or(0.0)))
        .collect();
    if !mismatched.is_empty() && dated {
        warnings.push(format!("Quantities differ from MeroShare's balance for: {}.", mismatched.join(", ")));
    }
    let lagging: Vec<String> = out
        .holdings
        .iter()
        .filter_map(|h| {
            let (q, _) = p.wacc.get(&h.symbol)?;
            ((q - h.quantity).abs() > 1e-6 && *q > 0.0).then(|| format!("{} ({q} vs {})", h.symbol, h.quantity))
        })
        .collect();
    if !lagging.is_empty() && has_history {
        warnings.push(format!(
            "My WACC Report's quantity is out of date for {}; only its rate was used.",
            lagging.join(", ")
        ));
    }

    if !has_history {
        out.missing.push(Missing {
            label: "Transaction History (MeroShare)",
            why: "purchase dates and every buy, sale, bonus, IPO and rights share",
            optional: false,
        });
    }
    if !has_wacc && (has_history || !has_trades) {
        out.missing.push(Missing {
            label: "My WACC Report (MeroShare)",
            why: "the cost of purchases the other files don't price",
            optional: has_history && out.blocked.is_none(),
        });
    }
    if !has_trades {
        out.missing.push(Missing {
            label: "Trade Book (TMS)",
            why: "real buy and sale prices, for realized profit",
            optional: true,
        });
    }
    if out.transactions.is_empty() && out.blocked.is_none() {
        out.blocked = Some("Nothing to import from these files.".into());
    }
    out.warnings = warnings;
    out
}

async fn read_files(mut multipart: Multipart) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut files = Vec::new();
    while let Some(field) = multipart.next_field().await.map_err(|e| format!("upload failed: {e}"))? {
        let name = field.file_name().unwrap_or("file").to_string();
        let bytes = field.bytes().await.map_err(|e| format!("upload failed: {e}"))?;
        if bytes.is_empty() {
            continue;
        }
        files.push((name, bytes.to_vec()));
        if files.len() > MAX_FILES {
            return Err(format!("Up to {MAX_FILES} files at a time."));
        }
    }
    if files.is_empty() {
        return Err("Choose at least one file.".into());
    }
    Ok(files)
}

fn bad_request(error: String) -> Response {
    (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": error }))).into_response()
}

pub async fn import_preview_handler(Uid(_uid): Uid, multipart: Multipart) -> Response {
    match read_files(multipart).await {
        Ok(files) => Json(build(&files)).into_response(),
        Err(error) => bad_request(error),
    }
}

/// Replace the ledger with the one built from the files. Cash is left alone, as with
/// the CSV imports: this reconciles records, it doesn't replay trades.
pub async fn import_apply_handler(State(state): State<AppState>, Uid(uid): Uid, multipart: Multipart) -> Response {
    let files = match read_files(multipart).await {
        Ok(files) => files,
        Err(error) => return bad_request(error),
    };
    let outcome = build(&files);
    if let Some(reason) = outcome.blocked.clone() {
        return bad_request(reason);
    }
    invalidate_portfolio_cache(&state.database_pool, uid).await;
    match save_transactions(&state.database_pool, uid, &outcome.transactions).await {
        Ok(()) => Json(json!({
            "ok": true,
            "count": outcome.transaction_count,
            "positions": outcome.holdings.len(),
        }))
        .into_response(),
        Err(e) => {
            tracing::error!("broker import save failed: {e}");
            (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({ "ok": false, "error": "could not save the portfolio" }))).into_response()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HISTORY: &str = "\"S.N\",\"Scrip\",\"Transaction Date\",\"Credit Quantity\",\"Debit Quantity\",\"Balance After Transaction\",\"History Description\"
\"1\",\"AAA\",\"2026-03-05\",\"-\",\"20\",\"110.0\",\"ON-DR TD:3 TX:3 1301 SET:S3\"
\"2\",\"AAA\",\"2026-02-01\",\"30\",\"-\",\"130.0\",\"CA-Bonus                  00010270 Cr Current Balance       \"
\"3\",\"NEWCO\",\"2025-06-01\",\"10\",\"-\",\"10.0\",\"CA-Merger                 00007990 Cr Current Balance       \"
\"4\",\"OLDCO\",\"2025-06-01\",\"-\",\"10\",\"0.0\",\"CA-Merger                 00007990 Db Current Balance       \"
\"5\",\"AAA\",\"2025-03-03\",\"100\",\"-\",\"100.0\",\"ON-CR TD:1 TX:1 1301 SET:S1\"
\"6\",\"OLDCO\",\"2024-01-10\",\"10\",\"-\",\"10.0\",\"INITIAL PUBLIC OFFERING   00000115 OLDCOIPO-2080 CREDIT\"
\"7\",\"FUND\",\"2024-01-05\",\"500\",\"-\",\"500.0\",\"CA-Rearrangement          00009000   PUR 05-01-2024 CREDIT  \"
";
    const WACC: &str = "\"S.N\",\"Demat\",\"Scrip Name\",\"WACC Calculated Quantity\",\"WACC Rate\",\"Total Cost of Capital\",\"Last Modification Date\"
\"1\",\"1301000000000001\",\"AAA\",\"110\",\"400.0\",\"44000\",\"2026-03-05 10:00:00\"
\"2\",\"1301000000000001\",\"NEWCO\",\"10\",\"100.0\",\"1000\",\"2025-06-01 10:00:00\"
\"3\",\"1301000000000001\",\"FUND\",\"500\",\"10.2\",\"5100\",\"2024-01-05 10:00:00\"
";
    const TRANSFERS: &str = "\"S.N\",\"Contract Number\",\"Settlement Id\",\"Settlement Date\",\"Scrip\",\"CM ID\",\"Client Code\",\"Quantity\",\"LT Quantity\",\"ST Quantity\",\"Merger Quantity\",\"Request Date Time\",\"Status\",\"WACC\",\"Status Description\"
\"1\",\"2026030301000001\",\"S3\",\"2026/03/05\",\"AAA\",\"53\",\"99\",\"20.0\",\"0\",\"20\",\"0\",\"2026-03-03\",\"SETTLED\",\"400.0\",\"Settled\"
";
    const TMS: &str = "CLIENT,CLIENT NAME,SYMBOL,EXCHANGE TRADE ID,BUY/SELL,TRADE QTY,PRICE(NPR),Value(NPR)
99,Someone,AAA,2025022801000009,Buy,60,500,30000
99,Someone,AAA,2025022801000010,Buy,40,530,21200
99,Someone,AAA,2026030301000001,Sell,20,610,12200
";

    fn files(list: &[(&str, &str)]) -> Vec<(String, Vec<u8>)> {
        list.iter().map(|(n, c)| (n.to_string(), c.as_bytes().to_vec())).collect()
    }

    fn holding<'a>(o: &'a Outcome, s: &str) -> &'a HoldingPreview {
        o.holdings.iter().find(|h| h.symbol == s).unwrap_or_else(|| panic!("no holding {s}"))
    }

    #[test]
    fn detects_every_kind_by_header() {
        for (content, kind) in [
            (HISTORY, FileKind::History),
            (WACC, FileKind::Wacc),
            (TRANSFERS, FileKind::Transfers),
            (TMS, FileKind::TradeBook),
            ("\"S.N\",\"Scrip\",\"Current Balance\",\"Last Closing Price\"\n\"1\",\"AAA\",\"110\",\"450\"\n", FileKind::Shares),
        ] {
            assert_eq!(read_table("x.csv", content.as_bytes()).map(|t| t.kind).ok(), Some(kind));
        }
        assert!(read_table("x.csv", b"a,b\n1,2\n").is_err());
    }

    #[test]
    fn history_and_wacc_rebuild_holdings_at_the_wacc() {
        let o = build(&files(&[("h.csv", HISTORY), ("w.csv", WACC)]));
        assert!(o.blocked.is_none(), "{:?}", o.blocked);
        let aaa = holding(&o, "AAA");
        assert_eq!(aaa.quantity, 110.0);
        assert!((aaa.avg_cost - 400.0).abs() < 0.01, "{}", aaa.avg_cost);
        let fund = holding(&o, "FUND");
        assert!((fund.avg_cost - 10.2).abs() < 0.01);
        // The merger keeps the IPO lot's date and price under the new symbol.
        let newco: Vec<&Transaction> = o.transactions.iter().filter(|t| t.symbol == "NEWCO").collect();
        assert_eq!(newco.len(), 1);
        assert_eq!((newco[0].date.as_str(), newco[0].price, newco[0].acquisition_type.as_str()), ("2024-01-10", 100.0, "ipo"));
        assert!(!o.transactions.iter().any(|t| t.symbol == "OLDCO"));
        assert!(o.warnings.iter().any(|w| w.contains("recorded at cost")));
        assert!(o.transactions.iter().all(|t| !t.date.is_empty()));
    }

    #[test]
    fn tms_prices_buys_and_sales() {
        let o = build(&files(&[("h.csv", HISTORY), ("w.csv", WACC), ("t.csv", TRANSFERS), ("tms.csv", TMS)]));
        assert!(o.blocked.is_none(), "{:?}", o.blocked);
        let buy = o.transactions.iter().find(|t| t.symbol == "AAA" && t.kind == "buy").unwrap();
        assert!((buy.price - 512.0).abs() < 1e-9, "two fills averaged: {}", buy.price);
        let sell = o.transactions.iter().find(|t| t.kind == "sell").unwrap();
        assert_eq!(sell.price, 610.0);
        assert!(!o.warnings.iter().any(|w| w.contains("TMS trade")), "{:?}", o.warnings);
    }

    #[test]
    fn unmatched_trade_book_is_flagged() {
        let other = TMS.replace("AAA", "ZZZ");
        let o = build(&files(&[("h.csv", HISTORY), ("w.csv", WACC), ("tms.csv", &other)]));
        assert!(o.warnings.iter().any(|w| w.contains("same account")), "{:?}", o.warnings);
    }

    #[test]
    fn history_without_prices_is_blocked() {
        let o = build(&files(&[("h.csv", HISTORY)]));
        let reason = o.blocked.expect("blocked");
        assert!(reason.contains("AAA") && reason.contains("WACC"), "{reason}");
    }

    #[test]
    fn wacc_alone_gives_an_undated_snapshot() {
        let o = build(&files(&[("w.csv", WACC)]));
        assert!(o.blocked.is_none());
        assert_eq!(o.holdings.len(), 3);
        assert!(o.transactions.iter().all(|t| t.date.is_empty() && t.acquisition_type == "wacc"));
        assert!(o.missing.iter().any(|m| m.label.starts_with("Transaction History")));
    }

    #[test]
    fn trade_ids_carry_the_trade_date() {
        assert_eq!(date_from_trade_id("2026012703018650"), NaiveDate::from_ymd_opt(2026, 1, 27));
        assert_eq!(date_from_trade_id("12345"), None);
    }

    /// Run against real exports: BROKER_IMPORT_SAMPLES=/path/to/dir cargo test -- --ignored
    #[test]
    #[ignore]
    fn real_exports_match_meroshare() {
        let Ok(dir) = std::env::var("BROKER_IMPORT_SAMPLES") else { return };
        let inputs: Vec<(String, Vec<u8>)> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| (e.file_name().to_string_lossy().to_string(), std::fs::read(e.path()).unwrap()))
            .collect();
        let o = build(&inputs);
        for w in &o.warnings {
            println!("warning: {w}");
        }
        assert!(o.blocked.is_none(), "{:?}", o.blocked);
        assert!(!o.warnings.iter().any(|w| w.starts_with("Quantities differ")));
        let p = parse(&inputs, &mut Vec::new());
        for h in &o.holdings {
            if let Some((_, rate)) = p.wacc.get(&h.symbol) {
                println!("{:10} {:>8} avg {:>10.4} wacc {:>10.4} {:?}", h.symbol, h.quantity, h.avg_cost, rate, h.cost_from);
                if !h.cost_from.contains(&"TMS") {
                    assert!((h.avg_cost - rate).abs() < 0.01, "{} {} vs {}", h.symbol, h.avg_cost, rate);
                }
            }
        }
    }
}
