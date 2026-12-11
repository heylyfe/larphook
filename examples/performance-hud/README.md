# Performance HUD

Logs framework metrics once per second.

What is real: mod ID, framework version, active timers, event subscriptions,
error count. What is not available: FPS and frame time, because a native mod
has no verified frame hook. The script checks the capability and logs
`unavailable` instead of a fake number.
