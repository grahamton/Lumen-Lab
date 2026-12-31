# Every place a pattern has to be added

Only for a pattern that is built into the app. A pattern file needs none of this, see step 6 in `SKILL.md`. In the app, a shader reads `u` as `visualizer.wgsl` has it, not `kick()` or `fader(1)`.

Read "Things that are easy to get wrong" in `CLAUDE.md` first. `git show eee11d7` added Ice Dye, a pattern with memory made of one shader, and `git show d2e3972` added Under the Bark, which has its own drawing steps. `git show 16afe7f` added Poi Flowers and Whip Dance, whose lights move on the processor. They show each of these. The compiler finds the places marked with *. It says nothing about the others.

**The shader** (`lumenlab-gpu`)
- `shaders/<name>.wgsl` for the look: `fn pattern` becomes `fn <name>(p)`. It is added to `VISUALIZER_WGSL` in `growth.rs`, and to `get_content` in `visualizer.wgsl`.
- With memory: `shaders/<name>_growth.wgsl`, and its `Rules` in `GROWING` (`growth.rs`). `seed` becomes `fs_seed`, `grow` becomes `fs_step`, and `fs_develop` makes the picture that the look reads. Growth reads its values from `g` instead of `u`, see `growth.wgsl`. `STEPS`, `SETTLE` and `CELLS` become `steps_per_sec`, `settle` and `size`.
- With lights that move on the processor and leave trails: the movement in its own `<name>.rs`, as `poi.rs` or `whip.rs`, drawn by `light_toys.rs`.
- With its own drawing steps, such as threads and fans drawn as pieces: its own `<name>.rs` and `<name>.wgsl`, as `bark.rs`, added in `lib.rs` and next to `Bark` everywhere in `growth.rs`. `get_content` needs nothing then. Keep a list of the last seconds of music there if a hit has to travel, and grow the first picture with silent music.
- `GpuGeneratorType` in `types.rs`, with the next free number.

**The app** (`lumenlab-core`, `lumenlab-app`)
- `GeneratorType` in `state.rs`: the name it is saved under, its number*, its text id*, `hears_music`, and `uses` for faders that only some patterns have. The saved name can never change later.
- Its name in `looks.rs`*, and names and hover help in `help_text.rs`: the pattern, its Detail fader and its own faders.
- `map_generator_type`* and its own values (`gen_own`) in `bridge.rs`.
- `GENERATOR_CYCLE` in `runtime.rs`, `PATTERNS` in `speed.rs` and, with memory, the `matches!` below it.
- The list of patterns in `assistant.rs`, which AI apps read.

**The window** (`lumenlab-ui`)
- The button and its icon in the Source panel, in `panels.rs`. Look at it both chosen and not chosen: 14 letters just fit.
- The patterns that hear the music, in `help_modal.rs`.

**One or two ready-made looks** in `presets.rs`, with names that fit the photos, and `BUILTIN_PRESET_COUNT`. The number is also in `core_suite.rs` and `.github/copilot-instructions.md`. Best made from the settings the user liked while trying it.

**Tests.** Copy the ones for Ice Dye in `headless_gpu.rs` and change them: kept when frozen, the same at any frame rate, the same with DirectX, hears each band, does not flash to fast music, still good after 45 minutes. Copy `bark_pictures` too: it saves a picture at each end of the faders. Add it to the lists in `render_all_generators_headless`, `core_suite.rs`, `clocks.rs`, `assistant.rs` and `ui_interactions.rs`.

**The test in `clocks.rs` wants every fader to matter.** Complexity at 5 and at 95 both have to change the picture by more than 3, and so do time and Color shift. A fader that only does something subtle fails there, so plan strong ends.

**Words.** `CHANGELOG.md`, `ROADMAP.md`, the pattern rules in `CLAUDE.md`, and `docs/lumen-75-ai-controls.md` and `docs/dictionary.md`. In `README.md`, the pattern list and every place that says how many patterns hear the music, also in the heading and the link to it. A section in `site/public/index.html`.

**Speed.** `$env:ONLY = "Bark"; cargo test --release -p lumenlab-app time_at_4k -- --ignored --nocapture; $env:ONLY = $null` (PowerShell) times one pattern and its looks in 15 seconds, with the app closed. Do this as soon as it draws, before the tests and words. The names are those in `GeneratorType`. `recipes.md` says what made patterns faster.

**Run the graphics test suites one after the other.** Two at once can use up the memory, and then DirectX fails in a pattern that has nothing to do with yours. The others can run beside them. A second worktree must not share the `target` folder, or cargo mixes up the builds.

To find what was missed, search for the last pattern that was added: `git grep -in "\bbark\b"`.

**Replacing a pattern:** saved projects with the old name must still open. Saved looks that use it will look different, so ask first.
