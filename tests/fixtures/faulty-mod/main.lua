-- Test fixture only. Proves the instruction budget and the error quarantine.
-- It must never be installed in a release package.

if Larp.System.hasCapability("test.allow-faults") then
    -- A timer that errors forever, to exercise quarantine.
    Larp.Timer.every(10, function()
        error("deliberate failure from test.faulty")
    end)
end

if Larp.System.hasCapability("test.infinite-loop") then
    while true do end
end
