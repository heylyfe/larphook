-- Camera tools.
-- The current integration has no camera hook, so this example demonstrates the
-- correct behaviour: check the capability, then do nothing that would need an
-- unverified pointer.

if not Larp.System.hasCapability("camera.control") then
    Larp.Log.warn("camera.control is unavailable on this build: camera tools stay off")
    return
end

-- The block below is the intended shape once a verified adapter exists.
-- Larp.Camera is not implemented, so it is not called today.
Larp.Log.info("camera tools active")
