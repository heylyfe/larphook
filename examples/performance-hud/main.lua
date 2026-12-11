-- Performance HUD.
-- Every value below is measured by the framework. Nothing is invented.
-- Frame metrics need `Larp.System.hasCapability("frame_metrics")`, which the
-- current native-mod integration cannot provide (docs/COMPATIBILITY.md).

local function report()
    local info = Larp.Diagnostics.info()
    local parts = {
        "version=" .. tostring(info.version),
        "timers=" .. tostring(info.timers),
        "subscriptions=" .. tostring(info.subscriptions),
        "errors=" .. tostring(info.errors),
    }

    if Larp.System.hasCapability("frame_metrics") then
        -- There is no frame API yet, so this branch stays cold until a
        -- verified host hook exists. It is kept to show the intended use.
        parts[#parts + 1] = "frame_metrics=available"
    else
        parts[#parts + 1] = "frame_metrics=unavailable"
        parts[#parts + 1] = "fps=unavailable"
    end

    Larp.Log.info("hud " .. table.concat(parts, " "))
end

report()
Larp.Timer.every(1000, report)
