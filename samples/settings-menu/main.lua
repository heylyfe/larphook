-- Settings menu.
-- Defaults ship in config.toml and arrive as Larp.Config.
-- The player's choice lives in Storage, so it survives a restart.
local defaults = (Larp.Config and Larp.Config.menu) or {}
local theme = Larp.Storage.get("theme") or defaults.theme or "default"

local function show_menu()
    Larp.Log.info("settings menu: [1] theme  [2] reset  [0] close")
    Larp.Log.info("theme is " .. theme)
end

local ready = Larp.Events.on("framework.ready", function()
    show_menu()
end)

local timer = Larp.Timer.every(10000, show_menu)

Larp.OnUnload(function()
    Larp.Events.off(ready)
    Larp.Timer.cancel(timer)
    Larp.Storage.set("theme", theme)
    Larp.Log.info("settings menu closed and saved")
end)
