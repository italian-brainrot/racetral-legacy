//! Standalone, engine-neutral physics scenario execution.
//!
//! [`spec`] is the stable, engine-independent input format. The Avian adapter
//! lives in [`avian`]; a future engine can implement the same runner around a
//! different adapter without editing scenario JSON or Blender assets.

use std::path::{Path, PathBuf};

use serde::Serialize;

use spec::DiagnosticSummary;

pub mod avian;
pub mod spec;

/// Boundary implemented by each physics engine adapter. Scenario definitions
/// stay in [`spec`] and are shared unchanged by every implementation.
pub trait PhysicsEngine {
    fn name(&self) -> &'static str;

    fn run_case(
        &self,
        library: &spec::ScenarioLibrary,
        scenario_id: &str,
        case_id: &str,
        output_root: &Path,
        screenshots: bool,
    ) -> Result<ScenarioReport, String>;
}

#[derive(Clone, Debug, Serialize)]
pub struct CaptureRecord {
    pub name: String,
    pub requested_tick: u64,
    pub path: PathBuf,
    pub status: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct ScenarioReport {
    pub schema_version: u32,
    pub engine: String,
    pub scenario: String,
    pub case: String,
    pub status: String,
    pub fixed_hz: f64,
    pub requested_ticks: u64,
    pub completed_ticks: u64,
    pub telemetry_path: PathBuf,
    pub captures: Vec<CaptureRecord>,
    pub warnings: Vec<String>,
    pub summary: DiagnosticSummary,
    pub error: Option<String>,
}
