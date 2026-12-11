-- Template: replace the id in mod.toml and start writing.
Larp.Events.on("framework.ready", function(payload)
    Larp.Log.info("started with LarpHook " .. tostring(payload.version))
end)

Larp.Timer.every(5000, function()
    Larp.Log.info("tick")
end)
