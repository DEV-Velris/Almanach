# Almanach

**English** · [Français](README.fr.md)

**[Download](https://github.com/DEV-Velris/Almanach/releases/latest)** (latest version, Windows)

A local dashboard for your **Farming Simulator 25** farm. A small read-only mod writes your farm's data to JSON files; a native Windows app reads them and shows the whole farm on a second screen, with a history that the game itself does not keep.

- **Everything stays on your PC.** No online service, no Almanach account, no web view. The app only uses the network to check for updates (github.com, nothing from your game is sent; can be turned off) and, **only if you ask for it**, to read the savegame on your own game server (see *Savegame on a server* below). One option, **off by default**, shares something: if you turn on the Discord display, Almanach hands a few lines about your game to the Discord app on your PC, and Discord publishes them on your profile (see *Discord* below). The app is a single ~23 MB executable (egui, Rust) and uses about 90 MB of RAM.
- **Read-only.** The mod never changes your game. It observes.
- **English, French and Polish** interface, with a settings page (units, language, thresholds, notifications).
- Developed and tested on the **Le Mechet** map in single player, with Precision Farming, Advanced Damage System, Bank And Credit and a litres-to-tonnes mod, and also tried on **Catuaí** (the Beans & Alpacas DLC map) and **Kinlaig** (the Highlands Fishing DLC map). Every map loads; the map screen shows a background for most of them (see *Map backgrounds* below).

> Not affiliated with GIANTS Software. *Farming Simulator* is a trademark of GIANTS Software.

## How it works

```
Farming Simulator 25  --FS25_Almanach mod (Lua)-->  JSON files in
Documents\My Games\FarmingSimulator2025\modSettings\FS25_Almanach\
                                    |
                     Almanach (Rust app) reads them, keeps a SQLite history per savegame
```

The mod writes one file per topic (farm and weather, finances, vehicles, storage, productions, animals, fields, market, contracts, land, buildings, map outlines, …) and a `status.json` with the errors and the time each section took. The app reads them every second, ignores a file that is still being written, and never writes back to the game folder.

## Features

### Farm
Cash, loan, owned area and monthly building upkeep; a 30-day money curve (from the app's own history); a detailed **weather card** with the end of the current rain, the return of fair weather, the next shower, a 24-hour strip and the following days; the alerts to watch, accepted contracts and the machines currently working (fuel and AdBlue bars, click to open the vehicle).

![Farm](docs/screenshots/01-farm.png)

### To do
One list of the work waiting on your fields, ordered by urgency: contracts about to expire, till under withered crops, harvest, weeding, nitrogen, lime, sowing (with "soil ready" or "to work first"), stones. Rain forecasts appear next to harvest jobs. Filters, sortable columns, a detail panel and a button to open the field.

![To do](docs/screenshots/02-todo.png)

### Map
The in-game map with a zoomable, draggable background and **the real outline of every field**. The side panel works like the game's: crop types (grouped by category), growth, soil composition, points of interest (fields, vehicles, buildings), land ownership, **to-do**, and, with Precision Farming, soil type, pH, nitrogen, yield and seeding rate. Each legend row can be ticked on and off; click an object for its card. Parcels that the game paints from its crop layer without treating them as fields (the **coffee plantations** of Catuaí) are drawn too, with a smoothed outline.

![Map](docs/screenshots/03-map.png)

#### Map backgrounds
The app does not ship the game's maps. It reads the picture of the map (the in-game PDA overview) from **your own files** and keeps a cropped copy in `%APPDATA%\Almanach\maps`:

- **base-game maps** (Riverbend Springs, Zielonka, Hutan Pantai): the loose `overview.dds` in the game's `data\maps` folder;
- **map mods**: the overview image inside the mod's zip, read without unzipping it;
- **official DLC maps**: the DLC is an encrypted archive that only the game can open, so the picture cannot be read. **Catuaí** and **Kinlaig** have a picture built into the executable (a crop of the preview image of the map that GIANTS published on the Farming Simulator blog for the expansion). For any other DLC map the map screen shows a grid with the outlines and markers, and a message saying why. You can supply your own picture: a square image already cropped to the terrain, saved as `<map id>.custom.png` in `%APPDATA%\Almanach\maps` (in the map id, every character other than letters, digits, `_` and `-` becomes `_`; for Catuaí: `pdlc_beansAndAlpacasPack_beansAndAlpacasMap.custom.png`).

The terrain size comes from the mod (Almanach mod 1.2 or later). Reading the files was checked in game on a map mod (Le Mechet) and a base-game map (Riverbend Springs).

### Fields
Crops in progress, harvest-ready fields, pastures (detected near animal buildings, or marked by you), weeds (using the game's weed states, not an average), lime and fertiliser. With **Precision Farming**: nitrogen against the crop's target, pH, soil type, last yield and seeding rate, shown only once a field has been soil-sampled (as in the game).

![Fields](docs/screenshots/05-fields.png)

Plantations you own that have no field (vineyards, coffee…) are listed with your fields and raise the harvest alerts.

### Vehicles
Every vehicle with fuel, condition, hours, value and status. Filters for repairs, fuel, **washing** and **repainting**; average fuel consumption measured by the app. Machines managed by **Advanced Damage System** show their real condition and known breakdowns (the game itself reports 0 damage on them).

![Vehicles](docs/screenshots/04-vehicles.png)

### Storage
Silos, bunkers, bales and pallets, with the value of your stock at the best current price, the best buyer, the trend, and a history curve per product. Warns when a silo is nearly full, and when a bunker silo has **finished fermenting and is ready to open**.

![Storage](docs/screenshots/06-storage.png)

### Productions
Every production site and chain: running, stopped for missing input or full output, input and output stocks, **how long the stock lasts**, and an **estimated margin per hour** at the current best selling prices. A site can be left out of the alerts.

### Animals
Health, productivity, food, water (for buildings with a manual trough) and straw per building, with **"lasts N days"** measured from the app's own history. Buildings you do not use for animals can be ignored.

![Animals](docs/screenshots/08-animals.png)

### Market
All selling points and products, the quantity you own, trends, the best buyer, a **seasonal factor** over 12 months, a 30-day price curve and a "wait or sell" view. **Great demand** events get a banner, a label and an alert if you hold the product.

![Market](docs/screenshots/09-market.png)

### Finances
Income and expenses, and a **monthly review** that separates operating result from investments (vehicles, buildings, land) and loan capital. If you use **Bank And Credit**, the loans (rate, remaining balance, next payment, risk), the bank's rate and your borrowing capacity are shown too, and the app warns when your balance will not cover the next payment. Tooltips explain every figure.

![Finances](docs/screenshots/10-finances.png)

### Contracts
Available and accepted contracts with the reward, the cost of rented machines and the **net**, sortable, with the time left.

![Contracts](docs/screenshots/11-contracts.png)

### Alerts and notifications
A journal of the alerts that are still true (harvest ready, weeds, low pH, low food, water or straw, expiring contracts, fuel, nearly full silos, stopped or starved factories, loan payments, great demand, rain coming while fields are ready, fermented bunker). Each rule has a switch and a threshold; the low pH target follows the Precision Farming soil type, and weeds on harvested or empty fields are only reported if you ask for it. The stock thresholds of a factory (or of one of its inputs and outputs) can be overridden for that factory alone. The **water** alert only concerns buildings with a trough you fill by hand: with automatic water the game has nothing to run out of, and nothing is raised. You can **snooze** an alert for 1 to 30 game days or stop monitoring a building or factory. Optional Windows notifications, grouped when several alerts arrive together.

![Alerts](docs/screenshots/12-alerts.png)

### Discord
Optional and off by default (Settings → Discord): your Discord profile shows the machine you are driving or "On foot", the map and the hours played on the savegame, in turn with the in-game date and weather, and the length of the session. Two buttons lead to Almanach and to its help server; the second one can be hidden or replaced with your own link. Money, loans, player names and files are never included. It needs the Discord desktop app, and disappears when the game is closed. Without the mod, when Almanach reads a savegame, the display is reduced: the map and the hours played of the chosen savegame, in turn with its in-game date, and the time since the game was detected, only while FS25 runs on this PC.

### Savegame on a server (SFTP / FTP)
Without the mod, Almanach can read the savegame on your game server (Settings → Data source → Server): farm, vehicles, storage, productions, animals, market, finances, contracts, fields, map, to-do list and alerts. It looks at its date every minute and only downloads it when it has changed. If the savegame folder is missing or older than the game's latest backup copy (`savegameBackup`), it reads that copy instead and says so. It only ever reads, and only the files it needs: a few XML files, then the ground data of the fields (about 20 MB on a 2 km map, only the files that changed); a read-only account is enough. Field outlines and areas come from the map installed on this PC: without it, or on a DLC map whose files are encrypted, the state of each field comes from a single point and no outline is drawn. Weeds are approximate, and with Precision Farming only the analysed parcels show nitrogen, pH and soil type.

- **SFTP** (recommended): on the first connection, you check the fingerprint of the server's key before your password is sent. If the key changes later, the connection is blocked.
- **FTPS**: explicit encryption, with a trusted certificate; a self-signed certificate is refused.
- **FTP**: possible, but your password travels in clear text. Almanach never switches to it by itself.

The password is kept by the Windows Credential Manager, or asked for each time the app opens if you prefer. The host and account are in `settings.json`, never in the Diagnostic text. A refused password is not tried again. SSH key login and implicit FTPS (port 990) are not supported.

### And also
- **Search with `Ctrl+K`** from anywhere: a field number, a vehicle name, a building, a contract, a screen.
- **Appearance** in Settings: four colour presets (forest, night, charcoal, light), a picker for each colour with its hex code, and a warning when a combination is hard to read.
- **Units**: litres or tonnes, and prices per 1,000 L, per tonne or per 100 kg (it follows a litres-to-tonnes mod automatically).
- **Full screen** with F11 or the button at the top right; the window reopens where you left it (screen, size, maximised).
- **Diagnostic** in Settings: mod version, errors, detected mods, time per section, and a button that copies everything for a bug report.

![Diagnostic](docs/screenshots/13-diagnostic.png)

## Install

1. Close the game and run **`Almanach-Setup.exe`** (no administrator rights). It installs the app, adds it to the Start menu and copies the mod into your mods folder, including a moved one.
2. Start the game, activate the mod for your savegame and load it. The mod writes its files when the savegame starts (a short pause of about 4 seconds at the "Start" click) and keeps them up to date while you play.
3. Open **Almanach** from the Start menu.

On a first install the setup asks for the language (your Windows language is preselected); you can change it later in Settings.

**Updates**: the app tells you when a new version is out and installs it in one click, app and mod together (close the game first). It only runs an installer signed with the project's update key. The check at startup can be turned off in Settings.

**Uninstall** from Windows Settings → Apps. The mod is removed too; your history and settings are kept unless you tick the box.

**Without the installer**: copy `FS25_Almanach.zip` into `Documents\My Games\FarmingSimulator2025\mods` (do not rename or unzip it) and run `almanach.exe` from anywhere.

The files are on the [Releases page](https://github.com/DEV-Velris/Almanach/releases). They are **not code-signed**: Windows may show a SmartScreen warning (More info → Run anyway), once for the setup, and Smart App Control blocks unsigned programs while it is on. You can also build them yourself (see below).

## Settings and files

- App settings and history: `%APPDATA%\Almanach\` (`settings.json`, `saves\<map>_<n>.sqlite`: one history per savegame, kept apart).
- Mod output: `Documents\My Games\FarmingSimulator2025\modSettings\FS25_Almanach\`.
- The only things the app writes outside its own folder: a Windows notification registration for "Almanach" (`HKCU\Software\Classes\AppUserModelId\Almanach.Desktop`, current user, no administrator rights) when notifications are used, sent through PowerShell; the password of your game server in the Windows Credential Manager, if you let it be remembered; and, during an update, the downloaded setup in `%TEMP%\Almanach-update`.

## Performance

The mod is built so that you never feel it: each section runs on its own interval, a section that takes more than 40 ms has its interval doubled, and the heavy reads (Precision Farming soil sampling) only happen while a menu is open. Measured in game on Le Mechet: 5 to 30 ms per pass for the biggest sections, about 3.7 s of work spread over the "Start" screen when the savegame begins. On Catuaí the plantation scan takes about 10 ms per pass. Per-section timings are in `status.json` and in the app's Diagnostic card.

## Compatibility

| Mod / feature | Status |
|---|---|
| Precision Farming | Read in game (nitrogen, pH, soil type, yield, seeding rate, sampling state). |
| Advanced Damage System (0.9.x) | Condition, status and discovered breakdowns. ADS 0.12 is supported in the code but **not tested in game**. |
| Bank And Credit | Loans, rate, capacity, next payment (checked to the cent against a real payment). |
| Litres to tonnes mod (`FS25_ChangeLiter2Tonnes`) | Detected; units follow it. |
| GreatDemandNotification | Not required: great demand is read from the game itself. |
| Multiplayer | **Experimental and untested.** Each player would run the mod and read their own farm; nothing has been run on a server yet. |
| Other maps | The data is read on any map. Checked in game on **Le Mechet**, **Catuaí** (field outlines, positions, background, coffee plantations) and **Kinlaig** (field outlines, background). The background of base-game maps and map mods is read from your game files; DLC maps other than Catuaí and Kinlaig have no background (see *Map backgrounds*). Deutschland: its field outlines were never exported in game. |

## Status

This is a personal project, developed against one savegame (Le Mechet, single player) and tried on two others (Catuaí, Kinlaig). Expect rough edges, and please [open an issue](https://github.com/DEV-Velris/Almanach/issues) with the Diagnostic text. The thresholds that are guesses (for example the lime level without Precision Farming) are marked as such in the source and can be changed in Settings where they have a setting.

## Repository content

| Folder | Content |
|---|---|
| `app/` | the Rust application (`src/`, `assets/`, `Cargo.toml`) |
| `mod/FS25_Almanach/` | the game mod (`Almanach.lua`, `modDesc.xml`, icon) |
| `installer/` | the Windows installer (NSIS) |
| `tools/` | `build_zip.py` (builds the mod zip), `build_installer.sh` (packages the installer), `signing/` (signs a release for the in-app update), `test_farmexport*.py` (Lua tests with a mock game), `make_logo.py` (logo and icons) |
| `docs/screenshots/` | the images above |

## Building

**The mod zip** (Python 3):

```sh
python3 -I tools/build_zip.py        # creates mod/FS25_Almanach.zip
```

**The app** (stable Rust):

```sh
cd app
cargo build --release                 # Windows: target\release\almanach.exe
ALMANACH_TEST_DATA=<folder with exported JSON files> cargo test --release
```

The project is cross-compiled from Linux (`app/build.sh`, MinGW) by its author; a native Windows build with the GNU toolchain should work, but it has not been tried. The map backgrounds of Catuaí and Kinlaig are embedded in the executable as a fallback (`app/assets/*_map.png`).

The Lua tests (`tools/test_farmexport.py`, `test_farmexport_mp.py`) need the `lupa` package.

**The installer** (NSIS 3), once the exe and the mod zip are built: `tools/build_installer.sh`. For the in-app update, a release must carry `Almanach-Setup.exe` and its `.minisig` signature ([minisign](https://jedisct1.github.io/minisign/), see `tools/signing/`). A fork needs its own key (`PUBLIC_KEY` in `app/src/update.rs`).

## Credits

- Icons: [Lucide](https://lucide.dev) (ISC licence, `app/assets/LUCIDE-LICENSE.txt`).
- Font: [Inter](https://rsms.me/inter/) (SIL Open Font License 1.1, `app/assets/INTER-LICENSE.txt`).
- Interface: [egui / eframe](https://github.com/emilk/egui). Storage: SQLite through `rusqlite`.
- Map backgrounds: crops of the preview images of the *Catuaí* map (Beans & Alpacas expansion) and of the *Kinlaig* map (Highlands Fishing expansion) that GIANTS Software published on the Farming Simulator blog, which belong to GIANTS Software.

## Licence

Almanach is free software, under the [GNU General Public License v3.0](LICENSE). You may use, modify and share it, provided you credit the author, keep the same licence and publish the source code of your changes.

## Author

Velris
