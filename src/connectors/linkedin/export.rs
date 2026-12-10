//! LinkedIn's creator analytics export (XLSX), read into a neutral [`Imported`] value (design §7).
//! Sheets are found by name and columns by their header text, never by position.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::{Value, json};

use crate::analytics::xlsx::{Rows, Workbook};
use crate::analytics::{AccountDay, Numbers};
use crate::connectors::{ConnectorError, Imported, ImportedPost};

const DISCOVERY: &str = "DISCOVERY";
const ENGAGEMENT: &str = "ENGAGEMENT";
const RECENT: &str = "MOST RECENT POSTS";
const TOP: &str = "TOP POSTS";
const FOLLOWERS: &str = "FOLLOWERS";
/// The sheets an export is recognised by; the demographics sheets are never read.
const EXPECTED: [&str; 5] = [DISCOVERY, ENGAGEMENT, RECENT, TOP, FOLLOWERS];

pub fn read(path: &Path) -> Result<Imported, ConnectorError> {
    let mut wb = Workbook::open(path).map_err(|e| unreadable(&e))?;
    let names = wb.sheet_names();
    let has = |s: &str| names.iter().any(|n| n.trim().eq_ignore_ascii_case(s));
    if !EXPECTED.iter().any(|s| has(s)) {
        return Err(unreadable(&format!(
            "this is not LinkedIn's creator analytics export: it has none of the sheets {}",
            EXPECTED.join(", ")
        )));
    }
    let mut out = Imported::default();
    let mut sheet = |name: &str| wb.sheet(name).map_err(|e| unreadable(&format!("the sheet {name}: {e}")));

    if let Some(rows) = sheet(DISCOVERY)? {
        let period = rows.first().and_then(|r| r.get(1)).and_then(|c| c.as_deref()).unwrap_or("");
        if let Some((from, to)) = period.split_once('-') {
            out.period_from = date(from).map(day);
            out.period_to = date(to).map(day);
        }
    }

    let mut days: BTreeMap<String, AccountDay> = BTreeMap::new();
    if let Some(rows) = sheet(ENGAGEMENT)? {
        read_days(&rows, ENGAGEMENT, &mut days, &mut out.skipped, |d, header, v| match header {
            "impressions" => d.views = Some(v),
            "engagements" => d.engagements = Some(v),
            _ => {}
        });
    }
    if let Some(rows) = sheet(FOLLOWERS)? {
        read_days(&rows, FOLLOWERS, &mut days, &mut out.skipped, |d, header, v| {
            if header.contains("new followers") {
                d.followers_gained = Some(v)
            }
        });
        // "Total followers on 1/14/2027:" | 1500 — the total on the period's last day.
        if let Some(first) = rows.first() {
            let label = first.first().cloned().flatten().unwrap_or_default();
            if label.to_ascii_lowercase().starts_with("total followers") {
                let on = label
                    .to_ascii_lowercase()
                    .split_once(" on ")
                    .and_then(|(_, d)| date(d.trim_end_matches(':')))
                    .map(day)
                    .or_else(|| out.period_to.clone());
                match (on, first.get(1).cloned().flatten()) {
                    (Some(on), Some(v)) => match number(&v) {
                        Some(n) => {
                            days.entry(on.clone())
                                .or_insert_with(|| AccountDay { day: on, ..Default::default() })
                                .followers = Some(n)
                        }
                        None => out
                            .skipped
                            .push(format!("{FOLLOWERS}: the total followers \"{v}\" is not a number")),
                    },
                    _ => out.skipped.push(format!("{FOLLOWERS}: no date or value for the total followers")),
                }
            }
        }
    }
    out.days = days.into_values().collect();

    // Posts: every number from MOST RECENT POSTS, then what TOP POSTS adds.
    let mut posts: Vec<ImportedPost> = vec![];
    if let Some(rows) = sheet(RECENT)? {
        read_recent(&rows, &mut posts, &mut out.skipped);
    }
    if let Some(rows) = sheet(TOP)? {
        read_top(&rows, &mut posts, &mut out.skipped);
    }
    out.posts = posts;
    Ok(out)
}

fn unreadable(why: &str) -> ConnectorError {
    ConnectorError::invalid(format!("The LinkedIn export could not be read: {why}"))
        .hint("Upload the XLSX file LinkedIn gives under Analytics → Content → Export, unchanged.")
}

// ---------------------------------------------------------------------------------------------
// Values in LinkedIn's formats

/// `M/D/YYYY` (or an Excel day number) as midnight UTC.
pub fn date(s: &str) -> Option<i64> {
    let s = s.trim();
    let mut it = s.split('/');
    if let (Some(m), Some(d), Some(y), None) = (it.next(), it.next(), it.next(), it.next()) {
        let (m, d, y) = (m.trim().parse().ok()?, d.trim().parse().ok()?, y.trim().parse().ok()?);
        return chrono::NaiveDate::from_ymd_opt(y, m, d)
            .map(|d| d.and_hms_opt(0, 0, 0).unwrap().and_utc().timestamp());
    }
    // An Excel serial day (days since 1899-12-30).
    let serial: f64 = s.parse().ok()?;
    if (20_000.0..100_000.0).contains(&serial) {
        return Some(((serial.floor() as i64) - 25_569) * 86_400);
    }
    None
}

fn day(ts: i64) -> String {
    crate::analytics::collect::day_of(ts)
}

/// A whole number, allowing thousands separators and a stored decimal such as `12.0`.
pub fn number(s: &str) -> Option<i64> {
    let t = s.trim().replace(',', "");
    t.parse::<i64>()
        .ok()
        .or_else(|| t.parse::<f64>().ok().filter(|f| f.is_finite()).map(|f| f.round() as i64))
}

/// `62%` as 62; a stored fraction such as `0.62` as 62.
pub fn percent(s: &str) -> Option<f64> {
    let t = s.trim();
    match t.strip_suffix('%') {
        Some(p) => p.trim().parse().ok(),
        None => t.parse::<f64>().ok().map(|f| if f <= 1.0 { f * 100.0 } else { f }),
    }
}

/// `12m 20s`, `1h 2m`, `8s` (or plain seconds) as seconds.
pub fn duration(s: &str) -> Option<i64> {
    let t = s.trim();
    if let Ok(n) = t.parse::<f64>() {
        return Some(n.round() as i64);
    }
    let mut total = 0i64;
    let mut any = false;
    for part in t.split_whitespace() {
        let (num, unit) = part.split_at(part.find(|c: char| c.is_ascii_alphabetic())?);
        let n: f64 = num.parse().ok()?;
        let mult = match unit {
            "h" => 3600.0,
            "m" | "min" => 60.0,
            "s" => 1.0,
            _ => return None,
        };
        total += (n * mult).round() as i64;
        any = true;
    }
    any.then_some(total)
}

fn norm(h: &str) -> String {
    h.trim().to_ascii_lowercase()
}

/// The index of the first row whose first cell is `first` (compared without case).
fn header_row(rows: &Rows, first: &str) -> Option<usize> {
    rows.iter().position(|r| r.first().and_then(|c| c.as_deref()).is_some_and(|c| norm(c) == norm(first)))
}

fn read_days(
    rows: &Rows,
    sheet: &str,
    days: &mut BTreeMap<String, AccountDay>,
    skipped: &mut Vec<String>,
    set: impl Fn(&mut AccountDay, &str, i64),
) {
    let Some(h) = header_row(rows, "Date") else {
        skipped.push(format!("{sheet}: no header row starting with \"Date\""));
        return;
    };
    let header: Vec<String> = rows[h].iter().map(|c| norm(c.as_deref().unwrap_or(""))).collect();
    for (i, row) in rows.iter().enumerate().skip(h + 1) {
        let Some(raw) = row.first().cloned().flatten() else { continue };
        let Some(ts) = date(&raw) else {
            skipped.push(format!("{sheet} row {}: \"{raw}\" is not a date", i + 1));
            continue;
        };
        let d = day(ts);
        let entry = days.entry(d.clone()).or_insert_with(|| AccountDay { day: d, ..Default::default() });
        for (c, name) in header.iter().enumerate().skip(1) {
            let Some(v) = row.get(c).cloned().flatten() else { continue };
            match number(&v) {
                Some(n) => set(entry, name, n),
                None => skipped.push(format!("{sheet} row {}, {name}: \"{v}\" is not a number", i + 1)),
            }
        }
    }
}

/// How a MOST RECENT POSTS column is read and where its value goes.
enum Col {
    Url,
    Date,
    Kind,
    Common(fn(&mut Numbers, i64)),
    Count(&'static str),
    Percent(&'static str),
    Duration(&'static str),
    Ignored,
}

fn column_of(header: &str) -> Col {
    let h = norm(header);
    match h.as_str() {
        "post url" => Col::Url,
        "post type" => Col::Kind,
        "impressions" => Col::Common(|n, v| n.views = Some(v)),
        "members reached" => Col::Common(|n, v| n.reach = Some(v)),
        "reactions" => Col::Common(|n, v| n.reactions = Some(v)),
        "comments" => Col::Common(|n, v| n.comments = Some(v)),
        "reposts" => Col::Common(|n, v| n.shares = Some(v)),
        "saves" => Col::Common(|n, v| n.saves = Some(v)),
        "video views" | "views" => Col::Count("video_views"),
        "followers gained" => Col::Count("followers_gained"),
        "profile viewers" => Col::Count("profile_viewers"),
        "sends" => Col::Count("sends"),
        "custom button engagements" => Col::Count("custom_button_engagements"),
        "engagements" => Col::Count("engagements"),
        "watch time" => Col::Duration("watch_time_s"),
        "average watch time" | "avg watch time" | "avg. watch time" => Col::Duration("avg_watch_time_s"),
        _ if h.contains("publish date") => Col::Date,
        _ if h.contains("out-of-network") => Col::Percent("impressions_out_of_network_pct"),
        _ if h.contains("in-network") => Col::Percent("impressions_in_network_pct"),
        _ => Col::Ignored,
    }
}

fn read_recent(rows: &Rows, posts: &mut Vec<ImportedPost>, skipped: &mut Vec<String>) {
    let Some(h) = header_row(rows, "Post URL") else {
        skipped.push(format!("{RECENT}: no header row starting with \"Post URL\""));
        return;
    };
    let cols: Vec<(String, Col)> = rows[h]
        .iter()
        .map(|c| c.clone().unwrap_or_default())
        .map(|name| (name.clone(), column_of(&name)))
        .collect();
    for (i, row) in rows.iter().enumerate().skip(h + 1) {
        let mut p = ImportedPost::default();
        for ((name, col), cell) in cols.iter().zip(row.iter().chain(std::iter::repeat(&None))) {
            let Some(v) = cell.as_deref().map(str::trim).filter(|v| !v.is_empty()) else { continue };
            let bad = |what: &str| format!("{RECENT} row {}, {name}: \"{v}\" is not {what}", i + 1);
            match col {
                Col::Url => p.url = Some(v.to_string()),
                Col::Kind => p.kind = Some(v.to_lowercase()),
                Col::Date => match date(v) {
                    Some(t) => p.published_at = Some(t),
                    None => skipped.push(bad("a date")),
                },
                Col::Common(set) => match number(v) {
                    Some(n) => set(&mut p.numbers, n),
                    None => skipped.push(bad("a number")),
                },
                Col::Count(key) => match number(v) {
                    Some(n) => {
                        p.numbers.extra.insert((*key).into(), json!(n));
                    }
                    None => skipped.push(bad("a number")),
                },
                Col::Percent(key) => match percent(v) {
                    Some(n) => {
                        p.numbers.extra.insert((*key).into(), json!(n));
                    }
                    None => skipped.push(bad("a percentage")),
                },
                Col::Duration(key) => match duration(v) {
                    Some(n) => {
                        p.numbers.extra.insert((*key).into(), json!(n));
                    }
                    None => skipped.push(bad("a duration")),
                },
                Col::Ignored => {}
            }
        }
        let Some(url) = p.url.clone() else {
            if row.iter().any(Option::is_some) {
                skipped.push(format!("{RECENT} row {}: no post address", i + 1));
            }
            continue;
        };
        p.external_id = url;
        posts.push(p);
    }
}

/// TOP POSTS: a notice, then two tables side by side (engagements, impressions) split by an
/// empty column. A post only here gets the one number its table gives.
fn read_top(rows: &Rows, posts: &mut Vec<ImportedPost>, skipped: &mut Vec<String>) {
    let Some(h) = header_row(rows, "Post URL") else {
        skipped.push(format!("{TOP}: no header row starting with \"Post URL\""));
        return;
    };
    let header = &rows[h];
    let starts: Vec<usize> = header
        .iter()
        .enumerate()
        .filter(|(_, c)| c.as_deref().is_some_and(|c| norm(c) == "post url"))
        .map(|(i, _)| i)
        .collect();
    for (t, start) in starts.iter().enumerate() {
        let end = starts.get(t + 1).copied().unwrap_or(header.len());
        let cols: Vec<(usize, String)> =
            (*start..end).filter_map(|c| header.get(c).cloned().flatten().map(|n| (c, norm(&n)))).collect();
        let at = |name: &dyn Fn(&str) -> bool| cols.iter().find(|(_, n)| name(n)).map(|(c, _)| *c);
        let url_col = *start;
        let date_col = at(&|n| n.contains("publish date"));
        let (value_col, key) = match (at(&|n| n == "impressions"), at(&|n| n == "engagements")) {
            (Some(c), _) => (c, "impressions"),
            (None, Some(c)) => (c, "engagements"),
            _ => {
                skipped.push(format!("{TOP}: a table without an Impressions or Engagements column"));
                continue;
            }
        };
        for (i, row) in rows.iter().enumerate().skip(h + 1) {
            let cell = |c: usize| row.get(c).cloned().flatten().filter(|v| !v.trim().is_empty());
            let Some(url) = cell(url_col) else { continue };
            let value = match cell(value_col) {
                None => None,
                Some(v) => match number(&v) {
                    Some(n) => Some(n),
                    None => {
                        skipped.push(format!("{TOP} row {}, {key}: \"{v}\" is not a number", i + 1));
                        None
                    }
                },
            };
            let published = date_col.and_then(cell).and_then(|d| date(&d));
            let existing = posts.iter_mut().find(|p| same_post(&p.external_id, &url));
            let p = match existing {
                Some(p) => p,
                None => {
                    posts.push(ImportedPost {
                        external_id: url.clone(),
                        url: Some(url.clone()),
                        published_at: published,
                        ..Default::default()
                    });
                    posts.last_mut().unwrap()
                }
            };
            if p.published_at.is_none() {
                p.published_at = published;
            }
            if let Some(n) = value {
                // MOST RECENT POSTS has the fuller numbers: fill only what is missing.
                match key {
                    "impressions" if p.numbers.views.is_none() => p.numbers.views = Some(n),
                    "engagements" => {
                        p.numbers.extra.entry("engagements").or_insert(Value::from(n));
                    }
                    _ => {}
                }
            }
        }
    }
}

fn same_post(a: &str, b: &str) -> bool {
    match (crate::analytics::ids::normalise("linkedin", a), crate::analytics::ids::normalise("linkedin", b)) {
        (Some(x), Some(y)) => x == y,
        _ => a == b,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/linkedin-export.xlsx")
    }

    fn post<'a>(i: &'a Imported, id: &str) -> &'a ImportedPost {
        i.posts.iter().find(|p| p.external_id.contains(id)).unwrap_or_else(|| panic!("no post {id}"))
    }

    #[test]
    fn values_in_linkedins_formats() {
        assert_eq!(date("1/8/2027"), Some(1_799_366_400));
        assert_eq!(date("12/31/2026").map(day).as_deref(), Some("2026-12-31"));
        assert_eq!(date("46399").map(day).as_deref(), Some("2027-01-12"), "an Excel day number");
        assert_eq!(date("2027-01-08"), None);
        assert_eq!(percent("62%"), Some(62.0));
        assert_eq!(percent("0.41"), Some(41.0));
        assert_eq!(duration("12m 20s"), Some(740));
        assert_eq!(duration("1h 2m 3s"), Some(3723));
        assert_eq!(duration("8s"), Some(8));
        assert_eq!(duration("soon"), None);
        assert_eq!(number("1,234"), Some(1234));
        assert_eq!(number("12.0"), Some(12));
        assert_eq!(number("n/a"), None);
    }

    #[test]
    fn reads_every_sheet_of_the_export() {
        let i = read(&fixture()).unwrap();
        assert_eq!(i.period_from.as_deref(), Some("2027-01-01"));
        assert_eq!(i.period_to.as_deref(), Some("2027-01-14"));

        // MOST RECENT POSTS: every number, by header.
        let launch = post(&i, "share-7273001112223334445");
        assert_eq!(launch.published_at, date("1/12/2027"));
        assert_eq!(launch.kind.as_deref(), Some("text"));
        let n = &launch.numbers;
        assert_eq!(
            (n.views, n.reach, n.reactions, n.comments, n.shares, n.saves),
            (Some(4200), Some(3100), Some(150), Some(22), Some(9), Some(14))
        );
        assert_eq!(n.extra["impressions_in_network_pct"], json!(62.0));
        assert_eq!(n.extra["sends"], json!(5));
        assert_eq!(n.extra["engagements"], json!(230), "TOP POSTS adds engagements");
        assert!(!n.extra.contains_key("custom_button_engagements"), "an empty cell is absent");

        let video = post(&i, "ugcPost-7272000000000000001");
        assert_eq!(video.numbers.extra["watch_time_s"], json!(740));
        assert_eq!(video.numbers.extra["avg_watch_time_s"], json!(8));
        assert_eq!(video.numbers.extra["video_views"], json!(2500));
        assert_eq!(video.numbers.views, Some(9800), "MOST RECENT POSTS wins over TOP POSTS");

        // An unreadable value skips only that value, and is counted.
        let roundup = post(&i, "share-7271000000000000002");
        assert_eq!(roundup.numbers.reactions, None);
        assert_eq!(roundup.numbers.comments, Some(4));
        assert_eq!(i.skipped.len(), 1, "{:?}", i.skipped);
        assert!(i.skipped[0].contains("Reactions") && i.skipped[0].contains("n/a"), "{:?}", i.skipped);

        // Only in TOP POSTS: the one number its table gives.
        let older = post(&i, "share-7260000000000000003");
        assert_eq!(older.numbers, Numbers { views: Some(5600), ..Default::default() });
        assert_eq!(older.published_at, date("11/20/2026"));
        let recap = post(&i, "activity-7255000000000000004");
        assert_eq!(recap.numbers.views, None);
        assert_eq!(recap.numbers.extra["engagements"], json!(120));
        assert_eq!(i.posts.len(), 5);

        // ENGAGEMENT and FOLLOWERS by day; the total on the last day.
        assert_eq!(i.days.len(), 14);
        let first = &i.days[0];
        assert_eq!(
            (first.day.as_str(), first.views, first.engagements, first.followers_gained),
            ("2027-01-01", Some(810), Some(41), Some(1))
        );
        let last = i.days.last().unwrap();
        assert_eq!((last.day.as_str(), last.followers), ("2027-01-14", Some(1500)));
    }

    #[test]
    fn demographics_are_never_read() {
        let i = read(&fixture()).unwrap();
        let all = format!("{:?}", i);
        assert!(!all.contains("Example Role") && !all.contains("Example Industry"));
    }

    /// Rewrite the fixture without some sheets (a zip copy, the parts kept as they are).
    fn without(sheets: &[&str]) -> tempfile::NamedTempFile {
        use std::io::{Read, Write};
        let mut src = zip::ZipArchive::new(std::fs::File::open(fixture()).unwrap()).unwrap();
        let out = tempfile::NamedTempFile::new().unwrap();
        let mut w = zip::ZipWriter::new(out.reopen().unwrap());
        for k in 0..src.len() {
            let mut f = src.by_index(k).unwrap();
            let name = f.name().unwrap().to_string();
            let mut data = String::new();
            f.read_to_string(&mut data).unwrap();
            if name == "xl/workbook.xml" {
                for s in sheets {
                    let start = data.find(&format!("<sheet name=\"{s}\"")).unwrap();
                    let end = start + data[start..].find("/>").unwrap() + 2;
                    data.replace_range(start..end, "");
                }
            }
            w.start_file(
                name,
                zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored),
            )
            .unwrap();
            w.write_all(data.as_bytes()).unwrap();
        }
        w.finish().unwrap();
        out
    }

    #[test]
    fn a_file_without_most_recent_posts_uses_top_posts() {
        let f = without(&[RECENT]);
        let i = read(f.path()).unwrap();
        let launch = post(&i, "share-7273001112223334445");
        assert_eq!(launch.numbers.views, None, "TOP POSTS gives this post engagements only");
        assert_eq!(launch.numbers.extra["engagements"], json!(230));
        assert_eq!(post(&i, "ugcPost-7272000000000000001").numbers.views, Some(9800));
        assert_eq!(i.posts.len(), 4);
        assert_eq!(i.days.len(), 14);
    }

    #[test]
    fn a_spreadsheet_without_the_expected_sheets_is_refused() {
        let f = without(&EXPECTED);
        let e = read(f.path()).unwrap_err();
        for s in EXPECTED {
            assert!(e.message.contains(s), "{}", e.message);
        }
        let e = read(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml").as_path()).unwrap_err();
        assert!(e.message.contains("not an XLSX"), "{}", e.message);
    }
}
