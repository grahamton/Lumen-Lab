# LUMEN-83 · What happens to music reactions when switching looks?

The [in-memory comparison](../crates/lumenlab-app/src/assistant/look_probes.rs) starts with mirrored Filament, a Zoom spin and a Silk spin. Applying a destination to a copy with `put_on` shows what will change before touching the live picture.

| Destination | Geometry lock | Zoom | Silk spin |
|---|---|---|---|
| Oil Lamp | Off | Removed | Removed |
| Oil Lamp | On | Original spin | Removed |
| Black Crown | Off | Destination bass Hit, amount 8 | Removed |
| Black Crown | On | Original spin | Removed |

Geometry lock keeps transforms, symmetry, warp and tiling along with their movers. The pattern can still respond to music without a mover. An explicit spin on `generator.param2` in the same call as loading Oil Lamp moves **Bubbles**. In Filament that path controls **Silk**. One main undo restored the starting settings and movers.

## Decision

The new look's own reactions are the default. `set_main_visual` returns `dropped_movers`, so the AI app can say what was lost and offer to bring it back.

## Recommendation at the time

Keep destination reactions as the default. Before applying a look, show what stays, what disappears and which controls change meaning. Offer to carry a mover over only when the destination supports it and its meaning is unchanged. For Silk → Bubbles, ask which effect the performer wants. Respect geometry lock throughout.

One call already covers a planned load and adjustments. Several experimental edits still take several undos. Try the preview in a creative session before adding grouped undo across calls.
