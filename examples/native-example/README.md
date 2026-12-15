# Native example

A C++ native package. LarpHook loads the DLL, checks the ABI result and calls
`LarpHook_PluginShutdown` at clean exit. Do not call the API from `DllMain`.

Build and copy it with PowerShell (Windows x64, Developer PowerShell; no bash
or Unix tools needed):

```powershell
cmake -S . -B build -A x64
cmake --build build --config Release
New-Item -ItemType Directory -Force -Path "C:\path\to\Larp\mods\LarpHook\packages\native.example" | Out-Null
Copy-Item build\Release\larphook_native_example.dll "C:\path\to\Larp\mods\LarpHook\packages\native.example\"
Copy-Item mod.toml "C:\path\to\Larp\mods\LarpHook\packages\native.example\"
```

Then set `security.allow_native_packages = true` in `config.toml`.

This path builds on Windows x64, and the Windows loader calls init and shutdown
for the built DLL. Loading inside the game is **not tested**. The test steps are
in [the Windows native package checklist](../../docs/TEST_REPORT.md#windows-native-package-checklist).
A plugin placed in `Larp\mods\` instead gets no init/shutdown call and must
resolve `LarpHook_GetAPI` itself; see `docs/API_REFERENCE.md`.

Native plugins are trusted code. They run with the game's privileges and
LarpHook cannot sandbox them.
