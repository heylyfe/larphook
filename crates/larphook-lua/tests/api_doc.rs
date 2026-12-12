//! The API table, the Lua state and the generated page must agree.
//!
//! The state check builds a real sandboxed Lua state with the null audio and
//! prompt backends, then compares its `Larp` table with `api::ENTRIES` in both
//! directions. The page checks prove the built page is self-contained, holds
//! every table, filters as the script says and stays under the size budget.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::Arc;

use larphook_core::capabilities::CapabilitySet;
use larphook_core::logging::{LogLevel, Logger};
use larphook_events::EventBus;
use larphook_host::audio::NullAudio;
use larphook_host::ui::NullUi;
use larphook_lua::api::{self, ENTRIES, Kind, key, search_text};
use larphook_lua::api_page::{MAX_PAGE_BYTES, render_html};
use larphook_lua::{LuaLimits, ModPermissions, ScriptHost};
use larphook_scheduler::{Scheduler, SchedulerLimits};

const VERSION: &str = "0.5.0";

fn surface() -> BTreeMap<String, Kind> {
    let dir = tempfile::tempdir().unwrap();
    let package = dir.path().join("packages/example.test");
    std::fs::create_dir_all(&package).unwrap();
    std::fs::write(package.join("main.lua"), "return true").unwrap();
    let logger = Arc::new(Logger::new(
        LogLevel::Trace,
        dir.path().join("larphook.log"),
        1 << 20,
        1,
    ));
    let scheduler = Rc::new(RefCell::new(Scheduler::new(SchedulerLimits::default())));
    let mut host = ScriptHost::new(
        Arc::new(EventBus::new(64)),
        scheduler,
        dir.path().join("data"),
        logger,
        CapabilitySet::framework(),
    )
    .with_audio(Arc::new(NullAudio::new()))
    .with_ui(Arc::new(NullUi::new()));
    host.load(
        "example.test",
        &package,
        "main.lua",
        ModPermissions::default(),
        LuaLimits {
            memory_bytes: 8 * 1024 * 1024,
            instruction_limit: 200_000,
            maximum_timers: 4,
            maximum_subscriptions: 4,
        },
    )
    .unwrap();
    host.script("example.test").unwrap().api_surface()
}

#[test]
fn every_entry_exists_in_the_lua_state() {
    let state = surface();
    for entry in ENTRIES {
        let name = key(entry);
        let found = state.get(&name);
        assert_eq!(
            found,
            Some(&entry.kind),
            "{name} is in the table but not in the Lua state with kind {:?}",
            entry.kind
        );
    }
}

#[test]
fn every_name_in_the_lua_state_has_an_entry() {
    let state = surface();
    let documented: BTreeMap<String, Kind> = ENTRIES
        .iter()
        .map(|entry| (key(entry), entry.kind))
        .collect();
    for (name, kind) in &state {
        assert!(
            documented.contains_key(name),
            "{name} exists in the Lua state with kind {kind:?} but has no entry"
        );
    }
}

#[test]
fn the_state_check_sees_a_real_api() {
    let state = surface();
    assert!(state.len() >= 40, "only {} names found", state.len());
    assert_eq!(state.get("Larp.Storage.set"), Some(&Kind::Function));
    assert_eq!(state.get("Larp.Storage"), Some(&Kind::Data));
    assert_eq!(state.get("Larp.API_VERSION"), Some(&Kind::Value));
    assert_eq!(state.get("print"), Some(&Kind::Function));
}

fn page() -> String {
    render_html(VERSION)
}

#[test]
fn the_page_has_no_external_link() {
    let page = page();
    for needle in [
        "http://", "https://", "//cdn", "src=", "<link", "<img", "@import", "url(", "fetch(",
    ] {
        assert!(
            !page.contains(needle),
            "the page must open from disk, but it has {needle:?}"
        );
    }
}

#[test]
fn every_table_name_appears() {
    let page = page();
    let mut titles: Vec<&str> = ENTRIES
        .iter()
        .map(|entry| {
            if entry.table.is_empty() {
                "Globals"
            } else {
                entry.table
            }
        })
        .collect();
    titles.sort_unstable();
    titles.dedup();
    for title in titles {
        assert!(
            page.contains(&format!("<h2>{title}</h2>")),
            "section {title} is missing"
        );
        assert!(
            page.contains(&format!("href=\"#{title}\"")),
            "the list has no link to {title}"
        );
    }
}

#[test]
fn the_page_names_the_loader_version() {
    let page = page();
    assert!(
        page.contains(&format!("Built from loader version {VERSION}.")),
        "the page must say which loader version it was built from"
    );
}

#[test]
fn the_page_has_a_filter_box_and_a_copy_button() {
    let page = page();
    assert!(page.contains("id=\"filter\""));
    assert!(page.contains("addEventListener('input'"));
    assert!(page.contains("class=\"copy\""));
    assert!(page.contains("navigator.clipboard"));
    assert!(
        page.contains("execCommand('copy')"),
        "file:// needs a copy fallback"
    );
}

/// Every value of `attribute` in the page, in page order.
fn texts(page: &str, attribute: &str) -> Vec<String> {
    let mut out = Vec::new();
    let needle = format!("{attribute}=\"");
    let mut rest = page;
    while let Some(start) = rest.find(&needle) {
        let after = &rest[start + needle.len()..];
        let end = after.find('"').expect("an unclosed attribute");
        out.push(after[..end].to_owned());
        rest = &after[end..];
    }
    out
}

/// The filter rule of the page script, applied to the page attributes.
fn visible(page: &str, query: &str) -> Vec<String> {
    let query = query.trim().to_lowercase();
    texts(page, "data-text")
        .into_iter()
        .filter(|text| query.is_empty() || text.contains(&query))
        .collect()
}

#[test]
fn the_search_filter_selects_the_right_entries() {
    let page = page();
    assert_eq!(
        texts(&page, "data-text").len(),
        ENTRIES.len(),
        "every entry must carry its search text"
    );
    let nav = texts(&page, "data-nav");
    for entry in ENTRIES {
        assert!(
            nav.contains(&search_text(entry)),
            "the list has no link for {}",
            key(entry)
        );
    }
    for query in ["storage", "timer", "volume", "permission", "prompt", "zzz"] {
        let expected: Vec<String> = ENTRIES
            .iter()
            .map(search_text)
            .filter(|text| text.contains(query))
            .collect();
        let seen = visible(&page, query);
        for text in &expected {
            assert!(
                seen.contains(text),
                "query {query:?} must show the entry with text {text:?}"
            );
        }
        if query == "zzz" {
            assert!(seen.is_empty(), "query zzz must show nothing");
        } else {
            assert!(!seen.is_empty(), "query {query:?} must show something");
        }
    }
}

#[test]
fn the_page_stays_under_the_size_budget() {
    let page = page();
    assert!(
        page.len() <= MAX_PAGE_BYTES,
        "the page is {} bytes, the budget is {}",
        page.len(),
        MAX_PAGE_BYTES
    );
    assert!(page.len() > 8 * 1024, "the page is suspiciously small");
}

#[test]
fn the_table_lists_every_section_in_page_order() {
    let mut seen: Vec<&str> = Vec::new();
    for entry in ENTRIES {
        let section = if entry.table.is_empty() {
            "Globals"
        } else {
            entry.table
        };
        if seen.last() != Some(&section) {
            assert!(
                !seen.contains(&section),
                "{section} entries are not together"
            );
            seen.push(section);
        }
    }
    assert!(seen.contains(&"Larp.Storage"));
    assert_eq!(seen.last(), Some(&"Globals"));
    assert!(api::ENTRIES.len() >= 40);
}
