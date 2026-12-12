-- example.mock-demo
--
-- Runs under `larphook-cli mock .` with no game. At load it plays a sound,
-- shows a prompt, writes storage, sets a ten second timer and reads the player
-- and the weather. Each frame it draws a countdown and a moving shape. The key
-- `p` pauses it and the prompt is answered from the input script.
--
-- The log shows one line for each call the stand-in game recorded, then the
-- mod's own lines, then a summary.

local runs = tonumber(Larp.Storage.get("runs") or "0") or 0
runs = runs + 1
Larp.Storage.set("runs", tostring(runs))
Larp.Log.info("mock-demo run " .. runs)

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

-- One frame of the stand-in game. `Larp.Time.now()` is the fake clock, so the
-- countdown and the shape change from one frame to the next.
local paused = false
local was_pressed = false

Larp.OnFrame(function()
    local now = Larp.Time.now()
    local frame = math.floor(now / 16)

    local pressed = Larp.Input.isDown("p")
    if pressed and not was_pressed then
        paused = not paused
        Larp.Log.info("paused " .. tostring(paused))
    end
    was_pressed = pressed

    local remaining = math.max(0, 3.0 - now / 1000)
    Larp.Draw.clear()
    Larp.Draw.text(string.format("countdown %.2f", remaining), 20, 40, 16)
    Larp.Draw.rect(20 + frame * 4, 60, 20, 20)
    if paused then
        Larp.Draw.text("paused", 20, 90, 16)
    end
end)

Larp.OnUnload(function()
    Larp.Log.info("mock-demo unloaded, runs=" .. tostring(Larp.Storage.get("runs")))
end)
