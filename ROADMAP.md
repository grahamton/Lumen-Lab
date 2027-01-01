# Lumen Lab roadmap

Lumen Lab is a native Windows app built in Rust. This is what it does now and where it could go. Nothing here has a date, and the order within each list isn't a promise.

[CHANGELOG.md](CHANGELOG.md) has the full list of what changed in each version.

## Done in 2.4

- Patterns from files: a new pattern is one file, with a shader written in WGSL, that you add to the app and can pass on
- Poi Flowers, a pattern of glowing balls swung in the dark, with trails that draw flowers
- Whip Dance, two whips of glowing strands inside a box that can move with the music
- Sliders for how hard the bass, mids and highs push
- A game controller that plays like one, with a hit, a zoom punch and undo

## Done in 2.1

- Panels around the picture that you can close, bring back and switch between layouts
- Handles on the picture itself for zoom, turn, position and mirror slices
- Saved looks with pictures and names, and gliding from one look to the next over a few beats
- Tap tempo
- Patterns that hear the bass, mids and highs directly: Gates, Liquid Light, Ferrofluid, Ink Channels and Filament. All but Gates also remember their last frame, so they grow and flow
- AI apps can design looks over MCP

## Done in 2.3

- Under the Bark, a pattern of mushroom threads and banded fans that take over dead wood

## Done in 2.2

- Ice Dye, a pattern of dye powder melting on ice
- AI apps can read every fader of a look, and undo takes back a whole change at once

## Done in 2.0

- Rebuilt in Rust, replacing the Electron app
- Camera scan: see the scene from the projector's view, with rough depth and a sweep of light through the room
- Masks that follow an object's edges, pick out a color, or are painted by hand
- Shapes that pulse with the bass, mids or highs, and listening to what the computer is playing
- AI apps can help over MCP, with the room pictures behind a separate switch
- Windows releases that include FFmpeg

## Live screen

Designed and not built yet.

- [ ] A Next deck: set up the next look in private, then fade it in over a few beats
- [ ] A new design for Output, which today keeps its old one

## New visualizers

Seven more are designed and not built yet.

- [ ] 3D: Blocks, Ridges, Spikes and Knot
- [ ] Flat: Weave and Ripples
- [ ] Growing: Living Core, a pigment surface that remembers every touch ([#33](https://github.com/grahamton/Lumen-Lab/issues/33))

## Ready for a show

What it would take to run Lumen Lab on one or two screens in front of an audience.

- [ ] Check masked shapes, look proportions and per-shape motion speed on a real projector. These were finished without one
- [ ] Run a full set's length on a projector, with music, and fix whatever stops, slows down or drifts
- [ ] Measure speed at 4K
- [ ] Keep the computer and its screens awake while the output window is open
- [ ] Recover when a projector is unplugged, or loses its signal, and comes back
- [ ] Get back to the show quickly if the app has to be restarted, including the output window
- [ ] Two screens with their own pictures. There is one output window today, so a second screen can only repeat the first
- [ ] A one-page guide to setting up for a show

## Projection ideas

- [ ] Realign after a bump: scan again and move the shapes back onto their objects
- [ ] Waves of light that travel through the room's depth
- [ ] More effects that follow edges and depth, which need more exact depth from the camera
- [ ] Story show: scenes that play in order and tell a story across the room
- [ ] Themes that restyle a whole show at once

## Performance ideas

- [ ] Keyframes and a timeline, to automate any control over time ([#26](https://github.com/grahamton/Lumen-Lab/issues/26))
- [ ] OSC, for control from music and lighting software
- [ ] A shared library of looks

## Releases

- [ ] Tell people when a new version is out
- [ ] Sign the app, so Windows doesn't warn about it

## Other platforms

- [ ] **Mac and Linux.** Not supported yet. The camera scan and listening to the computer's sound are Windows only, and the app hasn't been tested on either system
- [ ] **Mobile.** A small standalone app for playing with visuals by touch and tilt, apart from this repository

## Project

- [ ] A guide for contributors
- [ ] Video tutorials: first visuals, MIDI, mapping and scanning
