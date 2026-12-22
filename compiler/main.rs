use std::{
    env, fs,
    path::{Path, PathBuf},
    process,
};

#[cfg(test)]
use bowfin_compiler::{ast, hir, lexer, parse_source_with_facts};
use bowfin_compiler::{
    compile_source_with_facts, diagnostics::Diagnostic, execution, source_facts, verify,
    FrontendError,
};
mod lint_reporting;
mod run_reporting;

// Compile-time target identity; argv[0] cannot select a different implementation.
const COMMAND: &str = env!("CARGO_BIN_NAME");

fn main() {
    if let Err(code) = run() {
        process::exit(code);
    }
}

fn run() -> Result<(), i32> {
    let mut args = env::args().skip(1);

    let Some(command) = args.next() else {
        print_usage();
        return Err(2);
    };

    if command == "--version" || command == "-V" {
        if args.next().is_some() {
            eprintln!("error: too many arguments");
            return Err(2);
        }
        println!(
            "bowfin {} (vertical-slice prototype)",
            env!("CARGO_PKG_VERSION")
        );
        return Ok(());
    }

    if command == "run" || command == "audit" {
        return run_execution(args, command == "audit");
    }

    if command == "build" {
        return run_build(args);
    }

    if command != "check" && command != "verify" {
        eprintln!("error: unknown command `{command}`");
        print_usage();
        return Err(2);
    }

    // Parse positional input path and CLI flags for check and verify in any
    // order so callers and CI scripts can pass strict proof enforcement either
    // before or after the source file path alongside commentless-source lint
    // controls. Duplicate strict-proof flags, strict-proof flags passed to
    // check, unknown flags, and extra input paths fail closed with exit code 2.
    let mut path: Option<String> = None;
    let mut require_proof = false;
    let mut lint = lint_reporting::Settings::default();
    let mut level_seen = false;
    let mut capacity_seen = false;
    while let Some(arg) = args.next() {
        if arg == "--require-proof" {
            if command != "verify" {
                eprintln!("error: --require-proof is supported only with `{COMMAND} verify`");
                return Err(2);
            }
            if require_proof {
                eprintln!("error: duplicate --require-proof option");
                return Err(2);
            }
            require_proof = true;
            continue;
        }
        if matches!(
            arg.as_str(),
            "--allow" | "--warn" | "--deny" | "--max-lint-report-bytes"
        ) {
            let value = args.next().ok_or_else(|| {
                eprintln!("error: missing lint option value");
                2
            })?;
            lint_option(&arg, &value, &mut lint, &mut level_seen, &mut capacity_seen)?;
            continue;
        }
        if arg.starts_with('-') {
            eprintln!("error: unknown check/verify option");
            return Err(2);
        }
        if path.is_some() {
            eprintln!("error: unexpected extra input path `{arg}`");
            print_usage();
            return Err(2);
        }
        path = Some(arg);
    }

    let Some(path) = path else {
        eprintln!("error: missing .bow input path");
        print_usage();
        return Err(2);
    };
    require_bow_source_path(&path)?;

    let source = match fs::read_to_string(&path) {
        Ok(source) => source,
        Err(error) => {
            eprintln!("error: could not read `{path}`: {error}");
            return Err(2);
        }
    };

    let (program, facts) = match compile_source_with_facts(&source) {
        Ok(prepared) => prepared.into_parts(),
        Err(error) => {
            let (span, message) = match error {
                FrontendError::Lex(error) => (error.span, error.message),
                FrontendError::Parse(error) => (error.span, error.message),
                FrontendError::Resolve(diagnostics)
                | FrontendError::Type(diagnostics)
                | FrontendError::Ownership(diagnostics)
                | FrontendError::Effects(diagnostics) => {
                    for diagnostic in diagnostics {
                        eprint!("{}", diagnostic.render(&path, &source));
                    }
                    return Err(1);
                }
            };
            eprint!(
                "{}",
                Diagnostic::semantic(
                    span,
                    message,
                    "use the supported grammar documented in compiler/REFERENCE.md"
                )
                .render(&path, &source)
            );
            return Err(1);
        }
    };

    let mir = bowfin_compiler::mir::lower(&program);
    let report = verify::verify_report(&program);

    if report.diagnostics.is_empty() {
        // When strict proof enforcement is requested on verify, fail closed
        // before secondary lint reporting or stdout summary output whenever
        // zero verified function bodies were statically proven. Primary
        // verifier diagnostics continue to take precedence via the non-empty
        // diagnostics branch below.
        if require_proof && report.functions_proven == 0 {
            eprintln!(
                "error: --require-proof failed for `{path}`: no `verified` function bodies were proven (function bodies proven: 0; ordinary functions are type-checked only, not statically proven)"
            );
            return Err(1);
        }
        lint_gate(&facts, &path, lint).map_err(lint_status)?;
        let ordinary = program
            .functions()
            .iter()
            .filter(|f| f.as_ordinary().is_some())
            .count();
        let no_value = program
            .functions()
            .iter()
            .filter_map(|f| f.as_ordinary())
            .filter(|f| f.return_type.is_none())
            .count();
        let status = if report.functions_proven == 0 && ordinary > 0 {
            if no_value == 0 {
                "checked ordinary value functions; no verified function contracts"
            } else {
                "checked ordinary functions; no verified function contracts"
            }
        } else if report.functions_proven == 0 {
            "checked declarations; no function contracts to verify"
        } else if command == "verify" {
            "verified supported integer contracts"
        } else {
            "checked supported integer contracts"
        };
        println!("{status}: {path}");
        if ordinary > 0 {
            println!("  ordinary MIR control-flow lowering passed: {} functions (not executed or verified)", mir.functions().len());
            let value_functions = ordinary - no_value;
            if no_value > 0 {
                println!("  ordinary no-value functions type-checked: {no_value} (not executed or verified)");
            }
            println!("  ordinary value functions type-checked: {value_functions} (not executed or verified; constrained results are not proven)");
            println!("  ordinary ownership: core Copy/move checking passed; whole-value loans checked; Copy-safe borrowed access checked; destruction is not implemented");
            println!("  ordinary effects: explicit upper bounds and complete callee contracts checked (not effects-aware verification)");
        }
        println!(
            "  function bodies proven: {} (subtraction safety, field ranges, postconditions)",
            report.functions_proven
        );
        println!(
            "  calls checked: {} (argument ranges, mutable access, preconditions)",
            report.calls_checked
        );
        println!("  scope: ordinary control flow with loop-stable Copy state and iteration-local Move/borrowing plus stable carried references and specialized signed i64 contract prototype; general ownership, effects, and code generation are not implemented");
        return Ok(());
    }

    for (index, diagnostic) in report.diagnostics.iter().enumerate() {
        if index > 0 {
            eprintln!();
        }
        eprint!("{}", diagnostic.render(&path, &source));
    }

    Err(1)
}

// Print the top-level CLI synopsis for check and verify on the canonical bowfin
// binary, documenting the optional strict proof flag supported by verify.
fn print_usage() {
    eprintln!("usage: {COMMAND} <check|verify [--require-proof]> <file.bow>");
}

// Enforce that every CLI source input path carries an exact lowercase .bow
// extension with a non-empty filename stem and no trailing directory separator
// before touching the filesystem. Legacy .klx paths, uppercase .BOW suffixes,
// compound extensions such as .bow.txt, bare .bow dotfiles, and extensionless
// paths fail closed with exit code 2 and a plain-English diagnostic on stderr.
fn require_bow_source_path(path: &str) -> Result<(), i32> {
    let candidate = Path::new(path);
    let has_trailing_separator = path.ends_with('/') || path.ends_with(std::path::MAIN_SEPARATOR);
    let has_bow_extension = candidate.extension().and_then(|ext| ext.to_str()) == Some("bow");
    let has_nonempty_stem = candidate
        .file_stem()
        .and_then(|stem| stem.to_str())
        .filter(|stem| !stem.is_empty())
        .is_some();
    if has_trailing_separator || !has_bow_extension || !has_nonempty_stem {
        eprintln!(
            "error: unsupported source file extension for `{path}`; Bowfin source files must use the .bow extension"
        );
        return Err(2);
    }
    Ok(())
}

fn parse_profile_selection(
    profile: Option<String>,
    scenario: Option<String>,
    grants: Option<String>,
    sensor_limit: Option<String>,
    entry: &str,
    audit: bool,
) -> Result<Option<bowfin_compiler::trusted::Selection>, i32> {
    if let Some(profile) = profile {
        use bowfin_compiler::trusted::{Grants, Scenario, Selection};
        if profile != "sensor-demo" {
            eprintln!("error: unknown profile");
            return Err(2);
        }
        let scenario = match scenario.as_deref().unwrap_or("sample") {
            "sample" => Scenario::Sample,
            "no-sensor" => Scenario::NoSensor,
            "open-io-failure" => Scenario::OpenIoFailure,
            "no-sample" => Scenario::NoSample,
            "read-io-failure" => Scenario::ReadIoFailure,
            "finish-io-failure" => Scenario::FinishIoFailure,
            "finish-partial-io-failure" => Scenario::FinishPartialIoFailure,
            "warning" => Scenario::Warning,
            "critical" => Scenario::Critical,
            _ => {
                eprintln!("error: unknown fixed fixture scenario");
                return Err(2);
            }
        };
        let grants = match grants.as_deref().unwrap_or("all") {
            "all" => Grants::ALL,
            "none" => Grants::NONE,
            "finish-release" => Grants {
                open: false,
                read: false,
                release: true,
                finish: true,
            },
            "open-finish-release" => Grants {
                open: true,
                read: false,
                release: true,
                finish: true,
            },
            "open-release" => Grants {
                open: true,
                read: false,
                release: true,
                finish: false,
            },
            "read-release" => Grants {
                open: false,
                read: true,
                release: true,
                finish: false,
            },
            "release" => Grants {
                open: false,
                read: false,
                release: true,
                finish: false,
            },
            _ => {
                eprintln!("error: unknown fixed grant selection");
                return Err(2);
            }
        };
        let limit = match sensor_limit.as_deref().unwrap_or("16").parse::<usize>() {
            Ok(n) => n,
            Err(_) => {
                eprintln!("error: invalid Sensor limit");
                return Err(2);
            }
        };
        match Selection::sensor_demo(scenario, grants, &[entry])
            .and_then(|s| s.with_sensor_limit(limit))
        {
            Ok(s) => Ok(Some(s)),
            Err(_) => {
                eprintln!("error: invalid bounded profile configuration");
                Err(2)
            }
        }
    } else {
        if audit || scenario.is_some() || grants.is_some() || sensor_limit.is_some() {
            eprintln!("error: profile options and audit require --profile sensor-demo");
            return Err(2);
        }
        Ok(None)
    }
}

fn run_execution(mut args: impl Iterator<Item = String>, audit: bool) -> Result<(), i32> {
    use execution::{AdmissionLimits, ExecutionLimits};
    let Some(path) = args.next() else {
        eprintln!("usage: {COMMAND} run <file.bow> --function <name> [limit overrides]");
        return Err(2);
    };
    let mut admission = AdmissionLimits::default();
    let mut execution = ExecutionLimits::default();
    let mut entry = None;
    let mut profile = None;
    let mut scenario = None;
    let mut grants = None;
    let mut sensor_limit = None;
    let mut lint = lint_reporting::Settings::default();
    let mut level_seen = false;
    let mut capacity_seen = false;
    let mut flags = std::collections::BTreeSet::new();
    for _ in 0..32 {
        let Some(flag) = args.next() else {
            break;
        };
        if flag.len() > 64 || !flags.insert(flag.clone()) {
            eprintln!("error: invalid or repeated run option");
            return Err(2);
        }
        let Some(value) = args.next() else {
            eprintln!("error: missing run option value");
            return Err(2);
        };
        if lint_option(
            &flag,
            &value,
            &mut lint,
            &mut level_seen,
            &mut capacity_seen,
        )? {
            continue;
        }
        if matches!(
            flag.as_str(),
            "--profile" | "--scenario" | "--grants" | "--sensor-limit"
        ) {
            if value.len() > 128 {
                eprintln!("error: profile option too long");
                return Err(2);
            }
            match flag.as_str() {
                "--profile" => profile = Some(value),
                "--scenario" => scenario = Some(value),
                "--grants" => grants = Some(value),
                _ => sensor_limit = Some(value),
            }
            continue;
        }
        if flag == "--function" {
            if value.len() > AdmissionLimits::MAX.identifier_bytes {
                eprintln!("error: selected function name exceeds supported maximum");
                return Err(2);
            }
            entry = Some(value);
            continue;
        }
        let n: u64 = match value.parse() {
            Ok(n) => n,
            Err(_) => {
                eprintln!("error: invalid or overflowing run limit");
                return Err(2);
            }
        };
        let size = match usize::try_from(n) {
            Ok(n) => n,
            Err(_) => {
                eprintln!("error: overflowing run limit");
                return Err(2);
            }
        };
        match flag.as_str() {
            "--max-source-bytes" => admission.source_bytes = size,
            "--max-tokens" => admission.tokens = size,
            "--max-identifier-bytes" => admission.identifier_bytes = size,
            "--max-frontend-work" => admission.frontend_work = n,
            "--max-traversal-depth" => admission.traversal_depth = size,
            "--max-alias-depth" => admission.alias_depth = size,
            "--max-alias-work" => admission.alias_work = n,
            "--max-admission-storage" => admission.working_storage = size,
            "--max-diagnostic-storage" => admission.diagnostic_storage = size,
            "--max-output-bytes" => {
                admission.rendered_output = size;
                execution.rendered_output = size;
            }
            "--max-steps" => execution.steps = n,
            "--max-call-depth" => execution.call_depth = size,
            "--max-expression-depth" => execution.expression_depth = size,
            "--max-working-storage" => execution.working_storage = size,
            "--max-trace-depth" => execution.trace_depth = size,
            _ => {
                eprintln!("error: unknown run option");
                return Err(2);
            }
        }
    }
    if args.next().is_some() {
        eprintln!("error: too many run options");
        return Err(2);
    }
    let Some(entry) = entry else {
        eprintln!("error: run requires --function <name>");
        return Err(2);
    };
    if admission.validate().is_err() || execution.validate().is_err() {
        eprintln!("error: configured run limit is zero or exceeds supported maximum");
        return Err(2);
    }
    let selection =
        parse_profile_selection(profile, scenario, grants, sensor_limit, &entry, audit)?;
    require_bow_source_path(&path)?;
    let file = match fs::File::open(&path) {
        Ok(f) => f,
        Err(_) => {
            eprintln!("error: detected host/tool failure: source input");
            return Err(2);
        }
    };
    let prepared =
        execution::prepare_execution_from_reader_with_facts(file, admission, selection.as_ref());
    let (artifact, facts) = match prepared {
        Ok(e) => e.into_parts(),
        Err(e) => {
            return run_reporting::preparation_error(
                &e,
                admission.rendered_output,
                std::io::stderr().lock(),
            );
        }
    };
    if selection.is_some() {
        if audit {
            return match artifact
                .render_authority_with_gate(execution, || lint_gate(&facts, &path, lint))
            {
                Ok(text) => execution::write_output(std::io::stdout().lock(), &text).map_err(|_| 2),
                Err(e) => report_gated_error(&artifact, e, execution.rendered_output),
            };
        }
        let mut session = match artifact
            .entry(&entry)
            .and_then(|entry| execution::ExecutionSession::new(&artifact, entry, execution))
        {
            Ok(s) => s,
            Err(e) => {
                return run_reporting::execution_error(
                    &artifact,
                    &e,
                    execution.rendered_output,
                    std::io::stderr().lock(),
                )
            }
        };
        // The session owns binding state and all terminal custody through result,
        // diagnostic rendering and the final writer operation.
        let advanced = lint_reporting::advance_selected(
            &mut session,
            &facts,
            &path,
            lint,
            std::io::stderr().lock(),
        )
        .map_err(lint_status)?;
        return match advanced {
            Ok(result) => match artifact.render_result(result, execution.rendered_output) {
                Ok(text) => execution::write_output(std::io::stdout().lock(), &text).map_err(|_| 2),
                Err(e) => run_reporting::execution_error(
                    &artifact,
                    &e,
                    execution.rendered_output,
                    std::io::stderr().lock(),
                ),
            },
            Err(e) => run_reporting::execution_error(
                &artifact,
                e,
                execution.rendered_output,
                std::io::stderr().lock(),
            ),
        };
    }
    let entry = match artifact.entry(&entry) {
        Ok(entry) => entry,
        Err(error) => {
            return run_reporting::execution_error(
                &artifact,
                &error,
                execution.rendered_output,
                std::io::stderr().lock(),
            );
        }
    };
    let result = execution::execute_with_gate(&artifact, entry, execution, || {
        lint_gate(&facts, &path, lint)
    });
    match result {
        Ok(result) => match artifact.render_result(&result, execution.rendered_output) {
            Ok(text) => execution::write_output(std::io::stdout().lock(), &text).map_err(|_| 2),
            Err(error) => run_reporting::execution_error(
                &artifact,
                &error,
                execution.rendered_output,
                std::io::stderr().lock(),
            ),
        },
        Err(error) => report_gated_error(&artifact, error, execution.rendered_output),
    }
}

fn run_build(args: impl Iterator<Item = String>) -> Result<(), i32> {
    use execution::{
        admit_native_build, AdmissionLimits, NativeBackend, NativeBuildError, NativeBuildRequest,
        NativeOutputMode, NativeRejectionDiagnostic,
    };

    let mut args = args.peekable();
    let Some(path) = args.next() else {
        eprintln!(
            "usage: {COMMAND} build <file.bow> --function <name> --experimental-native (--backend <llvm|c> | --emit-llvm | --emit-c) [-o <output>]"
        );
        return Err(2);
    };

    let mut admission = AdmissionLimits::default();
    let mut entry = None;
    let mut experimental_native = false;
    let mut backend = None;
    let mut emit_llvm = false;
    let mut emit_c = false;
    let mut inline_output: Option<PathBuf> = None;
    let mut explicit_output: Option<PathBuf> = None;
    let mut llc_override: Option<PathBuf> = None;
    let mut gcc_override: Option<PathBuf> = None;
    let mut profile = None;
    let mut scenario = None;
    let mut grants = None;
    let mut sensor_limit = None;
    let mut lint = lint_reporting::Settings::default();
    let mut level_seen = false;
    let mut capacity_seen = false;
    let mut flags = std::collections::BTreeSet::new();

    for _ in 0..32 {
        let Some(flag) = args.next() else {
            break;
        };
        let dedup_key = if flag == "--output" {
            "-o".to_owned()
        } else {
            flag.clone()
        };
        if flag.len() > 64 || !flags.insert(dedup_key) {
            eprintln!("error: invalid or repeated build option");
            return Err(2);
        }

        if flag == "--experimental-native" {
            experimental_native = true;
            continue;
        }

        if flag == "--emit-llvm" || flag == "--emit-c" {
            if flag == "--emit-llvm" {
                emit_llvm = true;
            } else {
                emit_c = true;
            }
            if let Some(peeked) = args.peek() {
                if !peeked.starts_with('-') {
                    let val = args.next().unwrap();
                    if val.is_empty() || val.len() > 4096 || inline_output.is_some() {
                        eprintln!("error: invalid or duplicate build output path");
                        return Err(2);
                    }
                    inline_output = Some(PathBuf::from(val));
                }
            }
            continue;
        }

        let Some(value) = args.next() else {
            eprintln!("error: missing build option value");
            return Err(2);
        };
        if lint_option(
            &flag,
            &value,
            &mut lint,
            &mut level_seen,
            &mut capacity_seen,
        )? {
            continue;
        }
        if matches!(
            flag.as_str(),
            "--profile" | "--scenario" | "--grants" | "--sensor-limit"
        ) {
            if value.len() > 128 {
                eprintln!("error: profile option too long");
                return Err(2);
            }
            match flag.as_str() {
                "--profile" => profile = Some(value),
                "--scenario" => scenario = Some(value),
                "--grants" => grants = Some(value),
                _ => sensor_limit = Some(value),
            }
            continue;
        }
        match flag.as_str() {
            "--function" => {
                if value.is_empty() || value.len() > AdmissionLimits::MAX.identifier_bytes {
                    eprintln!("error: selected function name exceeds supported maximum");
                    return Err(2);
                }
                entry = Some(value);
                continue;
            }
            "--backend" => {
                backend = match value.as_str() {
                    "llvm" => Some(NativeBackend::Llvm),
                    "c" => Some(NativeBackend::C),
                    _ => {
                        eprintln!("error: unknown native backend (expected `llvm` or `c`)");
                        return Err(2);
                    }
                };
                continue;
            }
            "-o" | "--output" => {
                if value.is_empty() || value.len() > 4096 {
                    eprintln!("error: invalid build output path");
                    return Err(2);
                }
                explicit_output = Some(PathBuf::from(value));
                continue;
            }
            "--llc" => {
                if value.is_empty() || value.len() > 4096 {
                    eprintln!("error: invalid --llc binary path");
                    return Err(2);
                }
                llc_override = Some(PathBuf::from(value));
                continue;
            }
            "--gcc" => {
                if value.is_empty() || value.len() > 4096 {
                    eprintln!("error: invalid --gcc binary path");
                    return Err(2);
                }
                gcc_override = Some(PathBuf::from(value));
                continue;
            }
            _ => {}
        }

        let n: u64 = match value.parse() {
            Ok(n) => n,
            Err(_) => {
                eprintln!("error: invalid or overflowing build limit");
                return Err(2);
            }
        };
        let size = match usize::try_from(n) {
            Ok(n) => n,
            Err(_) => {
                eprintln!("error: overflowing build limit");
                return Err(2);
            }
        };
        match flag.as_str() {
            "--max-source-bytes" => admission.source_bytes = size,
            "--max-tokens" => admission.tokens = size,
            "--max-identifier-bytes" => admission.identifier_bytes = size,
            "--max-frontend-work" => admission.frontend_work = n,
            "--max-traversal-depth" => admission.traversal_depth = size,
            "--max-alias-depth" => admission.alias_depth = size,
            "--max-alias-work" => admission.alias_work = n,
            "--max-admission-storage" => admission.working_storage = size,
            "--max-diagnostic-storage" => admission.diagnostic_storage = size,
            "--max-output-bytes" => admission.rendered_output = size,
            _ => {
                eprintln!("error: unknown build option");
                return Err(2);
            }
        }
    }

    if args.next().is_some() {
        eprintln!("error: too many build options");
        return Err(2);
    }
    if !experimental_native {
        eprintln!(
            "error: native compilation is experimental in Stage N2B-2a; pass --experimental-native (or use `{COMMAND} run` for interpreter execution)"
        );
        return Err(2);
    }
    let Some(entry) = entry else {
        eprintln!("error: build requires --function <name>");
        return Err(2);
    };
    if emit_llvm && emit_c {
        eprintln!("error: --emit-llvm and --emit-c cannot be combined");
        return Err(2);
    }
    let mode = if emit_llvm {
        if backend == Some(NativeBackend::C) {
            eprintln!("error: --emit-llvm conflicts with --backend c");
            return Err(2);
        }
        NativeOutputMode::EmitLlvmIr
    } else if emit_c {
        if backend == Some(NativeBackend::Llvm) {
            eprintln!("error: --emit-c conflicts with --backend llvm");
            return Err(2);
        }
        NativeOutputMode::EmitC17
    } else if let Some(b) = backend {
        NativeOutputMode::Executable(b)
    } else {
        eprintln!("error: build requires --backend <llvm|c>, --emit-llvm, or --emit-c");
        return Err(2);
    };

    if inline_output.is_some() && explicit_output.is_some() {
        eprintln!("error: output path specified more than once");
        return Err(2);
    }
    if admission.validate().is_err() {
        eprintln!("error: configured build limit is zero or exceeds supported maximum");
        return Err(2);
    }
    let selection =
        parse_profile_selection(profile, scenario, grants, sensor_limit, &entry, false)?;
    require_bow_source_path(&path)?;
    let output_path = match inline_output.or(explicit_output) {
        Some(p) => p,
        None => derive_default_build_output(&path, mode)?,
    };
    if paths_collide(Path::new(&path), &output_path) {
        eprintln!("error: output path collides with input source path");
        return Err(2);
    }
    let file = match fs::File::open(&path) {
        Ok(f) => f,
        Err(_) => {
            eprintln!("error: detected host/tool failure: source input");
            return Err(2);
        }
    };
    let prepared =
        execution::prepare_execution_from_reader_with_facts(file, admission, selection.as_ref());
    let (artifact, facts) = match prepared {
        Ok(e) => e.into_parts(),
        Err(e) => {
            return run_reporting::preparation_error(
                &e,
                admission.rendered_output,
                std::io::stderr().lock(),
            );
        }
    };

    let allowance = admission.rendered_output;
    let report_rejection = |diag: &NativeRejectionDiagnostic| -> Result<(), i32> {
        let mut msg = format!(
            "error: Stage N2B-2a native admission rejected `{path}` (entry `{entry}`): {} at {}:{}",
            diag.primary_reason, diag.primary_line, diag.primary_column
        );
        if msg.len() < allowance {
            for site in &diag.sites {
                if msg.len() >= allowance {
                    break;
                }
                match &site.function_name {
                    Some(fn_name) => {
                        msg.push_str(&format!(
                            "\n  site: fn `{fn_name}` at {}:{}: {}",
                            site.line, site.column, site.reason
                        ));
                    }
                    None => {
                        msg.push_str(&format!(
                            "\n  site: at {}:{}: {}",
                            site.line, site.column, site.reason
                        ));
                    }
                }
            }
        }
        if msg.len() < allowance && diag.truncated {
            msg.push_str("\n  [additional rejection sites truncated]");
        }
        if msg.len() < allowance {
            // Direct unsupported resource or profile constructs and BowfinAbiV2
            // value-ceiling rejections to the reference interpreter while
            // accurately describing Stage N2B-2a native compilation support.
            if diag.involves_stage_n2b {
                msg.push_str(&format!(
                    "\nhelp: Stage N2B-2a (--experimental-native) supports ordinary functions, explicit effects, and the sensor-demo linear Sensor profile; use `{COMMAND} run {path} --function {entry}` to execute unsupported resource or profile constructs in the reference interpreter"
                ));
            } else {
                msg.push_str(&format!(
                    "\nhelp: Stage N2B-2a (--experimental-native) compiles ordinary functions within the 4096-byte BowfinAbiV2 value ceiling; use `{COMMAND} run {path} --function {entry}` to execute in the reference interpreter"
                ));
            }
        }
        write_bounded_build_diagnostic(
            &msg,
            diag.primary_line,
            diag.primary_column,
            allowance,
            false,
        )
    };

    let session = match admit_native_build(&artifact, &entry) {
        Ok(session) => session,
        Err(NativeBuildError::Execution(err)) => {
            return run_reporting::execution_error(
                &artifact,
                &err,
                allowance,
                std::io::stderr().lock(),
            );
        }
        Err(NativeBuildError::Rejected(diag)) => return report_rejection(&diag),
        Err(NativeBuildError::Internal(msg)) => {
            let text = format!("error: native codegen internal failure: {msg}");
            return write_bounded_build_diagnostic(&text, 1, 1, allowance, false);
        }
        Err(NativeBuildError::Toolchain(msg)) => {
            let text = format!("error: detected host/tool failure: {msg}");
            return write_bounded_build_diagnostic(&text, 1, 1, allowance, true);
        }
    };

    debug_assert_eq!(session.root_function_name(), entry);
    lint_gate(&facts, &path, lint).map_err(lint_status)?;

    let request = NativeBuildRequest {
        mode,
        output_path,
        llc_override,
        gcc_override,
    };
    match session.finish(&request) {
        Ok(()) => Ok(()),
        Err(NativeBuildError::Toolchain(msg)) => {
            let text = format!("error: detected host/tool failure: {msg}");
            write_bounded_build_diagnostic(&text, 1, 1, allowance, true)
        }
        Err(NativeBuildError::Internal(msg)) => {
            let text = format!("error: native codegen internal failure: {msg}");
            write_bounded_build_diagnostic(&text, 1, 1, allowance, false)
        }
        Err(NativeBuildError::Execution(err)) => {
            run_reporting::execution_error(&artifact, &err, allowance, std::io::stderr().lock())
        }
        Err(NativeBuildError::Rejected(diag)) => report_rejection(&diag),
    }
}

fn write_bounded_build_diagnostic(
    full_text: &str,
    line: usize,
    column: usize,
    allowance: usize,
    is_host: bool,
) -> Result<(), i32> {
    let exit_code = if is_host { 2 } else { 1 };
    if full_text.len() < allowance {
        execution::write_output(std::io::stderr().lock(), full_text).map_err(|_| 2)?;
        return Err(exit_code);
    }
    let truncated = format!("error: diagnostic truncated at {line}:{column}");
    if truncated.len() < allowance {
        execution::write_output(std::io::stderr().lock(), &truncated).map_err(|_| 2)?;
        return Err(exit_code);
    }
    let emergency = if is_host {
        "error: detected host/tool failure [diagnostic truncated: rendering allowance exhausted]"
    } else {
        "error: diagnostic rendering allowance exhausted [truncated]"
    };
    execution::write_output(std::io::stderr().lock(), emergency).map_err(|_| 2)?;
    Err(exit_code)
}

fn derive_default_build_output(
    input_path: &str,
    mode: execution::NativeOutputMode,
) -> Result<PathBuf, i32> {
    let Some(stem) = Path::new(input_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
    else {
        eprintln!("error: unable to derive output filename; specify -o <output>");
        return Err(2);
    };
    Ok(match mode {
        execution::NativeOutputMode::EmitLlvmIr => PathBuf::from(format!("{stem}.ll")),
        execution::NativeOutputMode::EmitC17 => PathBuf::from(format!("{stem}.c")),
        execution::NativeOutputMode::Executable(_) => PathBuf::from(stem),
    })
}

fn paths_collide(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    if let (Ok(ca), Ok(cb)) = (fs::canonicalize(a), fs::canonicalize(b)) {
        return ca == cb;
    }
    false
}

// These controls are CLI policy only; semantic preparation never parses them.
fn lint_option(
    flag: &str,
    value: &str,
    settings: &mut lint_reporting::Settings,
    level_seen: &mut bool,
    capacity_seen: &mut bool,
) -> Result<bool, i32> {
    use lint_reporting::Severity;
    if matches!(flag, "--allow" | "--warn" | "--deny") {
        if *level_seen || value != "commentless-source" {
            eprintln!("error: invalid or repeated commentless-source setting");
            return Err(2);
        }
        *level_seen = true;
        settings.severity = match flag {
            "--allow" => Severity::Allow,
            "--deny" => Severity::Deny,
            _ => Severity::Warn,
        };
        return Ok(true);
    }
    if flag == "--max-lint-report-bytes" {
        if *capacity_seen || value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
            eprintln!("error: invalid or repeated lint reporting ceiling");
            return Err(2);
        }
        let n = value
            .parse::<usize>()
            .ok()
            .filter(|n| *n > 0 && *n <= lint_reporting::MAX_REPORT_BYTES);
        let Some(n) = n else {
            eprintln!("error: invalid or overflowing lint reporting ceiling");
            return Err(2);
        };
        *capacity_seen = true;
        settings.report_bytes = n;
        return Ok(true);
    }
    Ok(false)
}

fn lint_gate(
    facts: &source_facts::SourceFacts,
    path: &str,
    settings: lint_reporting::Settings,
) -> Result<(), lint_reporting::Outcome> {
    let outcome = lint_reporting::report(facts, path, settings, std::io::stderr().lock());
    if outcome.exit_code().is_some() {
        Err(outcome)
    } else {
        Ok(())
    }
}

fn lint_status(outcome: lint_reporting::Outcome) -> i32 {
    outcome.exit_code().unwrap_or(2)
}

fn report_gated_error(
    artifact: &execution::CheckedExecutable,
    error: execution::GatedError<lint_reporting::Outcome>,
    allowance: usize,
) -> Result<(), i32> {
    match error {
        execution::GatedError::Gate(outcome) => Err(lint_status(outcome)),
        execution::GatedError::Primary(error) | execution::GatedError::Operation(error) => {
            run_reporting::execution_error(artifact, &error, allowance, std::io::stderr().lock())
        }
    }
}
