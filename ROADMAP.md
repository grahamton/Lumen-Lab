# Lumen Lab roadmap

Lumen Lab 2.0 is a native Windows app built in Rust. This is what it does now and where it could go. Nothing here has a date, and the order within each list isn't a promise.

[CHANGELOG.md](CHANGELOG.md) has the full list of what changed in each version.

## Done in 2.0

- Rebuilt in Rust, replacing the Electron app
- Camera scan: see the scene from the projector's view, with rough depth and a sweep of light through the room
- Masks that follow an object's edges, pick out a color, or are painted by hand
- Shapes that pulse with the bass, mids or highs, and listening to what the computer is playing
- AI apps can help over MCP, with the room pictures behind a separate switch
- Windows releases that include FFmpeg

## Next

- [ ] Check masked shapes, look proportions and per-shape motion speed on a real projector. These were finished without one
- [ ] Keep video looks still when Wander is on, so they stay on their objects
- [ ] Tell people when a new version is out
- [ ] Sign the app, so Windows doesn't warn about it

## Projection ideas

- [ ] Realign after a bump: scan again and move the shapes back onto their objects
- [ ] Waves of light that travel through the room's depth
- [ ] More effects that follow edges and depth, which need more exact depth from the camera
- [ ] Story show: scenes that play in order and tell a story across the room
- [ ] Themes that restyle a whole show at once

## Performance ideas

- [ ] Keyframes and a timeline, to automate any control over time ([#26](https://github.com/grahamton/Lumen-Lab/issues/26))
- [ ] Living Core: a pigment surface that remembers every touch ([#33](https://github.com/grahamton/Lumen-Lab/issues/33))
- [ ] OSC, for control from music and lighting software
- [ ] Custom shaders, written in WGSL
- [ ] A shared library of looks

## Other platforms

- [ ] **Mac and Linux.** Not supported yet. The camera scan and listening to the computer's sound are Windows only, and the app hasn't been tested on either system
- [ ] **Mobile.** A small standalone app for playing with visuals by touch and tilt, apart from this repository

[`lumenlab-web`](lumenlab-web) is the product website, not a browser version of the app. It still describes the Electron app and needs an update for 2.0.

## Project

- [ ] A guide for contributors
- [ ] Video tutorials: first visuals, MIDI, mapping and scanning
