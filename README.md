# Headshot

Webcam head tracking for your game or app. It runs inside the game, so players have nothing
else to install.

## Add it to your game

From your game's folder, start Claude Code with the Headshot plugin:

```sh
claude --plugin-url https://github.com/itsloopyo/headshot-runtime/releases/latest/download/claude_plugin.zip
```

Then say **add head tracking**.

It looks at your project, tells you every change it is about to make, and waits for your go-ahead.
Then it installs Headshot and wires it up: the view, a setting for the player, a camera choice,
recenter and the credit the models' licence asks for. It never commits or pushes.

It covers Godot, Unity and Unreal projects, web games, Electron apps, games on their own engine
(through a C library) and iPhone, iPad and Android apps. To move to a newer release later, run
the same command and say **upgrade head tracking**.

### With Codex or another coding agent

```sh
curl -LO https://github.com/itsloopyo/headshot-runtime/releases/latest/download/claude_plugin.zip
unzip claude_plugin.zip -d "$HOME/headshot-plugin"
codex "Add head tracking. Follow $HOME/headshot-plugin/skills/head-tracking/SKILL.md"
```

Any agent works the same way: point it at that `SKILL.md`. Everything the skill needs is in that
folder.

## Doing it by hand

| You are making | Read |
|---|---|
| A web page, browser game, Electron app or Capacitor iOS app | [The npm package](packages/headshot/README.md) |
| A Godot, Unity or Unreal game | [Game engines](docs/engines.md) |
| Anything that can call C (C, C++, C#, Python...) | [From C](docs/c.md) |
| A Rust program | [Rust](docs/rust.md) |
| An Android app | [Android](docs/android.md) |
| A native iPhone or iPad app | [On iPhone and iPad](docs/c.md#on-iphone-and-ipad) |

They all give the same pose: x, y and z in centimetres, yaw, pitch and roll in degrees, on
OpenTrack's axes.

Also: [how it works](docs/how-it-works.md), and
[building from source](docs/building.md).

## Licence

No part of Headshot may go in a clone, port or remake of someone else's game made without their
permission. Otherwise the code is free for anything, under the Headshot Runtime Licence (`LICENSE`).
The models have stricter terms, the Headshot Model Licence in `models/headshot/LICENSE`. In short,
they are completely free to use, with just a credit, in:

- games (free or commercial) that are not copycats of someone else's
- free mods
- tools for game developers
- non-commercial applications

Not allowed without written agreement:

- clones, ports and remakes of other people's games, made without their permission
- standalone head trackers
- training other tracking models
- business or government use outside games
- charging for the models or for a plugin or mod built on them

The credit is "Head tracking by Headshot" and this repository's address, in your credits, about
screen or notices, or in your documentation or download page if you have none of those. Ship the
models you use with their folder's `LICENSE`. The camera tilt net in `models/geocalib` is
GeoCalib's, under CC BY 4.0: ship its own `LICENSE` with it. Third-party code and data are listed
in `THIRD-PARTY-NOTICES.md`.

You can find me on [Discord](https://discord.gg/8H97rteh3b), or itsloopyo at outlook.com
