# Camera Tools

Status: **blocked by upstream**. A native mod receives no frame, world or input
callbacks, so there is no verified way to read or set the camera.

The mod checks `Larp.System.hasCapability("camera.control")` and disables itself
with a warning. It never calls an unverified function.
