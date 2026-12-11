/* Copy catalogue.json into index.html.
 *
 * A browser cannot fetch a local JSON file from file://, so the page carries
 * the catalogue in a script block. Run this after any catalogue change:
 *
 *   node embed.js
 */

"use strict";

const fs = require("fs");
const path = require("path");

const dir = __dirname;
const cataloguePath = path.join(dir, "catalogue.json");
const indexPath = path.join(dir, "index.html");

const catalogue = JSON.parse(fs.readFileSync(cataloguePath, "utf8"));
const html = fs.readFileSync(indexPath, "utf8");

const start = "<!-- CATALOGUE:START -->";
const end = "<!-- CATALOGUE:END -->";
const from = html.indexOf(start);
const to = html.indexOf(end);
if (from === -1 || to === -1 || to < from) {
  console.error("index.html is missing the CATALOGUE markers");
  process.exit(1);
}

const block =
  start +
  '\n<script type="application/json" id="catalogue-data">' +
  JSON.stringify(catalogue) +
  "</script>\n" +
  end;

const next = html.slice(0, from) + block + html.slice(to + end.length);
fs.writeFileSync(indexPath, next);
console.log("embedded " + catalogue.items.length + " items into index.html");
