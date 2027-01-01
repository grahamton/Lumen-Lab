---
name: run-lumenlab
description: Build, run, and drive the Lumen Lab desktop app on Windows. Use when asked to start the app, take a screenshot of it, click its controls, or check a visual change in the running app.
---

`drive.ps1` starts the native Rust app with throwaway settings, runs a list of steps, saves screenshots and closes the app. It never touches the user's own looks and projects. Run it from the project root in PowerShell 7:

```powershell
pwsh -NoProfile -File .claude/skills/run-lumenlab/drive.ps1 -Build -Steps 'shot start; panel Output; shot output'
```

Then look at the screenshots in `target/run-lumenlab/shots/`. Look at them every time: a step that ran is not proof that the picture is right.

| Option | What it does |
|---|---|
| `-Steps` | Steps, separated by `;` |
| `-Build` | Builds the release version first. Leave it out if the code has not changed |
| `-Size` | Window size such as `1600x1000`. The app's own size if left out |
| `-Exe` | Runs another copy of the app, such as `lumenlab.exe` from a release zip. It uses the FFmpeg next to it |
| `-State` | Starts from this saved state instead of a first launch |
| `-KeepOpen` | Leaves the app open after the steps, so that the user can play with it. Its settings and saved looks go to a folder of their own, which the script prints and no later run erases. The user closes the app. Until then no other copy can run |
| `-Patterns` | Pattern files, copied into the throwaway `patterns` folder before the start. Checking takes about 12 seconds for each, so `wait` first |

## Steps

| Step | What it does |
|---|---|
| `list` | Prints every button with its name and place |
| `click Lava` | Clicks a button by its exact name. `click Off #2` takes the second one with that name, in the order of `list` |
| `panel Music` | Opens or closes a panel, through the Panels menu |
| `click 500,300` | Clicks a place, in pixels of the screenshot |
| `hover 500,300` | Points at a place, for the help line at the bottom |
| `drag 500,300 400,200` | Drags, for faders and handles on the picture |
| `key h` | Presses a letter, a digit, `tab`, `enter`, `escape`, `space`, `left`, `right`, `up` or `down`. `key right 20` presses it 20 times |
| `size 1200x800` | Changes the window size |
| `wait 2` | Waits 2 seconds |
| `shot name` | Saves `shots/name.png` |

## Panels

Source, Music, Looks and the row below the picture are open on a first launch, Output is closed. `panel Output` opens it, and the same step again closes it. `key h` hides them all.

## Good to know

- **In a small window, `list` also has buttons that are scrolled out of view.** A click on one lands on whatever is there instead. Leave `-Size` out unless the size matters. To see all ready-made looks at once, use `-Size 1440x1420` and close the row below the picture first (`panel Pattern; panel Mirror; ...`).
- **Only one copy of the app can run.** If the script says it is open already, ask the user to close it. Never stop it yourself.
- **Don't click Scan scene with camera, Mic or Computer** without asking the user. They use the real camera and sound.
- **Open output window opens a real window over the user's screen.** The screenshots only show the main window.
- **Ctrl and Shift do not work with `key`.** Use the buttons, such as `click Undo (Ctrl+Z)`.
- **Some buttons change their name when pressed**, such as Hide handles on the picture. If one is not found, run `list` or click its place.
- **A recording made with `key r`** ends up in `target/run-lumenlab/data/home/Videos`.
- **Faders are not in `list`.** Take a screenshot and use its pixels.
- **To start from a certain state**, set it up with steps and end with `wait 2`, so that it is saved. Copy `target/run-lumenlab/data/LumenLab/lumen-storage.json` before the next run, which clears it, and pass the copy as `-State`.
- **The log** is `target/run-lumenlab/app.log`. Errors from it are printed at the end.
