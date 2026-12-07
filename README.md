# Riftclip

A personal League of Legends companion for Windows, written in Rust: automatic
match recording with an event timeline and clips, plus an in-game rank viewer
and item-gold difference panel. Nothing is injected into the game; all data
comes from Riot's local APIs.

## Status

Personal-use and in daily use on Windows 11: recording (1440p60; audio: League only, League +
Discord voice mixed into one track, or all computer audio except Riftclip, set in Settings >
Recording > Audio), the library
window, automatic clips, champ select, the in-game rank and gold overlay and instant death replays
all work. The in-game overlay and replay need the game in Borderless mode and Smart App Control off.

## Requirements (Windows PC)

- Windows 10 2004 or later (Windows 11 recommended)
- [Rust](https://rustup.rs) with the MSVC toolchain and the Visual Studio C++ build tools
- `ffmpeg.exe` on PATH: `winget install Gyan.FFmpeg`, then open a new terminal
- The WebView2 runtime (already present on Windows 11)

## Install and update

From the repository (after `git pull` to update):

```
powershell -ExecutionPolicy Bypass -File install.ps1
```

It quits a running Riftclip (finishing any recording first; it refuses while a game is running),
builds everything, copies the programs to `%LOCALAPPDATA%\Programs\Riftclip`, adds a Start menu
shortcut and starts it. Riftclip then starts by itself when you sign in to Windows (Settings >
Recording turns this off). A green-triangle icon appears in the system tray (it may be under the ^
arrow). Matches are recorded automatically; "Open library" in the tray menu opens the library window.

**Updates from inside Riftclip:** it checks for new code a minute after starting and every six
hours (with `git fetch` in the repository it was built from, using your own git login). When there is
some, "Update available" shows in the sidebar; Settings > Updates lists what changed and **Update now**
opens a PowerShell window that runs `install.ps1 -Pull`: it quits Riftclip (finishing any recording),
pulls, builds, installs and starts it again. It refuses while a game is running.

To run a build without installing: quit Riftclip from its tray icon, then `cargo build --release`
and `target\release\riftclip-app.exe`. Use a full build, not `cargo run -p riftclip-app`: the in-game
overlay is a separate program, `riftclip-overlay.exe`, that only a full build updates. If it is out
of date the app says so in its status and in `riftclip.log`, and runs without it.

Everything is stored in `Videos\Riftclip`. If something misbehaves, `riftclip.log` in that folder
says what happened (it is kept under 5 MB; the previous part is `riftclip.old.log`).

## Using the library window

The match page opens on a large player with the result, KDA, CS per minute and gold lead over it
(they fade while the video plays). Below it: performance tiles compared with your earlier games,
the gold lead over the game (click it to jump there), the players with ranks and op.gg links,
Highlights (the match's clips; closed until you click it, and it remembers) and Moments (each with
the gold lead at that time and how it swung over the next 15 seconds). The gold lead is recorded for
matches played from this version on, in games with opponents.


- **Matches:** pick a match on the left. Click a marker or a timeline row to jump to 5 seconds before that moment.
- **Timeline filters:** the chips above the moment list (Kills, Deaths, Assists, Objectives, Marks, Others) choose which
  markers show, each with its own icon. Your choice is remembered.
- **Watching clips:** clicking a clip plays it on the full match timeline, with its range highlighted; it stops at the
  clip end. For older matches whose full recording was deleted, the clip plays in the same viewer on its own.
- **Favorites:** star a clip (☆) in a match, in Clips, or while watching it; the ★ Favorites tab lists them.
- **Cutting a clip:** press **Clip** on a timeline row, or use **Set start** / **Set end** (keys **I** / **O**) and drag the gold handles, then **Save clip**. Clips are cut on one-second boundaries.
- **Bigger player:** **Larger** (key **L**) hides the side list and panels; **Full screen** (key **F**, or double-click the video) fills the screen. **Esc** returns.
- **Keys:** Space plays and pauses, Left/Right skip 5 seconds (with Shift: 1 second).
- **Grouping:** Date, Champion or Mode above the Recent list. Champion and Mode make collapsible
  sections, biggest first, each with its games, record (where known) and overall KDA ratio.
- **Calendar:** above the Recent list (the calendar button hides it). Days you played are marked,
  green or red by more wins or losses; click one to jump to that day's games.
- **Lane vs par:** for matches played from this version on, your lane gold lead (item gold, you
  against your lane opponent) is plotted against your champion's **par** for your role from
  [Summoner Select](https://summonerselect.com/par): the lane lead at which it wins half its games.
  It shows your win chance (rest of the team even) at 10, 15 and 20 minutes, and at any minute on
  hover. In game, the Tab scoreboard shows par and that win chance under your lane's gold number.
  Par data is downloaded at most once a day and cached in the data folder (`par`).
- **Clips:** every clip, automatic or saved by you; click one to play it, rename, delete or show its file.
- **Settings:** the heading font (Inter by default, 15 others bundled under the SIL Open Font License), recording quality, which moments become automatic clips and their padding, how many full recordings are kept, and the hotkeys.
- **Storage:** full recordings of only the **3 most recent matches** are kept (changeable in Settings). Clips are never deleted, and older matches keep their timeline and players.

## Teamfight Tactics

Riftclip records TFT games **without reading anything from the game**. Before it touches the
in-game API it asks the League client which game is starting. In a TFT game it never calls the
in-game API: the match is recorded from the game starting to it closing, with no overlay and no
instant replays. Marks on its timeline come from you:

- **F6** (Settings > Teamfight Tactics) marks a fight; **F9** still adds a plain mark.
- Roll-downs and XP buys are marked from your own **D** and **F** presses, watched without taking
  them: three or more rerolls in a row mark a roll-down, F more than once in a row marks an XP buy.
  Clicking the shop's buttons is not seen. Turn this off in Settings > Teamfight Tactics.

**TFT lines** (in the library window) has four views, all built from the current set's comps on
[tftflow.com](https://tftflow.com/) and what you enter by hand. Nothing is read from the game.

- **Lines:** enter your components (click adds, right-click removes), completed items, artifacts and
  emblems, units, augments and any of tftflow's other conditions you meet (e.g. a unit from an orb).
  Lines are grouped **by tier**, each comp's tftflow tier raised by the conditions you meet (up to
  its maximum tier), and ordered within a tier by fit: items your components make for it, units
  you hold on its board. Each line shows why, and which conditions would raise it further. Feeders
  that use your units show above the list. Click a line for everything tftflow has on it: the
  final board with positions and items, active traits, when to play, every carry build, item
  priority and which item each component goes into, openers, augment setup and augments, the tier
  conditions (click one to say you have it), the packages in it, the comps you can pivot to and the
  feeders that lead into it.
- **Packages:** groups of 3 or 4 units that synergise on their own: every unit is in a trait the
  group activates, and together they reach at least two trait breakpoints (their width). They are
  found in the comps' boards (kept when two comps share one, or when it is wide on its own); comps
  that share a package are easy to pivot between.
- **Feeders:** early boards that are strong for tempo and play into real lines: tftflow's openers,
  and cheap packages grown with the cheap units that add the most trait breakpoints.
- **Shop tags:** the units to highlight in the shop: as many comps and single units as you like,
  with named saves to switch between (`tftflow/shop_tags.json`). The in-game highlight itself is
  not built yet.

- **History:** your TFT games from Riot's TFT match API (as tactics.tools gets them), with
  your own API key from developer.riotgames.com, your Riot ID and server (Settings > Teamfight
  Tactics): average place, top 4 and wins overall and by the comp each game was closest to, each
  game's board, items and augments, and its recording. Synced after each game; any player can be
  looked up by Riot ID.
- **Explorer:** boards collected with your key (every player of your matches, or of the
  Challenger/Grandmaster/Master ladder of your server), filtered by units (stars, items),
  items, traits, augments, level and patch, each included or excluded, and broken down by unit,
  item, trait, augment or the items on a unit, with frequency, average place and **delta**
  (average place minus the filtered boards'; negative is better). Kept in `tftflow/explorer.json`.

- **Units:** every unit's category (below), changeable; changes apply everywhere and are kept with
  the package edits.
- **Stage 1: hold these** (on the Lines page): the units to keep on the bench for the
  components you have. The lines your components point to (by tier and by how well the items
  fit) vote for the 1- and 2-costs they open with or use early, most of all a unit that would
  hold an item your components make for that line; strong units for their cost get a little
  more. **If the next component is** tries each component that could drop and shows who moves
  up, who drops out and which line would lead.
- **Top players from boards like yours** (on the Lines page, once you've entered two or more
  units): tracked players' VOD games whose opener shares your units: what they went into and how
  it went, when they levelled, and the closest games to watch on Twitch. Lines they went into
  carry a "pros" badge.
- **Review:** your games next to tracked players' on the same patch. Your TFT recordings are read
  after each game (stage, level and trait panel, as for VODs) and matched to your Riot match.
  **Where you lose placements** lists what stands out across games: levels you reach later than
  top players do in top-4 games, comps and openers you do worse with than they do, augments that
  go worse for you or that they never take. Each game shows its opener and what top players got
  from it, each level against theirs, and your augments against their pick counts. **Sessions**
  groups games played close together, with your rank (read from Riot's API after each game) and
  the LP each session won or lost; after three bottom-four games in a row in a session,
  Riftclip suggests a break.
- **Ladder (Meta › Comps, Meta › Augments & units):** how comps, augments and units actually do
  among top players, from the Explorer's boards (top Challenger players' recent matches, collected
  every few hours while Riftclip runs; the newest four patches are kept). Every average is
  adjusted for sample size (pulled toward what's expected by 20 games' worth) and shown with its
  90% range, so a handful of lucky games can't top a list; differences that could be luck are
  faded. Comps get a ladder tier, measured against the average of boards matched to a comp (boards
  knocked out early match no comp as often, which would otherwise flatter every comp), shown
  against tftflow's: **Better / Worse than tftflow says**, **Strong and uncontested** (surely above
  average and played less than most) and **Popular but losing**, with the change since the last
  patch. Augment effects are measured inside the comps they were played in, so an augment isn't
  credited for the strong comps it goes with. **Rank lines with ladder results** (on by default)
  moves tftflow's tiers toward the ladder's where there are enough boards (all the way from about
  60 boards), and adds how your augments and items do in each comp ("Slammin' −0.4 here"); the
  stage 1 holds follow. Each comp's page has **On the ladder**: what its carries' items, full
  builds, augments, final level, 3-stars and flex units do against the comp's own average, and
  tftflow's builds marked with how they do (or that they're rarely built), with the ladder's best
  build where it differs. Line cards show the comp's ladder average and play rate; unit cards show
  how often a unit is fielded and what its 3-star is worth; with nothing entered, the Lines page
  opens on this patch's best comps, uncontested ones and the augments that help most. The review
  compares your comps against the ladder too, and flags only gaps unlikely to be luck.
- **Without a Riot API key:** two sources still work. Meta › Comps and Augments & units read
  tactics.tools' public stat pages (robots.txt allows them; read a few times a day with Riftclip's
  own user agent, and labelled as tactics.tools wherever shown): units, items, 3-stars and trait
  levels over every board on the page's sample (about 20,000 Diamond+ boards), and the most played
  comps — so comp tiers there lean on tftflow's, while unit, item and 3-star evidence is full.
  Augment stats aren't on the public pages. And **Watch VODs for openers** needs only yt-dlp: it
  lists a streamer's past broadcasts itself, finds each game in a VOD from the stage label (a frame
  every 90 s), reads each game's early boards, levels and opener as usual, and reads the placement
  from the end-of-game banner. Games without a placement still count: a pro chose that opener, so it
  counts toward how often openers are played (and sits at neutral in "Strongest"). The streak
  badge by the gold (a flame for wins, ice for losses) is read too, so each game's early stage (2-1
  to 3-2) is a **win streak** (5+), a **loss streak** (5+) or **mixed**, shown on openers, games
  and "Top players from boards like yours". A Riot key adds exact placements, augments and comps
  per game.
- **Streamers:** track top players by Riot ID (and Twitch channel). **Add top streamers** tracks
  Dishsoap, k3soju, Wasianiverson, Robinsongz, Setsuko, Kurumx and Milk by name; a player added
  without a tag gets it on the first sync (the usual tags are tried, and the account on the
  server's Master+ ladder is taken). Their games come from Riot's API (60 the first time, then
  new ones; every board also goes into the Explorer). **Watch VODs for openers** finds each of
  those games in the streamer's Twitch VODs (Twitch's official API, your own application) and
  reads its early game straight from the stream: yt-dlp or streamlink (installed by you, set in
  Settings) gives the video's address, and ffmpeg grabs one frame every 20 s from about stage
  1-4 until 3-2, so the broadcast is never downloaded. Each frame's stage, level and trait panel
  are read with Windows' text recognition (where the stage can't be read, the level places the
  frame: 3 is about 2-1, 5 about 2-5, 6 about 3-2). The panel lists every trait on the board,
  active or not, so the units are worked out from the counts: the set of different units whose
  traits add up exactly (cheap units early, units tftflow's openers use, not locked units, at
  most as many as the level allows), or the closest fit when an emblem or a misread breaks it.
  The fullest stage-2 board is the opener (matched to tftflow's openers by its units, else its
  traits), kept with the game's placement, augments and final comp from Riot, and the round
  each level was reached. **Keep
  collecting** does all of this every three hours while Riftclip runs. The page opens on **All
  tracked players** (pick one streamer to see theirs): games and placements, the comps they play
  most, **Leveling cadence** (the average round each level is reached, in top-4 games and the
  rest), **Augments** (Riot's match data: the most picked first, second and third augments with
  their average placement) and the openers. Everything can be limited to one patch, and **What
  changed** compares the newest patch with the one before: comps, openers and augments played
  more or less, with their average placement then and now. **Openers and what they
  became** ranks openers by placement (Strongest, pulled toward 4.5 with few games) or by how
  often they are played, with what they turned into. **Read a video** does the same for a file
  (a saved VOD or your own TFT recording). Kept in `tftflow/streamers.json`.

Hovering any unit shows its card: cost, role, traits, stats, ability, how to unlock it (for
unlockable units, which every unit picker includes), the comps using it and its best items, and
its category: a **healing** or **shielding** tank, or a carry dealing **consistent**, **burst** or
**damage-over-time** damage to a **single target** or an **area**, read from its role and ability
(the card says which words decided it).

**Shop frames** (Settings > Teamfight Tactics, off by default): while a TFT game runs, Riftclip
reads the five shop cards' names off the screen with Windows' text recognition (only the screen,
never the game) and the overlay frames the cards holding a unit tagged in Shop tags. Line the
cards up with the outline option or `riftclip-overlay.exe --demo-shop`.

Packages and feeders can be renamed, edited, removed (and restored) or added in the window; the
changes are kept in `tftflow/packages.json` in the data folder (editable by hand too) and survive
refreshes. **New game** clears your picks. Comps are downloaded at most once a day into the data
folder (`tftflow`) and their icons kept in `tftflow/img`; **Refresh comps** downloads them again. To
try it from a terminal:

```
cargo run -p tft --example tft_lines -- out DA_Component_RecurveBow DA_Component_NeedlesslyLargeRod
cargo run -p tft --example tft_packages -- out/dataset.json
```

## Importing from Outplayed

Settings > Import from Outplayed finds every League clip Outplayed saved through Outplayed's own
records (its library backups in `%APPDATA%\Overwolf\<Outplayed>\media-db-backup`), on any drive,
plus any clips in Outplayed's usual folder (or the "Also look in" folder) its records miss. They are
moved into one **archive folder** (setting, e.g. `E:\RiftclipArchive`; empty means the data folder's
`clips`), a folder per game, as one match per game with Outplayed's own timing. Clips imported
earlier move there too. "Look for clips" only counts them (and says on which drives they are, and
how many recorded clips were not found); nothing moves until you press the Move button. Moving
within a drive is an instant rename (put the archive on the drive the clips are on for big imports);
between drives it copies, then deletes the original once the copy is complete. Clips are in the
library as soon as they are moved; thumbnails are made afterwards, several at a time. If it is interrupted,
run it again: clips already moved are not planned again. Other games' clips stay where they are.

**Champions:** "Fill in champions" (also run right after an import) reads Outplayed's own records
(its library backups in `%APPDATA%\Overwolf\<Outplayed>\media-db-backup`) and fills in each imported
match's champion and K/D/A (not win/loss: Outplayed's is not reliable), and puts the kills, deaths and assists from each clip on the
timeline. Keep Outplayed installed until this has run. Anything Outplayed has no record of is looked
up in your League match history when the League client is open.

**Recognise from video:** for imported matches that still have no champion (older clips Outplayed
kept no record of), "Recognise from video" looks at a few frames from each match's clips and
recognises the champion from the four ability icons in the HUD (they look the same in almost every
skin). The first run searches a sample of frames for where your HUD shows the abilities (about a
minute) and saves it in `champion-layouts.json`; after that each match takes a moment. A match is
only filled in when its frames agree, so a match with only death or spectator footage stays empty.
It uses every core and stops by itself if a game starts; "Stop" keeps what it found so far.

To check one clip or screenshot by hand (and see where it looked), run
`cargo run --release -p engine --example champ_detect -- <clip.mp4|screenshot.png> [seconds]`;
it saves `<input>.detect.png` with the matched icons boxed.

## Champ select

When a champ select starts, Riftclip opens its library window on the **Champ select** page (turn this off in Settings). The page shows:

- **Your pick** with links to its **op.gg build** for your role and its **onetricks.gg** page.
- **Both teams:** champion (dimmed while only hovered), role, Riot ID linked to op.gg, and solo rank. **Your team on op.gg** / **Enemy team on op.gg** open a multisearch.
- **Enemy picks** each get an **op.gg matchup** link (counters page for your champion against theirs) and an **onetricks matchup** link (your champion's build against theirs, in your role, e.g. `onetricks.gg/champions/builds/Viktor?matchup=Jinx&role=bot`). The enemy in your lane is marked **Lane opponent**.
- **Hidden names:** when Riot hides players' names (usually allies and enemies in ranked solo/duo), Riftclip shows "Hidden by Riot" and never tries to look them up. Picks still appear.

To check what the League client reports, run `cargo run -p league --example lcu_probe` during a champ select and paste the output.

## In-game overlay

Needs **Smart App Control off** (Windows Security > App & browser control >
Smart App Control settings); it blocks the overlay program because it is not
signed. The game must be in **Borderless** mode.

- **Ranks:** on the loading screen and for 10 seconds into the game, then while **F7** is held.
  Each row also shows the player's mastery of the champion they are on (crest, level, points), from
  the League client; a match's Players table keeps it too.
- **op.gg:** the overlay cannot be clicked, so the links are in the tray menu ("Enemy team on op.gg")
  and in the library window's Players panel (each name, plus team buttons), also during a match.
- **Gold difference:** while **Tab** is held (the scoreboard), between each pair of lane
  opponents, plus the team total. Green means your side has more item gold.
- Settings > In-game overlay turns each part on or off, sets the ranks key and panel size,
  and moves the gold numbers if they do not line up with the scoreboard.

To check the panels without the app:

```
target\release\riftclip-overlay.exe --demo
target\release\riftclip-overlay.exe --demo-gold
```

Close a demo with `taskkill /IM riftclip-overlay.exe /F`.

## Instant replay

When you die, the last 8 seconds (ending 2 seconds after the death) play muted
in a corner window over the game, about 3 seconds after the death. It closes
when it has played or when you respawn.

- **F10** switches it between the corner and a large view (95% of the screen, centred, with a red
  border so the live game shows around it), or with no replay showing, plays the
  last one again; **F11** closes it. Riftclip reads these keys without taking them, so the game
  still receives them.
- Length, corner, size, keys and on/off are in Settings > Instant replay.
- The game must be in **Borderless** mode; nothing can show over exclusive Fullscreen.

## Command-line tool (same engine, no tray or window)

```
cargo run -p engine --release --bin riftclip-cli
```

## Tests

```
cargo test --workspace
```

To capture real API data for the tests, run during a match:

```
cargo run -p league --example dump_live -- crates/league/tests/fixtures/allgamedata_real.json
```
