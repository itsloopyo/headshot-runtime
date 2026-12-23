---
name: head-tracking
description: Add Headshot webcam head tracking to a game or app, or upgrade or check the Headshot it already has. Covers Godot, Unity and Unreal projects, web games (three.js, Babylon.js, PlayCanvas and others), Electron apps, games on their own engine in C, C++, C# or anything that calls C, and iPhone, iPad and Android apps, Capacitor or native. Use when the user asks to add head tracking, webcam head tracking or Headshot to a project, to update or upgrade it, or to check that it is set up right.
argument-hint: "[add | upgrade | check]"
---

# Headshot head tracking: add it, upgrade it or check it

Headshot turns and leans a game's view with the player's head, read from their webcam. It ships
with the game, and nothing is fetched from anyone else's server while it runs.

The user may say what they want: `add`, `upgrade` or `check`. With none of those, step 4's
table decides from the project. A `check` changes nothing until the user agrees to the fixes it
proposes, and never upgrades.

You are working in someone else's project, so the order matters:

1. **Look** at the project, changing nothing.
2. **Check** whether a newer release than this one is out.
3. **Tell the user** what you found and everything you are about to do, ask what the project
   could not answer, and wait for their go-ahead.
4. **Install**, upgrade or check the package.
5. **Wire it up.**
6. **Check** your work.
7. **Report.**

## The rules

- Change nothing in the project before the user has read step 3's message and said to go ahead.
- Install only the release this skill carries. Never fetch a package from anywhere but a `url`
  in release.json.
- Tracking stays off until the player turns it on.
- Tell the user only what this skill's files, the package's own README and the project show you.
  Promise no platform, engine version or behaviour they do not name.
- Never commit, push or publish anything, and never change a file outside the project.
  Downloads go in a new folder in the system's temporary folder.

## What this skill carries

In its own folder, the one this file is in (`${CLAUDE_SKILL_DIR}` in Claude Code):

- `release.json`: the release this skill installs. Its `version`, and under `packages`, by the
  key each guide names, the download's `url`, its `sha256`, its size in `bytes` and the
  `platforms` it has libraries for. `downloads` is the page releases are published on, and
  `latest` and `plugin_latest` say where the newest is found. In a build made to try the skill
  those three are `null`.
- `CHANGES.md`: every release's notes up to this one, newest first.
- `MODELS-LICENSE.txt`: the Headshot Model Licence, which the Headshot models in every package
  (its `headshot` models folder) are under. GeoCalib's camera tilt net, in `geocalib` beside it in
  every package but `ios`, is under CC BY 4.0, with its licence in that folder.
- `platforms/`: a guide for each kind of project, with its side of each step.

## 1. Look

Read, and change nothing. If the working folder is not the project, ask where it is.

**What kind of project is it?** Take the first row that fits, and say which you took. A repository can
hold more than one game or app: a web game and a native port of it, say, or one game with its own
project for each system. Look past the root for them (a `native`, `ios` or `android` folder, a Cargo
or CMake workspace), take the first row that fits each, list them in step 3 and ask which to do. Each
is then installed, wired and checked by its own guide. A native game that also builds for phones
takes `platforms/c-library.md` for its desktop builds, and `platforms/ios.md` and
`platforms/android.md` for those.

| The project has | Read |
|---|---|
| `project.godot` | `platforms/godot.md` |
| `ProjectSettings/ProjectVersion.txt` and `Packages/manifest.json` | `platforms/unity.md` |
| a `.uproject` file | `platforms/unreal.md` |
| a page or a game that runs in a browser: `package.json`, or plain HTML and JavaScript | `platforms/web.md`; then also `platforms/electron.md` if `package.json` lists `electron`, `platforms/ios.md` if it lists `@capacitor/ios`, and `platforms/android.md` if it lists `@capacitor/android` |
| an Xcode project for iPhone or iPad, with no Capacitor | `platforms/ios.md` |
| an Android app's Gradle build (`AndroidManifest.xml`) | `platforms/android.md` |
| its own engine, in C, C++, C#, Rust or another language that can call a C library | `platforms/c-library.md` |

If none fits, tell the user what Headshot covers (the table) and stop. A guide that stops still
has you do step 2 and give the user release.json's `downloads` address. If release.json's
`packages` has no entry for the package the guide installs or names, this copy of the skill does
not carry it (a build made to try the skill carries only the package it was made for): say so,
and stop.

**What the guide asks for**, and the Headshot version installed, if any. A folder you would
replace has to hold the file the guide names as showing it is Headshot's: if it does not, it is
not Headshot's, so stop and ask. One exception: a folder named `headshot` or `Headshot` that holds
Headshot's own files (`headshot_engine`, `headshot-tracker`, `HeadshotFFI`, or a `pose-*.onnx` beside
`head-localizer.onnx`) is a copy from before versions were written down, or one the project's own
build put there. If git ignores it and no build step makes it any more, it is left over: list it in
step 3 as replaced. If a build step still makes it, ask.

**What every project is asked**, as far as its files show:

- Version control. With git, run `git status` and note uncommitted changes. Or note that there
  is none.
- What the head is for: turning and leaning the view, or steering the player (a ship, a car, a
  character, a cursor). Look for a design document, a pose or head input the game already reads, and
  a camera meant to stay fixed. Most games want the view. If the project does not say, ask in step 3.
- The view: the camera the player sees through, the code that turns and moves it, and code that
  aims, shoots or picks along that camera's own transform.
- Head tracking the game already has (TrackIR, OpenTrack, its own), and anything that listens on
  UDP port 4242.
- The options or settings menu, and how the game saves its settings.
- The input system, and the keys and buttons already bound.
- A crosshair or aim marker fixed to the middle of the screen.
- Credits, an about screen or a third-party notices file. Failing those, its README or the text
  of its store page, if either is in the project.
- What the project is: a game, a mod for one, a tool for game developers, or something else.
- The systems it ships for.

For a `check`, also compare the wiring with step 5 and the guide now: what is missing, wrong or
there twice.

## 2. Is a newer release out?

If release.json's `latest` is not `null`, fetch it once (a GitHub API address) and read
`tag_name`. If that names a later version than release.json's `version`, a newer release is out.
This skill installs only its own release; the newer one comes with a newer copy of the skill:

- Any time: start Claude Code with `claude --plugin-url` and release.json's `plugin_latest`. That
  session has the newest skill.
- Another coding agent: download `plugin_latest`, unpack it in place of this plugin's folder,
  and follow its `skills/head-tracking/SKILL.md`.

If the user asked to upgrade and a newer release is out: when the project already has this
skill's version, give them those two ways and stop. Otherwise recommend they get the newer
skill first, and ask in step 3 whether to stop for that or go on with this release. If the fetch
fails, say so in one line and go on.

## 3. Tell the user, ask, and wait

Send one message before you change anything. It should read in a minute, in this order:

1. **One line** on what you found and what you will do: "A Godot 4.4 game with no Headshot: I
   will add Headshot 0.0.3." If the game ships for a system the package does not cover (its
   `platforms` in release.json, as the guide reads them), say so in that line, in plain words:
   "It ships for iPhone, and this package has nothing for iPhone: the phone gets no head
   tracking." Then ask whether to go on at all.
2. **Every change**, as a list: files added (with the package's size, from release.json), files
   edited and what for. Mark what is left to the user by hand (the guide says which). Say that
   the package's folder is replaced whole, so edits made inside it are lost. Nothing in the
   report should be news.
3. **The credit**, on its own line. The models' licence requires the words "Head tracking by
   Headshot" and the address https://github.com/itsloopyo/headshot-runtime in the game's
   credits, about screen or notices, or, if it has none of these, in its documentation or on the
   page it is downloaded or sold from. Say where you will add them.
4. **One line each:**
   - Licences: the code is under the Headshot Runtime Licence, free for anything but clones, ports
     and remakes of other people's games made without their permission. The models are under the Headshot Model Licence: free, with that
     credit, in games, free mods for games, tools and plugins for game developers, and anything
     non-commercial, but not in clones, ports or remakes of other people's games made without their
     permission. Its text ships with the game. The camera tilt net in the models'
     `geocalib` folder (none in the `ios` package) is GeoCalib's, under CC BY 4.0, with its own
     licence file.
   - Systems: release.json's `platforms` for this package, and what the guide says of others.
   - What to know: the guide's whole "Tell the user first", in its words.
   - What the player gets: a setting that is off until they turn it on, and a camera that opens
     only while it is on, its picture read on their machine.
   - A newer release, if step 2 found one.
5. **Settings**: the choices below, one question each, in plain words, with the default as the
   answer you recommend. Ask only about what the guide's platform has.
6. **Questions**: only what the project could not tell you, each with the answer you recommend.
   If you have a tool for asking the user questions, use it, for the settings too.
7. **Closing**: ask them to close the engine's editor, the game and any dev server before you go
   on. On Windows an open editor keeps the package's libraries locked.

An upgrade's message is shorter: the one line, the changes, the release notes' lines (step 4),
the credit only if the game does not have it yet, a newer release, the settings the installed
version did not have, the questions, and the closing request. A check's is the one line, what you would fix and how, the credit if it is
missing, and the questions; with nothing to fix, say so and stop.

The settings. A setting the user leaves at its default is not written into the game at all, so the
game uses the runtime's default, and gets any retuned default when it upgrades.

- **Phone and other trackers (OpenTrack).** "While head tracking is on, the game can also take
  head poses from another head tracker that speaks OpenTrack's protocol, such as a phone app,
  over UDP port 4242." Choose one: on every network, so a tracker on another device can send
  (the default); this computer only (127.0.0.1), so only a tracker running on the player's own
  machine is heard; or off. If the game already uses port 4242, ask for another port.
- **Phone trackers, for the player.** Whether the options menu also gets an "OpenTrack" choice
  of those three, so the player decides. The default is no: what the user chose above holds.
- **Smoothing.** "How much the view is smoothed. The default keeps the view steady while the head
  is still, and follows a moving head without the lag a fixed filter adds to slow turns." Choose:
  the default; or a "Smoothing" slider in the options menu for the player, from 0 to 1 and starting
  at 0.5, which sets the `headlock` filter's amount.
- **Field of view.** "The tracker finds the webcam's field of view itself, unless it is set. Changing it
  means centring again." Choose: leave it (the default); or a "Camera field of view" setting in degrees
  for the player.
- **Camera tilt.** "The tracker measures how the webcam is tilted from its first frames and again at each recenter, so leaning
  toward the screen moves the view forward even if the head was tipped up or down when it was
  centred." Choose: on (the default), or off.
- **Keep the centre.** "The game remembers, for each camera, where the player's head is when they
  look straight ahead, so the next session starts already centred." Choose: on (the default), or
  off: a fresh centre every time the game starts. In Godot, Unity and Unreal it is a setting. With the
  C library and on the web the guide's wiring keeps it: for off, leave that part out.

On iOS and Android ask none of these: their trackers differ, and the guide says what applies.
Elsewhere each setting is:

| Setting | Godot | Unity | Unreal | C library | Web, Electron |
|---|---|---|---|---|---|
| OpenTrack port, 0 for off | `opentrack_port` | `OpenTrackPort` | `SetOpenTrackPort` | `headshot_session_set_opentrack_port` | none |
| This computer only | `opentrack_local_only` | `OpenTrackLocalOnly` | `SetOpenTrackLocalOnly` | `headshot_session_set_opentrack_local_only` | none |
| Smoothing | `set_smoothing("headlock", amount)` | `SetSmoothing("headlock", amount)` | `SetSmoothing("headlock", Amount)` | `headshot_session_set_smoothing` | `setSmoothing({ ...DEFAULT_SMOOTHING, amount })` |
| Response curves | `set_response_preset("cockpit")`, `set_response` | `SetResponsePreset("cockpit")`, `SetResponse` | `SetResponsePreset("cockpit")`, `SetResponse` | `headshot_session_set_response_preset`, `headshot_session_set_response` | none |
| Response curves on OpenTrack too | `opentrack_response` | `OpenTrackResponse` | `SetOpenTrackResponse` | `headshot_session_set_opentrack_response` | none |
| Field of view | `fov_deg` | `FovDeg` | `SetFovDeg` | `headshot_session_set_fov` | `setFov(deg)` |
| Camera tilt | `camera_tilt` | `cameraTilt` | `bCameraTilt` in the game's config | `camera_tilt` in `headshot_config` | `cameraTilt: false` |
| Keep the centre | `keep_centre` | `keepCentre` | `bKeepCentre` | in the wiring | in the wiring |

Typical questions:

- What the head does, when the project does not say: turn the view (recommend this), or steer the
  player with the view left alone. Say which you will do in the message's first line either way.
- Which scene or camera is the player's, when there are several.
- Where the setting goes when the game has no options menu. Recommend a free key that turns
  tracking on and off.
- Which key and pad button recenter. Recommend free ones.
- Where the guide has no way to keep a crosshair on the aim: whether to draw it where the aim
  falls instead (step 5).
- Where the credit goes, when the game has no credits, about screen or notices.
- Whether to go on over uncommitted changes, or with no version control: they will want to
  review and undo your changes.
- Whether the project is allowed by the models' licence, when it is not plainly a game, a free
  mod, a tool for game developers or non-commercial. Read clauses 1 to 3 of `MODELS-LICENSE.txt`,
  say which clause it may fall under, and go on only once they say it is covered.
- Whether they have permission, when the project looks like a clone, port or remake of someone
  else's game: its name, readme, art or code names that game, or it copies one closely (clauses 2(e)
  and 3(g)). Name the game, ask who gave the permission or which public licence from the original's
  owner allows it, and go on only once they have told you, or have said it is a copy made only to
  learn from that they will not publish. Sharing a genre or mechanics with another game is not a
  reason to ask.

Stop, and install nothing, if the user will not have the credit, or the project is plainly one
that clause 2 rules out: a clone, port or remake of someone else's game made without permission,
a head tracker for other programs, training other tracking models, a
paid mod, charging for the models or for a wrapper over them, or business or government use
outside games and game development.
Tell them why, and that anything the licence does not allow needs itsloopyo's agreement in
writing (clause 6 says how to ask).

Then wait for the go-ahead.

## 4. Install, upgrade or check

Compare the version the project has with release.json's:

| The project has | Do |
|---|---|
| No Headshot | Install, then wire it up. |
| An older version | Upgrade: replace the package, make the code changes the release notes need, then check the wiring. For a `check`, download nothing: check the wiring, and say that `upgrade` brings it to this version. |
| This version | Download nothing. Check the wiring against step 5 and the guide, and fix what step 3 listed. |
| A newer version | Stop. The project has Headshot X, newer than this skill's Y: give step 2's ways to get the newer skill. |

A package with no version written in it is from before versions were written down: treat it as
older than every release in CHANGES.md.

**The release notes.** For an upgrade, read every release in CHANGES.md after the installed
version, up to and including this one. Tell the user each line under "Breaking changes" or
"Changed defaults" that touches this package or the tracker itself (the guide's "Upgrades" says
which names to look for), and make the code changes the breaking ones need. Other lines need
nothing. Copy the package's licences into the game's notices again, since they may have changed.

**Download and check it.**

1. Make a new, empty folder in the system's temporary folder and download the package's `url`
   into it.
2. Work out the file's SHA-256 and compare it with release.json's `sha256`, ignoring case. If
   they differ, stop, tell the user, and install nothing.
3. Unpack it into a second new, empty folder.

On Windows, PowerShell does all three: `Invoke-WebRequest -Uri <url> -OutFile <file>`,
`Get-FileHash -Algorithm SHA256 <file>`, `Expand-Archive <file> <folder>`. On macOS and Linux:
`curl -fL -o <file> <url>`, `shasum -a 256 <file>`, `unzip <file> -d <folder>`. A `url` that
starts with `file://` is a file on this machine, in a build made to try the skill: copy it, and
check it the same way.

**Put it in place**, with the editor, the game and the dev server closed. Replace the package's
folder whole: remove the old folder, then copy in the new one. Never copy new files over the old
folder, which would leave behind files the new version dropped. Before you remove anything,
check that the path is exactly the package's folder inside this project, and that it holds the
file the guide names as Headshot's. Nothing else in the project is removed.

## 5. Wire it up

Fit each of these to how the game already does things. Look first, and never add a second copy
of something that is there. The guide says how each is done.

1. **The view, or the player.** If the head steers the player, do "When the head steers" below in
   place of this item, and skip item 7. Otherwise the head moves the view on top of what the
   game does with it. Where the guide puts a pivot under what the game turns, the camera then carries the head's moves too, so
   code that aims, shoots or picks along the camera's own transform is pointed at the pivot's
   parent instead, and the aim stays where the game put it. The guide names any other aim code
   the head would move. List each such change in step 3.
2. **The player turns it on.** A "Head tracking" on/off setting in the game's options menu,
   saved with its other settings and applied when the game starts. With no options menu, a key
   that turns it on and off, with the status shown on screen for a few seconds after each press.
3. **The camera.** Beside the setting, a "Camera" choice: "Automatic" first, then each camera
   the tracker lists, by name. Save the chosen camera's id with the game's settings. A choice
   takes effect the next time tracking is turned on, so turn it off and on again when the player
   changes it while tracking is on. With no options menu there is no choice: the camera stays
   Automatic.
4. **Recenter.** An action in the game's own input system, beside its other bindings, on a key
   and on a pad button if the game uses a pad. While an OpenTrack sender is followed a recenter
   does nothing and the tracker says so with a message (each guide names the signal or event):
   show it where the status is shown.
5. **Locking on.** The first time a camera is used, the player looks at the middle of the screen and
   keeps still for a second and a half, and the view stays put until then. The engine plugins and
   the web package have a screen that asks for it; with the C library you draw one. Use the one
   there is, and give it the recenter key as its hint. If the game has its own way of asking the player
   to look and hold still, keep that instead: it calls the tracker's recenter, which centres at
   once. If the player could lose something while it is up (an enemy, a moving car), pause the game for it the way the game already pauses.
6. **The status.** Beside the setting, show the tracker's message when it has one: it says what
   is wrong. Otherwise show the state in your own words: loading, off, starting, tracking, and
   "No face" while the camera is open and sees no head.
7. **The crosshair.** The head turns the view and not the aim, so a crosshair fixed to the
   middle of the screen marks where the head looks. Where the guide has a way to keep it on the
   aim, use it. Where it has none and the user agreed in step 3, draw it where the aim falls:
   the point the aim's ray hits, projected through the camera the player sees. Leave alone a marker
   drawn off centre on purpose (an over-the-shoulder camera's, say) and one the game already
   places itself.
8. **The settings** the user chose in step 3. Set only those they changed from the default, and
   add each player setting they asked for beside "Head tracking", saved with the game's other
   settings and applied when the game starts.
9. **The credit**, where the user agreed in step 3, in these words: "Head tracking by Headshot"
   and https://github.com/itsloopyo/headshot-runtime.
10. **The licences.** If the game has a third-party notices file, add the package's licences to
   it (the guide says where the package keeps them). If it has none, tell the user that the
   licence texts must ship with the game, and where they are. The models' `geocalib` folder, where
   the package has one, keeps its own licence file beside the net.

**When the head steers.** The pose is an input to the game's own controls, and the camera is not
touched: no pivot, and nothing from the head on the view.

- Read the pose where the game reads its other input. If it has an interface for that, or a
  stand-in source for development, add the tracker as one more source.
- Compare the signs of the guide's axes with the ones the game expects, axis by axis, and flip those
  that differ in one place. Add a test that turning, moving and tilting right each steer right. If
  the game also draws a head or a character that copies the player, check its signs too.
- Steer only once there is a centre. With no head, do what the game does when input is lost.
- The tracker takes its first centre by itself once a head keeps still, whichever way the head faces.
  A game that decides from the pose whether someone is facing the screen has to allow for that: from
  then on the pose says how far the head is from the centre, and not which way it faces the camera.
- Turning tracking off and on, or changing the camera, starts with no centre unless a kept one is
  given. If that can happen during play, hold the controls level until there is one.
- Keep the movements small and slow. Do not ask for fast or forceful moves of the head.

**OpenTrack.** In Godot, Unity, Unreal and the C library, while tracking is on, the tracker
listens on UDP port 4242, on every network interface unless the user chose otherwise in step 3,
for OpenTrack's packets. From the first
packet it follows them in place of the webcam, which it closes; a second after the last, it
opens the webcam again. The sender's poses are used as it sends them unless the game turns response curves on for them: the player recenters in the
sender, not in the game. This needs no code beyond showing the recenter message (step 4). If the game already listens on 4242, tell the user:
only one of the two can hold the port. Each guide names the setting that changes the port or
turns the listening off, and the one that listens on 127.0.0.1 alone, so that only a sender on the
player's own machine is heard.

## 6. Check your work

- Search the project once more for anything your changes broke: references to a camera you
  moved, a second tracker, a setting that is read but never saved.
- If the project has a check you can run from the command line without opening its editor (a
  type check, a compile, its tests), run it, and fix what you broke.
- With git, run `git status --ignored` on the package's folder. If the project ignores any of
  its files, a clone will not have them: name them in the report.
- Read your own diff against the list you gave in step 3. If you changed something the list did
  not have, say so in the report.

## 7. Report

End with:

- what you did: installed version Y, upgraded from X to Y, or checked version Y;
- each file you added or changed, and what for;
- where the credit is, word for word as you added it;
- what is left for the user to do by hand, each step in full (the guide says which);
- how to try it, as the guide says: run the game, turn head tracking on, look at the mark
  in the middle of the screen and hold still until it says "Tracking" (the view does not move
  before that). Then check three things, which show a wrong axis at once. Turn your head left: the view
  turns left. Lean right: the view moves right. Lean toward the screen: the view moves forward.
  Last, look at the screen and press recenter: the view comes back to straight ahead. Where the head
  steers the player, give the same checks for what it steers: turning or moving right goes right,
  looking up goes up, and the view itself stays put;
- that if it does not work, the status beside the setting says why, and if the wrong camera
  opens, the Camera choice picks another by name;
- in Godot, Unity, Unreal and with the C library, unless the user turned OpenTrack off, that it
  works with any OpenTrack compatible tracker: with head tracking on, send OpenTrack's UDP output
  to this machine's port (4242 unless the user chose another; 127.0.0.1 if they chose this
  computer only) and the view follows it in place of the webcam; a second after it stops, the
  webcam opens again;
- each setting the user changed from its default, and each one added to the options menu;
- what ships with the game: the package, the licences and the credit, and what the guide adds
  (export or packaging settings);
- how to upgrade later: get the newer skill as step 2 says, and ask it to upgrade head tracking.
