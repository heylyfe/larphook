-- Persistent settings: the value survives a restart.
-- Storage lives in mods/LarpHook/data/example.persistent-settings/.

local stored = Larp.Storage.get("launch_count")
local count = tonumber(stored or "0") + 1
Larp.Storage.set("launch_count", tostring(count))
Larp.Log.info("launch count: " .. count)

Larp.Events.on("framework.shutdown", function()
    Larp.Storage.set("last_shutdown", tostring(os.time()))
end)
