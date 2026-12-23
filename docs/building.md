# Building

Everything builds in Docker containers through pixi, except what has to build on the machine
it is for: the tasks of the `native` environment (`pixi run -e native ...`), such as `native`,
`native-test`, `vision`, `ios-xcframework` and the engine packages and their tests.

| Task | What it does |
|------|--------------|
| `pixi run test` | The Rust tests, then builds the package and tests its native host side, and clippy, which fails on any warning. |
| `pixi run package` | Same as `test`; the package is the `dist` it leaves. |
| `pixi run lint` | Clippy. |
| `pixi run native` | The native tracker for this machine. |
| `pixi run native-test` | Its tests. |
| `pixi run host-test` | The tests of a session on frames pushed in, which need ONNX Runtime and `HEADSHOT_REPLAY_HCR`. |
| `pixi run demo` | Builds the package and serves the demo. |
| `pixi run android-lib` | The Android library. |
| `pixi run ios-lib` | The iOS static libraries. |
| `pixi run -e native ios-xcframework` | On a Mac: the xcframework the plugin links. |
| `pixi run -e native ios-engine-lib` | On an Apple silicon Mac with Xcode: the engine library for an iPhone or iPad app, in `target/ios-engine/headshot` ([docs/c.md](c.md#on-iphone-and-ipad)). |
| `pixi run -e native godot-addon` | The Godot addon for this machine. |
| `pixi run -e native godot-test` | Its tests in Godot (needs `godot` on the PATH and `HEADSHOT_REPLAY_HCR`). |
| `pixi run -e native unity-package` | The Unity package's libraries and models for this machine. |
| `pixi run -e native unreal-plugin` | The Unreal plugin for this machine (needs Unreal Engine 5.8). |
| `pixi run -e native unreal-test` | Its tests in the Unreal editor (needs `HEADSHOT_REPLAY_HCR`). |
| `pixi run -e native c-library` | The C library package for this machine (Windows x64, Linux x64 or macOS arm64), in `target/c-library/headshot`. |
| `pixi run release patch\|minor\|major` | Cuts a release and publishes it (`tools/release.py`). |
| `pixi run -e native publish-engines vX.Y.Z` | The end of a release, which `pixi run release` runs: the engine packages and the Claude Code plugin, added to the release's draft, which it then publishes. |
| `pixi run -e native publish-engines-local` | The same, tested and built into `release/engines` only, to try the skill. Publishes nothing. |
| `pixi run -e native try-skill <package> <project>` | The skill tried on a project of yours, with that package alone (`tools/try_skill.py`). Publishes nothing. |

A release is one command, `pixi run release patch|minor|major`, on a Windows machine with Godot, Unreal
Engine 5.8 and an editor of each Unity LTS line
(`engines/unity/README.md`). It runs the suite and the engine tests, bumps the version,
tags it and pushes. The tag's workflow builds the npm package, the Android library and the iOS engine
library, and the macOS and Linux libraries of the Godot, Unity and C library packages (kept 30 days as
artifacts), and makes the GitHub Release as a draft, which consumers' bumps and the README's plugin address
do not see. The command waits for that, then runs `publish-engines`, which tests and builds the Godot, Unity and Unreal packages and the C
library package, puts the workflow's macOS and Linux libraries in, and makes `claude_plugin.zip`. It adds them to the draft, checks that each file
GitHub serves is the one it has, publishes the release as the latest and checks that the
README's plugin address serves its plugin. The plugin carries the address and SHA-256 of each package, so it only
ever installs that release's files. If it stops after the tag is pushed, fix the cause and run
`pixi run -e native publish-engines vX.Y.Z` with the tag checked out.

The engine tests need the golden's clip and the Unity editors: `git config headshot.replayHcr <clip>` and
`git config headshot.unityEditors <folder>`, once in a clone, or `HEADSHOT_REPLAY_HCR` and `UNITY_EDITORS`.

`pixi run -e native publish-engines-local` tests and builds
it all into `release/engines` at `Cargo.toml`'s version without publishing, to try the skill with
`claude --plugin-dir release/engines/claude-plugin`. The Unreal package
in a release has Windows x64 libraries only for now.

## Try the plugin skill from a checkout


```sh
pixi run -e native try-skill godot C:/games/my-godot-game
pixi run -e native try-skill unity C:/games/my-unity-game --agent "claude --model sonnet"
pixi run -e native try-skill web C:/games/my-three-game --agent codex
pixi run -e native try-skill c C:/games/my-engine --agent "opencode --prompt" --prompt "Check the head tracking."
```

It builds the package named (`godot`, `unity`, `unreal`, `c`, `web`, `android` or `ios`, as
`release.json` names them), makes the plugin with only that package in
`release/engines/try-<package>`, and starts the agent in the project without pixi's environment,
asking it to add head tracking unless `--prompt` says otherwise. Claude Code, with or without
`--agent`, starts with the plugin loaded and `release/engines` added with `--add-dir`. Any other
agent gets the prompt as its last argument, with the path of the skill's `SKILL.md` added.
Claude Code has to be installed either way: making the plugin runs `claude plugin validate`.

The skill then works as it would from a release, except:

- The package is this checkout's code under `Cargo.toml`'s version, which is the last release's
  until the next one is cut. To try an upgrade, use a project with an older release. A project
  the trial installs into holds a build no release has: use a copy, not a game you ship from.
- The package has libraries for this machine only, so the skill says other systems get no
  tracking where a release would cover them.
- It looks for no newer release.
- Claude Code reads the skill's own files without asking. They are outside the project, so
  without `--add-dir` each read needs approval: a headless `claude -p` run was refused them.

The packages build with the pixi tasks `tools/try_skill.py` names, and need what those need:
Unreal Engine 5.8 for `unreal`, Windows x64, Linux x64 or macOS arm64 for `c`, Windows or
macOS and Docker for `web`, Docker for `android`, and an Apple silicon Mac with Xcode for `ios`. On Windows the first build of any of them but `android` also builds ONNX
Runtime from source (`tools/build_onnxruntime.py`), which takes an hour or more, once per user.

