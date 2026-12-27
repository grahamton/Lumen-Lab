# LUMEN-84 · Seeing motion over time

The first frame looks almost identical across all three rows. By the last frame the lower two rows show a second blue outline near the bottom. A single still misses that change. Even the sequence makes it hard to judge a slow spin over less than a second.

![Mirrored Filament, four samples for each of three motion settings](images/lumen-84-contact.png)

| Column | Seconds | Bass | Highs |
|---|---:|---:|---:|
| 1 | 0.00 | 1 | 1 |
| 2 | 0.20 | 1 | 0 |
| 3 | 0.50 | 0 | 1 |
| 4 | 0.83 | 0 | 0 |

The [experiment](../crates/lumenlab-app/src/assistant/motion_probe.rs) resets growth and clears other movers before each row. It renders every step at a simulated 60 Hz with the same synthetic band levels. Kick and mids stay at zero. The two Hits use amount 25. The Angle spin runs at 5 degrees per second.

| Row | Motion | First render and readback | Later sampled renders | Mean absolute RGBA change between columns, 0–255 |
|---|---|---:|---:|---|
| Top | Native Filament | 931 ms | 3.99–4.06 ms | 7.53, 8.17, 6.37 |
| Middle | Add bass on Complexity and highs on Silk | 948 ms | 4.15–4.38 ms | 7.47, 8.94, 8.19 |
| Bottom | Add Angle spin as well | 922 ms | 4.26–4.49 ms | 9.09, 10.99, 10.50 |

These are debug measurements on one graphics card at 160 × 160, including synchronous readback. Initial setup dominates the first sample. The intervals differ in length. Pixel changes combine native motion, band response and spin. They cannot tell us whether the result fits a song. There was no live audio, room capture or performer assessment.

## Recommendation

Try a short sequence with timestamps and aligned band levels before considering video or audio capture. Compare longer samples for slow changes. Ask the performer which reactions they can identify and whether the movement fits the passage.

For any future live review, check sharing permission at capture and delivery. Stop and discard pending frames on revocation. Keep room and AI-added media restrictions intact. Skip capture during a shape draft. Avoid restarting the simulation for every frame.

To repeat the experiment, run `cargo test -p lumenlab-app synthetic_filament_motion -- --ignored --nocapture`. The new sheet goes to `target/lumen-84-contact.png`.
