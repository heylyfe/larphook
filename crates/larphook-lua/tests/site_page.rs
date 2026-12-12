//! The landing page, its data file and the release it offers must agree.
//!
//! Every fact on the page comes from `tools/site.toml`. These tests fail when
//! a row of that file is missing from the page, when the download does not
//! point at the release of this crate version, when the page reaches a network
//! for anything but its two declared links, or when the page grows too large.

use std::path::PathBuf;

use larphook_lua::site::{DATA_PATH, MAX_PAGE_BYTES, Site, human_size, load, render_html};

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn data() -> Site {
    load(&repo_root().join(DATA_PATH)).expect("tools/site.toml must load")
}

fn page() -> String {
    render_html(VERSION, &data())
}

/// Every `href` the page holds, in page order.
fn links(page: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = page;
    while let Some(start) = rest.find("href=\"") {
        let after = &rest[start + 6..];
        let end = after.find('"').expect("an unclosed href");
        out.push(after[..end].to_owned());
        rest = &after[end..];
    }
    out
}

#[test]
fn every_status_row_of_the_data_file_is_on_the_page() {
    let data = data();
    let page = page();
    assert!(
        data.works.len() >= 9,
        "the works table has only {} rows",
        data.works.len()
    );
    assert!(!data.missing.is_empty(), "the missing table has no rows");
    for row in data.works.iter().chain(data.missing.iter()) {
        assert!(
            page.contains(row.name.as_str()),
            "row {:?} is missing from the page",
            row.name
        );
        assert!(
            page.contains(row.detail.as_str()),
            "the detail of {:?} is missing from the page",
            row.name
        );
    }
    assert!(
        page.contains("Works today") && page.contains("Does not work yet"),
        "the page must name both sides"
    );
}

#[test]
fn the_download_points_at_the_release_of_this_version() {
    let data = data();
    let page = page();
    let release = &data.release;
    assert_eq!(
        release.tag,
        format!("v{VERSION}"),
        "the page must offer the release of the crate version"
    );
    assert_eq!(
        release.asset,
        format!("larphook-{VERSION}-win64.zip"),
        "the asset name must carry the crate version"
    );
    assert_eq!(
        release.download_url(),
        format!(
            "https://github.com/heylyfe/larphook/releases/download/v{VERSION}/larphook-{VERSION}-win64.zip"
        )
    );
    assert!(
        release.size > 1024 * 1024,
        "a real zip is larger than 1 MiB, found {} bytes",
        release.size
    );
    assert_eq!(release.sha256.len(), 64);
    assert!(release.sha256.chars().all(|ch| ch.is_ascii_hexdigit()));
    assert!(
        release.sha256 != "0".repeat(64),
        "the sha256 is still the placeholder"
    );
    assert!(
        page.contains(&release.download_url()),
        "the page has no link to the zip"
    );
    assert!(
        page.contains(&human_size(release.size)),
        "the page must show the size of the zip"
    );
    assert!(
        page.contains(&release.sha256),
        "the page must show the sha256 of the zip"
    );
}

#[test]
fn the_page_reaches_a_network_for_nothing_but_its_two_links() {
    let data = data();
    let page = page();
    for needle in [
        "<script", "src=", "<link", "<img", "@import", "url(", "fetch(",
    ] {
        assert!(
            !page.contains(needle),
            "the page must open from disk, but it has {needle:?}"
        );
    }
    let mut expected = vec![
        data.release.download_url(),
        data.release.release_url(),
        data.release.issues.clone(),
        "api.html".to_owned(),
    ];
    expected.sort();
    let mut found = links(&page);
    found.sort();
    assert_eq!(
        found, expected,
        "the page must hold the zip, the release notes, the issue tracker and the API page, and nothing else"
    );
}

#[test]
fn the_version_is_the_crate_version() {
    let data = data();
    let page = page();
    assert_eq!(data.release.tag.trim_start_matches('v'), VERSION);
    assert!(
        page.contains(&format!("Version {VERSION}, built {}", data.release.date)),
        "the footer must show the crate version and the build date"
    );
    assert!(
        page.contains(VERSION),
        "the page must name version {VERSION}"
    );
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
    assert!(page.len() > 4 * 1024, "the page is suspiciously small");
    assert!(page.starts_with("<!doctype html>"));
}
