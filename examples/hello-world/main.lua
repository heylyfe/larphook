-- Hello World: the smallest complete LarpHook mod.
-- Copy this folder to mods/LarpHook/packages/ and start LarpCity.

Larp.Events.on("framework.ready", function(payload)
    Larp.Log.info("Hello from LarpHook " .. tostring(payload.version))
end)

Larp.Events.on("framework.shutdown", function()
    Larp.Log.info("Goodbye from Hello World")
end)

local cycles = 0
Larp.Timer.every(5000, function()
    cycles = cycles + 1
    Larp.Log.info("still running: " .. cycles)
end)
