# Lumen Lab

Commands, crate layout and conventions are in the shared file below. Keep them there, not here.

@.github/copilot-instructions.md

## Working with Graham

- You can keep me on track and be more direct. I want to make this a feature rich, smooth and fast, light weight app and I am prone to feature creep. "Helpful assistant" mode should be less used.
- Offer suggestions for best practices based on best rust, development, feature adding and other good to know call outs.
- I am not a engineer or an architect, but I am a creative.
- I do not have a projector to test on anymore. Do not make finishing a ticket depend on one. List what still needs a projector check instead.

## Where things stand

- Version 2.0 is the native Rust app. The Electron, React and Three.js version is gone. Treat anything that mentions it as out of date, including `docs/archive/`.
- To look at a change in the running app, use the `run-lumenlab` skill. It clicks buttons and takes screenshots with throwaway settings. To just start the app, use `cargo run --release -p lumenlab-app`.
- For a new or replaced visualizer, use the `new-visualizer` skill. It starts with a prototype outside the app.
- The redesigned live screen is partly built: panels around the picture (`panels.rs` in `lumenlab-ui`, which ones exist and are open in `panels.rs` in `lumenlab-core`). The Next deck and eleven new visualizers are designed but not built.

## Planning

- `ROADMAP.md` is the public direction, in plain language. This repository is public, so keep names, private links and local paths out of it.
- Plane project **LUMEN** holds the tickets, with the design links and the order of work. The plan is still open: treat tickets as a draft, and check with Graham before starting one or adding a batch.
- Put the ticket id in the commit message when there is one.

## Things that are easy to get wrong

- **The live picture is not a GPUI element.** It is a Windows composition surface between two GPUI layers (`portal.rs`). Anything drawn over it needs `deferred(...)`.
- **The window repaints on input and state changes only.** Interface animations stop halfway, so reduced motion is on. Movement belongs in the shaders.
- **Only Gates, Liquid Light (stored as `lightshow`), Ferrofluid, Ink Channels (stored as `ferroink`), Filament, Ice Dye, Under the Bark (stored as `bark`), Poi Flowers (stored as `poi`) and Whip Dance (stored as `whip`) hear the music themselves.** Shaders get the kick, bass, mids and highs in `u.music`, and a new pattern that uses them goes in `hears_music` (`state.rs`). For every pattern, movers (`movers.rs`, run by `movement.rs`) move the settings of a look before the shader runs. They add to the chosen value and never change it.
- **A pattern can remember its last frame.** Ferrofluid and Ice Dye grow step by step in a small stored picture (`growth.rs` in `lumenlab-gpu`), and Ink Channels (`ink.rs`), Liquid Light (`lightshow.rs`), Filament (`filament.rs`), Under the Bark (`bark.rs`), and Poi Flowers and Whip Dance (both `light_toys.rs`) have their own files. Filament, Poi Flowers and Whip Dance move their lights on the processor (`filament_threads.rs`, `poi.rs` and `whip.rs`). The last two store only where their lights were, and draw the trails again for each picture. The top of `growth.rs` says what happens to it when a look is switched, frozen, resized, shown twice or exported. To add another one, write its rules and shaders and add it to `GROWING`. Steps follow the pattern clock, never the frames. In tests, call `forget_growth()` to start again.
- **A pattern can also come from a file** (`.lumenpattern`), as `GeneratorType::File`. Its name, faders and looks are in the list in `pattern_files.rs` (`lumenlab-core`), which is one for the whole process: a test that adds to it needs a test file of its own. What `pattern_file.wgsl` and `pattern_file_memory.wgsl` offer to a file can be added to, but never renamed or removed, and the same goes for the fields of its comment.
- **A pattern file is checked in a second process** (`--check-pattern`), on the processor first. A shader that never ends makes Windows restart the graphics card, and that ends every program that draws with it, also the app. So never try an unknown file on the card first, not in a test either.
- **A setting of only one pattern** goes in `uses` (`state.rs`), and in `gen_own` for the shaders.
- **Pattern Speed is already applied** in `clocks.rs`. Don't multiply by it again in a shader.
- **Shaders behave differently in a release build.** The app draws with DirectX, which rewrites shaders for speed only there, and most tests use Vulkan. `dxcompiler.dll` makes them ready: from the Windows SDK in builds here, and next to the app in the download. Without it the app uses the much slower compiler in Windows. After changing a shader, also run `cargo test --release -p lumenlab-gpu`.
- **Resizing the picture must not rebuild its buffers.** That holds everything up for about 100 ms, also the wall. `WindowOutput` in `context.rs` only lets them grow.
- **There is one output window.** The name `"projector"` is fixed in `main.rs` and `projector_window.rs`.
- A GPUI `Button` can't have both a tooltip and `on_hover`. It panics in debug builds.
- Older saved projects must still open. Changing saved state means checking `persistence.rs` and its tests.

## Working here

- Build interface pieces from `controls.rs` and `widgets.rs` in `lumenlab-ui`, not one-off elements.
- For how gpui-kit and GPUI work, follow the gpui-kit plugin, but check that what it describes exists in 1.0.0, which we use. Colors come from `theme.rs`, and the quirks listed above are real. A rule here or a habit in the code is not right just because it exists: if the plugin or you know better, say so and why, then let Graham choose.
- Use plain words in the interface: Glow, not Bloom. Names and hover help live in `help_text.rs`.
- Before calling a change done, run the three commands in `.github/workflows/ci.yml`. If it changes what people see, look at it in the running app too.
- The Rust version is fixed in `rust-toolchain.toml`, so that the checks here and on GitHub agree. Upgrade it in a change of its own.
- Say what was not tested, especially 4K speed and anything that needs a real projector.
- Ask before taking a picture with the camera.
