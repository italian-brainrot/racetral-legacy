use std::path::PathBuf;

use racetral::scenarios::{PhysicsEngine, avian::AvianAdapter, spec::ScenarioLibrary};

fn usage() {
    println!(
        "Racetral engine-neutral physics scenarios\n\n\
         Usage:\n  physics_scenarios --list\n  physics_scenarios --scenario ID [--case ID] [options]\n  physics_scenarios --all [options]\n\n\
         Options:\n  --engine avian          Physics adapter (currently avian)\n  --output PATH           Report root (default: target/physics-scenarios)\n  --no-screenshots        Run telemetry without GPU captures\n  --list                  List scenarios and cases\n  -h, --help              Show this help"
    );
}

fn main() {
    if let Err(error) = run() {
        eprintln!("error: {error}");
        std::process::exit(2);
    }
}

fn run() -> Result<(), String> {
    let mut scenario_ids = Vec::new();
    let mut case_id = None;
    let mut all = false;
    let mut list = false;
    let mut screenshots = true;
    let mut engine = "avian".to_string();
    let mut output = PathBuf::from("target/physics-scenarios");
    let mut args = std::env::args().skip(1);
    while let Some(argument) = args.next() {
        match argument.as_str() {
            "--list" => list = true,
            "--all" => all = true,
            "--scenario" => {
                scenario_ids.push(args.next().ok_or("--scenario requires an ID")?.to_string());
            }
            "--case" => {
                case_id = Some(args.next().ok_or("--case requires an ID")?.to_string());
            }
            "--engine" => {
                engine = args.next().ok_or("--engine requires a name")?;
            }
            "--output" => {
                output = PathBuf::from(args.next().ok_or("--output requires a path")?);
            }
            "--no-screenshots" => screenshots = false,
            "-h" | "--help" => {
                usage();
                return Ok(());
            }
            _ => return Err(format!("unknown argument: {argument}")),
        }
    }
    if engine != "avian" {
        return Err(format!(
            "unknown physics engine '{engine}'; available adapters: avian"
        ));
    }
    let adapter = AvianAdapter;
    let library = ScenarioLibrary::load_default()?;
    if list {
        for scenario in &library.scenarios {
            println!("{} — {}", scenario.id, scenario.description);
            for case in &scenario.cases {
                println!(
                    "  {} — {}",
                    case.id,
                    case.description.as_deref().unwrap_or("")
                );
            }
        }
        return Ok(());
    }
    if all {
        scenario_ids = library
            .scenarios
            .iter()
            .map(|scenario| scenario.id.clone())
            .collect();
    }
    if scenario_ids.is_empty() {
        return Err("choose --scenario ID, --all, or --list".into());
    }
    if case_id.is_some() && (all || scenario_ids.len() != 1) {
        return Err("--case requires exactly one --scenario".into());
    }
    let mut failed = false;
    for scenario_id in scenario_ids {
        let scenario = library
            .scenario(&scenario_id)
            .ok_or_else(|| format!("unknown scenario: {scenario_id}"))?;
        let cases = if let Some(case_id) = &case_id {
            vec![library.case(&scenario_id, case_id)?.id.clone()]
        } else {
            scenario.cases.iter().map(|case| case.id.clone()).collect()
        };
        for case_id in cases {
            println!("Running {scenario_id}/{case_id} with {engine}");
            let report =
                adapter.run_case(&library, &scenario_id, &case_id, &output, screenshots)?;
            println!(
                "  {} ticks={} telemetry={} captures={}",
                report.status,
                report.completed_ticks,
                report.telemetry_path.display(),
                report.captures.len()
            );
            for warning in &report.warnings {
                println!("  warning: {warning}");
            }
            if let Some(error) = &report.error {
                println!("  error: {error}");
                failed = true;
            }
        }
    }
    if failed {
        return Err("one or more scenarios failed".into());
    }
    Ok(())
}
