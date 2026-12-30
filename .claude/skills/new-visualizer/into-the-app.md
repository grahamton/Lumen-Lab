# Every place a pattern has to be added

Read "Things that are easy to get wrong" in `CLAUDE.md` first. `git show eee11d7` added Ice Dye, a pattern with memory, and shows each of these. The compiler finds the places marked with *. It says nothing about the others.

**The shader** (`lumenlab-gpu`)
- `shaders/<name>.wgsl` for the look: `fn pattern` becomes `fn <name>(p)`. It is added to `VISUALIZER_WGSL` in `growth.rs`, and to `get_content` in `visualizer.wgsl`.
- With memory: `shaders/<name>_growth.wgsl`, and its `Rules` in `GROWING` (`growth.rs`). `seed` becomes `fs_seed`, `grow` becomes `fs_step`, and `fs_develop` makes the picture that the look reads. Growth reads its values from `g` instead of `u`, see `growth.wgsl`. `STEPS`, `SETTLE` and `CELLS` become `steps_per_sec`, `settle` and `size`.
- `GpuGeneratorType` in `types.rs`, with the next free number.

**The app** (`lumenlab-core`, `lumenlab-app`)
- `GeneratorType` in `state.rs`: the name it is saved under, its number*, its text id*, `hears_music`, and `uses` for faders that only some patterns have. The saved name can never change later.
- Its name in `looks.rs`*, and names and hover help in `help_text.rs`: the pattern, its Detail fader and its own faders.
- `map_generator_type`* and its own values (`gen_own`) in `bridge.rs`.
- `GENERATOR_CYCLE` in `runtime.rs`, `PATTERNS` in `speed.rs` and, with memory, the `matches!` below it.
- The list of patterns in `assistant.rs`, which AI apps read.

**The window** (`lumenlab-ui`)
- The button and its icon in the Source panel, in `panels.rs`.
- The patterns that hear the music, in `help_modal.rs`.

**One ready-made look** in `presets.rs`, with a name that fits the photos. Ask the user which settings.

**Tests.** Copy the ones for Ice Dye in `headless_gpu.rs` and change them: kept when frozen, the same at any frame rate, the same with DirectX, hears each band, does not flash to fast music, still good after 45 minutes. Add it to the lists in `render_all_generators_headless`, `core_suite.rs`, `clocks.rs`, `assistant.rs` and `ui_interactions.rs`.

**Words.** `CHANGELOG.md`, the pattern list in `README.md`, the pattern rules in `CLAUDE.md`, and `docs/lumen-75-ai-controls.md`.

To find what was missed, search for the last pattern that was added: `git grep -in "icedye\|ice dye"`.

**Replacing a pattern:** saved projects with the old name must still open. Saved looks that use it will look different, so ask first.
