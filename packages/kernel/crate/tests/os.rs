//! Glass OS's known-answer tests: boot the committed kernel and disk image
//! (public/os/, built by scripts/build-os.mjs), type at the shell as a person
//! would, and check what comes back.

use glass_kernel::os::Os;

const STEPS: u64 = 2_000_000_000;

fn boot() -> Os {
    let k = std::fs::read("../public/os/kernel.elf")
        .expect("public/os/kernel.elf (run scripts/build-os.mjs)");
    let d = std::fs::read("../public/os/disk.img").expect("public/os/disk.img");
    let mut os = Os::boot(&k, d).unwrap();
    let banner = os.until("$ ", 50_000_000).unwrap();
    assert!(banner.contains("Glass OS is booting"), "{banner}");
    os
}

fn run(os: &mut Os, line: &str) -> String {
    os.command(line, STEPS).unwrap()
}

#[test]
fn every_system_call_gives_its_known_answer() {
    let mut os = boot();
    let out = run(&mut os, "systest");
    let last = out.lines().last().unwrap();
    assert!(
        last.starts_with("systest: ") && last.ends_with(" passed, 0 failed"),
        "{out}"
    );
    let passed: u32 = last["systest: ".len()..]
        .split(' ')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    assert!(passed >= 45, "{out}");
    assert!(!out.contains("FAIL"), "{out}");
}

/// Every Pane and C example prints, on Glass OS, exactly what its own page says.
#[test]
fn every_example_prints_what_its_page_does() {
    let list = std::fs::read_to_string("../public/os/programs.json").unwrap();
    let programs = json::parse(&list);
    let mut os = boot();
    let mut n = 0;
    for p in programs.array() {
        let id = p.get("id").string();
        let expected = p.get("expected").string();
        assert_eq!(run(&mut os, id), expected, "{id}");
        n += 1;
    }
    assert!(n >= 12);
}

#[test]
fn files_pipes_and_redirection() {
    let mut os = boot();
    assert_eq!(run(&mut os, "echo glass is clear > note"), "");
    assert_eq!(run(&mut os, "cat note"), "glass is clear\n");
    assert_eq!(run(&mut os, "wc note"), "1 3 15 note\n");
    assert_eq!(run(&mut os, "cat < note | wc"), "1 3 15\n");
    assert_eq!(run(&mut os, "echo a b | cat | wc"), "1 2 4\n");
    assert!(run(&mut os, "ls").contains("note                15\n"));
    assert_eq!(run(&mut os, "rm note"), "");
    assert_eq!(run(&mut os, "cat note"), "cat: can't open note\n");
    assert_eq!(run(&mut os, "nothing"), "sh: nothing: no such program\n");
    // The C source a .wasm program was compiled from is on the disk beside it.
    assert!(run(&mut os, "cat hello.c").contains("int main"));
}

#[test]
fn processes() {
    let mut os = boot();
    let ps = run(&mut os, "ps");
    assert!(
        ps.contains(" init\n") && ps.contains(" sh\n") && ps.contains("running"),
        "{ps}"
    );
    // A background program shows up in ps; kill ends it.
    let bg = run(&mut os, "sleep 100000 &");
    let pid = bg.trim().trim_start_matches('[').trim_end_matches(']');
    assert!(run(&mut os, "ps").contains(" sleep\n"));
    run(&mut os, &format!("kill {pid}"));
    // Control-C stops the program in front.
    os.m.uart_in.extend(b"sleep 100000\n");
    os.until("sleep 100000\n", 10_000_000).unwrap();
    for _ in 0..200_000 {
        os.m.step();
    }
    os.m.uart_in.push_back(3);
    let out = os.until("$ ", STEPS).unwrap();
    assert!(out.contains("^C"), "{out}");
    // Nothing called sleep is left alive (the killed background one may still be a
    // zombie: the shell collects it the next time it waits).
    let ps = run(&mut os, "ps");
    assert!(
        ps.lines()
            .filter(|l| l.ends_with(" sleep"))
            .all(|l| l.contains("zombie")),
        "{ps}"
    );
    // When the shell exits, init starts another.
    os.m.uart_in.extend(b"exit\n");
    os.until("$ ", STEPS).unwrap();
    assert!(run(&mut os, "ps").contains(" sh\n"));
}

#[test]
fn strace_shows_each_system_call() {
    let mut os = boot();
    let out = run(&mut os, "strace echo hi");
    assert!(out.contains("hi\n"), "{out}");
    assert!(out.contains(" write(1) = 3]"), "{out}");
}

#[test]
fn halt_powers_off() {
    let mut os = boot();
    os.m.uart_in.extend(b"halt\n");
    let out = os.until("never", STEPS).unwrap();
    assert!(out.contains("powering off"), "{out}");
    assert_eq!(os.m.powered_off, Some(0));
}

/// mkfs (Rust) and the kernel (C) agree on the disk's layout.
#[test]
fn mkfs_matches_fs_h() {
    use glass_kernel::mkfs::*;
    let h = std::fs::read_to_string("../os/kernel/fs.h").unwrap();
    let def = |name: &str| -> String {
        let line = h
            .lines()
            .find(|l| l.starts_with(&format!("#define {name} ")))
            .unwrap();
        line.split_whitespace().nth(2).unwrap().to_string()
    };
    assert_eq!(def("BSIZE"), BSIZE.to_string());
    assert_eq!(def("FSMAGIC"), format!("0x{FSMAGIC:08X}"));
    assert_eq!(def("ROOTINO"), ROOTINO.to_string());
    assert_eq!(def("NDIRECT"), NDIRECT.to_string());
    assert_eq!(def("DIRSIZ"), DIRSIZ.to_string());
}

/// Just enough JSON for programs.json.
mod json {
    pub enum V {
        S(String),
        A(Vec<V>),
        O(Vec<(String, V)>),
        Other,
    }

    impl V {
        pub fn array(&self) -> &[V] {
            match self {
                V::A(a) => a,
                _ => panic!("not an array"),
            }
        }
        pub fn get(&self, k: &str) -> &V {
            match self {
                V::O(o) => &o.iter().find(|(n, _)| n == k).unwrap().1,
                _ => panic!("not an object"),
            }
        }
        pub fn string(&self) -> &str {
            match self {
                V::S(s) => s,
                _ => panic!("not a string"),
            }
        }
    }

    pub fn parse(s: &str) -> V {
        let mut it = s.chars().peekable();
        value(&mut it)
    }

    type It<'a> = std::iter::Peekable<std::str::Chars<'a>>;

    fn ws(it: &mut It) {
        while it.peek().is_some_and(|c| c.is_whitespace()) {
            it.next();
        }
    }

    fn string(it: &mut It) -> String {
        assert_eq!(it.next(), Some('"'));
        let mut out = String::new();
        loop {
            match it.next().unwrap() {
                '"' => return out,
                '\\' => match it.next().unwrap() {
                    'n' => out.push('\n'),
                    't' => out.push('\t'),
                    'u' => {
                        let h: String = (0..4).map(|_| it.next().unwrap()).collect();
                        out.push(char::from_u32(u32::from_str_radix(&h, 16).unwrap()).unwrap());
                    }
                    c => out.push(c),
                },
                c => out.push(c),
            }
        }
    }

    fn value(it: &mut It) -> V {
        ws(it);
        match it.peek() {
            Some('"') => V::S(string(it)),
            Some('[') => {
                it.next();
                let mut a = Vec::new();
                loop {
                    ws(it);
                    if it.peek() == Some(&']') {
                        it.next();
                        return V::A(a);
                    }
                    a.push(value(it));
                    ws(it);
                    if it.peek() == Some(&',') {
                        it.next();
                    }
                }
            }
            Some('{') => {
                it.next();
                let mut o = Vec::new();
                loop {
                    ws(it);
                    if it.peek() == Some(&'}') {
                        it.next();
                        return V::O(o);
                    }
                    let k = string(it);
                    ws(it);
                    assert_eq!(it.next(), Some(':'));
                    o.push((k, value(it)));
                    ws(it);
                    if it.peek() == Some(&',') {
                        it.next();
                    }
                }
            }
            _ => {
                while it.peek().is_some_and(|c| !",]}".contains(*c)) {
                    it.next();
                }
                V::Other
            }
        }
    }
}
