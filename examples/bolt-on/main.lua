-- Bolt-On: gun attachments for LarpCity.
-- Phase A1: catalogue, fit rules, planner and loadout storage.
--
-- The Lua sandbox has no file access and no `require`, so the catalogue lives
-- in this file. Every number is a percent change against the unmodified gun;
-- zoom and pen are absolute. Nothing here touches the game: BoltOn.apply
-- returns UNSUPPORTED until a verified weapon interface exists.

BoltOn = {}

local SLOTS = {
    "muzzle", "barrel", "optic", "underbarrel", "magazine",
    "stock", "ammo", "charm", "paint",
}

local FAMILIES = {
    muzzle = { "pistol", "smg", "rifle", "sniper", "lmg", "shotgun" },
    barrel = { "smg", "rifle", "sniper", "lmg" },
    optic = { "pistol", "smg", "rifle", "sniper", "lmg", "shotgun" },
    underbarrel = { "smg", "rifle", "sniper", "lmg" },
    magazine = { "pistol", "smg", "rifle", "sniper", "lmg" },
    stock = { "smg", "rifle", "sniper", "lmg" },
    ammo = { "pistol", "smg", "rifle", "sniper", "lmg", "shotgun" },
    charm = { "pistol", "smg", "rifle", "sniper", "lmg", "shotgun" },
    paint = { "pistol", "smg", "rifle", "sniper", "lmg", "shotgun" },
}

local CONFLICTS = {
    { a = "barrel.short", b = "underbarrel.bipod" },
    { a = "magazine.drum", b = "stock.folding" },
}

local SLOT_SET = {}
for _, slot in ipairs(SLOTS) do
    SLOT_SET[slot] = true
end

local KNOWN_FAMILY = {}
for _, slot in ipairs(SLOTS) do
    for _, family in ipairs(FAMILIES[slot]) do
        KNOWN_FAMILY[family] = true
    end
end

local PERCENT = {
    damage = true, rate = true, recoil = true, spread = true, range = true,
    ads = true, reload = true, noise = true, capacity = true, move = true,
}

local ABSOLUTE = { zoom = true, pen = true }

local BASE = {
    damage = 100, rate = 100, recoil = 100, spread = 100, range = 100,
    ads = 100, reload = 100, noise = 100, capacity = 100, move = 100,
    zoom = 1.0, pen = 1,
}

local ITEMS = {}
local BY_ID = {}

local function add(slot, key, name, price, effect, extra)
    local entry = {
        id = slot .. "." .. key,
        slot = slot,
        name = name,
        price = price,
        effect = effect or {},
        tags = {},
        default = false,
        cosmetic = false,
    }
    if extra then
        entry.tags = extra.tags or {}
        entry.default = extra.default or false
        entry.cosmetic = extra.cosmetic or false
        entry.conditional = extra.conditional
    end
    ITEMS[#ITEMS + 1] = entry
    BY_ID[entry.id] = entry
end

-- ---- Muzzle
add("muzzle", "none", "Bare muzzle", 0, nil, { default = true })
add("muzzle", "suppressor", "Suppressor", 1200,
    { damage = -8, recoil = -12, range = -12, ads = 6, noise = -55, move = -3 })
add("muzzle", "oilcan", "Oil-can suppressor", 250,
    { damage = -5, recoil = -6, range = -18, ads = 3, noise = -45, move = -1 },
    { tags = { "junk" } })
add("muzzle", "compensator", "Compensator", 700,
    { recoil = -18, spread = 6, noise = 8, ads = 2, move = -1 })
add("muzzle", "brake", "Muzzle brake", 800,
    { recoil = -24, spread = 5, noise = 25, move = -2 })
add("muzzle", "flashhider", "Flash hider", 300,
    { spread = -6, recoil = -4, noise = 5 })

-- ---- Barrel
add("barrel", "none", "Stock barrel", 0, nil, { default = true })
add("barrel", "long", "Long barrel", 900,
    { range = 18, damage = 6, ads = 10, move = -4, noise = 8 })
add("barrel", "short", "Short barrel", 600,
    { ads = -12, move = 5, range = -14, spread = 8, noise = 5 })
add("barrel", "heavy", "Heavy barrel", 850,
    { recoil = -14, spread = -8, ads = 12, move = -6 })
add("barrel", "light", "Light barrel", 700,
    { move = 8, ads = -6, recoil = 8, spread = 4 })

-- ---- Optic
add("optic", "irons", "Iron sights", 0, { zoom = 1.0 }, { default = true })
add("optic", "reddot", "Red dot", 500,
    { zoom = 1.2, ads = -8, spread = -4, move = -2 })
add("optic", "holo", "Holographic sight", 750,
    { zoom = 1.4, ads = -6, spread = -5, move = -2 })
add("optic", "prism2x", "2x prism", 900,
    { zoom = 2.0, ads = 4, spread = -8, range = 10 })
add("optic", "scope4x", "4x scope", 1500,
    { zoom = 4.0, ads = 14, spread = -14, range = 25 })
add("optic", "scope8x", "8x scope", 2400,
    { zoom = 8.0, ads = 28, spread = -18, range = 40, move = -4 })
add("optic", "thermal", "Thermal scope", 6000,
    { zoom = 3.0, ads = 18, range = 20, spread = -6, move = -5 },
    { tags = { "heat" } })
add("optic", "nightvision", "Night vision", 3000,
    { zoom = 1.6, ads = 6, move = -3 }, { tags = { "dark" } })
add("optic", "canted", "Canted sight", 350,
    { ads = -6, spread = -2, move = -1 })

-- ---- Underbarrel
add("underbarrel", "none", "Nothing", 0, nil, { default = true })
add("underbarrel", "angled", "Angled grip", 400,
    { recoil = -8, spread = -4, ads = -5, move = -2 })
add("underbarrel", "vertical", "Vertical grip", 450,
    { recoil = -14, spread = -2, ads = 4, move = -2 })
add("underbarrel", "bipod", "Bipod", 800,
    { ads = 10, move = -8 },
    { conditional = { braced = { recoil = -30, spread = -10 } } })
add("underbarrel", "laser", "Laser", 600,
    { move = -1 },
    { tags = { "beam" }, conditional = { hip = { spread = -18 } } })
add("underbarrel", "flashlight", "Flashlight", 250,
    { move = -2 }, { tags = { "light" } })
add("underbarrel", "sling", "Sling", 200,
    { ads = -6, move = 2, reload = 5 }, { tags = { "swap" } })

-- ---- Magazine
add("magazine", "standard", "Standard magazine", 0, nil, { default = true })
add("magazine", "extended", "Extended magazine", 500,
    { capacity = 50, reload = 12, move = -2 })
add("magazine", "drum", "Drum magazine", 1400,
    { capacity = 150, reload = 45, ads = 12, move = -10 })
add("magazine", "quickdraw", "Quick-draw magazine", 650,
    { reload = -25, capacity = -15 })
add("magazine", "taped", "Taped pair", 150,
    { capacity = 100, reload = 35, move = -3 }, { tags = { "junk" } })

-- ---- Stock
add("stock", "standard", "Stock stock", 0, nil, { default = true })
add("stock", "heavy", "Heavy stock", 600,
    { recoil = -20, ads = 14, move = -8 })
add("stock", "light", "Light stock", 550,
    { ads = -12, move = 6, recoil = 10 })
add("stock", "folding", "Folding stock", 400,
    { ads = -8, move = 4, recoil = 6 }, { tags = { "fold" } })
add("stock", "riser", "Cheek riser", 350,
    { spread = -8, range = 8, ads = 4 })

-- ---- Ammo
add("ammo", "standard", "Standard ammo", 0, { pen = 1 }, { default = true })
add("ammo", "ap", "Armour-piercing ammo", 400,
    { damage = -8, range = 10, pen = 2 })
add("ammo", "hollow", "Hollow-point ammo", 350,
    { damage = 14, range = -10, pen = 0 })
add("ammo", "tracer", "Tracer ammo", 150,
    { spread = -5, damage = -2, pen = 1 }, { tags = { "trace" } })
add("ammo", "rubber", "Rubber ammo", 200,
    { damage = -45, recoil = -10, noise = -10, pen = 0 },
    { tags = { "stun" } })
add("ammo", "subsonic", "Subsonic ammo", 300,
    { noise = -25, range = -15, damage = -5, pen = 1 })

-- ---- Charm and paint
add("charm", "brass-olive", "Brass olive", 150, nil, { cosmetic = true })
add("charm", "spent-case", "Spent case", 60, nil, { cosmetic = true })
add("paint", "olive", "Olive paint", 300, nil, { cosmetic = true })
add("paint", "worn", "Worn paint", 450, nil, { cosmetic = true })

-- ---- Lookup

function BoltOn.slots()
    return SLOTS
end

function BoltOn.count()
    return #ITEMS
end

function BoltOn.item(id)
    return BY_ID[id]
end

function BoltOn.items(slot)
    local out = {}
    for _, entry in ipairs(ITEMS) do
        if slot == nil or entry.slot == slot then
            out[#out + 1] = entry
        end
    end
    table.sort(out, function(a, b)
        if a.price == b.price then
            return a.id < b.id
        end
        return a.price < b.price
    end)
    return out
end

function BoltOn.fits(id, family)
    local entry = BY_ID[id]
    if entry == nil then
        return false, "no item " .. tostring(id)
    end
    for _, name in ipairs(FAMILIES[entry.slot]) do
        if name == family then
            return true
        end
    end
    return false, entry.id .. " does not fit a " .. tostring(family)
end

-- ---- Planner

function BoltOn.plan(family, loadout, rounds, stance)
    if type(family) ~= "string" or not KNOWN_FAMILY[family] then
        return nil, "INVALID_ARGUMENT: unknown family " .. tostring(family)
    end
    if type(loadout) ~= "table" then
        return nil, "INVALID_ARGUMENT: loadout must be a table"
    end
    stance = stance or "aim"
    if stance ~= "aim" and stance ~= "hip" and stance ~= "braced" then
        return nil, "INVALID_ARGUMENT: unknown stance " .. tostring(stance)
    end

    for key in pairs(loadout) do
        if not SLOT_SET[key] then
            return nil, "INVALID_ARGUMENT: unknown slot " .. tostring(key)
        end
    end

    local chosen = {}
    local chosen_id = {}
    local price = 0

    for _, slot in ipairs(SLOTS) do
        local id = loadout[slot]
        if id ~= nil then
            if type(id) ~= "string" then
                return nil, "INVALID_ARGUMENT: " .. slot .. " must be an item id"
            end
            local entry = BY_ID[id]
            if entry == nil then
                return nil, "NOT_FOUND: no item " .. id
            end
            if entry.slot ~= slot then
                return nil, "INVALID_ARGUMENT: " .. id .. " is not a " .. slot
            end
            local fits, why = BoltOn.fits(id, family)
            if not fits then
                return nil, "INVALID_ARGUMENT: " .. why
            end
            chosen[#chosen + 1] = entry
            chosen_id[id] = true
            price = price + entry.price
        end
    end

    for _, pair in ipairs(CONFLICTS) do
        if chosen_id[pair.a] and chosen_id[pair.b] then
            return nil, "INVALID_ARGUMENT: " .. pair.a .. " cannot go with " .. pair.b
        end
    end

    local stats = {}
    for field, value in pairs(BASE) do
        stats[field] = value
    end

    for _, entry in ipairs(chosen) do
        for field, delta in pairs(entry.effect) do
            if ABSOLUTE[field] then
                stats[field] = delta
            else
                stats[field] = stats[field] + delta
            end
        end
        local conditional = entry.conditional
        if conditional and conditional[stance] then
            for field, delta in pairs(conditional[stance]) do
                stats[field] = stats[field] + delta
            end
        end
    end

    stats.price = price

    if rounds ~= nil then
        if type(rounds) ~= "number" or rounds < 1 then
            return nil, "INVALID_ARGUMENT: rounds must be a positive number"
        end
        local count = math.floor(rounds * stats.capacity / 100)
        if count < 1 then
            count = 1
        end
        stats.rounds = count
    end

    return stats
end

-- ---- Storage
--
-- One string per loadout: family=rifle|muzzle=muzzle.suppressor|...

local PREFIX = "loadout."

local function valid_name(name)
    return type(name) == "string"
        and #name >= 1
        and #name <= 48
        and name:match("^[a-z0-9][a-z0-9._-]*$") ~= nil
end

local function encode(family, loadout)
    local parts = { "family=" .. family }
    for _, slot in ipairs(SLOTS) do
        local id = loadout[slot]
        if id ~= nil then
            parts[#parts + 1] = slot .. "=" .. id
        end
    end
    return table.concat(parts, "|")
end

local function decode(text)
    local family = nil
    local loadout = {}
    for field in text:gmatch("[^|]+") do
        local key, value = field:match("^([a-z]+)=(.+)$")
        if key == nil then
            return nil, "INVALID_ARGUMENT: bad loadout text"
        end
        if key == "family" then
            family = value
        elseif SLOT_SET[key] then
            loadout[key] = value
        else
            return nil, "INVALID_ARGUMENT: unknown field " .. key
        end
    end
    if family == nil then
        return nil, "INVALID_ARGUMENT: loadout has no family"
    end
    return family, loadout
end

function BoltOn.save(name, family, loadout)
    if not valid_name(name) then
        return nil, "INVALID_ARGUMENT: name must be 1-48 of a-z 0-9 . - _"
    end
    local stats, why = BoltOn.plan(family, loadout)
    if stats == nil then
        return nil, why
    end
    local ok = Larp.Storage.set(PREFIX .. name, encode(family, loadout))
    if not ok then
        return nil, "IO: storage refused the write"
    end
    return true
end

function BoltOn.load(name)
    if not valid_name(name) then
        return nil, "INVALID_ARGUMENT: name must be 1-48 of a-z 0-9 . - _"
    end
    local text = Larp.Storage.get(PREFIX .. name)
    if text == nil then
        return nil, "NOT_FOUND: no loadout " .. name
    end
    local family, payload = decode(text)
    if family == nil then
        return nil, payload
    end
    local stats, why = BoltOn.plan(family, payload)
    if stats == nil then
        return nil, why
    end
    return family, payload
end

-- One line for the log: every planned stat, then the price.
function BoltOn.describe(stats)
    local parts = {
        "damage " .. stats.damage,
        "recoil " .. stats.recoil,
        "spread " .. stats.spread,
        "range " .. stats.range,
        "aim " .. stats.ads,
        "reload " .. stats.reload,
        "noise " .. stats.noise,
        "capacity " .. stats.capacity,
        "move " .. stats.move,
        string.format("zoom %.2f", stats.zoom),
        "pen " .. stats.pen,
    }
    if stats.rounds then
        parts[#parts + 1] = "rounds " .. stats.rounds
    end
    parts[#parts + 1] = "price " .. stats.price
    return table.concat(parts, "  ")
end

-- Stat fields in the order the plan line prints them. `label` is the name the
-- log uses.
local CHANGE_FIELDS = {
    { key = "damage", label = "damage" },
    { key = "rate", label = "rate" },
    { key = "recoil", label = "recoil" },
    { key = "spread", label = "spread" },
    { key = "range", label = "range" },
    { key = "ads", label = "aim" },
    { key = "reload", label = "reload" },
    { key = "noise", label = "noise" },
    { key = "capacity", label = "capacity" },
    { key = "move", label = "move" },
    { key = "zoom", label = "zoom" },
    { key = "pen", label = "pen" },
}

-- One field of a change line. `change` is the signed difference from stock.
-- A field that does not change returns nil, so it is left out.
local function delta_text(key, label, change)
    if ABSOLUTE[key] then
        if change == 0 then
            return nil
        end
        return string.format("%s %+.2f", label, change)
    end
    if change == 0 then
        return nil
    end
    return string.format("%s %+d", label, math.floor(change))
end

-- The change one catalogue effect makes against stock. Percent fields store the
-- change itself; zoom and pen store the new value.
local function effect_change(key, value)
    if ABSOLUTE[key] then
        return value - BASE[key]
    end
    return value
end

-- What each fitted part changes against the stock gun: one line per part, in
-- slot order, with only the fields that part touches. The names match the plan
-- line, so the two read as a pair.
function BoltOn.changes(loadout)
    if type(loadout) ~= "table" then
        return nil, "INVALID_ARGUMENT: loadout must be a table"
    end
    local lines = {}
    for _, slot in ipairs(SLOTS) do
        local id = loadout[slot]
        if id ~= nil then
            local entry = BY_ID[id]
            if entry == nil then
                return nil, "NOT_FOUND: no item " .. tostring(id)
            end
            local parts = {}
            for _, field in ipairs(CHANGE_FIELDS) do
                local value = entry.effect[field.key]
                if value ~= nil then
                    local text = delta_text(field.key, field.label,
                        effect_change(field.key, value))
                    if text ~= nil then
                        parts[#parts + 1] = text
                    end
                end
            end
            if entry.price > 0 then
                parts[#parts + 1] = "price " .. entry.price
            end
            if #parts > 0 then
                lines[#lines + 1] = id .. ": " .. table.concat(parts, ", ")
            end
        end
    end
    return lines
end

-- The net change of the whole loadout against the stock gun: one line, after
-- the per-part lines. Only fields that change appear. Price is not here; the
-- plan line and each part line carry it.
function BoltOn.net(stats)
    if type(stats) ~= "table" then
        return nil, "INVALID_ARGUMENT: stats must be a table"
    end
    local parts = {}
    for _, field in ipairs(CHANGE_FIELDS) do
        local value = stats[field.key]
        if value ~= nil then
            local text = delta_text(field.key, field.label, value - BASE[field.key])
            if text ~= nil then
                parts[#parts + 1] = text
            end
        end
    end
    if #parts == 0 then
        return "net vs stock: none"
    end
    return "net vs stock: " .. table.concat(parts, ", ")
end

function BoltOn.sheet(name, rounds)
    local family, payload = BoltOn.load(name)
    if family == nil then
        return nil, payload
    end
    local stats, why = BoltOn.plan(family, payload, rounds)
    if stats == nil then
        return nil, why
    end
    local rows = {
        "Bolt-On loadout " .. name .. " (" .. family .. ")",
        string.format("damage %d  recoil %d  spread %d  range %d",
            stats.damage, stats.recoil, stats.spread, stats.range),
        string.format("aim %d  reload %d  noise %d  move %d",
            stats.ads, stats.reload, stats.noise, stats.move),
        string.format("zoom %.2f  pen %d  capacity %d%%",
            stats.zoom, stats.pen, stats.capacity),
    }
    if stats.rounds then
        rows[#rows + 1] = string.format("rounds %d", stats.rounds)
    end
    rows[#rows + 1] = string.format("price %d", stats.price)

    local changes, why_change = BoltOn.changes(payload)
    if changes == nil then
        return nil, why_change
    end
    for _, line in ipairs(changes) do
        rows[#rows + 1] = line
    end
    rows[#rows + 1] = assert(BoltOn.net(stats))
    return table.concat(rows, "\n")
end

-- ---- Safe to add and remove
--
-- An attachment only ever changes a live gun in memory. The mod keeps the
-- original value of every gun it changed, so it can put it back exactly. It
-- never writes to a save file, so removing the mod needs no cleanup code:
-- the gun is stock again at the next start.
--
-- Phase B sets a target through BoltOn.set_target. The adapter must:
--   * read live memory only, never a save file;
--   * return a copy, so the mod's journal cannot change under it;
--   * restore every field it changed.

local TARGET = nil
local JOURNAL = {}

function BoltOn.set_target(target)
    if target ~= nil
        and (type(target.read) ~= "function"
            or type(target.write) ~= "function"
            or type(target.restore) ~= "function")
    then
        return nil, "INVALID_ARGUMENT: target needs read, write and restore"
    end
    if next(JOURNAL) ~= nil then
        return nil, "INVALID_ARGUMENT: revert every gun before you change the target"
    end
    TARGET = target
    return true
end

function BoltOn.applied()
    local count = 0
    for _ in pairs(JOURNAL) do
        count = count + 1
    end
    return count
end

function BoltOn.apply(name, gun_id)
    if TARGET == nil then
        return nil, "UNSUPPORTED: no verified weapon interface"
    end
    if type(gun_id) ~= "string" or gun_id == "" then
        return nil, "INVALID_ARGUMENT: apply needs a gun id"
    end
    if JOURNAL[gun_id] ~= nil then
        return nil, "INVALID_ARGUMENT: " .. gun_id .. " already has attachments"
    end
    local family, loadout = BoltOn.load(name)
    if family == nil then
        return nil, loadout
    end
    local stats, why = BoltOn.plan(family, loadout)
    if stats == nil then
        return nil, why
    end
    local original = TARGET.read(gun_id)
    if original == nil then
        return nil, "NOT_FOUND: no gun " .. gun_id
    end
    local ok, err = TARGET.write(gun_id, stats)
    if ok == nil or ok == false then
        return nil, "IO: the gun refused the write" .. (err and (": " .. tostring(err)) or "")
    end
    JOURNAL[gun_id] = { name = name, original = original }
    return true
end

function BoltOn.revert(gun_id)
    local entry = JOURNAL[gun_id]
    if entry == nil then
        return nil, "NOT_FOUND: no attachments on " .. tostring(gun_id)
    end
    if TARGET == nil then
        return nil, "UNSUPPORTED: no target"
    end
    local ok, err = TARGET.restore(gun_id, entry.original)
    if ok == nil or ok == false then
        return nil, "IO: the gun refused the restore" .. (err and (": " .. tostring(err)) or "")
    end
    JOURNAL[gun_id] = nil
    return true
end

function BoltOn.revert_all()
    local reverted = 0
    local failed = 0
    for gun_id, entry in pairs(JOURNAL) do
        local ok, err = false, nil
        if TARGET ~= nil then
            ok, err = TARGET.restore(gun_id, entry.original)
        end
        if ok then
            JOURNAL[gun_id] = nil
            reverted = reverted + 1
        else
            -- The entry stays in the journal, so a retry can work while the mod
            -- is still running. After an unload the journal is gone; the caller
            -- says so.
            failed = failed + 1
            Larp.Log.error(string.format(
                "could not revert %s (%s): %s",
                gun_id,
                tostring(entry.name),
                tostring(err or "the target refused the restore")
            ))
        end
    end
    if reverted > 0 then
        Larp.Log.info(string.format("reverted %d gun(s)", reverted))
    end
    return reverted, failed
end

-- ---- Startup

function BoltOn.self_check()
    local seen = {}
    for _, entry in ipairs(ITEMS) do
        if seen[entry.id] then
            return "duplicate id " .. entry.id
        end
        seen[entry.id] = true
        if not SLOT_SET[entry.slot] then
            return "unknown slot " .. entry.slot
        end
        if type(entry.price) ~= "number" or entry.price < 0 then
            return "bad price " .. entry.id
        end
        local fields = 0
        for field in pairs(entry.effect) do
            if not PERCENT[field] and not ABSOLUTE[field] then
                return "unknown field " .. field .. " in " .. entry.id
            end
            fields = fields + 1
        end
        if entry.conditional then
            for stance in pairs(entry.conditional) do
                if stance ~= "hip" and stance ~= "braced" then
                    return "bad stance " .. stance .. " in " .. entry.id
                end
            end
        end
        if fields == 0 and not entry.default and not entry.cosmetic then
            return "item with no effect " .. entry.id
        end
    end
    return nil
end

local problem = BoltOn.self_check()
if problem then
    Larp.Log.error("catalogue invalid: " .. problem)
else
    Larp.Log.info(string.format("catalogue %d items in %d slots", #ITEMS, #SLOTS))
end

-- ---- Config loadout
-- There is no UI and no input API, so config.toml is how a player uses the
-- planner today: pick a family, list the items, then read the log.

local function report_config_loadout()
    local config = Larp.Config
    if type(config) ~= "table" or config.family == nil then
        Larp.Log.info("no loadout in config.toml: set family and an [items] table")
        return
    end

    local items = config.items
    if items == nil then
        items = {}
    end
    if type(items) ~= "table" then
        Larp.Log.error("config loadout: INVALID_ARGUMENT: items must be a table")
        return
    end

    local loadout = {}
    for slot, id in pairs(items) do
        if type(id) ~= "string" then
            Larp.Log.error("config loadout: INVALID_ARGUMENT: item for " .. tostring(slot) .. " must be an item id")
            return
        end
        loadout[slot] = id
    end

    local stats, why = BoltOn.plan(config.family, loadout, config.rounds)
    if stats == nil then
        Larp.Log.error("config loadout: " .. why)
        return
    end
    Larp.Log.info("config loadout " .. tostring(config.family) .. ": " .. BoltOn.describe(stats))

    local changes, why_change = BoltOn.changes(loadout)
    if changes == nil then
        Larp.Log.error("config loadout: " .. why_change)
        return
    end
    for _, line in ipairs(changes) do
        Larp.Log.info("change " .. line)
    end
    Larp.Log.info(BoltOn.net(stats))
end

report_config_loadout()

-- A clean exit and a hot reload both put every changed gun back. The
-- framework runs this on unload, and shutdown unloads every mod. A crash needs
-- nothing: the change was only in memory and is gone with the process.
--
-- The journal dies with this state, so a gun that fails here cannot be retried.
Larp.OnUnload(function()
    local _, failed = BoltOn.revert_all()
    if failed > 0 then
        Larp.Log.error(string.format(
            "%d gun(s) keep the attachments until the game exits; the journal is dropped with this unload",
            failed
        ))
    end
end)
