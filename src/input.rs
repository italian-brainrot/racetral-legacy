use std::collections::HashSet;

use bevy::prelude::*;

/// Keyboard and programmatic input are kept separate until this resource is
/// queried. This prevents scripted key releases from cancelling a physical key
/// held by the player.
#[derive(Resource, Default)]
pub struct GameInput {
    keyboard: ButtonInput<KeyCode>,
    programmatic_pressed: HashSet<KeyCode>,
    programmatic_taps: HashSet<KeyCode>,
    throttle: f32,
    steering: f32,
    brake: f32,
    handbrake: bool,
}

impl GameInput {
    pub fn begin_frame(&mut self, keyboard: &ButtonInput<KeyCode>) {
        self.keyboard = keyboard.clone();
        self.programmatic_taps.clear();
    }

    pub fn pressed(&self, key: KeyCode) -> bool {
        self.keyboard.pressed(key) || self.programmatic_pressed.contains(&key)
    }

    pub fn just_pressed(&self, key: KeyCode) -> bool {
        self.keyboard.just_pressed(key) || self.programmatic_taps.contains(&key)
    }

    pub fn consume_just_pressed(&mut self, key: KeyCode) -> bool {
        let programmatic = self.programmatic_taps.remove(&key);
        let keyboard = self.keyboard.clear_just_pressed(key);
        programmatic || keyboard
    }

    pub fn set_programmatic(&mut self, key: KeyCode, pressed: bool) {
        if pressed {
            if self.programmatic_pressed.insert(key) {
                self.programmatic_taps.insert(key);
            }
        } else {
            self.programmatic_pressed.remove(&key);
        }
    }

    pub fn tap_programmatic(&mut self, key: KeyCode) {
        self.programmatic_taps.insert(key);
    }

    pub fn set_throttle(&mut self, value: f32) {
        self.throttle = value;
    }

    pub fn set_steering(&mut self, value: f32) {
        self.steering = value;
    }

    pub fn set_brake(&mut self, value: f32) {
        self.brake = value;
    }

    pub fn set_handbrake(&mut self, value: bool) {
        self.handbrake = value;
    }

    pub fn throttle_axis(&self) -> f32 {
        if self.throttle != 0.0 {
            self.throttle
        } else if self.pressed(KeyCode::KeyW) || self.pressed(KeyCode::ArrowUp) {
            1.0
        } else if self.pressed(KeyCode::KeyS) || self.pressed(KeyCode::ArrowDown) {
            -1.0
        } else {
            0.0
        }
    }

    pub fn steering_axis(&self) -> f32 {
        if self.steering != 0.0 {
            self.steering
        } else if self.pressed(KeyCode::KeyA) || self.pressed(KeyCode::ArrowLeft) {
            1.0
        } else if self.pressed(KeyCode::KeyD) || self.pressed(KeyCode::ArrowRight) {
            -1.0
        } else {
            0.0
        }
    }

    pub fn brake_axis(&self) -> f32 {
        self.brake
    }

    pub fn handbrake_active(&self) -> bool {
        self.handbrake || self.pressed(KeyCode::Space)
    }
}

pub fn begin_frame(keyboard: Res<ButtonInput<KeyCode>>, mut input: ResMut<GameInput>) {
    input.begin_frame(&keyboard);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programmatic_and_keyboard_states_are_independent() {
        let mut input = GameInput::default();
        input.set_programmatic(KeyCode::KeyW, true);
        assert!(input.pressed(KeyCode::KeyW));
        input.set_programmatic(KeyCode::KeyW, false);
        assert!(!input.pressed(KeyCode::KeyW));
        input.tap_programmatic(KeyCode::KeyC);
        assert!(input.just_pressed(KeyCode::KeyC));
    }
}
