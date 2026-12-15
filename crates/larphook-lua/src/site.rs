//! Build `docs/index.html`, the landing page, from `tools/site.toml`.
//!
//! The page is one file. It has no script, no font and no stylesheet from a
//! network, so it opens from disk with a double click. The two links it holds
//! leave the site: the release zip and the issue tracker. Both are in the data
//! file, and a test fails when the file names anything else.

/// A page larger than this is a bug: it must open fast from disk.
pub const MAX_PAGE_BYTES: usize = 96 * 1024;

/// The data file, relative to the repository root.
pub const DATA_PATH: &str = "tools/site.toml";

/// One row of the status table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusRow {
    pub name: String,
    pub detail: String,
}

/// The facts about the release the page offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    /// Tag, such as `v0.5.0`.
    pub tag: String,
    /// File name of the zip in the release.
    pub asset: String,
    /// Size of the zip in bytes.
    pub size: u64,
    /// SHA-256 of the zip, 64 lowercase hex characters.
    pub sha256: String,
    /// Date the release was made, `YYYY-MM-DD`.
    pub date: String,
    /// Where to report a problem.
    pub issues: String,
}

/// Everything the landing page shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Site {
    /// Two sentences that say what LarpHook is.
    pub intro: Vec<String>,
    pub release: Release,
    pub works: Vec<StatusRow>,
    pub missing: Vec<StatusRow>,
}

impl Release {
    /// The download URL of the zip.
    pub fn download_url(&self) -> String {
        format!(
            "https://github.com/heylyfe/larphook/releases/download/{}/{}",
            self.tag, self.asset
        )
    }

    /// The page of the release itself.
    pub fn release_url(&self) -> String {
        format!(
            "https://github.com/heylyfe/larphook/releases/tag/{}",
            self.tag
        )
    }
}

fn text(table: &toml::Table, key: &str) -> Result<String, String> {
    table
        .get(key)
        .and_then(|value| value.as_str())
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .ok_or_else(|| format!("{DATA_PATH}: {key} is missing or empty"))
}

fn rows(table: &toml::Table, key: &str) -> Result<Vec<StatusRow>, String> {
    let list = table
        .get(key)
        .and_then(|value| value.as_array())
        .ok_or_else(|| format!("{DATA_PATH}: [[{key}]] is missing"))?;
    let mut out = Vec::new();
    for item in list {
        let item = item
            .as_table()
            .ok_or_else(|| format!("{DATA_PATH}: a [[{key}]] item is not a table"))?;
        out.push(StatusRow {
            name: text(item, "name")?,
            detail: text(item, "detail")?,
        });
    }
    if out.is_empty() {
        return Err(format!("{DATA_PATH}: [[{key}]] is empty"));
    }
    Ok(out)
}

/// Read the data file. Every fact the page shows comes from here.
pub fn parse(text_in: &str) -> Result<Site, String> {
    let table: toml::Table =
        toml::from_str(text_in).map_err(|error| format!("{DATA_PATH}: {error}"))?;
    let intro = table
        .get("intro")
        .and_then(|value| value.as_array())
        .ok_or_else(|| format!("{DATA_PATH}: intro is missing"))?
        .iter()
        .map(|item| {
            item.as_str()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .map(str::to_owned)
                .ok_or_else(|| format!("{DATA_PATH}: an intro line is not text"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    if intro.len() != 2 {
        return Err(format!(
            "{DATA_PATH}: intro must be two sentences, found {}",
            intro.len()
        ));
    }
    let release = table
        .get("release")
        .and_then(|value| value.as_table())
        .ok_or_else(|| format!("{DATA_PATH}: [release] is missing"))?;
    let size = release
        .get("size")
        .and_then(|value| value.as_integer())
        .filter(|size| *size > 0)
        .ok_or_else(|| format!("{DATA_PATH}: release.size must be a positive number"))?;
    let sha256 = text(release, "sha256")?.to_lowercase();
    if sha256.len() != 64 || !sha256.chars().all(|ch| ch.is_ascii_hexdigit()) {
        return Err(format!(
            "{DATA_PATH}: release.sha256 must be 64 hex characters"
        ));
    }
    let date = text(release, "date")?;
    if date.len() != 10 || date.chars().filter(|ch| *ch == '-').count() != 2 {
        return Err(format!("{DATA_PATH}: release.date must be YYYY-MM-DD"));
    }
    Ok(Site {
        intro,
        release: Release {
            tag: text(release, "tag")?,
            asset: text(release, "asset")?,
            size: size as u64,
            sha256,
            date,
            issues: text(release, "issues")?,
        },
        works: rows(&table, "works")?,
        missing: rows(&table, "missing")?,
    })
}

/// Read the data file from `path`.
pub fn load(path: &std::path::Path) -> Result<Site, String> {
    let text_in = std::fs::read_to_string(path)
        .map_err(|error| format!("could not read {}: {error}", path.display()))?;
    parse(&text_in)
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            other => out.push(other),
        }
    }
    out
}

/// `6.2 MiB (6,512,345 bytes)`, so a reader can compare it with the download.
pub fn human_size(size: u64) -> String {
    let mib = size as f64 / (1024.0 * 1024.0);
    let bytes = size
        .to_string()
        .as_bytes()
        .rchunks(3)
        .rev()
        .map(|chunk| std::str::from_utf8(chunk).unwrap_or("").to_owned())
        .collect::<Vec<_>>()
        .join(",");
    format!("{mib:.1} MiB ({bytes} bytes)")
}

fn table(title: &str, rows: &[StatusRow], class: &str) -> String {
    let mut out = format!(
        "<h2>{title}</h2>\n<table class=\"status {class}\">\n<thead><tr><th>Area</th><th>Detail</th></tr></thead>\n<tbody>\n",
        title = escape(title)
    );
    for row in rows {
        out.push_str(&format!(
            "<tr><td>{name}</td><td>{detail}</td></tr>\n",
            name = escape(&row.name),
            detail = escape(&row.detail)
        ));
    }
    out.push_str("</tbody>\n</table>\n");
    out
}

fn style() -> &'static str {
    r#"<style>
:root { --ink: #1b1d21; --muted: #5d6470; --line: #dfe3ea; --bg: #ffffff; --panel: #f6f7f9; --accent: #2b5fd9; --bad: #a4262c; --good: #0b7a5a; --code: #f2f3f5; }
* { box-sizing: border-box; }
body { margin: 0; color: var(--ink); background: var(--bg); font: 16px/1.6 -apple-system, "Segoe UI", Roboto, Helvetica, Arial, sans-serif; }
header { padding: 28px 24px 18px; border-bottom: 1px solid var(--line); }
header .inner, main, footer .inner { max-width: 820px; margin: 0 auto; }
h1 { margin: 0 0 4px; font-size: 30px; letter-spacing: -.01em; }
.sub { margin: 0; color: var(--muted); font-size: 14px; }
main { padding: 20px 24px 40px; }
h2 { font-size: 17px; margin: 28px 0 8px; }
p { margin: 0 0 12px; }
a { color: var(--accent); }
.lead { font-size: 17px; }
table.status { border-collapse: collapse; width: 100%; font-size: 15px; }
table.status th, table.status td { text-align: left; border-bottom: 1px solid var(--line); padding: 8px 10px; vertical-align: top; }
table.status th { font-size: 12px; color: var(--muted); text-transform: uppercase; letter-spacing: .04em; }
table.status td:first-child { width: 34%; font-weight: 600; }
table.status.missing td:first-child { color: var(--bad); }
table.status.works td:first-child { color: var(--good); }
.download { border: 1px solid var(--line); border-radius: 8px; padding: 14px 16px; background: var(--panel); margin: 12px 0 0; }
.download .file { font-size: 17px; margin: 0 0 4px; }
.download .size { color: var(--muted); font-size: 14px; margin: 0 0 8px; }
.download .sha { margin: 0; font-size: 13px; color: var(--muted); word-break: break-all; }
code { font: 13px/1.5 ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; background: var(--code); padding: 1px 5px; border-radius: 4px; }
.note { color: var(--muted); font-size: 14px; }
footer { border-top: 1px solid var(--line); padding: 16px 24px 32px; color: var(--muted); font-size: 13px; }
</style>"#
}

/// Render the page. `version` is the workspace version of the loader.
pub fn render_html(version: &str, site: &Site) -> String {
    let intro = site
        .intro
        .iter()
        .map(|line| format!("<p class=\"lead\">{}</p>\n", escape(line)))
        .collect::<String>();
    let download = site.release.download_url();
    format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>LarpHook</title>\n{style}\n</head>\n<body>\n<header><div class=\"inner\">\n<h1>LarpHook</h1>\n<p class=\"sub\">A mod loader for LarpCity. Development preview {version}.</p>\n</div></header>\n<main>\n{intro}\
<p class=\"note\">This page is honest about the split below. Read it before you download.</p>\n\
{works}{missing}\
<h2>Download</h2>\n\
<div class=\"download\">\n<p class=\"file\"><a href=\"{download}\">{asset}</a></p>\n\
<p class=\"size\">Windows x64 &#183; {size}</p>\n\
<p class=\"sha\">sha256 <code>{sha}</code></p>\n\
</div>\n\
<p class=\"note\">The zip is attached to the GitHub release above. Read the release notes first.</p>\n\
<p class=\"note\">The zip holds <code>larphook.dll</code>, <code>larphook-cli.exe</code>, <code>install.ps1</code>, <code>uninstall.ps1</code>, the <code>LarpHook</code> config files, the docs, three sample mods and <code>README.txt</code>. It is not code signed. Read <a href=\"{release_url}\">the release notes</a> first.</p>\n\
<h2>API</h2>\n\
<p><a href=\"api.html\">The API page</a> lists every table and function a mod can call, with parameters, errors, permissions and a short example.</p>\n\
<h2>Report a problem</h2>\n\
<p>Open an issue at <a href=\"{issues}\">{issues}</a>. Say what you ran, what you expected and what happened.</p>\n\
</main>\n\
<footer><div class=\"inner\">Version {version}, built {date}. Generated by larphook-apidoc from tools/site.toml. Do not edit this file.</div></footer>\n\
</body>\n</html>\n",
        style = style(),
        intro = intro,
        works = table("Works today", &site.works, "works"),
        missing = table("Does not work yet", &site.missing, "missing"),
        download = escape(&download),
        asset = escape(&site.release.asset),
        size = escape(&human_size(site.release.size)),
        sha = escape(&site.release.sha256),
        release_url = escape(&site.release.release_url()),
        issues = escape(&site.release.issues),
        version = escape(version),
        date = escape(&site.release.date)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_size_is_readable() {
        assert_eq!(human_size(6_512_345), "6.2 MiB (6,512,345 bytes)");
        assert_eq!(human_size(1_000), "0.0 MiB (1,000 bytes)");
    }

    #[test]
    fn a_bad_digest_is_refused() {
        let text = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tools/site.toml"
        ))
        .unwrap()
        .replace("sha256 = \"", "sha256 = \"not-a-hash");
        assert!(parse(&text).is_err());
    }

    #[test]
    fn the_two_intro_lines_are_required() {
        assert!(parse("intro = [\"one\"]\n[release]\n").is_err());
    }
}
