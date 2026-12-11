// Build one self-contained HTML file from index.html, style.css, logic.js and
// app.js. The result opens from file:// with no server and no missing files.
//
// Usage: node build.js

const fs = require("node:fs");
const path = require("node:path");

const here = __dirname;
const read = (name) => fs.readFileSync(path.join(here, name), "utf8");

let html = read("index.html");

const style = read("style.css");
html = html.replace(
  '<link rel="stylesheet" href="style.css">',
  `<style>\n${style}\n</style>`,
);

for (const name of ["logic.js", "app.js"]) {
  const code = read(name);
  const tag = `<script src="${name}"></script>`;
  if (!html.includes(tag)) {
    throw new Error(`index.html has no ${tag}`);
  }
  html = html.replace(tag, `<script>\n${code}\n</script>`);
}

const thumbsPath = path.join(here, "thumbs.json");
if (fs.existsSync(thumbsPath)) {
  const thumbs = fs.readFileSync(thumbsPath, "utf8").trim();
  const block = /<!-- THUMBS:START -->[\s\S]*?<!-- THUMBS:END -->/;
  if (!block.test(html)) {
    throw new Error("index.html has no THUMBS block");
  }
  html = html.replace(
    block,
    () =>
      `<!-- THUMBS:START -->\n<script type="application/json" id="thumb-data">${thumbs}</script>\n<!-- THUMBS:END -->`,
  );
} else {
  console.warn("no thumbs.json; the editor will show no pictures");
}

const leftovers = html.match(/(?:src|href)="[^"#]+\.(?:js|css)"/g);
if (leftovers) {
  throw new Error(`still links to files: ${leftovers.join(", ")}`);
}

const out = path.join(here, "bolt-on-editor.html");
fs.writeFileSync(out, html);
console.log(`wrote ${path.relative(process.cwd(), out)} (${html.length} bytes)`);
