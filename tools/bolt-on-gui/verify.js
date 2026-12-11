/* Check the editor against the mod and against itself.
 *
 *   node verify.js
 *
 * Reads examples/bolt-on/main.lua, parses every add(...) call, and compares it
 * with catalogue.json. Also checks that index.html carries the same JSON and
 * that the page loads no network resource.
 */

"use strict";

const fs = require("fs");
const path = require("path");

const dir = __dirname;
const root = path.resolve(dir, "..", "..");
const mainPath = path.join(root, "examples", "bolt-on", "main.lua");
const cataloguePath = path.join(dir, "catalogue.json");
const indexPath = path.join(dir, "index.html");
const appPath = path.join(dir, "app.js");

const problems = [];
const catalogue = JSON.parse(fs.readFileSync(cataloguePath, "utf8"));
const source = fs.readFileSync(mainPath, "utf8");
const html = fs.readFileSync(indexPath, "utf8");
const app = fs.readFileSync(appPath, "utf8");

const langs = parseLuaAdds(source);
if (langs.length !== 47) {
  problems.push(`main.lua has ${langs.length} add() calls, expected 47`);
}
if (catalogue.items.length !== 47) {
  problems.push(`catalogue.json has ${catalogue.items.length} items, expected 47`);
}

const byId = new Map(catalogue.items.map((item) => [item.id, item]));
for (const entry of langs) {
  const item = byId.get(entry.id);
  if (!item) {
    problems.push(`missing item: ${entry.id}`);
    continue;
  }
  compare(entry.id, "slot", entry.slot, item.slot);
  compare(entry.id, "name", entry.name, item.name);
  compare(entry.id, "price", entry.price, item.price);
  compare(entry.id, "effect", entry.effect, item.effect);
  compare(entry.id, "tags", entry.tags, item.tags);
  compare(entry.id, "default", Boolean(entry.extra.default), Boolean(item.default));
  compare(entry.id, "cosmetic", Boolean(entry.extra.cosmetic), Boolean(item.cosmetic));
  compare(entry.id, "conditional", entry.extra.conditional || null, item.conditional || null);
}
for (const item of catalogue.items) {
  if (!langs.some((entry) => entry.id === item.id)) {
    problems.push(`catalogue.json has an item the mod does not: ${item.id}`);
  }
}

for (const slot of catalogue.slots) {
  if (!catalogue.families[slot]) {
    problems.push(`no family list for slot ${slot}`);
  }
}
if (new Set(catalogue.slots).size !== 9) {
  problems.push("slots are not nine unique names");
}

const embedded = readEmbeddedCatalogue(html);
if (!embedded) {
  problems.push("index.html has no catalogue block");
} else if (JSON.stringify(embedded) !== JSON.stringify(catalogue)) {
  problems.push("index.html holds a stale copy; run node embed.js");
}

if (/\b(fetch|XMLHttpRequest|WebSocket)\b/.test(app)) {
  problems.push("app.js makes a network request");
}
if (/https?:\/\//.test(html.replace(/<!--[\s\S]*?-->/g, ""))) {
  problems.push("index.html links to the network");
}
for (const id of ["family", "stance", "rounds", "slots", "stats", "changes", "net", "export", "copy", "reset"]) {
  if (!html.includes(`id="${id}"`)) {
    problems.push(`index.html has no #${id}`);
  }
}

const thumbsPath = path.join(dir, "thumbs.json");
const builtPath = path.join(dir, "bolt-on-editor.html");
if (!fs.existsSync(thumbsPath)) {
  problems.push("thumbs.json is missing; run py -3 make_thumbs.py");
} else {
  const raw = fs.readFileSync(thumbsPath, "utf8");
  const thumbs = JSON.parse(raw);
  const size = Buffer.byteLength(raw);
  if (size > 2 * 1024 * 1024) {
    problems.push(`thumbs.json is ${size} bytes, over the 2 MB budget`);
  }
  for (const item of catalogue.items) {
    if (!thumbs[item.id]) {
      problems.push(`no picture for ${item.id}`);
    }
  }
  if (!html.includes('id="thumb-data"')) {
    problems.push("index.html has no thumb-data block");
  }
  if (fs.existsSync(builtPath)) {
    const built = fs.readFileSync(builtPath, "utf8");
    if (!built.includes(raw.trim())) {
      problems.push("bolt-on-editor.html has stale pictures; run node build.js");
    }
  }
  console.log(`pictures: ${Object.keys(thumbs).length} thumbs, ${Math.round(size / 1024)} KiB`);
}

if (problems.length) {
  console.error(problems.join("\n"));
  process.exit(1);
}
console.log(`catalogue matches main.lua: ${langs.length} items, ${catalogue.slots.length} slots`);
console.log(`index.html carries the same JSON (${JSON.stringify(catalogue).length} bytes)`);
console.log("no network calls in app.js or index.html");

function compare(id, field, expected, actual) {
  if (JSON.stringify(expected) !== JSON.stringify(actual)) {
    problems.push(`${id}: ${field} is ${JSON.stringify(actual)}, the mod has ${JSON.stringify(expected)}`);
  }
}

function readEmbeddedCatalogue(text) {
  const match = text.match(
    /<script type="application\/json" id="catalogue-data">([\s\S]*?)<\/script>/
  );
  if (!match) {
    return null;
  }
  try {
    return JSON.parse(match[1]);
  } catch (error) {
    problems.push(`index.html catalogue is not JSON: ${error.message}`);
    return null;
  }
}

/* ---- a small reader for the add(...) calls in main.lua */

function parseLuaAdds(text) {
  const out = [];
  const call = /^add\(/gm;
  let match;
  while ((match = call.exec(text))) {
    const open = match.index + 3;
    const close = findClose(text, open);
    if (close === -1) {
      break;
    }
    call.lastIndex = close + 1;
    const args = splitTop(text.slice(open + 1, close));
    if (args.length < 5) {
      continue;
    }
    const slot = asString(args[0]);
    const key = asString(args[1]);
    const name = asString(args[2]);
    const price = Number(args[3].trim());
    const effect = asTable(args[4]);
    const extra = args[5] ? asTable(args[5]) : {};
    out.push({
      id: `${slot}.${key}`,
      slot,
      name,
      price,
      effect,
      tags: Array.isArray(extra.tags) ? extra.tags : [],
      extra,
    });
  }
  return out;
}

function findClose(text, openIndex) {
  let depth = 0;
  let quote = null;
  for (let i = openIndex; i < text.length; i += 1) {
    const ch = text[i];
    if (quote) {
      if (ch === "\\") {
        i += 1;
      } else if (ch === quote) {
        quote = null;
      }
      continue;
    }
    if (ch === '"' || ch === "'") {
      quote = ch;
    } else if (ch === "(") {
      depth += 1;
    } else if (ch === ")") {
      depth -= 1;
      if (depth === 0) {
        return i;
      }
    }
  }
  return -1;
}

function splitTop(text) {
  const parts = [];
  let depth = 0;
  let quote = null;
  let start = 0;
  for (let i = 0; i < text.length; i += 1) {
    const ch = text[i];
    if (quote) {
      if (ch === "\\") {
        i += 1;
      } else if (ch === quote) {
        quote = null;
      }
      continue;
    }
    if (ch === '"' || ch === "'") {
      quote = ch;
    } else if (ch === "{" || ch === "(") {
      depth += 1;
    } else if (ch === "}" || ch === ")") {
      depth -= 1;
    } else if (ch === "," && depth === 0) {
      parts.push(text.slice(start, i));
      start = i + 1;
    }
  }
  parts.push(text.slice(start));
  return parts.map((part) => part.trim());
}

function asString(text) {
  const match = text.trim().match(/^["'](.*)["']$/);
  return match ? match[1] : null;
}

function asTable(text) {
  const trimmed = text.trim();
  if (trimmed === "nil" || trimmed === "") {
    return {};
  }
  if (trimmed[0] !== "{" || trimmed[trimmed.length - 1] !== "}") {
    return {};
  }
  const out = {};
  const list = [];
  splitTop(trimmed.slice(1, -1)).forEach((entry) => {
    if (!entry) {
      return;
    }
    const eq = topEquals(entry);
    if (eq === -1) {
      list.push(parseValue(entry));
      return;
    }
    const key = entry.slice(0, eq).trim();
    const value = entry.slice(eq + 1).trim();
    out[key] = parseValue(value);
  });
  return Object.keys(out).length || !list.length ? out : list;
}

function topEquals(entry) {
  let depth = 0;
  let quote = null;
  for (let i = 0; i < entry.length; i += 1) {
    const ch = entry[i];
    if (quote) {
      if (ch === quote) {
        quote = null;
      }
      continue;
    }
    if (ch === '"' || ch === "'") {
      quote = ch;
    } else if (ch === "{" || ch === "(") {
      depth += 1;
    } else if (ch === "}" || ch === ")") {
      depth -= 1;
    } else if (ch === "=" && depth === 0) {
      return i;
    }
  }
  return -1;
}

function parseValue(value) {
  if (value.startsWith("{")) {
    return asTable(value);
  }
  if (/^["']/.test(value)) {
    return asString(value);
  }
  if (value === "true") {
    return true;
  }
  if (value === "false") {
    return false;
  }
  const num = Number(value);
  return Number.isFinite(num) ? num : value;
}
