use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    process,
};

#[cfg(test)]
use bowfin_compiler::{ast, hir, lexer, parse_source_with_facts};
// Import RELEASE_CODENAME from the compiler library crate root so CLI identity,
// tests, and GitHub Actions workflows share one canonical codename definition.
use bowfin_compiler::{
    compile_source_with_facts,
    diagnostics::Diagnostic,
    execution,
    hash::format_sha3_256_hex,
    output_path::{sanitize_for_diagnostic, validate_portable_path_component, ValidatedOutputPath},
    source_facts, verify, FrontendError, RELEASE_CODENAME,
};
mod lint_reporting;
mod run_reporting;

// Compile-time target identity; argv[0] cannot select a different implementation.
const COMMAND: &str = env!("CARGO_BIN_NAME");

// Compile-time Cargo package version rendered dynamically alongside
// bowfin_compiler::RELEASE_CODENAME in --version, welcome, and --help headers
// so CLI identity never drifts from compiler/Cargo.toml or compiler/lib.rs.
const VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() {
    if let Err(code) = run() {
        process::exit(code);
    }
}

fn run() -> Result<(), i32> {
    let mut args = env::args().skip(1).peekable();

    // Running bowfin with zero arguments prints the friendly welcome overview to
    // stdout and exits 0 so first-time users receive immediate orientation.
    let Some(command) = args.next() else {
        return print_welcome();
    };

    // Handle global version flags cleanly on stdout while rejecting any
    // unexpected trailing arguments fail-closed on stderr with exit code 2.
    if command == "--version" || command == "-V" {
        if args.next().is_some() {
            eprintln!("error: too many arguments");
            return Err(2);
        }
        return write_stdout(&format!("Bowfin v{VERSION} ({RELEASE_CODENAME})\n"));
    }

    // Handle top-level help invocations (--help, -h, help) on stdout while
    // rejecting unexpected trailing arguments fail-closed with exit code 2.
    if command == "--help" || command == "-h" || command == "help" {
        if args.next().is_some() {
            eprintln!("error: too many arguments");
            return Err(2);
        }
        return print_full_help();
    }

    // Handle top-level trusted execution profile and sensor-demo fixture help
    // on stdout with exit code 0 while rejecting any unexpected trailing
    // arguments fail-closed on stderr with exit code 2.
    if command == "--help-profiles" {
        if args.next().is_some() {
            eprintln!("error: too many arguments");
            return Err(2);
        }
        return print_profiles_help();
    }

    // Support bowfin <command> --help and bowfin <command> -h across every
    // shipped subcommand, printing the complete CLI reference on stdout with
    // exit code 0 and rejecting extra trailing arguments with exit code 2.
    if matches!(
        command.as_str(),
        "check" | "verify" | "run" | "build" | "audit" | "tie"
    ) && matches!(args.peek().map(String::as_str), Some("--help" | "-h"))
    {
        let _ = args.next();
        if args.next().is_some() {
            eprintln!("error: too many arguments");
            return Err(2);
        }
        return print_full_help();
    }

    // Reject --help-profiles when mixed after a subcommand rather than
    // misinterpreting it as a subcommand flag or positional source path.
    if matches!(
        command.as_str(),
        "check" | "verify" | "run" | "build" | "audit" | "tie"
    ) && args.peek().map(String::as_str) == Some("--help-profiles")
    {
        eprintln!("error: unexpected arguments alongside --help-profiles");
        return Err(2);
    }

    if command == "run" || command == "audit" {
        return run_execution(args, command == "audit");
    }

    if command == "build" {
        return run_build(args);
    }

    if command == "tie" {
        return run_tie(args);
    }

    // Unknown top-level commands fail closed on stderr with exit code 2 and a
    // direct pointer to bowfin --help without printing the welcome banner.
    if command != "check" && command != "verify" {
        eprintln!(
            "error: unknown command '{}'",
            sanitize_for_diagnostic(&command)
        );
        eprintln!("run '{COMMAND} --help' for usage");
        return Err(2);
    }

    // Parse positional input path and CLI flags for check and verify in any
    // order so callers and CI scripts can pass strict proof enforcement either
    // before or after the source file path alongside commentless-source lint
    // controls. Duplicate strict-proof flags, strict-proof flags passed to
    // check, help flags mixed with other arguments, unknown flags, and extra
    // input paths fail closed with exit code 2.
    let mut path: Option<String> = None;
    let mut manifest_path: Option<String> = None;
    let mut require_proof = false;
    let mut lint = lint_reporting::Settings::default();
    let mut level_seen = false;
    let mut capacity_seen = false;
    while let Some(arg) = args.next() {
        if arg == "--help" || arg == "-h" || arg == "--help-profiles" {
            eprintln!("error: unexpected arguments alongside {arg}");
            return Err(2);
        }
        if arg == "--manifest" {
            if manifest_path.is_some() {
                eprintln!("error: duplicate --manifest option");
                return Err(2);
            }
            let Some(value) = args.next() else {
                eprintln!("error: missing --manifest path value");
                return Err(2);
            };
            if value.is_empty() || value.len() > 4096 {
                eprintln!("error: invalid --manifest path");
                return Err(2);
            }
            manifest_path = Some(value);
            continue;
        }
        if arg == "--require-proof" {
            if command != "verify" {
                eprintln!("error: --require-proof is supported only with '{COMMAND} verify'");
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
            eprintln!(
                "error: unexpected extra input path '{}'",
                sanitize_for_diagnostic(&arg)
            );
            print_usage();
            return Err(2);
        }
        path = Some(arg);
    }

    if manifest_path.is_some() && path.is_some() {
        eprintln!("error: cannot combine --manifest with an explicit .bow input path");
        return Err(2);
    }

    let path = if let Some(explicit_bow) = path {
        explicit_bow
    } else if let Some(explicit_manifest) = manifest_path {
        let explicit_manifest_path = Path::new(&explicit_manifest);
        require_manifest_toml_path(explicit_manifest_path, &format!("{COMMAND} {command}"))?;
        let loaded = bowfin_compiler::tie::load_and_verify_bowfin_project(explicit_manifest_path)
            .map_err(|msg| {
            eprintln!("error: {msg}");
            2
        })?;
        loaded.entry_path.to_string_lossy().into_owned()
    } else {
        match fs::symlink_metadata(bowfin_compiler::tie::BOWFIN_MANIFEST_FILENAME) {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                eprintln!("error: missing .bow input path");
                print_usage();
                return Err(2);
            }
            _ => {
                let loaded = bowfin_compiler::tie::load_and_verify_bowfin_project(Path::new(
                    bowfin_compiler::tie::BOWFIN_MANIFEST_FILENAME,
                ))
                .map_err(|msg| {
                    eprintln!("error: {msg}");
                    2
                })?;
                loaded.entry_path.to_string_lossy().into_owned()
            }
        }
    };
    require_bow_source_path(&path)?;

    let source = match fs::read_to_string(&path) {
        Ok(source) => source,
        Err(error) => {
            eprintln!("error: could not read '{path}': {error}");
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
                "error: --require-proof failed for '{path}': no verified function bodies were proven (function bodies proven: 0; ordinary functions are type-checked only, not statically proven)"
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

// Write a complete UTF-8 payload to locked stdout and flush the stream,
// converting broken-pipe or host output failures into exit code 2 rather than
// panicking with Rust's default exit status 101.
fn write_stdout(text: &str) -> Result<(), i32> {
    let mut stdout = std::io::stdout().lock();
    stdout
        .write_all(text.as_bytes())
        .and_then(|()| stdout.flush())
        .map_err(|_| 2)
}

// Render and write the concise no-arguments welcome banner to stdout, using the
// package version from Cargo metadata dynamically alongside the active release
// codename and a summary of all primary CLI commands.
fn print_welcome() -> Result<(), i32> {
    let banner = format!(
        "\
Bowfin v{VERSION} ({RELEASE_CODENAME})
Copyright (c) 2026 Greg M. Krsak
Licensed under Apache-2.0 WITH LLVM-exception
https://bowfin-lang.com/

Welcome! Systems programming you can reason about.

Usage: {COMMAND} <command> [arguments]

Commands:
  check    Type-check, ownership-check, and effect-check a .bow file
  verify   Verify contracts (use --require-proof to require >= 1 proof)
  run      Execute a .bow program in the reference interpreter
  build    Compile a .bow program (--experimental-native)
  audit    Inspect execution trace and custody audit output

Run '{COMMAND} --help' for all commands, options, and exit codes.\n"
    );
    write_stdout(&banner)
}

// Render and write the primary Bowfin CLI reference to stdout, covering every
// supported subcommand (normalized to lead with <file.bow>), global flag, lint
// control, native compilation switch, freestanding Cortex-M4F firmware option,
// bounded admission and execution budget override (sourced directly from live
// compiler defaults and maximums), exit code, and a concise pointer to
// --help-profiles for trusted execution profiles.
fn print_full_help() -> Result<(), i32> {
    use execution::{AdmissionLimits, CortexM4fMemoryMap, ExecutionLimits};

    let adm_def = AdmissionLimits::default();
    let adm_max = AdmissionLimits::MAX;
    let exec_def = ExecutionLimits::default();
    let exec_max = ExecutionLimits::MAX;
    let lint_def = lint_reporting::DEFAULT_REPORT_BYTES;
    let lint_max = lint_reporting::MAX_REPORT_BYTES;
    let cm4f_def = CortexM4fMemoryMap::DEFAULT;

    let reference = format!(
        "\
Bowfin v{VERSION} ({RELEASE_CODENAME})
Copyright (c) 2026 Greg M. Krsak
Licensed under Apache-2.0 WITH LLVM-exception
https://bowfin-lang.com/

Systems programming you can reason about.

Usage:
  {COMMAND}
  {COMMAND} check <file.bow> [options]
  {COMMAND} verify <file.bow> [--require-proof] [options]
  {COMMAND} run <file.bow> --function <name> [options]
  {COMMAND} audit <file.bow> --function <name> --profile sensor-demo [options]
  {COMMAND} build <file.bow> --function <name> --experimental-native (--backend <llvm|c> | --emit-llvm [<path>] | --emit-c [<path>]) [options]
  {COMMAND} tie pack <source-dir> -o <out.tie> [--chip-dir <dir>]
  {COMMAND} tie verify <file.tie>
  {COMMAND} --help | -h | help
  {COMMAND} <command> --help | -h
  {COMMAND} --help-profiles
  {COMMAND} --version | -V

Commands:
  check    Type-check, ownership-check, and effect-check a .bow file or bowfin.toml project
  verify   Verify contracts (use --require-proof to require >= 1 proof)
  run      Execute a .bow program in the reference interpreter
  build    Compile a .bow program (--experimental-native) or bowfin.toml project
  audit    Inspect execution trace and custody audit output
  tie      Package or verify an offline Target Interface Encapsulation (.tie) archive
  help     Print this complete CLI reference

Global Options:
  -h, --help                         Print this complete CLI reference and exit 0
  --help-profiles                    Print trusted execution profile and sensor-demo fixture options and exit 0
  -V, --version                      Print the Bowfin version and release codename and exit 0

check & verify Options:
  --manifest <path>                  Load bowfin.toml project manifest (auto-discovered in current directory)
  --require-proof                    (verify only) Require >= 1 proven verified function body
  --allow commentless-source         Suppress warnings for nonempty .bow files with no // comments
  --warn commentless-source          Warn on nonempty .bow files with no // comments (default)
  --deny commentless-source          Reject nonempty .bow files with no // comments (exit code 1)
  --max-lint-report-bytes <bytes>    Byte ceiling for commentless-source reports
                                     (default: {lint_def}, max: {lint_max})

run & audit Options:
  --function <name>                  Entry function identifier to execute or audit (required)
  (Run '{COMMAND} --help-profiles' for trusted execution profile and sensor-demo fixture options.)
  --max-steps <steps>                Interpreter execution step fuel
                                     (default: {}, max: {})
  --max-call-depth <frames>          Interpreter call-stack frame ceiling
                                     (default: {}, max: {})
  --max-expression-depth <depth>     Interpreter expression evaluation depth ceiling
                                     (default: {}, max: {})
  --max-working-storage <bytes>      Interpreter working-storage byte ceiling
                                     (default: {}, max: {})
  --max-trace-depth <frames>         Diagnostic execution trace frame ceiling
                                     (default: {}, max: {})
  --max-output-bytes <bytes>         Rendered result and diagnostic output byte ceiling
                                     (default: {}, max: {})
  --max-source-bytes <bytes>         Source input byte ceiling
                                     (default: {}, max: {})
  --max-tokens <count>               Lexer token count ceiling
                                     (default: {}, max: {})
  --max-identifier-bytes <bytes>     Identifier byte-length ceiling
                                     (default: {}, max: {})
  --max-frontend-work <units>        Frontend semantic work-unit ceiling
                                     (default: {}, max: {})
  --max-traversal-depth <depth>      AST and HIR traversal depth ceiling
                                     (default: {}, max: {})
  --max-alias-depth <depth>          Type and domain alias expansion depth ceiling
                                     (default: {}, max: {})
  --max-alias-work <units>           Alias expansion work-unit ceiling
                                     (default: {}, max: {})
  --max-admission-storage <bytes>    Frontend admission working-storage byte ceiling
                                     (default: {}, max: {})
  --max-diagnostic-storage <bytes>   Frontend diagnostic storage byte ceiling
                                     (default: {}, max: {})
  (Also accepts --allow, --warn, --deny commentless-source and --max-lint-report-bytes.)

build Options:
  --manifest <path>                  Load bowfin.toml project manifest (auto-discovered in current directory)
  --function <name>                  Entry function identifier to compile (required)
  --experimental-native              Enable experimental Stage N2B-2 native compilation (required)
  --target <triple>                  Select native target triple (x86_64-unknown-linux-gnu, x86_64-pc-windows-gnu, or thumbv7em-none-eabihf)
  --backend <llvm|c>                 Compile a native executable via llvm or c
  --emit-llvm [<path>]               Emit textual LLVM IR (.ll) without running host native tools
  --emit-c [<path>]                  Emit Restricted C17 source (.c) without running host tools
  -o, --output <path>                Output path (defaults to <stem>, <stem>.exe, <stem>.elf, <stem>.ll, or <stem>.c)
  --llc <path>                       Override LLVM llc-18 binary path (or set BOWFIN_LLC)
  --gcc <path>                       Override authentic GNU gcc binary path (or set BOWFIN_GCC)
  --flash-origin <addr>              Freestanding Cortex-M4F Flash base address in decimal or 0x hex
                                     (default: 0x{:08x})
  --flash-size <bytes>               Freestanding Cortex-M4F Flash capacity in bytes in decimal or 0x hex
                                     (default: {})
  --sram-origin <addr>               Freestanding Cortex-M4F SRAM base address in decimal or 0x hex
                                     (default: 0x{:08x})
  --sram-size <bytes>                Freestanding Cortex-M4F SRAM capacity in bytes in decimal or 0x hex
                                     (default: {})
  --bin-out <path>                   Emit audited freestanding Cortex-M4F flat binary (.bin)
  --uf2-out <path>                   Emit audited freestanding Cortex-M4F Microsoft UF2 image (.uf2)
  --uf2-family <id>                  Set non-zero 32-bit UF2 family ID in decimal or 0x hex (requires --uf2-out)
  --print-sha3                       Print NIST FIPS 202 SHA3-256 digests (<hex>  <path>) on stdout
  (Also accepts trusted profile options from '{COMMAND} --help-profiles', --max-source-bytes,
   --max-tokens, --max-identifier-bytes, --max-frontend-work, --max-traversal-depth,
   --max-alias-depth, --max-alias-work, --max-admission-storage, --max-diagnostic-storage,
   --max-output-bytes, --allow, --warn, --deny, and --max-lint-report-bytes.)

tie Options:
  -o, --output <out.tie>             Destination path for bowfin tie pack (.tie archive)
  --chip-dir <dir>                   Optional shared MCU silicon directory packaged under chip/

Exit Codes:
  0    Success (checks/proofs passed, program completed, or welcome/help/version printed)
  1    Compile, verification, admission/execution budget, native admission, trap, or lint failure
  2    CLI usage error, invalid option or limit, non-.bow path, I/O failure, or host tool error\n",
        exec_def.steps,
        exec_max.steps,
        exec_def.call_depth,
        exec_max.call_depth,
        exec_def.expression_depth,
        exec_max.expression_depth,
        exec_def.working_storage,
        exec_max.working_storage,
        exec_def.trace_depth,
        exec_max.trace_depth,
        exec_def.rendered_output,
        exec_max.rendered_output,
        adm_def.source_bytes,
        adm_max.source_bytes,
        adm_def.tokens,
        adm_max.tokens,
        adm_def.identifier_bytes,
        adm_max.identifier_bytes,
        adm_def.frontend_work,
        adm_max.frontend_work,
        adm_def.traversal_depth,
        adm_max.traversal_depth,
        adm_def.alias_depth,
        adm_max.alias_depth,
        adm_def.alias_work,
        adm_max.alias_work,
        adm_def.working_storage,
        adm_max.working_storage,
        adm_def.diagnostic_storage,
        adm_max.diagnostic_storage,
        cm4f_def.flash_origin,
        cm4f_def.flash_size,
        cm4f_def.sram_origin,
        cm4f_def.sram_size,
    );
    write_stdout(&reference)
}

// Render and write the dedicated trusted execution profile and sensor-demo
// fixture CLI reference to stdout. Keeping fixture fault-injection scenarios,
// capability grant sets, and Sensor handle ceilings under --help-profiles
// avoids cluttering the general-purpose top-level --help output while keeping
// every profile option documented in plain text with zero Markdown formatting.
fn print_profiles_help() -> Result<(), i32> {
    let reference = format!(
        "\
Bowfin v{VERSION} ({RELEASE_CODENAME})
Copyright (c) 2026 Greg M. Krsak
Licensed under Apache-2.0 WITH LLVM-exception
https://bowfin-lang.com/

Trusted execution profiles and sensor-demo fixture options.

Usage:
  {COMMAND} run <file.bow> --function <name> --profile sensor-demo [profile options]
  {COMMAND} audit <file.bow> --function <name> --profile sensor-demo [profile options]
  {COMMAND} build <file.bow> --function <name> --experimental-native (--backend <llvm|c> | --emit-llvm [<path>] | --emit-c [<path>]) --profile sensor-demo [profile options]

Trusted Profile & sensor-demo Fixture Options:
  --profile <name>                   Trusted execution profile (sensor-demo; required for audit
                                     and whenever --scenario, --grants, or --sensor-limit is used)
  --scenario <name>                  sensor-demo fixture scenario (default: sample):
                                     sample, no-sensor, open-io-failure, no-sample,
                                     read-io-failure, finish-io-failure,
                                     finish-partial-io-failure, warning, critical
  --grants <set>                     sensor-demo capability grant set (default: all):
                                     all, none, finish-release, open-finish-release,
                                     open-release, read-release, release
  --sensor-limit <count>             sensor-demo Sensor handle ceiling
                                     (default: 16, max: 1024)

Run '{COMMAND} --help' for general commands, options, budget ceilings, and exit codes.\n"
    );
    write_stdout(&reference)
}

// Print the check/verify usage synopsis on stderr when a check or verify
// invocation omits its .bow path or supplies unexpected positional paths.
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
            "error: unsupported source file extension for '{path}'; Bowfin source files must use the .bow extension"
        );
        return Err(2);
    }
    Ok(())
}

// Enforce that every explicit --manifest CLI path carries an exact lowercase
// .toml extension with a non-empty filename stem and no trailing directory
// separator before reading the filesystem, failing closed with exit code 2 and
// a sanitized diagnostic while still permitting multi-board .toml filenames
// such as feather.toml or matrix.toml.
fn require_manifest_toml_path(path: &Path, label: &str) -> Result<(), i32> {
    bowfin_compiler::tie::require_toml_manifest_extension(path, label).map_err(|msg| {
        eprintln!("error: {msg}");
        2
    })
}

// Parse an unsigned 32-bit integer CLI option value written either in pure
// ASCII decimal digits or with a 0x / 0X hexadecimal prefix, rejecting signs,
// whitespace, underscores, empty strings, and 32-bit overflows fail-closed.
fn parse_cli_u32(raw: &str) -> Option<u32> {
    if raw.is_empty() || raw.len() > 32 {
        return None;
    }
    if let Some(hex) = raw.strip_prefix("0x").or_else(|| raw.strip_prefix("0X")) {
        if hex.is_empty() || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        u32::from_str_radix(hex, 16).ok()
    } else {
        if !raw.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        raw.parse::<u32>().ok()
    }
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
        // Reject --help, -h, and --help-profiles when mixed after a positional
        // input path or other run/audit flags rather than misreporting them as
        // missing option values.
        if flag == "--help" || flag == "-h" || flag == "--help-profiles" {
            eprintln!("error: unexpected arguments alongside {flag}");
            return Err(2);
        }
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

fn run_tie(args: impl Iterator<Item = String>) -> Result<(), i32> {
    let mut args = args.peekable();
    let Some(action) = args.next() else {
        eprintln!(
            "usage: {COMMAND} tie <pack <source-dir> -o <out.tie> [--chip-dir <dir>] | verify <file.tie>>"
        );
        return Err(2);
    };
    if action == "--help" || action == "-h" || action == "--help-profiles" {
        eprintln!("error: unexpected arguments alongside {action}");
        return Err(2);
    }

    match action.as_str() {
        "pack" => {
            let mut source_dir: Option<PathBuf> = None;
            let mut chip_dir: Option<PathBuf> = None;
            let mut output_path: Option<PathBuf> = None;

            while let Some(arg) = args.next() {
                if arg == "--help" || arg == "-h" || arg == "--help-profiles" {
                    eprintln!("error: unexpected arguments alongside {arg}");
                    return Err(2);
                }
                if arg == "-o" || arg == "--output" {
                    if output_path.is_some() {
                        eprintln!("error: duplicate -o / --output option for '{COMMAND} tie pack'");
                        return Err(2);
                    }
                    let Some(val) = args.next() else {
                        eprintln!("error: missing output path after {arg}");
                        return Err(2);
                    };
                    output_path = Some(PathBuf::from(val));
                    continue;
                }
                if arg == "--chip-dir" {
                    if chip_dir.is_some() {
                        eprintln!("error: duplicate --chip-dir option for '{COMMAND} tie pack'");
                        return Err(2);
                    }
                    let Some(val) = args.next() else {
                        eprintln!("error: missing directory path after --chip-dir");
                        return Err(2);
                    };
                    if val.is_empty() || val.len() > 4096 {
                        eprintln!("error: invalid --chip-dir path for '{COMMAND} tie pack'");
                        return Err(2);
                    }
                    chip_dir = Some(PathBuf::from(val));
                    continue;
                }
                if arg.starts_with('-') {
                    eprintln!(
                        "error: unknown '{COMMAND} tie pack' option '{}'",
                        sanitize_for_diagnostic(&arg)
                    );
                    return Err(2);
                }
                if source_dir.is_some() {
                    eprintln!(
                        "error: unexpected extra positional argument '{}' for '{COMMAND} tie pack'",
                        sanitize_for_diagnostic(&arg)
                    );
                    return Err(2);
                }
                if arg.is_empty() || arg.len() > 4096 {
                    eprintln!("error: invalid source directory path for '{COMMAND} tie pack'");
                    return Err(2);
                }
                source_dir = Some(PathBuf::from(arg));
            }

            let Some(src_dir) = source_dir else {
                eprintln!(
                    "error: missing <source-dir> for '{COMMAND} tie pack'
usage: {COMMAND} tie pack <source-dir> -o <out.tie> [--chip-dir <dir>]"
                );
                return Err(2);
            };
            let Some(out_path) = output_path else {
                eprintln!(
                    "error: '{COMMAND} tie pack' requires -o <out.tie>
usage: {COMMAND} tie pack <source-dir> -o <out.tie> [--chip-dir <dir>]"
                );
                return Err(2);
            };

            let validated_out =
                ValidatedOutputPath::new(&out_path, "bowfin tie pack").map_err(|msg| {
                    eprintln!("error: {msg}");
                    2
                })?;
            let verified = bowfin_compiler::tie::pack_board_tie_directory(
                &src_dir,
                chip_dir.as_deref(),
                validated_out.as_path(),
            )
            .map_err(|msg| {
                eprintln!("error: {msg}");
                2
            })?;
            write_stdout(&format!(
                "{}  {}
",
                verified.sha3_256_hex(),
                out_path.display()
            ))
        }
        "verify" => {
            let mut tie_file: Option<PathBuf> = None;
            for arg in args {
                if arg == "--help" || arg == "-h" || arg == "--help-profiles" {
                    eprintln!("error: unexpected arguments alongside {arg}");
                    return Err(2);
                }
                if arg.starts_with('-') {
                    eprintln!(
                        "error: unknown '{COMMAND} tie verify' option '{}'",
                        sanitize_for_diagnostic(&arg)
                    );
                    return Err(2);
                }
                if tie_file.is_some() {
                    eprintln!(
                        "error: unexpected extra argument '{}' for '{COMMAND} tie verify'",
                        sanitize_for_diagnostic(&arg)
                    );
                    return Err(2);
                }
                if arg.is_empty() || arg.len() > 4096 {
                    eprintln!("error: invalid .tie path for '{COMMAND} tie verify'");
                    return Err(2);
                }
                tie_file = Some(PathBuf::from(arg));
            }

            let Some(target_tie) = tie_file else {
                eprintln!(
                    "error: missing <file.tie> for '{COMMAND} tie verify'
usage: {COMMAND} tie verify <file.tie>"
                );
                return Err(2);
            };

            let verified =
                bowfin_compiler::tie::verify_board_tie_file(&target_tie).map_err(|msg| {
                    eprintln!("error: {msg}");
                    2
                })?;
            write_stdout(&format!(
                "{}  {}
",
                verified.sha3_256_hex(),
                target_tie.display()
            ))
        }
        other => {
            eprintln!(
                "error: unknown tie subcommand '{}' (expected 'pack' or 'verify')",
                sanitize_for_diagnostic(other)
            );
            Err(2)
        }
    }
}

fn run_build(args: impl Iterator<Item = String>) -> Result<(), i32> {
    use execution::{
        admit_native_build_for_target, AdmissionLimits, CortexM4fFirmwareOptions,
        CortexM4fMemoryBudgets, CortexM4fMemoryMap, NativeBackend, NativeBuildError,
        NativeBuildRequest, NativeOutputMode, NativeRejectionDiagnostic, NativeTarget,
        TargetEnvironment,
    };

    let mut args = args.peekable();
    if args.peek().is_none()
        && matches!(
            fs::symlink_metadata(bowfin_compiler::tie::BOWFIN_MANIFEST_FILENAME),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound
        )
    {
        eprintln!(
            "usage: {COMMAND} build <file.bow> --function <name> --experimental-native (--backend <llvm|c> | --emit-llvm | --emit-c) [-o <output>]"
        );
        return Err(2);
    }

    let positional_path: Option<String> = match args.peek() {
        Some(first) if !first.starts_with('-') => args.next(),
        _ => None,
    };

    let mut admission = AdmissionLimits::default();
    let mut manifest_path: Option<PathBuf> = None;
    let mut entry = None;
    let mut experimental_native = false;
    let mut requested_target: Option<NativeTarget> = None;
    let mut backend = None;
    let mut emit_llvm = false;
    let mut emit_c = false;
    let mut inline_output: Option<PathBuf> = None;
    let mut explicit_output: Option<PathBuf> = None;
    let mut llc_override: Option<PathBuf> = None;
    let mut gcc_override: Option<PathBuf> = None;
    let mut flash_origin_override: Option<u32> = None;
    let mut flash_size_override: Option<u32> = None;
    let mut sram_origin_override: Option<u32> = None;
    let mut sram_size_override: Option<u32> = None;
    let mut bin_output: Option<PathBuf> = None;
    let mut uf2_output: Option<PathBuf> = None;
    let mut uf2_family: Option<u32> = None;
    let mut print_sha3 = false;
    let mut profile = None;
    let mut scenario = None;
    let mut grants = None;
    let mut sensor_limit = None;
    let mut lint = lint_reporting::Settings::default();
    let mut level_seen = false;
    let mut capacity_seen = false;
    let mut flags = std::collections::BTreeSet::new();

    // Permit up to 64 distinct build option clauses so full profile, lint,
    // admission-budget, toolchain-override, Cortex-M4F memory-map, and
    // firmware packaging invocations never crowd out valid CLI arguments.
    for _ in 0..64 {
        let Some(flag) = args.next() else {
            break;
        };
        // Reject --help, -h, and --help-profiles when mixed after a positional
        // input path or other build flags rather than misreporting them as
        // missing option values.
        if flag == "--help" || flag == "-h" || flag == "--help-profiles" {
            eprintln!("error: unexpected arguments alongside {flag}");
            return Err(2);
        }
        if !flag.starts_with('-') {
            if manifest_path.is_some() {
                eprintln!("error: cannot combine --manifest with an explicit .bow input path");
            } else {
                eprintln!(
                    "error: unexpected positional build argument '{}'",
                    sanitize_for_diagnostic(&flag)
                );
            }
            return Err(2);
        }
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

        if flag == "--print-sha3" {
            print_sha3 = true;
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
                    if inline_output.is_some() {
                        eprintln!("error: duplicate build output path");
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
            "--manifest" => {
                if value.is_empty() || value.len() > 4096 {
                    eprintln!("error: invalid --manifest path");
                    return Err(2);
                }
                manifest_path = Some(PathBuf::from(value));
                continue;
            }
            "--function" => {
                if value.is_empty() || value.len() > AdmissionLimits::MAX.identifier_bytes {
                    eprintln!("error: selected function name exceeds supported maximum");
                    return Err(2);
                }
                entry = Some(value);
                continue;
            }
            "--target" => {
                let Some(parsed_target) = NativeTarget::from_triple(&value) else {
                    eprintln!(
                        "error: unsupported native target (expected x86_64-unknown-linux-gnu, x86_64-pc-windows-gnu, or thumbv7em-none-eabihf)"
                    );
                    return Err(2);
                };
                requested_target = Some(parsed_target);
                continue;
            }
            "--backend" => {
                backend = match value.as_str() {
                    "llvm" => Some(NativeBackend::Llvm),
                    "c" => Some(NativeBackend::C),
                    _ => {
                        eprintln!("error: unknown native backend (expected llvm or c)");
                        return Err(2);
                    }
                };
                continue;
            }
            "-o" | "--output" => {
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
            "--flash-origin" => {
                let Some(parsed) = parse_cli_u32(&value) else {
                    eprintln!("error: invalid or overflowing --flash-origin address");
                    return Err(2);
                };
                flash_origin_override = Some(parsed);
                continue;
            }
            "--flash-size" => {
                let Some(parsed) = parse_cli_u32(&value) else {
                    eprintln!("error: invalid or overflowing --flash-size byte length");
                    return Err(2);
                };
                flash_size_override = Some(parsed);
                continue;
            }
            "--sram-origin" => {
                let Some(parsed) = parse_cli_u32(&value) else {
                    eprintln!("error: invalid or overflowing --sram-origin address");
                    return Err(2);
                };
                sram_origin_override = Some(parsed);
                continue;
            }
            "--sram-size" => {
                let Some(parsed) = parse_cli_u32(&value) else {
                    eprintln!("error: invalid or overflowing --sram-size byte length");
                    return Err(2);
                };
                sram_size_override = Some(parsed);
                continue;
            }
            "--bin-out" => {
                bin_output = Some(PathBuf::from(value));
                continue;
            }
            "--uf2-out" => {
                uf2_output = Some(PathBuf::from(value));
                continue;
            }
            "--uf2-family" => {
                let Some(parsed) = parse_cli_u32(&value).filter(|&id| id != 0) else {
                    eprintln!(
                        "error: invalid --uf2-family ID (expected non-zero 32-bit decimal or 0x hex value)"
                    );
                    return Err(2);
                };
                uf2_family = Some(parsed);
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
    if positional_path.is_some() && manifest_path.is_some() {
        eprintln!("error: cannot combine --manifest with an explicit .bow input path");
        return Err(2);
    }

    let loaded_project = if positional_path.is_some() {
        None
    } else if let Some(explicit_manifest) = &manifest_path {
        require_manifest_toml_path(explicit_manifest, &format!("{COMMAND} build"))?;
        Some(
            bowfin_compiler::tie::load_and_verify_bowfin_project(explicit_manifest).map_err(
                |msg| {
                    eprintln!("error: {msg}");
                    2
                },
            )?,
        )
    } else {
        match fs::symlink_metadata(bowfin_compiler::tie::BOWFIN_MANIFEST_FILENAME) {
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                eprintln!(
                    "usage: {COMMAND} build <file.bow> --function <name> --experimental-native (--backend <llvm|c> | --emit-llvm | --emit-c) [-o <output>]"
                );
                return Err(2);
            }
            _ => Some(
                bowfin_compiler::tie::load_and_verify_bowfin_project(Path::new(
                    bowfin_compiler::tie::BOWFIN_MANIFEST_FILENAME,
                ))
                .map_err(|msg| {
                    eprintln!("error: {msg}");
                    2
                })?,
            ),
        }
    };

    let path = match (&positional_path, &loaded_project) {
        (Some(explicit_bow), None) => explicit_bow.clone(),
        (None, Some(proj)) => proj.entry_path.to_string_lossy().into_owned(),
        _ => unreachable!("resolved either explicit .bow path or bowfin.toml project"),
    };

    if loaded_project.is_none() && !experimental_native {
        eprintln!(
            "error: native compilation is experimental in Stage N2B-2; pass --experimental-native (or use '{COMMAND} run' for interpreter execution)"
        );
        return Err(2);
    }

    let entry = match (entry, &loaded_project) {
        (Some(cli_fn), _) => cli_fn,
        (None, Some(proj)) => proj
            .manifest
            .project
            .function
            .clone()
            .unwrap_or_else(|| "main".to_owned()),
        (None, None) => {
            eprintln!("error: build requires --function <name>");
            return Err(2);
        }
    };

    if emit_llvm && emit_c {
        eprintln!("error: --emit-llvm and --emit-c cannot be combined");
        return Err(2);
    }

    let effective_backend = match (backend, &loaded_project) {
        (Some(cli_b), _) => Some(cli_b),
        (None, Some(proj)) if !emit_llvm && !emit_c => Some(
            proj.manifest
                .target
                .as_ref()
                .and_then(|t| t.backend)
                .unwrap_or(NativeBackend::Llvm),
        ),
        (None, _) => None,
    };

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
    } else if let Some(b) = effective_backend {
        NativeOutputMode::Executable(b)
    } else {
        eprintln!("error: build requires --backend <llvm|c>, --emit-llvm, or --emit-c");
        return Err(2);
    };

    if inline_output.is_some() && explicit_output.is_some() {
        eprintln!("error: output path specified more than once");
        return Err(2);
    }

    if let Some(proj) = &loaded_project {
        if let Some(target_spec) = &proj.manifest.target {
            if let Some(cli_target) = requested_target {
                if cli_target != target_spec.triple {
                    eprintln!(
                        "error: --target '{}' conflicts with bowfin.toml [target].triple '{}'",
                        cli_target.triple(),
                        target_spec.triple.triple()
                    );
                    return Err(2);
                }
            }
            requested_target = Some(target_spec.triple);
        }
    }

    let host_target = NativeTarget::host();
    let selected_target = match requested_target.or(host_target) {
        Some(target) => target,
        None => {
            eprintln!(
                "error: current host platform has no default native target; pass --target <x86_64-unknown-linux-gnu|x86_64-pc-windows-gnu|thumbv7em-none-eabihf> with --emit-llvm or --emit-c"
            );
            return Err(2);
        }
    };

    // Reject freestanding Cortex-M4F memory-map and .bin/.uf2 firmware flags
    // fail-closed (exit code 2) whenever the target is not thumbv7em-none-eabihf
    // or the output mode is offline textual emission rather than native linking.
    let has_manual_map_or_family_cli_flag = flash_origin_override.is_some()
        || flash_size_override.is_some()
        || sram_origin_override.is_some()
        || sram_size_override.is_some()
        || uf2_family.is_some();
    let has_firmware_cli_flag =
        has_manual_map_or_family_cli_flag || bin_output.is_some() || uf2_output.is_some();
    if has_firmware_cli_flag {
        if selected_target != NativeTarget::Thumbv7emNoneEabihf {
            eprintln!(
                "error: Cortex-M4F memory-map and .bin/.uf2 firmware options require --target thumbv7em-none-eabihf (found {})",
                selected_target.triple()
            );
            return Err(2);
        }
        if !matches!(mode, NativeOutputMode::Executable(_)) {
            eprintln!(
                "error: Cortex-M4F memory-map and .bin/.uf2 firmware options require --backend <llvm|c> executable linking (not --emit-llvm or --emit-c)"
            );
            return Err(2);
        }
    }

    let mut memory_budgets = CortexM4fMemoryBudgets::default();
    let memory_map = if let Some(verified_tie) = loaded_project
        .as_ref()
        .and_then(|p| p.verified_tie.as_ref())
    {
        if has_manual_map_or_family_cli_flag {
            eprintln!(
                "error: manual Cortex-M4F memory-map and --uf2-family CLI overrides cannot be combined with a pinned Board Tie (.tie) in bowfin.toml"
            );
            return Err(2);
        }
        let proj = loaded_project.as_ref().unwrap();
        // Zero-flag executable builds driven by a pinned Board Tie automatically
        // emit <project>.elf and <project>.bin, and automatically emit
        // <project>.uf2 only when the Board Tie declares a UF2 bootloader family
        // ID (uf2_family). SWD/JTAG-only Board Ties omit uf2_family and do not
        // emit unrequested family-less .uf2 images unless --uf2-out is explicit.
        if matches!(mode, NativeOutputMode::Executable(_))
            && inline_output.is_none()
            && explicit_output.is_none()
            && bin_output.is_none()
            && uf2_output.is_none()
        {
            let stem = &proj.manifest.project.name;
            bin_output = Some(proj.project_root.join(format!("{stem}.bin")));
            if verified_tie.manifest.memory.uf2_family.is_some() {
                uf2_output = Some(proj.project_root.join(format!("{stem}.uf2")));
            }
        }
        if matches!(mode, NativeOutputMode::Executable(_)) {
            if uf2_output.is_some() {
                uf2_family = verified_tie.manifest.memory.uf2_family;
            }
            memory_budgets = CortexM4fMemoryBudgets {
                max_flash_bytes: verified_tie.manifest.memory.max_flash_bytes,
                max_sram_bytes: verified_tie.manifest.memory.max_sram_bytes,
            };
            verified_tie.manifest.memory.memory_map
        } else {
            CortexM4fMemoryMap::DEFAULT
        }
    } else {
        if uf2_family.is_some() && uf2_output.is_none() {
            eprintln!("error: --uf2-family requires --uf2-out <path>");
            return Err(2);
        }
        CortexM4fMemoryMap {
            flash_origin: flash_origin_override.unwrap_or(CortexM4fMemoryMap::DEFAULT.flash_origin),
            flash_size: flash_size_override.unwrap_or(CortexM4fMemoryMap::DEFAULT.flash_size),
            sram_origin: sram_origin_override.unwrap_or(CortexM4fMemoryMap::DEFAULT.sram_origin),
            sram_size: sram_size_override.unwrap_or(CortexM4fMemoryMap::DEFAULT.sram_size),
        }
    };

    if selected_target == NativeTarget::Thumbv7emNoneEabihf
        && matches!(mode, NativeOutputMode::Executable(_))
    {
        if let Err(reason) = memory_map.validate() {
            eprintln!("error: {reason}");
            return Err(2);
        }
        if uf2_output.is_some() && (memory_map.flash_origin & 0xFF) != 0 {
            eprintln!(
                "error: --uf2-out requires a 256-byte-aligned --flash-origin (found 0x{:08x})",
                memory_map.flash_origin
            );
            return Err(2);
        }
        if uf2_output.is_some() && memory_map.flash_size < 256 {
            eprintln!(
                "error: --uf2-out requires a Flash region of at least 256 bytes (found {} bytes)",
                memory_map.flash_size
            );
            return Err(2);
        }
    }

    if admission.validate().is_err() {
        eprintln!("error: configured build limit is zero or exceeds supported maximum");
        return Err(2);
    }
    let selection =
        parse_profile_selection(profile, scenario, grants, sensor_limit, &entry, false)?;
    require_bow_source_path(&path)?;

    // Route primary, --bin-out, and --uf2-out output paths (both explicit and
    // stem-derived) through ValidatedOutputPath before checking cross-host
    // linking support, opening source files, or invoking external toolchains.
    let raw_output_path = match inline_output.or(explicit_output) {
        Some(p) => p,
        None => {
            if let Some(proj) = &loaded_project {
                let derived = derive_default_build_output(
                    &proj.manifest.project.name,
                    mode,
                    selected_target,
                )?;
                proj.project_root.join(derived)
            } else {
                derive_default_build_output(&path, mode, selected_target)?
            }
        }
    };
    let validated_output =
        ValidatedOutputPath::new(&raw_output_path, "bowfin build").map_err(|msg| {
            eprintln!("error: {msg}");
            2
        })?;
    let validated_bin_output = match bin_output {
        Some(p) => Some(
            ValidatedOutputPath::new(&p, "bowfin build --bin-out").map_err(|msg| {
                eprintln!("error: {msg}");
                2
            })?,
        ),
        None => None,
    };
    let validated_uf2_output = match uf2_output {
        Some(p) => Some(
            ValidatedOutputPath::new(&p, "bowfin build --uf2-out").map_err(|msg| {
                eprintln!("error: {msg}");
                2
            })?,
        ),
        None => None,
    };
    let output_path = validated_output.into_path_buf();
    let bin_output = validated_bin_output.map(ValidatedOutputPath::into_path_buf);
    let uf2_output = validated_uf2_output.map(ValidatedOutputPath::into_path_buf);

    let src_path_ref = Path::new(&path);
    if paths_collide(src_path_ref, &output_path) {
        eprintln!("error: output path collides with input source path");
        return Err(2);
    }
    if let Some(proj) = &loaded_project {
        let mut protected_inputs: Vec<PathBuf> = vec![proj.manifest_path.clone()];
        if let Some(binding) = proj
            .manifest
            .target
            .as_ref()
            .and_then(|t| t.tie_binding.as_ref())
        {
            protected_inputs.push(proj.project_root.join(&binding.tie_path));
        }
        for protected in &protected_inputs {
            if paths_collide(protected, &output_path)
                || bin_output
                    .as_deref()
                    .is_some_and(|bp| paths_collide(protected, bp))
                || uf2_output
                    .as_deref()
                    .is_some_and(|up| paths_collide(protected, up))
            {
                eprintln!(
                    "error: build output path collides with project manifest or Board Tie archive '{}'",
                    sanitize_for_diagnostic(&protected.to_string_lossy())
                );
                return Err(2);
            }
        }
    }
    if let Some(bin_p) = &bin_output {
        if paths_collide(src_path_ref, bin_p) || paths_collide(&output_path, bin_p) {
            eprintln!("error: --bin-out path collides with source or primary output path");
            return Err(2);
        }
    }
    if let Some(uf2_p) = &uf2_output {
        if paths_collide(src_path_ref, uf2_p) || paths_collide(&output_path, uf2_p) {
            eprintln!("error: --uf2-out path collides with source or primary output path");
            return Err(2);
        }
    }
    if let (Some(bin_p), Some(uf2_p)) = (&bin_output, &uf2_output) {
        if paths_collide(bin_p, uf2_p) {
            eprintln!("error: --bin-out path collides with --uf2-out path");
            return Err(2);
        }
    }

    // Freestanding bare-metal targets (such as thumbv7em-none-eabihf) permit
    // cross-compiling and cross-linking standalone .elf executables from any
    // host OS via llc-18 and arm-none-eabi-gcc while always rejecting
    // dynamic shared-object output fail-closed. Hosted OS targets continue to
    // require a matching host platform for executable and shared-object linking.
    if matches!(
        mode,
        NativeOutputMode::Executable(_) | NativeOutputMode::SharedObject(_)
    ) {
        if selected_target.environment() == TargetEnvironment::Freestanding {
            if matches!(mode, NativeOutputMode::SharedObject(_)) {
                eprintln!(
                    "error: shared-object linking is not supported on freestanding target {}; pass --backend <llvm|c> for a freestanding ELF executable or --emit-llvm / --emit-c for offline emission",
                    selected_target.triple()
                );
                return Err(2);
            }
        } else if host_target != Some(selected_target) {
            match host_target {
                Some(host) => eprintln!(
                    "error: cross-target native executable linking from host {} to target {} is not supported in Stage N2B-2; pass --emit-llvm or --emit-c for offline cross-target emission",
                    host.triple(),
                    selected_target.triple()
                ),
                None => eprintln!(
                    "error: native executable linking for target {} requires a matching {} host; pass --emit-llvm or --emit-c for offline cross-target emission",
                    selected_target.triple(),
                    selected_target.triple()
                ),
            }
            return Err(2);
        }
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
            "error: Stage N2B-2 native admission rejected '{path}' (entry '{entry}'): {} at {}:{}",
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
                            "\n  site: fn '{fn_name}' at {}:{}: {}",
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
            // accurately describing Stage N2B-2 native compilation support.
            if diag.involves_stage_n2b {
                msg.push_str(&format!(
                    "\nhelp: Stage N2B-2 (--experimental-native) supports ordinary functions, explicit effects, and the sensor-demo linear Sensor profile; use '{COMMAND} run {path} --function {entry}' to execute unsupported resource or profile constructs in the reference interpreter"
                ));
            } else {
                msg.push_str(&format!(
                    "\nhelp: Stage N2B-2 (--experimental-native) compiles ordinary functions within the 4096-byte BowfinAbiV2 value ceiling; use '{COMMAND} run {path} --function {entry}' to execute in the reference interpreter"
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

    let session = match admit_native_build_for_target(&artifact, &entry, selected_target) {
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
    let firmware = CortexM4fFirmwareOptions {
        memory_map,
        bin_output_path: bin_output,
        uf2_output_path: uf2_output,
        uf2_family_id: uf2_family,
    };
    match session.finish_with_firmware_and_budgets(&request, &firmware, memory_budgets) {
        Ok(summary) => {
            if print_sha3 {
                let mut report = format!(
                    "{}  {}\n",
                    format_sha3_256_hex(&summary.primary_sha3_256),
                    summary.primary_output_path.display()
                );
                if let (Some(bin_path), Some(bin_digest)) =
                    (&summary.bin_output_path, &summary.bin_sha3_256)
                {
                    report.push_str(&format!(
                        "{}  {}\n",
                        format_sha3_256_hex(bin_digest),
                        bin_path.display()
                    ));
                }
                if let (Some(uf2_path), Some(uf2_digest)) =
                    (&summary.uf2_output_path, &summary.uf2_sha3_256)
                {
                    report.push_str(&format!(
                        "{}  {}\n",
                        format_sha3_256_hex(uf2_digest),
                        uf2_path.display()
                    ));
                }
                write_stdout(&report)?;
            }
            Ok(())
        }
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

// Derive the default output filename in the current working directory from the
// input .bow file stem, requested NativeOutputMode, and closed NativeTarget
// when -o / --output is omitted (producing <stem>.ll, <stem>.c, <stem> vs
// <stem>.exe vs <stem>.elf for executables, and lib<stem>.so vs <stem>.dll for
// hosted shared objects).
//
// Performs strictly lexical portable-component validation on both the extracted
// stem and the formatted filename without probing the caller's current working
// directory on disk ([F-268-01]). Filesystem destination validation via
// ValidatedOutputPath::new runs in run_build only after joining onto
// proj.project_root for bowfin.toml project builds so out-of-directory
// invocations (bowfin build --manifest <dir>/bowfin.toml where <dir> matches
// [project].name) inspect <dir>/<derived> rather than directory <dir> in CWD.
fn derive_default_build_output(
    input_path: &str,
    mode: execution::NativeOutputMode,
    target: execution::NativeTarget,
) -> Result<PathBuf, i32> {
    let Some(stem) = Path::new(input_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
    else {
        eprintln!("error: unable to derive output filename; specify -o <output>");
        return Err(2);
    };
    if let Err(msg) = validate_portable_path_component(stem, "bowfin build") {
        eprintln!("error: {msg}");
        return Err(2);
    }
    let derived_name = match mode {
        execution::NativeOutputMode::EmitLlvmIr => format!("{stem}.ll"),
        execution::NativeOutputMode::EmitC17 => format!("{stem}.c"),
        execution::NativeOutputMode::Executable(_) => {
            format!("{stem}{}", target.executable_suffix())
        }
        // Derive a target-conventional shared-library filename on hosted targets,
        // and fail closed on freestanding bare-metal targets with no dynamic loader.
        execution::NativeOutputMode::SharedObject(_) => {
            if target.environment() == execution::TargetEnvironment::Freestanding {
                eprintln!(
                    "error: shared-object output is not supported on freestanding target {}",
                    target.triple()
                );
                return Err(2);
            }
            format!(
                "{}{stem}{}",
                target.shared_library_prefix(),
                target.shared_library_suffix()
            )
        }
    };
    if let Err(msg) = validate_portable_path_component(&derived_name, "bowfin build") {
        eprintln!("error: {msg}");
        return Err(2);
    }
    Ok(PathBuf::from(derived_name))
}

fn paths_collide(a: &Path, b: &Path) -> bool {
    execution::paths_collide_normalized(a, b)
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

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use bowfin_compiler::execution::{NativeBackend, NativeOutputMode, NativeTarget};

    use super::{derive_default_build_output, parse_cli_u32};

    // Verify default native build output filename derivation across Linux ELF,
    // Windows PE-COFF, and freestanding Cortex-M4F targets alongside strict
    // decimal and 0x hexadecimal CLI 32-bit unsigned integer parsing.
    #[test]
    fn derive_default_build_output_formats_target_executables_and_shared_objects() {
        let linux = NativeTarget::X86_64UnknownLinuxGnu;
        let win64 = NativeTarget::X86_64PcWindowsGnu;

        assert_eq!(
            derive_default_build_output(
                "examples/sentinel.bow",
                NativeOutputMode::EmitLlvmIr,
                win64
            ),
            Ok(PathBuf::from("sentinel.ll"))
        );
        assert_eq!(
            derive_default_build_output("examples/sentinel.bow", NativeOutputMode::EmitC17, win64),
            Ok(PathBuf::from("sentinel.c"))
        );
        assert_eq!(
            derive_default_build_output(
                "examples/sentinel.bow",
                NativeOutputMode::Executable(NativeBackend::Llvm),
                linux
            ),
            Ok(PathBuf::from("sentinel"))
        );
        assert_eq!(
            derive_default_build_output(
                "examples/sentinel.bow",
                NativeOutputMode::Executable(NativeBackend::Llvm),
                win64
            ),
            Ok(PathBuf::from("sentinel.exe"))
        );
        assert_eq!(
            derive_default_build_output(
                "examples/sentinel.bow",
                NativeOutputMode::SharedObject(NativeBackend::Llvm),
                linux
            ),
            Ok(PathBuf::from("libsentinel.so"))
        );
        assert_eq!(
            derive_default_build_output(
                "examples/sentinel.bow",
                NativeOutputMode::SharedObject(NativeBackend::C),
                win64
            ),
            Ok(PathBuf::from("sentinel.dll"))
        );
        let cm4f = NativeTarget::Thumbv7emNoneEabihf;
        assert_eq!(
            derive_default_build_output(
                "examples/sentinel.bow",
                NativeOutputMode::EmitLlvmIr,
                cm4f
            ),
            Ok(PathBuf::from("sentinel.ll"))
        );
        assert_eq!(
            derive_default_build_output("examples/sentinel.bow", NativeOutputMode::EmitC17, cm4f),
            Ok(PathBuf::from("sentinel.c"))
        );
        assert_eq!(
            derive_default_build_output(
                "examples/sentinel.bow",
                NativeOutputMode::Executable(NativeBackend::Llvm),
                cm4f
            ),
            Ok(PathBuf::from("sentinel.elf"))
        );
        assert_eq!(
            derive_default_build_output(
                "examples/sentinel.bow",
                NativeOutputMode::SharedObject(NativeBackend::Llvm),
                cm4f
            ),
            Err(2)
        );
        assert_eq!(
            derive_default_build_output("", NativeOutputMode::EmitC17, win64),
            Err(2)
        );

        assert_eq!(parse_cli_u32("0"), Some(0));
        assert_eq!(parse_cli_u32("507904"), Some(507_904));
        assert_eq!(parse_cli_u32("0x00004000"), Some(0x0000_4000));
        assert_eq!(parse_cli_u32("0X55114460"), Some(0x5511_4460));
        assert_eq!(parse_cli_u32("0xFFFFFFFF"), Some(u32::MAX));
        assert_eq!(parse_cli_u32(""), None);
        assert_eq!(parse_cli_u32("0x"), None);
        assert_eq!(parse_cli_u32("+16"), None);
        assert_eq!(parse_cli_u32("-1"), None);
        assert_eq!(parse_cli_u32("0x1_0000_0000"), None);
        assert_eq!(parse_cli_u32("4294967296"), None);
        assert_eq!(parse_cli_u32("0x100000000"), None);
    }

    // Verify [F-265-01] CLI paths_collide detects equivalent non-existent
    // ./, .., and symlinked-parent output path aliases on clean builds.
    #[test]
    fn f265_01_cli_paths_collide_normalizes_nonexistent_relative_and_symlink_aliases() {
        use std::path::Path;
        use std::sync::atomic::{AtomicU64, Ordering};

        use super::paths_collide;

        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "bowfin-main-f265-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(dir.join("sub")).unwrap();

        assert!(paths_collide(Path::new("fw.elf"), Path::new("./fw.elf")));
        assert!(paths_collide(
            Path::new("sub/../fw.elf"),
            Path::new("./fw.elf")
        ));
        assert!(paths_collide(
            &dir.join("fw.bin"),
            &dir.join("sub").join("..").join("fw.bin")
        ));
        assert!(!paths_collide(&dir.join("fw.elf"), &dir.join("fw.bin")));

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let real_dir = dir.join("real_d");
            let link_dir = dir.join("link_d");
            std::fs::create_dir(&real_dir).unwrap();
            symlink(&real_dir, &link_dir).unwrap();
            assert!(paths_collide(
                &real_dir.join("fw.uf2"),
                &link_dir.join("fw.uf2")
            ));
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    // Verify Issue #267 default stem-derived output path validation rejects
    // reserved DOS device stems, trailing spaces/dots, invalid Win32 characters,
    // and control characters across every NativeTarget and NativeOutputMode
    // (including Linux SharedObject lib<stem>.so where "lib" prefixes the stem).
    #[test]
    fn issue_267_derive_default_build_output_rejects_adversarial_stems_across_all_targets() {
        use bowfin_compiler::execution::TargetEnvironment;
        use bowfin_compiler::output_path::WINDOWS_RESERVED_DEVICE_STEMS;

        for stem in WINDOWS_RESERVED_DEVICE_STEMS {
            for input_form in [
                format!("{stem}.bow"),
                format!("{}.bow", stem.to_ascii_lowercase()),
                format!("examples/{stem}.bow"),
                format!("{stem} .bow"),
                format!("{stem}..bow"),
            ] {
                for target in NativeTarget::ALL {
                    let modes: &[NativeOutputMode] =
                        if target.environment() == TargetEnvironment::Freestanding {
                            &[
                                NativeOutputMode::EmitLlvmIr,
                                NativeOutputMode::EmitC17,
                                NativeOutputMode::Executable(NativeBackend::Llvm),
                            ]
                        } else {
                            &[
                                NativeOutputMode::EmitLlvmIr,
                                NativeOutputMode::EmitC17,
                                NativeOutputMode::Executable(NativeBackend::Llvm),
                                NativeOutputMode::SharedObject(NativeBackend::Llvm),
                            ]
                        };
                    for &mode in modes {
                        assert_eq!(
                            derive_default_build_output(&input_form, mode, target),
                            Err(2),
                            "input='{input_form}' target={} mode={mode:?} must fail closed",
                            target.triple()
                        );
                    }
                }
            }
        }
    }

    // Regression suite for [F-268-01] / Sarah [O-268-01] / [F-271-04]:
    // Verify across all 12 (NativeOutputMode, NativeTarget) combinations in
    // NativeTarget::ALL (11 valid lexical Ok derivations plus 1 freestanding
    // SharedObject Err(2) rejection on Thumbv7emNoneEabihf) that
    // derive_default_build_output stays strictly lexical and ignores real,
    // pre-existing subdirectories ("tests" and "tie") in Cargo's compiler
    // working directory without mutating process-global current_dir(), while
    // ValidatedOutputPath::new fails closed with the directory-collision
    // diagnostic against those existing directories.
    #[test]
    fn derive_default_build_output_stays_lexical_ignoring_cwd_directories() {
        use std::path::Path;

        use bowfin_compiler::output_path::ValidatedOutputPath;

        assert_eq!(NativeTarget::ALL.len(), 3);
        let all_modes = [
            NativeOutputMode::EmitLlvmIr,
            NativeOutputMode::EmitC17,
            NativeOutputMode::Executable(NativeBackend::Llvm),
            NativeOutputMode::SharedObject(NativeBackend::Llvm),
        ];

        for existing_cwd_dir in ["tests", "tie"] {
            assert!(
                Path::new(existing_cwd_dir).is_dir(),
                "expected tracked directory '{existing_cwd_dir}' to exist in Cargo unit-test CWD"
            );

            let collision_err =
                ValidatedOutputPath::new(Path::new(existing_cwd_dir), "bowfin build")
                    .expect_err("ValidatedOutputPath::new must reject existing CWD directory");
            assert!(
                collision_err.contains("is an existing directory, not a regular file"),
                "expected directory-collision diagnostic for '{existing_cwd_dir}', got '{collision_err}'"
            );
            assert!(!collision_err.as_bytes().contains(&0x60), "{collision_err}");

            for input_form in [
                existing_cwd_dir.to_owned(),
                format!("{existing_cwd_dir}.bow"),
                format!("out_of_dir_proj/{existing_cwd_dir}.bow"),
            ] {
                let mut ok_count = 0usize;
                let mut err_count = 0usize;

                for target in NativeTarget::ALL {
                    for mode in all_modes {
                        let actual = derive_default_build_output(&input_form, mode, target);
                        let expected = match (mode, target) {
                            (NativeOutputMode::EmitLlvmIr, _) => {
                                Ok(PathBuf::from(format!("{existing_cwd_dir}.ll")))
                            }
                            (NativeOutputMode::EmitC17, _) => {
                                Ok(PathBuf::from(format!("{existing_cwd_dir}.c")))
                            }
                            (
                                NativeOutputMode::Executable(_),
                                NativeTarget::X86_64UnknownLinuxGnu,
                            ) => Ok(PathBuf::from(existing_cwd_dir)),
                            (NativeOutputMode::Executable(_), NativeTarget::X86_64PcWindowsGnu) => {
                                Ok(PathBuf::from(format!("{existing_cwd_dir}.exe")))
                            }
                            (
                                NativeOutputMode::Executable(_),
                                NativeTarget::Thumbv7emNoneEabihf,
                            ) => Ok(PathBuf::from(format!("{existing_cwd_dir}.elf"))),
                            (
                                NativeOutputMode::SharedObject(_),
                                NativeTarget::X86_64UnknownLinuxGnu,
                            ) => Ok(PathBuf::from(format!("lib{existing_cwd_dir}.so"))),
                            (
                                NativeOutputMode::SharedObject(_),
                                NativeTarget::X86_64PcWindowsGnu,
                            ) => Ok(PathBuf::from(format!("{existing_cwd_dir}.dll"))),
                            (
                                NativeOutputMode::SharedObject(_),
                                NativeTarget::Thumbv7emNoneEabihf,
                            ) => Err(2),
                        };

                        if expected.is_ok() {
                            ok_count += 1;
                        } else {
                            err_count += 1;
                        }

                        assert_eq!(
                            actual,
                            expected,
                            "input='{input_form}' target={} mode={mode:?}",
                            target.triple()
                        );
                    }
                }

                assert_eq!(ok_count, 11);
                assert_eq!(err_count, 1);
            }
        }
    }

    // Issue #283 ([OBS-273-1]) CLI unit regression: verify require_manifest_toml_path
    // accepts canonical bowfin.toml and multi-board .toml profile filenames while
    // rejecting non-.toml paths, bare .toml dotfiles, uppercase .TOML suffixes,
    // and trailing directory separators with exit code 2.
    #[test]
    fn issue_283_cli_require_manifest_toml_path_enforces_lowercase_toml_extension() {
        use super::require_manifest_toml_path;
        use std::path::Path;

        for valid in [
            "bowfin.toml",
            "feather.toml",
            "matrix.toml",
            "boards/feather.toml",
            "./bowfin.toml",
        ] {
            assert_eq!(
                require_manifest_toml_path(Path::new(valid), "bowfin check"),
                Ok(()),
                "expected '{valid}' to be accepted"
            );
        }

        for invalid in [
            "weird_name.txt",
            "main.bow",
            "bowfin.TOML",
            "Feather.Toml",
            "bowfin.toml.txt",
            "bowfin",
            ".toml",
            "dir/.toml",
            "bowfin.toml/",
            "bowfin.toml\\",
            "evil\x1b[31m\x60bad.txt",
        ] {
            assert_eq!(
                require_manifest_toml_path(Path::new(invalid), "bowfin check"),
                Err(2),
                "expected '{invalid}' to fail closed with exit code 2"
            );
        }
    }
}
