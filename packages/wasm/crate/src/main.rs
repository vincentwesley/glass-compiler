//! `glass-wasm spec <file.wast|dir>… [--json]`: runs WebAssembly spec scripts
//! and reports passes per file. With `--json`, prints the results.json the hub shows.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use glass_wasm::json;
use glass_wasm::spec::{FileResult, Runner};

/// The scripts under `p` (a file, or a directory and its subdirectories), each
/// with its name: its path below `p`, such as `memory64/load64.wast`.
fn wast_files(p: &Path) -> Vec<(PathBuf, String)> {
    fn walk(dir: &Path, prefix: &str, out: &mut Vec<(PathBuf, String)>) {
        let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
            .expect("readable directory")
            .filter_map(|e| e.ok().map(|e| e.path()))
            .collect();
        entries.sort();
        // Files first, then each subdirectory's.
        for e in entries
            .iter()
            .filter(|e| e.extension().is_some_and(|x| x == "wast"))
        {
            let name = e.file_name().unwrap().to_string_lossy();
            out.push((e.clone(), format!("{prefix}{name}")));
        }
        for e in entries.iter().filter(|e| e.is_dir()) {
            let name = e.file_name().unwrap().to_string_lossy();
            walk(e, &format!("{prefix}{name}/"), out);
        }
    }
    if p.is_dir() {
        // Named by their path below test/core, as the page names them, so the
        // threads proposal's test/core/threads files are threads/….
        let prefix = p
            .to_string_lossy()
            .replace('\\', "/")
            .split_once("/test/core/")
            .map(|(_, rest)| rest.trim_matches('/').to_string())
            .filter(|rest| !rest.is_empty())
            .map(|rest| format!("{rest}/"))
            .unwrap_or_default();
        let mut v = Vec::new();
        walk(p, &prefix, &mut v);
        v
    } else {
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        vec![(p.to_path_buf(), name)]
    }
}

#[derive(Default)]
struct JitStats {
    compiled: u64,
    not_compiled: u64,
    bytes: u64,
    entries: u64,
}

#[cfg(all(feature = "jit", target_arch = "x86_64", target_os = "linux"))]
fn enable_jit(r: &mut Runner) {
    r.store.jit = Some(glass_wasm::jit::Jit::new(1).expect("the JIT could not map code memory"));
}
#[cfg(not(all(feature = "jit", target_arch = "x86_64", target_os = "linux")))]
fn enable_jit(_: &mut Runner) {
    eprintln!("the JIT is only built for Linux on x86-64");
    std::process::exit(2);
}

impl JitStats {
    #[cfg(all(feature = "jit", target_arch = "x86_64", target_os = "linux"))]
    fn add(&mut self, r: &Runner) {
        if let Some(j) = &r.store.jit {
            self.compiled += j.stats.compiled as u64;
            self.not_compiled += j.stats.not_compiled as u64;
            self.bytes += j.stats.code_bytes as u64;
            self.entries += j.stats.native_entries;
        }
    }
    #[cfg(not(all(feature = "jit", target_arch = "x86_64", target_os = "linux")))]
    fn add(&mut self, _: &Runner) {}
}

/// The JIT against the interpreter (src/bench.rs).
fn bench(json_out: bool) -> ExitCode {
    let mut rows = Vec::new();
    use glass_wasm::bench::Engine;
    if !json_out {
        println!(
            "{:<7} {:>11} {:>9} {:>7} {:>9}",
            "", "interpreted", "JIT", "faster", "OSR only"
        );
    }
    for b in glass_wasm::bench::BENCHES {
        let run =
            |e| glass_wasm::bench::run(b, e).unwrap_or_else(|err| panic!("{}: {err}", b.name));
        let i = run(Engine::Interpreter);
        let j = run(Engine::Jit);
        let o = run(Engine::Osr);
        if i.result != j.result || i.result != o.result {
            eprintln!(
                "{}: the JIT gave {}, on-stack replacement {} and the interpreter {}",
                b.name, j.result, o.result, i.result
            );
            return ExitCode::FAILURE;
        }
        if !json_out {
            println!(
                "{:<7} {:>9.3} s {:>7.3} s {:>6.1}x {:>7.3} s   {}",
                b.name,
                i.seconds,
                j.seconds,
                i.seconds / j.seconds,
                o.seconds,
                b.what
            );
        }
        rows.push(format!(
            "{{\"name\":{},\"result\":{},\"interpreter_s\":{:.4},\"jit_s\":{:.4},\"osr_s\":{:.4}}}",
            json::string(b.name),
            i.result,
            i.seconds,
            j.seconds,
            o.seconds
        ));
    }
    if json_out {
        println!("[{}]", rows.join(","));
    }
    ExitCode::SUCCESS
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let json_out = args.iter().any(|a| a == "--json");
    let verbose = args.iter().any(|a| a == "-v" || a == "--verbose");
    // --jit: run with the JIT, compiling every function before its first call.
    let jit = args.iter().any(|a| a == "--jit");
    let mut stats = JitStats::default();
    let paths: Vec<&String> = args.iter().filter(|a| !a.starts_with('-')).collect();
    if paths.first().map(|s| s.as_str()) == Some("bench") {
        return bench(json_out);
    }
    if paths.first().map(|s| s.as_str()) != Some("spec") || paths.len() < 2 {
        eprintln!("usage: glass-wasm spec <file.wast|dir>... [--json] [-v] [--jit]\n       glass-wasm bench [--json]");
        return ExitCode::from(2);
    }
    let mut results: Vec<(String, FileResult)> = Vec::new();
    for p in &paths[1..] {
        for (f, name) in wast_files(Path::new(p)) {
            let src = match std::fs::read_to_string(&f) {
                Ok(s) => s,
                Err(e) => {
                    eprintln!("{}: {e}", f.display());
                    return ExitCode::from(2);
                }
            };
            // Each script gets a fresh runner, as in the reference interpreter.
            let mut runner = Runner::new();
            if jit {
                enable_jit(&mut runner);
            }
            let r = runner.run_script(&src);
            stats.add(&runner);
            if !json_out {
                println!(
                    "{:<40} {:>5} / {:<5} {}",
                    name,
                    r.passed,
                    r.total(),
                    if r.failed == 0 { "ok" } else { "FAIL" }
                );
                if verbose {
                    for x in r.failures.iter().take(20) {
                        println!("    line {:>5} {}: {}", x.line, x.command, x.message);
                    }
                }
            }
            results.push((name, r));
        }
    }
    let passed: usize = results.iter().map(|r| r.1.passed).sum();
    let total: usize = results.iter().map(|r| r.1.total()).sum();
    let clean = results.iter().filter(|r| r.1.failed == 0).count();
    if json_out {
        let files: Vec<String> = results
            .iter()
            .map(|(n, r)| {
                let fails: Vec<String> = r
                    .failures
                    .iter()
                    .map(|f| {
                        format!(
                            "{{\"line\":{},\"command\":{},\"message\":{}}}",
                            f.line,
                            json::string(&f.command),
                            json::string(&f.message)
                        )
                    })
                    .collect();
                format!(
                    "{{\"file\":{},\"passed\":{},\"failed\":{},\"failures\":[{}]}}",
                    json::string(n),
                    r.passed,
                    r.failed,
                    fails.join(",")
                )
            })
            .collect();
        let jit_json = if jit {
            format!(
                ",\"jit\":{{\"compiled\":{},\"not_compiled\":{},\"code_bytes\":{},\"native_entries\":{}}}",
                stats.compiled, stats.not_compiled, stats.bytes, stats.entries
            )
        } else {
            String::new()
        };
        println!(
            "{{\"passed\":{passed},\"total\":{total}{jit_json},\"files\":[{}]}}",
            files.join(",")
        );
    } else {
        println!(
            "\n{passed} / {total} commands pass; {clean} / {} files fully pass",
            results.len()
        );
        if jit {
            println!(
                "JIT: {} functions compiled ({} bytes of x86-64), {} not compiled, {} entries into machine code",
                stats.compiled, stats.bytes, stats.not_compiled, stats.entries
            );
        }
    }
    // With --json the numbers are the output, failures included; the exit status is for humans and CI.
    if json_out || passed == total {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
