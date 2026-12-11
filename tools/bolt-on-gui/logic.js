/* Pure loadout maths for the Bolt-On editor. No DOM, so Node can test it.
 *
 * Mirrors examples/bolt-on/main.lua: percent effects add to a stock 100, zoom
 * and pen are absolute values, and a stance adds the conditional effects.
 */

(function (root) {
  "use strict";

  var FIELDS = [
    ["damage", "damage"],
    ["rate", "rate"],
    ["recoil", "recoil"],
    ["spread", "spread"],
    ["range", "range"],
    ["ads", "aim"],
    ["reload", "reload"],
    ["noise", "noise"],
    ["capacity", "capacity"],
    ["move", "move"],
    ["zoom", "zoom"],
    ["pen", "pen"]
  ];
  var ABSOLUTE = { zoom: true, pen: true };
  var LOWER_IS_BETTER = { recoil: true, spread: true, ads: true, reload: true, noise: true };
  var BASE = {
    damage: 100, rate: 100, recoil: 100, spread: 100, range: 100, ads: 100,
    reload: 100, noise: 100, capacity: 100, move: 100, zoom: 1, pen: 1
  };
  var STANCES = ["aim", "hip", "braced"];

  function signed(value, digits) {
    if (digits) {
      return (value >= 0 ? "+" : "") + value.toFixed(digits);
    }
    return (value >= 0 ? "+" : "") + Math.round(value);
  }

  function make(catalogue) {
    var byId = {};
    catalogue.items.forEach(function (item) {
      byId[item.id] = item;
    });

    function fits(id, family) {
      var item = byId[id];
      if (!item) {
        return false;
      }
      var list = catalogue.families[item.slot] || [];
      return list.indexOf(family) !== -1;
    }

    function apply(stats, effect) {
      Object.keys(effect || {}).forEach(function (field) {
        if (ABSOLUTE[field]) {
          stats[field] = effect[field];
        } else {
          stats[field] = (stats[field] || 0) + effect[field];
        }
      });
    }

    function chosenItems(state) {
      var out = [];
      catalogue.slots.forEach(function (slot) {
        var item = byId[state.items[slot]];
        if (item) {
          out.push(item);
        }
      });
      return out;
    }

    function plan(state) {
      var stats = Object.assign({}, BASE);
      chosenItems(state).forEach(function (item) {
        apply(stats, item.effect);
        var conditional = item.conditional && item.conditional[state.stance];
        if (conditional) {
          apply(stats, conditional);
        }
      });
      if (state.rounds) {
        stats.rounds = Math.max(1, Math.floor((state.rounds * stats.capacity) / 100));
      }
      stats.price = chosenItems(state).reduce(function (sum, item) {
        return sum + item.price;
      }, 0);
      return stats;
    }

    function conflicts(state) {
      return catalogue.conflicts.filter(function (pair) {
        return picked(state, pair.a) && picked(state, pair.b);
      });
    }

    function picked(state, id) {
      var item = byId[id];
      return Boolean(item && state.items[item.slot] === id);
    }

    function changeOf(field, raw) {
      return ABSOLUTE[field] ? raw - BASE[field] : raw;
    }

    function itemChanges(item) {
      var parts = [];
      FIELDS.forEach(function (pair) {
        var field = pair[0];
        if (!(field in item.effect)) {
          return;
        }
        var change = changeOf(field, item.effect[field]);
        if (change === 0) {
          return;
        }
        parts.push(pair[1] + " " + signed(change, ABSOLUTE[field] ? 2 : 0));
      });
      if (item.price > 0) {
        parts.push("price " + item.price);
      }
      return parts;
    }

    function netLine(stats) {
      var parts = [];
      FIELDS.forEach(function (pair) {
        var field = pair[0];
        var change = stats[field] - BASE[field];
        if (change === 0) {
          return;
        }
        parts.push(pair[1] + " " + signed(change, ABSOLUTE[field] ? 2 : 0));
      });
      return "net vs stock: " + (parts.length ? parts.join(", ") : "none");
    }

    function tradeHints(item) {
      var best = null;
      var worst = null;
      FIELDS.forEach(function (pair) {
        var field = pair[0];
        if (!(field in item.effect)) {
          return;
        }
        var change = changeOf(field, item.effect[field]);
        if (change === 0) {
          return;
        }
        var good = LOWER_IS_BETTER[field] ? change < 0 : change > 0;
        var entry = {
          text: pair[1] + " " + signed(change, ABSOLUTE[field] ? 2 : 0),
          size: Math.abs(change)
        };
        if (good && (!best || entry.size > best.size)) {
          best = entry;
        }
        if (!good && (!worst || entry.size > worst.size)) {
          worst = entry;
        }
      });
      var out = [];
      if (best) {
        out.push("best " + best.text);
      }
      if (worst) {
        out.push("worst " + worst.text);
      }
      if (item.conditional) {
        out.push("only when " + Object.keys(item.conditional).join(" or "));
      }
      return out.length ? out.join(" · ") : "no stat change";
    }

    function configText(state) {
      var lines = ["# Bolt-On loadout. Written by tools/bolt-on-gui.", 'family = "' + state.family + '"'];
      if (state.rounds) {
        lines.push("rounds = " + state.rounds);
      }
      var chosen = chosenItems(state);
      if (chosen.length) {
        lines.push("", "[items]");
        catalogue.slots.forEach(function (slot) {
          if (state.items[slot]) {
            lines.push(slot + ' = "' + state.items[slot] + '"');
          }
        });
      }
      return lines.join("\n") + "\n";
    }

    function summaryText(state) {
      var stats = plan(state);
      var lines = ["Bolt-On loadout (" + state.family + ", " + state.stance + ")"];
      lines.push(
        FIELDS.map(function (pair) {
          var field = pair[0];
          return pair[1] + " " + (ABSOLUTE[field] ? stats[field].toFixed(2) : stats[field]);
        }).join("  ")
      );
      if (stats.rounds) {
        lines.push("rounds " + stats.rounds);
      }
      lines.push("price " + stats.price);
      chosenItems(state).forEach(function (item) {
        lines.push("change " + item.id + ": " + itemChanges(item).join(", "));
      });
      lines.push(netLine(stats));
      return lines.join("\n");
    }

    return {
      byId: byId,
      fits: fits,
      plan: plan,
      chosenItems: chosenItems,
      conflicts: conflicts,
      itemChanges: itemChanges,
      netLine: netLine,
      tradeHints: tradeHints,
      configText: configText,
      summaryText: summaryText
    };
  }

  root.BoltOnLogic = {
    FIELDS: FIELDS,
    BASE: BASE,
    STANCES: STANCES,
    ABSOLUTE: ABSOLUTE,
    LOWER_IS_BETTER: LOWER_IS_BETTER,
    make: make
  };
  if (typeof module !== "undefined" && module.exports) {
    module.exports = root.BoltOnLogic;
  }
})(typeof window !== "undefined" ? window : globalThis);
