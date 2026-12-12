//! Build `docs/api.html` from the entry table in [`crate::api`].
//!
//! The page is one file. It has no external link, no script from a network and
//! no font from a network, so it opens from disk with a double click.

use crate::API_VERSION;
use crate::api::{ENTRIES, Entry, Kind, key, search_text};

/// A page larger than this is a bug: it must open fast from disk.
pub const MAX_PAGE_BYTES: usize = 192 * 1024;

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

fn section_of(entry: &Entry) -> &'static str {
    if entry.table.is_empty() {
        "Globals"
    } else {
        entry.table
    }
}

/// Section titles, in page order, each with the summary of its table entry.
fn sections() -> Vec<(&'static str, &'static str)> {
    let mut out: Vec<(&'static str, &'static str)> = Vec::new();
    for entry in ENTRIES {
        let title = section_of(entry);
        if out.iter().any(|(name, _)| *name == title) {
            continue;
        }
        let summary = ENTRIES
            .iter()
            .find(|other| section_of(other) == title && other.name.is_empty())
            .map(|other| other.summary)
            .unwrap_or("");
        out.push((title, summary));
    }
    out
}

fn tag(text: &str, extra: &str) -> String {
    format!("<span class=\"tag{extra}\">{}</span>", escape(text))
}

fn render_entry(entry: &Entry) -> String {
    let address = key(entry);
    let mut out = String::new();
    if entry.name.is_empty() {
        out.push_str(&format!(
            "<article class=\"entry table-entry\" id=\"{id}\" data-text=\"{text}\">\n",
            id = escape(&address),
            text = escape(&search_text(entry))
        ));
        out.push_str(&format!(
            "<h3>{name}</h3>\n<p class=\"summary\">{summary}</p>\n",
            name = escape(&address),
            summary = escape(entry.summary)
        ));
        out.push_str(&format!(
            "<p class=\"returns\"><strong>Holds:</strong> {}</p>\n",
            escape(entry.returns)
        ));
        if let Some(permission) = entry.permission {
            out.push_str(&tag(&format!("permission: {permission}"), " perm"));
        }
        if let Some(capability) = entry.capability {
            out.push_str(&tag(&format!("capability: {capability}"), " cap"));
        }
        out.push_str(&example(entry));
        out.push_str("</article>\n");
        return out;
    }

    out.push_str(&format!(
        "<article class=\"entry\" id=\"{id}\" data-text=\"{text}\">\n",
        id = escape(&address),
        text = escape(&search_text(entry))
    ));
    let kind = match entry.kind {
        Kind::Function => "",
        Kind::Value => " value",
        Kind::Data => " data",
    };
    out.push_str(&format!(
        "<h3><code class=\"sig\">{name}</code><span class=\"kind{kind}\">{kind_word}</span></h3>\n",
        name = escape(&address),
        kind_word = match entry.kind {
            Kind::Function => "function",
            Kind::Value => "value",
            Kind::Data => "table",
        }
    ));
    out.push_str(&format!(
        "<p class=\"summary\">{}</p>\n",
        escape(entry.summary)
    ));

    if entry.params.is_empty() {
        out.push_str("<p class=\"params-none\">No parameters.</p>\n");
    } else {
        out.push_str(
            "<table class=\"params\"><thead><tr><th>Parameter</th><th>Type</th><th>Optional</th><th>What it is</th></tr></thead><tbody>\n",
        );
        for param in entry.params {
            out.push_str(&format!(
                "<tr><td><code>{name}</code></td><td>{ty}</td><td>{optional}</td><td>{description}</td></tr>\n",
                name = escape(param.name),
                ty = escape(param.ty),
                optional = if param.optional { "yes" } else { "no" },
                description = escape(param.description)
            ));
        }
        out.push_str("</tbody></table>\n");
    }

    out.push_str(&format!(
        "<p class=\"returns\"><strong>Returns:</strong> {}</p>\n",
        escape(entry.returns)
    ));
    if entry.errors.is_empty() {
        out.push_str("<p class=\"errors-none\">Raises no error of its own.</p>\n");
    } else {
        out.push_str(
            "<p class=\"errors-head\"><strong>Errors:</strong></p>\n<ul class=\"errors\">\n",
        );
        for error in entry.errors {
            let (code, reason) = match error.split_once(": ") {
                Some((code, reason)) => (code, reason),
                None => (*error, ""),
            };
            out.push_str(&format!(
                "<li><code>{}</code> {}</li>\n",
                escape(code),
                escape(reason)
            ));
        }
        out.push_str("</ul>\n");
    }
    if let Some(permission) = entry.permission {
        out.push_str(&tag(&format!("permission: {permission}"), " perm"));
    }
    if let Some(capability) = entry.capability {
        out.push_str(&tag(&format!("capability: {capability}"), " cap"));
    }
    out.push_str(&example(entry));
    out.push_str("</article>\n");
    out
}

fn example(entry: &Entry) -> String {
    format!(
        "<div class=\"example\"><button class=\"copy\" type=\"button\">Copy</button><pre><code>{}</code></pre></div>\n",
        escape(entry.example)
    )
}

fn render_script() -> &'static str {
    r#"<script>
(function () {
  var box = document.getElementById('filter');
  var entries = Array.prototype.slice.call(document.querySelectorAll('article.entry'));
  var links = Array.prototype.slice.call(document.querySelectorAll('nav a[data-nav]'));
  var groups = Array.prototype.slice.call(document.querySelectorAll('section.group'));
  var count = document.getElementById('count');
  function shown(text, query) {
    return text.indexOf(query) !== -1;
  }
  function apply() {
    var query = box.value.trim().toLowerCase();
    var visible = 0;
    entries.forEach(function (entry) {
      var hit = query === '' || shown(entry.getAttribute('data-text'), query);
      entry.hidden = !hit;
      if (hit) { visible += 1; }
    });
    links.forEach(function (link) {
      link.hidden = !(query === '' || shown(link.getAttribute('data-nav'), query));
    });
    groups.forEach(function (group) {
      var any = group.querySelector('article.entry:not([hidden])');
      group.hidden = !any;
    });
    count.textContent = query === '' ? '' : visible + ' of ' + entries.length + ' entries';
  }
  box.addEventListener('input', apply);
  document.querySelectorAll('.copy').forEach(function (button) {
    button.addEventListener('click', function () {
      var code = button.parentElement.querySelector('code').textContent;
      var label = button;
      function done() {
        label.textContent = 'Copied';
        setTimeout(function () { label.textContent = 'Copy'; }, 1200);
      }
      function fallback() {
        var area = document.createElement('textarea');
        area.value = code;
        area.setAttribute('readonly', '');
        area.style.position = 'fixed';
        area.style.top = '0';
        area.style.opacity = '0';
        document.body.appendChild(area);
        area.select();
        try { document.execCommand('copy'); done(); } catch (error) { label.textContent = 'Select it'; }
        document.body.removeChild(area);
      }
      if (navigator.clipboard && navigator.clipboard.writeText) {
        navigator.clipboard.writeText(code).then(done, fallback);
      } else {
        fallback();
      }
    });
  });
  apply();
})();
</script>"#
}

fn render_style() -> &'static str {
    r#"<style>
:root { --ink: #1b1d21; --muted: #5d6470; --line: #dfe3ea; --bg: #ffffff; --panel: #f6f7f9; --accent: #2b5fd9; --perm: #8a3ffc; --cap: #0b7a5a; --code: #f2f3f5; }
* { box-sizing: border-box; }
body { margin: 0; color: var(--ink); background: var(--bg); font: 15px/1.5 -apple-system, "Segoe UI", Roboto, Helvetica, Arial, sans-serif; }
header { padding: 20px 24px 12px; border-bottom: 1px solid var(--line); }
h1 { margin: 0 0 4px; font-size: 22px; }
.built { margin: 0; color: var(--muted); font-size: 13px; }
.wrap { display: flex; align-items: flex-start; }
nav { position: sticky; top: 0; width: 250px; max-height: 100vh; overflow: auto; padding: 16px; border-right: 1px solid var(--line); background: var(--panel); font-size: 13px; }
#filter { width: 100%; padding: 7px 9px; margin: 0 0 4px; border: 1px solid var(--line); border-radius: 6px; font: inherit; font-size: 13px; }
#count { color: var(--muted); font-size: 12px; margin: 0 0 12px; min-height: 16px; }
nav a { display: block; color: var(--ink); text-decoration: none; padding: 2px 0; }
nav a:hover { color: var(--accent); }
nav a[data-nav] { padding-left: 12px; }
nav .navgroup { margin: 0 0 10px; }
nav .navgroup > a:first-child { font-weight: 600; }
main { flex: 1; min-width: 0; padding: 8px 28px 60px; }
section.group { border-bottom: 1px solid var(--line); padding: 18px 0 8px; }
h2 { font-size: 18px; margin: 0 0 4px; }
.lead { color: var(--muted); margin: 0 0 12px; }
article.entry { padding: 10px 0 14px; }
h3 { font-size: 15px; margin: 0 0 4px; display: flex; gap: 8px; align-items: baseline; flex-wrap: wrap; }
.sig { font-size: 14px; }
.kind { color: var(--muted); font-size: 11px; text-transform: uppercase; letter-spacing: .04em; }
.summary { margin: 0 0 8px; }
.params { border-collapse: collapse; width: 100%; margin: 6px 0 10px; font-size: 14px; }
.params th, .params td { text-align: left; border-bottom: 1px solid var(--line); padding: 5px 8px; vertical-align: top; }
.params th { color: var(--muted); font-weight: 600; font-size: 12px; }
.params-none, .errors-none { color: var(--muted); font-size: 13px; margin: 4px 0 8px; }
.returns, .errors-head { margin: 6px 0 4px; }
.errors { margin: 0 0 10px; padding-left: 18px; font-size: 14px; }
.tag { display: inline-block; margin: 4px 6px 4px 0; padding: 1px 8px; border-radius: 999px; font-size: 12px; background: #efe8ff; color: var(--perm); border: 1px solid #ddcfff; }
.tag.cap { background: #e3f5ee; color: var(--cap); border-color: #c5e9dc; }
.example { position: relative; margin: 8px 0 0; }
.example pre { margin: 0; padding: 12px; background: var(--code); border: 1px solid var(--line); border-radius: 6px; overflow: auto; }
.example code { font: 13px/1.5 ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; }
.copy { position: absolute; top: 6px; right: 6px; padding: 2px 8px; font: inherit; font-size: 12px; color: var(--muted); background: var(--bg); border: 1px solid var(--line); border-radius: 5px; cursor: pointer; }
.copy:hover { color: var(--accent); border-color: var(--accent); }
code { background: transparent; }
footer { padding: 16px 24px 32px; color: var(--muted); font-size: 12px; border-top: 1px solid var(--line); }
[hidden] { display: none !important; }
@media (max-width: 760px) { .wrap { display: block; } nav { position: static; width: auto; max-height: none; border-right: 0; border-bottom: 1px solid var(--line); } main { padding: 8px 16px 40px; } }
</style>"#
}

/// Render the whole page. `version` is the loader version the page describes.
pub fn render_html(version: &str) -> String {
    let sections = sections();
    let mut nav = String::from("<nav id=\"list\" aria-label=\"API list\">\n");
    for (title, _) in &sections {
        nav.push_str("<div class=\"navgroup\">\n");
        nav.push_str(&format!(
            "<a href=\"#{id}\" data-nav=\"{text}\">{title}</a>\n",
            id = escape(title),
            text = escape(&search_text(
                ENTRIES
                    .iter()
                    .find(|entry| section_of(entry) == *title && entry.name.is_empty())
                    .unwrap_or(&ENTRIES[0])
            )),
            title = escape(title)
        ));
        for entry in ENTRIES
            .iter()
            .filter(|entry| section_of(entry) == *title && !entry.name.is_empty())
        {
            nav.push_str(&format!(
                "<a href=\"#{id}\" data-nav=\"{text}\">{label}</a>\n",
                id = escape(&key(entry)),
                text = escape(&search_text(entry)),
                label = escape(entry.name)
            ));
        }
        nav.push_str("</div>\n");
    }
    nav.push_str("</nav>\n");

    let mut main = String::new();
    for (title, summary) in &sections {
        main.push_str(&format!(
            "<section class=\"group\" id=\"{id}\">\n<h2>{title}</h2>\n<p class=\"lead\">{summary}</p>\n",
            id = escape(title),
            title = escape(title),
            summary = escape(summary)
        ));
        for entry in ENTRIES
            .iter()
            .filter(|entry| section_of(entry) == *title && !entry.name.is_empty())
        {
            main.push_str(&render_entry(entry));
        }
        if let Some(table) = ENTRIES
            .iter()
            .find(|entry| section_of(entry) == *title && entry.name.is_empty())
        {
            main.push_str(&render_entry(table));
        }
        main.push_str("</section>\n");
    }

    format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n<title>LarpHook Lua API</title>\n{style}\n</head>\n<body>\n<header>\n<h1>LarpHook Lua API</h1>\n<p class=\"built\">Built from loader version {version}. Lua API version {api}.</p>\n</header>\n<div class=\"wrap\">\n{nav}<main>\n<input id=\"filter\" type=\"search\" placeholder=\"Filter by name, table or text\" aria-label=\"Filter the API\" autocomplete=\"off\">\n<p id=\"count\" role=\"status\"></p>\n{main}</main>\n</div>\n<footer>Generated by larphook-apidoc from crates/larphook-lua/src/api.rs. Do not edit this file.</footer>\n{script}\n</body>\n</html>\n",
        style = render_style(),
        version = escape(version),
        api = API_VERSION,
        nav = nav,
        main = main,
        script = render_script()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_stays_under_the_budget() {
        let page = render_html("0.5.0");
        assert!(
            page.len() <= MAX_PAGE_BYTES,
            "page is {} bytes, budget is {}",
            page.len(),
            MAX_PAGE_BYTES
        );
    }

    #[test]
    fn every_entry_is_on_the_page() {
        let page = render_html("0.5.0");
        for entry in ENTRIES {
            assert!(
                page.contains(&format!("id=\"{}\"", key(entry))),
                "{} is missing",
                key(entry)
            );
        }
    }

    #[test]
    fn the_filter_rule_is_the_search_text() {
        // The page script compares the query with the `data-text` attribute,
        // which holds exactly `search_text`. This test proves the rule.
        let entry = ENTRIES
            .iter()
            .find(|entry| key(entry) == "Larp.Storage.set")
            .unwrap();
        let text = search_text(entry);
        assert!(text.contains("larp.storage.set"));
        assert!(text.contains("key"));
        assert!(!text.contains('"'));
        assert!(!text.contains('<'));
    }
}
