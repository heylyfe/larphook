# Event Loop

Listens to one event and runs one repeating timer. `Larp.OnUnload` removes the
subscription and cancels the timer, so a reload or a clean exit leaves nothing
behind.
