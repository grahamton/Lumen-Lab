# Four-beat look recall

The [probes](../crates/lumenlab-app/src/assistant/transition_probes.rs) use a simulated 60 BPM clock, saved looks differing in hue and the scene edit API for a performer’s fader move. Selection at 3.5 seconds queues the glide for second 4.

Before the fix, `get_show` marked the source look, then neither, while the pad already showed the destination. An AI app could save the half-blended picture, and any change it made ended the blend.

## Decision

While a blend waits or runs, changes that would end it are refused, and so is saving a look. The AI app is told to try again when `changing_look_beats_left` in `get_show` is null. `get_show` marks the same look as the pad. Blackout, music, masks and adding media still work. A performer's own edit still ends the blend and stays.

Refusing was chosen over asking for confirmation, because it is simpler and a blend is over in seconds.
