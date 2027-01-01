//! Reads a game controller with `gilrs`. The sticks move at the same pace at any frame rate.

use gilrs::{Axis, Button, EventType, GamepadId, Gilrs};

/// A stick at rest is never exactly in the middle.
pub const GAMEPAD_DEADZONE: f32 = 0.1;
/// A trigger that is let go may still report a little.
pub const TRIGGER_THRESHOLD: f32 = 0.05;

/// What a press of a button does. The jobs follow what the same button does in most games.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GamepadAction {
    /// A / Cross: a hit, like a kick drum for the picture.
    Hit,
    /// B / Circle: undo.
    Undo,
    /// X / Square (button 2) — toggle color invert (`0` <-> `100`).
    ToggleInvert,
    /// Y / Triangle (button 3) — randomize parameters.
    Randomize,
    /// LB / L1 (button 4) — cycle to previous generator.
    PrevGenerator,
    /// RB / R1 (button 5) — cycle to next generator.
    NextGenerator,
    /// View / Share: save the look of now.
    SaveLook,
    /// Menu / Options: freeze the picture, or let it go on.
    ToggleFreeze,
    /// A click of the right stick: toggle symmetry enabled.
    ToggleSymmetry,
    /// D-Pad Up or Left (buttons 12, 14) — cycle to previous symmetry type.
    PrevSymmetry,
    /// D-Pad Down or Right (buttons 13, 15) — cycle to next symmetry type.
    NextSymmetry,
}

/// Per-frame gamepad state delta returned by [`GamepadEngine::poll`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GamepadFrameDelta {
    /// True while a Player 1 gamepad is connected.
    pub connected: bool,
    /// Delta to add to `transforms.x` (`lx * 2.0 * dt * 60.0`).
    pub pan_x_delta: f32,
    /// Delta to add to `transforms.y` (pushing stick up yields positive delta, matching `useGamepad.js`).
    pub pan_y_delta: f32,
    /// Delta to add to `transforms.rotation` in radians (`rx * 0.05 * dt * 60.0`).
    pub rotation_delta: f32,
    /// Delta to add to `transforms.scale` (pushing right stick up zooms in; caller clamps `>= 0.1`).
    pub scale_delta: f32,
    /// How far LT / L2 is squeezed, 0 to 1.
    pub left_squeeze: f32,
    /// How far RT / R2 is squeezed, 0 to 1.
    pub right_squeeze: f32,
    /// Rising-edge button actions triggered during this poll frame.
    pub actions: Vec<GamepadAction>,
}

/// Polls the first connected gamepad (Player 1) using `gilrs`.
pub struct GamepadEngine {
    gilrs: Option<Gilrs>,
    active_id: Option<GamepadId>,
}

impl Default for GamepadEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl GamepadEngine {
    pub fn new() -> Self {
        let gilrs = match Gilrs::new() {
            Ok(g) => Some(g),
            Err(err) => {
                log::warn!("Gamepad subsystem unavailable: {err}");
                None
            }
        };

        let active_id = gilrs.as_ref().and_then(|g| {
            g.gamepads()
                .find(|(_, gp)| gp.is_connected())
                .map(|(id, _)| id)
        });

        Self { gilrs, active_id }
    }

    /// Polls gamepad events and analog axes for the current frame (`dt_secs` in seconds).
    pub fn poll(&mut self, dt_secs: f32) -> GamepadFrameDelta {
        let Some(gilrs) = self.gilrs.as_mut() else {
            return GamepadFrameDelta::default();
        };

        let mut actions = Vec::new();

        while let Some(event) = gilrs.next_event() {
            match event.event {
                EventType::Connected => {
                    if self.active_id.is_none() {
                        self.active_id = Some(event.id);
                    }
                }
                EventType::Disconnected => {
                    if self.active_id == Some(event.id) {
                        self.active_id = gilrs
                            .gamepads()
                            .find(|(id, gp)| *id != event.id && gp.is_connected())
                            .map(|(id, _)| id);
                    }
                }
                EventType::ButtonPressed(button, _) => {
                    if self.active_id.is_none() {
                        self.active_id = Some(event.id);
                    }
                    if self.active_id == Some(event.id)
                        && let Some(action) = map_button_to_action(button)
                    {
                        actions.push(action);
                    }
                }
                _ => {}
            }
        }

        // Re-verify active gamepad is still connected; otherwise pick first connected one.
        if let Some(id) = self.active_id {
            if !gilrs.gamepad(id).is_connected() {
                self.active_id = gilrs
                    .gamepads()
                    .find(|(_, gp)| gp.is_connected())
                    .map(|(id, _)| id);
            }
        } else {
            self.active_id = gilrs
                .gamepads()
                .find(|(_, gp)| gp.is_connected())
                .map(|(id, _)| id);
        }

        let Some(id) = self.active_id else {
            return GamepadFrameDelta::default();
        };

        let gp = gilrs.gamepad(id);
        let lx = gp.value(Axis::LeftStickX);
        // gilrs maps stick Y as +1.0 = up, -1.0 = down (opposite of W3C Gamepad API),
        // so positive Y already corresponds to pan-up / zoom-in.
        let ly = gp.value(Axis::LeftStickY);
        let rx = gp.value(Axis::RightStickX);
        let ry = gp.value(Axis::RightStickY);

        let lt = gp
            .button_data(Button::LeftTrigger2)
            .map(|d| d.value())
            .unwrap_or_else(|| gp.value(Axis::LeftZ).max(0.0));
        let rt = gp
            .button_data(Button::RightTrigger2)
            .map(|d| d.value())
            .unwrap_or_else(|| gp.value(Axis::RightZ).max(0.0));

        compute_frame_delta(
            GamepadAxes {
                lx,
                ly,
                rx,
                ry,
                lt,
                rt,
            },
            dt_secs,
            actions,
        )
    }
}

/// Maps a `gilrs::Button` to a Lumen Lab [`GamepadAction`].
pub fn map_button_to_action(button: Button) -> Option<GamepadAction> {
    match button {
        Button::South => Some(GamepadAction::Hit),
        Button::East => Some(GamepadAction::Undo),
        Button::West => Some(GamepadAction::ToggleInvert),
        Button::North => Some(GamepadAction::Randomize),
        Button::LeftTrigger => Some(GamepadAction::PrevGenerator),
        Button::RightTrigger => Some(GamepadAction::NextGenerator),
        Button::Select => Some(GamepadAction::SaveLook),
        Button::Start => Some(GamepadAction::ToggleFreeze),
        Button::RightThumb => Some(GamepadAction::ToggleSymmetry),
        Button::DPadUp | Button::DPadLeft => Some(GamepadAction::PrevSymmetry),
        Button::DPadDown | Button::DPadRight => Some(GamepadAction::NextSymmetry),
        _ => None,
    }
}

/// Raw analog stick and trigger values (`gilrs` conventions: sticks `-1..=1` with `+1` = right/up, triggers `0..=1`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct GamepadAxes {
    pub lx: f32,
    pub ly: f32,
    pub rx: f32,
    pub ry: f32,
    pub lt: f32,
    pub rt: f32,
}

/// What the sticks and triggers ask for in a frame of `dt_secs`.
pub fn compute_frame_delta(
    axes: GamepadAxes,
    dt_secs: f32,
    actions: Vec<GamepadAction>,
) -> GamepadFrameDelta {
    let frame_scale = dt_secs.max(0.0) * 60.0;
    let lx = apply_deadzone(axes.lx, GAMEPAD_DEADZONE);
    let ly = apply_deadzone(axes.ly, GAMEPAD_DEADZONE);
    let rx = apply_deadzone(axes.rx, GAMEPAD_DEADZONE);
    let ry = apply_deadzone(axes.ry, GAMEPAD_DEADZONE);

    GamepadFrameDelta {
        connected: true,
        pan_x_delta: lx * 2.0 * frame_scale,
        pan_y_delta: ly * 2.0 * frame_scale,
        rotation_delta: rx * 0.05 * frame_scale,
        scale_delta: ry * 0.02 * frame_scale,
        left_squeeze: squeeze(axes.lt),
        right_squeeze: squeeze(axes.rt),
        actions,
    }
}

/// From 0 at the threshold to 1, so that a trigger starts without a jump.
fn squeeze(trigger: f32) -> f32 {
    ((trigger - TRIGGER_THRESHOLD) / (1.0 - TRIGGER_THRESHOLD)).clamp(0.0, 1.0)
}

#[inline]
fn apply_deadzone(value: f32, deadzone: f32) -> f32 {
    if value.abs() > deadzone { value } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deadzone_and_dt_scaling_match_60fps_baseline() {
        // Inside deadzone -> zero deltas.
        let idle = compute_frame_delta(
            GamepadAxes {
                lx: 0.09,
                ly: -0.1,
                rx: 0.05,
                ry: -0.05,
                lt: 0.04,
                rt: 0.05,
            },
            1.0 / 60.0,
            vec![],
        );
        assert!(idle.connected);
        assert_eq!(idle.pan_x_delta, 0.0);
        assert_eq!(idle.pan_y_delta, 0.0);
        assert_eq!(idle.rotation_delta, 0.0);
        assert_eq!(idle.scale_delta, 0.0);
        assert_eq!(idle.left_squeeze, 0.0);
        assert_eq!(idle.right_squeeze, 0.0);

        // Full deflection at 120 Hz should be half the per-frame delta of 60 Hz.
        let full = GamepadAxes {
            lx: 1.0,
            ly: 1.0,
            rx: 1.0,
            ry: 1.0,
            lt: 0.5,
            rt: 1.0,
        };
        let at_60 = compute_frame_delta(full, 1.0 / 60.0, vec![]);
        let at_120 = compute_frame_delta(full, 1.0 / 120.0, vec![]);
        assert!((at_60.pan_x_delta - 2.0).abs() < 1e-5);
        assert!((at_60.pan_y_delta - 2.0).abs() < 1e-5);
        assert!((at_60.rotation_delta - 0.05).abs() < 1e-5);
        assert!((at_60.scale_delta - 0.02).abs() < 1e-5);
        assert!((at_120.pan_x_delta - 1.0).abs() < 1e-5);
        assert!((at_60.left_squeeze - 0.45 / 0.95).abs() < 1e-5);
        assert_eq!(at_60.left_squeeze, at_120.left_squeeze);
        assert_eq!(at_60.right_squeeze, 1.0);
    }

    #[test]
    fn every_button_has_its_job() {
        assert_eq!(
            map_button_to_action(Button::South),
            Some(GamepadAction::Hit)
        );
        assert_eq!(
            map_button_to_action(Button::East),
            Some(GamepadAction::Undo)
        );
        assert_eq!(
            map_button_to_action(Button::West),
            Some(GamepadAction::ToggleInvert)
        );
        assert_eq!(
            map_button_to_action(Button::North),
            Some(GamepadAction::Randomize)
        );
        assert_eq!(
            map_button_to_action(Button::LeftTrigger),
            Some(GamepadAction::PrevGenerator)
        );
        assert_eq!(
            map_button_to_action(Button::RightTrigger),
            Some(GamepadAction::NextGenerator)
        );
        assert_eq!(
            map_button_to_action(Button::Select),
            Some(GamepadAction::SaveLook)
        );
        assert_eq!(
            map_button_to_action(Button::Start),
            Some(GamepadAction::ToggleFreeze)
        );
        assert_eq!(
            map_button_to_action(Button::RightThumb),
            Some(GamepadAction::ToggleSymmetry)
        );
        assert_eq!(
            map_button_to_action(Button::DPadUp),
            Some(GamepadAction::PrevSymmetry)
        );
        assert_eq!(
            map_button_to_action(Button::DPadLeft),
            Some(GamepadAction::PrevSymmetry)
        );
        assert_eq!(
            map_button_to_action(Button::DPadDown),
            Some(GamepadAction::NextSymmetry)
        );
        assert_eq!(
            map_button_to_action(Button::DPadRight),
            Some(GamepadAction::NextSymmetry)
        );
    }
}
