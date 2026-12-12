-- Read a file the package ships.
-- assets = true in mod.toml is required; without it every call returns
-- PERMISSION_DENIED and the file stays closed.
local name = "assets/motd.txt"
local size, why = Larp.Assets.size(name)

if size then
    Larp.Log.info("asset permission is on: " .. name .. " is " .. size .. " bytes")
    Larp.Log.info(Larp.Assets.read(name))
else
    Larp.Log.warn("cannot read " .. name .. ": " .. tostring(why))
end

Larp.OnUnload(function()
    Larp.Log.info("asset sample unloaded")
end)
