/* Bolt-On loadout editor: page wiring only. The maths live in logic.js. */

(function () {
  "use strict";

  var CATALOGUE = readCatalogue();
  if (!CATALOGUE) {
    return;
  }

  var THUMBS = readThumbs();
  var LOGIC = window.BoltOnLogic;
  if (!LOGIC) {
    document.body.textContent = "logic.js did not load.";
    return;
  }
  var mod = LOGIC.make(CATALOGUE);
  var FIELDS = LOGIC.FIELDS;
  var BASE = LOGIC.BASE;
  var ABSOLUTE = LOGIC.ABSOLUTE;
  var LOWER_IS_BETTER = LOGIC.LOWER_IS_BETTER;
  var STORE_KEY = "bolt-on-loadout-v1";
  var FAMILIES = ["pistol", "smg", "rifle", "sniper", "lmg", "shotgun"];

  var state = loadState();
  var els = {
    family: document.getElementById("family"),
    stance: document.getElementById("stance"),
    rounds: document.getElementById("rounds"),
    slots: document.getElementById("slots"),
    stats: document.getElementById("stats"),
    changes: document.getElementById("changes"),
    net: document.getElementById("net"),
    price: document.getElementById("price"),
    conflict: document.getElementById("conflict"),
    status: document.getElementById("status"),
    exportButton: document.getElementById("export"),
    copyButton: document.getElementById("copy"),
    resetButton: document.getElementById("reset"),
    exportBox: document.getElementById("export-box"),
    exportText: document.getElementById("export-text")
  };

  bind();
  render();

  function readThumbs() {
    var node = document.getElementById("thumb-data");
    if (!node) {
      return {};
    }
    try {
      return JSON.parse(node.textContent || "{}");
    } catch (error) {
      return {};
    }
  }

  function readCatalogue() {
    var node = document.getElementById("catalogue-data");
    if (!node) {
      document.body.textContent = "The catalogue block is missing from index.html. Run node embed.js.";
      return null;
    }
    try {
      var data = JSON.parse(node.textContent);
      if (!data || !Array.isArray(data.items) || !Array.isArray(data.slots)) {
        throw new Error("catalogue has no items or slots");
      }
      return data;
    } catch (error) {
      document.body.textContent = "The catalogue block is not valid JSON: " + error.message;
      return null;
    }
  }

  function defaults() {
    return { family: "rifle", stance: "aim", rounds: 30, items: {} };
  }

  function loadState() {
    var raw = null;
    try {
      raw = window.localStorage.getItem(STORE_KEY);
    } catch (error) {
      return defaults();
    }
    if (!raw) {
      return defaults();
    }
    try {
      var saved = JSON.parse(raw);
      var out = defaults();
      if (FAMILIES.indexOf(saved.family) !== -1) {
        out.family = saved.family;
      }
      if (LOGIC.STANCES.indexOf(saved.stance) !== -1) {
        out.stance = saved.stance;
      }
      if (Number.isFinite(saved.rounds) && saved.rounds >= 1) {
        out.rounds = Math.floor(saved.rounds);
      }
      if (saved.items && typeof saved.items === "object") {
        CATALOGUE.slots.forEach(function (slot) {
          var id = saved.items[slot];
          if (typeof id === "string" && mod.fits(id, out.family)) {
            out.items[slot] = id;
          }
        });
      }
      return out;
    } catch (error) {
      return defaults();
    }
  }

  function saveState() {
    try {
      window.localStorage.setItem(STORE_KEY, JSON.stringify(state));
    } catch (error) {
      /* A private window can refuse storage. The editor still works. */
    }
  }

  function bind() {
    els.family.value = state.family;
    els.stance.value = state.stance;
    els.rounds.value = String(state.rounds || 30);

    els.family.addEventListener("change", function () {
      state.family = els.family.value;
      CATALOGUE.slots.forEach(function (slot) {
        if (state.items[slot] && !mod.fits(state.items[slot], state.family)) {
          delete state.items[slot];
        }
      });
      persistAndRender();
    });

    els.stance.addEventListener("change", function () {
      state.stance = els.stance.value;
      persistAndRender();
    });

    els.rounds.addEventListener("input", function () {
      var value = Number(els.rounds.value);
      state.rounds = Number.isFinite(value) && value >= 1 ? Math.floor(value) : null;
      persistAndRender();
    });

    els.resetButton.addEventListener("click", function () {
      state.items = {};
      state.rounds = 30;
      els.rounds.value = "30";
      persistAndRender();
      setStatus("Reset. Every slot is stock again.");
    });

    els.exportButton.addEventListener("click", exportConfig);
    els.copyButton.addEventListener("click", copySummary);
  }

  function persistAndRender() {
    saveState();
    render();
  }

  function render() {
    renderSlots();
    var stats = mod.plan(state);
    renderStats(stats);
    renderLog(stats);
    renderConflict();
    els.price.textContent = String(stats.price);
  }

  function renderSlots() {
    els.slots.textContent = "";
    CATALOGUE.slots.forEach(function (slot) {
      var wrap = document.createElement("div");
      wrap.className = "slot";

      var current = mod.byId[state.items[slot]];
      var shown = current || defaultItem(slot);
      var thumb = shown ? THUMBS[shown.id] : null;
      if (thumb) {
        var picture = document.createElement("img");
        picture.className = "thumb";
        picture.src = thumb;
        picture.alt = shown.name;
        picture.width = 200;
        picture.height = 150;
        wrap.appendChild(picture);
      }

      var label = document.createElement("span");
      label.textContent = slot;

      var row = document.createElement("div");
      row.className = "row";

      var select = document.createElement("select");
      select.id = "slot-" + slot;
      select.setAttribute("aria-label", slot + " part");
      var stock = document.createElement("option");
      stock.value = "";
      stock.textContent = "Stock (none)";
      select.appendChild(stock);

      itemsFor(slot).forEach(function (item) {
        var option = document.createElement("option");
        option.value = item.id;
        option.textContent = item.name;
        select.appendChild(option);
      });

      select.value = state.items[slot] || "";
      select.addEventListener("change", function () {
        if (select.value) {
          state.items[slot] = select.value;
        } else {
          delete state.items[slot];
        }
        persistAndRender();
      });

      var cost = document.createElement("span");
      cost.className = "cost";
      cost.textContent = current && current.price ? String(current.price) : "0";

      row.appendChild(select);
      row.appendChild(cost);

      wrap.appendChild(label);
      wrap.appendChild(row);
      if (current) {
        var trade = document.createElement("div");
        trade.className = "trade";
        trade.textContent = mod.tradeHints(current);
        wrap.appendChild(trade);
      }
      els.slots.appendChild(wrap);
    });
  }

  function defaultItem(slot) {
    return CATALOGUE.items.find(function (item) {
      return item.slot === slot && item.default;
    });
  }

  function itemsFor(slot) {
    return CATALOGUE.items
      .filter(function (item) {
        return item.slot === slot && mod.fits(item.id, state.family);
      })
      .sort(function (a, b) {
        if (a.price !== b.price) {
          return a.price - b.price;
        }
        return a.id < b.id ? -1 : 1;
      });
  }

  function renderStats(stats) {
    els.stats.textContent = "";
    FIELDS.forEach(function (pair) {
      var field = pair[0];
      var change = stats[field] - BASE[field];
      var row = document.createElement("tr");

      var name = document.createElement("td");
      name.textContent = pair[1];

      var value = document.createElement("td");
      value.className = "num";
      value.textContent = ABSOLUTE[field] ? stats[field].toFixed(2) : String(stats[field]);

      var delta = document.createElement("td");
      delta.className = "change";
      if (change === 0) {
        delta.textContent = "0";
        delta.classList.add("flat");
      } else {
        var good = LOWER_IS_BETTER[field] ? change < 0 : change > 0;
        delta.textContent = (change >= 0 ? "+" : "") + (ABSOLUTE[field] ? change.toFixed(2) : Math.round(change));
        delta.classList.add(good ? "up" : "down");
      }

      row.appendChild(name);
      row.appendChild(value);
      row.appendChild(delta);
      els.stats.appendChild(row);
    });

    if (stats.rounds) {
      var roundsRow = document.createElement("tr");
      var roundsName = document.createElement("td");
      roundsName.textContent = "rounds";
      var roundsValue = document.createElement("td");
      roundsValue.className = "num";
      roundsValue.textContent = String(stats.rounds);
      var roundsDelta = document.createElement("td");
      roundsDelta.className = "change flat";
      roundsDelta.textContent = "from " + state.rounds;
      roundsRow.appendChild(roundsName);
      roundsRow.appendChild(roundsValue);
      roundsRow.appendChild(roundsDelta);
      els.stats.appendChild(roundsRow);
    }
  }

  function renderLog(stats) {
    var lines = mod.chosenItems(state).map(function (item) {
      return "change " + item.id + ": " + mod.itemChanges(item).join(", ");
    });
    els.changes.textContent = lines.length ? lines.join("\n") : "No part fitted.";
    els.net.textContent = mod.netLine(stats);
  }

  function renderConflict() {
    var found = mod.conflicts(state);
    Array.prototype.forEach.call(els.slots.querySelectorAll(".slot"), function (node) {
      node.classList.remove("bad");
    });
    if (!found.length) {
      els.conflict.hidden = true;
      els.conflict.textContent = "";
      els.exportButton.disabled = false;
      return;
    }
    els.conflict.hidden = false;
    els.conflict.textContent = found
      .map(function (pair) {
        return pair.a + " and " + pair.b + ": " + pair.reason;
      })
      .join(" ");
    els.exportButton.disabled = true;
    found.forEach(function (pair) {
      [pair.a, pair.b].forEach(function (id) {
        var item = mod.byId[id];
        if (!item) {
          return;
        }
        var select = document.getElementById("slot-" + item.slot);
        if (select && select.parentNode.parentNode) {
          select.parentNode.parentNode.classList.add("bad");
        }
      });
    });
  }

  function exportConfig() {
    if (mod.conflicts(state).length) {
      setStatus("Fix the conflict before you export.");
      return;
    }
    var text = mod.configText(state);
    els.exportText.value = text;
    els.exportBox.hidden = false;
    els.exportBox.open = true;
    var blob = new Blob([text], { type: "text/plain;charset=utf-8" });
    var url = URL.createObjectURL(blob);
    var link = document.createElement("a");
    link.href = url;
    link.download = "config.toml";
    document.body.appendChild(link);
    link.click();
    document.body.removeChild(link);
    setTimeout(function () {
      URL.revokeObjectURL(url);
    }, 1000);
    setStatus("config.toml written. Copy the text below if the download did not start.");
  }

  function copySummary() {
    var text = mod.summaryText(state);
    if (navigator.clipboard && navigator.clipboard.writeText) {
      navigator.clipboard.writeText(text).then(function () {
        setStatus("Summary copied.");
      }, function () {
        fallbackCopy(text);
      });
      return;
    }
    fallbackCopy(text);
  }

  function fallbackCopy(text) {
    els.exportText.value = text;
    els.exportBox.hidden = false;
    els.exportBox.open = true;
    els.exportText.select();
    try {
      document.execCommand("copy");
      setStatus("Summary copied.");
    } catch (error) {
      setStatus("Copy the text from the box below.");
    }
  }

  function setStatus(message) {
    els.status.textContent = message;
  }
})();
