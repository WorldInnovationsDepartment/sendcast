//! Guides are part of the build (design decision 7). Every built-in connector's guide must exist,
//! carry the required sections in order, list as many setup steps and "Before you start" items as
//! the declaration, and agree with the declared verification label. The connectors index
//! (`docs/connectors/README.md`) must have a row for every connector with the same label.

use super::{Declaration, Descriptor};

/// The required sections of a connector guide, in order, as the start of a `## ` heading.
/// "First real posts" is required for a verified connector and forbidden for an unverified one.
pub const SECTIONS: &[&str] = &[
    "Before you start",
    "Set up",
    "What a post can carry",
    "How publishing works",
    "Decisions taken from Postiz and siar",
    "Checked against",
];
pub const FIRST_REAL_POSTS: &str = "First real posts";

/// The path of the connectors index in the repository.
pub const INDEX: &str = "docs/connectors/README.md";

/// `(heading, body)` of every `## ` section, in order. Fenced code blocks are skipped.
pub fn sections(text: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = vec![];
    let mut fenced = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        }
        if !fenced && let Some(h) = line.strip_prefix("## ") {
            out.push((h.trim().to_string(), String::new()));
            continue;
        }
        if let Some((_, body)) = out.last_mut() {
            body.push_str(line);
            body.push('\n');
        }
    }
    out
}

/// Top-level numbered list items (`1. ...` at the start of a line) outside code blocks.
pub fn numbered_items(body: &str) -> usize {
    let mut fenced = false;
    body.lines()
        .filter(|l| {
            if l.trim_start().starts_with("```") {
                fenced = !fenced;
            }
            !fenced && {
                let digits = l.bytes().take_while(u8::is_ascii_digit).count();
                digits > 0 && l[digits..].starts_with(". ")
            }
        })
        .count()
}

fn find<'a>(secs: &'a [(String, String)], prefix: &str) -> Option<(usize, &'a str)> {
    secs.iter().position(|(h, _)| h.starts_with(prefix)).map(|i| (i, secs[i].1.as_str()))
}

/// What is wrong with a connector's guide, each naming the connector. Empty when it is complete.
pub fn guide_problems(d: &Descriptor, text: &str) -> Vec<String> {
    let id = &d.id;
    let secs = sections(text);
    let mut p = vec![];
    let mut last = None;
    for name in SECTIONS {
        match find(&secs, name) {
            None => p.push(format!("connector {id}: guide {} lacks the section \"{name}\"", d.guide)),
            Some((i, _)) => {
                if last.is_some_and(|l| i < l) {
                    p.push(format!("connector {id}: section \"{name}\" of {} is out of order", d.guide));
                }
                last = Some(i);
            }
        }
    }
    if let Some((_, body)) = find(&secs, "Set up") {
        let n = numbered_items(body);
        if n != d.setup_steps.len() {
            p.push(format!(
                "connector {id}: the \"Set up\" section of {} lists {n} steps, the declaration {}",
                d.guide,
                d.setup_steps.len()
            ));
        }
    }
    if let Some((_, body)) = find(&secs, "Before you start") {
        let n = numbered_items(body);
        if n != d.before_you_start.len() {
            p.push(format!(
                "connector {id}: the \"Before you start\" section of {} lists {n} items, the declaration {}",
                d.guide,
                d.before_you_start.len()
            ));
        }
    }
    match (d.verification.is_verified(), find(&secs, FIRST_REAL_POSTS)) {
        (true, None) => p.push(format!(
            "connector {id}: labelled verified, but {} has no \"{FIRST_REAL_POSTS}\" section",
            d.guide
        )),
        (true, Some((_, body))) => {
            let published = body.lines().any(|l| l.starts_with('|') && l.contains("Published"));
            if !published {
                p.push(format!(
                    "connector {id}: labelled verified, but \"{FIRST_REAL_POSTS}\" in {} records no published post",
                    d.guide
                ));
            }
            if !body.contains("Sendcast ") {
                p.push(format!(
                    "connector {id}: \"{FIRST_REAL_POSTS}\" in {} does not name the Sendcast version used",
                    d.guide
                ));
            }
        }
        (false, Some(_)) => p.push(format!(
            "connector {id}: labelled unverified, but {} has a \"{FIRST_REAL_POSTS}\" section",
            d.guide
        )),
        (false, None) => {}
    }
    p
}

/// What is wrong with the index for these connectors: a missing row, or a row whose label
/// differs from the declaration. A row is the table line linking to the guide's file name.
pub fn index_problems(index: &str, all: &[Declaration]) -> Vec<String> {
    let mut p = vec![];
    let analytics_col = index
        .lines()
        .find(|l| l.starts_with("| Connector |"))
        .and_then(|h| h.split('|').map(str::trim).position(|c| c == "Analytics"));
    for decl in all {
        let d = &decl.descriptor;
        let file = d.guide.rsplit('/').next().unwrap_or(&d.guide);
        let link = format!("]({file})");
        let Some(row) = index.lines().find(|l| l.starts_with('|') && l.contains(&link)) else {
            p.push(format!("connector {}: no row in {INDEX} links to {file}", d.id));
            continue;
        };
        let cells: Vec<&str> = row.split('|').map(str::trim).collect();
        let shown = if cells.contains(&"Not yet verified in Sendcast") {
            "unverified"
        } else if cells.contains(&"Verified") {
            "verified"
        } else {
            "no label"
        };
        match analytics_col.and_then(|i| cells.get(i)) {
            None => p.push(format!("connector {}: its row in {INDEX} has no Analytics cell", d.id)),
            Some(cell) if *cell != decl.analytics.label() => p.push(format!(
                "connector {}: its row in {INDEX} shows analytics \"{cell}\", the declaration \"{}\"",
                d.id,
                decl.analytics.label()
            )),
            _ => {}
        }
        if shown != d.verification.label() {
            p.push(format!(
                "connector {}: its row in {INDEX} shows {shown}, the declaration {}",
                d.id,
                d.verification.label()
            ));
        }
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connectors::{BUILTIN, Connector, Verification, fake::Fake};

    fn read(path: &str) -> Option<String> {
        std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(path)).ok()
    }

    fn builtin() -> Vec<Descriptor> {
        BUILTIN.iter().map(|f| f().descriptor()).collect()
    }

    fn declarations() -> Vec<Declaration> {
        BUILTIN.iter().map(|f| Declaration::of(f().as_ref())).collect()
    }

    #[test]
    fn every_builtin_connector_has_a_complete_guide() {
        let mut problems = vec![];
        for d in builtin() {
            match read(&d.guide) {
                None => problems.push(format!("connector {}: guide file {} does not exist", d.id, d.guide)),
                Some(text) => problems.extend(guide_problems(&d, &text)),
            }
        }
        assert!(problems.is_empty(), "{problems:#?}");
    }

    #[test]
    fn every_builtin_connector_has_an_index_row_with_its_label() {
        let index = read(INDEX).expect("the connectors index exists");
        let p = index_problems(&index, &declarations());
        assert!(p.is_empty(), "{p:#?}");
        assert!(index.contains("## Never supported"), "the index lacks \"Never supported\"");
    }

    fn sample(d: &Descriptor) -> String {
        let steps: String = (1..=d.setup_steps.len()).map(|i| format!("{i}. Step\n")).collect();
        let limits: String = (1..=d.before_you_start.len()).map(|i| format!("{i}. Limit\n")).collect();
        format!(
            "# Fake\n\n## Before you start\n\n{limits}\n## Set up\n\n{steps}\n## What a post can carry\n\n## How publishing works\n\n```\n## not a heading\n```\n\n## Decisions taken from Postiz and siar\n\n## Checked against Fake's documentation\n"
        )
    }

    #[test]
    fn a_complete_sample_guide_passes() {
        let d = Fake::new("http://x").descriptor();
        assert!(guide_problems(&d, &sample(&d)).is_empty(), "{:?}", guide_problems(&d, &sample(&d)));
    }

    #[test]
    fn a_guide_missing_before_you_start_fails() {
        let d = Fake::new("http://x").descriptor();
        let text = sample(&d).replace("## Before you start", "## Introduction");
        let p = guide_problems(&d, &text);
        assert!(p.iter().any(|m| m.contains("fake") && m.contains("\"Before you start\"")), "{p:?}");
    }

    #[test]
    fn steps_out_of_step_fail() {
        let d = Fake::new("http://x").descriptor();
        let text = sample(&d).replace("3. Step\n", "");
        let p = guide_problems(&d, &text);
        assert!(p.iter().any(|m| m.contains("lists 2 steps, the declaration 3")), "{p:?}");
    }

    #[test]
    fn sections_out_of_order_fail() {
        let d = Fake::new("http://x").descriptor();
        let text = sample(&d)
            .replace("## What a post can carry", "## TMP")
            .replace("## How publishing works", "## What a post can carry")
            .replace("## TMP", "## How publishing works");
        let p = guide_problems(&d, &text);
        assert!(p.iter().any(|m| m.contains("out of order")), "{p:?}");
    }

    #[test]
    fn a_verified_label_without_a_recorded_post_fails() {
        let mut d = Fake::new("http://x").descriptor();
        d.verification =
            Verification::Verified { date: "2026-12-05".into(), guide_section: FIRST_REAL_POSTS.into() };
        let p = guide_problems(&d, &sample(&d));
        assert!(p.iter().any(|m| m.contains("no \"First real posts\" section")), "{p:?}");

        let text = format!(
            "{}\n## First real posts\n\n| Date | Post | Result |\n|---|---|---|\n| | Text | Not yet run |\n",
            sample(&d)
        );
        let p = guide_problems(&d, &text);
        assert!(p.iter().any(|m| m.contains("records no published post")), "{p:?}");

        let text = format!(
            "{}\n## First real posts\n\nFrom Sendcast 4a9bf8f.\n\n| Date | Post | Result |\n|---|---|---|\n| 2026-12-05 | Text | Published: https://example.com/1 |\n",
            sample(&d)
        );
        assert!(guide_problems(&d, &text).is_empty());
    }

    #[test]
    fn an_unverified_label_with_real_posts_fails() {
        let d = Fake::new("http://x").descriptor();
        let text = format!("{}\n## First real posts\n\n| 2026 | Text | Published |\n", sample(&d));
        let p = guide_problems(&d, &text);
        assert!(p.iter().any(|m| m.contains("labelled unverified")), "{p:?}");
    }

    #[test]
    fn index_rows_are_checked() {
        let d = Declaration::of(&Fake::new("http://x"));
        let file = "authoring.md";
        let head = "| Connector | Login | Analytics | Label |\n";
        let good = format!("{head}| [Fake]({file}) | OAuth | Automatic | Not yet verified in Sendcast |\n");
        assert!(index_problems(&good, std::slice::from_ref(&d)).is_empty());
        let p = index_problems("| nothing |\n", std::slice::from_ref(&d));
        assert!(p.iter().any(|m| m.contains("connector fake: no row")), "{p:?}");
        let wrong = format!("{head}| [Fake]({file}) | OAuth | Automatic | Verified |\n");
        let p = index_problems(&wrong, std::slice::from_ref(&d));
        assert!(p.iter().any(|m| m.contains("shows verified")), "{p:?}");
        let wrong = format!("{head}| [Fake]({file}) | OAuth | None | Not yet verified in Sendcast |\n");
        let p = index_problems(&wrong, std::slice::from_ref(&d));
        assert!(p.iter().any(|m| m.contains("shows analytics \"None\"")), "{p:?}");
    }

    #[test]
    fn catalogue_lists_analytics_support() {
        let index = read(INDEX).expect("the connectors index exists");
        let row = |file: &str| {
            let link = format!("]({file})");
            index.lines().find(|l| l.contains(&link)).unwrap().split('|').map(str::trim).collect::<Vec<_>>()
        };
        assert!(row("telegram.md").contains(&"None"), "Telegram collects nothing");
        assert!(row("x.md").contains(&"Automatic (paid reads)"), "X collects automatically and charges");
        let by_id = |id: &str| declarations().into_iter().find(|d| d.descriptor.id == id).unwrap().analytics;
        assert!(by_id("telegram").is_none());
        assert!(by_id("x").auto.unwrap().paid);
    }

    #[test]
    fn removing_a_row_from_the_real_index_fails() {
        let index = read(INDEX).expect("the connectors index exists");
        let without: String =
            index.lines().filter(|l| !l.contains("](x.md)")).map(|l| format!("{l}\n")).collect();
        let p = index_problems(&without, &declarations());
        assert!(p.iter().any(|m| m.starts_with("connector x: no row")), "{p:?}");
    }
}
