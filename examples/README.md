# Examples

| Folder | Teaches | Works today |
|---|---|---|
| `hello-world` | Events, timers, logging, shutdown | Yes |
| `performance-hud` | Framework metrics and honest capability checks | Yes, without FPS |
| `persistent-settings` | Per-mod storage across restarts | Yes |
| `camera-tools` | Capability-gated feature that is currently blocked | No: camera API absent |
| `native-example` | C ABI negotiation from C++ | API present; in-game not run |

`tests/fixtures/faulty-mod` is a test-only package that deliberately fails. It
is not shipped in the release archive.
