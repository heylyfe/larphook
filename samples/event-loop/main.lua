-- Event and timer loop.
-- Both handles are kept, so Larp.OnUnload can remove them.
local ticks = 0

local ready = Larp.Events.on("framework.ready", function()
    Larp.Log.info("event loop ready in " .. tostring(Larp.System.lifecycle()))
end)

local timer = Larp.Timer.every(1000, function()
    ticks = ticks + 1
    Larp.Log.info("loop tick " .. ticks)
end)

Larp.OnUnload(function()
    Larp.Events.off(ready)
    Larp.Timer.cancel(timer)
    Larp.Log.info("event loop stopped cleanly")
end)
