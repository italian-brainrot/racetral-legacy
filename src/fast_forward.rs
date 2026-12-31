use bevy::time::TimeUpdateStrategy;

/// Number of ordinary fixed ticks executed per rendered frame in fast-forward
/// mode. Batching amortizes rendering; it does not change the physics dt.
pub const STEPS_PER_FRAME: u32 = 8;

/// Test-only command-line settings for running simulation without real-time
/// frame pacing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FastForwardSettings {
    pub enabled: bool,
}

impl FastForwardSettings {
    pub fn from_args() -> Self {
        Self::from_iter(std::env::args().skip(1))
    }

    fn from_iter<I>(args: I) -> Self
    where
        I: IntoIterator<Item = String>,
    {
        Self {
            enabled: args
                .into_iter()
                .any(|argument| argument == "--fast-forward"),
        }
    }

    pub fn time_update_strategy(self) -> TimeUpdateStrategy {
        if self.enabled {
            // Bevy advances virtual time by n * fixed_timestep and runs the
            // fixed loop exactly n times. In particular, this is not a larger
            // Time<Fixed> timestep: every vehicle/soft-body step is identical
            // to a normal gameplay step.
            TimeUpdateStrategy::FixedTimesteps(STEPS_PER_FRAME)
        } else {
            TimeUpdateStrategy::Automatic
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use bevy::{
        prelude::*,
        time::{Fixed, TimePlugin},
    };

    use super::*;
    use crate::vehicle::FIXED_HZ;

    #[derive(Resource, Default)]
    struct TickLog {
        count: u32,
        simulated_seconds: f64,
    }

    fn record_tick(mut log: ResMut<TickLog>, time: Res<Time<Fixed>>) {
        log.count += 1;
        log.simulated_seconds += time.delta_secs_f64();
    }

    #[test]
    fn parses_fast_forward_without_changing_fixed_hz() {
        let settings = FastForwardSettings::from_iter([
            "--headless".to_string(),
            "--fast-forward".to_string(),
        ]);
        assert!(settings.enabled);
        assert!(matches!(
            settings.time_update_strategy(),
            TimeUpdateStrategy::FixedTimesteps(STEPS_PER_FRAME)
        ));
        assert_eq!(FIXED_HZ, 120.0);
    }

    #[test]
    fn fast_forward_runs_exact_fixed_step_batches() {
        let mut app = App::new();
        app.add_plugins(TimePlugin);
        app.insert_resource(TickLog::default());
        app.insert_resource(Time::<Fixed>::from_hz(FIXED_HZ));
        app.insert_resource(FastForwardSettings { enabled: true }.time_update_strategy());
        app.add_systems(FixedUpdate, record_tick);
        app.finish();
        app.cleanup();

        // Time<Real> deliberately has a zero delta on its first update.
        // Warm up that initialization frame before measuring exact batches.
        app.update();
        for _ in 0..3 {
            app.update();
        }

        let log = app.world().resource::<TickLog>();
        let expected_ticks = 3 * STEPS_PER_FRAME;
        assert_eq!(log.count, expected_ticks);
        let expected_seconds = expected_ticks as f64 / FIXED_HZ;
        assert!(
            (log.simulated_seconds - expected_seconds).abs() < 0.000_001,
            "simulated {} s, expected {expected_seconds} s",
            log.simulated_seconds
        );
        assert_eq!(
            app.world().resource::<Time<Fixed>>().timestep(),
            Duration::from_secs_f64(1.0 / FIXED_HZ)
        );
    }
}
