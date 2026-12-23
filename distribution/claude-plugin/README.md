# Headshot plugin

One skill, `head-tracking`, that adds Headshot webcam head tracking to a game, upgrades the
Headshot a game already has, or checks that it is set up right. It covers Godot, Unity and
Unreal projects, web games, Electron apps, games on their own engine (through a C library), and
iPhone, iPad and Android apps, Capacitor or native.

## Use it

With Claude Code, from the game's folder: `claude --plugin-dir <this folder>`, then ask it to
add, upgrade or check head tracking, or type `/headshot:head-tracking`.

With another coding agent: tell it to follow `skills/head-tracking/SKILL.md`. Everything the
skill reads is in that folder.

## What it does

It looks at the project first and changes nothing. Then it tells you what it found and every
change it is about to make, and waits for your go-ahead. That includes the credit the models'
licence requires: the words "Head tracking by Headshot" and the address
https://github.com/itsloopyo/headshot-runtime, in the game's credits, about screen or notices.

It installs one release of Headshot, the one named in `skills/head-tracking/release.json`, and
checks each download against the checksum written there. To move a game to a newer release, get
that release's plugin and ask it to upgrade.

It never commits or pushes, and changes no file outside the project.

## Licence

The plugin and the code it installs are under the Headshot Runtime Licence (`LICENSE`). The
Headshot models it installs are under the Headshot Model Licence
(`skills/head-tracking/MODELS-LICENSE.txt`), and GeoCalib's camera tilt net, which comes with
them, under CC BY 4.0.
