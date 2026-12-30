mod adapters;
mod cabal;
mod closure;
mod dir_enum;
mod discovery;
#[allow(dead_code)]
mod dream_cram;
#[allow(dead_code)]
mod dream_loopback;
mod evidence;
mod graph;
mod guest;
#[allow(dead_code)]
mod guest_lifecycle;
mod inventory;
mod isolation;
mod ocaml_expect;
mod splice_manifest;

use std::{
    env,
    ffi::OsString,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::Output,
    time::Duration,
};

fn write_inventory(root: &Path, sources: &Path, output: &mut impl Write) -> Result<(), String> {
    writeln!(output, "language\trepository\trevision\tplatform\tacquisition\tdiscovery\treference\tmimoid\tcomparison")
        .map_err(|error| error.to_string())?;
    for library in inventory::read(root)? {
        let path = sources
            .join(library.language)
            .join(library.repository.replace('/', "__"));
        let acquisition = match fs::read_to_string(path.join(".fetched-rev")) {
            Ok(revision) if revision.trim() == library.revision => "matching-cache-marker",
            Ok(_) => "revision-mismatch",
            Err(_) if path.is_dir() => "unverified-cache",
            Err(_) => "unavailable",
        };
        writeln!(
            output,
            "{}\t{}\t{}\t{}-{}\t{}\tuninvestigated\tnot-run\tnot-run\tnot-run",
            library.language,
            library.repository,
            library.revision,
            env::consts::ARCH,
            env::consts::OS,
            acquisition
        )
        .map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn compare_files(selection: &Path, reference: &Path, candidate: &Path) -> Result<(), String> {
    let read = |path: &Path| {
        fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))
    };
    let selection = read(selection)?;
    let reference = read(reference)?;
    let candidate = read(candidate)?;
    evidence::compare(
        &selection.lines().collect::<Vec<_>>(),
        &reference,
        &candidate,
    )
    .map_err(str::to_owned)
}

fn write_graph(lock: &Path, target: &str, output: &mut impl Write) -> Result<(), String> {
    let plan = graph::load(lock, target)?;
    for node in plan.resolved_nodes {
        writeln!(output, "node\t{node}").map_err(|error| error.to_string())?;
    }
    for (kind, paths) in [
        ("source", plan.sources),
        ("fixture", plan.fixtures),
        ("include", plan.includes),
        ("link", plan.link_inputs),
    ] {
        for path in paths {
            writeln!(output, "{kind}\t{}", path.display()).map_err(|error| error.to_string())?;
        }
    }
    for flag in plan.flags {
        writeln!(output, "flag\t{flag}").map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn run_stage(
    lock: &Path,
    target: &str,
    approval: &Path,
    work: &Path,
    executable: &Path,
    args: &[OsString],
) -> Result<(), String> {
    execute_plan(graph::load(lock, target)?, approval, work, executable, args)
}

fn compile_mcor(
    lock: &Path,
    target: &str,
    approval: &Path,
    work: &Path,
    compiler: &Path,
    entry: &Path,
) -> Result<(), String> {
    let plan = graph::load(lock, target)?;
    let entry = fs::canonicalize(entry).map_err(|error| format!("{}: {error}", entry.display()))?;
    if !plan.sources.contains(&entry) {
        return Err("entry source is not in the locked closure".into());
    }
    if !plan.includes.is_empty() || !plan.link_inputs.is_empty() {
        return Err("compile-mcor requires a source-only plan".into());
    }
    let output = work.join("suite.mcor");
    let mut args = vec![entry.clone().into_os_string()];
    args.extend(
        plan.sources
            .iter()
            .filter(|path| **path != entry)
            .cloned()
            .map(|path| path.into_os_string()),
    );
    args.extend(plan.flags.iter().map(OsString::from));
    args.extend([
        OsString::from("--emit"),
        OsString::from("mcor"),
        OsString::from("-o"),
        output.into_os_string(),
    ]);
    execute_plan(plan, approval, work, compiler, &args)
}

fn execute_plan(
    plan: graph::Plan,
    approval: &Path,
    work: &Path,
    executable: &Path,
    args: &[OsString],
) -> Result<(), String> {
    write_stage_output(isolation::run(
        executable,
        args,
        work,
        &locked_inputs(plan),
        &[],
        Duration::from_secs(120),
        approval,
    )?)
}

fn locked_inputs(plan: graph::Plan) -> Vec<PathBuf> {
    plan.sources
        .into_iter()
        .chain(plan.fixtures)
        .chain(plan.link_inputs)
        .collect()
}

fn write_stage_output(output: Output) -> Result<(), String> {
    io::stdout()
        .write_all(&output.stdout)
        .map_err(|error| error.to_string())?;
    io::stderr()
        .write_all(&output.stderr)
        .map_err(|error| error.to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!("upstream operation failed: {}", output.status))
    }
}

fn run_pair(
    lock: &Path,
    target: &str,
    selection: &Path,
    reference_approval: &Path,
    candidate_approval: &Path,
    run_root: &Path,
) -> Result<(), String> {
    let plan = graph::load(lock, target)?;
    let run_root = fs::canonicalize(run_root).map_err(|error| error.to_string())?;
    let reference_work = run_root.join("reference");
    let candidate_work = run_root.join("mimoid");
    if fs::canonicalize(&reference_work).ok().as_ref() != Some(&reference_work)
        || fs::canonicalize(&candidate_work).ok().as_ref() != Some(&candidate_work)
    {
        return Err(
            "pair requires separate, existing reference and mimoid work directories".into(),
        );
    }
    let expected = fs::read_to_string(selection)
        .map_err(|error| format!("{}: {error}", selection.display()))?;
    if !expected.lines().any(|line| !line.is_empty()) {
        return Err("no tests selected".into());
    }
    let mut files = Vec::new();
    let reserve = |path: &Path| {
        fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(path)
            .map_err(|error| format!("{}: {error}", path.display()))
    };
    for label in ["reference", "mimoid"] {
        for suffix in ["stdout", "stderr", "status"] {
            let path = run_root.join(format!("{label}.{suffix}"));
            match reserve(&path) {
                Ok(file) => files.push((path, file)),
                Err(error) => {
                    for (path, file) in files {
                        drop(file);
                        let _ = fs::remove_file(path);
                    }
                    return Err(error);
                }
            }
        }
    }
    let readable = plan.fixtures;
    let mut logs = files.chunks_exact_mut(3);
    let reference = run_pair_side(
        "reference",
        reference_approval,
        &reference_work,
        &readable,
        logs.next().expect("reference log files were reserved"),
    );
    let candidate = run_pair_side(
        "mimoid",
        candidate_approval,
        &candidate_work,
        &readable,
        logs.next().expect("Mimoid log files were reserved"),
    );
    match (reference, candidate) {
        (Ok(reference), Ok(candidate)) => evidence::compare(
            &expected.lines().collect::<Vec<_>>(),
            &reference,
            &candidate,
        )
        .map_err(str::to_owned),
        (Err(reference), Err(candidate)) => Err(format!("{reference}\n{candidate}")),
        (Err(error), _) | (_, Err(error)) => Err(error),
    }
}

fn run_pair_side(
    label: &str,
    approval: &Path,
    work: &Path,
    readable: &[PathBuf],
    logs: &mut [(PathBuf, fs::File)],
) -> Result<String, String> {
    let record = |(path, file): &mut (PathBuf, fs::File), data: &[u8]| {
        file.write_all(data)
            .map_err(|error| format!("{}: {error}", path.display()))
    };
    match isolation::run_approved(approval, work, readable, Duration::from_secs(120)) {
        Ok(output) => {
            record(&mut logs[0], &output.stdout)?;
            record(&mut logs[1], &output.stderr)?;
            record(&mut logs[2], format!("{}\n", output.status).as_bytes())?;
            if !output.status.success() {
                return Err(format!("{label} execution failed: {}", output.status));
            }
            String::from_utf8(output.stdout)
                .map_err(|_| format!("{label} produced non-UTF-8 test evidence"))
        }
        Err(error) => {
            record(&mut logs[2], format!("unavailable: {error}\n").as_bytes())?;
            Err(format!("{label}: {error}"))
        }
    }
}

fn inspect_cabal(
    manifest: &Path,
    suite: &str,
    version: &str,
    output: &mut impl Write,
) -> Result<(), String> {
    let result = cabal::inspect(manifest, suite, version)?;
    writeln!(output, "entry\t{}", result.entry.display()).map_err(|error| error.to_string())?;
    for (kind, paths) in [
        ("test-source", result.test_sources),
        ("library-source", result.library_sources),
    ] {
        for path in paths {
            writeln!(output, "{kind}\t{}", path.display()).map_err(|error| error.to_string())?;
        }
    }
    for (kind, values) in [
        ("test-dependency", result.test_dependencies),
        ("library-dependency", result.library_dependencies),
        ("test-language", vec![result.language]),
        ("library-language", vec![result.library_language]),
        ("test-extension", result.test_extensions),
        ("library-extension", result.library_extensions),
        ("test-other-extension", result.test_other_extensions),
        ("library-other-extension", result.library_other_extensions),
        ("diagnostic-flag", result.ignored_warning_flags),
        ("provenance", vec![result.provenance]),
    ] {
        for value in values {
            writeln!(output, "{kind}\t{value}").map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

fn compare_suite_files(reference: &Path, candidate: &Path) -> Result<(), String> {
    fn parse(text: &str) -> Result<evidence::SuiteEvidence<'_>, String> {
        let (header, stdout) = text.split_once('\n').ok_or("missing suite output")?;
        let fields: Vec<_> = header.split('\t').collect();
        let [entry, selection, executed, passed, status] = fields.as_slice() else {
            return Err("expected suite entry, selection, counts and status".into());
        };
        Ok(evidence::SuiteEvidence {
            entry,
            selection,
            executed: executed.parse().map_err(|_| "invalid executed count")?,
            assertions_passed: passed.parse().map_err(|_| "invalid passing count")?,
            status: status.parse().map_err(|_| "invalid exit status")?,
            stdout,
        })
    }
    let reference = fs::read_to_string(reference).map_err(|error| error.to_string())?;
    let candidate = fs::read_to_string(candidate).map_err(|error| error.to_string())?;
    evidence::compare_suite(&parse(&reference)?, &parse(&candidate)?).map_err(str::to_owned)
}

fn admit_splices(
    manifest: &Path,
    sha: &str,
    expected: &Path,
    original: &Path,
    expanded: &Path,
    output: &Path,
) -> Result<(), String> {
    let verified = splice_manifest::verify_approved(manifest, original, expanded, expected, sha)?;
    let original = fs::canonicalize(original).map_err(|error| error.to_string())?;
    let expanded = fs::canonicalize(expanded).map_err(|error| error.to_string())?;
    let parent = output
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let parent = fs::canonicalize(parent).map_err(|error| error.to_string())?;
    if parent.starts_with(&original) || parent.starts_with(&expanded) {
        return Err("staged output must be outside both source roots".into());
    }
    let output = parent.join(output.file_name().ok_or("missing output directory name")?);
    fs::create_dir(&output).map_err(|error| format!("{}: {error}", output.display()))?;
    let write = || -> Result<(), String> {
        for item in &verified {
            let relative = item
                .original
                .strip_prefix(&original)
                .map_err(|error| error.to_string())?;
            let destination = output.join(relative).with_extension("hs");
            let parent = destination.parent().ok_or("missing staged source parent")?;
            fs::create_dir_all(parent).map_err(|error| error.to_string())?;
            fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&destination)
                .and_then(|mut file| file.write_all(item.text.as_bytes()))
                .map_err(|error| format!("{}: {error}", destination.display()))?;
        }
        Ok(())
    };
    if let Err(error) = write() {
        let _ = fs::remove_dir_all(&output);
        return Err(error);
    }
    for item in verified {
        println!("verified\t{}\t{}", item.module, item.expanded.display());
    }
    Ok(())
}

fn run() -> Result<(), String> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let usage = "usage: run-upstream-tests.sh inventory SOURCE_ROOT | discover SOURCE_ROOT NEW_LOG_DIR | verify-closures REFERENCE_MANIFEST MIMOID_MANIFEST NEW_OUTPUT_DIR | account-closures BUNDLE_ROOT | check-guest PLAN APPROVED_SHA | admit-splices MANIFEST SHA EXPECTED_PLAN ORIGINAL_ROOT EXPANDED_ROOT NEW_DIR | summarize FINALIZED_RESULTS | compare SELECTION REFERENCE_STDOUT MIMOID_STDOUT | compare-suite REFERENCE MIMOID | compare-ocaml-expect SELECTION REFERENCE MIMOID | inspect-build LANGUAGE DEFINITION TARGET | inspect-cabal MANIFEST SUITE GHC_VERSION | plan LOCK TARGET | run-stage LOCK TARGET APPROVAL WORK EXE [ARG...] | run-child-stage LOCK TARGET PARENT_APPROVAL CHILD_APPROVAL WORK ID EXE [ARG...] | run-pair LOCK TARGET SELECTION REF_APPROVAL MIMOID_APPROVAL RUN_DIR | compile-mcor LOCK TARGET APPROVAL WORK COMPILER ENTRY";
    match args.as_slice() {
        [command, sources] if command == "inventory" => write_inventory(
            Path::new(env!("MIMOID_SOURCE_ROOT")),
            Path::new(sources),
            &mut io::stdout().lock(),
        ),
        [command, sources, logs] if command == "discover" => discovery::discover(
            Path::new(env!("MIMOID_SOURCE_ROOT")),
            Path::new(sources),
            Path::new(logs),
            &mut io::stdout().lock(),
        ),
        [command, reference, candidate, output] if command == "verify-closures" => {
            let (reference, candidate) =
                closure::verify_pair(Path::new(reference), Path::new(candidate))?;
            let output = Path::new(output);
            fs::create_dir(output).map_err(|error| format!("{}: {error}", output.display()))?;
            fs::write(output.join("reference.tsv"), reference)
                .map_err(|error| error.to_string())?;
            fs::write(output.join("mimoid.tsv"), candidate).map_err(|error| error.to_string())
        }
        [command, bundles] if command == "account-closures" => closure::account(
            Path::new(env!("MIMOID_SOURCE_ROOT")),
            Path::new(bundles),
            &mut io::stdout().lock(),
        ),
        [command, manifest, sha, expected, original, expanded, output]
            if command == "admit-splices" =>
        {
            admit_splices(
                Path::new(manifest),
                sha.to_str().ok_or("invalid manifest SHA-256")?,
                Path::new(expected),
                Path::new(original),
                Path::new(expanded),
                Path::new(output),
            )
        }
        [command, plan, sha] if command == "check-guest" => {
            let plan = guest::preflight(
                Path::new(plan),
                sha.to_str().ok_or("invalid guest plan SHA-256")?,
            )?;
            println!("static-plan-verified\t{}\t{}", plan.arch, plan.sha256);
            for (role, artifact) in &plan.artifacts {
                println!(
                    "artifact\t{role}\t{}\t{}",
                    artifact.path.display(),
                    artifact.sha256
                );
            }
            plan.require_launch()
        }
        [command, records] if command == "summarize" => {
            let rows = inventory::read(Path::new(env!("MIMOID_SOURCE_ROOT")))?;
            let records = fs::read_to_string(records).map_err(|error| error.to_string())?;
            let summary = inventory::summarize(&rows, &records)?;
            println!(
                "upstream-passed\t{}\nsmoke-passed\t{}\ncomplete\t{}",
                summary.upstream_passed, summary.smoke_passed, summary.complete
            );
            Ok(())
        }
        [command, selection, reference, candidate] if command == "compare" => compare_files(
            Path::new(selection),
            Path::new(reference),
            Path::new(candidate),
        ),
        [command, reference, candidate] if command == "compare-suite" => {
            compare_suite_files(Path::new(reference), Path::new(candidate))
        }
        [command, selection, reference, candidate] if command == "compare-ocaml-expect" => {
            let read = |path: &OsString| {
                fs::read_to_string(path).map_err(|error| format!("{path:?}: {error}"))
            };
            ocaml_expect::compare(&read(selection)?, &read(reference)?, &read(candidate)?)
        }
        [command, manifest, suite, version] if command == "inspect-cabal" => inspect_cabal(
            Path::new(manifest),
            suite.to_str().ok_or("invalid Cabal suite")?,
            version.to_str().ok_or("invalid GHC version")?,
            &mut io::stdout().lock(),
        ),
        [command, lock, target] if command == "plan" => write_graph(
            Path::new(lock),
            target.to_str().ok_or("invalid target")?,
            &mut io::stdout().lock(),
        ),
        [command, lock, target, approval, work, executable, args @ ..]
            if command == "run-stage" =>
        {
            run_stage(
                Path::new(lock),
                target.to_str().ok_or("invalid target")?,
                Path::new(approval),
                Path::new(work),
                Path::new(executable),
                args,
            )
        }
        [
            command,
            lock,
            target,
            parent,
            child,
            work,
            id,
            executable,
            args @ ..,
        ] if command == "run-child-stage" => {
            let plan = graph::load(Path::new(lock), target.to_str().ok_or("invalid target")?)?;
            let executable = PathBuf::from(executable);
            let invocation = isolation::ChildInvocation {
                id: id.to_str().ok_or("invalid child invocation ID")?.into(),
                argv0: executable.clone().into_os_string(),
                executable,
                args: args.to_vec(),
                cwd: PathBuf::from(work),
                env: Vec::new(),
                launch: isolation::Launch::BrokerExec,
            };
            write_stage_output(isolation::run_child_approved(
                Path::new(parent),
                Path::new(child),
                Path::new(work),
                &locked_inputs(plan),
                Duration::from_secs(120),
                &invocation,
            )?)
        }
        [command, lock, target, approval, work, compiler, entry] if command == "compile-mcor" => {
            compile_mcor(
                Path::new(lock),
                target.to_str().ok_or("invalid target")?,
                Path::new(approval),
                Path::new(work),
                Path::new(compiler),
                Path::new(entry),
            )
        }
        [
            command,
            lock,
            target,
            selection,
            reference,
            candidate,
            output,
        ] if command == "run-pair" => run_pair(
            Path::new(lock),
            target.to_str().ok_or("invalid target")?,
            Path::new(selection),
            Path::new(reference),
            Path::new(candidate),
            Path::new(output),
        ),
        [command, language, definition, target] if command == "inspect-build" => {
            let rows = adapters::inspect(
                language.to_str().ok_or("invalid adapter language")?,
                Path::new(definition),
                target.to_str().ok_or("invalid build target")?,
            )?;
            for (key, value) in rows {
                println!("{key}\t{value}");
            }
            Ok(())
        }
        _ => Err(usage.into()),
    }
}

fn main() {
    if let Err(diagnostic) = run() {
        eprintln!("{diagnostic}");
        std::process::exit(1);
    }
}

#[cfg(all(test, target_os = "macos"))]
mod pair_tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    #[ignore = "requires an unconfined macOS host so Seatbelt can start"]
    fn root_adr0357_i5_records_both_runtime_stages() {
        let root = std::env::temp_dir().join(format!("mimoid-pair-stages-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let fixture = root.join("fixture.hs");
        fs::write(&fixture, "main = pure ()\n").unwrap();
        let digest = graph::sha256(&fixture).unwrap();
        let lock = root.join("lock.tsv");
        fs::write(
            &lock,
            format!(
                "version\t1\nroot\ttest\nnode\ttest\thaskell/parsec\t6845fdd1cad92717f6a03cf3975b16c3ec7727cd\ttest\tnative\ninput\ttest\tsource\tfixture.hs\t{digest}\n"
            ),
        )
        .unwrap();
        for role in ["reference", "mimoid"] {
            let work = root.join(role);
            fs::create_dir(&work).unwrap();
            fs::set_permissions(&work, fs::Permissions::from_mode(0o700)).unwrap();
        }
        let approve = |role: &str, binary: &str| {
            let file = root.join(format!("{role}.approval"));
            let executable = fs::canonicalize(binary).unwrap();
            let digest = graph::sha256(&executable).unwrap();
            fs::write(
                &file,
                format!("version\t1\nexec\t{}\t{digest}\n", executable.display()),
            )
            .unwrap();
            file
        };
        let reference = approve("reference", "/usr/bin/false");
        let candidate = approve("mimoid", "/usr/bin/true");
        let selected = root.join("selection");
        fs::write(&selected, "test-case\n").unwrap();
        let error = run_pair(&lock, "native", &selected, &reference, &candidate, &root)
            .expect_err("nonzero reference exit must make the overall run fail");
        assert!(error.contains("reference execution failed"), "{error}");
        assert_eq!(
            fs::read_to_string(root.join("reference.status")).unwrap(),
            "exit status: 1\n"
        );
        assert_eq!(
            fs::read_to_string(root.join("mimoid.status")).unwrap(),
            "exit status: 0\n"
        );
        let error = run_pair(&lock, "native", &selected, &reference, &candidate, &root)
            .expect_err("an existing trial must not be overwritten");
        assert!(error.contains("reference.stdout"), "{error}");
        assert_eq!(
            fs::read_to_string(root.join("mimoid.status")).unwrap(),
            "exit status: 0\n"
        );
        fs::remove_dir_all(root).unwrap();
    }
}
