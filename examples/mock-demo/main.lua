-- example.mock-demo
--
-- Runs under `larphook-cli mock .` with no game. It draws, plays a sound,
-- shows a prompt and answers it, writes storage, sets a ten second timer and
-- reads the player and the weather from --values.
--
-- The log shows one line for each call the stand-in game recorded, then the
-- mod's own lines, then a summary.

local runs = tonumber(Larp.Storage.get("runs") or "0") or 0
runs = runs + 1
Larp.Storage.set("runs", tostring(runs))
Larp.Log.info("mock-demo run " .. runs)

local drawn = Larp.Draw.text("LarpHook mock demo", 20, 40, 16)
Larp.Draw.rect(20, 60, 200, 8)
Larp.Log.info("draw text returned " .. tostring(drawn))

local sound, sound_why = Larp.Audio.play("assets/chime.wav", { volume = 0.5 })
Larp.Log.info("sound " .. tostring(sound) .. " " .. tostring(sound_why))

Larp.UI.prompt({
    label = "Open the locker",
    distance = 2.5,
    on_activate = function()
        Larp.Log.info("prompt answered")
        Larp.Storage.set("locker", "open")
    end,
})

local player = Larp.World.player()
if player then
    Larp.Log.info(string.format("player at %.1f %.1f %.1f", player.x, player.y, player.z))
end

local weather, weather_why = Larp.World.get("weather")
Larp.Log.info("weather " .. tostring(weather) .. " " .. tostring(weather_why))

local size = Larp.Assets.size("assets/chime.wav")
Larp.Log.info("asset bytes " .. tostring(size))

Larp.Timer.after(10000, function()
    Larp.Log.info("timer fired once")
    Larp.Storage.set("timer", "fired")
end)

Larp.OnUnload(function()
    Larp.Log.info("mock-demo unloaded, runs=" .. tostring(Larp.Storage.get("runs")))
end)
