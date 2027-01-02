# SvinoPonos 2.2.9

[Русский](README.md) · **English** · [Download for Windows](https://github.com/gtkdmg/svinoponos/releases) · [Hotkeys](#hotkeys) · [Build from source](#build-from-source)

SvinoPonos helps you find chests, lost parcels, safes and puzzles in **Silver Palace**.
Choose what to collect and follow the markers on the game's minimap. A dotted line points
to your current target. If it's outside the minimap, a triangle at the edge shows which way
to go. Open the full map in the app to plan your route and check progress by district.

SvinoPonos is a free, unofficial companion app. It keeps a separate progress log for each game account.

[![City map with an exploration route, current target and distance to it](docs/interface/route-en.png)](docs/interface/route-en.png)

## Quick start

You need 64-bit Windows 10 version 2004 or later, or Windows 11.

1. On the [Releases page](https://github.com/gtkdmg/svinoponos/releases), choose the archive
   ending in `windows-x64.zip`. For 2.2.9, look for `SvinoPonos-2.2.9-windows-x64.zip`.
   The **Source code** archives are for building the app yourself.
2. Extract the **entire archive** to a writable folder. Keep `onnxruntime.dll`,
   `onnxruntime_providers_shared.dll` and the `models` folder with both `.onnx` files next to
   `svinoponos.exe`. The app needs them to read your UID and reward notifications.
3. Open Silver Palace in borderless window mode. Run `svinoponos.exe` and follow the setup wizard.
   Make sure the minimap circle fits inside its capture area and the entire UID is visible.
4. Choose a route above the target card, click **Start** and switch back to the game.
   If the app needs help finding your position, press `M` to open the game map, then close it.

**Upgrading from 2.1.8?** [Back up your progress](#progress-and-backups) first.
The app keeps your previous marker style. To switch from circles to icons, open
**Settings → Minimap → Marker style → Icons by task type**.

## What's new in 2.2.9

- The 100% route now covers 1,021 objectives across both layers, including 129 Streetside
  Gossip locations. We corrected the district or type of 22 markers.
- The counter tracks the whole city or the selected district. When a floor runs out of
  targets, check the remaining count and the layer and filter hints.
- If a data update omits a task type or its district breakdown is incomplete, the app
  uses the built-in entry for that type. Saved progress stays linked to the same markers.

## Routes and markers

Try **Chests** for your first route. To finish a district, choose **Most efficient way to 100%**.
This route focuses on objects that count toward exploration progress. You can check disputed
markers and points that disappeared from the source map on the **Unconfirmed** route.

The **Settings** tab has five sections.

| Section | What you can do |
| --- | --- |
| Minimap | Show markers, turn off **Dotted line to target**, change icons and colors, or recalibrate the minimap. |
| Arrow | Enable the separate in-game arrow, move it and choose which details appear beside it. |
| Route | Choose targets and route order, toggle **Auto-mark**, show collected markers and display safe codes. |
| Interface | Switch languages under **Language / Язык**, run the wizard again or configure updates. |
| Profile | Check the active profile, view progress, make a backup or update the map and marker database. |

- **By route** orders the stops to shorten the whole trip. **Nearest** picks the closest
  available target each time. View **Surface**, **Sewers** or **Both layers** on the map.
- Open **Choose targets** to select categories for your route. **Hide globally** excludes
  categories from all routes while preserving progress. If a point disappears, check **Hidden**.
- With automatic marking enabled, the app uses reward notifications to mark points as collected.
  To correct a mistake, click **Undo** or press `Ctrl+Z` in the app with the cursor outside any text field.

| Marker catalog | Minimap settings |
| :---: | :---: |
| [![Marker list with search and category filters](docs/interface/markers-en.png)](docs/interface/markers-en.png) | [![Preview of the minimap icons and the dotted line to the target](docs/interface/minimap-en.png)](docs/interface/minimap-en.png) |

## Hotkeys

By default, hotkeys work while the game has focus. Change them on the **Hotkeys** tab.
You can also use the numeric keypad and side mouse buttons.

| Shortcut | Action |
| --- | --- |
| `Ctrl+Alt+F7` | Start or stop navigation |
| `Ctrl+Alt+F8` | Mark the current target as collected |
| `Ctrl+Alt+F6` | Undo collection for the selected point or the most recently collected one |
| `Ctrl+Alt+F9` | Move the target to the end of the queue |
| `Ctrl+Alt+F10` | Flag a missing point for review |
| `Ctrl+Alt+F11` | Show or hide the separate arrow |
| `Ctrl+Alt+F12` | Show or hide all markers on the minimap |

## Progress and backups

Open **Settings → Profile** and check the active profile. In the game, the app selects it by UID.
Use **Back up progress** to save a copy and **Restore from backup…** to pick a previous version.
To merge collected markers, choose **Import progress from a file…**.

To move everything, click **Open data folder**, close the app and copy the entire folder.
It normally lives in `data` next to the executable. If that location is read-only, check
`%LOCALAPPDATA%\SvinoPonos`. A fresh installation can offer to copy existing data.
Check the profile and collected count before removing the old copy.

| Contents | Location inside the data folder |
| --- | --- |
| Settings and hotkeys | `config.json` |
| Progress logs and backups | `profiles` |
| Marker database and city map | `markers_merged.csv` and `map` |

**Keep the data folder private.** File names in `profiles` contain your UID. Before sharing a
screenshot, cover the UID with a solid rectangle and check for profile names, local paths and notifications.

## Updates

**App.** Enable automatic checks under **Settings → Interface**. The app checks GitHub at launch
at most once a day. **Check for updates now** also works when automatic checks are off.
When you choose **Update**, the app downloads the archive and its checksum, verifies the SHA-256
hash and restarts. For a manual update, close the app and replace the program files from the
archive, keeping your existing `data` folder.

**Markers.** Open the pages below in a regular browser window and wait for the data to load.
Supported browsers include Chrome, Edge, Yandex Browser, Opera, Opera GX, Brave, Vivaldi and Firefox.

| Source | Data |
| --- | --- |
| [Silver Palace Tracker](https://silverpalacetracker.com/en/map) | City map and main marker database |
| [Silver Palace Game Wiki](https://silverpalacegame.wiki/tools/interactive-map) | Markers and sewer floor maps |
| [Silver Palace Life](https://silverpalace.life/database/exploration/) | Safe codes and city exploration tasks |

Next, choose **Settings → Profile → Update points from browser cache… → Update**.
Check the report for each source and reload any page with missing data. The app reads the local
browser cache, backs up the previous database and preserves collected marks when merging duplicates.
The database also includes earlier contributions from [silverpalace.gg](https://silverpalace.gg).

**City map.** Open the tracker map and zoom out until the entire city is visible.
Go to **Settings → Profile → Update the map from the tracker…** and click **Check cache**.
Check the result and choose **Move the map**. If the city expanded upward or to the left,
the wizard offers to shift marker coordinates as well. The previous map is kept as a backup.

## Troubleshooting

| Symptom | What to check |
| --- | --- |
| No markers after loading or teleporting | Return to the game, open the map with `M` and close it. Tracking may take longer in bright sewer halls. |
| Some targets are missing | Check the layer, district, route, hidden categories and **Show collected**. |
| Markers are offset | Open **Settings → Minimap → Calibrate screen areas** and check the center and radius after a resolution change. |
| The profile didn't switch or a reward was missed | Check the UID area, **Auto-mark**, both DLLs and both models. You can correct marks manually. |
| Hotkeys don't work | Check game focus and the **Hotkeys** tab. The app warns you if the game is running with elevated privileges. |

During navigation, SvinoPonos processes the minimap, game map, UID and reward notifications
in memory. It does not save game frames to disk, read game memory or press keys for you.
The app uses the network to check for and download updates with your consent.
Check the rules of Silver Palace before playing with the overlay.

## Build from source

For Windows, install the Rust MSVC toolchain, C++ build tools and Windows SDK.
The repository root contains `build_rust.bat`. The Rust package lives in `rust`.

1. Take [both models and both DLLs](rust/models/README.md) from the same working package.
   Put the models in `rust\models` and the DLLs in `rust\ort`. Git excludes these files.
2. To build an isolated test copy, run `.\build_rust.bat --test` from the repository root.
   Run `Start-Test.cmd` in the new `rust\target\PreflightTest-…` directory. This copy keeps its
   own data. The script leaves `rust_bin` and `dist` untouched.
3. Run `.\build_rust.bat` to populate `rust_bin` and create the distribution package in `dist`.
   Both modes check the database, positioning, UI and OCR with test fixtures.
   See `rust_build_log.txt` for the results.

To run the tests separately, start in the `rust` directory.

```powershell
cargo test --release --locked
$env:SVINOPONOS_MODELS = (Resolve-Path .\models).Path
$env:SVINOPONOS_ORT = (Resolve-Path .\ort\onnxruntime.dll).Path
cargo test --release --locked --test screen -- --ignored
```

The first command also works on Linux. The remaining commands require the Windows OCR package.
The standard run checks navigation on a test map and sewer floor plans. Five additional
[city navigation tests](rust/tests/locate.rs) require anonymized map samples kept outside
the repository. If `rust/tests/data/navigation` exists, `build_rust.bat` runs all five
and stops on missing files. To run them separately from the `rust` directory, use
`cargo test --release --locked --test locate -- --ignored`.

Two additional [sewer tests](rust/src/sewer/tests.rs) require recordings from specific locations.
Set the environment variables to the paths of two images taken at the same position.

| Location and test name | Minimap | Map (M) |
| --- | --- | --- |
| South hall · `south_map_and_minimap_same_location` | `SVINOPONOS_TEST_MINIMAP` | `SVINOPONOS_TEST_MAP` |
| Central Toroid · `crowns_real_room_matches_both_maps` | `SVINOPONOS_TEST_CROWNS_MINI` | `SVINOPONOS_TEST_CROWNS_MAP` |

For the minimap, a 184×184 crop including the compass ring is enough. Start at pixel (98, 50)
in a 1920×1080 frame. Keep the original dimensions and arrow position on the map screen.
Mask the UID and personal details. Run each available pair with `cargo test --release --locked --lib <test_name> -- --ignored`.

For 2.2.9, the release tag `v2.2.9` must match the version in [Cargo.toml](rust/Cargo.toml).
Attach `SvinoPonos-2.2.9-windows-x64.zip` and `SvinoPonos-2.2.9-windows-x64.zip.sha256`
to the release. The in-app updater needs both files.

## Authors and license

SvinoPonos is developed by [gtkdmg](https://github.com/gtkdmg) and [MemoryHazy313](https://github.com/MemoryHazy313).
Thanks to the Silver Palace community for the maps and marker data.

The source code is available under the [MIT license](LICENSE).
See the [third-party notices and licenses](rust/release/THIRD-PARTY-NOTICES.txt).
