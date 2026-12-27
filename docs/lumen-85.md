# Four-beat look recall

The [probes](../crates/lumenlab-app/src/assistant/transition_probes.rs) use a simulated 60 BPM clock, saved looks differing in hue and the scene edit API for a performer’s fader move. Selection at 3.5 seconds queues the glide for second 4.

| Time | Active pad | MCP get_show saved looks marked showing |
| --- | --- | --- |
| 3.99 s | Destination | Source |
| 6 s | Destination | Neither endpoint |
| 8 s | Destination | Destination |

The [pad](../crates/lumenlab-ui/src/commands.rs) compares against the effective destination. [MCP](../crates/lumenlab-app/src/assistant.rs) matches the current authored look. In a separate run, save_look at second 6 captures hue 0.5 between 0.25 and 0.75. The glide continues. A performer edit to 0.1 then cancels the glide on the next tick and keeps the edit.

## Proposed behavior

Expose idle, waiting or blending in get_show alongside current settings. Include destination name and ID when available, effective target settings, total beats, beats until start and elapsed beats clamped to the duration. Report elapsed fraction before easing. Check the same scene and undo guards as the tick so a pending cancellation cannot advertise a stale target.

At execution time, warn and require explicit confirmation before replacing a pending recall, changing the main look or saving the current frame. Identify the destination and explain what would be captured. Recheck the transition and performer edits before applying any confirmed action. If either changed, return fresh status and leave the performer’s work intact. Never finish the glide automatically to satisfy a save.
