# Almanach

**English** · [Français](README.fr.md)

A local dashboard for your **Farming Simulator 25** farm. A small read-only mod writes your farm's data to JSON files; a native Windows app reads them and shows the whole farm on a second screen, with a history that the game itself does not keep.

- **Everything stays on your PC.** No server, no account, no network access, no web view. The app is a single ~14 MB executable (egui, Rust) and uses about 90 MB of RAM.
- **Read-only.** The mod never changes your game. It observes.
- **French and English** interface, with a settings page (units, language, thresholds, notifications).
- Developed and tested on the **Le Mechet** map in single player, with Precision Farming, Advanced Damage System, Bank And Credit and a litres-to-tonnes mod. Other maps load, but only the Le Mechet and Deutschland map backgrounds are built in.

> Not affiliated with GIANTS Software. *Farming Simulator* is a trademark of GIANTS Software.

![Farm overview](docs/screenshots/01-farm.png)

## How it works

```
Farming Simulator 25  --FS25_FarmExport mod (Lua)-->  JSON files in
Documents\My Games\FarmingSimulator2025\modSettings\FS25_FarmExport\
                                    |
                     Almanach (Rust app) reads them, keeps a SQLite history per savegame
```

The mod writes one file per topic (farm and weather, finances, vehicles, storage, productions, animals, fields, market, contracts, land, buildings, map outlines, …) and a `status.json` with the errors and the time each section took. The app reads them every second, ignores a file that is still being written, and never writes back to the game folder.

## Features

### Farm
Cash, loan, owned area and monthly building upkeep; a 30-day money curve (from the app's own history); a detailed **weather card** with the end of the current rain, the return of fair weather, the next shower, a 24-hour strip and the following days; the alerts to watch, accepted contracts and the machines currently working (fuel and AdBlue bars, click to open the vehicle).

### To do
One list of the work waiting on your fields, ordered by urgency: contracts about to expire, till under withered crops, harvest, weeding, nitrogen, lime, sowing (with "soil ready" or "to work first"), stones. Rain forecasts appear next to harvest jobs. Filters, sortable columns, a detail panel and a button to open the field.

![To do](docs/screenshots/02-todo.png)

### Map
The in-game map with a zoomable, draggable background and **the real outline of every field**. The side panel works like the game's: crop types (grouped by category), growth, soil composition, points of interest (fields, vehicles, buildings), land ownership, **to-do**, and, with Precision Farming, soil type, pH, nitrogen, yield and seeding rate. Each legend row can be ticked on and off; click an object for its card.

![Map](docs/screenshots/03-map.png)

### Fields
Crops in progress, harvest-ready fields, pastures (detected near animal buildings, or marked by you), weeds (using the game's weed states, not an average), lime and fertiliser. With **Precision Farming**: nitrogen against the crop's target, pH, soil type, last yield and seeding rate, shown only once a field has been soil-sampled (as in the game).

![Fields](docs/screenshots/05-fields.png)

### Vehicles
Every vehicle with fuel, condition, hours, value and status. Filters for repairs, fuel, **washing** and **repainting**; average fuel consumption measured by the app. Machines managed by **Advanced Damage System** show their real condition and known breakdowns (the game itself reports 0 damage on them).

![Vehicles](docs/screenshots/04-vehicles.png)

### Storage
Silos, bunkers, bales and pallets, with the value of your stock at the best current price, the best buyer, the trend, and a history curve per product. Warns when a silo is nearly full, and when a bunker silo has **finished fermenting and is ready to open**.

![Storage](docs/screenshots/06-storage.png)

### Productions
Every production site and chain: running, stopped for missing input or full output, input and output stocks, **how long the stock lasts**, and an **estimated margin per hour** at the current best selling prices. A site can be left out of the alerts.

### Animals
Health, productivity, food and straw per building, with **"lasts N days"** measured from the app's own history. Buildings you do not use for animals can be ignored.

![Animals](docs/screenshots/08-animals.png)

### Market
All selling points and products, trends, the best buyer, a **seasonal factor** over 12 months, a 30-day price curve and a "wait or sell" view. **Great demand** events get a banner, a label and an alert if you hold the product.

![Market](docs/screenshots/09-market.png)

### Finances
Income and expenses, and a **monthly review** that separates operating result from investments (vehicles, buildings, land) and loan capital. If you use **Bank And Credit**, the loans (rate, remaining balance, next payment, risk), the bank's rate and your borrowing capacity are shown too, and the app warns when your balance will not cover the next payment. Tooltips explain every figure.

![Finances](docs/screenshots/10-finances.png)

### Contracts
Available and accepted contracts with the reward, the cost of rented machines and the **net**, sortable, with the time left.

![Contracts](docs/screenshots/11-contracts.png)

### Alerts and notifications
A journal of the alerts that are still true (harvest ready, weeds, low pH, low food or straw, expiring contracts, fuel, nearly full silos, stopped or starved factories, loan payments, great demand, rain coming while fields are ready, fermented bunker). Each rule has a switch and a threshold. You can **snooze** an alert for 1 to 30 game days or stop monitoring a building or factory. Optional Windows notifications, grouped when several alerts arrive together.

![Alerts](docs/screenshots/12-alerts.png)

### And also
- **Search with `Ctrl+K`** from anywhere: a field number, a vehicle name, a building, a contract, a screen.
- **Units**: litres or tonnes, and prices per 1,000 L, per tonne or per 100 kg (it follows a litres-to-tonnes mod automatically).
- **Diagnostic** in Settings: mod version, errors, detected mods, time per section, and a button that copies everything for a bug report.

![Diagnostic](docs/screenshots/13-diagnostic.png)

## Install

1. Close the game. Copy **`FS25_FarmExport.zip`** into `Documents\My Games\FarmingSimulator2025\mods`. Do not rename it, and do not unzip it.
2. Start the game, activate the mod for your savegame and load it. The mod writes its files when the savegame starts (a short pause of about 4 seconds at the "Start" click) and keeps them up to date while you play.
3. Run **`almanach.exe`** (no installation). It finds the files by itself; if you moved your game folder, set it in Settings.

Both files are on the [Releases page](https://github.com/DEV-Velris/Almanach/releases). The executable is **not code-signed**: Windows may show a SmartScreen warning (More info → Run anyway), and Smart App Control blocks unsigned programs while it is on. You can also build both files yourself (see below).

## Settings and files

- App settings and history: `%APPDATA%\Almanach\` (`settings.json`, `saves\<map>_<n>.sqlite`: one history per savegame, kept apart).
- Mod output: `Documents\My Games\FarmingSimulator2025\modSettings\FS25_FarmExport\`.
- The only things the app writes outside its own folder: a Windows notification registration for "Almanach" (`HKCU\Software\Classes\AppUserModelId\Almanach.Desktop`, current user, no administrator rights) when notifications are used, sent through PowerShell.

## Performance

The mod is built so that you never feel it: each section runs on its own interval, a section that takes more than 40 ms has its interval doubled, and the heavy reads (Precision Farming soil sampling) only happen while a menu is open. Measured in game on Le Mechet: 5 to 30 ms per pass for the biggest sections, about 3.7 s of work spread over the "Start" screen when the savegame begins. Per-section timings are in `status.json` and in the app's Diagnostic card.

## Compatibility

| Mod / feature | Status |
|---|---|
| Precision Farming | Read in game (nitrogen, pH, soil type, yield, seeding rate, sampling state). |
| Advanced Damage System (0.9.x) | Condition, status and discovered breakdowns. ADS 0.12 is supported in the code but **not tested in game**. |
| Bank And Credit | Loans, rate, capacity, next payment (checked to the cent against a real payment). |
| Litres to tonnes mod (`FS25_ChangeLiter2Tonnes`) | Detected; units follow it. |
| GreatDemandNotification | Not required: great demand is read from the game itself. |
| Multiplayer | **Experimental and untested.** Each player would run the mod and read their own farm; nothing has been run on a server yet. |
| Other maps | The data is read on any map. Built-in map backgrounds: Le Mechet and Deutschland. Field outlines and positions of Deutschland were never exported in game. |

## Status

This is a personal project, developed against one savegame (Le Mechet, single player). Expect rough edges, and please [open an issue](https://github.com/DEV-Velris/Almanach/issues) with the Diagnostic text. The thresholds that are guesses (for example the lime level without Precision Farming) are marked as such in the source and can be changed in Settings where they have a setting.

## Repository content

| Folder | Content |
|---|---|
| `app/` | the Rust application (`src/`, `assets/`, `Cargo.toml`) |
| `mod/FS25_FarmExport/` | the game mod (`FarmExport.lua`, `modDesc.xml`, icon) |
| `tools/` | `build_zip.py` (builds the mod zip), `test_farmexport*.py` (Lua tests with a mock game), `make_logo.py` (logo and icons) |
| `docs/screenshots/` | the images above |

## Building

**The mod zip** (Python 3):

```sh
python3 -I tools/build_zip.py        # creates mod/FS25_FarmExport.zip
```

**The app** (stable Rust):

```sh
cd app
cargo build --release                 # Windows: target\release\almanach.exe
ALMANACH_TEST_DATA=<folder with exported JSON files> cargo test --release
```

The project is cross-compiled from Linux (`app/build.sh`, MinGW) by its author; a native Windows build with the GNU toolchain should work, but it has not been tried. The two map backgrounds are embedded in the executable (`app/assets/*_map.png`).

The Lua tests (`tools/test_farmexport.py`, `test_farmexport_mp.py`) need the `lupa` package.

## Credits

- Icons: [Lucide](https://lucide.dev) (ISC licence, `app/assets/LUCIDE-LICENSE.txt`).
- Interface: [egui / eframe](https://github.com/emilk/egui). Storage: SQLite through `rusqlite`.
- Map backgrounds: crops of the overview images of the *Le Mechet* and *Deutschland* maps. They belong to their authors.

## Licence

Almanach is free software, under the [GNU General Public License v3.0](LICENSE). You may use, modify and share it, provided you credit the author, keep the same licence and publish the source code of your changes.

## Author

Velris
