# Debugging

How to inspect Lilo and find out what it does. Commands run from the repository root; `make run` starts Lilo from the sources.

## 1. Data folders

| Lilo | Data |
|------|------|
| Installed (`make install`, the DMG) | `~/Library/Application Support/Lilo` |
| Nightly (`make nightly`) | `~/Library/Application Support/Lilo-Rust-Nightly` |
| From the sources (`make run`) | `~/.lilo` |

`LILO_PROFILE=<path>` opens another folder, whatever the build: use it for a throwaway profile (`LILO_PROFILE=$(mktemp -d) make run`), or a copy of a folder that shows a bug. Never point two builds at the folder you browse with: a newer engine converts its site storage for good. Keep the path short, since the agents' socket lives there and must fit in 104 bytes. `lilo-mcp` with the same variable reaches that Lilo and never starts one.

A folder has one writer: a second Lilo on it refuses to start.

## 2. The interface

The sidebar, command bar and panels are a Svelte app. To inspect or step through them, run them in a browser, with its developer tools and hot reload:

```bash
make ui-preview    # the interface against the e2e fake host
```

Lilo reads its own copy from `build/chrome-ui`: `make run` builds it again when a file of `lilo-ui/` changed. Script errors of the interface show in the Diagnostics panel.

**Develop > Design System** shows the tokens and components. It is there once the developer tools are unlocked: click the version row (**Lilo x.y.z**) in **Settings > General** seven times.

## 3. Pages and extensions

**Develop > Show Web Inspector** (`Cmd+Opt+I`) opens Chromium's developer tools on the page, in a window of its own. **Inspect Element** and **Show Console** open them at the right place. From the sources they need `make devtools-frontend` once.

Load an extension you work on with **Develop > Load Unpacked Extension…**. After editing its files, its **Reload** button in **Settings > Extensions** or `chrome.runtime.reload()` picks up the changes. The extension's details there list what its load and its scripts reported.

## 4. Diagnostics panel

**Help > Diagnostics** shows when each part of the launch was ready and the interface's errors. **Copy Report** copies them, ready to paste into a bug report.

**Develop > Process Manager** lists Lilo's processes with their memory, their share of a core and the tabs they serve (developer tools unlocked, as above).

## 5. Recording a performance session

**Help > Record Performance Session** records until it is chosen again, 10 minutes at most, then writes `Lilo-perf-<date>.json` to Downloads and shows it in the Finder. It works in every build.

The file is a Chrome Trace Event trace: open it in [ui.perfetto.dev](https://ui.perfetto.dev). Twice a second it holds the CPU and memory of Lilo and each process of its pages, named by what they run. URLs and titles never appear in it.

```bash
make perf-summary FILE=~/Downloads/Lilo-perf-2026-10-27-142233.json
make perf-compare BEFORE=before.json AFTER=after.json
```

## 6. Clicks and focus

The engine sends each event to what is painted under the pointer. A click that lands on the wrong layer is a question of the interface's layout: reproduce it in `lilo-ui/e2e/` if the fake host shows it, else in the journey of `crates/lilo-app/tests/`, which sends real events to a window out of sight.

## 7. Measuring energy

`make energy-sample` samples the running Lilo once a second for `DURATION` seconds (default 120) and writes `OUT/LABEL.summary.tsv` (default `~/lilo-energy/run.summary.tsv`): average and peak CPU, idle wakeups and energy impact per process role (app, web, media, GPU, calls, terminal shells, git, other children). By default it runs `powermetrics` under `sudo`, grouped by the `fr.arouillard.lilo` coalition; `SUDO=0` falls back to `top` over the processes alive at start, which misses short-lived ones such as git. `GIT=1` also counts the git processes Lilo spawns, through `eslogger`: it needs `sudo` and Full Disk Access for the terminal.

Run the same workload under two builds with two labels, then `make energy-compare BEFORE=before AFTER=after`.

`make run LILO_MEASURE=switch` (or `present`, `selection`, `anim`, `1`, `20`) times tab switches and hosted views instead: [NOTES.md](../NOTES.md) says what each one reads.

## 8. Common failure modes

| Symptom | Fix |
|---------|-----|
| The interface shows old changes in a packaged app | The package holds the bundle of its build: run `make app` again, or `make run` |
| DevTools do not open from the sources | `make devtools-frontend` |
| Build stops with `Building libghostty-vt from source requires Zig 0.16.x` | The prebuilt libghostty-vt could not be used (offline, or not yet published for a new pin; the line above says which): retry online, or install Zig 0.16 (`brew install zig`) to compile it |
| `cargo` cannot fetch Stitch | Its repository is private: git must be able to read `github.com/Alexays/Stitch` with your account |
| Keychain, camera or microphone prompt after every rebuild | Builds are ad-hoc signed by default; set `LILO_SIGN_IDENTITY` in a git-ignored `Makefile.local` (see `Makefile.local.example`) |
